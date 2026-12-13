//! LLVM intrinsics, backed by tables `llvmkit-tablegen` generates from the
//! vendored `Intrinsics*.td` files at build time.
//!
//! The generated tables give every intrinsic's ID, name and IIT type-signature
//! descriptors. This module decodes those descriptors into function types and
//! matches a signature against them, as `llvm/lib/IR/Intrinsics.cpp`'s
//! `getIntrinsicInfoTableEntries`, `DecodeFixedType` and `matchIntrinsicType`
//! do, and keeps the smaller semantic subset (`IntrinsicSemantic`) the analyses
//! and the verifier read.
use core::num::NonZeroU32;

use crate::Branded;
use crate::addr_space::{AddressSpace, address_space};
use crate::attributes::{
    AttrIndex, AttrKind, Attribute, AttributeStorage, CaptureInfo, MemoryEffects,
};
use crate::capability::{Capability, CapabilityOf, ModuleState, Mutable};
use crate::derived_types::FunctionType;
use crate::error::{IrError, IrResult, TargetExtParameterRule};
use crate::module::{Module, ModuleBrand, ModuleId, ModuleRef};
use crate::r#type::{MAX_INT_BITS, MIN_INT_BITS, Type, TypeData, TypeSlot, TypeSlotAccess};
use crate::type_components::lanes;
use crate::value::{Value, ValueKindData};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IntrinsicId(NonZeroU32);

/// An intrinsic's identity together with its overload types. `C` is the
/// [`Capability`] of those type handles (D8), so a descriptor read off a
/// [`ReadOnly`](crate::ReadOnly) function is itself `ReadOnly`.
#[derive(Branded)]
#[branded(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IntrinsicDescriptor<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: IntrinsicId,
    overloads: Box<[Type<'ctx, B, C>]>,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for IntrinsicDescriptor<'_, B, C> {
    type Capability = C;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IntrinsicFunctionData {
    pub id: IntrinsicId,
    pub overloads: Box<[TypeSlot]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IntrinsicNameResolution {
    NonIntrinsic,
    UnknownIntrinsic,
    Known(IntrinsicId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinaryIntrinsic {
    Fshl,
    Fshr,
    Umax,
    Umin,
    Smax,
    Smin,
    UaddSat,
    UsubSat,
    SaddSat,
    SsubSat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum IntrinsicSemantic {
    LifetimeStart,
    LifetimeEnd,
    Memcpy,
    Memmove,
    Memset,
    Expect,
    Trap,
    Donothing,
    ReadCycleCounter,
    ReadRegister,
    WriteRegister,
    Assume,
    Abs,
    Bswap,
    BitReverse,
    Ctlz,
    Cttz,
    Ctpop,
    Fshl,
    Fshr,
    Umax,
    Umin,
    Smax,
    Smin,
    UaddSat,
    UsubSat,
    SaddSat,
    SsubSat,
    VectorReduceAdd,
    PtrMask,
    Vscale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IntrinsicRecord {
    pub enum_name: &'static str,
    pub base_name: &'static str,
    family: IntrinsicFamily,
    pub target_prefix: &'static str,
    pub is_overloaded: bool,
    pub iit_table_index: u32,
    pub fn_attrs: IntrinsicFnAttrs,
    pub arg_attrs: &'static [IntrinsicIndexedAttr],
    pub memory_effects: MemoryEffects,
    pub clang_builtin: Option<&'static str>,
    pub ms_builtin: Option<&'static str>,
    pub pretty_print: &'static [PrettyPrintArg],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IntrinsicFamily {
    ConstrainedFloatingPoint,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IntrinsicTargetSet {
    pub prefix: &'static str,
    pub offset: u32,
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IntrinsicFnAttrs {
    pub no_unwind: bool,
    pub no_return: bool,
    pub no_callback: bool,
    pub no_sync: bool,
    pub no_free: bool,
    pub will_return: bool,
    pub cold: bool,
    pub no_duplicate: bool,
    pub no_merge: bool,
    pub commutative: bool,
    pub convergent: bool,
    pub speculatable: bool,
    pub strict_fp: bool,
    pub no_create_undef_or_poison: bool,
    pub has_side_effects: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IntrinsicIndexedAttr {
    pub index: u32,
    pub attr: IntrinsicArgAttr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum IntrinsicArgAttr {
    NoCapture,
    NoAlias,
    NoUndef,
    NonNull,
    Returned,
    ReadOnly,
    WriteOnly,
    ReadNone,
    ImmArg,
    Alignment(u64),
    Dereferenceable(u64),
    Range { lower: i64, upper: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PrettyPrintArg {
    pub arg_index: u32,
    pub name: &'static str,
    pub printer: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IntrinsicSampleOverload {
    pub raw_id: u32,
    pub overloads: &'static [IntrinsicSampleType],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum IntrinsicSampleType {
    Int(u32),
    Float(&'static str),
    Pointer(u32),
    FixedVector {
        lanes: u32,
        element: &'static IntrinsicSampleType,
    },
}

static INVALID_INTRINSIC_RECORD: IntrinsicRecord = IntrinsicRecord {
    family: IntrinsicFamily::Other,
    enum_name: "invalid",
    base_name: "llvm.invalid",
    target_prefix: "",
    is_overloaded: false,
    iit_table_index: 0,
    fn_attrs: IntrinsicFnAttrs {
        no_unwind: false,
        no_return: false,
        no_callback: false,
        no_sync: false,
        no_free: false,
        will_return: false,
        cold: false,
        no_duplicate: false,
        no_merge: false,
        commutative: false,
        convergent: false,
        speculatable: false,
        strict_fp: false,
        no_create_undef_or_poison: false,
        has_side_effects: false,
    },
    arg_attrs: &[],
    memory_effects: MemoryEffects::create_from_int_value(0),
    clang_builtin: None,
    ms_builtin: None,
    pretty_print: &[],
};

mod generated {
    use super::{
        IntrinsicArgAttr, IntrinsicFamily, IntrinsicFnAttrs, IntrinsicIndexedAttr, IntrinsicRecord,
        IntrinsicSampleOverload, IntrinsicSampleType, IntrinsicTargetSet, MemoryEffects,
        PrettyPrintArg,
    };

    include!(concat!(env!("OUT_DIR"), "/intrinsics_generated.rs"));
}

// Reachability anchors for generated data that is typechecked in this step and
// consumed by the full IIT decoder in the next step. Keeping these references
// avoids dead-code warnings without relaxing lints or editing generated.rs.
const _: IntrinsicArgAttr = IntrinsicArgAttr::Dereferenceable(0);
const _: IntrinsicSampleType = IntrinsicSampleType::Int(0);
const _: IntrinsicSampleType = IntrinsicSampleType::Float("f32");
const _: IntrinsicSampleType = IntrinsicSampleType::Pointer(0);
const _: IntrinsicSampleType = IntrinsicSampleType::FixedVector {
    lanes: 1,
    element: &IntrinsicSampleType::Int(0),
};
const _: IntrinsicSampleOverload = IntrinsicSampleOverload {
    raw_id: 0,
    overloads: &[],
};
const _: u8 = generated::IIT_WASM_EXNREF;

fn generated_table_anchor() -> usize {
    generated::IIT_TABLE
        .len()
        .saturating_add(generated::IIT_LONG_ENCODING_TABLE.len())
        .saturating_add(generated::SAMPLE_OVERLOADS.len())
        .saturating_add(usize::from(generated::IIT_WASM_EXNREF))
}

pub fn resolve_intrinsic_name(name: &str) -> IntrinsicNameResolution {
    IntrinsicId::resolve_name(name)
}

pub fn descriptor_for_callee<'ctx, B, C>(
    callee: Value<'ctx, B, C>,
) -> Option<IntrinsicDescriptor<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: crate::capability::Capability,
{
    let ValueKindData::Function(function) = &callee.data().kind else {
        return None;
    };
    // The overload types are minted on the callee's own reference, at its
    // capability (R12).
    let module = callee.module;
    if let Some(data) = function.intrinsic.borrow().as_ref() {
        let overloads = data
            .overloads
            .iter()
            .map(|id| Type::new(*id, module))
            .collect::<Box<[_]>>();
        return IntrinsicDescriptor::new(data.id, overloads).ok();
    }
    let name = callee.name().unwrap_or_default();
    let id = IntrinsicId::lookup(&name)?;
    let descriptor = descriptor_for_name(module, id, &name).ok()?;
    let expected = descriptor.function_type_ref(module).ok()?;
    (expected.as_type().slot_trusting_same_module() == function.signature).then_some(descriptor)
}

pub(crate) fn semantic_for_callee<'ctx, B, C>(
    callee: Value<'ctx, B, C>,
) -> Option<IntrinsicSemantic>
where
    B: ModuleBrand + 'ctx,
    C: crate::capability::Capability,
{
    let descriptor = descriptor_for_callee(callee)?;
    descriptor.id.semantic_kind()
}

const fn checked_intrinsic_id(raw: u32) -> IntrinsicId {
    let Some(raw) = NonZeroU32::new(raw) else {
        panic!("generated intrinsic id constants are nonzero");
    };
    IntrinsicId(raw)
}

impl IntrinsicId {
    /// The placement rule of LLVM's `Verifier::visitIntrinsicCall`.
    pub(super) fn requires_first_instruction(self) -> bool {
        self == Self::CALLBR_LANDINGPAD
    }

    pub const LIFETIME_START: Self = checked_intrinsic_id(generated::SEMANTIC_LIFETIME_START);
    pub const LIFETIME_END: Self = checked_intrinsic_id(generated::SEMANTIC_LIFETIME_END);
    pub const MEMCPY: Self = checked_intrinsic_id(generated::SEMANTIC_MEMCPY);
    pub const MEMMOVE: Self = checked_intrinsic_id(generated::SEMANTIC_MEMMOVE);
    pub const MEMSET: Self = checked_intrinsic_id(generated::SEMANTIC_MEMSET);
    pub const EXPECT: Self = checked_intrinsic_id(generated::SEMANTIC_EXPECT);
    pub const TRAP: Self = checked_intrinsic_id(generated::SEMANTIC_TRAP);
    pub const DONOTHING: Self = checked_intrinsic_id(generated::SEMANTIC_DONOTHING);
    pub const READCYCLECOUNTER: Self = checked_intrinsic_id(generated::SEMANTIC_READCYCLECOUNTER);
    pub const READ_REGISTER: Self = checked_intrinsic_id(generated::SEMANTIC_READ_REGISTER);
    pub const WRITE_REGISTER: Self = checked_intrinsic_id(generated::SEMANTIC_WRITE_REGISTER);
    pub const ASSUME: Self = checked_intrinsic_id(generated::SEMANTIC_ASSUME);
    pub(crate) const THREADLOCAL_ADDRESS: Self =
        checked_intrinsic_id(generated::SEMANTIC_THREADLOCAL_ADDRESS);
    pub const FAKE_USE: Self = checked_intrinsic_id(generated::SEMANTIC_FAKE_USE);
    pub(crate) const ALLOW_RUNTIME_CHECK: Self =
        checked_intrinsic_id(generated::SEMANTIC_ALLOW_RUNTIME_CHECK);
    pub(crate) const ALLOW_UBSAN_CHECK: Self =
        checked_intrinsic_id(generated::SEMANTIC_ALLOW_UBSAN_CHECK);
    pub(crate) const DBG_LABEL: Self = checked_intrinsic_id(generated::SEMANTIC_DBG_LABEL);
    pub(crate) const EXPERIMENTAL_GUARD: Self =
        checked_intrinsic_id(generated::SEMANTIC_EXPERIMENTAL_GUARD);
    /// The deoptimization intrinsic recognized by CFG and debug passes.
    pub const EXPERIMENTAL_DEOPTIMIZE: Self =
        checked_intrinsic_id(generated::SEMANTIC_EXPERIMENTAL_DEOPTIMIZE);
    pub(crate) const WASM_TRUNC_SIGNED: Self =
        checked_intrinsic_id(generated::SEMANTIC_WASM_TRUNC_SIGNED);
    pub(crate) const WASM_TRUNC_UNSIGNED: Self =
        checked_intrinsic_id(generated::SEMANTIC_WASM_TRUNC_UNSIGNED);
    pub(crate) const PTRAUTH_AUTH: Self = checked_intrinsic_id(generated::SEMANTIC_PTRAUTH_AUTH);
    pub(crate) const PTRAUTH_RESIGN: Self =
        checked_intrinsic_id(generated::SEMANTIC_PTRAUTH_RESIGN);
    pub(crate) const STACKSAVE: Self = checked_intrinsic_id(generated::SEMANTIC_STACKSAVE);
    pub(crate) const LAUNDER_INVARIANT_GROUP: Self =
        checked_intrinsic_id(generated::SEMANTIC_LAUNDER_INVARIANT_GROUP);
    pub(crate) const EXPERIMENTAL_NOALIAS_SCOPE_DECL: Self =
        checked_intrinsic_id(generated::SEMANTIC_EXPERIMENTAL_NOALIAS_SCOPE_DECL);
    pub(crate) const PSEUDOPROBE: Self = checked_intrinsic_id(generated::SEMANTIC_PSEUDOPROBE);
    pub const ABS: Self = checked_intrinsic_id(generated::SEMANTIC_ABS);
    pub const BSWAP: Self = checked_intrinsic_id(generated::SEMANTIC_BSWAP);
    pub const BITREVERSE: Self = checked_intrinsic_id(generated::SEMANTIC_BITREVERSE);
    pub const CTLZ: Self = checked_intrinsic_id(generated::SEMANTIC_CTLZ);
    pub const CTTZ: Self = checked_intrinsic_id(generated::SEMANTIC_CTTZ);
    pub const CTPOP: Self = checked_intrinsic_id(generated::SEMANTIC_CTPOP);
    pub const FSHL: Self = checked_intrinsic_id(generated::SEMANTIC_FSHL);
    pub const FSHR: Self = checked_intrinsic_id(generated::SEMANTIC_FSHR);
    pub const UADD_SAT: Self = checked_intrinsic_id(generated::SEMANTIC_UADD_SAT);
    pub const USUB_SAT: Self = checked_intrinsic_id(generated::SEMANTIC_USUB_SAT);
    pub const SADD_SAT: Self = checked_intrinsic_id(generated::SEMANTIC_SADD_SAT);
    pub const SSUB_SAT: Self = checked_intrinsic_id(generated::SEMANTIC_SSUB_SAT);
    pub const UMIN: Self = checked_intrinsic_id(generated::SEMANTIC_UMIN);
    pub const UMAX: Self = checked_intrinsic_id(generated::SEMANTIC_UMAX);
    pub const SMIN: Self = checked_intrinsic_id(generated::SEMANTIC_SMIN);
    pub const SMAX: Self = checked_intrinsic_id(generated::SEMANTIC_SMAX);
    pub const VECTOR_REDUCE_ADD: Self = checked_intrinsic_id(generated::SEMANTIC_VECTOR_REDUCE_ADD);
    pub const PTRMASK: Self = checked_intrinsic_id(generated::SEMANTIC_PTRMASK);
    pub const VSCALE: Self = checked_intrinsic_id(generated::SEMANTIC_VSCALE);

    /// `Intrinsic::call_preallocated_setup`, read by
    /// `Verifier::visitCallBase`'s `"preallocated"` operand-bundle arm.
    pub(crate) const CALL_PREALLOCATED_SETUP: Self =
        checked_intrinsic_id(generated::SEMANTIC_CALL_PREALLOCATED_SETUP);

    /// The two intrinsics `Verifier::visitCallBrInst`'s non-inline-asm arm
    /// names: `Intrinsic::amdgcn_kill` is the `switch`'s only case, and
    /// `Intrinsic::amdgcn_unreachable` is what its indirect destination may
    /// call instead of holding an `unreachable`. Crate-internal, for the same
    /// reason the ObjC ARC ids are: they spell one routine, not a catalogue.
    pub(crate) const AMDGCN_KILL: Self = checked_intrinsic_id(generated::SEMANTIC_AMDGCN_KILL);
    pub(crate) const AMDGCN_UNREACHABLE: Self =
        checked_intrinsic_id(generated::SEMANTIC_AMDGCN_UNREACHABLE);

    /// `Intrinsic::callbr_landingpad`, the one `case` of
    /// `Verifier::visitIntrinsicCall`'s per-intrinsic `switch` that is ported.
    pub(crate) const CALLBR_LANDINGPAD: Self =
        checked_intrinsic_id(generated::SEMANTIC_CALLBR_LANDINGPAD);

    /// `Intrinsic::sshl_sat` and `Intrinsic::ushl_sat`, the second case of
    /// `canCreateUndefOrPoison`'s intrinsic `switch` (`ValueTracking.cpp`).
    pub(crate) const SSHL_SAT: Self = checked_intrinsic_id(generated::SEMANTIC_SSHL_SAT);
    pub(crate) const USHL_SAT: Self = checked_intrinsic_id(generated::SEMANTIC_USHL_SAT);

    /// The intrinsics `Instruction::isVolatile`'s `case Instruction::Call:` arm
    /// names (`Instruction.cpp`): `MemIntrinsic::classof`'s two `inline`
    /// cases, beside [`Self::MEMCPY`], [`Self::MEMMOVE`] and [`Self::MEMSET`],
    /// and the two matrix intrinsics whose volatile flag it reads.
    pub(crate) const MEMCPY_INLINE: Self = checked_intrinsic_id(generated::SEMANTIC_MEMCPY_INLINE);
    pub(crate) const MEMSET_INLINE: Self = checked_intrinsic_id(generated::SEMANTIC_MEMSET_INLINE);
    pub(crate) const MATRIX_COLUMN_MAJOR_LOAD: Self =
        checked_intrinsic_id(generated::SEMANTIC_MATRIX_COLUMN_MAJOR_LOAD);
    pub(crate) const MATRIX_COLUMN_MAJOR_STORE: Self =
        checked_intrinsic_id(generated::SEMANTIC_MATRIX_COLUMN_MAJOR_STORE);

    /// The ObjC ARC intrinsics named by `IntrinsicInst::mayLowerToFunctionCall`
    /// and `Verifier::verifyAttachedCallBundle`. Crate-internal: they exist to
    /// spell those two routines, not as a public intrinsic catalogue.
    pub(crate) const OBJC_AUTORELEASE: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_AUTORELEASE);
    pub(crate) const OBJC_AUTORELEASEPOOLPOP: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_AUTORELEASEPOOLPOP);
    pub(crate) const OBJC_AUTORELEASEPOOLPUSH: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_AUTORELEASEPOOLPUSH);
    pub(crate) const OBJC_AUTORELEASERETURNVALUE: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_AUTORELEASERETURNVALUE);
    pub(crate) const OBJC_COPYWEAK: Self = checked_intrinsic_id(generated::SEMANTIC_OBJC_COPYWEAK);
    pub(crate) const OBJC_DESTROYWEAK: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_DESTROYWEAK);
    pub(crate) const OBJC_INITWEAK: Self = checked_intrinsic_id(generated::SEMANTIC_OBJC_INITWEAK);
    pub(crate) const OBJC_LOADWEAK: Self = checked_intrinsic_id(generated::SEMANTIC_OBJC_LOADWEAK);
    pub(crate) const OBJC_LOADWEAKRETAINED: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_LOADWEAKRETAINED);
    pub(crate) const OBJC_MOVEWEAK: Self = checked_intrinsic_id(generated::SEMANTIC_OBJC_MOVEWEAK);
    pub(crate) const OBJC_RELEASE: Self = checked_intrinsic_id(generated::SEMANTIC_OBJC_RELEASE);
    pub(crate) const OBJC_RETAIN: Self = checked_intrinsic_id(generated::SEMANTIC_OBJC_RETAIN);
    pub(crate) const OBJC_RETAINAUTORELEASE: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_RETAINAUTORELEASE);
    pub(crate) const OBJC_RETAINAUTORELEASERETURNVALUE: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_RETAINAUTORELEASERETURNVALUE);
    pub(crate) const OBJC_RETAINAUTORELEASEDRETURNVALUE: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_RETAINAUTORELEASEDRETURNVALUE);
    pub(crate) const OBJC_RETAINBLOCK: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_RETAINBLOCK);
    pub(crate) const OBJC_STORESTRONG: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_STORESTRONG);
    pub(crate) const OBJC_STOREWEAK: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_STOREWEAK);
    pub(crate) const OBJC_UNSAFECLAIMAUTORELEASEDRETURNVALUE: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_UNSAFECLAIMAUTORELEASEDRETURNVALUE);
    pub(crate) const OBJC_RETAINEDOBJECT: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_RETAINEDOBJECT);
    pub(crate) const OBJC_UNRETAINEDOBJECT: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_UNRETAINEDOBJECT);
    pub(crate) const OBJC_UNRETAINEDPOINTER: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_UNRETAINEDPOINTER);
    pub(crate) const OBJC_RETAIN_AUTORELEASE: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_RETAIN_AUTORELEASE);
    pub(crate) const OBJC_SYNC_ENTER: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_SYNC_ENTER);
    pub(crate) const OBJC_SYNC_EXIT: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_SYNC_EXIT);
    pub(crate) const OBJC_CLAIMAUTORELEASEDRETURNVALUE: Self =
        checked_intrinsic_id(generated::SEMANTIC_OBJC_CLAIMAUTORELEASEDRETURNVALUE);

    pub fn lookup(name: &str) -> Option<Self> {
        let _ = generated_table_anchor();
        let target_set = target_set_for_name(name)?;
        lookup_in_target_set(name, target_set)
    }

    pub fn resolve_name(name: &str) -> IntrinsicNameResolution {
        if !name.starts_with("llvm.") {
            return IntrinsicNameResolution::NonIntrinsic;
        }
        match Self::lookup(name) {
            Some(id) => IntrinsicNameResolution::Known(id),
            None => IntrinsicNameResolution::UnknownIntrinsic,
        }
    }
    pub fn all() -> impl ExactSizeIterator<Item = Self> {
        (1..generated::NUM_INTRINSICS).map(|raw| {
            let Some(id) = Self::from_raw(raw) else {
                unreachable!("generated intrinsic id iterator stays within generated bounds");
            };
            id
        })
    }

    pub const fn raw(self) -> u32 {
        self.0.get()
    }

    pub fn enum_name(self) -> &'static str {
        self.record().enum_name
    }

    pub fn base_name(self) -> &'static str {
        self.record().base_name
    }

    pub fn target_prefix(self) -> Option<&'static str> {
        let prefix = self.record().target_prefix;
        if prefix.is_empty() {
            None
        } else {
            Some(prefix)
        }
    }

    pub fn is_target(self) -> bool {
        self.target_prefix().is_some()
    }

    pub fn is_overloaded(self) -> bool {
        self.record().is_overloaded
    }

    pub fn has_pretty_printed_args(self) -> bool {
        !self.record().pretty_print.is_empty()
    }

    pub fn is_commutative(self) -> bool {
        self.record().fn_attrs.commutative
    }

    /// Whether this intrinsic belongs to the constrained floating-point family.
    pub fn is_constrained_floating_point(self) -> bool {
        self.record().family == IntrinsicFamily::ConstrainedFloatingPoint
    }

    pub fn may_throw(self) -> bool {
        !self.record().fn_attrs.no_unwind
    }

    /// Whether the declaration carries `speculatable`.
    ///
    /// Ports the `IntrSpeculatable` property, which TableGen lowers to the
    /// `speculatable` function attribute; `isSpeculatable` on the callee is
    /// what `isSafeToSpeculativelyExecute`'s `Call` arm tests.
    pub fn is_speculatable(self) -> bool {
        self.record().fn_attrs.speculatable
    }

    /// Whether the declaration carries `willreturn`.
    ///
    /// Ports the `IntrWillReturn` property. `Instruction::willReturn` reads the
    /// same attribute off a call site, which is the second half of
    /// `isGuaranteedToTransferExecutionToSuccessor`.
    pub fn will_return(self) -> bool {
        self.record().fn_attrs.will_return
    }

    /// Whether the declaration carries `nofree`.
    ///
    /// Ports the `IntrNoFree` property.
    pub fn no_free(self) -> bool {
        self.record().fn_attrs.no_free
    }

    /// Whether the declaration carries `noreturn`.
    ///
    /// Ports the `IntrNoReturn` property. `CallBase::doesNotReturn` reads the
    /// same attribute off a call site, which is what
    /// `Verifier::verifyAttachedCallBundle`'s void-return arm tests.
    pub fn no_return(self) -> bool {
        self.record().fn_attrs.no_return
    }

    pub fn memory_effects(self) -> MemoryEffects {
        self.record().memory_effects
    }

    pub fn as_binary_intrinsic(self) -> Option<BinaryIntrinsic> {
        BinaryIntrinsic::from_intrinsic_id(self)
    }

    pub fn from_raw(raw: u32) -> Option<Self> {
        if raw >= generated::NUM_INTRINSICS {
            return None;
        }
        NonZeroU32::new(raw).map(Self)
    }

    pub(crate) fn semantic_kind(self) -> Option<IntrinsicSemantic> {
        match self.raw() {
            generated::SEMANTIC_LIFETIME_START => Some(IntrinsicSemantic::LifetimeStart),
            generated::SEMANTIC_LIFETIME_END => Some(IntrinsicSemantic::LifetimeEnd),
            generated::SEMANTIC_MEMCPY => Some(IntrinsicSemantic::Memcpy),
            generated::SEMANTIC_MEMMOVE => Some(IntrinsicSemantic::Memmove),
            generated::SEMANTIC_MEMSET => Some(IntrinsicSemantic::Memset),
            generated::SEMANTIC_EXPECT => Some(IntrinsicSemantic::Expect),
            generated::SEMANTIC_TRAP => Some(IntrinsicSemantic::Trap),
            generated::SEMANTIC_DONOTHING => Some(IntrinsicSemantic::Donothing),
            generated::SEMANTIC_READCYCLECOUNTER => Some(IntrinsicSemantic::ReadCycleCounter),
            generated::SEMANTIC_READ_REGISTER => Some(IntrinsicSemantic::ReadRegister),
            generated::SEMANTIC_WRITE_REGISTER => Some(IntrinsicSemantic::WriteRegister),
            generated::SEMANTIC_ASSUME => Some(IntrinsicSemantic::Assume),
            generated::SEMANTIC_ABS => Some(IntrinsicSemantic::Abs),
            generated::SEMANTIC_BSWAP => Some(IntrinsicSemantic::Bswap),
            generated::SEMANTIC_BITREVERSE => Some(IntrinsicSemantic::BitReverse),
            generated::SEMANTIC_CTLZ => Some(IntrinsicSemantic::Ctlz),
            generated::SEMANTIC_CTTZ => Some(IntrinsicSemantic::Cttz),
            generated::SEMANTIC_CTPOP => Some(IntrinsicSemantic::Ctpop),
            generated::SEMANTIC_FSHL => Some(IntrinsicSemantic::Fshl),
            generated::SEMANTIC_FSHR => Some(IntrinsicSemantic::Fshr),
            generated::SEMANTIC_UMAX => Some(IntrinsicSemantic::Umax),
            generated::SEMANTIC_UMIN => Some(IntrinsicSemantic::Umin),
            generated::SEMANTIC_SMAX => Some(IntrinsicSemantic::Smax),
            generated::SEMANTIC_SMIN => Some(IntrinsicSemantic::Smin),
            generated::SEMANTIC_UADD_SAT => Some(IntrinsicSemantic::UaddSat),
            generated::SEMANTIC_USUB_SAT => Some(IntrinsicSemantic::UsubSat),
            generated::SEMANTIC_SADD_SAT => Some(IntrinsicSemantic::SaddSat),
            generated::SEMANTIC_SSUB_SAT => Some(IntrinsicSemantic::SsubSat),
            generated::SEMANTIC_VECTOR_REDUCE_ADD => Some(IntrinsicSemantic::VectorReduceAdd),
            generated::SEMANTIC_PTRMASK => Some(IntrinsicSemantic::PtrMask),
            generated::SEMANTIC_VSCALE => Some(IntrinsicSemantic::Vscale),
            _ => None,
        }
    }

    /// The intrinsic's function type in `module` for `overloads`, at the
    /// capability `module`'s state grants (D8): `Mutable` while unverified,
    /// `ReadOnly` once verified. The overloads are at that capability too —
    /// what the module mints, so `&[]` needs no annotation.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignType`] if an overload type belongs to another module,
    /// before anything is interned; otherwise the error of
    /// [`IntrinsicDescriptor::new`] if `overloads` does not fit the intrinsic.
    pub fn function_type<'ctx, B, S>(
        self,
        module: &'ctx Module<B, S>,
        overloads: &[Type<'ctx, B, S::Capability>],
    ) -> IrResult<FunctionType<'ctx, B, S::Capability>>
    where
        B: ModuleBrand + 'ctx,
        S: ModuleState,
    {
        // Boundary: the caller's overload types, admitted against `module`
        // before the descriptor validates them or a signature is interned.
        admit_overload_types(overloads, module.id())?;
        IntrinsicDescriptor::new(self, overloads.to_vec())?
            .function_type_ref(module.capability_ref())
    }

    /// The descriptor whose generated signature is `fn_ty` in `module`.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignType`] if `fn_ty` belongs to another module, before
    /// anything is read or interned; otherwise the mismatch error of the
    /// signature match. `fn_ty` may be of either capability; the descriptor is
    /// at `module`'s.
    pub fn match_signature<'ctx, B, C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
        fn_ty: FunctionType<'ctx, B, impl Capability>,
    ) -> IrResult<IntrinsicDescriptor<'ctx, B, C>>
    where
        B: ModuleBrand + 'ctx,
    {
        // Boundary: the caller's function type, admitted against `module`
        // and re-minted at its capability before its parts are matched and
        // the expected signature is interned.
        let fn_ty = fn_ty.admitted_at(module)?;
        let overloads = match_intrinsic_signature(self, module, fn_ty)?;
        IntrinsicDescriptor::new(self, overloads)
    }

    fn record(self) -> &'static IntrinsicRecord {
        let Some(index) = usize::try_from(self.raw().saturating_sub(1)).ok() else {
            return &INVALID_INTRINSIC_RECORD;
        };
        match generated::INTRINSIC_RECORDS.get(index) {
            Some(record) => record,
            None => &INVALID_INTRINSIC_RECORD,
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IntrinsicDescriptor<'ctx, B, C> {
    /// Drop to [`ReadOnly`](crate::ReadOnly): the same intrinsic over the same
    /// overload types, read-only. Always sound: reading is a subset of
    /// mutating.
    pub fn read_only(&self) -> IntrinsicDescriptor<'ctx, B, crate::ReadOnly> {
        IntrinsicDescriptor {
            id: self.id,
            overloads: self.overloads.iter().map(|ty| ty.read_only()).collect(),
        }
    }

    /// A descriptor for `id` with `overloads`, validated by building its
    /// signature in the overloads' module. The descriptor keeps the
    /// overloads' capability.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignType`] if the overloads belong to more than one
    /// module (each is admitted against the first's, before anything is
    /// interned); [`IrError::IntrinsicSignatureMismatch`] if `overloads` does
    /// not fit the intrinsic.
    pub fn new<Overloads>(id: IntrinsicId, overloads: Overloads) -> IrResult<Self>
    where
        Overloads: Into<Box<[Type<'ctx, B, C>]>>,
    {
        let overloads = overloads.into();
        // Boundary: the signature below is interned in the first overload's
        // module, so every other overload is admitted against it first.
        if let Some(first) = overloads.first() {
            admit_overload_types(&overloads, first.module.id())?;
        }
        let descriptors = iit_descriptors(id.record())?;
        if overloads.len() != overload_slot_count(&descriptors) {
            return Err(intrinsic_mismatch_for_id(id));
        }
        validate_intrinsic_overload_constraints(&descriptors, &overloads)
            .and_then(|()| {
                if let Some(first) = overloads.first() {
                    generated_function_type_from_descriptors(first.module, &descriptors, &overloads)
                        .map(|_| ())
                } else {
                    Ok(())
                }
            })
            .map_err(|_| intrinsic_mismatch_for_id(id))?;
        Ok(Self { id, overloads })
    }

    pub const fn id(&self) -> IntrinsicId {
        self.id
    }

    pub fn overloads(&self) -> &[Type<'ctx, B, C>] {
        &self.overloads
    }

    pub fn enum_name(&self) -> &'static str {
        self.id.enum_name()
    }

    pub fn base_name(&self) -> &'static str {
        self.id.base_name()
    }

    pub fn target_prefix(&self) -> Option<&'static str> {
        self.id.target_prefix()
    }

    pub fn is_overloaded(&self) -> bool {
        self.id.is_overloaded()
    }

    pub fn mangled_name(&self) -> IrResult<String> {
        if !self.id.is_overloaded() {
            return Ok(self.id.base_name().to_owned());
        }
        let mut name = self.id.base_name().to_owned();
        for overload in &self.overloads {
            name.push('.');
            append_mangled_type(*overload, &mut name).map_err(|why| match why {
                Unmangleable::UnnamedStruct => IrError::InvalidOperation {
                    message: "unnamed intrinsic overload type requires unique module naming",
                },
                Unmangleable::Unhandled => intrinsic_mismatch_for_id(self.id),
            })?;
        }
        Ok(name)
    }

    /// This descriptor's function type in `module`, at the capability
    /// `module`'s state grants (D8): `Mutable` while unverified, `ReadOnly`
    /// once verified.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignType`] if an overload type belongs to another module,
    /// before anything is interned; [`IrError::IntrinsicSignatureMismatch`] if
    /// the generated signature cannot be built.
    pub fn function_type<S>(
        &self,
        module: &'ctx Module<B, S>,
    ) -> IrResult<FunctionType<'ctx, B, S::Capability>>
    where
        S: ModuleState,
    {
        // Boundary: the descriptor's overload types, admitted against
        // `module` before a signature is interned from them.
        self.admit_overloads(module.id())?;
        self.function_type_ref(module.capability_ref())
    }

    /// The checked door for a descriptor's overload types: each admitted
    /// against `owner` ([`IrError::ForeignType`]). The one admission every
    /// entry interning the descriptor's signature into a caller's module runs
    /// (D5): [`Self::function_type`] and the module's intrinsic declaration.
    pub(crate) fn admit_overloads(&self, owner: ModuleId) -> IrResult<()> {
        admit_overload_types(&self.overloads, owner)
    }

    /// This descriptor's function type in `module`, at `module`'s
    /// capability.
    pub(crate) fn function_type_ref<ModuleCapability: Capability>(
        &self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<FunctionType<'ctx, B, ModuleCapability>> {
        let descriptors =
            iit_descriptors(self.id.record()).map_err(|_| intrinsic_mismatch_for_id(self.id))?;
        // Internal: every caller admitted the overloads against `module` or
        // holds a descriptor minted there — `IntrinsicId::function_type`,
        // `Self::function_type` and the module's intrinsic declaration admit
        // them first (the call builder's descriptor went through the last);
        // `descriptor_for_callee` built its descriptor in the callee's own
        // module, and the verifier's `check_intrinsic_call` asks with the one
        // `descriptor_for_callee` gave it; and
        // `ModuleCore::intrinsic_descriptor_from_signature` built
        // its descriptor with `descriptor_for_name` on the same module
        // reference it passes here. Each is re-minted at `module`'s
        // capability.
        let overloads: Box<[Type<'ctx, B, ModuleCapability>]> = self
            .overloads
            .iter()
            .map(|ty| Type::new(ty.slot_trusting_same_module(), module))
            .collect();
        generated_function_type_from_descriptors(module, &descriptors, &overloads)
            .map_err(|_| intrinsic_mismatch_for_id(self.id))
    }

    pub(crate) fn to_function_data(&self) -> IntrinsicFunctionData {
        IntrinsicFunctionData {
            id: self.id,
            // Internal: both callers hold overloads of the declaring module —
            // `get_or_insert_intrinsic_declaration` admitted every one first,
            // and `FunctionValue::update_after_name_change` minted its
            // descriptor from the function's own module and signature.
            overloads: self
                .overloads
                .iter()
                .map(|ty| ty.slot_trusting_same_module())
                .collect(),
        }
    }

    pub fn declaration_attributes<FnTypeCapability: Capability>(
        &self,
        fn_ty: FunctionType<'ctx, B, FnTypeCapability>,
    ) -> IrResult<AttributeStorage> {
        let record = self.id.record();
        let mut storage = AttributeStorage::new();
        add_function_attrs::<B>(&mut storage, record);
        for indexed in record.arg_attrs {
            add_indexed_attr(&mut storage, *indexed, fn_ty)
                .map_err(|_| intrinsic_mismatch_for_id(self.id))?;
        }
        Ok(storage)
    }

    pub(crate) fn pretty_print_arg(&self, arg_index: usize) -> Option<PrettyPrintArg> {
        let arg_index = u32::try_from(arg_index).ok()?;
        self.id
            .record()
            .pretty_print
            .iter()
            .copied()
            .find(|arg| arg.arg_index == arg_index)
    }

    pub fn immarg_operand_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.id
            .record()
            .arg_attrs
            .iter()
            .filter_map(|indexed| match indexed.attr {
                IntrinsicArgAttr::ImmArg => usize::try_from(indexed.index.saturating_sub(1)).ok(),
                _ => None,
            })
    }
}

fn add_function_attrs<B: ModuleBrand>(storage: &mut AttributeStorage, record: &IntrinsicRecord) {
    let attrs = record.fn_attrs;
    add_function_attr_if::<B>(storage, attrs.no_unwind, AttrKind::NoUnwind);
    add_function_attr_if::<B>(storage, attrs.no_return, AttrKind::NoReturn);
    add_function_attr_if::<B>(storage, attrs.no_callback, AttrKind::NoCallback);
    add_function_attr_if::<B>(storage, attrs.no_sync, AttrKind::NoSync);
    add_function_attr_if::<B>(storage, attrs.no_free, AttrKind::NoFree);
    add_function_attr_if::<B>(storage, attrs.will_return, AttrKind::WillReturn);
    add_function_attr_if::<B>(storage, attrs.cold, AttrKind::Cold);
    add_function_attr_if::<B>(storage, attrs.no_duplicate, AttrKind::NoDuplicate);
    add_function_attr_if::<B>(storage, attrs.no_merge, AttrKind::NoMerge);
    add_function_attr_if::<B>(storage, attrs.convergent, AttrKind::Convergent);
    add_function_attr_if::<B>(storage, attrs.speculatable, AttrKind::Speculatable);
    add_function_attr_if::<B>(storage, attrs.strict_fp, AttrKind::StrictFp);
    add_function_attr_if::<B>(
        storage,
        attrs.no_create_undef_or_poison,
        AttrKind::NoCreateUndefOrPoison,
    );
    if record.memory_effects != MemoryEffects::unknown() {
        storage.add(
            AttrIndex::Function,
            Attribute::<B>::memory(record.memory_effects),
        );
    }
}

fn add_function_attr_if<B: ModuleBrand>(
    storage: &mut AttributeStorage,
    enabled: bool,
    kind: AttrKind,
) {
    if enabled {
        storage.add(AttrIndex::Function, Attribute::<B>::Enum(kind));
    }
}

fn add_indexed_attr<B: ModuleBrand, C: Capability>(
    storage: &mut AttributeStorage,
    indexed: IntrinsicIndexedAttr,
    fn_ty: FunctionType<'_, B, C>,
) -> IrResult<()> {
    let index = attribute_index(indexed.index);
    let attr = match indexed.attr {
        // `IntrinsicEmitter.cpp`'s `ArgAttribute` loop handles `NoCapture`
        // "separately" from every other kind — `getArgAttrEnumName` is
        // `llvm_unreachable` for it — and emits
        // `Attribute::getWithCaptureInfo(C, CaptureInfo::none())`. There is no
        // `Attribute::NoCapture` in LLVM 22 to emit.
        IntrinsicArgAttr::NoCapture => Attribute::<B>::Captures(CaptureInfo::none()),
        IntrinsicArgAttr::NoAlias => Attribute::<B>::Enum(AttrKind::NoAlias),
        IntrinsicArgAttr::NoUndef => Attribute::<B>::Enum(AttrKind::NoUndef),
        IntrinsicArgAttr::NonNull => Attribute::<B>::Enum(AttrKind::NonNull),
        IntrinsicArgAttr::Returned => Attribute::<B>::Enum(AttrKind::Returned),
        IntrinsicArgAttr::ReadOnly => Attribute::<B>::Enum(AttrKind::ReadOnly),
        IntrinsicArgAttr::WriteOnly => Attribute::<B>::Enum(AttrKind::WriteOnly),
        IntrinsicArgAttr::ReadNone => Attribute::<B>::Enum(AttrKind::ReadNone),
        IntrinsicArgAttr::ImmArg => Attribute::<B>::Enum(AttrKind::ImmArg),
        IntrinsicArgAttr::Alignment(bytes) => Attribute::<B>::Int(AttrKind::Alignment, bytes),
        IntrinsicArgAttr::Dereferenceable(bytes) => {
            Attribute::<B>::Int(AttrKind::Dereferenceable, bytes)
        }
        IntrinsicArgAttr::Range { lower, upper } => {
            // `getIntrinsicArgAttributeSet` sizes the range by
            // `ArgType->getScalarSizeInBits()`, so a vector argument's range
            // is over its element type (`range(i8 -1, 2)` on `<4 x i8>`).
            let ty = type_for_attribute_index(fn_ty, indexed.index)?.scalar_type();
            let TypeData::Integer { bits } = ty.data() else {
                return Err(intrinsic_mismatch());
            };
            let lower = ap_int_from_i64(*bits, lower)?;
            let upper = ap_int_from_i64(*bits, upper)?;
            Attribute::<B>::range(ty, lower, upper).ok_or_else(intrinsic_mismatch)?
        }
    };
    storage.add(index, attr);
    Ok(())
}

fn attribute_index(index: u32) -> AttrIndex {
    if index == 0 {
        AttrIndex::Return
    } else {
        AttrIndex::Param(index - 1)
    }
}

fn type_for_attribute_index<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    fn_ty: FunctionType<'ctx, B, C>,
    index: u32,
) -> IrResult<Type<'ctx, B, C>> {
    if index == 0 {
        return Ok(fn_ty.return_type());
    }
    let param_index = usize::try_from(index - 1).map_err(|_| intrinsic_mismatch())?;
    fn_ty
        .params()
        .nth(param_index)
        .ok_or_else(intrinsic_mismatch)
}

fn ap_int_from_i64(bits: u32, value: i64) -> IrResult<crate::ApInt> {
    crate::ApInt::new(
        bits,
        u64::from_ne_bytes(value.to_ne_bytes()),
        crate::Signedness::Signed,
        crate::ApIntTruncation::Truncate,
    )
}

/// Why [`append_mangled_type`] has no spelling for an overload type.
enum Unmangleable {
    /// An unnamed struct without a body. `getMangledTypeStr` marks an unnamed
    /// struct `HasUnnamedType` and leaves the module to give the intrinsic a
    /// unique name, which llvmkit does not do.
    UnnamedStruct,
    /// A type `getMangledTypeStr` reaches its `llvm_unreachable("Unhandled
    /// type")` arm with: `token` and `label`. (Upstream reaches it with a
    /// typed pointer too, which is not a `PointerType` and has no arm of its
    /// own; in llvmkit a typed pointer is no `Type`, so none arrives here.)
    Unhandled,
}

/// Mirrors `getMangledTypeStr` (`lib/IR/Intrinsics.cpp`), refusing what it
/// cannot spell rather than reaching its `llvm_unreachable`.
fn append_mangled_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
    out: &mut String,
) -> Result<(), Unmangleable> {
    match ty.data() {
        TypeData::Token | TypeData::Label => {
            return Err(Unmangleable::Unhandled);
        }
        TypeData::Void => out.push_str("isVoid"),
        TypeData::Half => out.push_str("f16"),
        TypeData::Bfloat => out.push_str("bf16"),
        TypeData::Float => out.push_str("f32"),
        TypeData::Double => out.push_str("f64"),
        TypeData::X86Fp80 => out.push_str("f80"),
        TypeData::Fp128 => out.push_str("f128"),
        TypeData::PpcFp128 => out.push_str("ppcf128"),
        TypeData::X86Amx => out.push_str("x86amx"),
        TypeData::WasmExnRef => out.push_str("exnref"),
        TypeData::Metadata => out.push_str("Metadata"),
        TypeData::Integer { bits } => {
            out.push('i');
            out.push_str(&bits.to_string());
        }
        TypeData::Pointer { addr_space } => {
            out.push('p');
            out.push_str(&addr_space.to_string());
        }
        TypeData::Array { elem, n } => {
            out.push('a');
            out.push_str(&n.to_string());
            append_mangled_type(Type::new(*elem, ty.module), out)?;
        }
        TypeData::FixedVector { elem, n } => {
            out.push('v');
            out.push_str(&n.to_string());
            append_mangled_type(Type::new(*elem, ty.module), out)?;
        }
        TypeData::ScalableVector { elem, min } => {
            out.push_str("nxv");
            out.push_str(&min.to_string());
            append_mangled_type(Type::new(*elem, ty.module), out)?;
        }
        TypeData::Function {
            ret,
            params,
            is_var_arg,
        } => {
            out.push_str("f_");
            append_mangled_type(Type::new(*ret, ty.module), out)?;
            for param in params {
                append_mangled_type(Type::new(*param, ty.module), out)?;
            }
            if *is_var_arg {
                out.push_str("vararg");
            }
            out.push('f');
        }
        TypeData::Struct(data) => {
            if let Some(name) = data.identity.name(ty.module.context()) {
                out.push_str("s_");
                out.push_str(name);
                out.push('s');
                return Ok(());
            }
            let Some(body) = data.body.borrow().clone() else {
                return Err(Unmangleable::UnnamedStruct);
            };
            out.push_str("sl_");
            for elem in &body.elements {
                append_mangled_type(Type::new(*elem, ty.module), out)?;
            }
            out.push('s');
        }
        TypeData::TargetExt(data) => {
            out.push('t');
            out.push_str(&data.name);
            for param in &data.type_params {
                out.push('_');
                append_mangled_type(Type::new(*param, ty.module), out)?;
            }
            for param in &data.int_params {
                out.push('_');
                out.push_str(&param.to_string());
            }
            out.push('t');
        }
    }
    Ok(())
}

/// Each overload type admitted against `owner` through the checked door
/// ([`IrError::ForeignType`]): the one loop behind every intrinsic entry that
/// interns a caller's overloads into a module (D5).
fn admit_overload_types<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    overloads: &[Type<'ctx, B, C>],
    owner: ModuleId,
) -> IrResult<()> {
    for overload in overloads {
        overload.slot_in(owner)?;
    }
    Ok(())
}

/// What `Intrinsic::matchIntrinsicSignature` leaves behind: the overload types
/// it found, and the descriptors it did not consume, `TableRef` upstream.
pub(crate) struct FixedTypesMatch<'ctx, B: ModuleBrand, C: Capability> {
    descriptors: Vec<IitDescriptor>,
    consumed: usize,
    overloads: Vec<Option<Type<'ctx, B, C>>>,
}

/// Mirrors `Intrinsic::matchIntrinsicSignature`: the return type, then each
/// parameter, matched off the descriptor table. A parameter with no descriptor
/// left, or against `IIT_VARARG`, is `matchIntrinsicType`'s failure for those.
/// Whether the table's tail is variadic is
/// [`var_arg_matches`](FixedTypesMatch::var_arg_matches)'s question, as it is
/// `matchIntrinsicVarArg`'s upstream.
pub(crate) fn match_intrinsic_fixed_types<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    id: IntrinsicId,
    module: ModuleRef<'ctx, B, C>,
    fn_ty: FunctionType<'ctx, B, C>,
) -> IrResult<FixedTypesMatch<'ctx, B, C>> {
    let descriptors = iit_descriptors(id.record())?;
    let mut cursor = descriptors.as_slice();
    let mut overloads = vec![None; overload_slot_count(&descriptors)];
    match_fixed_type(module, &mut cursor, &mut overloads, fn_ty.return_type())?;

    for param in fn_ty.params() {
        if matches!(cursor.first(), None | Some(IitDescriptor::VarArg)) {
            return Err(intrinsic_mismatch_for_id(id));
        }
        match_fixed_type(module, &mut cursor, &mut overloads, param)?;
    }
    let consumed = descriptors.len() - cursor.len();
    Ok(FixedTypesMatch {
        descriptors,
        consumed,
        overloads,
    })
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> FixedTypesMatch<'ctx, B, C> {
    /// Mirrors `Intrinsic::matchIntrinsicVarArg`, whose `false` is a match: this
    /// is `true` when the table's tail agrees with `is_var_arg`, and consumes
    /// the `IIT_VARARG` it finds.
    pub(crate) fn var_arg_matches(&mut self, is_var_arg: bool) -> bool {
        let remaining = &self.descriptors[self.consumed..];
        // If there are no descriptors left, then it can't be a vararg.
        if remaining.is_empty() {
            return !is_var_arg;
        }

        // There should be only one descriptor remaining at this point.
        if remaining.len() != 1 {
            return false;
        }

        // Check and verify the descriptor.
        let descriptor = remaining[0];
        self.consumed += 1;
        if matches!(descriptor, IitDescriptor::VarArg) {
            return is_var_arg;
        }

        false
    }

    /// The overload types, once `fn_ty` is the final signature. Upstream's
    /// `assert(TableRef.empty())` and its `assert` on the match are an error
    /// here, and `validate_intrinsic_overload_constraints` and the comparison
    /// with the generated type stand for `matchIntrinsicType`'s deferred checks.
    pub(crate) fn into_overloads(
        self,
        id: IntrinsicId,
        module: ModuleRef<'ctx, B, C>,
        fn_ty: FunctionType<'ctx, B, C>,
    ) -> IrResult<Box<[Type<'ctx, B, C>]>> {
        if self.consumed != self.descriptors.len() {
            return Err(intrinsic_mismatch_for_id(id));
        }
        let mut resolved = Vec::with_capacity(self.overloads.len());
        for overload in self.overloads {
            let Some(overload) = overload else {
                return Err(intrinsic_mismatch_for_id(id));
            };
            resolved.push(overload);
        }
        validate_intrinsic_overload_constraints(&self.descriptors, &resolved)?;
        let expected =
            generated_function_type_from_descriptors(module, &self.descriptors, &resolved)?;
        if expected != fn_ty {
            return Err(intrinsic_mismatch_for_id(id));
        }
        Ok(resolved.into_boxed_slice())
    }
}

/// `Intrinsic::getIntrinsicSignature`'s order: the fixed types, then whether
/// `fn_ty`'s variadic flag agrees with the table's tail.
fn match_intrinsic_signature<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    id: IntrinsicId,
    module: ModuleRef<'ctx, B, C>,
    fn_ty: FunctionType<'ctx, B, C>,
) -> IrResult<Box<[Type<'ctx, B, C>]>> {
    let mut matched = match_intrinsic_fixed_types(id, module, fn_ty)?;
    if !matched.var_arg_matches(fn_ty.is_var_arg()) {
        return Err(intrinsic_mismatch_for_id(id));
    }
    matched.into_overloads(id, module, fn_ty)
}

fn match_fixed_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    descriptors: &mut &[IitDescriptor],
    overloads: &mut [Option<Type<'ctx, B, C>>],
    actual: Type<'ctx, B, C>,
) -> IrResult<()> {
    let Some((&descriptor, rest)) = descriptors.split_first() else {
        return Err(intrinsic_mismatch());
    };
    *descriptors = rest;
    match descriptor {
        IitDescriptor::Void | IitDescriptor::VarArg => require_type(actual, void_type(module)),
        IitDescriptor::Mmx => require_type(
            actual,
            fixed_vector_type(module, int_type(module, 64), lanes::<1>())?,
        ),
        IitDescriptor::Amx => require_type(
            actual,
            Type::new(module.module().context().x86_amx(), module),
        ),
        IitDescriptor::ExnRef => require_type(
            actual,
            Type::new(module.module().context().wasm_exnref(), module),
        ),
        IitDescriptor::Token => {
            require_type(actual, Type::new(module.module().context().token(), module))
        }
        IitDescriptor::Metadata => require_type(actual, metadata_type(module)),
        IitDescriptor::Half => {
            require_type(actual, Type::new(module.module().context().half(), module))
        }
        IitDescriptor::Bfloat => require_type(
            actual,
            Type::new(module.module().context().bfloat(), module),
        ),
        IitDescriptor::Float => {
            require_type(actual, Type::new(module.module().context().float(), module))
        }
        IitDescriptor::Double => require_type(
            actual,
            Type::new(module.module().context().double(), module),
        ),
        IitDescriptor::Quad => {
            require_type(actual, Type::new(module.module().context().fp128(), module))
        }
        IitDescriptor::PpcQuad => require_type(
            actual,
            Type::new(module.module().context().ppc_fp128(), module),
        ),
        IitDescriptor::Aarch64Svcount => {
            require_type(actual, target_ext_type(module, "aarch64.svcount", [], []))
        }
        IitDescriptor::Integer(bits) => require_type(actual, int_type(module, bits)),
        IitDescriptor::Pointer(addr_space) => require_type(actual, ptr_type(module, addr_space)),
        IitDescriptor::Vector { width, scalable } => {
            let elem = match actual.data() {
                TypeData::FixedVector { elem, n } if !scalable && *n == width => *elem,
                TypeData::ScalableVector { elem, min } if scalable && *min == width => *elem,
                _ => return Err(intrinsic_mismatch()),
            };
            match_fixed_type(module, descriptors, overloads, Type::new(elem, module))
        }
        IitDescriptor::Struct { elements } => {
            let TypeData::Struct(data) = actual.data() else {
                return Err(intrinsic_mismatch());
            };
            let Some(body) = data.body.borrow().clone() else {
                return Err(intrinsic_mismatch());
            };
            if body.packed || body.elements.len() != elements {
                return Err(intrinsic_mismatch());
            }
            for elem in &body.elements {
                match_fixed_type(module, descriptors, overloads, Type::new(*elem, module))?;
            }
            Ok(())
        }
        IitDescriptor::Argument { index, kind } => {
            validate_overload_kind(actual, kind)?;
            match_overload_slot(overloads, index, actual)
        }
        IitDescriptor::ExtendArgument(index) => {
            match_transformed_overload(module, overloads, index, actual, extend_integer_type)
        }
        IitDescriptor::TruncArgument(index) => {
            match_transformed_overload(module, overloads, index, actual, trunc_argument_type)
        }
        IitDescriptor::SameVecWidthArgument(index) => {
            match_same_vec_width_argument(module, descriptors, overloads, index, actual)
        }
        IitDescriptor::VecElementArgument(index) => {
            match_transformed_overload(module, overloads, index, actual, vector_element_or_self)
        }
        IitDescriptor::VecOfAnyPtrsToElt {
            overload,
            reference,
        } => {
            match_vector_of_any_ptrs_to_ref(overloads, overload, reference, actual)?;
            match_overload_slot(overloads, overload, actual)
        }
        IitDescriptor::OneNthEltsVecArgument { divisor, argument } => {
            match_transformed_overload(module, overloads, argument, actual, |module, ty| {
                one_nth_vector_type(module, ty, divisor)
            })
        }
        IitDescriptor::Subdivide2Argument(index) => {
            match_transformed_overload(module, overloads, index, actual, |module, ty| {
                subdivide_vector_type(module, ty, 1)
            })
        }
        IitDescriptor::Subdivide4Argument(index) => {
            match_transformed_overload(module, overloads, index, actual, |module, ty| {
                subdivide_vector_type(module, ty, 2)
            })
        }
        IitDescriptor::VecOfBitcastsToInt(index) => {
            match_transformed_overload(module, overloads, index, actual, vector_of_bitcasts_to_int)
        }
    }
}

fn match_overload_slot<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    overloads: &mut [Option<Type<'ctx, B, C>>],
    index: usize,
    actual: Type<'ctx, B, C>,
) -> IrResult<()> {
    let Some(slot) = overloads.get_mut(index) else {
        return Err(intrinsic_mismatch());
    };
    if let Some(existing) = *slot {
        require_type(actual, existing)
    } else {
        *slot = Some(actual);
        Ok(())
    }
}

fn match_vector_of_any_ptrs_to_ref<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    overloads: &[Option<Type<'ctx, B, C>>],
    overload: usize,
    reference: usize,
    actual: Type<'ctx, B, C>,
) -> IrResult<()> {
    require_pointer_vector(actual)?;
    let Some(Some(reference_ty)) = overloads.get(reference).copied() else {
        return Ok(());
    };
    require_same_vector_width(actual, reference_ty)?;
    let Some(slot) = overloads.get(overload) else {
        return Err(intrinsic_mismatch());
    };
    if slot.is_some() {
        return Err(intrinsic_mismatch());
    }
    Ok(())
}

fn validate_intrinsic_overload_constraints<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    descriptors: &[IitDescriptor],
    overloads: &[Type<'ctx, B, C>],
) -> IrResult<()> {
    for descriptor in descriptors {
        if let IitDescriptor::VecOfAnyPtrsToElt {
            overload,
            reference,
        } = *descriptor
        {
            let Some(actual) = overloads.get(overload).copied() else {
                return Err(intrinsic_mismatch());
            };
            let Some(reference_ty) = overloads.get(reference).copied() else {
                return Err(intrinsic_mismatch());
            };
            require_pointer_vector(actual)?;
            require_same_vector_width(actual, reference_ty)?;
        }
    }
    Ok(())
}

fn require_pointer_vector<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> IrResult<()> {
    let elem = match ty.data() {
        TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => *elem,
        _ => return Err(intrinsic_mismatch()),
    };
    match Type::new(elem, ty.module).data() {
        TypeData::Pointer { .. } => Ok(()),
        _ => Err(intrinsic_mismatch()),
    }
}

fn require_same_vector_width<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    actual: Type<'ctx, B, C>,
    reference: Type<'ctx, B, C>,
) -> IrResult<()> {
    match (actual.data(), reference.data()) {
        (
            TypeData::FixedVector {
                n: actual_lanes, ..
            },
            TypeData::FixedVector {
                n: reference_lanes, ..
            },
        ) if actual_lanes == reference_lanes => Ok(()),
        (
            TypeData::ScalableVector {
                min: actual_lanes, ..
            },
            TypeData::ScalableVector {
                min: reference_lanes,
                ..
            },
        ) if actual_lanes == reference_lanes => Ok(()),
        _ => Err(intrinsic_mismatch()),
    }
}

fn match_same_vec_width_argument<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    descriptors: &mut &[IitDescriptor],
    overloads: &mut [Option<Type<'ctx, B, C>>],
    index: usize,
    actual: Type<'ctx, B, C>,
) -> IrResult<()>
where
    B: ModuleBrand + 'ctx,
{
    let Some(reference) = overloads.get(index).copied() else {
        return Err(intrinsic_mismatch());
    };
    let Some(reference) = reference else {
        skip_fixed_type_descriptor(descriptors)?;
        return Ok(());
    };

    let actual_elem = match (reference.data(), actual.data()) {
        (
            TypeData::FixedVector {
                n: reference_lanes, ..
            },
            TypeData::FixedVector {
                elem,
                n: actual_lanes,
            },
        ) if reference_lanes == actual_lanes => Type::new(*elem, module),
        (
            TypeData::ScalableVector {
                min: reference_lanes,
                ..
            },
            TypeData::ScalableVector {
                elem,
                min: actual_lanes,
            },
        ) if reference_lanes == actual_lanes => Type::new(*elem, module),
        (TypeData::FixedVector { .. } | TypeData::ScalableVector { .. }, _)
        | (_, TypeData::FixedVector { .. } | TypeData::ScalableVector { .. }) => {
            return Err(intrinsic_mismatch());
        }
        _ => actual,
    };
    match_fixed_type(module, descriptors, overloads, actual_elem)
}

fn skip_fixed_type_descriptor(descriptors: &mut &[IitDescriptor]) -> IrResult<()> {
    let Some((&descriptor, rest)) = descriptors.split_first() else {
        return Err(intrinsic_mismatch());
    };
    *descriptors = rest;
    match descriptor {
        IitDescriptor::Vector { .. } | IitDescriptor::SameVecWidthArgument(_) => {
            skip_fixed_type_descriptor(descriptors)
        }
        IitDescriptor::Struct { elements } => {
            for _ in 0..elements {
                skip_fixed_type_descriptor(descriptors)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn match_transformed_overload<'ctx, B, C: Capability, F>(
    module: ModuleRef<'ctx, B, C>,
    overloads: &mut [Option<Type<'ctx, B, C>>],
    index: usize,
    actual: Type<'ctx, B, C>,
    transform: F,
) -> IrResult<()>
where
    B: ModuleBrand + 'ctx,
    F: FnOnce(ModuleRef<'ctx, B, C>, Type<'ctx, B, C>) -> IrResult<Type<'ctx, B, C>>,
{
    let Some(Some(source)) = overloads.get(index).copied() else {
        return Ok(());
    };
    require_type(actual, transform(module, source)?)
}

fn require_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    actual: Type<'ctx, B, C>,
    expected: Type<'ctx, B, C>,
) -> IrResult<()> {
    if actual == expected {
        Ok(())
    } else {
        Err(intrinsic_mismatch())
    }
}

impl BinaryIntrinsic {
    pub fn from_intrinsic_id(id: IntrinsicId) -> Option<Self> {
        Self::from_semantic(id.semantic_kind()?)
    }

    /// Returns `None` if the name cannot be resolved. This probe treats
    /// exhaustion of identities for its temporary module the same way as
    /// a failure to validate the descriptor.
    pub fn from_intrinsic_name(name: &str) -> Option<Self> {
        let id = IntrinsicId::lookup(name)?;
        let binary = Self::from_intrinsic_id(id)?;
        let descriptor_matches_name = {
            let module = Module::dynamic("intrinsic-name-resolution").ok()?;
            descriptor_for_name(module.module_ref(), id, name).is_ok()
        };
        descriptor_matches_name.then_some(binary)
    }

    fn from_semantic(semantic: IntrinsicSemantic) -> Option<Self> {
        match semantic {
            IntrinsicSemantic::Fshl => Some(Self::Fshl),
            IntrinsicSemantic::Fshr => Some(Self::Fshr),
            IntrinsicSemantic::Umax => Some(Self::Umax),
            IntrinsicSemantic::Umin => Some(Self::Umin),
            IntrinsicSemantic::Smax => Some(Self::Smax),
            IntrinsicSemantic::Smin => Some(Self::Smin),
            IntrinsicSemantic::UaddSat => Some(Self::UaddSat),
            IntrinsicSemantic::UsubSat => Some(Self::UsubSat),
            IntrinsicSemantic::SaddSat => Some(Self::SaddSat),
            IntrinsicSemantic::SsubSat => Some(Self::SsubSat),
            _ => None,
        }
    }
}

fn intrinsic_mismatch_for_id(id: IntrinsicId) -> IrError {
    IrError::IntrinsicSignatureMismatch {
        name: id.base_name().to_owned(),
    }
}

/// Same concept as [`intrinsic_mismatch_for_id`], for the call sites that
/// have the caller's full spelling of the name (which may carry an overload
/// suffix `id.base_name()` does not) rather than only the resolved id.
fn intrinsic_mismatch_for_name(name: &str) -> IrError {
    IrError::IntrinsicSignatureMismatch {
        name: name.to_owned(),
    }
}

fn target_set_for_name(name: &str) -> Option<&'static IntrinsicTargetSet> {
    let rest = name.strip_prefix("llvm.")?;
    let first_component = rest.split('.').next()?;
    if let Some(target) = generated::INTRINSIC_TARGET_SETS
        .iter()
        .find(|set| !set.prefix.is_empty() && set.prefix == first_component)
    {
        return Some(target);
    }
    generated::INTRINSIC_TARGET_SETS
        .iter()
        .find(|set| set.prefix.is_empty())
}

fn lookup_in_target_set(name: &str, set: &IntrinsicTargetSet) -> Option<IntrinsicId> {
    let records = records_for_target_set(set)?;
    let mut candidate = name;
    loop {
        if let Some(relative_index) = base_name_index(records, candidate) {
            let record = records.get(relative_index)?;
            if record_matches_name(record, name) {
                return intrinsic_id_for_relative_index(set, relative_index);
            }
        }
        let dot_index = candidate.rfind('.')?;
        candidate = &candidate[..dot_index];
        if candidate == "llvm" {
            return None;
        }
    }
}

fn records_for_target_set(set: &IntrinsicTargetSet) -> Option<&'static [IntrinsicRecord]> {
    let start = usize::try_from(set.offset).ok()?;
    let count = usize::try_from(set.count).ok()?;
    let end = start.checked_add(count)?;
    generated::INTRINSIC_RECORDS.get(start..end)
}

fn base_name_index(records: &[IntrinsicRecord], name: &str) -> Option<usize> {
    records
        .binary_search_by(|record| record.base_name.cmp(name))
        .ok()
}

fn record_matches_name(record: &IntrinsicRecord, name: &str) -> bool {
    if name == record.base_name {
        return true;
    }
    record
        .is_overloaded
        .then(|| name.strip_prefix(record.base_name))
        .flatten()
        .and_then(|suffix| suffix.strip_prefix('.'))
        .is_some_and(|suffix| !suffix.is_empty())
}

fn intrinsic_id_for_relative_index(
    set: &IntrinsicTargetSet,
    relative_index: usize,
) -> Option<IntrinsicId> {
    let relative = u32::try_from(relative_index).ok()?;
    let raw = set.offset.checked_add(relative)?.checked_add(1)?;
    IntrinsicId::from_raw(raw)
}

fn void_type<'ctx, B, C>(module: ModuleRef<'ctx, B, C>) -> Type<'ctx, B, C>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    Type::new(module.module().context().void(), module)
}

fn metadata_type<'ctx, B, C>(module: ModuleRef<'ctx, B, C>) -> Type<'ctx, B, C>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    Type::new(module.module().context().metadata(), module)
}

fn int_type<'ctx, B, C>(module: ModuleRef<'ctx, B, C>, bits: u32) -> Type<'ctx, B, C>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    Type::new(module.module().context().int_type(bits), module)
}

fn ptr_type<'ctx, B, C>(module: ModuleRef<'ctx, B, C>, addr_space: AddressSpace) -> Type<'ctx, B, C>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    Type::new(module.module().context().ptr_type(addr_space), module)
}

/// The descriptor `name` spells for `id`, its overload types demangled into
/// `module` at `module`'s capability.
pub(crate) fn descriptor_for_name<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    id: IntrinsicId,
    name: &str,
) -> IrResult<IntrinsicDescriptor<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    if IntrinsicId::lookup(name) != Some(id) {
        return Err(intrinsic_mismatch_for_id(id));
    }
    let record = id.record();
    let descriptors = iit_descriptors(record).map_err(|_| intrinsic_mismatch_for_name(name))?;
    if !record.is_overloaded {
        if name != record.base_name {
            return Err(intrinsic_mismatch_for_id(id));
        }
        return IntrinsicDescriptor::new(id, Vec::<Type<'ctx, B, C>>::new());
    }

    let suffix = name
        .strip_prefix(record.base_name)
        .and_then(|rest| rest.strip_prefix('.'))
        .filter(|rest| !rest.is_empty())
        .ok_or_else(|| intrinsic_mismatch_for_id(id))?;
    let overloads = parse_mangled_overload_types(module, suffix)
        .map_err(|_| intrinsic_mismatch_for_name(name))?;
    if overloads.len() != overload_slot_count(&descriptors) {
        return Err(intrinsic_mismatch_for_id(id));
    }
    IntrinsicDescriptor::new(id, overloads)
}

fn generated_function_type_from_descriptors<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    descriptors: &[IitDescriptor],
    overloads: &[Type<'ctx, B, C>],
) -> IrResult<FunctionType<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    let mut descriptors = descriptors;
    let ret = decode_fixed_type(module, &mut descriptors, overloads)?;
    let mut params = Vec::new();
    while !descriptors.is_empty() {
        params.push(decode_fixed_type(module, &mut descriptors, overloads)?);
    }

    let is_var_arg = params
        .last()
        .is_some_and(|ty| matches!(ty.data(), TypeData::Void));
    if is_var_arg {
        params.pop();
    }
    fn_type_with_var_arg(module, ret, params, is_var_arg)
}

fn iit_descriptors(record: &IntrinsicRecord) -> IrResult<Vec<IitDescriptor>> {
    let entries = iit_entries(record).ok_or_else(intrinsic_mismatch)?;
    let mut pos = 0;
    let mut descriptors = Vec::new();
    decode_iit_type(&entries, &mut pos, 0, &mut descriptors)?;
    while pos < entries.len() && entries[pos] != 0 {
        decode_iit_type(&entries, &mut pos, 0, &mut descriptors)?;
    }
    Ok(descriptors)
}

fn overload_slot_count(descriptors: &[IitDescriptor]) -> usize {
    descriptors
        .iter()
        .filter_map(|descriptor| match *descriptor {
            IitDescriptor::Argument { index, .. }
            | IitDescriptor::ExtendArgument(index)
            | IitDescriptor::TruncArgument(index)
            | IitDescriptor::SameVecWidthArgument(index)
            | IitDescriptor::VecElementArgument(index)
            | IitDescriptor::Subdivide2Argument(index)
            | IitDescriptor::Subdivide4Argument(index)
            | IitDescriptor::VecOfBitcastsToInt(index) => Some(index),
            IitDescriptor::OneNthEltsVecArgument { argument, .. } => Some(argument),
            IitDescriptor::VecOfAnyPtrsToElt {
                overload,
                reference,
            } => Some(overload.max(reference)),
            _ => None,
        })
        .max()
        .map_or(0, |index| index + 1)
}

fn parse_mangled_overload_types<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    suffix: &str,
) -> IrResult<Vec<Type<'ctx, B, C>>>
where
    B: ModuleBrand + 'ctx,
{
    let mut rest = suffix;
    let mut overloads = Vec::new();
    loop {
        let (ty, consumed) = parse_mangled_type_prefix(module, rest)?;
        overloads.push(ty);
        rest = rest.get(consumed..).ok_or_else(intrinsic_mismatch)?;
        if rest.is_empty() {
            return Ok(overloads);
        }
        rest = rest
            .strip_prefix('.')
            .filter(|tail| !tail.is_empty())
            .ok_or_else(intrinsic_mismatch)?;
    }
}

fn parse_mangled_type_prefix<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    text: &str,
) -> IrResult<(Type<'ctx, B, C>, usize)>
where
    B: ModuleBrand + 'ctx,
{
    for (spelling, ty) in [
        (
            "ppcf128",
            Type::new(module.module().context().ppc_fp128(), module),
        ),
        (
            "x86amx",
            Type::new(module.module().context().x86_amx(), module),
        ),
        ("Metadata", metadata_type(module)),
        ("isVoid", void_type(module)),
        // llvmkit-only, like the type (`docs/divergences.md` entry 103):
        // `append_mangled_type` spells it, so it reads back.
        (
            "exnref",
            Type::new(module.module().context().wasm_exnref(), module),
        ),
        (
            "bf16",
            Type::new(module.module().context().bfloat(), module),
        ),
        ("f128", Type::new(module.module().context().fp128(), module)),
        (
            "f80",
            Type::new(module.module().context().x86_fp80(), module),
        ),
        ("f64", Type::new(module.module().context().double(), module)),
        ("f32", Type::new(module.module().context().float(), module)),
        ("f16", Type::new(module.module().context().half(), module)),
    ] {
        if text.starts_with(spelling) {
            return Ok((ty, spelling.len()));
        }
    }

    const SVCOUNT: &str = "taarch64.svcountt";
    if text.starts_with(SVCOUNT) {
        return Ok((
            target_ext_type(module, "aarch64.svcount", [], []),
            SVCOUNT.len(),
        ));
    }

    if let Some(parsed) = parse_function_type_prefix(module, text)? {
        return Ok(parsed);
    }
    if let Some(parsed) = parse_struct_type_prefix(module, text)? {
        return Ok(parsed);
    }

    if let Some(parsed) = parse_target_ext_type_prefix(module, text)? {
        return Ok(parsed);
    }

    // `getMangledTypeStr` spells `"i" + utostr(BitWidth)` from an integer that
    // exists, and `IntegerType::get` asserts `MIN_INT_BITS` and `MAX_INT_BITS`,
    // so a width past either falls through to the mismatch.
    if let Some((bits, consumed)) = parse_prefixed_u32(text, "i", false)
        && (MIN_INT_BITS..=MAX_INT_BITS).contains(&bits)
    {
        return Ok((int_type(module, bits), consumed));
    }
    // Likewise `"p" + utostr(AddressSpace)`, from a pointer that exists: a
    // number past 24 bits falls through to the mismatch.
    if let Some((addr_space, consumed)) = parse_prefixed_u32(text, "p", true)
        && let Some(addr_space) = AddressSpace::new(addr_space)
    {
        return Ok((ptr_type(module, addr_space), consumed));
    }
    // `getMangledTypeStr` spells a vector `"v" + utostr(EC.getKnownMinValue())`
    // (with `"nx"` before it when scalable) from a vector that exists, so no
    // upstream name spells zero lanes. `parse_prefixed_lanes` reads no zero
    // count, so `v0…` falls through to the mismatch any other spelling no type
    // mangles to reaches; an element no vector may hold is refused by the
    // constructor below, as `VectorType::get` asserts. The same holds for the
    // `"a"` arm after them: an array is spelled `"a" + utostr(NumElements)`
    // from an array that exists, so an element no array may hold (`x86amx`,
    // `isVoid` and `Metadata` all demangle above) is refused by
    // `array_type`, as `ArrayType::get` asserts. A zero length is no such
    // case: `ArrayType::get` takes one, so `[0 x i32]` is spelled `a0i32`
    // (`append_mangled_type` writes it too) and `parse_prefixed_u64` reads it.
    // The struct arms above follow the same rule: a literal struct of an
    // element no struct may hold is the mismatch, and a named struct is looked
    // up, never created (`parse_struct_type_prefix`).
    if let Some((min, consumed)) = parse_prefixed_lanes(text, "nxv") {
        let (elem, elem_consumed) = parse_mangled_type_prefix(module, &text[consumed..])?;
        return Ok((
            scalable_vector_type(module, elem, min)?,
            consumed + elem_consumed,
        ));
    }
    if let Some((lane_count, consumed)) = parse_prefixed_lanes(text, "v") {
        let (elem, elem_consumed) = parse_mangled_type_prefix(module, &text[consumed..])?;
        return Ok((
            fixed_vector_type(module, elem, lane_count)?,
            consumed + elem_consumed,
        ));
    }
    if let Some((elements, consumed)) = parse_prefixed_u64(text, "a") {
        let (elem, elem_consumed) = parse_mangled_type_prefix(module, &text[consumed..])?;
        return Ok((
            array_type(module, elem, elements)?,
            consumed + elem_consumed,
        ));
    }
    Err(intrinsic_mismatch())
}

fn parse_target_ext_type_prefix<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    text: &str,
) -> IrResult<Option<(Type<'ctx, B, C>, usize)>>
where
    B: ModuleBrand + 'ctx,
{
    let Some(body_and_rest) = text.strip_prefix('t') else {
        return Ok(None);
    };
    for (end, ch) in body_and_rest.char_indices().rev() {
        if ch != 't' {
            continue;
        }
        let body = body_and_rest.get(..end).ok_or_else(intrinsic_mismatch)?;
        if let Some(ty) = parse_target_ext_type_body(module, body) {
            return Ok(Some((ty, end + 2)));
        }
    }
    Ok(None)
}

/// The target type `body` spells (`name`, then `_` + parameter for each type
/// and integer parameter), or `None` when it spells none — including a name
/// whose parameter counts `TargetExtType::checkParams` refuses
/// ([`TargetExtParameterRule`]): `getMangledTypeStr` spells only types that
/// exist, and `TargetExtType::get` would not build that one.
fn parse_target_ext_type_body<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    body: &str,
) -> Option<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
{
    let (name, mut params) = match body.split_once('_') {
        Some((name, params)) => (name, Some(params)),
        None => (body, None),
    };
    if name.is_empty() {
        return None;
    }

    let mut type_params = Vec::new();
    let mut int_params = Vec::new();
    while let Some(rest) = params {
        if rest.is_empty() {
            return None;
        }
        if let Some((value, consumed)) = parse_prefixed_u32(rest, "", true)
            && (consumed == rest.len() || rest.as_bytes().get(consumed) == Some(&b'_'))
        {
            int_params.push(value);
            params = rest.get(consumed..).and_then(|tail| tail.strip_prefix('_'));
            continue;
        }

        let (ty, consumed) = match parse_mangled_type_prefix(module, rest) {
            Ok(parsed) => parsed,
            Err(_) => return None,
        };
        if consumed == rest.len() {
            type_params.push(ty);
            break;
        }
        if rest.as_bytes().get(consumed) != Some(&b'_') {
            return None;
        }
        type_params.push(ty);
        params = rest.get(consumed + 1..);
    }
    if TargetExtParameterRule::broken_by(name, type_params.len(), int_params.len()).is_some() {
        return None;
    }
    Some(target_ext_type(module, name, type_params, int_params))
}

fn parse_function_type_prefix<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    text: &str,
) -> IrResult<Option<(Type<'ctx, B, C>, usize)>>
where
    B: ModuleBrand + 'ctx,
{
    let Some(body_and_rest) = text.strip_prefix("f_") else {
        return Ok(None);
    };
    for (end, ch) in body_and_rest.char_indices().rev() {
        if ch != 'f' {
            continue;
        }
        let body = body_and_rest.get(..end).ok_or_else(intrinsic_mismatch)?;
        let (body, is_var_arg) = match body.strip_suffix("vararg") {
            Some(body) => (body, true),
            None => (body, false),
        };
        let (ret, consumed) = match parse_mangled_type_prefix(module, body) {
            Ok(parsed) => parsed,
            Err(_) => continue,
        };
        let params = match body.get(consumed..) {
            Some(params) => params,
            None => continue,
        };
        let Some(params) = parse_mangled_type_sequence(module, params) else {
            continue;
        };
        // As for the literal-struct arm: `getMangledTypeStr` spells `"f_"` +
        // result + parameters + `"f"` from a function type that exists, so a
        // candidate no function type can have builds nothing and the scan
        // moves to the next `f`.
        let Ok(fn_ty) = fn_type_with_var_arg(module, ret, params, is_var_arg) else {
            continue;
        };
        return Ok(Some((fn_ty.as_type(), end + 3)));
    }
    Ok(None)
}

fn parse_struct_type_prefix<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    text: &str,
) -> IrResult<Option<(Type<'ctx, B, C>, usize)>>
where
    B: ModuleBrand + 'ctx,
{
    if let Some(parsed) = parse_literal_struct_type_prefix(module, text)? {
        return Ok(Some(parsed));
    }
    let Some(body_and_rest) = text.strip_prefix("s_") else {
        return Ok(None);
    };
    for (end, ch) in body_and_rest.char_indices().rev() {
        if ch != 's' {
            continue;
        }
        let name = body_and_rest.get(..end).ok_or_else(intrinsic_mismatch)?;
        if name.is_empty() {
            continue;
        }
        // `getMangledTypeStr` spells `"s_" + Name + "s"` from a struct that
        // exists, and upstream never demangles — it declares from the types it
        // is handed — so the struct must already be in the module: a name
        // creates no type. A candidate naming no struct is not this overload
        // (`s_named` + `s` + `.sl_i32s` first tries the name `nameds.sl_i32`),
        // so the scan moves to the next `s`; with none left the text is the
        // file's mismatch.
        let Some(id) = module.module().context().named_struct(name) else {
            continue;
        };
        return Ok(Some((Type::new(id, module), end + 3)));
    }
    Ok(None)
}

fn parse_literal_struct_type_prefix<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    text: &str,
) -> IrResult<Option<(Type<'ctx, B, C>, usize)>>
where
    B: ModuleBrand + 'ctx,
{
    let Some(body_and_rest) = text.strip_prefix("sl_") else {
        return Ok(None);
    };
    for (end, ch) in body_and_rest.char_indices().rev() {
        if ch != 's' {
            continue;
        }
        let body = body_and_rest.get(..end).ok_or_else(intrinsic_mismatch)?;
        let Some(elements) = parse_mangled_type_sequence(module, body) else {
            continue;
        };
        // As for the vector and array arms: `getMangledTypeStr` spells
        // `"sl_"` + elements + `"s"` from a struct that exists, so a candidate
        // whose elements no struct may hold (`isVoid` and `Metadata` demangle)
        // builds nothing; the scan moves to the next `s`, and with none left
        // the text is the file's mismatch.
        if !elements.iter().all(|ty| ty.is_valid_struct_element()) {
            continue;
        }
        let elements = elements
            .iter()
            .map(|ty| ty.slot_trusting_same_module())
            .collect::<Box<[_]>>();
        return Ok(Some((
            Type::new(
                module
                    .module()
                    .context()
                    .literal_struct_type(elements, false),
                module,
            ),
            end + 4,
        )));
    }
    Ok(None)
}

fn parse_mangled_type_sequence<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    mut text: &str,
) -> Option<Vec<Type<'ctx, B, C>>>
where
    B: ModuleBrand + 'ctx,
{
    let mut types = Vec::new();
    while !text.is_empty() {
        let (ty, consumed) = parse_mangled_type_prefix(module, text).ok()?;
        if consumed == 0 {
            return None;
        }
        types.push(ty);
        text = text.get(consumed..)?;
    }
    Some(types)
}

fn parse_prefixed_u32(text: &str, prefix: &str, allow_zero: bool) -> Option<(u32, usize)> {
    let digits = text.strip_prefix(prefix)?;
    let len = digits.bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 {
        return None;
    }
    let value = digits.get(..len)?.parse().ok()?;
    if !allow_zero && value == 0 {
        return None;
    }
    Some((value, prefix.len() + len))
}

/// A vector's lane count after `prefix`, as [`parse_prefixed_u32`] reads it
/// with zero refused — so the count is a [`NonZeroU32`].
fn parse_prefixed_lanes(text: &str, prefix: &str) -> Option<(NonZeroU32, usize)> {
    let (count, consumed) = parse_prefixed_u32(text, prefix, false)?;
    Some((NonZeroU32::new(count)?, consumed))
}

/// An array's element count after `prefix`. Zero is a count: `ArrayType::get`
/// takes one, and `getMangledTypeStr` spells `[0 x i32]` as `a0i32`.
fn parse_prefixed_u64(text: &str, prefix: &str) -> Option<(u64, usize)> {
    let digits = text.strip_prefix(prefix)?;
    let len = digits.bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 {
        return None;
    }
    let value = digits.get(..len)?.parse().ok()?;
    Some((value, prefix.len() + len))
}

fn iit_entries(record: &IntrinsicRecord) -> Option<Cow<'static, [u8]>> {
    let index = usize::try_from(record.iit_table_index).ok()?;
    let mut value = *generated::IIT_TABLE.get(index)?;
    if value >> 15 != 0 {
        let start = usize::from(value & 0x7fff);
        return generated::IIT_LONG_ENCODING_TABLE
            .get(start..)
            .map(Cow::Borrowed);
    }

    let mut entries = Vec::new();
    loop {
        entries.push(u8::try_from(value & 0x000f).ok()?);
        value >>= 4;
        if value == 0 {
            break;
        }
    }
    Some(Cow::Owned(entries))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IitDescriptor {
    Void,
    VarArg,
    Mmx,
    ExnRef,
    Amx,
    Token,
    Metadata,
    Half,
    Bfloat,
    Float,
    Double,
    Quad,
    PpcQuad,
    Aarch64Svcount,
    Integer(u32),
    /// `IITDescriptor::getVector(Width, IsScalable)`. `DecodeIITType` writes
    /// each width as a literal (`IIT_V1` … `IIT_V4096`), never zero, so the
    /// width is a [`NonZeroU32`] spelled with [`lanes`].
    Vector {
        width: NonZeroU32,
        scalable: bool,
    },
    Pointer(AddressSpace),
    Struct {
        elements: usize,
    },
    Argument {
        index: usize,
        kind: IitArgKind,
    },
    ExtendArgument(usize),
    TruncArgument(usize),
    OneNthEltsVecArgument {
        divisor: u32,
        argument: usize,
    },
    SameVecWidthArgument(usize),
    VecElementArgument(usize),
    VecOfAnyPtrsToElt {
        overload: usize,
        reference: usize,
    },
    Subdivide2Argument(usize),
    Subdivide4Argument(usize),
    VecOfBitcastsToInt(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IitArgKind {
    Any,
    AnyInteger,
    AnyFloat,
    AnyVector,
    AnyPointer,
    MatchType,
}

fn decode_argument_info(info: usize) -> IrResult<(usize, IitArgKind)> {
    let kind = match info & 7 {
        0 => IitArgKind::Any,
        1 => IitArgKind::AnyInteger,
        2 => IitArgKind::AnyFloat,
        3 => IitArgKind::AnyVector,
        4 => IitArgKind::AnyPointer,
        7 => IitArgKind::MatchType,
        _ => return Err(intrinsic_mismatch()),
    };
    Ok((info >> 3, kind))
}

fn decode_argument_index(info: usize) -> IrResult<usize> {
    decode_argument_info(info).map(|(index, _)| index)
}

fn decode_iit_type(
    entries: &[u8],
    pos: &mut usize,
    last_info: u8,
    out: &mut Vec<IitDescriptor>,
) -> IrResult<()> {
    let info = *entries.get(*pos).ok_or_else(intrinsic_mismatch)?;
    *pos += 1;
    let scalable = last_info == 35;
    match info {
        0 => out.push(IitDescriptor::Void),
        1 => out.push(IitDescriptor::Integer(1)),
        2 => out.push(IitDescriptor::Integer(8)),
        3 => out.push(IitDescriptor::Integer(16)),
        4 => out.push(IitDescriptor::Integer(32)),
        5 => out.push(IitDescriptor::Integer(64)),
        6 => out.push(IitDescriptor::Half),
        7 => out.push(IitDescriptor::Float),
        8 => out.push(IitDescriptor::Double),
        9 => decode_iit_vector(entries, pos, info, out, lanes::<2>(), scalable)?,
        10 => decode_iit_vector(entries, pos, info, out, lanes::<4>(), scalable)?,
        11 => decode_iit_vector(entries, pos, info, out, lanes::<8>(), scalable)?,
        12 => decode_iit_vector(entries, pos, info, out, lanes::<16>(), scalable)?,
        13 => decode_iit_vector(entries, pos, info, out, lanes::<32>(), scalable)?,
        14 => out.push(IitDescriptor::Pointer(AddressSpace::DEFAULT)),
        15 => {
            let (index, kind) = decode_argument_info(next_iit_usize_or_zero(entries, pos))?;
            out.push(IitDescriptor::Argument { index, kind });
        }
        16 => decode_iit_vector(entries, pos, info, out, lanes::<64>(), scalable)?,
        17 => out.push(IitDescriptor::Mmx),
        18 => out.push(IitDescriptor::Token),
        19 => out.push(IitDescriptor::Metadata),
        20 => out.push(IitDescriptor::Struct { elements: 0 }),
        21 => {
            let elements = usize::from(next_iit_byte(entries, pos)?) + 2;
            out.push(IitDescriptor::Struct { elements });
            for _ in 0..elements {
                decode_iit_type(entries, pos, info, out)?;
            }
        }
        22 => out.push(IitDescriptor::ExtendArgument(decode_argument_index(
            next_iit_usize_or_zero(entries, pos),
        )?)),
        23 => out.push(IitDescriptor::TruncArgument(decode_argument_index(
            next_iit_usize_or_zero(entries, pos),
        )?)),
        24 => out.push(IitDescriptor::Pointer(AddressSpace::from(next_iit_byte(
            entries, pos,
        )?))),
        25 => decode_iit_vector(entries, pos, info, out, lanes::<1>(), scalable)?,
        26 => out.push(IitDescriptor::VarArg),
        27 => {
            let argument = next_iit_usize_or_zero(entries, pos);
            let divisor = u32::from(next_iit_byte_or_zero(entries, pos));
            out.push(IitDescriptor::OneNthEltsVecArgument { divisor, argument });
        }
        28 => out.push(IitDescriptor::SameVecWidthArgument(decode_argument_index(
            next_iit_usize_or_zero(entries, pos),
        )?)),
        29 => out.push(IitDescriptor::VecOfAnyPtrsToElt {
            overload: next_iit_usize_or_zero(entries, pos),
            reference: next_iit_usize_or_zero(entries, pos),
        }),
        30 => out.push(IitDescriptor::Integer(128)),
        31 => decode_iit_vector(entries, pos, info, out, lanes::<512>(), scalable)?,
        32 => decode_iit_vector(entries, pos, info, out, lanes::<1024>(), scalable)?,
        33 => out.push(IitDescriptor::Quad),
        34 => out.push(IitDescriptor::VecElementArgument(decode_argument_index(
            next_iit_usize_or_zero(entries, pos),
        )?)),
        35 => decode_iit_type(entries, pos, info, out)?,
        36 => out.push(IitDescriptor::Subdivide2Argument(decode_argument_index(
            next_iit_usize_or_zero(entries, pos),
        )?)),
        37 => out.push(IitDescriptor::Subdivide4Argument(decode_argument_index(
            next_iit_usize_or_zero(entries, pos),
        )?)),
        38 => out.push(IitDescriptor::VecOfBitcastsToInt(decode_argument_index(
            next_iit_usize_or_zero(entries, pos),
        )?)),
        39 => decode_iit_vector(entries, pos, info, out, lanes::<128>(), scalable)?,
        40 => out.push(IitDescriptor::Bfloat),
        41 => decode_iit_vector(entries, pos, info, out, lanes::<256>(), scalable)?,
        42 => out.push(IitDescriptor::Amx),
        43 => out.push(IitDescriptor::PpcQuad),
        44 => decode_iit_vector(entries, pos, info, out, lanes::<3>(), scalable)?,
        45 => out.push(IitDescriptor::Pointer(address_space::<10>())),
        46 => out.push(IitDescriptor::Pointer(address_space::<20>())),
        47 => out.push(IitDescriptor::Integer(2)),
        48 => out.push(IitDescriptor::Integer(4)),
        49 => out.push(IitDescriptor::Aarch64Svcount),
        50 => decode_iit_vector(entries, pos, info, out, lanes::<6>(), scalable)?,
        51 => decode_iit_vector(entries, pos, info, out, lanes::<10>(), scalable)?,
        52 => decode_iit_vector(entries, pos, info, out, lanes::<2048>(), scalable)?,
        53 => decode_iit_vector(entries, pos, info, out, lanes::<4096>(), scalable)?,
        code if code == generated::IIT_WASM_EXNREF => out.push(IitDescriptor::ExnRef),
        _ => return Err(intrinsic_mismatch()),
    }
    Ok(())
}

fn decode_iit_vector(
    entries: &[u8],
    pos: &mut usize,
    info: u8,
    out: &mut Vec<IitDescriptor>,
    width: NonZeroU32,
    scalable: bool,
) -> IrResult<()> {
    out.push(IitDescriptor::Vector { width, scalable });
    decode_iit_type(entries, pos, info, out)
}

fn next_iit_byte(entries: &[u8], pos: &mut usize) -> IrResult<u8> {
    let value = *entries.get(*pos).ok_or_else(intrinsic_mismatch)?;
    *pos += 1;
    Ok(value)
}

fn next_iit_byte_or_zero(entries: &[u8], pos: &mut usize) -> u8 {
    let Some(value) = entries.get(*pos).copied() else {
        return 0;
    };
    *pos += 1;
    value
}

fn next_iit_usize_or_zero(entries: &[u8], pos: &mut usize) -> usize {
    usize::from(next_iit_byte_or_zero(entries, pos))
}

fn decode_fixed_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    descriptors: &mut &[IitDescriptor],
    overloads: &[Type<'ctx, B, C>],
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    let Some((&descriptor, rest)) = descriptors.split_first() else {
        return Err(intrinsic_mismatch());
    };
    *descriptors = rest;

    match descriptor {
        IitDescriptor::Void | IitDescriptor::VarArg => Ok(void_type(module)),
        IitDescriptor::Mmx => fixed_vector_type(module, int_type(module, 64), lanes::<1>()),
        IitDescriptor::Amx => Ok(Type::new(module.module().context().x86_amx(), module)),
        IitDescriptor::ExnRef => Ok(Type::new(module.module().context().wasm_exnref(), module)),
        IitDescriptor::Token => Ok(Type::new(module.module().context().token(), module)),
        IitDescriptor::Metadata => Ok(metadata_type(module)),
        IitDescriptor::Half => Ok(Type::new(module.module().context().half(), module)),
        IitDescriptor::Bfloat => Ok(Type::new(module.module().context().bfloat(), module)),
        IitDescriptor::Float => Ok(Type::new(module.module().context().float(), module)),
        IitDescriptor::Double => Ok(Type::new(module.module().context().double(), module)),
        IitDescriptor::Quad => Ok(Type::new(module.module().context().fp128(), module)),
        IitDescriptor::PpcQuad => Ok(Type::new(module.module().context().ppc_fp128(), module)),
        IitDescriptor::Aarch64Svcount => Ok(target_ext_type(module, "aarch64.svcount", [], [])),
        IitDescriptor::Integer(bits) => Ok(int_type(module, bits)),
        IitDescriptor::Pointer(addr_space) => Ok(ptr_type(module, addr_space)),
        IitDescriptor::Vector { width, scalable } => {
            let elem = decode_fixed_type(module, descriptors, overloads)?;
            if scalable {
                scalable_vector_type(module, elem, width)
            } else {
                fixed_vector_type(module, elem, width)
            }
        }
        IitDescriptor::Struct { elements } => {
            let mut fields = Vec::with_capacity(elements);
            for _ in 0..elements {
                fields.push(
                    decode_fixed_type(module, descriptors, overloads)?.slot_trusting_same_module(),
                );
            }
            Ok(Type::new(
                module
                    .module()
                    .context()
                    .literal_struct_type(fields.into_boxed_slice(), false),
                module,
            ))
        }
        IitDescriptor::Argument { index, kind } => {
            let ty = *overloads.get(index).ok_or_else(intrinsic_mismatch)?;
            validate_overload_kind(ty, kind)?;
            Ok(ty)
        }
        IitDescriptor::ExtendArgument(index) => {
            let ty = *overloads.get(index).ok_or_else(intrinsic_mismatch)?;
            extend_integer_type(module, ty)
        }
        IitDescriptor::TruncArgument(index) => {
            let ty = *overloads.get(index).ok_or_else(intrinsic_mismatch)?;
            trunc_argument_type(module, ty)
        }
        IitDescriptor::SameVecWidthArgument(index) => {
            let elem = decode_fixed_type(module, descriptors, overloads)?;
            let ty = *overloads.get(index).ok_or_else(intrinsic_mismatch)?;
            same_vector_width_type(module, ty, elem)
        }
        IitDescriptor::VecElementArgument(index) => {
            let ty = *overloads.get(index).ok_or_else(intrinsic_mismatch)?;
            vector_element_or_self(module, ty)
        }
        IitDescriptor::VecOfAnyPtrsToElt { overload, .. } => {
            let ty = *overloads.get(overload).ok_or_else(intrinsic_mismatch)?;
            require_pointer_vector(ty)?;
            Ok(ty)
        }
        IitDescriptor::OneNthEltsVecArgument { divisor, argument } => {
            let ty = *overloads.get(argument).ok_or_else(intrinsic_mismatch)?;
            one_nth_vector_type(module, ty, divisor)
        }
        IitDescriptor::Subdivide2Argument(index) => {
            let ty = *overloads.get(index).ok_or_else(intrinsic_mismatch)?;
            subdivide_vector_type(module, ty, 1)
        }
        IitDescriptor::Subdivide4Argument(index) => {
            let ty = *overloads.get(index).ok_or_else(intrinsic_mismatch)?;
            subdivide_vector_type(module, ty, 2)
        }
        IitDescriptor::VecOfBitcastsToInt(index) => {
            let ty = *overloads.get(index).ok_or_else(intrinsic_mismatch)?;
            vector_of_bitcasts_to_int(module, ty)
        }
    }
}

fn validate_overload_kind<'ctx, B, C>(ty: Type<'ctx, B, C>, kind: IitArgKind) -> IrResult<()>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    let ok = match kind {
        IitArgKind::Any | IitArgKind::MatchType => true,
        IitArgKind::AnyInteger => ty.is_int_or_int_vector(),
        IitArgKind::AnyFloat => ty.is_float_or_float_vector(),
        IitArgKind::AnyVector => ty.is_vector(),
        IitArgKind::AnyPointer => ty.is_pointer(),
    };
    if ok {
        Ok(())
    } else {
        Err(intrinsic_mismatch())
    }
}

/// `FunctionType::get`, for the decoders and the demangler here. The two
/// asserts in `FunctionType::FunctionType` — `isValidReturnType`, then
/// `isValidArgumentType` for each parameter in order — are checked and refused
/// as a mismatch, for the reasons [`fixed_vector_type`] gives.
fn fn_type_with_var_arg<'ctx, B, C, I>(
    module: ModuleRef<'ctx, B, C>,
    ret: Type<'ctx, B, C>,
    params: I,
    is_var_arg: bool,
) -> IrResult<FunctionType<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    I: IntoIterator<Item = Type<'ctx, B, C>>,
{
    if !ret.is_valid_function_return() {
        return Err(intrinsic_mismatch());
    }
    let param_ids = params
        .into_iter()
        .map(|param| {
            if param.is_valid_function_argument() {
                Ok(param.slot_trusting_same_module())
            } else {
                Err(intrinsic_mismatch())
            }
        })
        .collect::<IrResult<Box<[_]>>>()?;
    let id = module.module().context().function_type(
        ret.slot_trusting_same_module(),
        param_ids,
        is_var_arg,
    )?;
    Ok(FunctionType::new(id, module))
}

/// `ScalableVectorType::get`, for the decoders and matchers here: its
/// `MinNumElts > 0` assert is `min`'s type, and its `isValidElementType`
/// assert is checked and refused as a mismatch, for the reasons
/// [`fixed_vector_type`] gives.
fn scalable_vector_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    elem: Type<'ctx, B, C>,
    min: NonZeroU32,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    if !elem.is_valid_vector_element() {
        return Err(intrinsic_mismatch());
    }
    Ok(Type::new(
        module
            .module()
            .context()
            .scalable_vector_type(elem.slot_trusting_same_module(), min),
        module,
    ))
}

/// `ArrayType::get`, for the demangler here: its `isValidElementType` assert
/// — `ArrayType::isValidElementType` — is checked and refused as a mismatch,
/// for the reasons [`fixed_vector_type`] gives.
fn array_type<'ctx, B, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    elem: Type<'ctx, B, C>,
    n: u64,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
{
    if !elem.is_valid_array_element() {
        return Err(intrinsic_mismatch());
    }
    Ok(Type::new(
        module
            .module()
            .context()
            .array_type(elem.slot_trusting_same_module(), n),
        module,
    ))
}

fn target_ext_type<'ctx, B, C, Types, Ints>(
    module: ModuleRef<'ctx, B, C>,
    name: &str,
    type_params: Types,
    int_params: Ints,
) -> Type<'ctx, B, C>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    Types: IntoIterator<Item = Type<'ctx, B, C>>,
    Ints: IntoIterator<Item = u32>,
{
    let type_ids: Box<[_]> = type_params
        .into_iter()
        .map(TypeSlotAccess::slot_trusting_same_module)
        .collect();
    let int_params: Box<[_]> = int_params.into_iter().collect();
    Type::new(
        module
            .module()
            .context()
            .target_ext_type(name.to_owned(), type_ids, int_params),
        module,
    )
}

pub(crate) fn extend_integer_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    ty: Type<'ctx, B, C>,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    match ty.data() {
        // `Type::getExtendedType` doubles the width through `IntegerType::get`,
        // which asserts `MAX_INT_BITS`.
        TypeData::Integer { bits } => bits
            .checked_mul(2)
            .filter(|width| *width <= MAX_INT_BITS)
            .map(|width| int_type(module, width))
            .ok_or_else(intrinsic_mismatch),
        TypeData::FixedVector { elem, n } => {
            let elem_ty = Type::new(*elem, module);
            fixed_vector_type(module, extend_integer_type(module, elem_ty)?, *n)
        }
        TypeData::ScalableVector { elem, min } => {
            let elem_ty = Type::new(*elem, module);
            scalable_vector_type(module, extend_integer_type(module, elem_ty)?, *min)
        }
        _ => Err(intrinsic_mismatch()),
    }
}

pub(crate) fn trunc_argument_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    ty: Type<'ctx, B, C>,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    match ty.data() {
        TypeData::Integer { bits } if bits % 2 == 0 => Ok(int_type(module, bits / 2)),
        TypeData::FixedVector { elem, n } => {
            let elem_ty = Type::new(*elem, module);
            fixed_vector_type(module, truncated_vector_element_type(module, elem_ty)?, *n)
        }
        TypeData::ScalableVector { elem, min } => {
            let elem_ty = Type::new(*elem, module);
            scalable_vector_type(
                module,
                truncated_vector_element_type(module, elem_ty)?,
                *min,
            )
        }
        _ => Err(intrinsic_mismatch()),
    }
}

fn same_vector_width_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    reference: Type<'ctx, B, C>,
    elem: Type<'ctx, B, C>,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    match reference.data() {
        TypeData::FixedVector { n, .. } => fixed_vector_type(module, elem, *n),
        TypeData::ScalableVector { min, .. } => scalable_vector_type(module, elem, *min),
        _ => Ok(elem),
    }
}

fn vector_element_or_self<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    ty: Type<'ctx, B, C>,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    match ty.data() {
        TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => {
            Ok(Type::new(*elem, module))
        }
        _ => Err(intrinsic_mismatch()),
    }
}

/// `IntegerType::get` of an element's `getPrimitiveSizeInBits`, as
/// `VectorType::getInteger` reads it. `element` is a vector's element, so its
/// scalar size is its primitive size.
fn integer_type_matching_primitive_size<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    element: Type<'ctx, B, C>,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    let bits = element.scalar_size_in_bits();
    if bits == 0 {
        return Err(intrinsic_mismatch());
    }
    Ok(int_type(module, bits))
}

pub(crate) fn vector_of_bitcasts_to_int<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    ty: Type<'ctx, B, C>,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    match ty.data() {
        TypeData::FixedVector { elem, n } => {
            let elem_ty = Type::new(*elem, module);
            fixed_vector_type(
                module,
                integer_type_matching_primitive_size(module, elem_ty)?,
                *n,
            )
        }
        TypeData::ScalableVector { elem, min } => {
            let elem_ty = Type::new(*elem, module);
            scalable_vector_type(
                module,
                integer_type_matching_primitive_size(module, elem_ty)?,
                *min,
            )
        }
        _ => Err(intrinsic_mismatch()),
    }
}

pub(crate) fn one_nth_vector_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    ty: Type<'ctx, B, C>,
    divisor: u32,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    if divisor == 0 {
        return Err(intrinsic_mismatch());
    }
    // `VectorType::getOneNthElementsVectorType` asserts
    // `isKnownMultipleOf(Denominator)` and passes `divideCoefficientBy`'s
    // quotient to `VectorType::get`, which asserts it is not zero. A non-zero
    // multiple of a non-zero divisor has a non-zero quotient, so the
    // `NonZeroU32::new` below never answers `None`; the routine's mismatch is
    // what it would report if it did.
    match ty.data() {
        TypeData::FixedVector { elem, n } if n.get() % divisor == 0 => {
            let quotient = NonZeroU32::new(n.get() / divisor).ok_or_else(intrinsic_mismatch)?;
            fixed_vector_type(module, Type::new(*elem, module), quotient)
        }
        TypeData::ScalableVector { elem, min } if min.get() % divisor == 0 => {
            let quotient = NonZeroU32::new(min.get() / divisor).ok_or_else(intrinsic_mismatch)?;
            scalable_vector_type(module, Type::new(*elem, module), quotient)
        }
        _ => Err(intrinsic_mismatch()),
    }
}

fn truncated_vector_element_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    elem: Type<'ctx, B, C>,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    match elem.data() {
        TypeData::Double => Ok(Type::new(module.module().context().float(), module)),
        TypeData::Float => Ok(Type::new(module.module().context().half(), module)),
        TypeData::Half
        | TypeData::Bfloat
        | TypeData::X86Fp80
        | TypeData::PpcFp128
        | TypeData::Fp128 => Err(intrinsic_mismatch()),
        _ => {
            let bits = elem.scalar_size_in_bits();
            if bits == 0 || !bits.is_multiple_of(2) {
                return Err(intrinsic_mismatch());
            }
            Ok(int_type(module, bits / 2))
        }
    }
}

pub(crate) fn double_elements_vector_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    ty: Type<'ctx, B, C>,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    // `VectorType::getDoubleElementsVectorType` asserts the doubled count fits
    // in `unsigned`; doubling a non-zero count stays non-zero.
    let doubled = |count: NonZeroU32| {
        count
            .checked_mul(lanes::<2>())
            .ok_or_else(intrinsic_mismatch)
    };
    match ty.data() {
        TypeData::FixedVector { elem, n } => {
            fixed_vector_type(module, Type::new(*elem, module), doubled(*n)?)
        }
        TypeData::ScalableVector { elem, min } => {
            scalable_vector_type(module, Type::new(*elem, module), doubled(*min)?)
        }
        _ => Err(intrinsic_mismatch()),
    }
}

pub(crate) fn subdivide_vector_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    mut ty: Type<'ctx, B, C>,
    subdivisions: u32,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    for _ in 0..subdivisions {
        ty = double_elements_vector_type(module, ty)?;
        ty = trunc_argument_type(module, ty)?;
    }
    Ok(ty)
}

fn intrinsic_mismatch() -> IrError {
    IrError::InvalidOperation {
        message: "intrinsic signature mismatch",
    }
}

/// `FixedVectorType::get`, for the decoders and matchers here. Its
/// `NumElts > 0` assert is `lanes`'s type. Its `isValidElementType` assert —
/// `VectorType::isValidElementType` — is checked, because an element can
/// arrive from an overload type or a demangled name, and a failure is this
/// file's [`intrinsic_mismatch`]: every route here (by name, through
/// `IntrinsicDescriptor::new`'s IIT decode, through the signature matcher) is
/// asking whether a signature fits the intrinsic, and an overload that would
/// need an invalid vector does not fit — upstream can only assert there.
fn fixed_vector_type<'ctx, B, C>(
    module: ModuleRef<'ctx, B, C>,
    elem: Type<'ctx, B, C>,
    lanes: NonZeroU32,
) -> IrResult<Type<'ctx, B, C>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    if !elem.is_valid_vector_element() {
        return Err(intrinsic_mismatch());
    }
    let id = module
        .module()
        .context()
        .fixed_vector_type(elem.slot_trusting_same_module(), lanes);
    Ok(Type::new(id, module))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_type<'ctx, B, C: Capability>(
        module: ModuleRef<'ctx, B, C>,
        sample: &IntrinsicSampleType,
    ) -> Type<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        match sample {
            IntrinsicSampleType::Int(bits) => int_type(module, *bits),
            IntrinsicSampleType::Float(name) => match *name {
                "f16" => Type::new(module.module().context().half(), module),
                "bf16" => Type::new(module.module().context().bfloat(), module),
                "f32" => Type::new(module.module().context().float(), module),
                "f64" => Type::new(module.module().context().double(), module),
                "f80" => Type::new(module.module().context().x86_fp80(), module),
                "f128" => Type::new(module.module().context().fp128(), module),
                "ppcf128" => Type::new(module.module().context().ppc_fp128(), module),
                other => panic!("unsupported generated sample float `{other}`"),
            },
            IntrinsicSampleType::Pointer(addr_space) => ptr_type(
                module,
                AddressSpace::new(*addr_space).expect("a generated sample's space fits 24 bits"),
            ),
            IntrinsicSampleType::FixedVector {
                lanes: count,
                element,
            } => {
                let count = NonZeroU32::new(*count).expect("a generated sample vector has lanes");
                fixed_vector_type(module, sample_type(module, element), count)
                    .expect("a generated sample vector's element is a vector element")
            }
        }
    }

    /// `sample`, widened to `<4 x T>` where the overload slot it was drawn
    /// for admits a vector. A scalar integer or floating-point sample comes
    /// only from an `llvm_any_ty`, `llvm_anyint_ty` or `llvm_anyfloat_ty` slot
    /// (`sample_for_overload_slot` in `llvmkit-tablegen`), and
    /// `matchIntrinsicType` (`llvm/lib/IR/Intrinsics.cpp`) admits a vector for
    /// each: `AK_Any` matches anything, `AK_AnyInteger` asks
    /// `isIntOrIntVectorTy`, `AK_AnyFloat` asks `isFPOrFPVectorTy`. A pointer
    /// sample stays scalar — `AK_AnyPointer` asks `isa<PointerType>` — and a
    /// vector sample is already one.
    fn widened_sample_type<'ctx, B, C: Capability>(
        module: ModuleRef<'ctx, B, C>,
        sample: &IntrinsicSampleType,
    ) -> Type<'ctx, B, C>
    where
        B: ModuleBrand + 'ctx,
    {
        match sample {
            IntrinsicSampleType::Int(_) | IntrinsicSampleType::Float(_) => {
                fixed_vector_type(module, sample_type(module, sample), lanes::<4>())
                    .expect("an integer or float sample is a vector element")
            }
            IntrinsicSampleType::Pointer(_) | IntrinsicSampleType::FixedVector { .. } => {
                sample_type(module, sample)
            }
        }
    }

    fn preview_entries(entries: &[u8]) -> &[u8] {
        let preview_len = entries.len().min(32);
        &entries[..preview_len]
    }

    /// The decoders' vector helpers refuse an element
    /// `VectorType::isValidElementType` refuses — the assert in
    /// `FixedVectorType::get` / `ScalableVectorType::get`
    /// (`llvm/lib/IR/Type.cpp`) — as this file's signature mismatch, the error
    /// its other refusals are, not as `IrError::InvalidTypeComponent`. `i32` is
    /// the positive control.
    ///
    /// llvmkit-specific (D10): upstream asserts.
    #[test]
    fn the_vector_helpers_refuse_an_invalid_element_as_a_mismatch() -> IrResult<()> {
        let module = crate::module_new!("intrinsic-vector-helpers")?;
        let module_ref = module.capability_ref();
        let void = void_type(module_ref);
        assert_eq!(
            fixed_vector_type(module_ref, void, lanes::<4>()),
            Err(intrinsic_mismatch())
        );
        assert_eq!(
            scalable_vector_type(module_ref, void, lanes::<4>()),
            Err(intrinsic_mismatch())
        );
        let i32_ty = module.i32_type().as_type();
        fixed_vector_type(module_ref, i32_ty, lanes::<4>())?;
        scalable_vector_type(module_ref, i32_ty, lanes::<4>())?;
        Ok(())
    }

    /// The decoders' array helper refuses an element
    /// `ArrayType::isValidElementType` refuses — the assert in
    /// `ArrayType::get` (`llvm/lib/IR/Type.cpp`) — as this file's signature
    /// mismatch, as the vector helpers do. `x86_amx`, which a struct accepts
    /// and an array does not, and `void` are refused; `i32` is the positive
    /// control.
    ///
    /// llvmkit-specific (D10): upstream asserts.
    #[test]
    fn the_array_helper_refuses_an_invalid_element_as_a_mismatch() -> IrResult<()> {
        let module = crate::module_new!("intrinsic-array-helper")?;
        let module_ref = module.capability_ref();
        let x86_amx = Type::new(module_ref.module().context().x86_amx(), module_ref);
        assert_eq!(
            array_type(module_ref, x86_amx, 2),
            Err(intrinsic_mismatch())
        );
        let void = void_type(module_ref);
        assert_eq!(array_type(module_ref, void, 2), Err(intrinsic_mismatch()));
        let i32_ty = module.i32_type().as_type();
        array_type(module_ref, i32_ty, 2)?;
        Ok(())
    }

    /// Every type `append_mangled_type` spells demangles back to itself and
    /// consumes its whole spelling — one row per arm of the mangler, with the
    /// zero-length array and nested shapes among them — and the types
    /// `getMangledTypeStr` (`lib/IR/Intrinsics.cpp`) has no spelling for are
    /// refused rather than spelled. The one collision is upstream's own: a
    /// literal struct is spelled `sl_…s` whether or not it is packed, so a
    /// packed one demangles to its unpacked twin.
    ///
    /// llvmkit-specific law (D10), no upstream counterpart: upstream names a
    /// declaration from its types and never reads a name back. Its absence let
    /// the demangler refuse the `a0i32` the mangler writes for `[0 x i32]`,
    /// let the mangler write `token`, `label` and a typed pointer's `p0`,
    /// which `getMangledTypeStr` reaches `llvm_unreachable` with, and an
    /// `exnref` the demangler did not read, and let the demangler's
    /// `taarch64.svcountt` arm report the length of the text after the
    /// spelling as the length it read — so the
    /// `llvm.aarch64.sve.convert.to.svbool.taarch64.svcountt` that
    /// `test/CodeGen/AArch64/sve-intrinsics-reinterpret.ll` declares did not
    /// demangle.
    #[test]
    fn every_mangled_type_demangles_to_itself() -> IrResult<()> {
        let mut module_owner = crate::module_new!("intrinsic-mangling")?;
        let mut module_key = module_owner.layout_token();
        let module = module_key.module();
        let module_ref = module.capability_ref();
        let context = module_ref.module().context();
        let i32_ty = module.i32_type().as_type();
        let f32_ty = module.f32_type().as_type();
        let ptr_ty = ptr_type(module_ref, AddressSpace::DEFAULT);
        let spelled = [
            void_type(module_ref),
            metadata_type(module_ref),
            module.half_type().as_type(),
            module.bfloat_type().as_type(),
            f32_ty,
            module.f64_type().as_type(),
            module.x86_fp80_type().as_type(),
            module.fp128_type().as_type(),
            module.ppc_fp128_type().as_type(),
            Type::new(context.x86_amx(), module_ref),
            Type::new(context.wasm_exnref(), module_ref),
            module.i1_type().as_type(),
            i32_ty,
            int_type(module_ref, 128),
            ptr_ty,
            ptr_type(module_ref, address_space::<3>()),
            array_type(module_ref, i32_ty, 0)?,
            array_type(module_ref, i32_ty, 2)?,
            array_type(module_ref, array_type(module_ref, f32_ty, 3)?, 2)?,
            fixed_vector_type(module_ref, i32_ty, lanes::<4>())?,
            fixed_vector_type(module_ref, ptr_ty, lanes::<2>())?,
            scalable_vector_type(module_ref, module.i64_type().as_type(), lanes::<2>())?,
            array_type(
                module_ref,
                fixed_vector_type(module_ref, f32_ty, lanes::<4>())?,
                2,
            )?,
            fn_type_with_var_arg(module_ref, i32_ty, [i32_ty, ptr_ty], false)?.as_type(),
            fn_type_with_var_arg(module_ref, void_type(module_ref), [i32_ty], true)?.as_type(),
            module.struct_type([i32_ty, ptr_ty])?.as_type(),
            module_key.types().opaque_struct("named")?.as_type(),
            target_ext_type(module_ref, "aarch64.svcount", [], []),
            target_ext_type(module_ref, "spirv.Image", [void_type(module_ref)], [0, 1]),
        ];
        for ty in spelled {
            let mut name = String::new();
            assert!(
                append_mangled_type(ty, &mut name).is_ok(),
                "`{ty}` has a spelling"
            );
            let (back, consumed) = parse_mangled_type_prefix(module_ref, &name)?;
            assert_eq!((back, consumed), (ty, name.len()), "`{name}` spells `{ty}`");
            // As one overload of several: the prefix ends where the spelling
            // does, which is what the overload-list demangler slices on.
            let followed = format!("{name}.i32");
            let (back, consumed) = parse_mangled_type_prefix(module_ref, &followed)?;
            assert_eq!(
                (back, consumed),
                (ty, name.len()),
                "`{followed}` starts with `{ty}`"
            );
        }

        // The function arm's whole spelling: `"f_"`, the result, a named
        // struct's `"s_" + name + "s"`, a pointer, `"vararg"`, and the closing
        // `"f"`.
        let point = module_key.types().get_or_insert_named_struct("Point")?;
        module_key
            .types()
            .set_struct_body_dyn(point, [i32_ty], false)?;
        let with_struct =
            fn_type_with_var_arg(module_ref, i32_ty, [point.as_type(), ptr_ty], true)?.as_type();
        let mut name = String::new();
        assert!(append_mangled_type(with_struct, &mut name).is_ok());
        assert_eq!(name, "f_i32s_Pointsp0varargf");
        let (back, consumed) = parse_mangled_type_prefix(module_ref, &name)?;
        assert_eq!((back, consumed), (with_struct, name.len()));

        let packed = module.packed_struct_type([i32_ty])?.as_type();
        let mut name = String::new();
        assert!(append_mangled_type(packed, &mut name).is_ok());
        assert_eq!(name, "sl_i32s");
        let (back, _) = parse_mangled_type_prefix(module_ref, &name)?;
        assert_eq!(back, module.struct_type([i32_ty])?.as_type());

        // A named struct followed by another overload: the first `s` from the
        // right closes the second overload, and the name before it is no
        // struct, so the scan moves on to `named`.
        let followed = "s_nameds.sl_i32s";
        let (back, consumed) = parse_mangled_type_prefix(module_ref, followed)?;
        assert_eq!(
            (back, consumed),
            (
                module_key.types().opaque_struct("named")?.as_type(),
                "s_nameds".len()
            )
        );

        // Spellings no type mangles to: the demangler refuses them rather
        // than build the type they describe — a literal struct of an element
        // no struct may hold, a function type no function may have, an integer
        // outside `IntegerType`'s bounds, and a struct the module does not
        // hold.
        for name in [
            "sl_isVoids",
            "sl_Metadatas",
            "f_i32isVoidf",
            "f_Metadataf",
            "i16777216",
            "p16777216",
            "s_absents",
        ] {
            assert!(
                parse_mangled_type_prefix(module_ref, name).is_err(),
                "`{name}` spells no type"
            );
        }
        assert!(
            context.named_struct("absent").is_none(),
            "demangling created `%absent`"
        );

        for ty in [
            Type::new(context.token(), module_ref),
            Type::new(context.label(), module_ref),
        ] {
            assert!(
                matches!(
                    append_mangled_type(ty, &mut String::new()),
                    Err(Unmangleable::Unhandled)
                ),
                "`{ty}` has no `getMangledTypeStr` spelling"
            );
        }
        Ok(())
    }

    /// Mirrors `llvm/lib/IR/Intrinsics.cpp::matchIntrinsicType`:
    /// `IITDescriptor::VecElementArgument` compares against the element type
    /// for vector overloads and rejects scalar overloads.
    #[test]
    fn vec_element_argument_requires_vector_overload() -> IrResult<()> {
        let module = crate::module_new!("intrinsic-vec-element")?;
        let module_ref = module.capability_ref();
        let i32_ty = module.i32_type().as_type();
        let vector_ty = fixed_vector_type(module_ref, i32_ty, lanes::<4>())?;

        assert_eq!(vector_element_or_self(module_ref, vector_ty)?, i32_ty);
        assert!(vector_element_or_self(module_ref, i32_ty).is_err());
        Ok(())
    }

    /// Mirrors `llvm/include/llvm/IR/DerivedTypes.h::getSubdividedVectorType`:
    /// subdivision doubles the lane count while halving the element bit width.
    #[test]
    fn subdivide_argument_halves_element_width_and_doubles_lanes() -> IrResult<()> {
        let module = crate::module_new!("intrinsic-subdivide")?;
        let module_ref = module.capability_ref();
        let vector_ty = fixed_vector_type(module_ref, module.i64_type().as_type(), lanes::<4>())?;
        let subdivided_once = subdivide_vector_type(module_ref, vector_ty, 1)?;
        let subdivided_twice = subdivide_vector_type(module_ref, vector_ty, 2)?;

        assert_eq!(format!("{subdivided_once}"), "<8 x i32>");
        assert_eq!(format!("{subdivided_twice}"), "<16 x i16>");
        Ok(())
    }

    /// Mirrors `llvm/lib/IR/Intrinsics.cpp::matchIntrinsicType`:
    /// `IITDescriptor::Subdivide2Argument` applies one subdivision and
    /// `IITDescriptor::Subdivide4Argument` applies two subdivisions.
    #[test]
    fn subdivide_argument_matcher_uses_llvm_subdivision_counts() -> IrResult<()> {
        let module = crate::module_new!("intrinsic-subdivide-match")?;
        let module_ref = module.capability_ref();
        let vector_ty = fixed_vector_type(module_ref, module.i64_type().as_type(), lanes::<4>())?;
        let mut overloads = vec![Some(vector_ty)];

        let subdivide2 = [IitDescriptor::Subdivide2Argument(0)];
        let mut subdivide2_descriptors = subdivide2.as_slice();
        match_fixed_type(
            module_ref,
            &mut subdivide2_descriptors,
            &mut overloads,
            fixed_vector_type(module_ref, module.i32_type().as_type(), lanes::<8>())?,
        )?;

        let subdivide4 = [IitDescriptor::Subdivide4Argument(0)];
        let mut subdivide4_descriptors = subdivide4.as_slice();
        match_fixed_type(
            module_ref,
            &mut subdivide4_descriptors,
            &mut overloads,
            fixed_vector_type(module_ref, module.i16_type().as_type(), lanes::<16>())?,
        )?;
        Ok(())
    }

    /// Mirrors `llvm/include/llvm/IR/DerivedTypes.h::getInteger`:
    /// `IITDescriptor::VecOfBitcastsToInt` preserves vector shape and replaces
    /// each element with an integer of the same primitive bit width.
    #[test]
    fn vec_of_bitcasts_to_int_preserves_shape_and_integerizes_element() -> IrResult<()> {
        let module = crate::module_new!("intrinsic-vector-bitcast-int")?;
        let module_ref = module.capability_ref();
        let f32_vec = fixed_vector_type(module_ref, module.f32_type().as_type(), lanes::<4>())?;
        let i32_vec = vector_of_bitcasts_to_int(module_ref, f32_vec)?;

        assert_eq!(format!("{i32_vec}"), "<4 x i32>");
        assert!(vector_of_bitcasts_to_int(module_ref, module.f32_type().as_type()).is_err());
        Ok(())
    }

    /// Mirrors `llvm/lib/IR/Intrinsics.cpp::matchIntrinsicType`:
    /// `IITDescriptor::VecOfBitcastsToInt` compares against
    /// `VectorType::getInteger` for the referenced vector overload.
    #[test]
    fn vec_of_bitcasts_to_int_matcher_compares_integer_vector() -> IrResult<()> {
        let module = crate::module_new!("intrinsic-vector-bitcast-int-match")?;
        let module_ref = module.capability_ref();
        let f32_vec = fixed_vector_type(module_ref, module.f32_type().as_type(), lanes::<4>())?;
        let i32_vec = fixed_vector_type(module_ref, module.i32_type().as_type(), lanes::<4>())?;
        let mut overloads = vec![Some(f32_vec)];

        let descriptors = [IitDescriptor::VecOfBitcastsToInt(0)];
        let mut descriptors = descriptors.as_slice();
        match_fixed_type(module_ref, &mut descriptors, &mut overloads, i32_vec)?;
        Ok(())
    }

    /// Mirrors `llvm/lib/IR/Intrinsics.cpp::getIntrinsicInfoTableEntries`:
    /// every generated intrinsic ID has decodable IIT entries, and every
    /// non-overloaded intrinsic can materialize a concrete function type.
    #[test]
    fn all_generated_intrinsics_decode_iit_entries() -> IrResult<()> {
        let module = crate::module_new!("generated-all")?;
        for id in IntrinsicId::all() {
            let raw_entries = iit_entries(id.record())
                .unwrap_or_else(|| panic!("{}#{} has no IIT entries", id.enum_name(), id.raw()));
            let descriptors = iit_descriptors(id.record()).unwrap_or_else(|err| {
                panic!(
                    "{}#{} descriptor decode failed for entries {:?}: {err}",
                    id.enum_name(),
                    id.raw(),
                    preview_entries(raw_entries.as_ref())
                )
            });
            if !id.is_overloaded() {
                let descriptor = IntrinsicDescriptor::new(id, Vec::<Type<'_, _>>::new())
                    .unwrap_or_else(|err| {
                        panic!("{}#{} descriptor failed: {err}", id.enum_name(), id.raw())
                    });
                descriptor.function_type(&module).unwrap_or_else(|err| {
                    panic!(
                        "{}#{} function type failed for descriptors {:?}: {err}",
                        id.enum_name(),
                        id.raw(),
                        descriptors
                    )
                });
            }
        }
        Ok(())
    }

    /// Every generated sample overload that has a scalar integer or
    /// floating-point sample declares again with each such sample widened to
    /// `<4 x T>` (`widened_sample_type`); the others, whose widened form is
    /// their scalar form, are passed over.
    /// `generated_all_intrinsic_names_lookup_and_decode` declares the scalar
    /// samples only, which is how a vector `llvm.scmp` went undeclarable
    /// unnoticed: `getIntrinsicArgAttributeSet` (emitted by
    /// `llvm/utils/TableGen/Basic/IntrinsicEmitter.cpp`) sizes `int_scmp`'s
    /// `Range<RetIndex, -1, 2>` by `ArgType->getScalarSizeInBits()`, and
    /// llvmkit asked for a scalar integer. Every widened descriptor must build
    /// and declare, as the scalar ones must. llvmkit-specific: no upstream
    /// unit test declares every intrinsic. Positive control: `llvm.scmp` and
    /// `llvm.ucmp` are among the declared.
    #[test]
    fn generated_sample_overloads_declare_with_vector_samples() -> IrResult<()> {
        let mut module_owner = crate::module_new!("generated-vector-samples")?;
        let mut module_layout = module_owner.layout_token();
        let module = module_layout.module();
        let module_ref = module.capability_ref();
        let mut declared = Vec::new();
        for sample in generated::SAMPLE_OVERLOADS {
            if !sample.overloads.iter().any(|overload| {
                matches!(
                    overload,
                    IntrinsicSampleType::Int(_) | IntrinsicSampleType::Float(_)
                )
            }) {
                continue;
            }
            let id = IntrinsicId::from_raw(sample.raw_id).ok_or(IrError::InvalidOperation {
                message: "generated sample intrinsic id is out of range",
            })?;
            let overloads = sample
                .overloads
                .iter()
                .map(|overload| widened_sample_type(module_ref, overload))
                .collect::<Vec<_>>();
            let descriptor = IntrinsicDescriptor::new(id, overloads).unwrap_or_else(|err| {
                panic!(
                    "{}#{} widened sample descriptor failed: {err}",
                    id.enum_name(),
                    id.raw()
                )
            });
            module_layout
                .globals()
                .get_or_insert_intrinsic_declaration(&descriptor)
                .unwrap_or_else(|err| {
                    panic!(
                        "{}#{} widened sample declaration failed: {err}",
                        id.enum_name(),
                        id.raw()
                    )
                });
            declared.push(id);
        }
        for name in ["llvm.scmp", "llvm.ucmp"] {
            let id = IntrinsicId::lookup(name).ok_or(IrError::UnknownIntrinsic {
                name: name.to_owned(),
            })?;
            assert!(
                declared.contains(&id),
                "{name}'s widened sample was not declared"
            );
        }
        Ok(())
    }

    /// Mirrors `llvm/lib/IR/Intrinsics.cpp::lookupIntrinsicID`,
    /// `llvm/lib/IR/Intrinsics.cpp::getIntrinsicInfoTableEntries`, and
    /// `llvm/utils/TableGen/Basic/IntrinsicEmitter.cpp`: every generated
    /// intrinsic ID resolves from its base name, every fixed-signature intrinsic
    /// can be declared, and every generated sample overload can be declared.
    #[test]
    fn generated_all_intrinsic_names_lookup_and_decode() -> IrResult<()> {
        let mut module_owner = crate::module_new!("generated-all-names")?;
        let mut module_layout = module_owner.layout_token();
        let module = module_layout.module();
        for id in IntrinsicId::all() {
            let resolved = resolve_intrinsic_name(id.base_name());
            assert_eq!(
                resolved,
                IntrinsicNameResolution::Known(id),
                "{}#{} base name `{}` resolved as {resolved:?}",
                id.enum_name(),
                id.raw(),
                id.base_name()
            );

            if !id.is_overloaded() {
                let descriptor = IntrinsicDescriptor::new(id, Vec::<Type<'_, _>>::new())
                    .unwrap_or_else(|err| {
                        panic!("{}#{} descriptor failed: {err}", id.enum_name(), id.raw())
                    });
                descriptor.function_type(module).unwrap_or_else(|err| {
                    panic!(
                        "{}#{} function type failed before declaration insertion: {err}",
                        id.enum_name(),
                        id.raw()
                    )
                });
                module_layout
                    .globals()
                    .get_or_insert_intrinsic_declaration(&descriptor)
                    .unwrap_or_else(|err| {
                        panic!(
                            "{}#{} declaration insertion failed: {err}",
                            id.enum_name(),
                            id.raw()
                        )
                    });
            }
        }

        for sample in generated::SAMPLE_OVERLOADS {
            let id = IntrinsicId::from_raw(sample.raw_id).ok_or(IrError::InvalidOperation {
                message: "generated sample intrinsic id is out of range",
            })?;
            let overloads = sample
                .overloads
                .iter()
                .map(|sample| sample_type(module.capability_ref(), sample))
                .collect::<Vec<_>>();
            let descriptor = IntrinsicDescriptor::new(id, overloads).unwrap_or_else(|err| {
                panic!(
                    "{}#{} sample descriptor failed for {} overload(s): {err}",
                    id.enum_name(),
                    id.raw(),
                    sample.overloads.len()
                )
            });
            descriptor.function_type(module).unwrap_or_else(|err| {
                panic!(
                    "{}#{} sample function type failed before declaration insertion: {err}",
                    id.enum_name(),
                    id.raw()
                )
            });
            module_layout
                .globals()
                .get_or_insert_intrinsic_declaration(&descriptor)
                .unwrap_or_else(|err| {
                    panic!(
                        "{}#{} sample declaration insertion failed: {err}",
                        id.enum_name(),
                        id.raw()
                    )
                });
        }

        module.verify_borrowed()
    }

    /// Mirrors `llvm/utils/TableGen/Basic/IntrinsicEmitter.cpp` sample overload
    /// emission and `llvm/lib/IR/Intrinsics.cpp::getIntrinsicInfoTableEntries`:
    /// every generated sample overload decodes, mangles, and matches back to the
    /// same intrinsic descriptor.
    #[test]
    fn generated_sample_overloads_decode_and_match() -> IrResult<()> {
        let module = crate::module_new!("generated-samples")?;
        assert!(!generated::SAMPLE_OVERLOADS.is_empty());
        for sample in generated::SAMPLE_OVERLOADS {
            let id = IntrinsicId::from_raw(sample.raw_id).ok_or(IrError::InvalidOperation {
                message: "generated sample intrinsic id is out of range",
            })?;
            let overloads = sample
                .overloads
                .iter()
                .map(|sample| sample_type(module.capability_ref(), sample))
                .collect::<Vec<_>>();
            let raw_entries = iit_entries(id.record())
                .unwrap_or_else(|| panic!("{}#{} has no IIT entries", id.enum_name(), id.raw()));
            let descriptors = iit_descriptors(id.record()).unwrap_or_else(|err| {
                panic!(
                    "{}#{} descriptor decode failed for entries {:?}: {err}",
                    id.enum_name(),
                    id.raw(),
                    preview_entries(raw_entries.as_ref())
                )
            });
            let expected_slots = overload_slot_count(&descriptors);
            let descriptor = IntrinsicDescriptor::new(id, overloads).unwrap_or_else(|err| {
                panic!(
                    "{}#{} descriptor failed for {} sample overload(s), expected {expected_slots}: {err}",
                    id.enum_name(),
                    id.raw(),
                    sample.overloads.len()
                )
            });
            let fn_ty = descriptor.function_type(&module).unwrap_or_else(|err| {
                panic!(
                    "{}#{} function type failed for entries {:?} and descriptors {:?}: {err}",
                    id.enum_name(),
                    id.raw(),
                    preview_entries(raw_entries.as_ref()),
                    descriptors
                )
            });
            let name = descriptor
                .mangled_name()
                .unwrap_or_else(|err| panic!("{} mangled name failed: {err}", id.enum_name()));
            let matched = module
                .intrinsic_descriptor_from_signature(&name, fn_ty)
                .unwrap_or_else(|err| panic!("{name} signature match failed: {err}"));
            assert_eq!(matched, descriptor);
        }
        Ok(())
    }
}
