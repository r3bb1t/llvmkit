//! Textual `.ll` printer. Mirrors a slice of `llvm/lib/IR/AsmWriter.cpp`.
//!
//! Public surface is just the [`Display`](core::fmt::Display) impls on the IR
//! handles ([`Module`](crate::Module), [`FunctionValue`], [`BasicBlock`],
//! [`Instruction`](crate::Instruction), [`InstructionView`], [`Value`]). The slot-tracking and per-construct printers
//! stay `pub(super)` because consumers should reach for `format!("{module}")`
//! (or [`std::io::Write`] via `write!`) rather than poking at the internals.
//!
//! ## What's shipped
//!
//! - Modules, named structs, target directives, module asm, globals, aliases,
//!   ifuncs, functions, and COMDATs.
//! - Basic blocks with every shipped terminator family.
//! - Instructions across arithmetic, casts, compares, memory, GEP, calls,
//!   select, PHI, aggregate/vector operations, atomics, and EH / funclet pads.
//! - Constants: integer, float, undef, poison, null pointer, aggregates,
//!   global references, block addresses, inline asm, and constant expressions.
//! - Operand printing via slot numbering for unnamed values.
//! - Function/global attributes and calling conventions.

use core::fmt;
use core::fmt::Write as _;
use std::collections::HashMap;
use std::rc::Rc;

use super::attributes::{AttrKind, AttributeStorage, AttributeStored};
use super::basic_block::BasicBlock;
use super::block_params::BlockParamsDyn;
use super::block_state::{BlockTerminationState, Terminated};
use super::capability::{Capability, ReadOnly};
use super::comdat::ComdatRef;
use super::constant::{
    Constant, ConstantData, ConstantExprData, ConstantExprFlags, ConstantExprOpcode,
};
use super::constant_range::ConstantRange;
use super::constants::global_value_type;
use super::function::FunctionValue;
use super::global_alias::GlobalAlias;
use super::global_ifunc::GlobalIfunc;
use super::global_value::Linkage;
use super::global_variable::GlobalVariable;
use super::inline_asm::{AsmDialect, InlineAsmData};
use super::instr_types::{
    AllocaInstData, AtomicCmpXchgInstData, AtomicRmwInstData, CallAttributeData, CallBrInstData,
    CallInstData, CatchReturnInstData, CatchSwitchInstData, CleanupReturnInstData,
    ExtractElementInstData, ExtractValueInstData, FcmpInstData, FenceInstData, FnegInstData,
    FreezeInstData, GepInstData, IndirectBrInstData, InsertElementInstData, InsertValueInstData,
    InvokeInstData, LandingPadClauseKind, LandingPadInstData, LoadInstData, OperandBundleData,
    OperandBundleTag, ResumeInstData, SelectInstData, ShuffleMaskElem, ShuffleVectorInstData,
    StoreInstData, SwitchInstData, TailCallKind, VaArgInstData,
};
use super::instr_types::{
    BinaryOpData, BranchInstData, BranchKind, CastOpData, CastOpcode, CmpInstData, PhiData,
    ReturnOpData,
};
use super::instruction::{InstructionKindData, InstructionView};
use super::intrinsics::{PrettyPrintArg, descriptor_for_callee};
use super::marker::Dyn;
use super::metadata::{
    DebugMetadataOperand, DebugRecord, MetadataAttachmentSet, MetadataKind, MetadataSlot,
    MetadataStore, SpecializedMetadataKind, SpecializedMetadataNode, StoredBrand,
};
use super::module::{DynBrand, ModuleBrand, ModuleCore, ModuleRef, ModuleView};
use super::module_summary_index::{
    AliasSummary, ConstantVirtualCall, FunctionSummary, GlobalValueSummary, GlobalValueSummaryInfo,
    GlobalVariableSummary, Guid, Hotness, ModuleSummaryIndex, REGULAR_LTO_MODULE_NAME,
    SummaryIndexSlots, SummaryKind, TypeIdInfo, TypeIdOffsetVtableInfo, TypeIdSummary,
    TypeTestResolution, VirtualFunctionId, WholeProgramDevirtByArgKind, WholeProgramDevirtKind,
    WholeProgramDevirtResolution,
};
use super::publication_cell::PublicationCell;
use super::sync_scope::SyncScope;
use super::r#type::{StructBody, Type, TypeData, TypeSlot, TypeSlotAccess};
use super::value::{IsValue, Value, ValueKindData, ValueSlot, ValueSlotAccess};
use super::value_id::{BlockId, ValueId};
use super::{ApInt, AttrIndex, Signedness};
use crate::support::atomic_ordering::AtomicOrdering;

/// What `AsmWriter.cpp` prints where a value has no slot: `Out << "<badref>"`.
///
/// One spelling, because upstream writes one — in `writeAsOperandInternal`
/// (both the `'@'` and the `'%'` prefix branches), in `printInstruction`'s
/// unnamed-result arm, in `printBasicBlock`'s label arm and in
/// `printNamedMDNode`'s metadata arm. Note what it is *not*: the sigil is
/// printed only on the success side, so the failure spelling is bare.
const BAD_REF: &str = "<badref>";

// --------------------------------------------------------------------------
// SlotTracker
// --------------------------------------------------------------------------

/// Per-function slot map. Mirrors the private `SlotTracker` inside
/// `AsmWriter.cpp`. Walks values in declaration order, assigning a
/// 0-based slot to every *unnamed* one.
pub(super) struct SlotTracker {
    /// Local-scope slots: function arguments + instructions that
    /// produce a non-void result and lack a name.
    local: HashMap<ValueSlot, u32>,
    /// Basic-block slots: unnamed blocks get `; <label>:N`.
    blocks: HashMap<ValueSlot, u32>,
    attribute_groups: Option<Rc<AttributeGroupSlots>>,
}

impl SlotTracker {
    /// Empty tracker for orphan IR (e.g. a [`BasicBlock`] not yet
    /// attached to a function).
    pub(super) fn empty() -> Self {
        Self {
            local: HashMap::new(),
            blocks: HashMap::new(),
            attribute_groups: None,
        }
    }

    /// Build a slot tracker for a single function. Arguments come
    /// first, then each basic block (header counts as a value), then
    /// every instruction in program order.
    pub(super) fn for_function<B: ModuleBrand, C: Capability>(
        f: FunctionValue<'_, Dyn, B, C>,
    ) -> Self {
        let mut local = HashMap::new();
        let mut blocks = HashMap::new();
        let mut next: u32 = 0;

        for arg in f.params() {
            if arg.name().is_none() {
                local.insert(arg.slot_trusting_same_module(), next);
                next += 1;
            }
        }

        for bb in f.stored_basic_blocks() {
            if bb.name().is_none() {
                blocks.insert(bb.to_erased().slot_trusting_same_module(), next);
                next += 1;
            }
            for inst in bb.stored_instructions() {
                if produces_named_result(&inst) && inst.name().is_none() {
                    local.insert(inst.to_erased().slot_trusting_same_module(), next);
                    next += 1;
                }
            }
        }

        Self {
            local,
            blocks,
            attribute_groups: None,
        }
    }

    pub(super) fn local(&self, id: ValueSlot) -> Option<u32> {
        self.local.get(&id).copied()
    }

    pub(super) fn block(&self, id: ValueSlot) -> Option<u32> {
        self.blocks.get(&id).copied()
    }
}

/// Attribute-set numbering from SlotTracker::processModule and
/// SlotTracker::processFunction (AsmWriter.cpp). The function pass over the
/// module precedes the call-site pass, including calls in the first function.
#[derive(Default)]
struct AttributeGroupSlots {
    sites: HashMap<ValueSlot, usize>,
    groups: Vec<Vec<AttributeStored>>,
    function_alignments: HashMap<ValueSlot, u64>,
}

#[derive(Clone, Copy)]
enum AttributeGroupScope {
    Module,
    Function(ValueSlot),
}

impl AttributeGroupSlots {
    fn new(module: &ModuleCore, scope: AttributeGroupScope) -> Self {
        let mut slots = Self::default();
        let mut by_set = HashMap::new();
        for function in module.iter_functions::<DynBrand>() {
            let site = function.as_erased().slot_trusting_same_module();
            let mut attributes = function.data().attributes().clone();
            module.merge_attribute_groups(&mut attributes, &function.function_attr_groups());
            // LLParser::validateEndOfModule moves a function's alignment
            // out of its merged attributes. The stored group remains
            // available to the parser's SlotMapping.
            if let Some(alignment) = attributes.int_value(AttrIndex::Function, AttrKind::Alignment)
            {
                slots.function_alignments.insert(site, alignment);
                attributes.remove(AttrIndex::Function, AttrKind::Alignment);
            }
            slots.insert(&mut by_set, site, &attributes);
        }
        for function in module.iter_functions::<DynBrand>() {
            if let AttributeGroupScope::Function(site) = scope
                && function.as_erased().slot_trusting_same_module() != site
            {
                continue;
            }
            for block in function.stored_basic_blocks() {
                for instruction in block.stored_instructions() {
                    let attributes = match inst_kind_data(&instruction) {
                        InstructionKindData::Call(call) => call.attrs.get(),
                        InstructionKindData::Invoke(invoke) => invoke.attrs.get(),
                        InstructionKindData::CallBr(call) => call.attrs.get(),
                        _ => continue,
                    };
                    let attributes = module.context().call_attributes(attributes);
                    let merged;
                    let function_attributes = if attributes.function_attr_groups_slice().is_empty()
                    {
                        attributes.function_attrs()
                    } else {
                        merged = attributes.resolving_groups(module);
                        merged.function_attrs()
                    };
                    slots.insert(
                        &mut by_set,
                        instruction.to_erased().slot_trusting_same_module(),
                        function_attributes,
                    );
                }
            }
        }
        slots
    }

    fn insert(
        &mut self,
        by_set: &mut HashMap<Vec<AttributeStored>, usize>,
        site: ValueSlot,
        attributes: &AttributeStorage,
    ) {
        let Some(set) = attributes
            .get(AttrIndex::Function)
            .filter(|set| !set.is_empty())
        else {
            return;
        };
        let number = if let Some(&number) = by_set.get(set) {
            number
        } else {
            let number = self.groups.len();
            by_set.insert(set.to_vec(), number);
            self.groups.push(set.to_vec());
            number
        };
        self.sites.insert(site, number);
    }
}

/// The text `AsmWriter` prints after the `%` for `id` inside `f`: its written
/// name, or the [`SlotTracker`] number an unnamed value or block is given.
///
/// Mirrors how `Verifier::CheckFailed` renders a `Value` — through
/// `WriteAsOperand`, which asks the module's `SlotTracker` for the number and
/// so always names something the reader can find in the printed IR.
pub(super) fn slot_label<B: ModuleBrand, C: Capability>(
    f: FunctionValue<'_, Dyn, B, C>,
    id: ValueSlot,
) -> String {
    let module = f.module();
    if let Some(name) = module.context().value_data(id).name.borrow().as_ref() {
        return name.clone();
    }
    let slots = SlotTracker::for_function(f);
    match slots.local(id).or_else(|| slots.block(id)) {
        Some(number) => number.to_string(),
        // `AsmWriter`'s own spelling for a value it cannot number.
        None => BAD_REF.to_owned(),
    }
}

/// [`slot_label`] for a *block* reached without its owning function in hand.
///
/// The diagnostics that need this — the phi edge-add paths and
/// [`crate::phi_check::describe_phi_violation`] — hold only the block's arena
/// slot, so the owning function is recovered from the block itself. A block
/// with no parent has no `SlotTracker` to ask and gets upstream's `<badref>`,
/// the same answer `slot_label` gives a value its function cannot number.
pub(super) fn block_slot_label<B: ModuleBrand, C: Capability>(
    module: ModuleRef<'_, B, C>,
    id: ValueSlot,
) -> String {
    if let Some(name) = module.value_data(id).name.borrow().as_ref() {
        return name.clone();
    }
    let ValueKindData::BasicBlock(data) = &module.value_data(id).kind else {
        return BAD_REF.to_owned();
    };
    let Some(parent_id) = data.parent_id() else {
        return BAD_REF.to_owned();
    };
    slot_label(
        FunctionValue::<'_, Dyn, B, C>::from_parts_unchecked(parent_id, module),
        id,
    )
}

/// `true` if `inst` produces a result that gets a textual name (or
/// slot). Terminators and stores don't.
fn produces_named_result(inst: &InstructionView<'_, impl ModuleBrand, impl Capability>) -> bool {
    match inst_kind_data(inst) {
        InstructionKindData::Add(_)
        | InstructionKindData::Sub(_)
        | InstructionKindData::Mul(_)
        | InstructionKindData::Udiv(_)
        | InstructionKindData::Sdiv(_)
        | InstructionKindData::Urem(_)
        | InstructionKindData::Srem(_)
        | InstructionKindData::Shl(_)
        | InstructionKindData::Lshr(_)
        | InstructionKindData::Ashr(_)
        | InstructionKindData::And(_)
        | InstructionKindData::Or(_)
        | InstructionKindData::Xor(_)
        | InstructionKindData::Fadd(_)
        | InstructionKindData::Fsub(_)
        | InstructionKindData::Fmul(_)
        | InstructionKindData::Fdiv(_)
        | InstructionKindData::Frem(_)
        | InstructionKindData::Fcmp(_)
        | InstructionKindData::Alloca(_)
        | InstructionKindData::Load(_)
        | InstructionKindData::Gep(_)
        | InstructionKindData::Select(_)
        | InstructionKindData::Cast(_)
        | InstructionKindData::Icmp(_)
        | InstructionKindData::Fneg(_)
        | InstructionKindData::Freeze(_)
        | InstructionKindData::VaArg(_)
        | InstructionKindData::ExtractValue(_)
        | InstructionKindData::InsertValue(_)
        | InstructionKindData::ExtractElement(_)
        | InstructionKindData::InsertElement(_)
        | InstructionKindData::ShuffleVector(_)
        | InstructionKindData::AtomicCmpXchg(_)
        | InstructionKindData::AtomicRmw(_)
        | InstructionKindData::Phi(_) => true,
        InstructionKindData::Fence(_) => false,
        InstructionKindData::Ret(_)
        | InstructionKindData::Store(_)
        | InstructionKindData::Br(_)
        | InstructionKindData::Switch(_)
        | InstructionKindData::IndirectBr(_)
        | InstructionKindData::Resume(_)
        | InstructionKindData::CatchReturn(_)
        | InstructionKindData::CleanupReturn(_)
        | InstructionKindData::Unreachable(_) => false,
        InstructionKindData::Invoke(_)
        | InstructionKindData::Call(_)
        | InstructionKindData::CallBr(_) => !matches!(inst.ty().data(), TypeData::Void),
        InstructionKindData::CleanupPad(_) => true,
        InstructionKindData::CatchPad(_) => true,
        InstructionKindData::CatchSwitch(_) => true,
        InstructionKindData::LandingPad(_) => true,
    }
}

fn inst_kind_data<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    inst: &InstructionView<'ctx, B, C>,
) -> &'ctx InstructionKindData {
    match &inst.as_erased().data().kind {
        ValueKindData::Instruction(i) => &i.kind,
        _ => unreachable!("Instruction handle invariant: kind is Instruction"),
    }
}

// --------------------------------------------------------------------------
// Operand printing
// --------------------------------------------------------------------------

/// Print a value as an operand: `<type> <ref>`, where `<ref>` is
/// `%name`, `@name`, `%slot`, or a constant literal.
pub(super) fn fmt_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    v: Value<'ctx, B, C>,
    slots: Option<&SlotTracker>,
) -> fmt::Result {
    v.module()
        .core_ref()
        .with_assembly_observation(|| write_operand(f, v, slots))
}

fn write_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    value: Value<'ctx, B, C>,
    slots: Option<&SlotTracker>,
) -> fmt::Result {
    write!(f, "{} ", value.ty())?;
    fmt_operand_ref(f, value, slots)
}

/// Print just the SSA reference part: `%name` / `@name` / `%slot` /
/// constant body.
pub(super) fn fmt_operand_ref<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    v: Value<'ctx, B, C>,
    slots: Option<&SlotTracker>,
) -> fmt::Result {
    let data = v.data();
    match &data.kind {
        ValueKindData::Function(_) => fmt_global_value_ref(f, v),
        // `if (Slot != -1) Out << Prefix << Slot; else Out << "<badref>";` —
        // the failure spelling carries **no** sigil, in either arm.
        ValueKindData::BasicBlock(_) => match v.name() {
            Some(n) => fmt_llvm_name(f, "%", &n),
            None => match slots.and_then(|s| s.block(v.slot_trusting_same_module())) {
                Some(slot) => write!(f, "%{slot}"),
                None => f.write_str(BAD_REF),
            },
        },
        ValueKindData::Argument { .. } | ValueKindData::Instruction(_) => match v.name() {
            Some(n) => fmt_llvm_name(f, "%", &n),
            None => match slots.and_then(|s| s.local(v.slot_trusting_same_module())) {
                Some(slot) => write!(f, "%{slot}"),
                None => f.write_str(BAD_REF),
            },
        },
        ValueKindData::GlobalVariable(_)
        | ValueKindData::GlobalAlias(_)
        | ValueKindData::GlobalIfunc(_) => fmt_global_value_ref(f, v),
        ValueKindData::Constant(c) => fmt_constant(f, v, c),
        // `MetadataAsValue` delegates to the metadata printer. MDStrings
        // print inline as `!"..."`; MDNodes print as their numbered slot.
        //
        // `slots` travels with the delegation because a `ValueAsMetadata`
        // bottoms out in `writeAsOperandInternal(Out, V->getValue(),
        // WriterCtx, /*PrintType=*/true)`, and upstream's `AsmWriterContext`
        // carries `Machine` all the way down — an unnamed local reached
        // through `metadata i32 %1` is numbered by the same tracker that
        // numbers the enclosing instruction's operands.
        ValueKindData::MetadataAsValue(id) => {
            let module_view = v.module();
            let module = module_view.core_ref();
            // Analyses can print an operand reference directly, without
            // entering the enclosing module or instruction printer.
            module.with_assembly_observation(|| {
                let store = module_view.metadata_store();
                fmt_metadata_operand(
                    f,
                    *id,
                    module,
                    &store,
                    &metadata_slot_map(store.nodes()),
                    slots,
                )
            })
        }
        // An inline-asm value only ever appears as a `call` callee, where
        // `fmt_call` short-circuits to the `asm "...", "..."` form before
        // reaching here. If one is reached as a bare operand (it should
        // not be), print the `asm` body so the output is still
        // self-describing rather than panicking.
        ValueKindData::InlineAsm(d) => fmt_inline_asm(f, d),
    }
}
fn fmt_indexes(f: &mut fmt::Formatter<'_>, indexes: &[u32]) -> fmt::Result {
    f.write_str("{ ")?;
    for (i, idx) in indexes.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{idx}")?;
    }
    f.write_str(" }")
}

// --------------------------------------------------------------------------
// Use-list order prediction
//
// `AsmWriter.cpp` stores no `uselistorder` directives. When a caller asks for
// `ShouldPreserveUseListOrder` it *derives* them: `orderModule` numbers every
// value the writer will serialize, and `predictValueUseListOrder` then asks,
// per value, what shuffle turns the use-list order a re-parse would rebuild
// into the order the module actually has. Deriving rather than replaying is
// what lets a module built by hand — not only one parsed from `.ll` — print
// directives at all.
// --------------------------------------------------------------------------

/// One derived directive: the value it names and the shuffle that restores
/// its use-list order. Mirrors an entry of `AsmWriter.cpp`'s `UseListOrderMap`
/// inner `MapVector`.
struct UseListOrderDirective {
    value: ValueSlot,
    shuffle: Vec<u32>,
}

/// `AsmWriter.cpp`'s file-local `OrderMap`. A `MapVector` upstream, so both
/// the ids and the insertion order carry weight.
#[derive(Default)]
struct OrderMap {
    ids: HashMap<ValueSlot, usize>,
    order: Vec<ValueSlot>,
}

impl OrderMap {
    /// `OM.lookup(V)`. Upstream's `DenseMap` answers `0` for an absent value
    /// and real ids start at `1`, so zero means "will not be serialized" —
    /// a distinction `predictValueUseListOrder` relies on.
    fn lookup(&self, value: ValueSlot) -> usize {
        self.ids.get(&value).copied().unwrap_or(0)
    }
}

/// `isa<GlobalValue>`. llvmkit gives each global object its own value kind
/// rather than making it a `Constant` subclass, and additionally interns a
/// pointer-typed `GlobalValueRef` constant that stands for `@name` in a
/// constant expression — both answer yes.
fn is_global_value(kind: &ValueKindData) -> bool {
    matches!(
        kind,
        ValueKindData::Function(_)
            | ValueKindData::GlobalAlias(_)
            | ValueKindData::GlobalIfunc(_)
            | ValueKindData::GlobalVariable(_)
            | ValueKindData::Constant(ConstantData::GlobalValueRef { .. })
    )
}

/// `isa<ConstantData>` — asked of a slot rather than of a handle.
fn slot_is_constant_data(m: &ModuleCore, value: ValueSlot) -> bool {
    let ty = m.context().value_data(value).ty;
    Constant::try_from(Value::<DynBrand, ReadOnly>::from_parts(value, m, ty))
        .is_ok_and(Constant::is_constant_data)
}

/// Mirrors `AsmWriter.cpp`'s `orderValue`.
fn order_value(m: &ModuleCore, value: ValueSlot, om: &mut OrderMap) {
    if om.lookup(value) != 0 {
        return;
    }
    if let ValueKindData::Constant(data) = &m.context().value_data(value).kind {
        if slot_is_constant_data(m, value) {
            return;
        }
        // `C->getNumOperands() && !isa<GlobalValue>(C)`. A `GlobalValueRef`
        // is llvmkit's `isa<GlobalValue>` case and carries one operand, so
        // it has to be excluded here rather than falling out of an empty
        // operand list.
        if !is_global_value(&m.context().value_data(value).kind) {
            data.for_each_operand(|operand| {
                let kind = &m.context().value_data(operand).kind;
                if !matches!(kind, ValueKindData::BasicBlock(_)) && !is_global_value(kind) {
                    order_value(m, operand, om);
                }
            });
        }
    }
    // Deliberately re-read the size here, exactly as upstream's comment
    // insists: inserting changes it, and that is what makes the ids dense.
    let id = om.order.len() + 1;
    om.ids.insert(value, id);
    om.order.push(value);
}

/// `orderModule`'s `OrderConstantValue` lambda: only a constant or an inline
/// asm blob reached from an operand position gets numbered.
fn order_constant_value(m: &ModuleCore, value: ValueSlot, om: &mut OrderMap) {
    let kind = &m.context().value_data(value).kind;
    if matches!(
        kind,
        ValueKindData::Constant(_) | ValueKindData::InlineAsm(_)
    ) || is_global_value(kind)
    {
        order_value(m, value, om);
    }
}

/// `skipMetadataWrapper` — unwrap a `MetadataAsValue` holding a
/// `ValueAsMetadata`, leaving anything else alone.
fn skip_metadata_wrapper(m: &ModuleCore, value: ValueSlot) -> ValueSlot {
    let ValueKindData::MetadataAsValue(node) = m.context().value_data(value).kind else {
        return value;
    };
    let store = m.metadata_store();
    match store.nodes().get(node.0) {
        Some(MetadataKind::Constant(wrapped)) => wrapped.slot_trusting_same_module(),
        _ => value,
    }
}

/// Mirrors `AsmWriter.cpp`'s `orderModule`. The walk order *is* the numbering,
/// so every loop below sits exactly where upstream's does.
fn order_module(m: &ModuleCore) -> OrderMap {
    let mut om = OrderMap::default();

    for global in m.iter_globals::<DynBrand>() {
        if let Some(initializer) = global.stored_initializer()
            && !is_global_value(
                &m.context()
                    .value_data(initializer.as_erased().slot_trusting_same_module())
                    .kind,
            )
        {
            order_value(
                m,
                initializer.as_erased().slot_trusting_same_module(),
                &mut om,
            );
        }
        order_value(m, global.as_erased().slot_trusting_same_module(), &mut om);
    }
    for alias in m.iter_aliases::<DynBrand>() {
        let aliasee = alias
            .stored_aliasee()
            .as_erased()
            .slot_trusting_same_module();
        if !is_global_value(&m.context().value_data(aliasee).kind) {
            order_value(m, aliasee, &mut om);
        }
        order_value(m, alias.as_erased().slot_trusting_same_module(), &mut om);
    }
    for ifunc in m.iter_ifuncs::<DynBrand>() {
        let resolver = ifunc
            .stored_resolver()
            .as_erased()
            .slot_trusting_same_module();
        if !is_global_value(&m.context().value_data(resolver).kind) {
            order_value(m, resolver, &mut om);
        }
        order_value(m, ifunc.as_erased().slot_trusting_same_module(), &mut om);
    }

    for function in m.iter_functions::<DynBrand>() {
        // `for (const Use &U : F.operands())` — a `Function`'s hung-off
        // operands are personality, prefix and prologue, in that order
        // (`Function::setHungOffOperand<0..2>`).
        let operands = [
            function
                .stored_personality_fn()
                .map(|v| v.as_erased().slot_trusting_same_module()),
            function
                .stored_prefix_data()
                .map(|v| v.as_erased().slot_trusting_same_module()),
            function
                .stored_prologue_data()
                .map(|v| v.as_erased().slot_trusting_same_module()),
        ];
        for operand in operands.into_iter().flatten() {
            if !is_global_value(&m.context().value_data(operand).kind) {
                order_value(m, operand, &mut om);
            }
        }
        order_value(m, function.as_erased().slot_trusting_same_module(), &mut om);
        // `F.isDeclaration()` — llvmkit spells it as an empty block list, the
        // same test `printFunction` uses to choose `declare` over `define`.
        if function.stored_basic_blocks().count() == 0 {
            continue;
        }
        for argument in function.params() {
            order_value(m, argument.slot_trusting_same_module(), &mut om);
        }
        for block in function.stored_basic_blocks() {
            order_value(m, block.to_erased().slot_trusting_same_module(), &mut om);
            for instruction in block.stored_instructions() {
                // Debug records sit outside the `Value` hierarchy, so any
                // constant they name is reachable only through them —
                // upstream's `OrderConstantFromMetadata` over the record's
                // location (and, for a `#dbg_assign`, its address).
                for record in instruction.debug_records_stored().iter() {
                    record.for_each_value(|value| order_constant_value(m, value, &mut om));
                }
                for operand in inst_kind_data(&instruction).operand_ids() {
                    let operand = skip_metadata_wrapper(m, operand);
                    let kind = &m.context().value_data(operand).kind;
                    let orderable = (matches!(kind, ValueKindData::Constant(_))
                        && !is_global_value(kind))
                        || matches!(kind, ValueKindData::InlineAsm(_));
                    if orderable {
                        order_value(m, operand, &mut om);
                    }
                }
                order_value(
                    m,
                    instruction.to_erased().slot_trusting_same_module(),
                    &mut om,
                );
            }
        }
    }
    om
}

/// Mirrors `AsmWriter.cpp`'s `predictValueUseListOrder`. An empty result means
/// "no directive needed" — either the order is already what a re-parse would
/// rebuild, or too few of the users survive into the output to state one.
fn predict_value_use_list_order(
    m: &ModuleCore,
    value: ValueSlot,
    id: usize,
    om: &OrderMap,
) -> Vec<u32> {
    // `for (const Use &U : V->uses()) if (OM.lookup(U.getUser()))`. Only the
    // edges upstream models as `Use`s take part — see
    // `ValueUse::is_operand_use`.
    let mut list: Vec<PredictedUse> = Vec::new();
    for edge in m.context().use_list_of(value).borrow().iter() {
        if let Some(user) = edge.user()
            && om.lookup(user) != 0
        {
            let position = list.len();
            list.push(PredictedUse {
                user,
                operand: edge.operand_number(),
                position,
            });
        }
    }
    if list.len() < 2 {
        return Vec::new();
    }

    // "When referencing a value before its declaration, a temporary value is
    // created, which will later be RAUWed with the actual value. This reverses
    // the use list." — the reversal `Context::prepend_moved_uses` reproduces.
    let gets_reversed = !matches!(
        m.context().value_data(value).kind,
        ValueKindData::BasicBlock(_)
    );
    let id = match m.context().value_data(value).kind {
        ValueKindData::Constant(ConstantData::BlockAddress { block, .. }) => om.lookup(block),
        _ => id,
    };

    // `llvm::sort` under upstream's comparator, as a strict "`L` before `R`".
    let before = |left: &PredictedUse, right: &PredictedUse| {
        let left_id = om.lookup(left.user);
        let right_id = om.lookup(right.user);
        if left_id < right_id {
            return gets_reversed && right_id <= id;
        }
        if right_id < left_id {
            return !(gets_reversed && left_id <= id);
        }
        // "LID and RID are equal, so we have different operands of the same
        // user." Upstream orders them by `getOperandNo`. Only a global-field
        // edge can answer it here; two instruction or constant edges of one
        // user are indistinguishable (`docs/divergences.md` D4), so neither
        // goes first and the stable sort leaves them where they are.
        let (Some(left_operand), Some(right_operand)) = (left.operand, right.operand) else {
            return false;
        };
        if gets_reversed && left_id <= id {
            return left_operand < right_operand;
        }
        left_operand > right_operand
    };
    list.sort_by(|left, right| {
        if before(left, right) {
            core::cmp::Ordering::Less
        } else if before(right, left) {
            core::cmp::Ordering::Greater
        } else {
            core::cmp::Ordering::Equal
        }
    });

    // `if (llvm::is_sorted(List, llvm::less_second())) return {};`
    if list
        .windows(2)
        .all(|pair| pair[0].position <= pair[1].position)
    {
        return Vec::new();
    }
    list.into_iter()
        .map(|entry| u32::try_from(entry.position).unwrap_or(u32::MAX))
        .collect()
}

/// One entry of `predictValueUseListOrder`'s `List`: upstream's
/// `std::pair<const Use *, unsigned>`, the `Use` read as its user and, where
/// llvmkit's edge can answer it, its `getOperandNo`.
struct PredictedUse {
    user: ValueSlot,
    operand: Option<u32>,
    position: usize,
}

/// `BasicBlock::getParent` on a slot.
fn block_parent_function(m: &ModuleCore, block: ValueSlot) -> Option<ValueSlot> {
    match &m.context().value_data(block).kind {
        ValueKindData::BasicBlock(data) => data.parent_id(),
        _ => None,
    }
}

/// Mirrors `AsmWriter.cpp`'s `predictUseListOrder`. The key is the function a
/// directive belongs under — `None` for upstream's `nullptr`, i.e. module
/// level.
fn predict_use_list_order(
    m: &ModuleCore,
) -> HashMap<Option<ValueSlot>, Vec<UseListOrderDirective>> {
    let om = order_module(m);
    let mut result: HashMap<Option<ValueSlot>, Vec<UseListOrderDirective>> = HashMap::new();
    for value in &om.order {
        let value = *value;
        let data = m.context().value_data(value);
        if data.operand_users().len() < 2 {
            continue;
        }
        let shuffle = predict_value_use_list_order(m, value, om.lookup(value), &om);
        if shuffle.is_empty() {
            continue;
        }
        let parent = match &data.kind {
            ValueKindData::Instruction(instruction) => instruction
                .parent
                .get()
                .and_then(|parent| block_parent_function(m, parent)),
            ValueKindData::Argument { parent_fn, .. } => Some(*parent_fn),
            ValueKindData::BasicBlock(_) => block_parent_function(m, value),
            _ => None,
        };
        result
            .entry(parent)
            .or_default()
            .push(UseListOrderDirective { value, shuffle });
    }
    result
}

/// Mirrors `AssemblyWriter::printUseListOrder`. `slots` is present exactly
/// when upstream's `Machine.getFunction()` is non-null, which is what decides
/// both the two-space indent and the `_bb` spelling.
fn fmt_use_list_order(
    f: &mut fmt::Formatter<'_>,
    m: &ModuleCore,
    directive: &UseListOrderDirective,
    slots: Option<&SlotTracker>,
) -> fmt::Result {
    let in_function = slots.is_some();
    if in_function {
        f.write_str("  ")?;
    }
    f.write_str("uselistorder")?;
    let data = m.context().value_data(directive.value);
    let block_at_module_level = !in_function && matches!(data.kind, ValueKindData::BasicBlock(_));
    if block_at_module_level {
        // `predictUseListOrder` files a block under its parent function, so
        // this arm is unreachable from a derived directive — upstream's is
        // too. It is kept because the shape is upstream's and because the
        // *parser* half (`parseUseListOrderBB`) is reachable from
        // hand-written `.ll`.
        let block = BasicBlock::<Dyn, Terminated, DynBrand, BlockParamsDyn, ReadOnly>::from_parts(
            directive.value,
            ModuleView::new(m),
            data.ty,
        );
        let Some(parent_slot) = block_parent_function(m, directive.value) else {
            unreachable!("a block reached through orderModule always has a parent function")
        };
        let parent = FunctionValue::<Dyn, DynBrand, ReadOnly>::from_parts_unchecked(parent_slot, m);
        f.write_str("_bb ")?;
        fmt_operand_ref(f, parent.as_erased(), None)?;
        f.write_str(", ")?;
        let parent_slots = SlotTracker::for_function(parent);
        fmt_operand_ref(f, block.to_erased(), Some(&parent_slots))?;
    } else {
        f.write_str(" ")?;
        let value = Value::<DynBrand, ReadOnly>::from_parts(directive.value, m, data.ty);
        // `writeOperand(V, true)` prints `V->getType()`, which for a
        // `Function` is the pointer `GlobalValue::getType` answers. llvmkit's
        // function value carries its signature (`docs/divergences.md` D3), so
        // the pointer is spelled here, as the type printer's pointer arm does.
        if matches!(data.kind, ValueKindData::Function(_)) {
            let function =
                FunctionValue::<Dyn, DynBrand, ReadOnly>::from_parts_unchecked(directive.value, m);
            f.write_str("ptr")?;
            print_address_space(f, function.address_space(), " ", "", false)?;
            f.write_str(" ")?;
            fmt_operand_ref(f, value, slots)?;
        } else {
            write_operand(f, value, slots)?;
        }
    }
    f.write_str(", ")?;
    fmt_indexes(f, &directive.shuffle)
}

/// Mirrors `AssemblyWriter::printUseLists`, including its section comment.
/// `slots` stands in for upstream's incorporated `SlotTracker`, so passing
/// `None` is `printUseLists(nullptr)`.
fn fmt_use_lists(
    f: &mut fmt::Formatter<'_>,
    m: &ModuleCore,
    directives: Option<&Vec<UseListOrderDirective>>,
    slots: Option<&SlotTracker>,
) -> fmt::Result {
    let Some(directives) = directives else {
        return Ok(());
    };
    f.write_str("\n; uselistorder directives\n")?;
    for directive in directives {
        fmt_use_list_order(f, m, directive, slots)?;
        f.write_str("\n")?;
    }
    Ok(())
}

/// Print the `asm`-callee body shared by `fmt_operand_ref` and
/// `fmt_call`:
/// `asm [sideeffect ][alignstack ][inteldialect ]"<asm>", "<constraints>"`.
/// The leading `asm` token and the keyword set mirror
/// `AssemblyWriter::writeOperand`'s `InlineAsm` arm in
/// `lib/IR/AsmWriter.cpp`; the strings are escaped exactly like a
/// `module asm` line (see [`print_escaped_string`]).
fn fmt_inline_asm(f: &mut fmt::Formatter<'_>, d: &InlineAsmData) -> fmt::Result {
    f.write_str("asm ")?;
    if d.has_side_effects {
        f.write_str("sideeffect ")?;
    }
    if d.is_align_stack {
        f.write_str("alignstack ")?;
    }
    if matches!(d.dialect, AsmDialect::Intel) {
        f.write_str("inteldialect ")?;
    }
    if d.can_unwind {
        f.write_str("unwind ")?;
    }
    f.write_str("\"")?;
    print_escaped_string(f, d.asm_string.as_bytes())?;
    f.write_str("\", \"")?;
    print_escaped_string(f, d.constraint_string.as_bytes())?;
    f.write_str("\"")
}

// --------------------------------------------------------------------------
// Constant printing
// --------------------------------------------------------------------------

pub(super) fn fmt_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    host: Value<'ctx, B, C>,
    c: &ConstantData,
) -> fmt::Result {
    match c {
        ConstantData::Int(words) => fmt_int_constant(f, host.ty(), words),
        ConstantData::Expr(expr) => fmt_constant_expr(f, host, expr),
        ConstantData::GlobalValueRef { value } => {
            let module = host.module;
            let global = Value::from_parts(*value, module, module.value_data(*value).ty);
            fmt_operand_ref(f, global, None)
        }
        ConstantData::Float(bits) => fmt_float_constant(f, host.ty(), *bits),
        ConstantData::PointerNull => f.write_str("null"),
        ConstantData::ForwardRefPlaceholder => f.write_str("<forward reference>"),
        ConstantData::Undef => f.write_str("undef"),
        ConstantData::Poison => f.write_str("poison"),
        ConstantData::Aggregate(elems) => fmt_aggregate_constant(f, host, elems),
        ConstantData::Splat { element, insert } => fmt_splat_constant(f, host, *element, *insert),
        // `if (isa<ConstantAggregateZero>(CV) || isa<ConstantTargetNone>(CV))
        // { Out << "zeroinitializer"; return; }`
        ConstantData::AggregateZero => f.write_str("zeroinitializer"),
        ConstantData::BlockAddress { function, block } => {
            let module = host.module.module();
            let fval = Value::<B, ReadOnly>::from_parts(
                *function,
                module,
                module.context().value_data(*function).ty,
            );
            let bval = Value::<B, ReadOnly>::from_parts(
                *block,
                module,
                module.context().value_data(*block).ty,
            );
            f.write_str("blockaddress(")?;
            fmt_operand_ref(f, fval, None)?;
            f.write_str(", ")?;
            // An unnamed target block is numbered in the *target function's*
            // numbering, which is not the tracker in scope — a blockaddress
            // routinely appears in a module-level initializer, where there is
            // no function tracker at all. Upstream reaches the same numbering
            // through `SlotTracker::incorporateFunction`.
            let block_slots = bval.name().is_none().then(|| {
                FunctionValue::<Dyn, B, ReadOnly>::try_from(fval)
                    .ok()
                    .map(SlotTracker::for_function)
            });
            fmt_operand_ref(f, bval, block_slots.flatten().as_ref())?;
            f.write_str(")")
        }
        ConstantData::DsoLocalEquivalent { function } => {
            let module = host.module.module();
            let fval = Value::<B, ReadOnly>::from_parts(
                *function,
                module,
                module.context().value_data(*function).ty,
            );
            f.write_str("dso_local_equivalent ")?;
            fmt_operand_ref(f, fval, None)
        }
        ConstantData::NoCfi { function } => {
            let module = host.module.module();
            let fval = Value::<B, ReadOnly>::from_parts(
                *function,
                module,
                module.context().value_data(*function).ty,
            );
            f.write_str("no_cfi ")?;
            fmt_operand_ref(f, fval, None)
        }
        ConstantData::TokenNone => f.write_str("none"),
        ConstantData::TargetExtNone => f.write_str("zeroinitializer"),
        ConstantData::PtrAuth {
            pointer,
            key,
            discriminator,
            addr_discriminator,
            deactivation_symbol,
        } => {
            let module = host.module.module();
            let disc_is_default = is_zero_int_constant(module, *discriminator);
            let addr_is_default = is_null_pointer_constant(module, *addr_discriminator);
            let ds_is_default = is_null_pointer_constant(module, *deactivation_symbol);
            let ids = [
                *pointer,
                *key,
                *discriminator,
                *addr_discriminator,
                *deactivation_symbol,
            ];
            let count = if disc_is_default && addr_is_default && ds_is_default {
                2
            } else if addr_is_default && ds_is_default {
                3
            } else if ds_is_default {
                4
            } else {
                5
            };
            f.write_str("ptrauth (")?;
            for (i, id) in ids[..count].iter().enumerate() {
                if i != 0 {
                    f.write_str(", ")?;
                }
                let data = module.context().value_data(*id);
                let value = Value::<B, ReadOnly>::from_parts(*id, module, data.ty);
                write_operand(f, value, None)?;
            }
            f.write_str(")")
        }
        ConstantData::GepOffset { base_id, off } => {
            // `getelementptr inbounds (i8, <ptr-ty> @<base>, i64 <off>)`.
            // Mirrors `writeConstantInternal` printing each ConstantExpr
            // operand with its true type.
            let module = host.module.module();
            let base = Value::<B, ReadOnly>::from_parts(
                *base_id,
                module,
                module.context().value_data(*base_id).ty,
            );
            write!(
                f,
                "getelementptr inbounds (i8, {} ",
                global_value_type(base)
            )?;
            fmt_operand_ref(f, base, None)?;
            write!(f, ", i64 {off})")
        }
        ConstantData::SymbolDelta { hi_id, lo_id } => {
            let module = host.module.module();
            let hi = Value::<B, ReadOnly>::from_parts(
                *hi_id,
                module,
                module.context().value_data(*hi_id).ty,
            );
            let lo = Value::<B, ReadOnly>::from_parts(
                *lo_id,
                module,
                module.context().value_data(*lo_id).ty,
            );
            write!(f, "sub (i64 ptrtoint ({} ", global_value_type(hi))?;
            fmt_operand_ref(f, hi, None)?;
            write!(f, " to i64), i64 ptrtoint ({} ", global_value_type(lo))?;
            fmt_operand_ref(f, lo, None)?;
            f.write_str(" to i64))")
        }
        ConstantData::SymbolDeltaPlus {
            hi_id,
            lo_id,
            addend,
        } => {
            let module = host.module.module();
            let hi = Value::<B, ReadOnly>::from_parts(
                *hi_id,
                module,
                module.context().value_data(*hi_id).ty,
            );
            let lo = Value::<B, ReadOnly>::from_parts(
                *lo_id,
                module,
                module.context().value_data(*lo_id).ty,
            );
            write!(f, "add (i64 sub (i64 ptrtoint ({} ", global_value_type(hi))?;
            fmt_operand_ref(f, hi, None)?;
            write!(f, " to i64), i64 ptrtoint ({} ", global_value_type(lo))?;
            fmt_operand_ref(f, lo, None)?;
            write!(f, " to i64)), i64 {addend})")
        }
    }
}

fn is_zero_int_constant(module: &ModuleCore, id: ValueSlot) -> bool {
    matches!(
        &module.context().value_data(id).kind,
        ValueKindData::Constant(ConstantData::Int(words)) if words.iter().all(|word| *word == 0)
    )
}

fn is_null_pointer_constant(module: &ModuleCore, id: ValueSlot) -> bool {
    matches!(
        &module.context().value_data(id).kind,
        ValueKindData::Constant(ConstantData::PointerNull)
    )
}

fn fmt_apint_signed(f: &mut fmt::Formatter<'_>, words: &[u64], bit_width: u32) -> fmt::Result {
    // Single source of truth with `impl Display for ApInt`, which prints the
    // same signed-decimal form; keeping this a delegation stops the two from
    // drifting apart.
    write!(f, "{}", ApInt::from_words(bit_width, words))
}

fn fmt_constant_expr<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    host: Value<'ctx, B, C>,
    expr: &ConstantExprData,
) -> fmt::Result {
    let module = host.module();
    // `if (CE->getOpcode() == Instruction::ShuffleVector) { if (auto *SplatVal
    // = CE->getSplatValue()) { if (isa<ConstantInt>(SplatVal) ||
    // isa<ConstantFP>(SplatVal)) { Out << "splat ("; … } } }` — a
    // `shufflevector` written out as a splat of an integer or a float prints
    // the shorthand, as a stored splat does.
    if expr.opcode == ConstantExprOpcode::ShuffleVector
        && let Ok(constant) = crate::Constant::try_from(host)
        && let Some(splat) = constant.splat_value(false)
        && is_int_or_fp_splat_value(
            module.core_ref(),
            splat.as_erased().slot_trusting_same_module(),
        )
    {
        return fmt_splat_shorthand(f, splat.as_erased());
    }
    f.write_str(expr.opcode.keyword())?;
    match &expr.flags {
        ConstantExprFlags::None => {}
        ConstantExprFlags::Overflowing(flags) => {
            if flags.nuw() {
                f.write_str(" nuw")?;
            }
            if flags.nsw() {
                f.write_str(" nsw")?;
            }
        }
        ConstantExprFlags::Gep(flags) => {
            let no_wrap = flags.no_wrap();
            if !no_wrap.is_empty() {
                write!(f, " {}", no_wrap)?;
            }
            if let Some(in_range) = flags.in_range() {
                // `impl Display for ApInt` is the signed-decimal form
                // `AsmWriter` prints for both bounds.
                write!(f, " inrange({}, {})", in_range.start(), in_range.end())?;
            }
        }
    }
    f.write_str(" (")?;
    if matches!(expr.opcode, ConstantExprOpcode::GetElementPtr) {
        let source_ty = expr
            .source_ty
            .unwrap_or_else(|| infer_gep_source_ty(module.core_ref(), expr));
        write!(f, "{}, ", Type::new(source_ty, module))?;
    }
    let mut first = true;
    for op_id in expr.operands.iter() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let data = module.context().value_data(*op_id);
        let value = Value::from_parts(*op_id, module, data.ty);
        write_operand(f, value, None)?;
    }
    if expr.opcode.is_cast() {
        write!(f, " to {}", Type::new(expr.result_ty, module))?;
    }
    if matches!(expr.opcode, ConstantExprOpcode::ShuffleVector) && !expr.mask.is_empty() {
        f.write_str(", <")?;
        for (i, m) in expr.mask.iter().enumerate() {
            if i != 0 {
                f.write_str(", ")?;
            }
            write!(f, "i32 {m}")?;
        }
        f.write_str(">")?;
    }
    f.write_str(")")
}
fn infer_gep_source_ty(module: &ModuleCore, expr: &ConstantExprData) -> TypeSlot {
    let Some(first) = expr.operands.first() else {
        return expr.result_ty;
    };
    let first_data = module.context().value_data(*first);
    if let ValueKindData::Constant(ConstantData::GlobalValueRef { value }) = &first_data.kind {
        return module.context().value_data(*value).ty;
    }
    expr.result_ty
}

/// Mirrors `printDSOLocation` (`lib/IR/AsmWriter.cpp`):
/// `if (GV.isDSOLocal() && !GV.isImplicitDSOLocal()) Out << "dso_local ";`.
/// So `dso_preemptable` never prints, and neither does `dso_local` on a local
/// linkage or beside a hidden or protected visibility, which imply it.
/// Upstream writes the trailing space; `printFunction`'s caller here spaces
/// its keywords from the front, so each caller places the space itself.
fn dso_location_keyword(is_dso_local: bool, is_implicit_dso_local: bool) -> Option<&'static str> {
    (is_dso_local && !is_implicit_dso_local).then_some("dso_local")
}

/// Mirrors `printAddressSpace` (`lib/IR/AsmWriter.cpp`).
///
/// One branch of the upstream routine is **not** ported: the
/// `PrintAddrspaceName && M ? M->getDataLayout().getAddressSpaceName(AS) : ""`
/// path that prints `addrspace("global")` instead of `addrspace(2)`.
/// `PrintAddrspaceName` is `static cl::opt<bool> PrintAddrspaceName(
/// "print-addrspace-name", cl::Hidden, cl::init(false), …)`; llvmkit has no
/// command-line-option layer for a printer, so the branch has no reachable
/// trigger and upstream's `M` parameter — which exists only to feed it — is
/// dropped. The data is modelled (`DataLayout::address_space_name`); only the
/// option surface is not. Recorded in `docs/future-work.md` and as gap **G6**
/// in `docs/fixture-coverage.md`, which is where an unimplemented *feature*
/// belongs — with the flag at its `cl::init(false)` default the printed bytes
/// match, so it is not a behavioural divergence.
///
/// `pub(crate)` because upstream's fifth call site is the pointer arm of the
/// *type* printer (`TypePrinting::print`, `case Type::PointerTyID`), which
/// lives in `r#type.rs` here. Routing it through this one routine is what
/// keeps the `PrintAddrspaceName` gap above a single-site fix.
pub(crate) fn print_address_space(
    f: &mut fmt::Formatter<'_>,
    addr_space: crate::AddressSpace,
    prefix: &str,
    suffix: &str,
    force_print: bool,
) -> fmt::Result {
    if addr_space == 0 && !force_print {
        return Ok(());
    }
    write!(f, "{prefix}addrspace({addr_space}){suffix}")
}

/// `Value::getType()->getPointerAddressSpace()` for a call-family callee
/// operand, as `maybePrintCallAddrSpace` reads it.
///
/// llvmkit stores a global object's arena type as its **value** type
/// (`GlobalValue::getValueType`), not as the pointer `GlobalValue::getType`
/// hands back, so for a global the address space comes from the object's own
/// field (`docs/divergences.md` D3). An `InlineAsm` callee is address space 0
/// because `InlineAsm::InlineAsm` builds it with
/// `PointerType::getUnqual(FTy->getContext())`. Everything else — an SSA
/// pointer value, or the interned `GlobalValueRef` constant, whose arena type
/// is already `GlobalValue::getType`'s pointer — reads its own type.
///
/// `None` means the operand is not pointer-typed. The builders make that
/// unconstructible (`call_builder` takes a `FunctionValue`, `indirect_call_dyn`
/// a `PointerValue`, `inline_asm_call` an `InlineAsm`), so it is llvmkit's
/// stand-in for upstream's `Operand == nullptr` guard. A `ValueSlot`
/// always names an operand.
fn callee_pointer_address_space<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    callee: ValueSlot,
) -> Option<crate::AddressSpace> {
    let data = module.context().value_data(callee);
    match &data.kind {
        ValueKindData::Function(function) => Some(function.address_space()),
        ValueKindData::GlobalAlias(alias) => Some(alias.address_space),
        ValueKindData::GlobalIfunc(ifunc) => Some(ifunc.address_space),
        ValueKindData::GlobalVariable(global) => Some(global.address_space),
        ValueKindData::InlineAsm(_) => Some(crate::AddressSpace::DEFAULT),
        _ => match module.context().type_data(data.ty) {
            TypeData::Pointer { addr_space } => Some(*addr_space),
            _ => None,
        },
    }
}

/// Mirrors `maybePrintCallAddrSpace` (`lib/IR/AsmWriter.cpp`), whose only two
/// callers are the `CallInst` and `InvokeInst` arms of
/// `AssemblyWriter::printInstruction` — never `CallBrInst`, which resolves its
/// callee at address space 0 unconditionally.
///
/// Nothing is stored on the instruction: the address space is re-derived from
/// the callee operand's pointer type, exactly as upstream does.
fn maybe_print_call_addr_space<B: ModuleBrand>(
    f: &mut fmt::Formatter<'_>,
    module: ModuleView<'_, B>,
    callee: ValueSlot,
) -> fmt::Result {
    let Some(call_addr_space) = callee_pointer_address_space(module, callee) else {
        return f.write_str(" <cannot get addrspace!>");
    };

    // We print the address space of the call if it is non-zero. We also print
    // it if it is zero but not equal to the program address space, so the
    // resulting file parses even without a datalayout string. llvmkit has no
    // `!Mod` case: an instruction always has a module.
    let force_print_addr_space = module.data_layout().program_addr_space() != 0;
    print_address_space(f, call_addr_space, " ", "", force_print_addr_space)
}

fn fmt_int_constant<B: ModuleBrand, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    ty: Type<'_, B, C>,
    words: &[u64],
) -> fmt::Result {
    let bits = match ty.data() {
        TypeData::Integer { bits } => *bits,
        _ => unreachable!("integer-constant ty invariant"),
    };
    if bits == 1 {
        let v = words.first().copied().unwrap_or(0) & 1;
        return f.write_str(if v == 0 { "false" } else { "true" });
    }
    fmt_apint_signed(f, words, bits)
}

struct FloatDecimalBuffer {
    bytes: [u8; 32],
    len: usize,
}

impl FloatDecimalBuffer {
    fn new() -> Self {
        Self {
            bytes: [0; 32],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        match core::str::from_utf8(&self.bytes[..self.len]) {
            Ok(s) => s,
            Err(_) => unreachable!("float decimal buffer contains formatter output"),
        }
    }
}

impl fmt::Write for FloatDecimalBuffer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let Some(end) = self.len.checked_add(s.len()) else {
            return Err(fmt::Error);
        };
        if end > self.bytes.len() {
            return Err(fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

// Mirrors `AsmWriter.cpp::writeAPFloatInternal`: finite single/double
// constants try the six-digit scientific spelling and keep it only when
// parsing that spelling returns the same `double` value.
fn try_write_finite_float_decimal(
    f: &mut fmt::Formatter<'_>,
    value: f64,
) -> Result<bool, fmt::Error> {
    if !value.is_finite() {
        return Ok(false);
    }

    let mut candidate = FloatDecimalBuffer::new();
    write!(&mut candidate, "{value:.5e}")?;
    let text = candidate.as_str();
    let Ok(reparsed) = text.parse::<f64>() else {
        return Ok(false);
    };
    if reparsed != value {
        return Ok(false);
    }

    write_llvm_float_decimal(f, text)?;
    Ok(true)
}

fn write_llvm_float_decimal(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    let Some(exp_index) = text.as_bytes().iter().position(|&b| b == b'e') else {
        return f.write_str(text);
    };
    f.write_str(&text[..exp_index])?;
    f.write_str("0e")?;

    let rest = &text[exp_index + 1..];
    let (sign, digits) = match rest.as_bytes().first() {
        Some(b'-') => ("-", &rest[1..]),
        Some(b'+') => ("+", &rest[1..]),
        _ => ("+", rest),
    };
    f.write_str(sign)?;
    for _ in digits.len()..2 {
        f.write_str("0")?;
    }
    f.write_str(digits)
}

fn low_u16(bits: u128) -> u16 {
    let bytes = bits.to_le_bytes();
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn low_u32(bits: u128) -> u32 {
    let bytes = bits.to_le_bytes();
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn low_u64(bits: u128) -> u64 {
    let bytes = bits.to_le_bytes();
    u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}

/// `Out << format_hex(N, 0, /*Upper=*/true)` — `llvm::format_hex` with a zero
/// width and the `0x` prefix, as `writeConstantInternal`'s `double` arm uses
/// it.
///
/// `format_hex(N, Width, Upper)` builds a `FormattedNumber` that
/// `raw_ostream::operator<<` routes to
/// `write_hex(S, N, HexPrintStyle::PrefixUpper, Width)`, whose body
/// (`lib/Support/NativeFormatting.cpp`) computes
/// `Nibbles = (bit_width(N) + 3) / 4` and
/// `NumChars = max(W, max(1, Nibbles) + PrefixChars)` over a `'0'`-prefilled
/// buffer. With `Width == 0` and `PrefixChars == 2` that is the `0x` prefix
/// plus `max(1, Nibbles)` uppercase digits and **no** padding to sixteen —
/// which is why a small value such as `0x427F4000` prints in eight digits.
fn write_hex_prefixed_upper(f: &mut fmt::Formatter<'_>, value: u64) -> fmt::Result {
    // `unsigned Nibbles = (llvm::bit_width(N) + 3) / 4;` —
    // `u64::BITS - leading_zeros()` *is* `bit_width`, and `(x + 3) / 4` is
    // spelled `div_ceil(4)` here because clippy rejects the open form.
    let bit_width = u64::BITS - value.leading_zeros();
    let nibbles = bit_width.div_ceil(4);
    // `NumChars = max(W, max(1u, Nibbles) + PrefixChars)` with `W == 0`,
    // expressed as the digit count after the prefix. `nibbles <= 16` always,
    // so the `unwrap_or` is dead; it is spelled fallibly because `as` casts
    // are banned, and 16 would still be correct by zero-padding.
    let digits = usize::try_from(nibbles.max(1)).unwrap_or(16);
    write!(f, "0x{value:0digits$X}")
}

fn fmt_float_constant<B: ModuleBrand, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    ty: Type<'_, B, C>,
    bits: u128,
) -> fmt::Result {
    match ty.data() {
        TypeData::Half => write!(f, "0xH{:04X}", low_u16(bits)),
        TypeData::Bfloat => write!(f, "0xR{:04X}", low_u16(bits)),
        TypeData::Float => {
            let value = f32::from_bits(low_u32(bits));
            if value.is_finite() && try_write_finite_float_decimal(f, f64::from(value))? {
                return Ok(());
            }
            let as_double_bits = f64::from(value).to_bits();
            write_hex_prefixed_upper(f, as_double_bits)
        }
        TypeData::Double => {
            let value = f64::from_bits(low_u64(bits));
            if value.is_finite() && try_write_finite_float_decimal(f, value)? {
                return Ok(());
            }
            write_hex_prefixed_upper(f, value.to_bits())
        }
        TypeData::X86Fp80 => {
            let lo = low_u64(bits);
            let hi = low_u16(bits >> 64);
            write!(f, "0xK{hi:04X}{lo:016X}")
        }
        TypeData::Fp128 => {
            let lo = low_u64(bits);
            let hi = low_u64(bits >> 64);
            write!(f, "0xL{lo:016X}{hi:016X}")
        }
        TypeData::PpcFp128 => {
            // Upstream writes the *leading* double first — `AsmWriter.cpp`
            // prints `getLoBits(64)` then `getHiBits(64)`, and its low word
            // holds `DoubleAPFloat::Floats[0]`, the leading component. In
            // llvmkit the pair is stored mirrored (`ap_float.rs::ppc_words`
            // reads the high word as the leading double), so writing the high
            // word first is what puts the leading component first.
            let lo = low_u64(bits);
            let hi = low_u64(bits >> 64);
            write!(f, "0xM{hi:016X}{lo:016X}")
        }
        _ => unreachable!("float-constant ty invariant"),
    }
}

/// Mirrors `llvm::printEscapedString` in
/// `lib/Support/StringExtras.cpp`. Used both for c-string array
/// constants and for `section`/`partition` attributes on globals.
///
/// Generic over [`core::fmt::Write`] rather than taking a
/// [`fmt::Formatter`]: `printBasicBlock`'s `PadToColumn(50)` needs the width
/// of a label that this helper produced, and a `Formatter` cannot be built
/// over a `String`. Every existing caller still passes a `Formatter`, which
/// implements the trait.
fn print_escaped_string<W: fmt::Write>(f: &mut W, bytes: &[u8]) -> fmt::Result {
    for &c in bytes {
        if c == b'\\' {
            f.write_str("\\\\")?;
        } else if (0x20..=0x7e).contains(&c) && c != b'"' {
            f.write_str(
                core::str::from_utf8(&[c])
                    .unwrap_or_else(|_| unreachable!("printable ASCII is valid UTF-8")),
            )?;
        } else {
            // `Out << '\\' << hexdigit(C >> 4) << hexdigit(C & 0x0F)` —
            // `hexdigit`'s `LowerCase` parameter defaults to `false`, so the
            // digits come from `"0123456789ABCDEF"` unmodified.
            write!(f, "\\{c:02X}")?;
        }
    }
    Ok(())
}

pub(crate) fn fmt_llvm_name(f: &mut fmt::Formatter<'_>, prefix: &str, name: &str) -> fmt::Result {
    f.write_str(prefix)?;
    fmt_llvm_name_without_prefix(f, name)
}

/// `%name` as `TypePrinting::print` spells an identified struct.
pub(crate) fn struct_name_spelling(name: &str) -> String {
    struct StructName<'a>(&'a str);

    impl fmt::Display for StructName<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt_llvm_name(f, "%", self.0)
        }
    }

    StructName(name).to_string()
}

/// `printLLVMName(Out, Name, NoPrefix)` (`lib/IR/AsmWriter.cpp`).
///
/// Generic over [`core::fmt::Write`] for the reason
/// [`print_escaped_string`] is.
fn fmt_llvm_name_without_prefix<W: fmt::Write>(f: &mut W, name: &str) -> fmt::Result {
    let bytes = name.as_bytes();
    let needs_quotes = bytes.first().is_some_and(u8::is_ascii_digit)
        || bytes
            .iter()
            .any(|c| !c.is_ascii_alphanumeric() && !matches!(*c, b'-' | b'.' | b'_'));
    if !needs_quotes {
        return f.write_str(name);
    }
    f.write_str("\"")?;
    print_escaped_string(f, bytes)?;
    f.write_str("\"")
}

fn fmt_global_value_ref<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    v: Value<'ctx, B, C>,
) -> fmt::Result {
    match v.name() {
        Some(name) => fmt_llvm_name(f, "@", &name),
        None => match module_global_slot(v.module().core_ref(), v.slot_trusting_same_module()) {
            Some(slot) => write!(f, "@{slot}"),
            // `writeAsOperandInternal`'s `Prefix = '@'` branch reaches the
            // same unsigilled `<badref>`.
            None => f.write_str(BAD_REF),
        },
    }
}

fn module_global_slot(module: &ModuleCore, id: ValueSlot) -> Option<u32> {
    let mut next = 0_u32;
    for global in module.iter_globals::<DynBrand>() {
        if global.as_erased().name().is_none() {
            if global.slot_trusting_same_module() == id {
                return Some(next);
            }
            next = next.saturating_add(1);
        }
    }
    for alias in module.iter_aliases::<DynBrand>() {
        if alias.as_erased().name().is_none() {
            if alias.slot_trusting_same_module() == id {
                return Some(next);
            }
            next = next.saturating_add(1);
        }
    }
    for ifunc in module.iter_ifuncs::<DynBrand>() {
        if ifunc.as_erased().name().is_none() {
            if ifunc.slot_trusting_same_module() == id {
                return Some(next);
            }
            next = next.saturating_add(1);
        }
    }
    for function in module.iter_functions::<DynBrand>() {
        if function.as_erased().name().is_none() {
            if function.slot_trusting_same_module() == id {
                return Some(next);
            }
            next = next.saturating_add(1);
        }
    }
    None
}

/// If the aggregate is `[N x i8]` and every element is a
/// `ConstantInt`, return the underlying byte sequence; else `None`.
/// Mirrors `ConstantDataArray::isString` (in C++ this is a runtime
/// downcast plus a per-element check).
fn collect_byte_string<B: ModuleBrand, C: Capability>(
    module: &ModuleCore,
    ty: Type<'_, B, C>,
    elem_ids: &[ValueSlot],
) -> Option<Vec<u8>> {
    match ty.data() {
        TypeData::Array { elem, .. } => match module.context().type_data(*elem) {
            TypeData::Integer { bits: 8 } => {
                let mut bytes = Vec::with_capacity(elem_ids.len());
                for id in elem_ids {
                    let data = module.context().value_data(*id);
                    match &data.kind {
                        ValueKindData::Constant(ConstantData::Int(words)) => {
                            let v = words.first().copied().unwrap_or(0) & 0xff;
                            let Ok(byte) = u8::try_from(v) else {
                                return None;
                            };
                            bytes.push(byte);
                        }
                        _ => return None,
                    }
                }
                Some(bytes)
            }
            _ => None,
        },
        _ => None,
    }
}

fn is_int_or_fp_splat_value(module: &ModuleCore, id: ValueSlot) -> bool {
    matches!(
        module.context().value_data(id).kind,
        ValueKindData::Constant(ConstantData::Int(_) | ConstantData::Float(_))
    )
}

/// `Out << "splat ("; writeAsOperandInternal(Out, SplatVal, WriterCtx,
/// /*PrintType=*/true); Out << ')';` — the shorthand `writeConstantInternal`
/// writes for a vector whose splat value is a `ConstantInt` or a `ConstantFP`
/// ([`is_int_or_fp_splat_value`]): a fixed `ConstantDataVector` /
/// `ConstantVector`, or the `shufflevector` expression of a scalable splat.
fn fmt_splat_shorthand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    value: Value<'ctx, B, C>,
) -> fmt::Result {
    f.write_str("splat (")?;
    write_operand(f, value, None)?;
    f.write_str(")")
}

fn fmt_aggregate_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    host: Value<'ctx, B, C>,
    elem_ids: &[ValueSlot],
) -> fmt::Result {
    let module = host.module();
    let ty = host.ty();
    // No element list is a `ConstantAggregateZero`: `intern_aggregate` stores
    // a list of nulls as one, which `fmt_constant` prints as `zeroinitializer`
    // before reaching here. The one all-null list it keeps, the
    // `ConstantStruct` an in-place operand change leaves, prints its elements
    // upstream too.
    if let Some(bytes) = collect_byte_string(module.core_ref(), ty, elem_ids) {
        f.write_str("c\"")?;
        print_escaped_string(f, &bytes)?;
        return f.write_str("\"");
    }
    // An element list is no splat and never scalable: `intern_element_list`
    // stores a vector list whose lanes are all one constant, and every
    // scalable vector constant, as a `ConstantData::Splat`
    // (`fmt_splat_constant`). So the list prints its elements, as
    // `writeConstantInternal` prints a `ConstantVector` whose splat value is
    // no `ConstantInt` or `ConstantFP`.
    let (open, close) = match ty.data() {
        TypeData::Array { .. } => ("[", "]"),
        TypeData::Struct(s) => {
            let body = s.body.borrow();
            match body.as_ref() {
                Some(b) if b.packed => ("<{ ", " }>"),
                _ => ("{ ", " }"),
            }
        }
        TypeData::FixedVector { .. } => ("<", ">"),
        _ => unreachable!(
            "aggregate constant ty invariant: an element list is an array, a struct or a fixed vector"
        ),
    };
    f.write_str(open)?;
    let mut first = true;
    for id in elem_ids.iter() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let data = module.context().value_data(*id);
        let v = Value::from_parts(*id, module, data.ty);
        write_operand(f, v, None)?;
    }
    f.write_str(close)
}

/// A [`ConstantData::Splat`], printed as upstream prints the constant it
/// stands for: `splat (…)` for a `ConstantInt` or `ConstantFP` element
/// ([`fmt_splat_shorthand`]); otherwise a
/// fixed splat's lanes in a `< … >` list, as `writeConstantInternal` writes a
/// `ConstantVector` whose splat value is no `ConstantInt` or `ConstantFP`, and
/// a scalable splat as the expression `ConstantVector::getSplat` builds,
/// `shufflevector (insertelement (poison, V, i64 0), poison,
/// zeroinitializer)`. The lanes are written one by one rather than
/// collected, so a long splat costs its output and nothing more.
fn fmt_splat_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    host: Value<'ctx, B, C>,
    element: ValueSlot,
    insert: Option<ValueSlot>,
) -> fmt::Result {
    let module = host.module();
    let ty = host.ty();
    let value = Value::from_parts(element, module, module.context().value_data(element).ty);
    if is_int_or_fp_splat_value(module.core_ref(), element) {
        return fmt_splat_shorthand(f, value);
    }
    let Some((_, lanes, scalable)) = ty.data().as_vector() else {
        unreachable!("splat constant ty invariant: a splat is a vector")
    };
    if scalable && let Some(insert) = insert {
        // `ConstantVector::getSplat`'s `ConstantExpr::getShuffleVector(V,
        // PoisonV, Zeros)`, whose `V` is the `insertelement` the splat stores
        // and whose mask prints as the `i32` zero of the same element count.
        f.write_str("shufflevector (")?;
        let insert = Value::from_parts(insert, module, module.context().value_data(insert).ty);
        write_operand(f, insert, None)?;
        return write!(
            f,
            ", {ty} poison, <vscale x {} x i32> zeroinitializer)",
            lanes.get()
        );
    }
    // Every lane prints the same text, so it is rendered once and written per
    // lane.
    struct Lane<'v, 'ctx, B: ModuleBrand, C: Capability>(&'v Value<'ctx, B, C>);
    impl<B: ModuleBrand, C: Capability> fmt::Display for Lane<'_, '_, B, C> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write_operand(f, *self.0, None)
        }
    }
    let lane_text = Lane(&value).to_string();
    f.write_str("<")?;
    for lane in 0..lanes.get() {
        if lane != 0 {
            f.write_str(", ")?;
        }
        f.write_str(&lane_text)?;
    }
    f.write_str(">")
}

// --------------------------------------------------------------------------
// Instruction printing
// --------------------------------------------------------------------------

pub(super) fn fmt_instruction(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    slots: &SlotTracker,
) -> fmt::Result {
    inst.module()
        .core_ref()
        .with_assembly_observation(|| write_instruction(f, inst, slots))
}

fn write_instruction(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    slots: &SlotTracker,
) -> fmt::Result {
    f.write_str("  ")?;
    let kind = inst_kind_data(inst);
    if produces_named_result(inst) {
        match inst.name() {
            Some(n) => {
                fmt_llvm_name(f, "%", &n)?;
                f.write_str(" = ")?;
            }
            // `if (SlotNum == -1) Out << "<badref> = "; else Out << '%' <<
            //  SlotNum << " = ";`
            None => match slots.local(inst.to_erased().slot_trusting_same_module()) {
                Some(slot) => write!(f, "%{slot} = ")?,
                None => write!(f, "{BAD_REF} = ")?,
            },
        }
    }
    match kind {
        InstructionKindData::Add(b) => fmt_binop(f, "add", inst, b, slots),
        InstructionKindData::Sub(b) => fmt_binop(f, "sub", inst, b, slots),
        InstructionKindData::Mul(b) => fmt_binop(f, "mul", inst, b, slots),
        InstructionKindData::Udiv(b) => fmt_binop(f, "udiv", inst, b, slots),
        InstructionKindData::Sdiv(b) => fmt_binop(f, "sdiv", inst, b, slots),
        InstructionKindData::Urem(b) => fmt_binop(f, "urem", inst, b, slots),
        InstructionKindData::Srem(b) => fmt_binop(f, "srem", inst, b, slots),
        InstructionKindData::Shl(b) => fmt_binop(f, "shl", inst, b, slots),
        InstructionKindData::Lshr(b) => fmt_binop(f, "lshr", inst, b, slots),
        InstructionKindData::Ashr(b) => fmt_binop(f, "ashr", inst, b, slots),
        InstructionKindData::And(b) => fmt_binop(f, "and", inst, b, slots),
        InstructionKindData::Or(b) => fmt_binop(f, "or", inst, b, slots),
        InstructionKindData::Xor(b) => fmt_binop(f, "xor", inst, b, slots),
        InstructionKindData::Fadd(b) => fmt_binop(f, "fadd", inst, b, slots),
        InstructionKindData::Fsub(b) => fmt_binop(f, "fsub", inst, b, slots),
        InstructionKindData::Fmul(b) => fmt_binop(f, "fmul", inst, b, slots),
        InstructionKindData::Fdiv(b) => fmt_binop(f, "fdiv", inst, b, slots),
        InstructionKindData::Frem(b) => fmt_binop(f, "frem", inst, b, slots),
        InstructionKindData::Fcmp(c) => fmt_fcmp(f, inst, c, slots),
        InstructionKindData::Alloca(a) => fmt_alloca(f, inst, a, slots),
        InstructionKindData::Load(l) => fmt_load(f, inst, l, slots),
        InstructionKindData::Store(s) => fmt_store(f, inst, s, slots),
        InstructionKindData::Gep(g) => fmt_gep(f, inst, g, slots),
        InstructionKindData::Call(c) => fmt_call(f, inst, c, slots),
        InstructionKindData::Select(s) => fmt_select(f, inst, s, slots),
        InstructionKindData::Cast(c) => fmt_cast(f, inst, c, slots),
        InstructionKindData::Icmp(c) => fmt_icmp(f, inst, c, slots),
        InstructionKindData::Phi(p) => fmt_phi(f, inst, p, slots),
        InstructionKindData::Switch(d) => fmt_switch(f, inst, d, slots),
        InstructionKindData::IndirectBr(d) => fmt_indirectbr(f, inst, d, slots),
        InstructionKindData::Invoke(d) => fmt_invoke(f, inst, d, slots),
        InstructionKindData::CallBr(d) => fmt_callbr(f, inst, d, slots),
        InstructionKindData::LandingPad(d) => fmt_landingpad(f, inst, d, slots),
        InstructionKindData::Resume(d) => fmt_resume(f, inst, d, slots),
        InstructionKindData::CleanupPad(d) => {
            fmt_funclet_pad(f, inst, "cleanuppad", &d.parent_pad, &d.args, slots)
        }
        InstructionKindData::CatchPad(d) => {
            fmt_funclet_pad(f, inst, "catchpad", &d.parent_pad, &d.args, slots)
        }
        InstructionKindData::CatchReturn(d) => fmt_catchret(f, inst, d, slots),
        InstructionKindData::CleanupReturn(d) => fmt_cleanupret(f, inst, d, slots),
        InstructionKindData::CatchSwitch(d) => fmt_catchswitch(f, inst, d, slots),
        InstructionKindData::Br(b) => fmt_br(f, inst, b, slots),
        InstructionKindData::Fneg(u) => fmt_fneg(f, inst, u, slots),
        InstructionKindData::Freeze(u) => fmt_freeze(f, inst, u, slots),
        InstructionKindData::VaArg(u) => fmt_va_arg(f, inst, u, slots),
        InstructionKindData::ExtractValue(d) => fmt_extract_value(f, inst, d, slots),
        InstructionKindData::InsertValue(d) => fmt_insert_value(f, inst, d, slots),
        InstructionKindData::ExtractElement(d) => fmt_extract_element(f, inst, d, slots),
        InstructionKindData::InsertElement(d) => fmt_insert_element(f, inst, d, slots),
        InstructionKindData::ShuffleVector(d) => fmt_shuffle_vector(f, inst, d, slots),
        InstructionKindData::Fence(d) => fmt_fence(f, d),
        InstructionKindData::AtomicCmpXchg(d) => fmt_cmpxchg(f, inst, d, slots),
        InstructionKindData::AtomicRmw(d) => fmt_atomicrmw(f, inst, d, slots),
        InstructionKindData::Unreachable(_) => f.write_str("unreachable"),
        InstructionKindData::Ret(r) => fmt_ret(f, inst, r, slots),
    }?;
    fmt_metadata_attachments(
        f,
        &inst.metadata_stored(),
        inst.module().core_ref(),
        Some(slots),
        ", ",
    )
}

fn fmt_binop(
    f: &mut fmt::Formatter<'_>,
    opcode: &str,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    b: &BinaryOpData,
    slots: &SlotTracker,
) -> fmt::Result {
    f.write_str(opcode)?;
    if b.no_unsigned_wrap {
        f.write_str(" nuw")?;
    }
    if b.no_signed_wrap {
        f.write_str(" nsw")?;
    }
    if b.is_exact {
        f.write_str(" exact")?;
    }
    if b.disjoint {
        f.write_str(" disjoint")?;
    }
    // Mirrors `writeOptimizationInfo` in `lib/IR/AsmWriter.cpp`: an
    // `FPMathOperator` prints its FMF (` <flags>`) before the operands.
    if !b.fmf.is_empty() {
        write!(f, " {}", b.fmf)?;
    }
    f.write_str(" ")?;
    let module = inst.module();
    let lhs_data = module.context().value_data(b.lhs.get());
    let lhs = Value::from_parts(b.lhs.get(), module, lhs_data.ty);
    write!(f, "{} ", lhs.ty())?;
    fmt_operand_ref(f, lhs, Some(slots))?;
    f.write_str(", ")?;
    let rhs_data = module.context().value_data(b.rhs.get());
    let rhs = Value::from_parts(b.rhs.get(), module, rhs_data.ty);
    fmt_operand_ref(f, rhs, Some(slots))
}

fn fmt_cast(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    c: &CastOpData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `<keyword> <src-ty> <src-ref> to <dst-ty>`
    f.write_str(c.kind.keyword())?;
    // `fptrunc` and `fpext` are the two `FPMathOperator` casts.
    if !c.fmf.is_empty() {
        write!(f, " {}", c.fmf)?;
    }
    match c.kind {
        CastOpcode::Trunc => {
            if c.nuw {
                f.write_str(" nuw")?;
            }
            if c.nsw {
                f.write_str(" nsw")?;
            }
        }
        CastOpcode::Zext | CastOpcode::UiToFp if c.nneg() => {
            f.write_str(" nneg")?;
        }
        _ => {}
    }
    f.write_str(" ")?;
    let module = inst.module();
    let src_data = module.context().value_data(c.src.get());
    let src = Value::from_parts(c.src.get(), module, src_data.ty);
    write!(f, "{} ", src.ty())?;
    fmt_operand_ref(f, src, Some(slots))?;
    write!(f, " to {}", inst.ty())
}

fn fmt_fneg(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    u: &FnegInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `fneg [<fmf>] <ty> <src>` --- mirrors `printInstruction` /
    // `writeOptimizationInfo` in `lib/IR/AsmWriter.cpp`.
    f.write_str("fneg")?;
    if !u.fmf.is_empty() {
        f.write_str(" ")?;
        write!(f, "{}", u.fmf)?;
    }
    let module = inst.module();
    let src_data = module.context().value_data(u.src.get());
    let src = Value::from_parts(u.src.get(), module, src_data.ty);
    write!(f, " {} ", src.ty())?;
    fmt_operand_ref(f, src, Some(slots))
}

fn fmt_freeze(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    u: &FreezeInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `freeze <ty> <src>`
    f.write_str("freeze ")?;
    let module = inst.module();
    let src_data = module.context().value_data(u.src.get());
    let src = Value::from_parts(u.src.get(), module, src_data.ty);
    write!(f, "{} ", src.ty())?;
    fmt_operand_ref(f, src, Some(slots))
}

fn fmt_va_arg(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    u: &VaArgInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `va_arg <list-ty> <list-val>, <result-ty>`
    f.write_str("va_arg ")?;
    let module = inst.module();
    let src_data = module.context().value_data(u.src.get());
    let src = Value::from_parts(u.src.get(), module, src_data.ty);
    write!(f, "{} ", src.ty())?;
    fmt_operand_ref(f, src, Some(slots))?;
    write!(f, ", {}", inst.ty())
}

fn fmt_extract_value(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &ExtractValueInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `extractvalue <agg-ty> <agg>, idx0, idx1, ...`
    // Mirrors the `dyn_cast<ExtractValueInst>` branch of
    // `printInstruction` in `lib/IR/AsmWriter.cpp`.
    f.write_str("extractvalue ")?;
    let module = inst.module();
    let agg_id = d.aggregate.get();
    let agg_data = module.context().value_data(agg_id);
    let agg = Value::from_parts(agg_id, module, agg_data.ty);
    write!(f, "{} ", agg.ty())?;
    fmt_operand_ref(f, agg, Some(slots))?;
    for idx in d.indices.iter() {
        write!(f, ", {idx}")?;
    }
    Ok(())
}

fn fmt_insert_value(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &InsertValueInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `insertvalue <agg-ty> <agg>, <elt-ty> <elt>, idx0, idx1, ...`
    f.write_str("insertvalue ")?;
    let module = inst.module();
    let agg_id = d.aggregate.get();
    let agg_data = module.context().value_data(agg_id);
    let agg = Value::from_parts(agg_id, module, agg_data.ty);
    write!(f, "{} ", agg.ty())?;
    fmt_operand_ref(f, agg, Some(slots))?;
    f.write_str(", ")?;
    let val_id = d.value.get();
    let val_data = module.context().value_data(val_id);
    let val = Value::from_parts(val_id, module, val_data.ty);
    write!(f, "{} ", val.ty())?;
    fmt_operand_ref(f, val, Some(slots))?;
    for idx in d.indices.iter() {
        write!(f, ", {idx}")?;
    }
    Ok(())
}

fn fmt_extract_element(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &ExtractElementInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `extractelement <vec-ty> <vec>, <idx-ty> <idx>`
    // Falls through `printInstruction`'s default branch with
    // PrintAllTypes=true (vector type != index type).
    f.write_str("extractelement ")?;
    let module = inst.module();
    let vec_id = d.vector.get();
    let vec_data = module.context().value_data(vec_id);
    let vec = Value::from_parts(vec_id, module, vec_data.ty);
    write!(f, "{} ", vec.ty())?;
    fmt_operand_ref(f, vec, Some(slots))?;
    f.write_str(", ")?;
    let idx_id = d.index.get();
    let idx_data = module.context().value_data(idx_id);
    let idx = Value::from_parts(idx_id, module, idx_data.ty);
    write!(f, "{} ", idx.ty())?;
    fmt_operand_ref(f, idx, Some(slots))
}

fn fmt_insert_element(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &InsertElementInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `insertelement <vec-ty> <vec>, <elt-ty> <elt>, <idx-ty> <idx>`
    f.write_str("insertelement ")?;
    let module = inst.module();
    let vec_id = d.vector.get();
    let vec_data = module.context().value_data(vec_id);
    let vec = Value::from_parts(vec_id, module, vec_data.ty);
    write!(f, "{} ", vec.ty())?;
    fmt_operand_ref(f, vec, Some(slots))?;
    f.write_str(", ")?;
    let val_id = d.value.get();
    let val_data = module.context().value_data(val_id);
    let val = Value::from_parts(val_id, module, val_data.ty);
    write!(f, "{} ", val.ty())?;
    fmt_operand_ref(f, val, Some(slots))?;
    f.write_str(", ")?;
    let idx_id = d.index.get();
    let idx_data = module.context().value_data(idx_id);
    let idx = Value::from_parts(idx_id, module, idx_data.ty);
    write!(f, "{} ", idx.ty())?;
    fmt_operand_ref(f, idx, Some(slots))
}

fn fmt_shuffle_vector(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &ShuffleVectorInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `shufflevector <ty> <v1>, <ty> <v2>, <mask>` --- the mask is
    // emitted via `printShuffleMask` in `lib/IR/AsmWriter.cpp`. The
    // result type is `<N x i32>` where N == mask length.
    f.write_str("shufflevector ")?;
    let module = inst.module();
    let l_id = d.lhs.get();
    let l_data = module.context().value_data(l_id);
    let l = Value::from_parts(l_id, module, l_data.ty);
    write!(f, "{} ", l.ty())?;
    fmt_operand_ref(f, l, Some(slots))?;
    f.write_str(", ")?;
    let r_id = d.rhs.get();
    let r_data = module.context().value_data(r_id);
    let r = Value::from_parts(r_id, module, r_data.ty);
    write!(f, "{} ", r.ty())?;
    fmt_operand_ref(f, r, Some(slots))?;
    print_shuffle_mask(f, inst.ty(), &d.mask)
}

fn print_shuffle_mask<B: ModuleBrand, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    result_ty: Type<'_, B, C>,
    mask: &[ShuffleMaskElem],
) -> fmt::Result {
    // Mirrors `printShuffleMask` in `lib/IR/AsmWriter.cpp`.
    f.write_str(", <")?;
    if matches!(result_ty.data(), TypeData::ScalableVector { .. }) {
        f.write_str("vscale x ")?;
    }
    write!(f, "{} x i32> ", mask.len())?;
    // `all_of` over an empty `ArrayRef` is vacuously true upstream, so an empty
    // mask takes the `zeroinitializer` arm there. These two used to carry an
    // `!mask.is_empty() &&` guard that would have printed `<>` instead; it was
    // an unannounced deviation inside a routine whose comment claims a mirror.
    let all_zero = mask.iter().all(|e| *e == ShuffleMaskElem::Lane(0));
    let all_poison = mask.iter().all(|e| *e == ShuffleMaskElem::Poison);
    if all_zero {
        f.write_str("zeroinitializer")?;
    } else if all_poison {
        f.write_str("poison")?;
    } else {
        f.write_str("<")?;
        for (i, &e) in mask.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            f.write_str("i32 ")?;
            match e {
                ShuffleMaskElem::Poison => f.write_str("poison")?,
                ShuffleMaskElem::Lane(lane) => write!(f, "{lane}")?,
            }
        }
        f.write_str(">")?;
    }
    Ok(())
}

fn write_atomic_suffix(
    f: &mut fmt::Formatter<'_>,
    ordering: AtomicOrdering,
    sync_scope: &SyncScope,
) -> fmt::Result {
    // Mirrors `AssemblyWriter::writeAtomic` in `lib/IR/AsmWriter.cpp`:
    //   ` syncscope("...") <ordering>` (system scope omits the qualifier).
    if matches!(ordering, AtomicOrdering::NotAtomic) {
        return Ok(());
    }
    if !sync_scope.is_default() {
        write!(f, " {sync_scope}")?;
    }
    write!(f, " {ordering}")
}

fn fmt_fence(f: &mut fmt::Formatter<'_>, d: &FenceInstData) -> fmt::Result {
    // `fence [syncscope("...")] <ordering>`
    f.write_str("fence")?;
    write_atomic_suffix(f, d.ordering.into(), &d.sync_scope)
}

fn fmt_cmpxchg(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &AtomicCmpXchgInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `cmpxchg [weak] [volatile] <ptr-ty> <ptr>, <cmp-ty> <cmp>, <new-ty> <new>
    //          [syncscope("...")] <success-ord> <failure-ord>, align N`
    f.write_str("cmpxchg")?;
    if d.weak {
        f.write_str(" weak")?;
    }
    if d.volatile {
        f.write_str(" volatile")?;
    }
    let module = inst.module();
    let ptr_id = d.ptr.get();
    let ptr_data = module.context().value_data(ptr_id);
    let ptr = Value::from_parts(ptr_id, module, ptr_data.ty);
    write!(f, " {} ", ptr.ty())?;
    fmt_operand_ref(f, ptr, Some(slots))?;
    f.write_str(", ")?;
    let cmp_id = d.cmp.get();
    let cmp_data = module.context().value_data(cmp_id);
    let cmp = Value::from_parts(cmp_id, module, cmp_data.ty);
    write!(f, "{} ", cmp.ty())?;
    fmt_operand_ref(f, cmp, Some(slots))?;
    f.write_str(", ")?;
    let new_id = d.new_val.get();
    let new_data = module.context().value_data(new_id);
    let new_v = Value::from_parts(new_id, module, new_data.ty);
    write!(f, "{} ", new_v.ty())?;
    fmt_operand_ref(f, new_v, Some(slots))?;
    if !d.sync_scope.is_default() {
        write!(f, " {}", d.sync_scope)?;
    }
    write!(f, " {} {}", d.success_ordering, d.failure_ordering)?;
    if let Some(a) = d.align.align() {
        write!(f, ", align {}", a.value())?;
    }
    Ok(())
}

fn fmt_atomicrmw(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &AtomicRmwInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `atomicrmw [volatile] <op> <ptr-ty> <ptr>, <val-ty> <val>
    //           [syncscope("...")] <ordering>, align N`
    f.write_str("atomicrmw")?;
    if d.volatile {
        f.write_str(" volatile")?;
    }
    write!(f, " {} ", d.op)?;
    let module = inst.module();
    let ptr_id = d.ptr.get();
    let ptr_data = module.context().value_data(ptr_id);
    let ptr = Value::from_parts(ptr_id, module, ptr_data.ty);
    write!(f, "{} ", ptr.ty())?;
    fmt_operand_ref(f, ptr, Some(slots))?;
    f.write_str(", ")?;
    let val_id = d.value.get();
    let val_data = module.context().value_data(val_id);
    let val = Value::from_parts(val_id, module, val_data.ty);
    write!(f, "{} ", val.ty())?;
    fmt_operand_ref(f, val, Some(slots))?;
    write_atomic_suffix(f, d.ordering.into(), &d.sync_scope)?;
    if let Some(a) = d.align.align() {
        write!(f, ", align {}", a.value())?;
    }
    Ok(())
}

fn fmt_ret(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    r: &ReturnOpData,
    slots: &SlotTracker,
) -> fmt::Result {
    match r.value.get() {
        None => f.write_str("ret void"),
        Some(id) => {
            let module = inst.module();
            let data = module.context().value_data(id);
            let v = Value::from_parts(id, module, data.ty);
            f.write_str("ret ")?;
            write_operand(f, v, Some(slots))
        }
    }
}

fn fmt_icmp(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    c: &CmpInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    let module = inst.module();
    let lhs_data = module.context().value_data(c.lhs.get());
    let lhs = Value::from_parts(c.lhs.get(), module, lhs_data.ty);
    if c.samesign {
        write!(f, "icmp samesign {} {} ", c.predicate.as_str(), lhs.ty())?;
    } else {
        write!(f, "icmp {} {} ", c.predicate.as_str(), lhs.ty())?;
    }
    fmt_operand_ref(f, lhs, Some(slots))?;
    f.write_str(", ")?;
    let rhs_data = module.context().value_data(c.rhs.get());
    let rhs = Value::from_parts(c.rhs.get(), module, rhs_data.ty);
    fmt_operand_ref(f, rhs, Some(slots))
}
fn fmt_fcmp(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    c: &FcmpInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `fcmp [<fmf>] <pred> <ty> <lhs>, <rhs>`. The optional FMF block
    // mirrors `writeOptimizationInfo` in `lib/IR/AsmWriter.cpp`.
    let module = inst.module();
    let lhs_data = module.context().value_data(c.lhs.get());
    let lhs = Value::from_parts(c.lhs.get(), module, lhs_data.ty);
    f.write_str("fcmp")?;
    if !c.fmf.is_empty() {
        write!(f, " {}", c.fmf)?;
    }
    write!(f, " {} {} ", c.predicate.as_str(), lhs.ty())?;
    fmt_operand_ref(f, lhs, Some(slots))?;
    f.write_str(", ")?;
    let rhs_data = module.context().value_data(c.rhs.get());
    let rhs = Value::from_parts(c.rhs.get(), module, rhs_data.ty);
    fmt_operand_ref(f, rhs, Some(slots))
}
fn fmt_alloca(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    a: &AllocaInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    let module = inst.module();
    let allocated = Type::new(a.allocated_ty, module);
    // Mirrors AsmWriter's AllocaInst arm: `inalloca` then `swifterror`
    // before the allocated type.
    write!(f, "alloca ")?;
    if a.flags.is_inalloca() {
        write!(f, "inalloca ")?;
    }
    if a.flags.is_swifterror() {
        write!(f, "swifterror ")?;
    }
    write!(f, "{}", allocated)?;
    if let Some(num_id) = a.num_elements.get() {
        let nd = module.context().value_data(num_id);
        let nv = Value::from_parts(num_id, module, nd.ty);
        // Upstream suppresses a canonical `i32 1` array size (isArrayAllocation
        // is false and the size type is i32); print any other size.
        let is_canonical_one = crate::constants::is_constant_int_one(module.core_ref(), num_id)
            && matches!(
                module.context().type_data(nd.ty),
                crate::r#type::TypeData::Integer { bits: 32 }
            );
        if !is_canonical_one {
            write!(f, ", {} ", nv.ty())?;
            fmt_operand_ref(f, nv, Some(slots))?;
        }
    }
    if let Some(al) = a.align.align() {
        write!(f, ", align {}", al.value())?;
    }
    // Mirrors AsmWriter's AllocaInst arm:
    // `printAddressSpace(AI->getModule(), AI->getAddressSpace(), Out,
    // /*Prefix=*/", ")` — empty suffix, no force.
    print_address_space(f, a.addr_space, ", ", "", false)
}

fn fmt_load(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    l: &LoadInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // Mirrors `AssemblyWriter::printInstruction` LoadInst arm in
    // `lib/IR/AsmWriter.cpp`: `load [atomic] [volatile] <ty>, <ptrty> <ptr>
    // [syncscope("...")] <ordering>, align N`.
    let module = inst.module();
    let pointee = Type::new(l.pointee_ty, module);
    f.write_str("load")?;
    if l.is_atomic() {
        f.write_str(" atomic")?;
    }
    if l.volatile {
        f.write_str(" volatile")?;
    }
    write!(f, " {}, ", pointee)?;
    let pd = module.context().value_data(l.ptr.get());
    let pv = Value::from_parts(l.ptr.get(), module, pd.ty);
    write!(f, "{} ", pv.ty())?;
    fmt_operand_ref(f, pv, Some(slots))?;
    if let Some(ordering) = l.ordering {
        write_atomic_suffix(f, ordering.into(), &l.sync_scope)?;
    }
    if let Some(al) = l.align.align() {
        write!(f, ", align {}", al.value())?;
    }
    Ok(())
}

fn fmt_store(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    s: &StoreInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // Mirrors `AssemblyWriter::printInstruction` StoreInst arm in
    // `lib/IR/AsmWriter.cpp`: `store [atomic] [volatile] <valty> <val>,
    // <ptrty> <ptr> [syncscope("...")] <ordering>, align N`.
    let module = inst.module();
    f.write_str("store")?;
    if s.is_atomic() {
        f.write_str(" atomic")?;
    }
    if s.volatile {
        f.write_str(" volatile")?;
    }
    f.write_str(" ")?;
    let vd = module.context().value_data(s.value.get());
    let vv = Value::from_parts(s.value.get(), module, vd.ty);
    write!(f, "{} ", vv.ty())?;
    fmt_operand_ref(f, vv, Some(slots))?;
    f.write_str(", ")?;
    let pd = module.context().value_data(s.ptr.get());
    let pv = Value::from_parts(s.ptr.get(), module, pd.ty);
    write!(f, "{} ", pv.ty())?;
    fmt_operand_ref(f, pv, Some(slots))?;
    if let Some(ordering) = s.ordering {
        write_atomic_suffix(f, ordering.into(), &s.sync_scope)?;
    }
    if let Some(al) = s.align.align() {
        write!(f, ", align {}", al.value())?;
    }
    Ok(())
}

fn fmt_gep(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    g: &GepInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    let module = inst.module();
    f.write_str("getelementptr ")?;
    let flags_str = format!("{}", g.flags);
    if !flags_str.is_empty() {
        write!(f, "{} ", flags_str)?;
    }
    let source = Type::new(g.source_ty, module);
    write!(f, "{}, ", source)?;
    let pd = module.context().value_data(g.ptr.get());
    let pv = Value::from_parts(g.ptr.get(), module, pd.ty);
    write!(f, "{} ", pv.ty())?;
    fmt_operand_ref(f, pv, Some(slots))?;
    for idx_cell in g.indices.iter() {
        let iid = idx_cell.get();
        let id_data = module.context().value_data(iid);
        let iv = Value::from_parts(iid, module, id_data.ty);
        f.write_str(", ")?;
        write!(f, "{} ", iv.ty())?;
        fmt_operand_ref(f, iv, Some(slots))?;
    }
    Ok(())
}

fn fmt_call(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    c: &CallInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    if let Some(kw) = c.tail_kind.get().keyword() {
        write!(f, "{} ", kw)?;
    }
    f.write_str("call")?;
    // `writeOptimizationInfo` runs straight after the opcode name, so the flags
    // land between `call` and the calling convention — the same place
    // `LLParser::parseCall` eats them.
    if !c.fmf.is_empty() {
        write!(f, " {}", c.fmf)?;
    }
    // Upstream's `CallInst` arm writes a *leading* space with each optional
    // piece — `if (…) { Out << " "; printCallingConv(…); }`,
    // `if (PAL.hasRetAttrs()) Out << ' ' << …` — and only then the single
    // `Out << ' '` that precedes the type. llvmkit used to front-load that
    // space instead; the byte stream is the same either way, but
    // `maybePrintCallAddrSpace` sits between the return attributes and the
    // type and calls `printAddressSpace` with `Prefix=" "`, so the separator
    // has to belong to each piece for the port to be 1:1.
    if c.calling_conv != crate::CallingConv::C {
        write!(f, " {}", c.calling_conv)?;
    }
    let module = inst.module();
    let attrs = module.context().call_attributes(c.attrs.get());
    if attrs.return_attrs().get(AttrIndex::Return).is_some() {
        f.write_str(" ")?;
    }
    fmt_attribute_set(f, attrs.return_attrs(), AttrIndex::Return, false, module)?;
    // Only print addrspace(N) if necessary:
    maybe_print_call_addr_space(f, module, c.callee.get())?;
    f.write_str(" ")?;
    // LLVM prints the callee function type for varargs call sites so the
    // fixed parameter prefix is preserved (`call i32 (ptr, ...) @printf(...)`).
    // Non-varargs direct calls keep the compact result-type spelling.
    if module
        .context()
        .type_data(c.fn_ty)
        .as_function()
        .is_some_and(|(_, _, is_var_arg)| is_var_arg)
    {
        write!(f, "{} ", Type::new(c.fn_ty, module))?;
    } else {
        write!(f, "{} ", inst.ty())?;
    }
    let cd = module.context().value_data(c.callee.get());
    let callee = Value::from_parts(c.callee.get(), module, cd.ty);
    let intrinsic_descriptor = descriptor_for_callee(callee);
    // An inline-asm callee prints the `asm "...", "..."` form in place of
    // an `@name` / SSA operand. Mirrors `AssemblyWriter`'s `CallInst`
    // path, which routes an `InlineAsm` callee through `writeOperand`'s
    // `asm` printer rather than emitting a symbolic callee.
    match &cd.kind {
        ValueKindData::InlineAsm(d) => fmt_inline_asm(f, d)?,
        _ => fmt_operand_ref(f, callee, Some(slots))?,
    }
    f.write_str("(")?;
    let mut first = true;
    for (idx, arg_cell) in c.args.iter().enumerate() {
        let aid = arg_cell.get();
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let ad = module.context().value_data(aid);
        let av = Value::from_parts(aid, module, ad.ty);
        if let Some(descriptor) = intrinsic_descriptor.as_ref() {
            fmt_intrinsic_pretty_arg_comment(f, descriptor.pretty_print_arg(idx), av)?;
        }
        write!(f, "{} ", av.ty())?;
        if let Some(arg_attr) = attrs.arg_attrs().get(idx) {
            fmt_attribute_set(f, arg_attr, AttrIndex::Param(0), false, module)?;
            if arg_attr.get(AttrIndex::Param(0)).is_some() {
                f.write_str(" ")?;
            }
        }
        fmt_operand_ref(f, av, Some(slots))?;
    }
    // A musttail call in a varargs function forwards the varargs with a
    // trailing `...` (AsmWriter's CallInst arm:
    // `isMustTailCall() && getParent()->getParent()->isVarArg()`).
    if matches!(c.tail_kind.get(), TailCallKind::MustTail) {
        let enclosing_varargs = inst
            .as_erased()
            .local_parent_function_id()
            .is_some_and(|fn_id| {
                FunctionValue::<Dyn, _, ReadOnly>::from_parts_unchecked(fn_id, module)
                    .signature()
                    .is_var_arg()
            });
        if enclosing_varargs {
            if !c.args.is_empty() {
                f.write_str(", ")?;
            }
            f.write_str("...")?;
        }
    }
    f.write_str(")")?;
    fmt_call_attributes(f, attrs, inst, slots)?;
    fmt_operand_bundles(f, &c.operand_bundles, module.core_ref(), slots)
}

fn fmt_intrinsic_pretty_arg_comment<B: ModuleBrand, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    pretty: Option<PrettyPrintArg>,
    value: Value<'_, B, C>,
) -> fmt::Result {
    let Some(pretty) = pretty else {
        return Ok(());
    };
    let Some(comment) = intrinsic_pretty_arg_comment(pretty, value) else {
        return Ok(());
    };
    write!(f, "/* {comment} */ ")
}

fn intrinsic_pretty_arg_comment<B: ModuleBrand, C: Capability>(
    pretty: PrettyPrintArg,
    value: Value<'_, B, C>,
) -> Option<String> {
    let rendered_value = intrinsic_pretty_arg_value(pretty.printer, value)?;
    if pretty.name.is_empty() {
        return Some(rendered_value);
    }
    Some(format!("{}={rendered_value}", pretty.name))
}

fn intrinsic_pretty_arg_value<B: ModuleBrand, C: Capability>(
    printer: &str,
    value: Value<'_, B, C>,
) -> Option<String> {
    let zext = constant_int_zext_u128(value)?;
    let text = match printer {
        "" => zext.to_string(),
        "printTcgen05MMAKind" => match zext {
            0 => "f16",
            1 => "tf32",
            2 => "f8f6f4",
            3 => "i8",
            _ => return None,
        }
        .to_owned(),
        "printTcgen05CollectorUsageOp" => match zext {
            0 => "discard",
            1 => "lastuse",
            2 => "fill",
            3 => "use",
            _ => return None,
        }
        .to_owned(),
        "printTensormapElemType" => lookup_pretty_arg_name(
            zext,
            &[
                "u8",
                "u16",
                "u32",
                "s32",
                "u64",
                "s64",
                "f16",
                "f32",
                "f32.ftz",
                "f64",
                "bf16",
                "tf32",
                "tf32.ftz",
                "b4x16",
                "b4x16_p64",
                "b6x16_p32",
            ],
        )?,
        "printTensormapInterleaveLayout" => {
            lookup_pretty_arg_name(zext, &["No interleave", "16B interleave", "32B interleave"])?
        }
        "printTensormapSwizzleMode" => lookup_pretty_arg_name(
            zext,
            &[
                "No swizzling",
                "32B swizzling",
                "64B swizzling",
                "128B swizzling",
                "96B swizzling",
            ],
        )?,
        "printTensormapSwizzleAtomicity" => {
            lookup_pretty_arg_name(zext, &["16B", "32B", "32B + 8B flip", "64B"])?
        }
        "printTensormapFillMode" => {
            if zext == 0 {
                "Zero fill".to_owned()
            } else {
                "OOB-NaN fill".to_owned()
            }
        }
        _ => return None,
    };
    Some(text)
}

fn lookup_pretty_arg_name(value: u128, names: &[&str]) -> Option<String> {
    let index = usize::try_from(value).ok()?;
    names.get(index).map(|name| (*name).to_owned())
}

fn constant_int_zext_u128<B: ModuleBrand, C: Capability>(value: Value<'_, B, C>) -> Option<u128> {
    let TypeData::Integer { bits } = value.ty().data() else {
        return None;
    };
    let ValueKindData::Constant(ConstantData::Int(words)) = &value.data().kind else {
        return None;
    };
    ApInt::from_words(*bits, words).try_zext_u128()
}

/// Mirrors `knownBundleName` (`lib/IR/LLVMContext.cpp`), the spelling table
/// `LLVMContext::LLVMContext` registers for the `OB_*` operand-bundle tags.
pub(crate) fn operand_bundle_tag_name(tag: &OperandBundleTag) -> &str {
    match tag {
        OperandBundleTag::Deopt => "deopt",
        OperandBundleTag::Funclet => "funclet",
        OperandBundleTag::GcTransition => "gc-transition",
        OperandBundleTag::CfGuardTarget => "cfguardtarget",
        OperandBundleTag::Preallocated => "preallocated",
        OperandBundleTag::GcLive => "gc-live",
        OperandBundleTag::ClangArcAttachedCall => "clang.arc.attachedcall",
        OperandBundleTag::PtrAuth => "ptrauth",
        OperandBundleTag::Kcfi => "kcfi",
        OperandBundleTag::ConvergenceCtrl => "convergencectrl",
        OperandBundleTag::Align => "align",
        OperandBundleTag::DeactivationSymbol => "deactivation-symbol",
        OperandBundleTag::Ignore => "ignore",
        OperandBundleTag::Custom(name) => name.as_str(),
    }
}

/// Mirrors `AssemblyWriter::writeOperandBundles` (`lib/IR/AsmWriter.cpp`)
/// statement for statement, including the spaces inside `" [ "` and `" ]"`
/// that make the printed list `call void @g() [ "tag"(i32 0) ]`.
///
/// Upstream's `if (Input == nullptr) Out << "<null operand bundle!>";` has no
/// counterpart and cannot have one: an input is a bare arena index, not an
/// optional pointer, so a null input is unrepresentable. The branch is
/// recorded here rather than invented as a dead arm.
fn fmt_operand_bundles(
    f: &mut fmt::Formatter<'_>,
    bundles: &[OperandBundleData],
    module: &ModuleCore,
    slots: &SlotTracker,
) -> fmt::Result {
    // `if (!Call->hasOperandBundles()) return;`
    if bundles.is_empty() {
        return Ok(());
    }
    // `Out << " [ ";`
    f.write_str(" [ ")?;
    // `ListSeparator LS;` — its default separator is ", " and its first use
    // emits the empty prefix, which is what the `idx != 0` guard renders.
    for (idx, bundle) in bundles.iter().enumerate() {
        // `Out << LS`
        if idx != 0 {
            f.write_str(", ")?;
        }
        // `Out << '"'`
        f.write_str("\"")?;
        // `printEscapedString(BU.getTagName(), Out)`
        print_escaped_string(f, operand_bundle_tag_name(bundle.tag()).as_bytes())?;
        // `Out << '"'`
        f.write_str("\"")?;
        // `Out << '('`
        f.write_str("(")?;
        // `ListSeparator InnerLS;`
        for (input_idx, id) in bundle.inputs().enumerate() {
            // `Out << InnerLS`
            if input_idx != 0 {
                f.write_str(", ")?;
            }
            // `writeAsOperandInternal(Out, Input, WriterCtx, /*PrintType=*/true)`
            let data = module.context().value_data(id);
            let value = Value::<DynBrand, ReadOnly>::from_parts(id, module, data.ty);
            write_operand(f, value, Some(slots))?;
        }
        // `Out << ')'`
        f.write_str(")")?;
    }
    // `Out << " ]";`
    f.write_str(" ]")
}

fn fmt_landingpad(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &LandingPadInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // Mirrors `printInstruction`'s `LandingPadInst` arm:
    //   `landingpad <ty>`
    //   followed by `\n          cleanup` and `\n          catch <ty> <val>` /
    //   `\n          filter <ty> <val>` lines.
    f.write_str("landingpad ")?;
    write!(f, "{}", inst.ty())?;
    let cleanup = d.cleanup.get();
    let clauses = d.clauses.borrow();
    if cleanup || !clauses.is_empty() {
        f.write_str("\n")?;
    }
    if cleanup {
        f.write_str("          cleanup")?;
    }
    let module = inst.module();
    for (i, (kind, op_cell)) in clauses.iter().enumerate() {
        if i != 0 || cleanup {
            f.write_str("\n")?;
        }
        let kw = match kind {
            LandingPadClauseKind::Catch => "          catch ",
            LandingPadClauseKind::Filter => "          filter ",
        };
        f.write_str(kw)?;
        let op_id = op_cell.get();
        let op_data = module.context().value_data(op_id);
        let op_v = Value::from_parts(op_id, module, op_data.ty);
        write!(f, "{} ", op_v.ty())?;
        fmt_operand_ref(f, op_v, Some(slots))?;
    }
    Ok(())
}

fn fmt_resume(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &ResumeInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `resume <ty> <value>`
    f.write_str("resume ")?;
    let module = inst.module();
    let v_id = d.value.get();
    let v_data = module.context().value_data(v_id);
    let v = Value::from_parts(v_id, module, v_data.ty);
    write!(f, "{} ", v.ty())?;
    fmt_operand_ref(f, v, Some(slots))
}

fn fmt_funclet_pad(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    keyword: &str,
    parent_pad: &PublicationCell<Option<ValueSlot>>,
    args: &[PublicationCell<ValueSlot>],
    slots: &SlotTracker,
) -> fmt::Result {
    // `<keyword> within <parent> [<arg-ty> <arg>, ...]`
    f.write_str(keyword)?;
    f.write_str(" within ")?;
    let module = inst.module();
    match parent_pad.get() {
        None => f.write_str("none")?,
        Some(id) => {
            let pd = module.context().value_data(id);
            let pv = Value::from_parts(id, module, pd.ty);
            fmt_operand_ref(f, pv, Some(slots))?;
        }
    }
    f.write_str(" [")?;
    let mut first = true;
    for arg_cell in args.iter() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let aid = arg_cell.get();
        let ad = module.context().value_data(aid);
        let av = Value::from_parts(aid, module, ad.ty);
        write!(f, "{} ", av.ty())?;
        fmt_operand_ref(f, av, Some(slots))?;
    }
    f.write_str("]")
}

fn fmt_catchret(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &CatchReturnInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `catchret from <catchpad> to label <bb>`
    f.write_str("catchret from ")?;
    let module = inst.module();
    let cp_id = d.catch_pad.get();
    let cp_data = module.context().value_data(cp_id);
    let cp = Value::from_parts(cp_id, module, cp_data.ty);
    fmt_operand_ref(f, cp, Some(slots))?;
    f.write_str(" to ")?;
    let bb_data = module.context().value_data(d.target_bb.get());
    let bb = Value::from_parts(d.target_bb.get(), module, bb_data.ty);
    write!(f, "{} ", bb.ty())?;
    fmt_operand_ref(f, bb, Some(slots))
}

fn fmt_cleanupret(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &CleanupReturnInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `cleanupret from <cleanuppad> unwind [to caller | label <bb>]`
    f.write_str("cleanupret from ")?;
    let module = inst.module();
    let cp_id = d.cleanup_pad.get();
    let cp_data = module.context().value_data(cp_id);
    let cp = Value::from_parts(cp_id, module, cp_data.ty);
    fmt_operand_ref(f, cp, Some(slots))?;
    f.write_str(" unwind ")?;
    match d.unwind_dest.get() {
        None => f.write_str("to caller"),
        Some(bb_id) => {
            let bb_data = module.context().value_data(bb_id);
            let bb = Value::from_parts(bb_id, module, bb_data.ty);
            write!(f, "{} ", bb.ty())?;
            fmt_operand_ref(f, bb, Some(slots))
        }
    }
}

fn fmt_catchswitch(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &CatchSwitchInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `catchswitch within <parent> [label <h1>, label <h2>, ...] unwind [to caller | label <bb>]`
    f.write_str("catchswitch within ")?;
    let module = inst.module();
    match d.parent_pad.get() {
        None => f.write_str("none")?,
        Some(id) => {
            let pd = module.context().value_data(id);
            let pv = Value::from_parts(id, module, pd.ty);
            fmt_operand_ref(f, pv, Some(slots))?;
        }
    }
    f.write_str(" [")?;
    let handlers = d.handlers.borrow();
    let mut first = true;
    for &h_id in handlers.iter() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let hd = module.context().value_data(h_id);
        let hv = Value::from_parts(h_id, module, hd.ty);
        write!(f, "{} ", hv.ty())?;
        fmt_operand_ref(f, hv, Some(slots))?;
    }
    f.write_str("] unwind ")?;
    match d.unwind_dest.get() {
        None => f.write_str("to caller"),
        Some(bb_id) => {
            let bb_data = module.context().value_data(bb_id);
            let bb = Value::from_parts(bb_id, module, bb_data.ty);
            write!(f, "{} ", bb.ty())?;
            fmt_operand_ref(f, bb, Some(slots))
        }
    }
}

fn fmt_invoke(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &InvokeInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `invoke [<cc>] <ret-ty> <callee>(<args>)\n          to label %normal unwind label %unwind`
    f.write_str("invoke")?;
    // Leading-space convention, and why — see `fmt_call`.
    if d.calling_conv != crate::CallingConv::C {
        write!(f, " {}", d.calling_conv)?;
    }
    let module = inst.module();
    let attrs = module.context().call_attributes(d.attrs.get());
    if attrs.return_attrs().get(AttrIndex::Return).is_some() {
        f.write_str(" ")?;
    }
    fmt_attribute_set(f, attrs.return_attrs(), AttrIndex::Return, false, module)?;
    // Only print addrspace(N) if necessary:
    maybe_print_call_addr_space(f, module, d.callee.get())?;
    f.write_str(" ")?;
    // LLVM prints the callee function type for varargs call sites so the
    // fixed parameter prefix is preserved; non-varargs call sites keep the
    // compact result-type spelling (same rule as `fmt_call`).
    if module
        .context()
        .type_data(d.fn_ty)
        .as_function()
        .is_some_and(|(_, _, is_var_arg)| is_var_arg)
    {
        write!(f, "{} ", Type::new(d.fn_ty, module))?;
    } else {
        write!(f, "{} ", inst.ty())?;
    }
    let callee_data = module.context().value_data(d.callee.get());
    match &callee_data.kind {
        ValueKindData::InlineAsm(data) => fmt_inline_asm(f, data)?,
        _ => {
            let callee = Value::from_parts(d.callee.get(), module, callee_data.ty);
            fmt_operand_ref(f, callee, Some(slots))?;
        }
    }
    f.write_str("(")?;
    let mut first = true;
    for (idx, arg_cell) in d.args.iter().enumerate() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let aid = arg_cell.get();
        let ad = module.context().value_data(aid);
        let av = Value::from_parts(aid, module, ad.ty);
        write!(f, "{} ", av.ty())?;
        if let Some(arg_attr) = attrs.arg_attrs().get(idx) {
            fmt_attribute_set(f, arg_attr, AttrIndex::Param(0), false, module)?;
            if arg_attr.get(AttrIndex::Param(0)).is_some() {
                f.write_str(" ")?;
            }
        }
        fmt_operand_ref(f, av, Some(slots))?;
    }
    f.write_str(")")?;
    fmt_call_attributes(f, attrs, inst, slots)?;
    fmt_operand_bundles(f, &d.operand_bundles, module.core_ref(), slots)?;
    f.write_str("\n          to ")?;
    let nd = module.context().value_data(d.normal_dest.get());
    let nbb = Value::from_parts(d.normal_dest.get(), module, nd.ty);
    write!(f, "{} ", nbb.ty())?;
    fmt_operand_ref(f, nbb, Some(slots))?;
    f.write_str(" unwind ")?;
    let ud = module.context().value_data(d.unwind_dest.get());
    let ubb = Value::from_parts(d.unwind_dest.get(), module, ud.ty);
    write!(f, "{} ", ubb.ty())?;
    fmt_operand_ref(f, ubb, Some(slots))
}

fn fmt_callbr(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &CallBrInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `callbr [<cc>] <ret-ty> <callee>(<args>)\n          to label %default [label %indirect1, ...]`
    f.write_str("callbr ")?;
    if d.calling_conv != crate::CallingConv::C {
        write!(f, "{} ", d.calling_conv)?;
    }
    let module = inst.module();
    let attrs = module.context().call_attributes(d.attrs.get());
    fmt_attribute_set(f, attrs.return_attrs(), AttrIndex::Return, false, module)?;
    if attrs.return_attrs().get(AttrIndex::Return).is_some() {
        f.write_str(" ")?;
    }
    // LLVM prints the callee function type for varargs call sites so the
    // fixed parameter prefix is preserved; non-varargs call sites keep the
    // compact result-type spelling (same rule as `fmt_call`).
    if module
        .context()
        .type_data(d.fn_ty)
        .as_function()
        .is_some_and(|(_, _, is_var_arg)| is_var_arg)
    {
        write!(f, "{} ", Type::new(d.fn_ty, module))?;
    } else {
        write!(f, "{} ", inst.ty())?;
    }
    let callee_data = module.context().value_data(d.callee.get());
    match &callee_data.kind {
        ValueKindData::InlineAsm(data) => fmt_inline_asm(f, data)?,
        _ => {
            let callee = Value::from_parts(d.callee.get(), module, callee_data.ty);
            fmt_operand_ref(f, callee, Some(slots))?;
        }
    }
    f.write_str("(")?;
    let mut first = true;
    for (idx, arg_cell) in d.args.iter().enumerate() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let aid = arg_cell.get();
        let ad = module.context().value_data(aid);
        let av = Value::from_parts(aid, module, ad.ty);
        write!(f, "{} ", av.ty())?;
        if let Some(arg_attr) = attrs.arg_attrs().get(idx) {
            fmt_attribute_set(f, arg_attr, AttrIndex::Param(0), false, module)?;
            if arg_attr.get(AttrIndex::Param(0)).is_some() {
                f.write_str(" ")?;
            }
        }
        fmt_operand_ref(f, av, Some(slots))?;
    }
    f.write_str(")")?;
    fmt_call_attributes(f, attrs, inst, slots)?;
    fmt_operand_bundles(f, &d.operand_bundles, module.core_ref(), slots)?;
    f.write_str("\n          to ")?;
    let dd = module.context().value_data(d.default_dest.get());
    let dbb = Value::from_parts(d.default_dest.get(), module, dd.ty);
    write!(f, "{} ", dbb.ty())?;
    fmt_operand_ref(f, dbb, Some(slots))?;
    f.write_str(" [")?;
    let mut first = true;
    for ic in d.indirect_dests.iter() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let ind_id = ic.get();
        let ind_data = module.context().value_data(ind_id);
        let ibb = Value::from_parts(ind_id, module, ind_data.ty);
        write!(f, "{} ", ibb.ty())?;
        fmt_operand_ref(f, ibb, Some(slots))?;
    }
    f.write_str("]")
}

fn fmt_phi(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    p: &PhiData,
    slots: &SlotTracker,
) -> fmt::Result {
    f.write_str("phi")?;
    if !p.fmf.get().is_empty() {
        write!(f, " {}", p.fmf.get())?;
    }
    write!(f, " {} ", inst.ty())?;
    let module = inst.module();
    let mut first = true;
    for (vid_cell, bid) in p.incoming.borrow().iter() {
        let vid = vid_cell.get();
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        let v_data = module.context().value_data(vid);
        let v = Value::from_parts(vid, module, v_data.ty);
        f.write_str("[ ")?;
        fmt_operand_ref(f, v, Some(slots))?;
        f.write_str(", ")?;
        let b_data = module.context().value_data(*bid);
        let b = Value::from_parts(*bid, module, b_data.ty);
        fmt_operand_ref(f, b, Some(slots))?;
        f.write_str(" ]")?;
    }
    Ok(())
}

fn fmt_switch(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &SwitchInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // Mirrors the `SwitchInst` arm of `printInstruction`
    // (`lib/IR/AsmWriter.cpp`):
    //   `switch <cond-ty> <cond>, label <default> [\n    <case-ty> <val>, label <bb> ...\n  ]`
    f.write_str("switch ")?;
    let module = inst.module();
    let cond_id = d.cond.get();
    let cond_data = module.context().value_data(cond_id);
    let cond = Value::from_parts(cond_id, module, cond_data.ty);
    write!(f, "{} ", cond.ty())?;
    fmt_operand_ref(f, cond, Some(slots))?;
    f.write_str(", ")?;
    let default_id = d.default_bb.get();
    let default_data = module.context().value_data(default_id);
    let default = Value::from_parts(default_id, module, default_data.ty);
    write!(f, "{} ", default.ty())?;
    fmt_operand_ref(f, default, Some(slots))?;
    f.write_str(" [")?;
    for (case_v, case_bb) in d.cases.borrow().iter() {
        f.write_str("\n    ")?;
        let v_id = case_v.get();
        let v_data = module.context().value_data(v_id);
        let v = Value::from_parts(v_id, module, v_data.ty);
        write!(f, "{} ", v.ty())?;
        fmt_operand_ref(f, v, Some(slots))?;
        f.write_str(", ")?;
        let bb_data = module.context().value_data(*case_bb);
        let bb_v = Value::from_parts(*case_bb, module, bb_data.ty);
        write!(f, "{} ", bb_v.ty())?;
        fmt_operand_ref(f, bb_v, Some(slots))?;
    }
    f.write_str("\n  ]")
}

fn fmt_indirectbr(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    d: &IndirectBrInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    // `indirectbr <addr-ty> <addr>, [label <bb1>, label <bb2>, ...]`
    f.write_str("indirectbr ")?;
    let module = inst.module();
    let addr_id = d.addr.get();
    let addr_data = module.context().value_data(addr_id);
    let addr = Value::from_parts(addr_id, module, addr_data.ty);
    write!(f, "{} ", addr.ty())?;
    fmt_operand_ref(f, addr, Some(slots))?;
    f.write_str(", [")?;
    let dests = d.destinations.borrow();
    for (i, &bb_id) in dests.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        let bb_data = module.context().value_data(bb_id);
        let bb_v = Value::from_parts(bb_id, module, bb_data.ty);
        write!(f, "{} ", bb_v.ty())?;
        fmt_operand_ref(f, bb_v, Some(slots))?;
    }
    f.write_str("]")
}

fn fmt_br(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    b: &BranchInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    let module = inst.module();
    match &*b.kind.borrow() {
        BranchKind::Unconditional(target) => {
            let data = module.context().value_data(*target);
            let v = Value::from_parts(*target, module, data.ty);
            f.write_str("br label ")?;
            fmt_operand_ref(f, v, Some(slots))
        }
        BranchKind::Conditional {
            cond,
            then_bb,
            else_bb,
        } => {
            let cid = cond.get();
            let c_data = module.context().value_data(cid);
            let cv = Value::from_parts(cid, module, c_data.ty);
            f.write_str("br ")?;
            write_operand(f, cv, Some(slots))?;
            f.write_str(", label ")?;
            let t_data = module.context().value_data(*then_bb);
            let t = Value::from_parts(*then_bb, module, t_data.ty);
            fmt_operand_ref(f, t, Some(slots))?;
            f.write_str(", label ")?;
            let e_data = module.context().value_data(*else_bb);
            let e = Value::from_parts(*else_bb, module, e_data.ty);
            fmt_operand_ref(f, e, Some(slots))
        }
    }
}

// --------------------------------------------------------------------------
// Attribute printing helpers
// --------------------------------------------------------------------------

/// Render every attribute in `set` as a space-separated list, in
/// insertion order. Returns `Ok(true)` if at least one attribute was
/// printed (so callers can decide whether to add a separator before
/// the next token), `Ok(false)` if the set was empty.
fn fmt_call_attributes(
    f: &mut fmt::Formatter<'_>,
    attributes: &CallAttributeData,
    instruction: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    slots: &SlotTracker,
) -> fmt::Result {
    if let Some(groups) = &slots.attribute_groups {
        let site = instruction.to_erased().slot_trusting_same_module();
        if let Some(number) = groups.sites.get(&site) {
            write!(f, " #{number}")?;
        }
    } else {
        fmt_attribute_set(
            f,
            attributes.function_attrs(),
            AttrIndex::Function,
            true,
            instruction.module(),
        )?;
        for group in attributes.function_attr_groups_slice() {
            write!(f, " #{group}")?;
        }
    }
    Ok(())
}

fn fmt_attribute_set<'ctx, B: ModuleBrand + 'ctx>(
    f: &mut fmt::Formatter<'_>,
    storage: &AttributeStorage,
    index: AttrIndex,
    leading_space: bool,
    module: ModuleView<'ctx, B>,
) -> fmt::Result {
    let Some(stored) = storage.get(index) else {
        return Ok(());
    };
    let mut first = !leading_space;
    for attr in stored {
        if first {
            first = false;
        } else {
            f.write_str(" ")?;
        }
        fmt_attribute_stored(f, attr, module)?;
    }
    Ok(())
}

/// Whether an attribute is being printed inside `attributes #N = { … }`.
/// Mirrors `Attribute::getAsString`'s `InAttrGrp` parameter, which changes the
/// spelling of exactly four kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttrPrintContext {
    /// Anywhere an attribute is written inline: `align 8`, `alignstack(8)`.
    Inline,
    /// The body of an attribute group: `align=8`, `alignstack=8`. No spaces
    /// around the `=`.
    AttributeGroup,
}

fn fmt_attribute_stored<'ctx, B: ModuleBrand + 'ctx>(
    f: &mut fmt::Formatter<'_>,
    attr: &AttributeStored,
    module: ModuleView<'ctx, B>,
) -> fmt::Result {
    fmt_attribute_stored_in(f, attr, module, AttrPrintContext::Inline)
}

fn fmt_attribute_stored_in<'ctx, B: ModuleBrand + 'ctx>(
    f: &mut fmt::Formatter<'_>,
    attr: &AttributeStored,
    module: ModuleView<'ctx, B>,
    context: AttrPrintContext,
) -> fmt::Result {
    let in_group = context == AttrPrintContext::AttributeGroup;
    match attr {
        AttributeStored::Enum(k) => f.write_str(k.name()),
        AttributeStored::Int(AttrKind::Alignment, v) if in_group => write!(f, "align={v}"),
        AttributeStored::Int(AttrKind::Alignment, v) => write!(f, "align {v}"),
        AttributeStored::Int(AttrKind::UwTable, 2) => f.write_str("uwtable"),
        AttributeStored::Int(AttrKind::UwTable, 1) => f.write_str("uwtable(sync)"),
        // `AttrWithBytesToString` covers exactly these three.
        AttributeStored::Int(
            k @ (AttrKind::StackAlignment
            | AttrKind::Dereferenceable
            | AttrKind::DereferenceableOrNull),
            v,
        ) if in_group => write!(f, "{}={v}", k.name()),
        AttributeStored::Int(k, v) => write!(f, "{}({v})", k.name()),
        AttributeStored::Type(k, ty) => write!(f, "{}({})", k.name(), Type::new(ty.slot, module)),
        AttributeStored::Range { ty, bounds } => write!(
            f,
            "range({} {}, {})",
            Type::new(ty.slot, module),
            bounds.0.to_string_radix(10, Signedness::Signed),
            bounds.1.to_string_radix(10, Signedness::Signed)
        ),
        AttributeStored::Memory(effects) => write!(f, "{effects}"),
        AttributeStored::NoFpClass(_)
        | AttributeStored::AllocSize { .. }
        | AttributeStored::VScaleRange { .. }
        | AttributeStored::AllocKind(_)
        | AttributeStored::Captures(_)
        | AttributeStored::Initializes(_) => write!(f, "{attr}"),
        AttributeStored::String { key, value } if value.is_empty() => write!(f, "\"{key}\""),
        AttributeStored::String { key, value } => write!(f, "\"{key}\"=\"{value}\""),
    }
}

// --------------------------------------------------------------------------
// BasicBlock + Function + Module printing
// --------------------------------------------------------------------------

fn fmt_debug_metadata_operand(
    f: &mut fmt::Formatter<'_>,
    operand: DebugMetadataOperand<StoredBrand>,
    module: &ModuleCore,
    store: &MetadataStore,
    md_slots: &[Option<usize>],
    slots: &SlotTracker,
) -> fmt::Result {
    match operand {
        DebugMetadataOperand::Metadata(md) => fmt_metadata_operand(
            f,
            md.slot_trusting_same_module(),
            module,
            store,
            md_slots,
            Some(slots),
        ),
        DebugMetadataOperand::Value(id) => {
            let slot = id.slot_trusting_same_module();
            let data = module.context().value_data(slot);
            write_operand(
                f,
                Value::<DynBrand, ReadOnly>::from_parts(slot, module, data.ty),
                Some(slots),
            )
        }
    }
}

fn fmt_debug_record(
    f: &mut fmt::Formatter<'_>,
    record: &DebugRecord<StoredBrand>,
    module: &ModuleCore,
    store: &MetadataStore,
    md_slots: &[Option<usize>],
    slots: &SlotTracker,
) -> fmt::Result {
    f.write_str("  ")?;
    match record {
        DebugRecord::Variable(record) => {
            write!(f, "#dbg_{}(", record.kind().name())?;
            fmt_debug_metadata_operand(f, record.location(), module, store, md_slots, slots)?;
            f.write_str(", ")?;
            fmt_metadata_operand(
                f,
                record.variable().slot_trusting_same_module(),
                module,
                store,
                md_slots,
                Some(slots),
            )?;
            f.write_str(", ")?;
            fmt_metadata_operand(
                f,
                record.expression().slot_trusting_same_module(),
                module,
                store,
                md_slots,
                Some(slots),
            )?;
            f.write_str(", ")?;
            if let Some(assign_id) = record.assign_id() {
                fmt_metadata_operand(
                    f,
                    assign_id.slot_trusting_same_module(),
                    module,
                    store,
                    md_slots,
                    Some(slots),
                )?;
                f.write_str(", ")?;
            }
            if let Some(address_location) = record.address_location() {
                fmt_debug_metadata_operand(f, address_location, module, store, md_slots, slots)?;
                f.write_str(", ")?;
            }
            if let Some(address_expression) = record.address_expression() {
                fmt_metadata_operand(
                    f,
                    address_expression.slot_trusting_same_module(),
                    module,
                    store,
                    md_slots,
                    Some(slots),
                )?;
                f.write_str(", ")?;
            }
            fmt_metadata_operand(
                f,
                record.debug_loc().slot_trusting_same_module(),
                module,
                store,
                md_slots,
                Some(slots),
            )?;
            f.write_str(")")
        }
        DebugRecord::Label { label, debug_loc } => {
            f.write_str("#dbg_label(")?;
            fmt_metadata_operand(
                f,
                label.slot_trusting_same_module(),
                module,
                store,
                md_slots,
                Some(slots),
            )?;
            f.write_str(", ")?;
            fmt_metadata_operand(
                f,
                debug_loc.slot_trusting_same_module(),
                module,
                store,
                md_slots,
                Some(slots),
            )?;
            f.write_str(")")
        }
    }
}

/// The column `AssemblyWriter::printBasicBlock` pads its predecessors comment
/// to — `Out.PadToColumn(50)`.
const PREDECESSOR_COMMENT_COLUMN: usize = 50;

/// `formatted_raw_ostream::PadToColumn(NewCol)`
/// (`lib/Support/FormattedStream.cpp`), whose body is
/// `indent(std::max(int(NewCol - getColumn()), 1))` — so it writes at least
/// one space and never fewer, including when the column is already at or past
/// `NewCol`.
///
/// llvmkit's writer is a [`fmt::Formatter`] and keeps no column state, so the
/// caller passes the column it has just produced. That is exact rather than an
/// approximation: everything emitted since the last `'\n'` was written by
/// [`fmt_basic_block`] itself, and `printLLVMName` escapes every byte it emits
/// into `0x20..=0x7e` — the range where `formatted_raw_ostream::UpdatePosition`
/// counts one display column per byte.
fn pad_to_column(f: &mut fmt::Formatter<'_>, new_column: usize, column: usize) -> fmt::Result {
    for _ in 0..new_column.saturating_sub(column).max(1) {
        f.write_str(" ")?;
    }
    Ok(())
}

/// `AssemblyWriter::printBasicBlock`.
///
/// `is_entry_block` is upstream's `bool IsEntryBlock = BB->getParent() &&
/// BB->isEntryBlock();` — false for a parentless block, which is why a
/// detached block printed on its own still carries a predecessors comment
/// where an entry block inside a function does not.
pub(super) fn fmt_basic_block<S: BlockTerminationState>(
    f: &mut fmt::Formatter<'_>,
    bb: BasicBlock<'_, Dyn, S, impl ModuleBrand, BlockParamsDyn, impl Capability>,
    slots: &SlotTracker,
    is_entry_block: bool,
) -> fmt::Result {
    bb.module()
        .core_ref()
        .with_assembly_observation(|| fmt_basic_block_annotated(f, bb, slots, is_entry_block, &()))
}

/// The assembly annotation hooks used by the MemorySSA printer.
pub(super) trait AssemblyAnnotations<B: ModuleBrand> {
    fn block(
        &self,
        output: &mut fmt::Formatter<'_>,
        block: BlockId<Dyn, B>,
        slots: &SlotTracker,
    ) -> fmt::Result;
    fn instruction(&self, output: &mut fmt::Formatter<'_>, instruction: ValueId<B>) -> fmt::Result;
}

impl<B: ModuleBrand> AssemblyAnnotations<B> for () {
    fn block(
        &self,
        _: &mut fmt::Formatter<'_>,
        _: BlockId<Dyn, B>,
        _: &SlotTracker,
    ) -> fmt::Result {
        Ok(())
    }

    fn instruction(&self, _: &mut fmt::Formatter<'_>, _: ValueId<B>) -> fmt::Result {
        Ok(())
    }
}

fn fmt_basic_block_annotated<S: BlockTerminationState, B: ModuleBrand>(
    f: &mut fmt::Formatter<'_>,
    bb: BasicBlock<'_, Dyn, S, B, BlockParamsDyn, impl Capability>,
    slots: &SlotTracker,
    is_entry_block: bool,
    annotations: &impl AssemblyAnnotations<B>,
) -> fmt::Result {
    // `if (BB->hasName()) { Out << "\n"; printLLVMName(Out, BB->getName(),
    //  LabelPrefix); Out << ':'; } else if (!IsEntryBlock) { Out << "\n";
    //  int Slot = Machine.getLocalSlot(BB); if (Slot != -1) Out << Slot << ":";
    //  else Out << "<badref>:"; }`
    //
    // The label text is rendered into a buffer first because `PadToColumn`
    // below needs the column it leaves behind, and a `fmt::Formatter` cannot
    // be asked for one.
    let name = bb.name();
    let mut label = String::new();
    if let Some(name) = &name {
        fmt_llvm_name_without_prefix(&mut label, name)?;
        label.push(':');
    } else if !is_entry_block {
        match slots.block(bb.to_erased().slot_trusting_same_module()) {
            Some(slot) => write!(label, "{slot}:")?,
            None => {
                label.push_str(BAD_REF);
                label.push(':');
            }
        }
    }
    if name.is_some() || !is_entry_block {
        f.write_str("\n")?;
        f.write_str(&label)?;
    }

    // `if (!IsEntryBlock) { Out.PadToColumn(50); Out << ";"; … }`
    if !is_entry_block {
        pad_to_column(f, PREDECESSOR_COMMENT_COLUMN, label.len())?;
        f.write_str(";")?;
        let erased = bb.to_erased();
        let predecessors = super::cfg::block_predecessors(erased);
        if predecessors.is_empty() {
            // `Out << " No predecessors!";`
            f.write_str(" No predecessors!")?;
        } else {
            // `Out << " preds = ";` then a `ListSeparator` — whose default
            // separator is `", "` — and `writeOperand(Pred,
            // /*PrintType=*/false)` for each predecessor.
            f.write_str(" preds = ")?;
            for (index, predecessor) in predecessors.into_iter().enumerate() {
                if index > 0 {
                    f.write_str(", ")?;
                }
                // Every basic block carries the module's label type, so the
                // erased block's own type slot is the predecessor's too.
                let predecessor_value = Value::from_parts(
                    predecessor,
                    erased.module,
                    erased.ty().slot_trusting_same_module(),
                );
                fmt_operand_ref(f, predecessor_value, Some(slots))?;
            }
        }
    }

    // `Out << "\n";` — shared by every branch above.
    f.write_str("\n")?;
    annotations.block(f, bb.id(), slots)?;
    let module_view = bb.module();
    let metadata_slots = std::cell::OnceCell::new();
    for inst in bb.stored_instructions() {
        let records = inst.debug_records_stored();
        if !records.is_empty() {
            let store = module_view.metadata_store();
            let numbers = metadata_slots.get_or_init(|| metadata_slot_map(store.nodes()));
            for record in records.iter() {
                fmt_debug_record(f, record, module_view.core_ref(), &store, numbers, slots)?;
                f.write_str("\n")?;
            }
        }
        annotations.instruction(f, inst.to_erased().id())?;
        write_instruction(f, &inst, slots)?;
        f.write_str("\n")?;
    }
    Ok(())
}

pub(super) fn fmt_function<B: ModuleBrand, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    func: FunctionValue<'_, Dyn, B, C>,
) -> fmt::Result {
    fmt_annotated_function(f, func, &())
}

pub(super) fn fmt_annotated_function<B: ModuleBrand>(
    output: &mut fmt::Formatter<'_>,
    function: FunctionValue<'_, Dyn, B, impl Capability>,
    annotations: &impl AssemblyAnnotations<B>,
) -> fmt::Result {
    let groups = AttributeGroupSlots::new(
        function.module().core_ref(),
        AttributeGroupScope::Function(function.as_erased().slot_trusting_same_module()),
    );
    function.module().core_ref().with_assembly_observation(|| {
        fmt_function_with_use_lists(output, function, None, Rc::new(groups), annotations)
    })
}

/// `AssemblyWriter::printFunction`. `use_lists` carries the directives
/// `predictUseListOrder` filed under this function, present only when the
/// caller asked to preserve use-list order.
fn fmt_function_with_use_lists<B: ModuleBrand, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    func: FunctionValue<'_, Dyn, B, C>,
    use_lists: Option<&Vec<UseListOrderDirective>>,
    attribute_groups: Rc<AttributeGroupSlots>,
    annotations: &impl AssemblyAnnotations<B>,
) -> fmt::Result {
    let mut slots = SlotTracker::for_function(func);
    let function_slot = func.as_erased().slot_trusting_same_module();
    slots.attribute_groups = Some(Rc::clone(&attribute_groups));
    let function_group = attribute_groups.sites.get(&function_slot);
    if let Some(&number) = function_group {
        let set = &attribute_groups.groups[number];
        let mut attributes = set
            .iter()
            .filter(|attribute| !matches!(attribute, AttributeStored::String { .. }))
            .peekable();
        if attributes.peek().is_some() {
            f.write_str("; Function Attrs:")?;
            for attribute in attributes {
                f.write_str(" ")?;
                fmt_attribute_stored(f, attribute, func.module())?;
            }
            f.write_str("\n")?;
        }
    }
    let sig = func.signature();
    let linkage = func.linkage();
    let attrs = func.data().attributes();
    let header = if func.stored_basic_blocks().count() == 0 {
        "declare"
    } else {
        "define"
    };
    write!(f, "{header}")?;
    // `printFunction` emits a *declaration*'s metadata attachments directly
    // after the `declare` keyword — `declare !dbg !0 void @f()` — which is
    // also the position `LLParser::parseDeclare` reads them from.
    if header == "declare" {
        fmt_metadata_attachments(
            f,
            &func.metadata_stored(),
            func.module().core_ref(),
            // `printFunction` runs `Machine.incorporateFunction(F)` *before*
            // it prints either attachment position, so a function-local value
            // reached through an attachment is numbered here too.
            Some(&slots),
            " ",
        )?;
    }
    // Print non-default linkage between header and return type.
    let linkage_str = linkage.keyword();
    if !linkage_str.is_empty() {
        write!(f, " {linkage_str}")?;
    }
    // `printFunction` order: DSO location, then visibility, then DLL storage
    // class. This is the same order `LLParser::parseOptionalLinkage` reads,
    // and the pair has to agree for LLVM's own output to round-trip here.
    if let Some(s) = dso_location_keyword(func.is_dso_local(), func.is_implicit_dso_local()) {
        write!(f, " {s}")?;
    }
    if let Some(s) = func.visibility().keyword() {
        write!(f, " {s}")?;
    }
    if let Some(s) = func.dll_storage_class().keyword() {
        write!(f, " {s}")?;
    }
    if func.calling_conv() != crate::CallingConv::C {
        write!(f, " {}", func.calling_conv())?;
    }
    // Return-attribute slot: prints between `define` (or `declare`)
    // and the return type. Mirrors `define noundef i32 @main()`.
    f.write_str(" ")?;
    fmt_attribute_set(f, &attrs, AttrIndex::Return, false, func.module())?;
    if attrs.get(AttrIndex::Return).is_some() {
        f.write_str(" ")?;
    }
    write!(f, "{} ", sig.return_type())?;
    fmt_global_value_ref(f, func.as_erased())?;
    f.write_str("(")?;
    let mut first = true;
    for arg in func.params() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        write!(f, "{}", arg.ty())?;
        // Per-parameter attribute slot.
        if attrs.get(AttrIndex::Param(arg.slot())).is_some() {
            f.write_str(" ")?;
            fmt_attribute_set(
                f,
                &attrs,
                AttrIndex::Param(arg.slot()),
                false,
                func.module(),
            )?;
        }
        f.write_str(" ")?;
        match arg.name() {
            Some(n) => fmt_llvm_name(f, "%", &n)?,
            None => match slots.local(arg.slot_trusting_same_module()) {
                Some(slot) => write!(f, "%{slot}")?,
                None => f.write_str("%<unnumbered>")?,
            },
        }
    }
    if sig.is_var_arg() {
        if !first {
            f.write_str(", ")?;
        }
        f.write_str("...")?;
    }
    f.write_str(")")?;
    if let Some(kw) = func.unnamed_addr().keyword() {
        write!(f, " {kw}")?;
    }
    // Mirrors `AssemblyWriter::printFunction`'s `ForcePrintAddressSpace`: the
    // function's address space is printed when it is non-zero, *and* whenever
    // the module's program address space is non-zero, so that a file carrying
    // `target datalayout = "P2"` still re-parses to the same IR. Without the
    // second half a `define ptr addrspace(0) @f() addrspace(0)` under `P2`
    // prints without its `addrspace(0)` and re-parses into the program address
    // space instead. llvmkit has no `!Mod` case: a function always has one.
    let force_address_space = func.module().data_layout().program_addr_space() != 0;
    print_address_space(f, func.address_space(), " ", "", force_address_space)?;
    if let Some(number) = function_group {
        write!(f, " #{number}")?;
    }
    if let Some(section) = func.section() {
        f.write_str(" section \"")?;
        print_escaped_string(f, section.as_bytes())?;
        f.write_str("\"")?;
    }
    if let Some(partition) = func.partition() {
        f.write_str(" partition \"")?;
        print_escaped_string(f, partition.as_bytes())?;
        f.write_str("\"")?;
    }
    if let Some(c) = func.comdat() {
        f.write_str(" comdat")?;
        // `maybePrintComdat`: `if (GO.getName() == C->getName()) return;`,
        // where an unnamed object's `getName()` is `""`.
        if c.name() != func.name().unwrap_or_default() {
            f.write_str("(")?;
            fmt_llvm_name(f, "$", c.name())?;
            f.write_str(")")?;
        }
    }
    let alignment = attribute_groups
        .function_alignments
        .get(&function_slot)
        .copied()
        .or_else(|| func.align().align().map(|alignment| alignment.value()));
    if let Some(alignment) = alignment {
        write!(f, " align {alignment}")?;
    }
    if let Some(gc) = func.gc() {
        f.write_str(" gc \"")?;
        print_escaped_string(f, gc.as_bytes())?;
        f.write_str("\"")?;
    }
    if let Some(prefix) = func.stored_prefix_data() {
        f.write_str(" prefix ")?;
        write_operand(f, prefix.as_erased(), None)?;
    }
    if let Some(prologue) = func.stored_prologue_data() {
        f.write_str(" prologue ")?;
        write_operand(f, prologue.as_erased(), None)?;
    }
    if let Some(personality) = func.stored_personality_fn() {
        f.write_str(" personality ")?;
        write_operand(f, personality.as_erased(), None)?;
    }
    // A *definition*'s metadata attachments sit here, after the header and
    // before the `{`. A declaration's were already emitted right after the
    // `declare` keyword. Both use a space separator, unlike the
    // comma-separated attachments on globals and instructions
    // (`AssemblyWriter::printFunction`).
    if header != "declare" {
        fmt_metadata_attachments(
            f,
            &func.metadata_stored(),
            func.module().core_ref(),
            // `printFunction` runs `Machine.incorporateFunction(F)` *before*
            // it prints either attachment position, so a function-local value
            // reached through an attachment is numbered here too.
            Some(&slots),
            " ",
        )?;
    }
    if header == "declare" {
        return f.write_str("\n");
    }
    // `printFunction` writes `Out << " {"` and lets `printBasicBlock` own the
    // newline: that is how a *named* entry block still yields `{\nentry:\n`
    // while an unnamed one yields `{\n` and no label line at all.
    f.write_str(" {")?;
    let mut is_entry_block = true;
    for bb in func.stored_basic_blocks() {
        fmt_basic_block_annotated(f, bb, &slots, is_entry_block, annotations)?;
        is_entry_block = false;
    }
    fmt_use_lists(f, func.module().core_ref(), use_lists, Some(&slots))?;
    f.write_str("}\n")
}

/// Print a struct body inline: `{ <elem>, ... }` (or `<{ ... }>` when
/// packed). Mirrors the literal-struct arm of `Type`'s `Display`
/// (`type.rs`), recursing into elements via `Type::new` — which renders a
/// *named* element as `%Name` and any other type structurally.
fn fmt_struct_body(f: &mut fmt::Formatter<'_>, body: &StructBody, m: &ModuleCore) -> fmt::Result {
    if body.packed {
        f.write_str("<{ ")?;
    } else {
        f.write_str("{ ")?;
    }
    let mut first = true;
    for e in body.elements.iter() {
        if !first {
            f.write_str(", ")?;
        }
        first = false;
        write!(f, "{}", Type::<DynBrand, ReadOnly>::new(*e, m))?;
    }
    if body.packed {
        f.write_str(" }>")
    } else {
        f.write_str(" }")
    }
}

pub(super) fn fmt_module(f: &mut fmt::Formatter<'_>, m: &ModuleCore) -> fmt::Result {
    fmt_module_with_options(f, m, false)
}

/// `AssemblyWriter::printModule`. `preserve_use_list_order` is upstream's
/// `ShouldPreserveUseListOrder` — false for `Module::print`'s default and for
/// `llvm-dis`, true for `llvm-as` and `opt -S -preserve-ll-uselistorder`.
pub(super) fn fmt_module_with_options(
    f: &mut fmt::Formatter<'_>,
    m: &ModuleCore,
    preserve_use_list_order: bool,
) -> fmt::Result {
    m.with_assembly_observation(|| write_module_with_options(f, m, preserve_use_list_order))
}

fn write_module_with_options(
    f: &mut fmt::Formatter<'_>,
    m: &ModuleCore,
    preserve_use_list_order: bool,
) -> fmt::Result {
    let use_lists = preserve_use_list_order.then(|| predict_use_list_order(m));
    let attribute_groups = Rc::new(AttributeGroupSlots::new(m, AttributeGroupScope::Module));
    // `if (!M->getModuleIdentifier().empty() &&
    //      M->getModuleIdentifier().find('\n') == std::string::npos)`, whose
    // own comment explains the second half: "Don't print the ID if it will
    // start a new line (which would require a comment char before it)."
    if !m.name().is_empty() && !m.name().contains('\n') {
        writeln!(f, "; ModuleID = '{}'", m.name())?;
    }
    if let Some(source_filename) = m.source_filename() {
        f.write_str("source_filename = \"")?;
        print_escaped_string(f, source_filename.as_bytes())?;
        f.write_str("\"\n")?;
    }

    // `target datalayout = "..."`. Mirrors
    // `AssemblyWriter::printModule`'s `M->getDataLayout()` arm. Only
    // emitted when the directive is non-empty (matches upstream's
    // `if (!DL.empty())` guard).
    {
        let layout = m.data_layout_shared();
        if !layout.is_default() {
            writeln!(f, "target datalayout = \"{layout}\"")?;
        }
    }

    // `target triple = "..."`.
    if let Some(triple) = m.target_triple() {
        writeln!(f, "target triple = \"{triple}\"")?;
    }

    // Module-level inline assembly: one `module asm "<line>"` per
    // newline-split entry. Mirrors the `do { ... } while (!Asm.empty())`
    // loop in `printModule`, which is preceded by an unconditional
    // `Out << '\n'` inside the same `if (!M->getModuleInlineAsm().empty())`.
    {
        let asm = m.module_asm();
        if !asm.is_empty() {
            f.write_str("\n")?;
            // `StringRef::split('\n')` yields (everything, "") when there is
            // no separator left, and the loop is a `do`/`while (!Asm.empty())`
            // — so an interior empty line prints as `module asm ""` while a
            // single trailing newline does not add a line.
            let mut rest = asm.as_str();
            loop {
                let (front, remainder) = match rest.split_once('\n') {
                    Some(split) => split,
                    None => (rest, ""),
                };
                f.write_str("module asm \"")?;
                print_escaped_string(f, front.as_bytes())?;
                f.write_str("\"\n")?;
                if remainder.is_empty() {
                    break;
                }
                rest = remainder;
            }
        }
    }

    // Comdats. Mirrors `AssemblyWriter::printModule`'s comdat loop:
    //
    //     if (!Comdats.empty()) Out << '\n';
    //     for (const Comdat *C : Comdats) {
    //       printComdat(C);
    //       if (C != Comdats.back()) Out << '\n';
    //     }
    //
    // `Comdat::print` already ends in `'\n'`, so the trailing guard puts a
    // *blank* line between consecutive comdats and none after the last.
    //
    // Which comdats reach the loop is the `AssemblyWriter` *constructor*:
    //
    //     if (!TheModule) return;
    //     for (const GlobalObject &GO : TheModule->global_objects())
    //       if (const Comdat *C = GO.getComdat())
    //         Comdats.insert(C);
    //
    // `Comdats` is a `SetVector`, so each comdat appears once at its first
    // use, and `Module::global_objects()` is
    // `concat<GlobalObject>(functions(), globals())` — functions first. A
    // comdat no global object references is never printed at all, which is
    // why an `llvm-as | llvm-dis` round trip loses one. An alias and an ifunc
    // are `GlobalValue`s but not `GlobalObject`s, so neither is walked.
    let mut comdats: Vec<ComdatRef<'_, DynBrand, ReadOnly>> = Vec::new();
    for c in m
        .iter_functions::<DynBrand>()
        .filter_map(FunctionValue::comdat)
        .chain(
            m.iter_globals::<DynBrand>()
                .filter_map(GlobalVariable::comdat),
        )
    {
        if !comdats.iter().any(|seen| seen.id == c.id) {
            comdats.push(c);
        }
    }
    if !comdats.is_empty() {
        f.write_str("\n")?;
        for (position, c) in comdats.iter().enumerate() {
            fmt_comdat(f, *c)?;
            if position + 1 != comdats.len() {
                f.write_str("\n")?;
            }
        }
    }

    // Named-struct type identities. Mirrors the `printTypeIdentities`
    // call in `AssemblyWriter::printModule`, emitted between comdats and
    // globals: a leading blank line if any exist, then one
    // `%Name = type {...}` (or `%Name = type opaque`) line per struct in
    // declaration order.
    let struct_ids = m.iter_named_struct_ids();
    let has_named_structs = !struct_ids.is_empty();
    if has_named_structs {
        f.write_str("\n")?;
        for id in struct_ids {
            let data = m.context().type_data(id);
            let s = data
                .as_struct()
                .expect("iter_named_struct_ids yields only struct ids");
            // Identified structs print their identity block here; an
            // anonymous one is numbered rather than named, exactly as
            // `AsmWriter::printTypeIdentities` does.
            match s.identity.name(m.context()) {
                Some(name) => fmt_llvm_name(f, "%", name)?,
                None => match m.context().anonymous_identified_struct_number(id) {
                    Some(number) => write!(f, "%{number}")?,
                    None => f.write_str("%<unnumbered>")?,
                },
            }
            f.write_str(" = type ")?;
            match s.body.borrow().as_ref() {
                Some(body) => fmt_struct_body(f, body, m)?,
                None => f.write_str("opaque")?,
            }
            f.write_str("\n")?;
        }
    }

    // Globals. Mirrors the `for (const GlobalVariable &GV :
    // M->globals())` loop in `printModule`.
    if !m.global_empty() {
        f.write_str("\n")?;
        for g in m.iter_globals::<DynBrand>() {
            write_global(f, g)?;
            f.write_str("\n")?;
        }
    }

    if !m.alias_empty() {
        f.write_str("\n")?;
        for a in m.iter_aliases::<DynBrand>() {
            write_alias(f, a)?;
        }
    }

    if !m.ifunc_empty() {
        f.write_str("\n")?;
        for i in m.iter_ifuncs::<DynBrand>() {
            write_ifunc(f, i)?;
        }
    }

    // `for (const Function &F : *M) { Out << '\n'; printFunction(&F); }` —
    // the blank line is unconditional, so a module whose first section is its
    // function list still opens with one.
    for func in m.iter_functions::<DynBrand>() {
        f.write_str("\n")?;
        fmt_function_with_use_lists(
            f,
            func,
            use_lists
                .as_ref()
                .and_then(|lists| lists.get(&Some(func.as_erased().slot_trusting_same_module()))),
            Rc::clone(&attribute_groups),
            &(),
        )?;
    }
    // Module-level use-lists sit between the functions and the attribute
    // groups — `printUseLists(nullptr)` in `printModule`.
    fmt_use_lists(
        f,
        m,
        use_lists.as_ref().and_then(|lists| lists.get(&None)),
        None,
    )?;
    if !attribute_groups.groups.is_empty() {
        f.write_str("\n")?;
        for (number, set) in attribute_groups.groups.iter().enumerate() {
            write!(f, "attributes #{number} = {{")?;
            for attribute in set {
                f.write_str(" ")?;
                fmt_attribute_stored_in(
                    f,
                    attribute,
                    ModuleView::<DynBrand>::new(m),
                    AttrPrintContext::AttributeGroup,
                )?;
            }
            f.write_str(" }\n")?;
        }
    }

    write_module_metadata(f, m)
}

fn write_module_metadata(f: &mut fmt::Formatter<'_>, m: &ModuleCore) -> fmt::Result {
    // Named metadata, then numbered metadata. Mirrors the tail of
    // `AssemblyWriter::printModule`, which runs
    // `for (const NamedMDNode &Node : M->named_metadata()) printNamedMDNode(...)`
    // *before* `writeAllMDNodes()`, each preceded by a blank line when its
    // section is non-empty.
    {
        let nmd = m.named_metadata_list();
        if !nmd.is_empty() {
            let md = m.metadata_store();
            let slots = metadata_slot_map(md.nodes());
            f.write_str("\n")?;
            for node in nmd.iter() {
                write!(f, "!{} = !{{", node.name_str())?;
                for (j, op) in node.operands().iter().enumerate() {
                    if j > 0 {
                        f.write_str(", ")?;
                    }
                    // `printNamedMDNode` runs under `printModule`'s
                    // `Machine`, with no function incorporated.
                    fmt_metadata_operand(f, op.slot_trusting_same_module(), m, &md, &slots, None)?;
                }
                f.write_str("}\n")?;
            }
        }
    }

    // Numbered metadata nodes. Mirrors the
    // `for (const auto &[Slot, Node] : ...NumberedMetadata())`
    // loop in `printModule`. MDStrings are not numbered; they print inline
    // when referenced from MDNodes or MetadataAsValue operands.
    {
        let md = m.metadata_store();
        let nodes = md.nodes();
        let slots = metadata_slot_map(nodes);
        if slots.iter().any(Option::is_some) {
            f.write_str("\n")?;
            for (i, node) in nodes.iter().enumerate() {
                if let Some(slot) = slots[i] {
                    write!(f, "!{slot} = ")?;
                    // `writeAllMDNodes`, likewise at module scope.
                    fmt_metadata_node(f, node, m, &md, &slots, None)?;
                    f.write_str("\n")?;
                }
            }
        }
    }

    Ok(())
}

/// Print an `MDString` body: `!"..."`. Shared by the standalone-node and
/// inline-operand paths.
fn fmt_md_string(f: &mut fmt::Formatter<'_>, s: &str) -> fmt::Result {
    f.write_str("!\"")?;
    print_escaped_string(f, s.as_bytes())?;
    f.write_str("\"")
}

/// Print one metadata node body. Mirrors `WriteMDNodeBodyInternal` in
/// `lib/IR/AsmWriter.cpp`.
///
/// Tuple MDString operands are printed *inline* (`!{!"rsp"}`) because LLVM
/// never assigns standalone metadata slots to `MDString`s.
///
/// `value_slots` is `AsmWriterContext::Machine` — present wherever upstream's
/// writer has incorporated a function, `None` at module scope where upstream's
/// module-level `SlotTracker` has no local numbering either.
fn fmt_metadata_node(
    f: &mut fmt::Formatter<'_>,
    node: &MetadataKind<StoredBrand>,
    module: &ModuleCore,
    store: &MetadataStore,
    slots: &[Option<usize>],
    value_slots: Option<&SlotTracker>,
) -> fmt::Result {
    use super::metadata::MetadataKind;
    match node {
        MetadataKind::Null => f.write_str("null"),
        MetadataKind::String(s) => fmt_md_string(f, s),
        MetadataKind::Tuple { distinct, operands } => {
            if *distinct {
                f.write_str("distinct ")?;
            }
            f.write_str("!{")?;
            for (i, op) in operands.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                fmt_metadata_operand(
                    f,
                    op.slot_trusting_same_module(),
                    module,
                    store,
                    slots,
                    value_slots,
                )?;
            }
            f.write_str("}")
        }
        MetadataKind::Ref(id) => fmt_metadata_operand(
            f,
            id.slot_trusting_same_module(),
            module,
            store,
            slots,
            value_slots,
        ),
        MetadataKind::Specialized(node) => {
            fmt_specialized_metadata_node(f, node, module, store, slots, value_slots)
        }
        // `AsmWriter::writeDIArgList` — each operand printed as a typed value,
        // which is what makes the list a `ValueAsMetadata` list rather than a
        // metadata tuple.
        MetadataKind::ArgList { arguments } => {
            f.write_str("!DIArgList(")?;
            for (position, argument) in arguments.iter().enumerate() {
                if position != 0 {
                    f.write_str(", ")?;
                }
                let value = Value::<DynBrand, ReadOnly>::from_parts(
                    argument.slot_trusting_same_module(),
                    module,
                    module
                        .context()
                        .value_data(argument.slot_trusting_same_module())
                        .ty,
                );
                write!(f, "{} ", value.ty())?;
                fmt_operand_ref(f, value, value_slots)?;
            }
            f.write_str(")")
        }
        MetadataKind::Constant(id) => {
            let slot = id.slot_trusting_same_module();
            let data = module.context().value_data(slot);
            let value = Value::<DynBrand, ReadOnly>::from_parts(slot, module, data.ty);
            write_operand(f, value, value_slots)
        }
    }
}
fn fmt_specialized_metadata_node(
    f: &mut fmt::Formatter<'_>,
    node: &SpecializedMetadataNode<StoredBrand>,
    module: &ModuleCore,
    store: &MetadataStore,
    slots: &[Option<usize>],
    value_slots: Option<&SlotTracker>,
) -> fmt::Result {
    use super::metadata::{DiFlags, DispFlags, MetadataFieldValue};
    if node.is_distinct() {
        f.write_str("distinct ")?;
    }
    write!(f, "!{}(", node.kind().name())?;
    // `DIExpression` prints a positional element list, not `name: value` pairs.
    // Mirrors `AsmWriter.cpp::writeDIExpression`, including its branch on
    // `N->isValid()`: a valid expression prints operation names, an invalid one
    // falls through to printing the raw `uint64_t` elements.
    if let super::metadata::SpecializedMetadataBody::Expression(operands) = node.body() {
        let elements = super::metadata::expression_elements(operands);
        let valid = elements
            .as_deref()
            .is_some_and(super::metadata::expression_is_valid);
        if !valid && let Some(elements) = elements {
            // `for (const auto &I : N->getElements()) Out << FS << I;`
            for (i, element) in elements.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{element}")?;
            }
            return f.write_str(")");
        }
        // An operand whose spelling no `Dwarf.def` table carries has no
        // `uint64_t` to print at all, so the raw branch is unreachable for it
        // and the spelling is written back instead. Only the IR API can build
        // one; the parser rejects the spelling.
        for (i, operand) in operands.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            match operand {
                super::metadata::DwarfExpressionOperand::Operation(name) => f.write_str(name)?,
                super::metadata::DwarfExpressionOperand::Literal(value) => write!(f, "{value}")?,
            }
        }
        return f.write_str(")");
    }
    let mut written = 0_usize;
    for field in node.fields() {
        // `MDFieldPrinter::printDIFlags` opens `if (!Flags) return;`, so a
        // zero `flags:` prints nothing at all — not even its name — and does
        // not advance `FS`, the `ListSeparator` that puts the `, ` in. Every
        // other field printer emits unconditionally once it is here.
        if matches!(field.value(), MetadataFieldValue::DiFlags(flags) if *flags == DiFlags::ZERO) {
            continue;
        }
        if written > 0 {
            f.write_str(", ")?;
        }
        written += 1;
        write!(f, "{}: ", field.name())?;
        match field.value() {
            MetadataFieldValue::Null => f.write_str("null")?,
            MetadataFieldValue::Bool(v) => f.write_str(if *v { "true" } else { "false" })?,
            MetadataFieldValue::Integer(v) => write!(f, "{v}")?,
            MetadataFieldValue::String(s) => {
                f.write_str("\"")?;
                print_escaped_string(f, s.as_bytes())?;
                f.write_str("\"")?;
            }
            MetadataFieldValue::Enum(s) => f.write_str(s)?,
            MetadataFieldValue::DiFlags(flags) => {
                let mut split = Vec::new();
                let extra = flags.split_flags(&mut split);
                fmt_split_flags(
                    f,
                    split.iter().map(|flag| (flag.flag_string(), flag.bits())),
                    extra.bits(),
                )?;
            }
            // `printDISPFlags` differs from its twin in one statement, with
            // its own comment: "Always print this field, because no flags in
            // the IR at all will be interpreted as old-style isDefinition:
            // true." So a zero `spFlags:` prints `0` where a zero `flags:`
            // prints nothing.
            MetadataFieldValue::DispFlags(flags) => {
                if *flags == DispFlags::ZERO {
                    f.write_str("0")?;
                } else {
                    let mut split = Vec::new();
                    let extra = flags.split_flags(&mut split);
                    fmt_split_flags(
                        f,
                        split.iter().map(|flag| (flag.flag_string(), flag.bits())),
                        extra.bits(),
                    )?;
                }
            }
            MetadataFieldValue::Metadata(md) => fmt_metadata_operand(
                f,
                md.slot_trusting_same_module(),
                module,
                store,
                slots,
                value_slots,
            )?,
            MetadataFieldValue::MetadataList(items) => {
                f.write_str("!{")?;
                for (j, md) in items.iter().enumerate() {
                    if j > 0 {
                        f.write_str(", ")?;
                    }
                    fmt_metadata_operand(
                        f,
                        md.slot_trusting_same_module(),
                        module,
                        store,
                        slots,
                        value_slots,
                    )?;
                }
                f.write_str("}")?;
            }
        }
    }
    f.write_str(")")
}

/// The shared tail of `MDFieldPrinter::printDIFlags` and `printDISPFlags`:
/// write each split component through `getFlagString`, `" | "`-separated, and
/// append the unrecognised remainder as a number.
///
/// `if (Extra || SplitFlags.empty()) Out << FlagsFS << Extra;` — so an
/// all-unknown bitfield prints as the bare number, a partially-known one puts
/// the remainder last, and a fully-known one prints no number. Upstream
/// asserts each component has a spelling (`assert(!StringF.empty())`); a
/// component with none can only come from a table row `splitFlags` walks and
/// `getFlagString` lacks, which the `.def` cannot produce, so llvmkit folds it
/// back into the remainder rather than panicking.
fn fmt_split_flags<I>(f: &mut fmt::Formatter<'_>, split: I, mut extra: u32) -> fmt::Result
where
    I: IntoIterator<Item = (Option<&'static str>, u32)>,
{
    let mut first = true;
    let mut named = 0_usize;
    for (spelling, bits) in split {
        let Some(spelling) = spelling else {
            extra |= bits;
            continue;
        };
        if !first {
            f.write_str(" | ")?;
        }
        first = false;
        named += 1;
        f.write_str(spelling)?;
    }
    if extra != 0 || named == 0 {
        if !first {
            f.write_str(" | ")?;
        }
        write!(f, "{extra}")?;
    }
    Ok(())
}

/// Mirrors `AssemblyWriter::printMetadataAttachments`, whose `Separator`
/// argument is `", "` for globals and instructions but `" "` for functions —
/// `@g = global i32 0, !dbg !0` against `define void @f() !dbg !0 {`.
fn fmt_metadata_attachments(
    f: &mut fmt::Formatter<'_>,
    attachments: &MetadataAttachmentSet<StoredBrand>,
    module: &ModuleCore,
    value_slots: Option<&SlotTracker>,
    separator: &str,
) -> fmt::Result {
    if attachments.is_empty() {
        return Ok(());
    }
    let store = module.metadata_store();
    let numbers = metadata_slot_map(store.nodes());
    for (kind, id) in attachments.iter() {
        write!(f, "{separator}!{} ", kind.name())?;
        fmt_metadata_operand(
            f,
            id.slot_trusting_same_module(),
            module,
            &store,
            &numbers,
            value_slots,
        )?;
    }
    Ok(())
}

/// Print a single metadata operand. `MDString`, `DIExpression`, and other
/// upstream-inline node families are printed inline; slotted MDNodes are
/// referenced by the module metadata slot map.
fn fmt_metadata_operand(
    f: &mut fmt::Formatter<'_>,
    id: MetadataSlot,
    module: &ModuleCore,
    store: &MetadataStore,
    slots: &[Option<usize>],
    value_slots: Option<&SlotTracker>,
) -> fmt::Result {
    if let Some(node) = store.get(id) {
        if let MetadataKind::String(s) = node {
            return fmt_md_string(f, s);
        }
        if is_inline_metadata_node(node) {
            return fmt_metadata_node(f, node, module, store, slots, value_slots);
        }
    }
    match slots.get(id.index()).and_then(|slot| *slot) {
        Some(slot) => write!(f, "!{slot}"),
        None => write!(f, "!{}", id.index()),
    }
}

/// Whether a node is written out where it is used rather than as a `!N`
/// reference.
///
/// Mirrors the head of `WriteAsOperandInternal(raw_ostream&, const Metadata*,
/// …)`: "Write DIExpressions and DIArgLists inline when used as a value.
/// Improves readability of debug info intrinsics." A `DIArgList` additionally
/// *cannot* be spelled as a definition — its operands may be function-local —
/// so inline is its only form.
fn is_inline_metadata_node(node: &MetadataKind<StoredBrand>) -> bool {
    matches!(
        node,
        MetadataKind::Null | MetadataKind::Constant(_) | MetadataKind::ArgList { .. }
    ) || matches!(
        node,
        MetadataKind::Specialized(s)
            if s.kind() == SpecializedMetadataKind::DiExpression
    )
}

fn metadata_slot_map(nodes: &[MetadataKind<StoredBrand>]) -> Vec<Option<usize>> {
    let mut slots = vec![None; nodes.len()];
    let mut next = 0;
    for (i, node) in nodes.iter().enumerate() {
        if !matches!(node, MetadataKind::String(_)) && !is_inline_metadata_node(node) {
            slots[i] = Some(next);
            next += 1;
        }
    }
    slots
}

fn fmt_comdat(f: &mut fmt::Formatter<'_>, c: ComdatRef<'_, DynBrand, ReadOnly>) -> fmt::Result {
    // `$<name> = comdat <kind>\n`. Mirrors
    // `Comdat::print` in `lib/IR/AsmWriter.cpp`.
    fmt_llvm_name(f, "$", c.name())?;
    writeln!(f, " = comdat {}", c.selection_kind())
}

pub(super) fn fmt_global<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    g: GlobalVariable<'ctx, B, C>,
) -> fmt::Result {
    g.module()
        .core_ref()
        .with_assembly_observation(|| write_global(f, g))
}

fn write_global<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    g: GlobalVariable<'ctx, B, C>,
) -> fmt::Result {
    // Mirrors `AssemblyWriter::printGlobal` in
    // `lib/IR/AsmWriter.cpp`.
    fmt_global_value_ref(f, g.as_erased())?;
    f.write_str(" = ")?;

    // `external` keyword in front of decl-only globals with
    // External linkage. Mirrors the special case in `printGlobal`.
    let initializer = g.stored_initializer();
    if initializer.is_none() && g.linkage() == Linkage::External {
        f.write_str("external ")?;
    }

    // Linkage keyword (with trailing space) -- empty for External.
    let linkage_kw = g.linkage().keyword();
    if !linkage_kw.is_empty() {
        f.write_str(linkage_kw)?;
        f.write_str(" ")?;
    }

    if let Some(s) = dso_location_keyword(g.is_dso_local(), g.is_implicit_dso_local()) {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    // Visibility / DLL / TLS / unnamed-addr. Each prints with a
    // trailing space when present. Order mirrors `printGlobal`.
    if let Some(s) = g.visibility().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    if let Some(s) = g.dll_storage_class().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    if let Some(s) = g.thread_local_mode().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    if let Some(s) = g.unnamed_addr().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }

    // Mirrors `printAddressSpace(GV->getParent(),
    // GV->getType()->getAddressSpace(), Out, /*Prefix=*/"", /*Suffix=*/" ")`.
    print_address_space(f, g.address_space(), "", " ", false)?;

    if g.is_externally_initialized() {
        f.write_str("externally_initialized ")?;
    }
    f.write_str(if g.is_constant() {
        "constant "
    } else {
        "global "
    })?;
    write!(f, "{}", g.value_type())?;

    // Initializer.
    if let Some(init) = initializer {
        f.write_str(" ")?;
        let v = init.as_erased();
        fmt_operand_ref(f, v, None)?;
    }

    // Section.
    if let Some(section) = g.section() {
        f.write_str(", section \"")?;
        print_escaped_string(f, section.as_bytes())?;
        f.write_str("\"")?;
    }

    // Partition.
    if let Some(partition) = g.partition() {
        f.write_str(", partition \"")?;
        print_escaped_string(f, partition.as_bytes())?;
        f.write_str("\"")?;
    }

    // Code model, then sanitizer metadata, then comdat — `printGlobal`'s
    // order, which is also the order `parseGlobal`'s property loop accepts
    // them in any of, so only the printed sequence is fixed.
    if let Some(model) = g.code_model() {
        write!(f, ", code_model \"{model}\"")?;
    }
    if let Some(sanitizer) = g.sanitizer_metadata() {
        if sanitizer.no_address {
            f.write_str(", no_sanitize_address")?;
        }
        if sanitizer.no_hwaddress {
            f.write_str(", no_sanitize_hwaddress")?;
        }
        if sanitizer.memtag {
            f.write_str(", sanitize_memtag")?;
        }
        if sanitizer.is_dyn_init {
            f.write_str(", sanitize_address_dyninit")?;
        }
    }
    if let Some(c) = g.comdat() {
        f.write_str(", comdat")?;
        // `maybePrintComdat`: `if (GO.getName() == C->getName()) return;`,
        // where an unnamed object's `getName()` is `""`.
        if c.name() != g.name().unwrap_or_default() {
            f.write_str("(")?;
            fmt_llvm_name(f, "$", c.name())?;
            f.write_str(")")?;
        }
    }

    // Alignment. Mirrors `if (MaybeAlign A = GV->getAlign()) Out
    // << ", align " << A->value();`.
    if let Some(a) = g.align().align() {
        write!(f, ", align {}", a.value())?;
    }
    fmt_metadata_attachments(
        f,
        &g.metadata_stored(),
        g.module().core_ref(),
        // Module scope: upstream's `printGlobal` / `printAlias` / `printIFunc`
        // run under `printModule`'s `Machine`, which has no function
        // incorporated, so there is no local numbering to hand down either.
        None,
        ", ",
    )
}

/// `writeOperand(Aliasee, !isa<ConstantExpr>(Aliasee))` — the one operand in
/// the whole writer whose leading type is conditional.
///
/// `printAlias` and `printIFunc` suppress it for a constant *expression*
/// because that is the spelling `LLParser::parseAliasOrIFunc` reads back: its
/// `bitcast` / `getelementptr` / `addrspacecast` / `inttoptr` branch takes a
/// bare `parseValID`, where "the bitcast dest type is not present, it is
/// implied by the dest type".
///
/// `GepOffset` / `SymbolDelta` / `SymbolDeltaPlus` are llvmkit's compact
/// spellings of a `getelementptr` / `sub` / `add` constant expression and print
/// as one, so they answer to the same rule. `blockaddress`,
/// `dso_local_equivalent`, `no_cfi` and `ptrauth` are separate `Constant`
/// subclasses upstream, not `ConstantExpr`s, and keep their type.
fn fmt_aliasee<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    aliasee: Value<'ctx, B, C>,
) -> fmt::Result {
    let is_constant_expr = matches!(
        &aliasee.data().kind,
        ValueKindData::Constant(
            ConstantData::Expr(_)
                | ConstantData::GepOffset { .. }
                | ConstantData::SymbolDelta { .. }
                | ConstantData::SymbolDeltaPlus { .. }
        )
    );
    if is_constant_expr {
        fmt_operand_ref(f, aliasee, None)
    } else {
        write_operand(f, aliasee, None)
    }
}

pub(super) fn fmt_alias<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    a: GlobalAlias<'ctx, B, C>,
) -> fmt::Result {
    a.module()
        .core_ref()
        .with_assembly_observation(|| write_alias(f, a))
}

fn write_alias<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    a: GlobalAlias<'ctx, B, C>,
) -> fmt::Result {
    fmt_global_value_ref(f, a.as_erased())?;
    f.write_str(" = ")?;
    let linkage_kw = a.linkage().keyword();
    if !linkage_kw.is_empty() {
        f.write_str(linkage_kw)?;
        f.write_str(" ")?;
    }
    if let Some(s) = dso_location_keyword(a.is_dso_local(), a.is_implicit_dso_local()) {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    if let Some(s) = a.visibility().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    if let Some(s) = a.dll_storage_class().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    if let Some(s) = a.thread_local_mode().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    if let Some(s) = a.unnamed_addr().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    f.write_str("alias ")?;
    write!(f, "{}, ", a.value_type())?;
    fmt_aliasee(f, a.stored_aliasee().as_erased())?;
    if let Some(partition) = a.partition() {
        f.write_str(", partition \"")?;
        print_escaped_string(f, partition.as_bytes())?;
        f.write_str("\"")?;
    }
    fmt_metadata_attachments(
        f,
        &a.metadata_stored(),
        a.module().core_ref(),
        // Module scope: upstream's `printGlobal` / `printAlias` / `printIFunc`
        // run under `printModule`'s `Machine`, which has no function
        // incorporated, so there is no local numbering to hand down either.
        None,
        ", ",
    )?;
    f.write_str("\n")
}

pub(super) fn fmt_ifunc<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    i: GlobalIfunc<'ctx, B, C>,
) -> fmt::Result {
    i.module()
        .core_ref()
        .with_assembly_observation(|| write_ifunc(f, i))
}

fn write_ifunc<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    f: &mut fmt::Formatter<'_>,
    i: GlobalIfunc<'ctx, B, C>,
) -> fmt::Result {
    fmt_global_value_ref(f, i.as_erased())?;
    f.write_str(" = ")?;
    let linkage_kw = i.linkage().keyword();
    if !linkage_kw.is_empty() {
        f.write_str(linkage_kw)?;
        f.write_str(" ")?;
    }
    if let Some(s) = dso_location_keyword(i.is_dso_local(), i.is_implicit_dso_local()) {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    if let Some(s) = i.visibility().keyword() {
        f.write_str(s)?;
        f.write_str(" ")?;
    }
    f.write_str("ifunc ")?;
    write!(f, "{}, ", i.value_type())?;
    fmt_aliasee(f, i.stored_resolver().as_erased())?;
    if let Some(partition) = i.partition() {
        f.write_str(", partition \"")?;
        print_escaped_string(f, partition.as_bytes())?;
        f.write_str("\"")?;
    }
    fmt_metadata_attachments(
        f,
        &i.metadata_stored(),
        i.module().core_ref(),
        // Module scope: upstream's `printGlobal` / `printAlias` / `printIFunc`
        // run under `printModule`'s `Machine`, which has no function
        // incorporated, so there is no local numbering to hand down either.
        None,
        ", ",
    )?;
    f.write_str("\n")
}

fn fmt_select(
    f: &mut fmt::Formatter<'_>,
    inst: &InstructionView<'_, impl ModuleBrand, impl Capability>,
    s: &SelectInstData,
    slots: &SlotTracker,
) -> fmt::Result {
    let module = inst.module();
    f.write_str("select")?;
    // `printInstruction` emits the FPMathOperator flags immediately after the
    // opcode, before the condition operand.
    if !s.fmf.is_empty() {
        write!(f, " {}", s.fmf)?;
    }
    f.write_str(" ")?;
    let cd = module.context().value_data(s.cond.get());
    let cv = Value::from_parts(s.cond.get(), module, cd.ty);
    write!(f, "{} ", cv.ty())?;
    fmt_operand_ref(f, cv, Some(slots))?;
    f.write_str(", ")?;
    let td = module.context().value_data(s.true_val.get());
    let tv = Value::from_parts(s.true_val.get(), module, td.ty);
    write!(f, "{} ", tv.ty())?;
    fmt_operand_ref(f, tv, Some(slots))?;
    f.write_str(", ")?;
    let fd = module.context().value_data(s.false_val.get());
    let fv = Value::from_parts(s.false_val.get(), module, fd.ty);
    write!(f, "{} ", fv.ty())?;
    fmt_operand_ref(f, fv, Some(slots))
}

// ---------------------------------------------------------------------------
// Module summary index
// ---------------------------------------------------------------------------

/// Writes a `^N` slot reference.
///
/// `SlotTracker::getGUIDSlot` and its siblings answer `-1` for an entity the
/// index does not carry, and `AsmWriter` streams that answer straight into the
/// `^` form, so a dangling reference prints as `^-1` rather than crashing.
fn fmt_summary_slot(f: &mut fmt::Formatter<'_>, slot: Option<u32>) -> fmt::Result {
    match slot {
        Some(slot) => write!(f, "^{slot}"),
        None => f.write_str("^-1"),
    }
}

/// Mirrors `AssemblyWriter::printTypeTestResolution`.
fn fmt_type_test_resolution(
    f: &mut fmt::Formatter<'_>,
    resolution: &TypeTestResolution,
) -> fmt::Result {
    write!(
        f,
        "typeTestRes: (kind: {}, sizeM1BitWidth: {}",
        resolution.kind, resolution.size_minus_one_bit_width
    )?;

    // These fields are only used when the target cannot store constants in
    // absolute symbols; upstream prints them only when non-zero.
    if resolution.align_log2 != 0 {
        write!(f, ", alignLog2: {}", resolution.align_log2)?;
    }
    if resolution.size_minus_one != 0 {
        write!(f, ", sizeM1: {}", resolution.size_minus_one)?;
    }
    if resolution.bit_mask != 0 {
        write!(f, ", bitMask: {}", resolution.bit_mask)?;
    }
    if resolution.inline_bits != 0 {
        write!(f, ", inlineBits: {}", resolution.inline_bits)?;
    }

    f.write_str(")")
}

/// Mirrors `AssemblyWriter::printArgs`.
fn fmt_summary_args(f: &mut fmt::Formatter<'_>, args: &[u64]) -> fmt::Result {
    f.write_str("args: (")?;
    for (position, arg) in args.iter().enumerate() {
        if position != 0 {
            f.write_str(", ")?;
        }
        write!(f, "{arg}")?;
    }
    f.write_str(")")
}

/// Mirrors `AssemblyWriter::printWPDRes`.
fn fmt_whole_program_devirt_resolution(
    f: &mut fmt::Formatter<'_>,
    resolution: &WholeProgramDevirtResolution,
) -> fmt::Result {
    write!(f, "wpdRes: (kind: {}", resolution.kind)?;

    if resolution.kind == WholeProgramDevirtKind::SingleImpl {
        write!(f, ", singleImplName: \"{}\"", resolution.single_impl_name)?;
    }

    if !resolution.resolutions_by_argument.is_empty() {
        f.write_str(", resByArg: (")?;
        for (position, (args, by_arg)) in resolution.resolutions_by_argument.iter().enumerate() {
            if position != 0 {
                f.write_str(", ")?;
            }
            fmt_summary_args(f, args)?;
            write!(f, ", byArg: (kind: {}", by_arg.kind)?;
            if matches!(
                by_arg.kind,
                WholeProgramDevirtByArgKind::UniformRetVal
                    | WholeProgramDevirtByArgKind::UniqueRetVal
            ) {
                write!(f, ", info: {}", by_arg.info)?;
            }
            // Only used when the target cannot store constants in absolute
            // symbols; upstream prints the pair only when either is non-zero.
            if by_arg.byte != 0 || by_arg.bit != 0 {
                write!(f, ", byte: {}, bit: {}", by_arg.byte, by_arg.bit)?;
            }
            f.write_str(")")?;
        }
        f.write_str(")")?;
    }

    f.write_str(")")
}

/// Mirrors `AssemblyWriter::printTypeIdSummary`.
fn fmt_type_id_summary(f: &mut fmt::Formatter<'_>, summary: &TypeIdSummary) -> fmt::Result {
    f.write_str(", summary: (")?;
    fmt_type_test_resolution(f, &summary.type_test_resolution)?;
    if !summary.whole_program_devirt_resolutions.is_empty() {
        f.write_str(", wpdResolutions: (")?;
        for (position, (offset, resolution)) in
            summary.whole_program_devirt_resolutions.iter().enumerate()
        {
            if position != 0 {
                f.write_str(", ")?;
            }
            write!(f, "(offset: {offset}, ")?;
            fmt_whole_program_devirt_resolution(f, resolution)?;
            f.write_str(")")?;
        }
        f.write_str(")")?;
    }
    f.write_str(")")
}

/// Mirrors `AssemblyWriter::printTypeIdCompatibleVtableSummary`.
fn fmt_type_id_compatible_vtable_summary(
    f: &mut fmt::Formatter<'_>,
    entries: &[TypeIdOffsetVtableInfo],
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    f.write_str(", summary: (")?;
    for (position, entry) in entries.iter().enumerate() {
        if position != 0 {
            f.write_str(", ")?;
        }
        write!(f, "(offset: {}, ", entry.address_point_offset)?;
        fmt_summary_slot(f, slots.guid(entry.vtable.guid))?;
        f.write_str(")")?;
    }
    f.write_str(")")
}

/// Mirrors `AssemblyWriter::printVFuncId`, which falls back to the raw GUID
/// when the index carries no type identifier for it, and otherwise prints one
/// entry per type identifier sharing that GUID.
fn fmt_virtual_function_id(
    f: &mut fmt::Formatter<'_>,
    id: &VirtualFunctionId,
    index: &ModuleSummaryIndex,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    let Some(entries) = index.type_ids().get(&id.guid) else {
        return write!(f, "vFuncId: (guid: {}, offset: {})", id.guid, id.offset);
    };
    for (position, (name, _)) in entries.iter().enumerate() {
        if position != 0 {
            f.write_str(", ")?;
        }
        f.write_str("vFuncId: (")?;
        fmt_summary_slot(f, slots.type_id(name))?;
        write!(f, ", offset: {})", id.offset)?;
    }
    Ok(())
}

/// Mirrors `AssemblyWriter::printNonConstVCalls`.
fn fmt_non_const_virtual_calls(
    f: &mut fmt::Formatter<'_>,
    calls: &[VirtualFunctionId],
    tag: &str,
    index: &ModuleSummaryIndex,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    write!(f, "{tag}: (")?;
    for (position, id) in calls.iter().enumerate() {
        if position != 0 {
            f.write_str(", ")?;
        }
        fmt_virtual_function_id(f, id, index, slots)?;
    }
    f.write_str(")")
}

/// Mirrors `AssemblyWriter::printConstVCalls`.
fn fmt_const_virtual_calls(
    f: &mut fmt::Formatter<'_>,
    calls: &[ConstantVirtualCall],
    tag: &str,
    index: &ModuleSummaryIndex,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    write!(f, "{tag}: (")?;
    for (position, call) in calls.iter().enumerate() {
        if position != 0 {
            f.write_str(", ")?;
        }
        f.write_str("(")?;
        fmt_virtual_function_id(f, &call.virtual_function, index, slots)?;
        if !call.arguments.is_empty() {
            f.write_str(", ")?;
            fmt_summary_args(f, &call.arguments)?;
        }
        f.write_str(")")?;
    }
    f.write_str(")")
}

/// Mirrors `AssemblyWriter::printTypeIdInfo`.
fn fmt_type_id_info(
    f: &mut fmt::Formatter<'_>,
    info: &TypeIdInfo,
    index: &ModuleSummaryIndex,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    f.write_str(", typeIdInfo: (")?;
    let mut written = false;

    if !info.type_tests.is_empty() {
        written = true;
        f.write_str("typeTests: (")?;
        let mut first = true;
        for guid in &info.type_tests {
            match index.type_ids().get(guid) {
                // No type identifier carries this GUID: print it raw.
                None => {
                    if !first {
                        f.write_str(", ")?;
                    }
                    first = false;
                    write!(f, "{guid}")?;
                }
                // Print every type identifier that shares this GUID.
                Some(entries) => {
                    for (name, _) in entries {
                        if !first {
                            f.write_str(", ")?;
                        }
                        first = false;
                        fmt_summary_slot(f, slots.type_id(name))?;
                    }
                }
            }
        }
        f.write_str(")")?;
    }
    if !info.type_test_assume_vcalls.is_empty() {
        if written {
            f.write_str(", ")?;
        }
        written = true;
        fmt_non_const_virtual_calls(
            f,
            &info.type_test_assume_vcalls,
            "typeTestAssumeVCalls",
            index,
            slots,
        )?;
    }
    if !info.type_checked_load_vcalls.is_empty() {
        if written {
            f.write_str(", ")?;
        }
        written = true;
        fmt_non_const_virtual_calls(
            f,
            &info.type_checked_load_vcalls,
            "typeCheckedLoadVCalls",
            index,
            slots,
        )?;
    }
    if !info.type_test_assume_const_vcalls.is_empty() {
        if written {
            f.write_str(", ")?;
        }
        written = true;
        fmt_const_virtual_calls(
            f,
            &info.type_test_assume_const_vcalls,
            "typeTestAssumeConstVCalls",
            index,
            slots,
        )?;
    }
    if !info.type_checked_load_const_vcalls.is_empty() {
        if written {
            f.write_str(", ")?;
        }
        fmt_const_virtual_calls(
            f,
            &info.type_checked_load_const_vcalls,
            "typeCheckedLoadConstVCalls",
            index,
            slots,
        )?;
    }
    f.write_str(")")
}

/// Mirrors the `PrintRange` lambda in `AssemblyWriter::printFunctionSummary`.
fn fmt_summary_range(f: &mut fmt::Formatter<'_>, range: &ConstantRange) -> fmt::Result {
    write!(f, "[{}, {}]", range.signed_min(), range.signed_max())
}

/// Mirrors `AssemblyWriter::printAliasSummary`.
fn fmt_alias_summary(
    f: &mut fmt::Formatter<'_>,
    summary: &AliasSummary,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    f.write_str(", aliasee: ")?;
    // A distributed backend's index may omit the aliasee summary; upstream
    // emits "null" for that case as well as for an explicitly null aliasee.
    match summary.aliasee {
        Some(guid) => fmt_summary_slot(f, slots.guid(guid)),
        None => f.write_str("null"),
    }
}

/// Mirrors `AssemblyWriter::printGlobalVarSummary`.
fn fmt_global_variable_summary(
    f: &mut fmt::Formatter<'_>,
    summary: &GlobalVariableSummary,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    write!(
        f,
        ", varFlags: (readonly: {}, writeonly: {}, constant: {}",
        u8::from(summary.variable_flags.maybe_read_only),
        u8::from(summary.variable_flags.maybe_write_only),
        u8::from(summary.variable_flags.constant),
    )?;
    if !summary.vtable_functions.is_empty() {
        write!(
            f,
            ", vcall_visibility: {}",
            summary.variable_flags.vcall_visibility.numeric()
        )?;
    }
    f.write_str(")")?;

    if !summary.vtable_functions.is_empty() {
        f.write_str(", vTableFuncs: (")?;
        for (position, entry) in summary.vtable_functions.iter().enumerate() {
            if position != 0 {
                f.write_str(", ")?;
            }
            f.write_str("(virtFunc: ")?;
            fmt_summary_slot(f, slots.guid(entry.function.guid))?;
            write!(f, ", offset: {})", entry.vtable_offset)?;
        }
        f.write_str(")")?;
    }
    Ok(())
}

/// Resolves stack-id indices back to the 64-bit ids the index stores, as
/// `printFunctionSummary` does through `getStackIdAtIndex`.
fn fmt_stack_ids(
    f: &mut fmt::Formatter<'_>,
    indices: &[u32],
    index: &ModuleSummaryIndex,
) -> fmt::Result {
    for (position, stack_id_index) in indices.iter().enumerate() {
        if position != 0 {
            f.write_str(", ")?;
        }
        match index.stack_id_at_index(*stack_id_index) {
            Some(stack_id) => write!(f, "{stack_id}")?,
            // Upstream asserts the index is in range; a hand-built index that
            // breaks the invariant prints the index itself rather than crashing.
            None => write!(f, "{stack_id_index}")?,
        }
    }
    Ok(())
}

/// Mirrors `AssemblyWriter::printFunctionSummary`.
fn fmt_function_summary(
    f: &mut fmt::Formatter<'_>,
    summary: &FunctionSummary,
    index: &ModuleSummaryIndex,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    write!(f, ", insts: {}", summary.instruction_count)?;
    if summary.function_flags.any_flag_set() {
        write!(f, ", {}", summary.function_flags)?;
    }

    if !summary.calls.is_empty() {
        f.write_str(", calls: (")?;
        for (position, call) in summary.calls.iter().enumerate() {
            if position != 0 {
                f.write_str(", ")?;
            }
            f.write_str("(callee: ")?;
            fmt_summary_slot(f, slots.guid(call.callee.guid))?;
            if call.hotness != Hotness::Unknown {
                write!(f, ", hotness: {}", call.hotness)?;
            } else if let Some(frequency) = call.relative_block_frequency {
                write!(f, ", relbf: {frequency}")?;
            }
            // Flags print as booleans, but only when true, to avoid
            // unnecessary verbosity and test churn.
            if call.has_tail_call {
                f.write_str(", tail: 1")?;
            }
            f.write_str(")")?;
        }
        f.write_str(")")?;
    }

    if let Some(info) = &summary.type_id_info {
        fmt_type_id_info(f, info, index, slots)?;
    }

    if !summary.allocations.is_empty() {
        f.write_str(", allocs: (")?;
        for (position, allocation) in summary.allocations.iter().enumerate() {
            if position != 0 {
                f.write_str(", ")?;
            }
            f.write_str("(versions: (")?;
            for (position, version) in allocation.versions.iter().enumerate() {
                if position != 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{version}")?;
            }
            f.write_str("), memProf: (")?;
            for (position, block) in allocation.memory_info_blocks.iter().enumerate() {
                if position != 0 {
                    f.write_str(", ")?;
                }
                write!(f, "(type: {}, stackIds: (", block.allocation_type)?;
                fmt_stack_ids(f, &block.stack_id_indices, index)?;
                f.write_str("))")?;
            }
            f.write_str("))")?;
        }
        f.write_str(")")?;
    }

    if !summary.callsites.is_empty() {
        f.write_str(", callsites: (")?;
        for (position, callsite) in summary.callsites.iter().enumerate() {
            if position != 0 {
                f.write_str(", ")?;
            }
            match callsite.callee {
                Some(callee) => {
                    f.write_str("(callee: ")?;
                    fmt_summary_slot(f, slots.guid(callee.guid))?;
                }
                None => f.write_str("(callee: null")?,
            }
            f.write_str(", clones: (")?;
            for (position, clone) in callsite.clones.iter().enumerate() {
                if position != 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{clone}")?;
            }
            f.write_str("), stackIds: (")?;
            fmt_stack_ids(f, &callsite.stack_id_indices, index)?;
            f.write_str("))")?;
        }
        f.write_str(")")?;
    }

    if !summary.parameter_accesses.is_empty() {
        f.write_str(", params: (")?;
        for (position, access) in summary.parameter_accesses.iter().enumerate() {
            if position != 0 {
                f.write_str(", ")?;
            }
            write!(f, "(param: {}, offset: ", access.parameter_number)?;
            fmt_summary_range(f, &access.use_range)?;
            if !access.calls.is_empty() {
                f.write_str(", calls: (")?;
                for (position, call) in access.calls.iter().enumerate() {
                    if position != 0 {
                        f.write_str(", ")?;
                    }
                    f.write_str("(callee: ")?;
                    fmt_summary_slot(f, slots.guid(call.callee.guid))?;
                    write!(f, ", param: {}, offset: ", call.parameter_number)?;
                    fmt_summary_range(f, &call.offsets)?;
                    f.write_str(")")?;
                }
                f.write_str(")")?;
            }
            f.write_str(")")?;
        }
        f.write_str(")")?;
    }

    Ok(())
}

/// Mirrors `AssemblyWriter::printSummary`.
fn fmt_global_value_summary(
    f: &mut fmt::Formatter<'_>,
    summary: &GlobalValueSummary,
    index: &ModuleSummaryIndex,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    write!(f, "{}: (module: ", summary.kind.keyword())?;
    fmt_summary_slot(f, slots.module_path(&summary.module_path))?;
    write!(
        f,
        ", flags: (linkage: {}, visibility: {}, notEligibleToImport: {}, live: {}, dsoLocal: {}, canAutoHide: {}, importType: {})",
        summary.flags.linkage.summary_name(),
        summary.flags.visibility.summary_name(),
        u8::from(summary.flags.not_eligible_to_import),
        u8::from(summary.flags.live),
        u8::from(summary.flags.dso_local),
        u8::from(summary.flags.can_auto_hide),
        summary.flags.import_type,
    )?;

    match &summary.kind {
        SummaryKind::Alias(alias) => fmt_alias_summary(f, alias, slots)?,
        SummaryKind::Function(function) => fmt_function_summary(f, function, index, slots)?,
        SummaryKind::Variable(variable) => fmt_global_variable_summary(f, variable, slots)?,
    }

    if !summary.references.is_empty() {
        f.write_str(", refs: (")?;
        for (position, reference) in summary.references.iter().enumerate() {
            if position != 0 {
                f.write_str(", ")?;
            }
            f.write_str(reference.access.prefix())?;
            fmt_summary_slot(f, slots.guid(reference.guid))?;
        }
        f.write_str(")")?;
    }

    f.write_str(")")
}

/// Mirrors `AssemblyWriter::printSummaryInfo`.
fn fmt_summary_info(
    f: &mut fmt::Formatter<'_>,
    slot: Option<u32>,
    guid: Guid,
    info: &GlobalValueSummaryInfo,
    index: &ModuleSummaryIndex,
    slots: &SummaryIndexSlots<'_>,
) -> fmt::Result {
    fmt_summary_slot(f, slot)?;
    f.write_str(" = gv: (")?;
    match info.printable_name() {
        Some(name) => write!(f, "name: \"{name}\"")?,
        None => write!(f, "guid: {guid}")?,
    }
    if !info.summary_list.is_empty() {
        f.write_str(", summaries: (")?;
        for (position, summary) in info.summary_list.iter().enumerate() {
            if position != 0 {
                f.write_str(", ")?;
            }
            fmt_global_value_summary(f, summary, index, slots)?;
        }
        f.write_str(")")?;
    }
    f.write_str(")")?;
    if info.printable_name().is_some() {
        write!(f, " ; guid = {guid}")?;
    }
    writeln!(f)
}

impl fmt::Display for ModuleSummaryIndex {
    /// Mirrors `AssemblyWriter::printModuleSummaryIndex`, including its leading
    /// blank line — the separator from the module body it is printed after.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let slots = self.slots();
        writeln!(f)?;

        // Module paths, in the sorted order their slots were assigned in.
        for (path, hash) in self.module_paths() {
            // An empty module path is the special entry for the regular-LTO
            // module created during the thin link.
            let printed = if path.is_empty() {
                REGULAR_LTO_MODULE_NAME
            } else {
                path.as_str()
            };
            fmt_summary_slot(f, slots.module_path(path))?;
            f.write_str(" = module: (path: \"")?;
            print_escaped_string(f, printed.as_bytes())?;
            f.write_str("\", hash: (")?;
            for (position, word) in hash.iter().enumerate() {
                if position != 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{word}")?;
            }
            f.write_str("))\n")?;
        }

        for (guid, info) in self.global_values() {
            fmt_summary_info(f, slots.guid(*guid), *guid, info, self, &slots)?;
        }

        for (guid, entries) in self.type_ids() {
            for (name, summary) in entries {
                fmt_summary_slot(f, slots.type_id(name))?;
                write!(f, " = typeid: (name: \"{name}\"")?;
                fmt_type_id_summary(f, summary)?;
                writeln!(f, ") ; guid = {guid}")?;
            }
        }

        for (name, entries) in self.type_id_compatible_vtables() {
            let guid = Guid::of_global_identifier(name);
            fmt_summary_slot(f, slots.type_id_compatible_vtable(name))?;
            write!(f, " = typeidCompatibleVTable: (name: \"{name}\"")?;
            fmt_type_id_compatible_vtable_summary(f, entries, &slots)?;
            writeln!(f, ") ; guid = {guid}")?;
        }

        // Flags are zero by default and are not emitted when they carry
        // nothing.
        let mut trailing_slot = slots.total();
        if self.flags().raw() != 0 {
            writeln!(f, "^{trailing_slot} = flags: {}", self.flags().raw())?;
            trailing_slot += 1;
        }
        writeln!(f, "^{trailing_slot} = blockcount: {}", self.block_count())
    }
}
