//! Auto-upgrade of legacy IR spellings. Mirrors `llvm/lib/IR/AutoUpgrade.cpp`,
//! and lives here rather than in the parser crate because that is upstream's
//! own layering: `AutoUpgrade.cpp` is `lib/IR`, and both the textual parser
//! (`LLParser::validateEndOfModule`) and the bitcode reader call into it.
//!
//! **Scope.** `AutoUpgrade.cpp` is dominated by target-specific intrinsic
//! rewrites (x86, ARM/AArch64, AMDGPU, NVVM, RISC-V, WebAssembly). Those, and
//! the intrinsic-upgrade framework they hang off, are a separate milestone —
//! see `docs/future-work.md`. What is ported here is the module-level,
//! target-independent half that `LLParser::validateEndOfModule` reaches for
//! every module it parses:
//!
//! | upstream | here |
//! |---|---|
//! | `llvm::UpgradeModuleFlags` | [`upgrade_module_flags`] |
//! | `llvm::UpgradeNVVMAnnotations` | [`upgrade_nvvm_annotations`] |
//! | `llvm::UpgradeSectionAttributes` | [`upgrade_section_attributes`] |
//! | `llvm::UpgradeTBAANode` | [`upgrade_tbaa_node`] |
//!
//! `UpgradeNVVMAnnotations` is in that list despite its name: it rewrites no
//! intrinsic and consults no target, it moves one named metadata node onto
//! function attributes.
//!
//! Each is a mechanical translation of its upstream counterpart: same guards,
//! same order, same rebuilt node contents. Where a C++ shape has no Rust
//! spelling (an `unsigned` truncation, an `assert` on a malformed operand) the
//! difference is called out at the site.

use crate::attributes::{AttrIndex, AttrKind, Attribute};
use crate::calling_conv::CallingConv;
use crate::error::IrResult;
use crate::function::FunctionValue;
use crate::layout_token::LayoutToken;
use crate::marker::Dyn;
use crate::metadata::{MetadataAttachmentKind, MetadataId, MetadataKind, StoredBrand};
use crate::module::named_metadata::{FlagChange, FlagOperand};
use crate::module::{Module, ModuleBrand, Unverified};
use crate::module_flags::ModuleFlagBehavior;
use crate::named_md_node::NamedMetadataName;
use crate::support::ap_int::ApInt;
use crate::value::ValueSlotAccess;
use crate::{InstructionView, ValueId};

/// Upgrade the module-flag tuples of `llvm.module.flags` in place. `true` when
/// anything changed. Mirrors `llvm::UpgradeModuleFlags`
/// (`llvm/lib/IR/AutoUpgrade.cpp`).
///
/// The tuples are rewritten positionally — `NamedMDNode::setOperand(I, ...)`,
/// not "the first flag with this key" — so a module that repeats a key (legal
/// IR the verifier does not reject) upgrades every copy, exactly as upstream
/// does.
pub fn upgrade_module_flags<B: ModuleBrand>(layout: &mut LayoutToken<'_, B>) -> IrResult<bool> {
    layout.upgrade_flags()
}

/// Plan the positional rewrites without interning constants or metadata.
pub(crate) fn module_flag_changes(module: &crate::module::ModuleCore) -> Vec<FlagChange> {
    use FlagChange::{Append, Replace};
    use FlagOperand::{Byte, Existing, Integer, Text};

    let mut changes = Vec::new();
    let mut has_objc_flag = false;
    let mut has_class_properties = false;
    // `HasSwiftVersionFlag` plus the three values it guards, as one `Option`
    // rather than a `bool` and three uninitialised locals (D-ADT: an upstream
    // sentinel becomes the shape that cannot be read before it is set).
    let mut swift_version: Option<SwiftVersion> = None;

    // Reading the original positions suffices. Each arm only changes the
    // current operand, and new flags are appended after this loop.
    for (index, op) in module.module_flag_operands().into_iter().enumerate() {
        // `if (Op->getNumOperands() != 3) continue;`
        let Some(operands) = module.metadata_tuple_operands(op) else {
            continue;
        };
        let &[behavior_op, key_op, value_op] = operands.as_slice() else {
            continue;
        };
        // `MDString *ID = dyn_cast_or_null<MDString>(Op->getOperand(1));`
        let Some(id) = module.metadata_string_value(key_op) else {
            continue;
        };

        if id == "Objective-C Image Info Version" {
            has_objc_flag = true;
        }
        if id == "Objective-C Class Properties" {
            has_class_properties = true;
        }

        // Upgrade PIC from Error/Max to Min.
        if id == "PIC Level"
            && let Some(behavior) = behavior_value(module, behavior_op)
            && (behavior == u64::from(ModuleFlagBehavior::Error.raw())
                || behavior == u64::from(ModuleFlagBehavior::Max.raw()))
        {
            changes.push(Replace(
                index,
                [
                    Integer(ModuleFlagBehavior::Min.raw()),
                    Text(id.clone()),
                    Existing(value_op),
                ],
            ));
        }

        // Upgrade "PIE Level" from Error to Max.
        if id == "PIE Level"
            && let Some(behavior) = behavior_value(module, behavior_op)
            && behavior == u64::from(ModuleFlagBehavior::Error.raw())
        {
            changes.push(Replace(
                index,
                [
                    Integer(ModuleFlagBehavior::Max.raw()),
                    Text(id.clone()),
                    Existing(value_op),
                ],
            ));
        }

        // Upgrade branch protection and return address signing module flags.
        // The module flag behavior for these fields were Error and now they
        // are Min.
        if (id == "branch-target-enforcement" || id.starts_with("sign-return-address"))
            && let Some(behavior) = behavior_value(module, behavior_op)
            && behavior == u64::from(ModuleFlagBehavior::Error.raw())
        {
            // Unlike `SetBehavior`, this arm reuses operand 1 verbatim rather
            // than re-interning the key string — the same node either way,
            // since `MDString` is uniqued.
            changes.push(Replace(
                index,
                [
                    Integer(ModuleFlagBehavior::Min.raw()),
                    Existing(key_op),
                    Existing(value_op),
                ],
            ));
        }

        // Upgrade Objective-C Image Info Section. Removed the whitespce in the
        // section name so that llvm-lto will not complain about mismatching
        // module flags that is functionally the same.
        if id == "Objective-C Image Info Section"
            && let Some(value) = module.metadata_string_value(value_op)
        {
            // `Value->getString().split(ValueComp, " ")` keeps empty
            // components, and so does `str::split`, so both count at least
            // one; `!= 1` is "the value contains a space".
            if value.split(' ').count() != 1 {
                let new_value: String = value.split(' ').collect();
                changes.push(Replace(
                    index,
                    [Existing(behavior_op), Existing(key_op), Text(new_value)],
                ));
            }
        }

        // IRUpgrader turns a i32 type "Objective-C Garbage Collection" into i8
        // value. If the higher bits are set, it adds new module flag for swift
        // info.
        if id == "Objective-C Garbage Collection" {
            // Upstream reads a `ConstantAsMetadata` and then
            // `getUniqueInteger()`, which asserts for a constant that is not
            // an integer. There is no assertion to reproduce in a crate that
            // forbids runtime panics, so a non-integer constant is left alone
            // — the verifier is what rejects it.
            let Some((bits, value)) = module.metadata_constant_int_value(value_op) else {
                continue;
            };
            // `if (Type == Int8Ty) continue;`
            if bits == 8 {
                continue;
            }
            // `unsigned Val = ...getZExtValue()` truncates to 32 bits on the
            // assignment; the mask below is that truncation, spelled out.
            let val = value.limited_value(u64::MAX) & 0xffff_ffff;
            if (val & 0xff) != val {
                swift_version = Some(SwiftVersion {
                    abi: val_field(val, 0xff00, 8),
                    major: val_field(val, 0xff00_0000, 24),
                    minor: val_field(val, 0x00ff_0000, 16),
                });
            }
            changes.push(Replace(
                index,
                [
                    Integer(ModuleFlagBehavior::Error.raw()),
                    Existing(key_op),
                    Byte(byte_of(val & 0xff)),
                ],
            ));
        }

        if id == "amdgpu_code_object_version" {
            changes.push(Replace(
                index,
                [
                    Existing(behavior_op),
                    Text("amdhsa_code_object_version".into()),
                    Existing(value_op),
                ],
            ));
        }
    }

    // "Objective-C Class Properties" is recently added for Objective-C. We
    // upgrade ObjC bitcodes to contain a "Objective-C Class Properties" module
    // flag of value 0, so we can correclty downgrade this flag when trying to
    // link an ObjC bitcode without this module flag with an ObjC bitcode with
    // this module flag.
    if has_objc_flag && !has_class_properties {
        changes.push(Append([
            Integer(ModuleFlagBehavior::Override.raw()),
            Text("Objective-C Class Properties".into()),
            Integer(0),
        ]));
    }

    if let Some(swift) = swift_version {
        for (key, value) in [
            ("Swift ABI Version", Integer(swift.abi)),
            ("Swift Major Version", Byte(swift.major)),
            ("Swift Minor Version", Byte(swift.minor)),
        ] {
            changes.push(Append([
                Integer(ModuleFlagBehavior::Error.raw()),
                Text(key.into()),
                value,
            ]));
        }
    }

    changes
}

/// The three Swift fields `UpgradeModuleFlags` decodes out of a wide
/// `"Objective-C Garbage Collection"` value.
struct SwiftVersion {
    /// `SwiftABIVersion` — `uint32_t`, from bits 8..16.
    abi: u32,
    /// `SwiftMajorVersion` — `uint8_t`, from bits 24..32.
    major: u8,
    /// `SwiftMinorVersion` — `uint8_t`, from bits 16..24.
    minor: u8,
}

/// `(Val & mask) >> shift`, narrowed to the width upstream's local has. The
/// mask guarantees the narrowing, so the fallback branch is unreachable.
fn val_field<T>(val: u64, mask: u64, shift: u32) -> T
where
    T: TryFrom<u64>,
{
    T::try_from((val & mask) >> shift)
        .unwrap_or_else(|_| unreachable!("a masked byte/half-word always fits its field"))
}

/// `Val & 0xff` as the `uint8_t` the i8 constant takes.
fn byte_of(val: u64) -> u8 {
    u8::try_from(val).unwrap_or_else(|_| unreachable!("caller masked with 0xff"))
}

/// `mdconst::dyn_extract_or_null<ConstantInt>(Op->getOperand(0))` followed by
/// `getLimitedValue()`.
fn behavior_value(
    module: &crate::module::ModuleCore,
    behavior_op: MetadataId<StoredBrand>,
) -> Option<u64> {
    module
        .metadata_constant_int_value(behavior_op)
        .map(|(_, value)| value.limited_value(u64::MAX))
}

/// Convert legacy `!nvvm.annotations` entries into function attributes,
/// dropping every entry the conversion consumed and keeping the rest. Mirrors
/// `llvm::UpgradeNVVMAnnotations` (`llvm/lib/IR/AutoUpgrade.cpp`).
///
/// Nothing here is target-specific in the sense the AutoUpgrade milestone uses
/// the word: no intrinsic is rewritten and no target is consulted. The routine
/// reads one named metadata node and writes function attributes, which is why
/// it ports ahead of the intrinsic framework.
///
/// Four of upstream's `assert`/`cast` sites are reachable from malformed but
/// parseable input. Each is called out at its arm; in every case llvmkit
/// leaves the offending entry untouched rather than panicking, so a module
/// that would abort `llvm-as` round-trips here unchanged.
pub fn upgrade_nvvm_annotations<'ctx, B: ModuleBrand + 'ctx>(
    layout: &mut LayoutToken<'ctx, B>,
) -> IrResult<()> {
    let module = layout.module();
    module.core_ref().require_coherent()?;
    let name = NamedMetadataName::from_name("nvvm.annotations");
    // `NamedMDNode *NamedMD = M.getNamedMetadata("nvvm.annotations");
    //  if (!NamedMD) return;`
    let Some(named_md) = module.named_metadata(&name) else {
        return Ok(());
    };

    let mut new_nodes = Vec::new();
    // `SmallPtrSet<const MDNode *, 8> SeenNodes` — a `Vec` scan rather than a
    // set, matching the eight-element inline capacity upstream expects and
    // avoiding a `Hash` bound on the brand.
    let mut seen_nodes: Vec<MetadataId<B>> = Vec::new();
    let operands = module
        .named_metadata_get(named_md)
        .map_or_else(Vec::new, |node| node.operands().to_vec());

    for md in operands {
        // `if (!SeenNodes.insert(MD).second) continue;`
        if seen_nodes.contains(&md) {
            continue;
        }
        seen_nodes.push(md);

        // `for (MDNode *MD : NamedMD->operands())` is a `cast<MDNode>` on each
        // operand. Two upstream shapes collapse into this one `continue`: an
        // operand that is not an `MDNode` at all (the `cast` asserts), and one
        // that is a *specialized* node — `!DIBasicType(…)` and friends pass the
        // `cast` upstream, then take the `if (!GV) continue` arm two lines down
        // because operand 0 of such a node is never a `ConstantAsMetadata`.
        // Same observable answer, one step earlier.
        let Some(entry) = module.metadata_tuple_operands(md) else {
            continue;
        };
        // `MD->getOperand(0)` indexes an empty node out of bounds upstream.
        let Some(&global_op) = entry.first() else {
            continue;
        };
        // `auto *GV = mdconst::dyn_extract_or_null<GlobalValue>(MD->getOperand(0));
        //  if (!GV) continue;`
        let Some(global) = module.metadata_constant_global_value(global_op) else {
            continue;
        };
        // Every arm of `upgradeSingleNVVMAnnotation` opens with
        // `cast<Function>(GV)`, so an annotation on a global *variable* is an
        // upstream assertion rather than a defined answer. Here it upgrades
        // nothing, which rebuilds the entry verbatim — the `continue` above is
        // deliberately not reused, because that arm *drops* the entry and
        // dropping an annotation nobody upgraded would lose information.
        let function = FunctionValue::<'ctx, Dyn, B>::try_from(global).ok();

        // `SmallVector<Metadata *, 8> NewOperands{MD->getOperand(0)};`
        let mut new_operands = vec![global_op];
        // `for (unsigned j = 1, je = MD->getNumOperands(); j < je; j += 2)`,
        // which reads `j + 1` under the `assert((MD->getNumOperands() % 2) == 1)`
        // just above it. The bound is `j + 1 < je` here so an even-length node
        // stops one pair early instead of reading past the end.
        let mut j = 1;
        while j + 1 < entry.len() {
            let key_op = entry[j];
            let value_op = entry[j + 1];
            // `MDString *K = cast<MDString>(MD->getOperand(j));` — a
            // non-string key asserts upstream; here it upgrades nothing, so
            // the pair survives into the rebuilt node.
            let upgraded = if let Some(function) = function
                && let Some(key) = module.metadata_string_value(key_op)
            {
                upgrade_single_nvvm_annotation(layout, function, &key, value_op)?
            } else {
                false
            };
            // `if (!Upgraded) NewOperands.append({K, V});`
            if !upgraded {
                new_operands.push(key_op);
                new_operands.push(value_op);
            }
            j += 2;
        }

        // `if (NewOperands.size() > 1) NewNodes.push_back(MDNode::get(...));`
        if new_operands.len() > 1 {
            new_nodes.push(new_operands);
        }
    }

    // `NamedMD->clearOperands(); for (MDNode *N : NewNodes) NamedMD->addOperand(N);`
    layout.replace_named_metadata_tuples(named_md, new_nodes)
}

/// `true` when `s` is one of the three dimension suffixes. Mirrors `isXYZ`
/// (`llvm/lib/IR/AutoUpgrade.cpp`).
fn is_xyz(s: &str) -> bool {
    s == "x" || s == "y" || s == "z"
}

/// Convert one `key`/`value` pair of an `!nvvm.annotations` entry into a
/// function attribute, answering whether it was consumed. Mirrors
/// `upgradeSingleNVVMAnnotation` (`llvm/lib/IR/AutoUpgrade.cpp`).
///
/// `GV` is already narrowed to a function: see the caller.
fn upgrade_single_nvvm_annotation<'ctx, B: ModuleBrand + 'ctx>(
    layout: &mut LayoutToken<'ctx, B>,
    function: FunctionValue<'ctx, Dyn, B>,
    key: &str,
    value: MetadataId<B>,
) -> IrResult<bool> {
    let module = layout.module();
    // `StringRef K` is `consume_front`ed in place by the three suffix arms
    // below, so a later arm sees whatever an earlier one left behind — that is
    // upstream's own behaviour, not an accident: `"maxntidw"` reaches the
    // `reqntid` test as `"w"`.
    let mut k = key;

    if k == "kernel" {
        // `if (!mdconst::extract<ConstantInt>(V)->isZero())`.
        let Some(v) = constant_int(module, value) else {
            return Ok(false);
        };
        if !v.is_zero() {
            layout
                .globals()
                .edit_function(function.id())?
                .set_calling_conv(CallingConv::PTX_KERNEL)?;
        }
        return Ok(true);
    }
    if k == "align" {
        // V is a bitfeild specifying two 16-bit values. The alignment value is
        // specfied in low 16-bits, The index is specified in the high bits. For
        // the index, 0 indicates the return value while higher values correspond
        // to each parameter (idx = param + 1).
        let Some(align_idx_value_pair) = constant_u64(module, value) else {
            return Ok(false);
        };
        // `const unsigned Idx = (AlignIdxValuePair >> 16);` — the C++ narrowing
        // to `unsigned` is spelled as the mask it performs.
        let index = align_idx_value_pair >> 16 & 0xFFFF_FFFF;
        let stack_align = align_idx_value_pair & 0xFFFF;
        // `Align(V)` asserts `V > 0 && isPowerOf2_64(V)`, and
        // `AttrBuilder::addStackAlignmentAttr` asserts `*Align <= 0x100`. A
        // pair that violates any of the three is left unconverted.
        if stack_align == 0 || !stack_align.is_power_of_two() || stack_align > 0x100 {
            return Ok(false);
        }
        let attr = Attribute::<B>::int(AttrKind::StackAlignment, stack_align)
            .unwrap_or_else(|| unreachable!("StackAlignment is an integer-flavoured kind"));
        layout
            .globals()
            .edit_function(function.id())?
            .add_attribute(attribute_index(index), attr)?;
        return Ok(true);
    }
    if k == "maxclusterrank" || k == "cluster_max_blocks" {
        let Some(cv) = constant_u64(module, value) else {
            return Ok(false);
        };
        layout
            .globals()
            .edit_function(function.id())?
            .set_string_attribute(AttrIndex::Function, "nvvm.maxclusterrank", cv.to_string())?;
        return Ok(true);
    }
    if k == "minctasm" {
        let Some(cv) = constant_u64(module, value) else {
            return Ok(false);
        };
        layout
            .globals()
            .edit_function(function.id())?
            .set_string_attribute(AttrIndex::Function, "nvvm.minctasm", cv.to_string())?;
        return Ok(true);
    }
    if k == "maxnreg" {
        let Some(cv) = constant_u64(module, value) else {
            return Ok(false);
        };
        layout
            .globals()
            .edit_function(function.id())?
            .set_string_attribute(AttrIndex::Function, "nvvm.maxnreg", cv.to_string())?;
        return Ok(true);
    }
    if let Some(rest) = k.strip_prefix("maxntid") {
        k = rest;
        if is_xyz(k) {
            return upgrade_nvvm_fn_vector_attr(layout, "nvvm.maxntid", k, function, value);
        }
    }
    if let Some(rest) = k.strip_prefix("reqntid") {
        k = rest;
        if is_xyz(k) {
            return upgrade_nvvm_fn_vector_attr(layout, "nvvm.reqntid", k, function, value);
        }
    }
    if let Some(rest) = k.strip_prefix("cluster_dim_") {
        k = rest;
        if is_xyz(k) {
            return upgrade_nvvm_fn_vector_attr(layout, "nvvm.cluster_dim", k, function, value);
        }
    }
    if k == "grid_constant" {
        // `cast<MDNode>(V)->operands()` — a non-node operand asserts upstream.
        let Some(indices) = module.metadata_tuple_operands(value) else {
            return Ok(false);
        };
        let mut edit = layout.globals().edit_function(function.id())?;
        for op in indices {
            // For some reason, the index is 1-based in the metadata. Good thing
            // we're able to auto-upgrade it!
            let Some(one_based) = constant_u64(module, op) else {
                return Ok(false);
            };
            // `getZExtValue() - 1` wraps on a `0` index upstream and names a
            // parameter that cannot exist; the pair is skipped instead.
            let Some(index) = one_based.checked_sub(1) else {
                continue;
            };
            let attr = Attribute::<B>::string("nvvm.grid_constant", "");
            edit.add_attribute(AttrIndex::Param(narrow(index)), attr)?;
        }
        return Ok(true);
    }

    Ok(false)
}

/// Merge one dimension into a comma-separated three-vector function attribute.
/// Mirrors `upgradeNVVMFnVectorAttr` (`llvm/lib/IR/AutoUpgrade.cpp`), with a
/// `bool` result standing in for the `mdconst::extract` assertion its `void`
/// signature relies on.
fn upgrade_nvvm_fn_vector_attr<'ctx, B: ModuleBrand + 'ctx>(
    layout: &mut LayoutToken<'ctx, B>,
    attr: &str,
    dim: &str,
    function: FunctionValue<'ctx, Dyn, B>,
    value: MetadataId<B>,
) -> IrResult<bool> {
    let module = layout.module();
    // `constexpr StringLiteral DefaultValue = "1";`
    const DEFAULT_VALUE: &str = "1";
    let mut vect3 = [
        DEFAULT_VALUE.to_owned(),
        DEFAULT_VALUE.to_owned(),
        DEFAULT_VALUE.to_owned(),
    ];
    let mut length = 0usize;

    // `if (F->hasFnAttribute(Attr))` plus the `getValueAsString()` that
    // follows: one lookup here, because the miss and the value are one
    // `Option`.
    if let Some(existing) = function.function_string_attribute(attr) {
        // We expect the existing attribute to have the form "x[,y[,z]]". Here
        // we parse these elements placing them into Vect3
        let mut s = existing.as_str();
        while length < 3 && !s.is_empty() {
            // `auto [Part, Rest] = S.split(',')` leaves `Rest` empty when the
            // separator is absent, which is what ends the loop.
            let (part, rest) = s.split_once(',').unwrap_or((s, ""));
            // `StringRef::trim()` strips the ASCII whitespace set
            // `" \t\n\v\f\r"`; `str::trim` strips Unicode whitespace, a
            // superset that coincides on every value NVVM emits.
            vect3[length] = part.trim().to_owned();
            s = rest;
            length += 1;
        }
    }

    // `const unsigned Dim = DimC - 'x'; assert(Dim < 3 && "Unexpected dim char");`
    let dim = match dim {
        "x" => 0,
        "y" => 1,
        "z" => 2,
        _ => unreachable!("isXYZ has already established the dimension suffix"),
    };

    // `const uint64_t VInt = mdconst::extract<ConstantInt>(V)->getZExtValue();`
    let Some(v_int) = constant_u64(module, value) else {
        return Ok(false);
    };

    // `const std::string VStr = llvm::utostr(VInt); Vect3[Dim] = VStr;`
    vect3[dim] = v_int.to_string();
    length = length.max(dim + 1);

    // `const std::string NewAttr = llvm::join(ArrayRef(Vect3, Length), ",");
    //  F->addFnAttr(Attr, NewAttr);`
    let new_attr = vect3[..length].join(",");
    layout
        .globals()
        .edit_function(function.id())?
        .set_string_attribute(AttrIndex::Function, attr, new_attr)?;
    Ok(true)
}

/// `mdconst::extract<ConstantInt>(V)`, whose failure upstream is an assertion.
fn constant_int<'ctx, B: ModuleBrand + 'ctx>(
    module: &'ctx Module<B, Unverified>,
    id: MetadataId<B>,
) -> Option<ApInt> {
    module.metadata_constant_int_value(id).map(|(_, v)| v)
}

/// `mdconst::extract<ConstantInt>(V)->getZExtValue()`, whose own assertion is
/// `getActiveBits() <= 64`.
fn constant_u64<'ctx, B: ModuleBrand + 'ctx>(
    module: &'ctx Module<B, Unverified>,
    id: MetadataId<B>,
) -> Option<u64> {
    constant_int(module, id)
        .as_ref()
        .and_then(ApInt::try_zext_u64)
}

/// `Function::addAttributeAtIndex`'s `unsigned Idx`, in llvmkit's spelling:
/// `AttributeList::ReturnIndex` is `0` and `FirstArgIndex` is `1`, so a
/// non-zero index names parameter `Idx - 1`.
fn attribute_index(index: u64) -> AttrIndex {
    match index.checked_sub(1) {
        None => AttrIndex::Return,
        Some(param) => AttrIndex::Param(narrow(param)),
    }
}

/// The implicit `uint64_t` → `unsigned` narrowing at
/// `Function::addParamAttr(unsigned, Attribute)`, spelled as the mask it is.
fn narrow(value: u64) -> u32 {
    u32::try_from(value & 0xFFFF_FFFF)
        .unwrap_or_else(|_| unreachable!("a value masked to 32 bits fits a u32"))
}

/// Canonicalise Objective-C category-list section names by removing the
/// spaces around their commas. Mirrors `llvm::UpgradeSectionAttributes`
/// (`llvm/lib/IR/AutoUpgrade.cpp`).
///
/// Upstream walks `M.globals()` only — functions carry sections too, and are
/// deliberately not visited.
pub fn upgrade_section_attributes<B: ModuleBrand>(layout: &mut LayoutToken<'_, B>) -> IrResult<()> {
    for global in layout.module().globals()? {
        // `if (!GV.hasSection()) continue;`
        let Some(section) = global.section() else {
            continue;
        };
        if !section.starts_with("__DATA, __objc_catlist") {
            continue;
        }
        // __DATA, __objc_catlist, regular, no_dead_strip
        // __DATA,__objc_catlist,regular,no_dead_strip
        layout
            .globals()
            .edit_global(global.id())?
            .set_section(trim_spaces(&section))?;
    }
    Ok(())
}

/// `UpgradeSectionAttributes`'s `TrimSpaces` lambda: split on `,`, trim each
/// component, and rejoin with `,`.
///
/// `StringRef::trim()` strips the ASCII whitespace set `" \t\n\v\f\r"`;
/// `str::trim` strips Unicode whitespace, a superset that coincides on every
/// section name a Mach-O toolchain emits.
fn trim_spaces(section: &str) -> String {
    section
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(",")
}

/// Rewrite a scalar-format TBAA tag into the struct-path-aware format,
/// answering `tag` itself when it already is one (or is too malformed to
/// classify). Mirrors `llvm::UpgradeTBAANode` (`llvm/lib/IR/AutoUpgrade.cpp`).
///
/// The three shapes, in upstream's order:
///
/// * zero operands — invalid, returned unchanged so the verifier reports it;
/// * first operand is an `MDNode` and there are at least three operands —
///   already struct-path aware;
/// * three operands — `!{ !{name, parent}, !{name, parent}, i64 0, const }`;
/// * anything else — `!{ tag, tag, i64 0 }`.
pub fn upgrade_tbaa_node<'ctx, B: ModuleBrand + 'ctx>(
    layout: &mut LayoutToken<'ctx, B>,
    tag: MetadataId<B>,
) -> IrResult<MetadataId<B>> {
    let tag = tag.into_stored(layout.module().id())?;
    upgrade_tbaa(layout, tag, None).map(MetadataId::from_stored)
}

/// Upgrade an instruction's current TBAA tag. As in LLParser's
/// validateEndOfModule, a missing or current tag is left alone. Register the
/// new nodes and attach the result under the same pending edit.
pub fn upgrade_tbaa_attachment<'ctx, B: ModuleBrand + 'ctx>(
    layout: &mut LayoutToken<'ctx, B>,
    instruction: ValueId<B>,
) -> IrResult<()> {
    let instruction = InstructionView::try_from(layout.module().resolve(instruction)?)?;
    let Some(tag) = instruction
        .metadata_stored()
        .get(&MetadataAttachmentKind::Tbaa)
    else {
        return Ok(());
    };
    upgrade_tbaa(layout, tag, Some(instruction))?;
    Ok(())
}

fn upgrade_tbaa<'ctx, B: ModuleBrand + 'ctx>(
    layout: &mut LayoutToken<'ctx, B>,
    tag: MetadataId<StoredBrand>,
    instruction: Option<InstructionView<'ctx, B>>,
) -> IrResult<MetadataId<StoredBrand>> {
    let module = layout.module();
    let core = module.core_ref();
    core.require_coherent()?;
    let Some(operands) = core.metadata_tuple_operands(tag) else {
        return Ok(tag);
    };
    if operands.is_empty()
        || (operands.len() >= 3 && core.metadata_tuple_operands(operands[0]).is_some())
    {
        return Ok(tag);
    }

    let edit = layout.publication_authority().begin_semantic_edit()?;
    let zero = module.i64_type().const_zero().slot_trusting_same_module();
    let zero = edit.push_metadata(MetadataKind::Constant(ValueId::from_raw(core.id(), zero)));
    let tuple = |operands| {
        edit.push_metadata(MetadataKind::Tuple {
            distinct: false,
            operands,
        })
    };
    let updated = if let [name, parent, constant] = operands.as_slice() {
        let scalar_type = tuple(vec![*name, *parent]);
        tuple(vec![scalar_type, scalar_type, zero, *constant])
    } else {
        tuple(vec![tag, tag, zero])
    };
    if let Some(instruction) = instruction {
        instruction.set_metadata_in(&edit, MetadataAttachmentKind::Tbaa, updated);
    }
    edit.complete();
    Ok(updated)
}
