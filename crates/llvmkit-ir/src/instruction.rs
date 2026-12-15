//! Generic [`Instruction`] handle plus the analysis-mode opcode
//! enums. Mirrors `llvm/include/llvm/IR/Instruction.h` and
//! `llvm/lib/IR/Instruction.cpp`.
//!
//! ## Two-tier discriminator
//!
//! - [`InstructionKind`] — every non-terminator opcode: binary ops,
//!   casts (via [`CastKind`]), `phi` (via [`PhiKind`]), memory ops,
//!   `call`, `getelementptr`, comparisons, `select`, vector/aggregate
//!   ops, and atomics.
//! - [`TerminatorKind`] — every terminator opcode (`ret`, `br`,
//!   `switch`, `indirectbr`, `invoke`, `callbr`, `resume`, `catchret`,
//!   `cleanupret`, `catchswitch`, `unreachable`).
//!
//! Both are deliberately **exhaustive** — no `#[non_exhaustive]`. A
//! downstream `match` must name every opcode, so adding one is a
//! breaking change that fails to compile in every un-updated `match`
//! rather than silently slipping through a wildcard. Exhaustiveness is
//! the safety feature, not an oversight.

use crate::Branded;
use core::iter::FusedIterator;
use std::sync::{Arc, Weak};

use super::asm_writer::{SlotTracker, fmt_instruction};
use super::basic_block::BasicBlock;
use super::block_params::BlockParamsDyn;
use super::block_state::Unterminated;
use super::capability::{CanMutate, Capability, CapabilityOf, Mutable};
use super::comparison::{Cmp, FcmpKind, IcmpKind};
use super::error::{InstructionCloneError, OperandEditError, PhiEditError, ValueCategoryLabel};
use super::float_kind::FloatDyn;
use super::function::FunctionValue;
use super::instr_types::{
    AllocaInstData, AtomicCmpXchgInstData, AtomicRmwInstData, CallBrInstData, CallInstData,
    CatchPadInstData, CatchReturnInstData, CatchSwitchInstData, CleanupPadInstData,
    CleanupReturnInstData, ExtractElementInstData, ExtractValueInstData, FenceInstData,
    FnegInstData, FreezeInstData, GepInstData, IndirectBrInstData, InsertElementInstData,
    InsertValueInstData, InvokeInstData, LandingPadInstData, LoadInstData, ResumeInstData,
    SelectInstData, ShuffleVectorInstData, StoreInstData, SwitchInstData, VaArgInstData,
};
use super::instr_types::{
    BinaryOpData, BinaryOpcode, BranchInstData, BranchKind, CallBaseParts, CastOpData, CastOpcode,
    CmpInstData, FcmpInstData, Opcode, OperandBundleData, PhiData, ReturnOpData,
    UnreachableInstData,
};
use super::instructions::{
    AddrSpaceCastInst, AllocaInst, AtomicCmpXchgInst, AtomicRmwInst, BinaryOp, BitCastInst,
    BranchInst, CallBrInst, CallInst, CatchPadInst, CatchReturnInst, CatchSwitchInst,
    CleanupPadInst, CleanupReturnInst, ExtractElementInst, ExtractValueInst, FenceInst, FnegKind,
    FpExtInst, FpPhiInst, FpToSiInst, FpToUiInst, FpTruncInst, FreezeInst, GepInst, IndirectBrInst,
    InsertElementInst, InsertValueInst, IntToPtrInst, InvokeInst, LandingPadInst, LoadInst,
    OtherPhiInst, PhiInst, PointerPhiInst, PtrToAddrInst, PtrToIntInst, ResumeInst, RetInst,
    SelectInst, SextInst, ShuffleVectorInst, SiToFpInst, StoreInst, SwitchInst, TruncInst,
    UiToFpInst, UnreachableInst, VaArgInst, ZextInst,
};
use super::int_width::IntDyn;
use super::intrinsics::IntrinsicId;
use super::layout_token::LayoutToken;
use super::marker::{Dyn, ReturnMarker};
use super::metadata::{
    DebugRecord, MetadataAttachmentKind, MetadataAttachmentSet, MetadataId, StoredBrand,
};
use super::module::{
    AnalysisRevision, Module, ModuleBrand, ModuleId, ModuleRef, ModuleView, PendingSemanticEdit,
    PublicationAuthority, Unverified,
};
use super::pass_context::ModuleEditor;
use super::publication_cell::{PublicationCell, PublicationStorage};
use super::term_open_state::Closed as TermClosed;
use super::r#type::{TypeSlot, TypeSlotAccess};
use super::r#use::{OperandRole, Use};
use super::value::{
    HasDebugLoc, HasName, IsValue, SetName, Typed, UseListStorage, Value, ValueData, ValueKindData,
    ValueSlot, ValueSlotAccess, ValueUse, sealed,
};
use super::value_id::{BlockId, ValueId, ViewIn};
use super::value_symbol_table::PreparedLocalName;
use super::{DebugLoc, IrError, IrResult, MemoryEffects, ModRefInfo, Type, TypeKind, VerifiedRead};
use crate::integer_binary::{
    AddKind, AndKind, AshrKind, FaddKind, FdivKind, FmulKind, FremKind, FsubKind, LshrKind,
    MulKind, OrKind, SdivKind, ShlKind, SremKind, SubKind, UdivKind, UremKind, XorKind,
};

// --------------------------------------------------------------------------
// Storage payload
// --------------------------------------------------------------------------

/// Only the instruction lifecycle may retire a slot. A detached instruction
/// retains its use registrations and may be reattached. Erasure is permanent.
#[derive(Debug, Clone, Copy)]
enum Placement {
    Attached(ValueSlot),
    Detached,
    Erased,
}

#[derive(Debug)]
pub(super) struct InstructionParent(PublicationCell<Placement>);

impl InstructionParent {
    #[inline]
    pub(super) fn get(&self) -> Option<ValueSlot> {
        match self.0.get() {
            Placement::Attached(block) => Some(block),
            Placement::Detached | Placement::Erased => None,
        }
    }
}

#[derive(Default)]
struct MatchState(core::cell::Cell<Option<Box<MatchMarkers>>>);

/// Only a computation match observes the adjacent instructions. Sharing
/// one marker would make the validity of an operand edit depend on
/// whether anyone had previously observed a computation in this block.
/// Keep both markers out of line, allocated only for retained targets.
#[derive(Default)]
struct MatchMarkers {
    payload: Option<Arc<()>>,
    neighbours: Option<Arc<()>>,
}

impl core::fmt::Debug for MatchState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MatchState").finish_non_exhaustive()
    }
}

/// Lifetime-free payload stored under
/// [`ValueKindData::Instruction`](crate::value::ValueKindData::Instruction).
#[derive(Debug)]
pub(super) struct InstructionData {
    /// The block this instruction is in, or `None` while it is in none —
    /// mirrors `Instruction::getParent`, which is null for an instruction
    /// that was created without an insert position or removed from its
    /// block (`Instruction::removeFromParent` sets `Parent = nullptr`).
    pub(super) parent: InstructionParent,
    // Allocated only for an explicitly retained match. Invalidating the
    // last strong reference permanently expires all copies, including
    // after an edit and its inverse. No counter to wrap or reserve.
    matched: MatchState,
    pub(super) kind: InstructionKindData,
    metadata: PublicationStorage<MetadataAttachmentSet<StoredBrand>>,
    pub(super) debug_records: PublicationStorage<Vec<DebugRecord<StoredBrand>>>,
}

impl InstructionData {
    pub(super) fn invalidate_match(&self) {
        self.matched.0.set(None);
    }

    pub(super) fn invalidate_neighbours(&self) {
        if let Some(mut markers) = self.matched.0.take() {
            markers.neighbours = None;
            self.matched.0.set(Some(markers));
        }
    }

    fn observe_match(&self) -> Weak<()> {
        let mut markers = self.matched.0.take().unwrap_or_default();
        let observed = Arc::downgrade(markers.payload.get_or_insert_default());
        self.matched.0.set(Some(markers));
        observed
    }

    fn observe_computation(&self) -> Weak<()> {
        let mut markers = self.matched.0.take().unwrap_or_default();
        let observed = Arc::downgrade(markers.neighbours.get_or_insert_default());
        self.matched.0.set(Some(markers));
        observed
    }

    #[inline]
    pub(super) fn is_erased(&self) -> bool {
        matches!(self.parent.0.get(), Placement::Erased)
    }

    pub(super) fn metadata(&self) -> core::cell::Ref<'_, MetadataAttachmentSet<StoredBrand>> {
        self.metadata.borrow()
    }

    pub(super) fn new(parent: Option<ValueSlot>, kind: InstructionKindData) -> Self {
        Self {
            matched: MatchState::default(),
            parent: InstructionParent(PublicationCell::new(
                parent.map_or(Placement::Detached, Placement::Attached),
            )),
            kind,
            metadata: PublicationStorage::new(MetadataAttachmentSet::new()),
            debug_records: PublicationStorage::new(Vec::new()),
        }
    }
}

impl<B: ModuleBrand> Module<B, Unverified> {
    /// Set an instruction attachment through the owning module.
    pub fn set_instruction_metadata(
        &mut self,
        instruction: ValueId<B>,
        kind: MetadataAttachmentKind,
        node: MetadataId<B>,
    ) -> IrResult<()> {
        self.layout_token()
            .set_instruction_metadata(instruction, kind, node)
    }

    /// Append one debug record and register its value uses in this owner.
    pub fn push_instruction_debug_record(
        &mut self,
        instruction: ValueId<B>,
        record: DebugRecord<B>,
    ) -> IrResult<()> {
        self.layout_token()
            .push_instruction_debug_record(instruction, record)
    }
}

impl<B: ModuleBrand> LayoutToken<'_, B> {
    /// Set an instruction attachment during exclusive construction.
    pub fn set_instruction_metadata(
        &mut self,
        instruction: ValueId<B>,
        kind: MetadataAttachmentKind,
        node: MetadataId<B>,
    ) -> IrResult<()> {
        set_instruction_metadata(self.publication_authority(), instruction, kind, node)
    }

    /// Append one debug record and register its value uses in this owner.
    pub fn push_instruction_debug_record(
        &mut self,
        instruction: ValueId<B>,
        record: DebugRecord<B>,
    ) -> IrResult<()> {
        push_instruction_debug_record(self.publication_authority(), instruction, record)
    }
}

impl<B: ModuleBrand> ModuleEditor<'_, B> {
    /// Set an instruction attachment in the module being edited.
    pub fn set_instruction_metadata(
        &mut self,
        instruction: ValueId<B>,
        kind: MetadataAttachmentKind,
        node: MetadataId<B>,
    ) -> IrResult<()> {
        set_instruction_metadata(self.publication_authority(), instruction, kind, node)
    }

    /// Append one debug record and register its value uses in this owner.
    pub fn push_instruction_debug_record(
        &mut self,
        instruction: ValueId<B>,
        record: DebugRecord<B>,
    ) -> IrResult<()> {
        push_instruction_debug_record(self.publication_authority(), instruction, record)
    }
}

pub(super) fn push_instruction_debug_record<B: ModuleBrand>(
    authority: PublicationAuthority<'_, '_>,
    target: ValueId<B>,
    record: DebugRecord<B>,
) -> IrResult<()> {
    let owner = ModuleRef::new(authority.core());
    let instruction = InstructionView::try_from(target.resolve_checked(owner)?)?;
    let record = record.into_stored(owner)?;
    let edit = authority.begin_semantic_edit()?;
    let data = instruction.data();
    data.invalidate_match();
    let mut records = data.debug_records.write(&edit);
    register_debug_record_uses(instruction.id, records.len(), &record, &edit);
    records.push(record);
    drop(records);
    edit.complete();
    Ok(())
}

fn set_instruction_metadata<B: ModuleBrand>(
    authority: PublicationAuthority<'_, '_>,
    instruction: ValueId<B>,
    kind: MetadataAttachmentKind,
    node: MetadataId<B>,
) -> IrResult<()> {
    let core = authority.core();
    let instruction =
        InstructionView::try_from(instruction.resolve_checked(ModuleRef::new(core))?)?;
    let node = MetadataId::from_raw(core.id(), core.metadata_slot_of(node)?);
    let edit = authority.begin_semantic_edit()?;
    instruction.data().set_metadata_in(&edit, kind, node);
    edit.complete();
    Ok(())
}

impl<B: ModuleBrand> InstructionView<'_, B> {
    /// The caller has admitted the instruction and node in this owner.
    pub(crate) fn set_metadata_in(
        self,
        edit: &PendingSemanticEdit<'_>,
        kind: MetadataAttachmentKind,
        node: MetadataId<StoredBrand>,
    ) {
        self.data().set_metadata_in(edit, kind, node);
    }
}

impl InstructionData {
    fn set_metadata_in(
        &self,
        edit: &PendingSemanticEdit<'_>,
        kind: MetadataAttachmentKind,
        node: MetadataId<StoredBrand>,
    ) {
        self.invalidate_match();
        self.metadata.write(edit).insert(kind, node);
    }
}

/// Lifetime-free per-opcode payload variant. Mirrors the opcode set
/// in `Instruction::OtherOps` / `BinaryOps` / `TermOps`. Variants are
/// added incrementally; non-terminator and terminator opcodes share
/// the enum so the storage type stays uniform across kinds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum InstructionKindData {
    Add(BinaryOpData),
    Sub(BinaryOpData),
    Mul(BinaryOpData),
    Udiv(BinaryOpData),
    Sdiv(BinaryOpData),
    Urem(BinaryOpData),
    Srem(BinaryOpData),
    Shl(BinaryOpData),
    Lshr(BinaryOpData),
    Ashr(BinaryOpData),
    And(BinaryOpData),
    Or(BinaryOpData),
    Xor(BinaryOpData),
    Fadd(BinaryOpData),
    Fsub(BinaryOpData),
    Fmul(BinaryOpData),
    Fdiv(BinaryOpData),
    Frem(BinaryOpData),
    Fcmp(FcmpInstData),
    Alloca(AllocaInstData),
    Load(LoadInstData),
    Store(StoreInstData),
    Gep(GepInstData),
    Call(CallInstData),
    Select(SelectInstData),
    Cast(CastOpData),
    Icmp(CmpInstData),
    Phi(PhiData),
    Fneg(FnegInstData),
    Freeze(FreezeInstData),
    VaArg(VaArgInstData),
    ExtractValue(ExtractValueInstData),
    InsertValue(InsertValueInstData),
    ExtractElement(ExtractElementInstData),
    InsertElement(InsertElementInstData),
    ShuffleVector(ShuffleVectorInstData),
    Fence(FenceInstData),
    AtomicCmpXchg(AtomicCmpXchgInstData),
    AtomicRmw(AtomicRmwInstData),
    Switch(SwitchInstData),
    IndirectBr(IndirectBrInstData),
    Invoke(InvokeInstData),
    CallBr(CallBrInstData),
    LandingPad(LandingPadInstData),
    Resume(ResumeInstData),
    CleanupPad(CleanupPadInstData),
    CatchPad(CatchPadInstData),
    CatchReturn(CatchReturnInstData),
    CleanupReturn(CleanupReturnInstData),
    CatchSwitch(CatchSwitchInstData),
    Ret(ReturnOpData),
    Br(BranchInstData),
    Unreachable(UnreachableInstData),
}

impl InstructionKindData {
    pub(crate) fn call_memory_effects<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &'ctx self,
        module: ModuleRef<'ctx, B, C>,
    ) -> Option<MemoryEffects> {
        CallBaseParts::of(module.context(), self).map(|call| call.memory_effects(module))
    }

    /// Ports `Instruction::mayReadFromMemory` and `mayWriteToMemory` together.
    pub(crate) fn memory_mod_ref<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &'ctx self,
        module: ModuleRef<'ctx, B, C>,
    ) -> ModRefInfo {
        match self {
            Self::Load(load) if load.is_unordered() => ModRefInfo::Ref,
            Self::Store(store) if store.is_unordered() => ModRefInfo::Mod,
            Self::Load(_)
            | Self::Store(_)
            | Self::VaArg(_)
            | Self::Fence(_)
            | Self::AtomicCmpXchg(_)
            | Self::AtomicRmw(_)
            | Self::CatchPad(_)
            | Self::CatchReturn(_) => ModRefInfo::ModRef,
            Self::Call(_) | Self::Invoke(_) | Self::CallBr(_) => self
                .call_memory_effects(module)
                .map_or(ModRefInfo::ModRef, MemoryEffects::aggregate_mod_ref),
            Self::Add(_)
            | Self::Sub(_)
            | Self::Mul(_)
            | Self::Udiv(_)
            | Self::Sdiv(_)
            | Self::Urem(_)
            | Self::Srem(_)
            | Self::Shl(_)
            | Self::Lshr(_)
            | Self::Ashr(_)
            | Self::And(_)
            | Self::Or(_)
            | Self::Xor(_)
            | Self::Fadd(_)
            | Self::Fsub(_)
            | Self::Fmul(_)
            | Self::Fdiv(_)
            | Self::Frem(_)
            | Self::Fcmp(_)
            | Self::Alloca(_)
            | Self::Gep(_)
            | Self::Select(_)
            | Self::Cast(_)
            | Self::Icmp(_)
            | Self::Phi(_)
            | Self::Fneg(_)
            | Self::Freeze(_)
            | Self::ExtractValue(_)
            | Self::InsertValue(_)
            | Self::ExtractElement(_)
            | Self::InsertElement(_)
            | Self::ShuffleVector(_)
            | Self::Switch(_)
            | Self::IndirectBr(_)
            | Self::LandingPad(_)
            | Self::Resume(_)
            | Self::CleanupPad(_)
            | Self::CleanupReturn(_)
            | Self::CatchSwitch(_)
            | Self::Ret(_)
            | Self::Br(_)
            | Self::Unreachable(_) => ModRefInfo::NoModRef,
        }
    }

    /// Value slots in registration order. Successor labels have their own
    /// traversal. PHI predecessor labels describe edges without using them.
    pub(super) fn operand_ids(&self) -> Vec<ValueSlot> {
        let mut slots = Vec::new();
        self.visit_operand_cells(|_| (), |cell, _| slots.push(cell.slot()));
        slots
    }

    fn require_editable_operand<P>(&self, role: OperandRole<P>) -> IrResult<()> {
        let opcode = self.opcode();
        if opcode == Opcode::GetElementPtr {
            return if matches!(role, OperandRole::GepIndex(_)) {
                Ok(())
            } else {
                Err(OperandEditError::UnsupportedRole { opcode }.into())
            };
        }
        if opcode.is_binary_op()
            || matches!(
                opcode,
                Opcode::Fneg | Opcode::Fcmp | Opcode::Load | Opcode::Store
            )
        {
            Ok(())
        } else {
            Err(OperandEditError::UnsupportedOpcode { opcode }.into())
        }
    }

    fn find_operand<P: PartialEq>(
        &self,
        wanted: OperandRole<P>,
        predecessor: impl FnMut(ValueSlot) -> P,
    ) -> Option<(u32, ValueSlot)> {
        let mut index = 0;
        let mut operand = None;
        self.visit_operand_cells(predecessor, |cell, role| {
            if role == wanted {
                operand = Some((index, cell.slot()));
            }
            index += 1;
        });
        operand
    }

    // Registration, lookup and replacement share this order. A visitor runs
    // inside the optional list borrow, so it must stay local to the crate.
    fn visit_operand_cells<P>(
        &self,
        mut predecessor: impl FnMut(ValueSlot) -> P,
        mut visit: impl FnMut(OperandCell<'_>, OperandRole<P>),
    ) {
        use OperandCell::Required;
        use OperandRole::*;

        match self {
            Self::Add(b)
            | Self::Sub(b)
            | Self::Mul(b)
            | Self::Udiv(b)
            | Self::Sdiv(b)
            | Self::Urem(b)
            | Self::Srem(b)
            | Self::Shl(b)
            | Self::Lshr(b)
            | Self::Ashr(b)
            | Self::And(b)
            | Self::Or(b)
            | Self::Xor(b)
            | Self::Fadd(b)
            | Self::Fsub(b)
            | Self::Fmul(b)
            | Self::Fdiv(b)
            | Self::Frem(b) => {
                visit(Required(&b.lhs), Left);
                visit(Required(&b.rhs), Right);
            }
            Self::Cast(c) => visit(Required(&c.src), Source),
            Self::Alloca(a) => visit_optional_operand(&a.num_elements, AllocationCount, &mut visit),
            Self::Load(l) => visit(Required(&l.ptr), Address),
            Self::Store(s) => {
                visit(Required(&s.value), StoredValue);
                visit(Required(&s.ptr), Address);
            }
            Self::Gep(g) => {
                visit(Required(&g.ptr), Address);
                for (index, cell) in g.indices.iter().enumerate() {
                    visit(Required(cell), GepIndex(index));
                }
            }
            Self::Call(c) => {
                visit_call_operand_cells(&c.callee, &c.args, &c.operand_bundles, &mut visit)
            }
            Self::Select(s) => {
                visit(Required(&s.cond), Condition);
                visit(Required(&s.true_val), TrueValue);
                visit(Required(&s.false_val), FalseValue);
            }
            Self::Icmp(c) => {
                visit(Required(&c.lhs), Left);
                visit(Required(&c.rhs), Right);
            }
            Self::Fcmp(c) => {
                visit(Required(&c.lhs), Left);
                visit(Required(&c.rhs), Right);
            }
            Self::Phi(p) => {
                for (index, (cell, block)) in p.incoming.borrow().iter().enumerate() {
                    visit(
                        Required(cell),
                        PhiIncoming {
                            predecessor: predecessor(*block),
                            index,
                        },
                    );
                }
            }
            Self::Ret(r) => visit_optional_operand(&r.value, ReturnValue, &mut visit),
            Self::Br(b) => {
                if let BranchKind::Conditional { cond, .. } = &*b.kind.borrow() {
                    visit(Required(cond), Condition);
                }
            }
            Self::Fneg(u) => visit(Required(&u.src), Source),
            Self::Freeze(u) => visit(Required(&u.src), Source),
            Self::VaArg(u) => visit(Required(&u.src), Address),
            Self::ExtractValue(e) => visit(Required(&e.aggregate), Aggregate),
            Self::InsertValue(i) => {
                visit(Required(&i.aggregate), Aggregate);
                visit(Required(&i.value), Element);
            }
            Self::ExtractElement(e) => {
                visit(Required(&e.vector), Vector);
                visit(Required(&e.index), ElementIndex);
            }
            Self::InsertElement(i) => {
                visit(Required(&i.vector), Vector);
                visit(Required(&i.value), Element);
                visit(Required(&i.index), ElementIndex);
            }
            Self::ShuffleVector(s) => {
                visit(Required(&s.lhs), Left);
                visit(Required(&s.rhs), Right);
            }
            Self::Fence(_) | Self::Unreachable(_) => {}
            Self::AtomicCmpXchg(c) => {
                visit(Required(&c.ptr), Address);
                visit(Required(&c.cmp), CompareValue);
                visit(Required(&c.new_val), ReplacementValue);
            }
            Self::AtomicRmw(r) => {
                visit(Required(&r.ptr), Address);
                visit(Required(&r.value), StoredValue);
            }
            Self::Switch(s) => {
                visit(Required(&s.cond), Condition);
                for (index, (cell, _)) in s.cases.borrow().iter().enumerate() {
                    visit(Required(cell), SwitchCase(index));
                }
            }
            Self::IndirectBr(i) => visit(Required(&i.addr), Address),
            Self::Invoke(c) => {
                visit_call_operand_cells(&c.callee, &c.args, &c.operand_bundles, &mut visit)
            }
            Self::CallBr(c) => {
                visit_call_operand_cells(&c.callee, &c.args, &c.operand_bundles, &mut visit)
            }
            Self::LandingPad(l) => {
                for (index, (_, cell)) in l.clauses.borrow().iter().enumerate() {
                    visit(Required(cell), LandingPadClause(index));
                }
            }
            Self::Resume(r) => visit(Required(&r.value), Source),
            Self::CleanupPad(p) => visit_pad_operand_cells(&p.parent_pad, &p.args, &mut visit),
            Self::CatchPad(p) => visit_pad_operand_cells(&p.parent_pad, &p.args, &mut visit),
            Self::CatchReturn(r) => visit(Required(&r.catch_pad), ParentPad),
            Self::CleanupReturn(r) => visit(Required(&r.cleanup_pad), ParentPad),
            Self::CatchSwitch(s) => visit_optional_operand(&s.parent_pad, ParentPad, &mut visit),
        }
    }

    /// The **basic-block** operands this instruction holds, in upstream's
    /// operand-index order.
    ///
    /// Upstream makes no such split: a terminator's successor is an ordinary
    /// `Use`, which is why `uselistorder label %bb` has something to permute.
    /// llvmkit keeps it separate because [`Self::operand_ids`] is the list
    /// every analysis walks and those callers assume a first-class SSA value;
    /// the edges are registered *alongside* rather than merged in.
    ///
    /// The order is not cosmetic. `BranchInst`'s constructor carries the
    /// comment "Assign in order of operand index to make use-list order
    /// predictable", and `AsmWriter::predictValueUseListOrder` breaks ties
    /// between two uses by one user on `Use::getOperandNo()`.
    ///
    /// `Phi` yields nothing, deliberately: `PHINode` keeps its incoming
    /// blocks in a hung-off array reached by `block_begin`, which is *not* a
    /// use list — a phi does not use the blocks it names.
    pub(super) fn block_operand_ids(&self) -> Vec<ValueSlot> {
        match self {
            // `BranchInst::BranchInst` assigns `[Cond, IfFalse, IfTrue]`, so
            // the false edge precedes the true one.
            Self::Br(b) => match &*b.kind.borrow() {
                BranchKind::Unconditional(target) => vec![*target],
                BranchKind::Conditional {
                    then_bb, else_bb, ..
                } => vec![*else_bb, *then_bb],
            },
            // `SwitchInst::init`: `[Cond, DefaultDest, (CaseVal, CaseDest)*]`.
            Self::Switch(s) => {
                let mut v = vec![s.default_bb.get()];
                v.extend(s.cases.borrow().iter().map(|(_, dest)| *dest));
                v
            }
            // `IndirectBrInst::init`: `[Address, Dest*]`.
            Self::IndirectBr(i) => i.destinations.borrow().clone(),
            // `InvokeInst::init` writes the tail as `[…, NormalDest,
            // UnwindDest, Callee]`.
            Self::Invoke(i) => vec![i.normal_dest.get(), i.unwind_dest.get()],
            // `CallBrInst::init` writes `[…, DefaultDest, IndirectDest*,
            // Callee]`.
            Self::CallBr(c) => {
                let mut v = vec![c.default_dest.get()];
                v.extend(c.indirect_dests.iter().map(|d| d.get()));
                v
            }
            // `CatchSwitchInst::init`: `[ParentPad, UnwindDest?, Handler*]`.
            Self::CatchSwitch(s) => {
                let mut v: Vec<ValueSlot> = s.unwind_dest.get().into_iter().collect();
                v.extend(s.handlers.borrow().iter().copied());
                v
            }
            // `CleanupReturnInst::init`: `[CleanupPad, UnwindBB?]`.
            Self::CleanupReturn(r) => r.unwind_dest.get().into_iter().collect(),
            // `CatchReturnInst::init`: `[CatchPad, BB]`.
            Self::CatchReturn(r) => vec![r.target_bb.get()],
            // Matched exhaustively on purpose: a new terminator has to declare
            // whether it names blocks, rather than defaulting to "no".
            Self::Add(_)
            | Self::Sub(_)
            | Self::Mul(_)
            | Self::Udiv(_)
            | Self::Sdiv(_)
            | Self::Urem(_)
            | Self::Srem(_)
            | Self::Shl(_)
            | Self::Lshr(_)
            | Self::Ashr(_)
            | Self::And(_)
            | Self::Or(_)
            | Self::Xor(_)
            | Self::Fadd(_)
            | Self::Fsub(_)
            | Self::Fmul(_)
            | Self::Fdiv(_)
            | Self::Frem(_)
            | Self::Cast(_)
            | Self::Alloca(_)
            | Self::Load(_)
            | Self::Store(_)
            | Self::Gep(_)
            | Self::Call(_)
            | Self::Select(_)
            | Self::Icmp(_)
            | Self::Fcmp(_)
            | Self::Phi(_)
            | Self::Ret(_)
            | Self::Fneg(_)
            | Self::Freeze(_)
            | Self::VaArg(_)
            | Self::ExtractValue(_)
            | Self::InsertValue(_)
            | Self::ExtractElement(_)
            | Self::InsertElement(_)
            | Self::ShuffleVector(_)
            | Self::Fence(_)
            | Self::AtomicCmpXchg(_)
            | Self::AtomicRmw(_)
            | Self::LandingPad(_)
            | Self::Resume(_)
            | Self::CleanupPad(_)
            | Self::CatchPad(_)
            | Self::Unreachable(_) => Vec::new(),
        }
    }
    pub(super) fn is_terminator(&self) -> bool {
        matches!(
            self,
            Self::Ret(_)
                | Self::Br(_)
                | Self::Unreachable(_)
                | Self::Switch(_)
                | Self::IndirectBr(_)
                | Self::Resume(_)
                | Self::Invoke(_)
                | Self::CallBr(_)
                | Self::CleanupReturn(_)
                | Self::CatchReturn(_)
                | Self::CatchSwitch(_)
        )
    }

    /// The opcode this payload carries. Mirrors `Instruction::getOpcode`.
    pub(super) fn opcode(&self) -> Opcode {
        match self {
            Self::Add(_) => Opcode::Add,
            Self::Sub(_) => Opcode::Sub,
            Self::Mul(_) => Opcode::Mul,
            Self::Udiv(_) => Opcode::Udiv,
            Self::Sdiv(_) => Opcode::Sdiv,
            Self::Urem(_) => Opcode::Urem,
            Self::Srem(_) => Opcode::Srem,
            Self::Shl(_) => Opcode::Shl,
            Self::Lshr(_) => Opcode::Lshr,
            Self::Ashr(_) => Opcode::Ashr,
            Self::And(_) => Opcode::And,
            Self::Or(_) => Opcode::Or,
            Self::Xor(_) => Opcode::Xor,
            Self::Fadd(_) => Opcode::Fadd,
            Self::Fsub(_) => Opcode::Fsub,
            Self::Fmul(_) => Opcode::Fmul,
            Self::Fdiv(_) => Opcode::Fdiv,
            Self::Frem(_) => Opcode::Frem,
            Self::Fcmp(_) => Opcode::Fcmp,
            Self::Alloca(_) => Opcode::Alloca,
            Self::Load(_) => Opcode::Load,
            Self::Store(_) => Opcode::Store,
            Self::Gep(_) => Opcode::GetElementPtr,
            Self::Call(_) => Opcode::Call,
            Self::Select(_) => Opcode::Select,
            Self::Cast(data) => Opcode::from(data.kind),
            Self::Icmp(_) => Opcode::Icmp,
            Self::Phi(_) => Opcode::Phi,
            Self::Fneg(_) => Opcode::Fneg,
            Self::Freeze(_) => Opcode::Freeze,
            Self::VaArg(_) => Opcode::VaArg,
            Self::ExtractValue(_) => Opcode::ExtractValue,
            Self::InsertValue(_) => Opcode::InsertValue,
            Self::ExtractElement(_) => Opcode::ExtractElement,
            Self::InsertElement(_) => Opcode::InsertElement,
            Self::ShuffleVector(_) => Opcode::ShuffleVector,
            Self::Fence(_) => Opcode::Fence,
            Self::AtomicCmpXchg(_) => Opcode::AtomicCmpXchg,
            Self::AtomicRmw(_) => Opcode::AtomicRmw,
            Self::Switch(_) => Opcode::Switch,
            Self::IndirectBr(_) => Opcode::IndirectBr,
            Self::Invoke(_) => Opcode::Invoke,
            Self::CallBr(_) => Opcode::CallBr,
            Self::LandingPad(_) => Opcode::LandingPad,
            Self::Resume(_) => Opcode::Resume,
            Self::CleanupPad(_) => Opcode::CleanupPad,
            Self::CatchPad(_) => Opcode::CatchPad,
            Self::CatchReturn(_) => Opcode::CatchReturn,
            Self::CleanupReturn(_) => Opcode::CleanupReturn,
            Self::CatchSwitch(_) => Opcode::CatchSwitch,
            Self::Ret(_) => Opcode::Ret,
            Self::Br(_) => Opcode::Br,
            Self::Unreachable(_) => Opcode::Unreachable,
        }
    }
}

// --------------------------------------------------------------------------
// Lifecycle typestate (T1 / Doctrine D1, D2)
// --------------------------------------------------------------------------

/// Sealed marker traits for [`Instruction`] lifecycle states.
///
/// Two states exist:
/// - [`state::Attached`]: the instruction lives in some basic block and
///   participates in the IR. Operand reads, type queries, RAUW, and erase
///   are all valid.
/// - [`state::Detached`]: the instruction was removed from its parent but
///   not destroyed. Operand reads still work; the instruction can be
///   reattached via [`Instruction::insert_before`] / [`Instruction::insert_after`] /
///   [`Instruction::append_to`].
///
/// Mirrors `Instruction::eraseFromParent` / `removeFromParent` /
/// `insertBefore` / `insertAfter` in `lib/IR/Instruction.cpp`. The state
/// is enforced at compile time through a `PhantomData<S>` marker so
/// use-after-erase and double-erase are *compile* errors rather than
/// runtime no-ops.
pub mod state {
    pub(super) mod sealed {
        pub trait Sealed {}
    }
    /// Sealed marker trait for instruction lifecycle states.
    pub trait InstructionState: sealed::Sealed {}

    /// The instruction is currently attached to a basic block.
    #[derive(Debug)]
    pub struct Attached(());
    /// The instruction has been removed from its parent block but not
    /// destroyed; its operand wiring is still intact.
    #[derive(Debug)]
    pub struct Detached(());

    impl sealed::Sealed for Attached {}
    impl sealed::Sealed for Detached {}
    impl InstructionState for Attached {}
    impl InstructionState for Detached {}
}

// --------------------------------------------------------------------------
// Public handles
// --------------------------------------------------------------------------

/// Type-erased instruction handle. Mirrors `Instruction *` in C++ ---
/// every concrete instruction (`Add`, `Mul`, `Ret`, ...) widens to this
/// shape. Use [`Instruction::kind`] /
/// [`Instruction::terminator_kind`] for read-only inspection.
///
/// The `S: InstructionState` parameter pins the lifecycle state at compile
/// time (Doctrine D1). Defaults to [`state::Attached`] so existing call
/// sites that build via the IrBuilder do not need to spell the state.
/// `Instruction` is intentionally **`!Copy` and `!Clone`** (Doctrine D2):
/// methods that consume the lifecycle (`erase_from_parent`,
/// `detach_from_parent`, `replace_all_uses_with`) take `self` by value,
/// and the compiler then prevents use-after-erase. Per-opcode handles expose
/// [`InstructionView`] for read-only inspection; lifecycle mutation requires
/// a builder-produced [`Instruction`] or [`crate::iter::BlockCursor`].
pub struct Instruction<'ctx, S: state::InstructionState, B: ModuleBrand> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B>,
    ty: TypeSlot,
    pub(super) _state: core::marker::PhantomData<S>,
}
/// Copyable read-only instruction view. This is the rediscovery shape for
/// copyable containers such as basic blocks and use-lists; it exposes
/// inspection, metadata, naming, and operand access without lifecycle
/// mutation capabilities.
///
/// `C` is the [`Capability`] (D8): a view reached from an unverified module
/// is [`Mutable`] and keeps the naming setters. Metadata and debug records
/// require a writer. A view from a verified module or read-only pass is
/// [`ReadOnly`](crate::ReadOnly), and has none of them.
#[derive(Branded)]
pub struct InstructionView<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

/// A retained operand occurrence for [`crate::FnPatch::replace_operand_erased`].
/// Created by [`Classified::operand_target`]. This owns the identities and
/// a weak revision marker, so it can leave a pass read without borrowing IR.
/// The editor checks availability in the current function.
#[derive(Branded)]
#[branded(Clone, Debug)]
pub struct OperandTarget<B: ModuleBrand> {
    observed: ObservedOperand<B>,
    role: OperandRole<BlockId<Dyn, B>>,
}

/// A predecessor's contribution to a PHI, including all its parallel edges.
/// Created by [`PhiKind::incoming_target`] for
/// [`crate::FnPatch::replace_phi_incoming_erased`].
#[derive(Branded)]
#[branded(Clone, Debug)]
pub struct PhiIncomingTarget<B: ModuleBrand> {
    observed: ObservedOperand<B>,
    predecessor: BlockId<Dyn, B>,
    first: usize,
}

#[derive(Branded)]
#[branded(Clone, Debug)]
struct ObservedOperand<B: ModuleBrand> {
    user: ValueId<B>,
    block: BlockId<Dyn, B>,
    expected: ValueId<B>,
    revision: Weak<()>,
    dependencies: TargetDependencies<B>,
}

impl<B: ModuleBrand> ObservedOperand<B> {
    /// A fresh read of a live user. An earlier Use is only a snapshot of
    /// the two endpoints and cannot supply this revision.
    fn capture<'ctx, C: Capability>(
        user: InstructionView<'ctx, B, C>,
        expected: ValueId<B>,
    ) -> IrResult<Self> {
        Ok(Self {
            user: user.to_erased().id(),
            block: user
                .stored_parent()
                .ok_or(IrError::InstructionHasNoParent)?,
            expected,
            revision: user.data().observe_match(),
            dependencies: TargetDependencies::capture(user)?,
        })
    }

    fn admit<'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
        stale: impl Into<IrError> + Copy,
    ) -> IrResult<InstructionView<'ctx, B, C>> {
        // Only a classified instruction minted the target. A slot never
        // changes its opcode or becomes another definition after erasure.
        let id = self.user.slot_in(module)?;
        let view = InstructionView::from_parts(id, module);
        let block = view
            .stored_parent()
            .ok_or(IrError::InstructionHasNoParent)?;
        if self.revision.strong_count() == 0 || block != self.block {
            return Err(stale.into());
        }
        self.dependencies.admit(module, stale)?;
        Ok(view)
    }
}

impl<B: ModuleBrand> OperandTarget<B> {
    /// Include the matched computation, its placement and its transitive
    /// premises. The editor admits these together with this occurrence.
    #[must_use]
    pub fn depending_on(mut self, other: ComputationTarget<B>) -> Self {
        self.observed.dependencies.include(other);
        self
    }

    /// Retain the analysis revision from this verified read. A later write
    /// expires this premise even if the user and operand remain unchanged.
    pub fn with_analysis(mut self, read: VerifiedRead<'_, B>) -> IrResult<Self> {
        self.observed.dependencies.attach_analysis(
            self.observed.user,
            read,
            OperandEditError::StaleUse,
        )?;
        Ok(self)
    }

    /// Rebuild the transient use for the dominance query after checking
    /// the user, its revision, and the precise occurrence.
    pub(super) fn admit<'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<CurrentOperand<'ctx, B, C>> {
        let user = self.observed.admit(module, OperandEditError::StaleUse)?;
        let old = self.observed.expected.resolve_checked(module)?;
        let (index, slot) = user
            .data()
            .kind
            .find_operand(self.role, |block| BlockId::from_raw(module.id(), block))
            .ok_or(OperandEditError::StaleUse)?;
        if slot != old.slot_trusting_same_module() {
            return Err(OperandEditError::StaleUse.into());
        }
        Ok(CurrentOperand {
            user,
            edge: Use::new(user, old, self.role, index),
        })
    }
}

pub(super) struct CurrentOperand<'ctx, B: ModuleBrand, C: Capability> {
    pub(super) user: InstructionView<'ctx, B, C>,
    pub(super) edge: Use<'ctx, B, C>,
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> PhiKind<'ctx, B, C> {
    /// Observe the current incoming value supplied by `predecessor`. Every
    /// parallel occurrence must carry `expected`. The observation includes
    /// the first matching incoming index and the PHI's current parent.
    pub fn incoming_target(
        &self,
        predecessor: BlockId<Dyn, B>,
        expected: ValueId<B>,
    ) -> IrResult<PhiIncomingTarget<B>> {
        let user = self.as_view();
        let module = user.module;
        module.require_live(user.id)?;
        let pred = predecessor.slot_in(module)?;
        let old = expected.slot_in(module)?;
        let InstructionKindData::Phi(data) = &user.data().kind else {
            return Err(PhiEditError::StaleIncomingValue.into());
        };
        let incoming = data.incoming.borrow();
        let mut matches = incoming
            .iter()
            .enumerate()
            .filter(|(_, (_, block))| *block == pred);
        let (first, (value, _)) = matches.next().ok_or(PhiEditError::MissingPredecessor)?;
        if value.get() != old || matches.any(|(_, (value, _))| value.get() != old) {
            return Err(PhiEditError::StaleIncomingValue.into());
        }
        Ok(PhiIncomingTarget {
            observed: ObservedOperand::capture(user, expected)?,
            predecessor,
            first,
        })
    }
}

impl<B: ModuleBrand> PhiIncomingTarget<B> {
    /// Include the matched computation, its placement and its transitive
    /// premises. The editor admits these together with this occurrence.
    #[must_use]
    pub fn depending_on(mut self, other: ComputationTarget<B>) -> Self {
        self.observed.dependencies.include(other);
        self
    }

    /// Retain the analysis revision from this verified read. A later write
    /// expires this premise even if the user and operand remain unchanged.
    pub fn with_analysis(mut self, read: VerifiedRead<'_, B>) -> IrResult<Self> {
        self.observed.dependencies.attach_analysis(
            self.observed.user,
            read,
            PhiEditError::StaleIncomingValue,
        )?;
        Ok(self)
    }

    pub(super) fn admit<'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<InstructionView<'ctx, B, C>> {
        self.observed
            .admit(module, PhiEditError::StaleIncomingValue)
    }

    pub(super) fn predecessor(&self) -> BlockId<Dyn, B> {
        self.predecessor
    }

    pub(super) fn expected(&self) -> ValueId<B> {
        self.observed.expected
    }

    pub(super) fn first_index(&self) -> usize {
        self.first
    }
}

/// Owned expectations for a computation, usable across a read/edit boundary.
/// Captures the instruction, its direct operands, flags, predicate, metadata
/// attachments, debug records, reachable metadata, containing function and immediate
/// neighbours. This confers neither availability nor permission to speculate.
/// Attach facts about other computations with [`Self::depending_on`] and
/// analysis premises with [`Self::with_analysis`].
#[derive(Branded)]
#[branded(Clone, Debug)]
pub struct ComputationTarget<B: ModuleBrand> {
    matched: ComputationMatch<B>,
    dependencies: TargetDependencies<B>,
}

#[derive(Branded)]
#[branded(Clone, Debug)]
pub(super) struct TargetDependencies<B: ModuleBrand> {
    entries: Vec<TargetDependency<B>>,
}

#[derive(Branded)]
#[branded(Clone, Debug)]
struct ComputationMatch<B: ModuleBrand> {
    source: ValueId<B>,
    placement: ComputationPlacement,
    observed: Weak<()>,
}

#[derive(Branded)]
#[branded(Clone, Debug)]
enum TargetDependency<B: ModuleBrand> {
    Computation(ComputationMatch<B>),
    Attachments(Vec<Weak<()>>),
    Analysis(ModuleId, AnalysisRevision),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ComputationPlacement {
    function: ValueSlot,
    block: ValueSlot,
    previous: Option<ValueSlot>,
    next: Option<ValueSlot>,
}

impl<B: ModuleBrand, C: Capability> InstructionView<'_, B, C> {
    /// A metadata node can change through its own uses while the
    /// instruction's attachment and debug record slots stay the same.
    fn observe_attachments(self) -> IrResult<Vec<Weak<()>>> {
        let data = self.data();
        let attachments = data.metadata();
        let records = data.debug_records.borrow();
        if attachments.is_empty() && records.is_empty() {
            return Ok(Vec::new());
        }
        let store = self.module.module().metadata_store();
        store.observe_instruction_metadata(&attachments, &records)
    }
}

impl<B: ModuleBrand> TargetDependencies<B> {
    pub(super) fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn capture<C: Capability>(user: InstructionView<'_, B, C>) -> IrResult<Self> {
        let mut dependencies = Self::new();
        let markers = user.observe_attachments()?;
        if !markers.is_empty() {
            dependencies
                .entries
                .push(TargetDependency::Attachments(markers));
        }
        Ok(dependencies)
    }

    pub(super) fn include(&mut self, other: ComputationTarget<B>) {
        // Flatten chains so validation and drop do not recurse on IR depth.
        self.entries
            .push(TargetDependency::Computation(other.matched));
        self.entries.extend(other.dependencies.entries);
    }

    fn attach_analysis(
        &mut self,
        subject: ValueId<B>,
        read: VerifiedRead<'_, B>,
        stale: impl Into<IrError>,
    ) -> IrResult<()> {
        read.module().resolve(subject)?;
        self.include_analysis(read, stale)
    }

    pub(super) fn include_analysis(
        &mut self,
        read: VerifiedRead<'_, B>,
        stale: impl Into<IrError>,
    ) -> IrResult<()> {
        let module = read.module();
        if !module.matches_analysis_revision(read.revision()) {
            return Err(stale.into());
        }
        self.entries
            .push(TargetDependency::Analysis(module.id(), read.revision()));
        Ok(())
    }

    pub(super) fn admit<C: Capability>(
        &self,
        module: ModuleRef<'_, B, C>,
        stale: impl Into<IrError> + Copy,
    ) -> IrResult<()> {
        for dependency in &self.entries {
            let current = match dependency {
                TargetDependency::Computation(matched) => {
                    matched.admit(module, stale)?;
                    continue;
                }
                TargetDependency::Attachments(markers) => {
                    markers.iter().all(|marker| marker.strong_count() != 0)
                }
                TargetDependency::Analysis(owner, revision) => {
                    // Plans can acquire premises before naming any values.
                    // Distinct dynamic modules can share the same revision.
                    module.id() == *owner && module.as_view().matches_analysis_revision(*revision)
                }
            };
            if !current {
                return Err(stale.into());
            }
        }
        Ok(())
    }
}

impl<B: ModuleBrand> ComputationTarget<B> {
    /// Require another owned match, including its transitive dependencies.
    /// The editor checks both matches against the same owner at application.
    #[must_use]
    pub fn depending_on(mut self, other: Self) -> Self {
        self.dependencies.include(other);
        self
    }

    /// Require the IR revision of the verified read that supplied an
    /// analysis premise. Call this during that read. A subsequent change
    /// to the module's analysis key expires this target, even if the
    /// instruction itself remains unchanged. This covers IR dependencies,
    /// not changes to external analysis configuration.
    pub fn with_analysis(mut self, read: VerifiedRead<'_, B>) -> IrResult<Self> {
        self.dependencies.attach_analysis(
            self.matched.source,
            read,
            InstructionCloneError::StaleTarget,
        )?;
        Ok(self)
    }

    pub(super) fn admit<'m, C: Capability>(
        &self,
        module: ModuleRef<'m, B, C>,
    ) -> IrResult<ComputationInstruction<'m, B, C>> {
        let source = self
            .matched
            .admit(module, InstructionCloneError::StaleTarget)?;
        self.dependencies
            .admit(module, InstructionCloneError::StaleTarget)?;
        Ok(source)
    }

    /// Keep the already checked parent slot for immediate positioning.
    pub(super) fn admit_with_block<'m, C: Capability>(
        &self,
        module: ModuleRef<'m, B, C>,
    ) -> IrResult<(ComputationInstruction<'m, B, C>, ValueSlot)> {
        Ok((self.admit(module)?, self.matched.placement.block))
    }
}

impl<B: ModuleBrand> ComputationMatch<B> {
    fn admit<'m, C: Capability>(
        &self,
        module: ModuleRef<'m, B, C>,
        stale: impl Into<IrError>,
    ) -> IrResult<ComputationInstruction<'m, B, C>> {
        let value = self.source.resolve_checked(module)?;
        let view = InstructionView::from_parts(value.slot_trusting_same_module(), module);
        // Only a classified computation can mint the target. An opcode
        // change must retire the identity. No second opcode refinement.
        let source = ComputationInstruction { view };
        if self.observed.strong_count() == 0 || source.placement()? != self.placement {
            return Err(stale.into());
        }
        Ok(source)
    }
}

/// An instruction whose opcode supports computation cloning.
#[derive(Branded)]
pub struct ComputationInstruction<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    view: InstructionView<'ctx, B, C>,
}

impl<'ctx, B: ModuleBrand, C: Capability> ComputationInstruction<'ctx, B, C> {
    /// Retain the match without retaining a view, a writer or a position proof.
    /// The first observation of an instruction or attached metadata node
    /// allocates a marker shared until that item changes.
    pub fn edit_target(self) -> IrResult<ComputationTarget<B>> {
        Self::capture_match(self.view)
    }

    // Called after classification has established a cloneable computation.
    pub(super) fn capture_match(
        view: InstructionView<'ctx, B, C>,
    ) -> IrResult<ComputationTarget<B>> {
        let source = Self { view };
        view.module.require_live(view.id)?;
        let data = view.data();
        let matched = ComputationMatch {
            source: view.to_erased().id(),
            placement: source.placement()?,
            observed: data.observe_computation(),
        };
        Ok(ComputationTarget {
            matched,
            dependencies: TargetDependencies::capture(view)?,
        })
    }

    fn placement(self) -> IrResult<ComputationPlacement> {
        let block = self
            .view
            .parent_slot()
            .ok_or(IrError::InstructionHasNoParent)?;
        let ValueKindData::BasicBlock(data) = &self.view.module.value_data(block).kind else {
            return Err(IrError::InstructionHasNoParent);
        };
        let function = data
            .parent_id()
            .ok_or(crate::BlockError::BlockNotInFunction)?;
        let list = data.instructions.borrow();
        if !list.contains(self.view.id) {
            return Err(IrError::InstructionHasNoParent);
        }
        data.observe_placement();
        Ok(ComputationPlacement {
            function,
            block,
            previous: list.prev(self.view.id),
            next: list.next(self.view.id),
        })
    }

    /// The classified instruction.
    pub fn instruction(self) -> InstructionView<'ctx, B, C> {
        self.view
    }
}

/// An instruction together with the block it was in when this value was made
/// — what the entries that insert or move relative to an instruction take,
/// so "this instruction was never in a block" cannot reach them (D1).
///
/// [`InstructionView::placed`] and [`Instruction::placed`] check the
/// current placement. A block walk observes placement directly.
///
/// The instruction can move after this witness is made. On use, a detached
/// anchor is refused with [`IrError::InstructionHasNoParent`] and a moved
/// anchor with [`crate::BlockError::AnchorNotInBlock`].
///
/// No upstream counterpart: `Instruction *` carries a `Parent` pointer that
/// upstream's callers dereference without asking.
///
/// `C` is the capability of the wrapped view. The entries that take a witness
/// accept one of any capability: naming an anchor is not mutating it.
#[derive(Branded)]
pub struct PlacedInstruction<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    view: InstructionView<'ctx, B, C>,
    block: BlockId<Dyn, B>,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for PlacedInstruction<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> PlacedInstruction<'ctx, B, C> {
    /// Crate-internal: mint for a caller that already holds the block this
    /// instruction is in.
    #[inline]
    pub(crate) fn in_block(view: InstructionView<'ctx, B, C>, block: BlockId<Dyn, B>) -> Self {
        Self { view, block }
    }

    /// Admission uses both halves of the observation. Moving an instruction
    /// into a different block cannot redirect an outstanding insertion there.
    pub(super) fn admit(self, module: ModuleRef<'ctx, B>) -> IrResult<(ValueSlot, ValueSlot)> {
        let id = self.view.slot_in(module.id())?;
        let current = self
            .view
            .parent_slot()
            .ok_or(IrError::InstructionHasNoParent)?;
        let expected = self
            .block
            .resolve_checked(module)?
            .to_block::<Unterminated>();
        if current != expected.slot_trusting_same_module() || !expected.holds_instruction(id) {
            return Err(crate::BlockError::AnchorNotInBlock.into());
        }
        Ok((id, current))
    }

    /// The instruction itself.
    #[inline]
    pub fn instruction(self) -> InstructionView<'ctx, B, C> {
        self.view
    }

    /// The block the instruction was in when this value was made.
    #[inline]
    pub fn block(self) -> BlockId<Dyn, B> {
        self.block
    }
}

/// A branch or switch observed in a block.
///
/// CFG editors check that it is still the current terminator before replacing it.
#[derive(Branded)]
pub struct ReplaceableTerminator<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    placed: PlacedInstruction<'ctx, B, C>,
}

pub(super) struct TerminatorMatch {
    payload: Weak<()>,
    attachments: Vec<Weak<()>>,
}

impl TerminatorMatch {
    pub(super) fn is_current(&self) -> bool {
        self.payload.strong_count() != 0
            && self
                .attachments
                .iter()
                .all(|marker| marker.strong_count() != 0)
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> ReplaceableTerminator<'ctx, B, C> {
    /// Retain the payload and the metadata transferred to the replacement.
    /// A stale view or an unresolved node cannot supply a valid match.
    pub(super) fn observe_match(self) -> Option<TerminatorMatch> {
        let instruction = self.placed.instruction();
        let data = instruction.live_data().ok()?;
        Some(TerminatorMatch {
            payload: data.observe_match(),
            attachments: instruction.observe_attachments().ok()?,
        })
    }

    /// The observed terminator and its placement.
    pub fn placed(self) -> PlacedInstruction<'ctx, B, C> {
        self.placed
    }
}

// Hand-rolled trait impls so that consumers do not have to spell `S`
// bounds at every match position, and so that `Instruction` is
// definitively neither `Clone` nor `Copy`.
impl<'ctx, S: state::InstructionState, B: ModuleBrand> core::fmt::Debug
    for Instruction<'ctx, S, B>
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Instruction")
            .field("id", &self.id)
            .field("ty", &self.ty)
            .finish()
    }
}
impl<'ctx, S: state::InstructionState, B: ModuleBrand> PartialEq for Instruction<'ctx, S, B> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, S: state::InstructionState, B: ModuleBrand> Eq for Instruction<'ctx, S, B> {}
impl<'ctx, S: state::InstructionState, B: ModuleBrand> core::hash::Hash
    for Instruction<'ctx, S, B>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

impl<'ctx, S: state::InstructionState, B: ModuleBrand + 'ctx> Instruction<'ctx, S, B> {
    /// Widen to the erased [`Value`] handle. Read-only access; safe in
    /// either lifecycle state.
    ///
    /// Borrows rather than consumes: this handle is deliberately not
    /// `Copy`, and widening does not spend it.
    #[inline]
    pub fn to_erased(&self) -> Value<'ctx, B> {
        self.as_view().to_erased()
    }

    /// The unchecked door for this linear handle: its erased value's
    /// [`ValueSlotAccess::slot_trusting_same_module`], for a read that stays
    /// inside this instruction's module. No public route hands out the bare
    /// slot; reach a storable id through `to_erased().id()` (a value-defining
    /// instruction) or the per-opcode handle's `id()`.
    #[inline]
    pub(crate) fn slot_trusting_same_module(&self) -> ValueSlot {
        self.to_erased().slot_trusting_same_module()
    }

    /// Return the copyable read-only view for this instruction.
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B> {
        InstructionView {
            id: self.id,
            module: self.module,
            ty: self.ty,
        }
    }

    /// Borrow the storage payload.
    fn data(&self) -> &'ctx InstructionData {
        self.as_view().data()
    }

    /// Owning module reference.
    #[inline]
    pub fn module(&self) -> ModuleView<'ctx, B> {
        self.as_view().module()
    }

    /// Result type. `void` for terminators and stores.
    #[inline]
    pub fn ty(&self) -> Type<'ctx, B> {
        self.as_view().ty()
    }

    /// Optional textual name. Mirrors `Value::getName`.
    #[inline]
    pub fn name(&self) -> Option<String> {
        self.as_view().name()
    }

    /// Snapshot the attachments of this live instruction. An earlier
    /// snapshot retains its IDs even after the instruction is retired.
    pub fn metadata(&self) -> IrResult<MetadataAttachmentSet<B>> {
        self.as_view().metadata()
    }

    /// Debug records attached ahead of this instruction, in attachment order.
    /// See [`InstructionView::debug_records`].
    pub fn debug_records(
        &self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = DebugRecord<B>> + DoubleEndedIterator + FusedIterator + use<S, B>,
    > {
        self.as_view().debug_records()
    }

    /// Set the textual name. [`crate::Value::set_name`] on this instruction.
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidValueName`] for a name `Value::setNameImpl` asserts
    /// against — a `void` instruction refuses any non-empty name; the
    /// instruction keeps its name.
    ///
    /// A foreign layout token or retired value is refused before mutation.
    #[inline]
    pub fn set_name<Name>(&self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        self.as_view().set_name(key, name)
    }

    /// Clear the textual name.
    #[inline]
    pub fn clear_name(&self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        self.as_view().clear_name(key)
    }

    /// Read-only opcode discriminator for non-terminator opcodes.
    /// Returns `None` if the instruction is a terminator (use
    /// [`Self::terminator_kind`] for those).
    pub fn kind(&self) -> Option<InstructionKind<'ctx, B>> {
        self.as_view().kind()
    }

    /// Read-only opcode discriminator for terminators.
    pub fn terminator_kind(&self) -> Option<TerminatorKind<'ctx, B>> {
        self.as_view().terminator_kind()
    }

    /// Total opcode classification. See [`InstructionView::classify`].
    #[inline]
    pub fn classify(&self) -> Classified<'ctx, B> {
        self.as_view().classify()
    }

    /// `true` if this instruction is a terminator (`ret`, `br`, ...).
    #[inline]
    pub fn is_terminator(&self) -> bool {
        self.as_view().is_terminator()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> InstructionView<'ctx, B, C> {
    /// Construct a read-only view from raw parts.
    #[inline]
    pub(super) fn from_parts<M>(id: ValueSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        let module = module.into();
        let data = module.value_data(id);
        Self {
            id,
            module,
            ty: data.ty,
        }
    }

    /// Widen to the erased [`Value`] handle, at the view's capability.
    ///
    /// The view is `Copy`, so it stays usable afterwards; the
    /// [`IsValue::as_erased`] form is also available on this type.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// Borrow the storage payload.
    fn data(&self) -> &'ctx InstructionData {
        match &self.to_erased().data().kind {
            ValueKindData::Instruction(i) => i,
            _ => unreachable!("InstructionView invariant: kind is Instruction"),
        }
    }

    /// Historical opcodes survive erasure. Only a live instruction can
    /// yield a new placement, clone or edit handle.
    #[inline]
    fn live_data(&self) -> IrResult<&'ctx InstructionData> {
        self.module.module().require_coherent()?;
        let instruction = self.data();
        if instruction.is_erased() {
            return Err(IrError::ErasedValueId);
        }
        Ok(instruction)
    }

    /// Re-admit a retained call-site handle before consulting the payload.
    /// The caller has already checked any independent inputs. There is no
    /// downstream callback or fallible work after publication starts.
    pub(super) fn publish_call_property(
        self,
        layout: &mut LayoutToken<'ctx, B>,
        write: impl FnOnce(&PendingSemanticEdit<'_>),
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        layout.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        let edit = layout.publication_authority().begin_semantic_edit()?;
        self.data().invalidate_match();
        write(&edit);
        edit.complete();
        Ok(())
    }

    /// Owning module reference.
    #[inline]
    pub fn module(&self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.module.module())
    }

    /// Result type, at the view's capability. `void` for terminators and
    /// stores.
    #[inline]
    pub fn ty(&self) -> Type<'ctx, B, C> {
        Type::new(self.ty, self.module)
    }

    /// Optional textual name. Mirrors `Value::getName`.
    #[inline]
    pub fn name(&self) -> Option<String> {
        self.to_erased().name()
    }

    /// Snapshot the attachments of this live instruction. An earlier
    /// snapshot retains its IDs even after the instruction is retired.
    pub fn metadata(&self) -> IrResult<MetadataAttachmentSet<B>> {
        Ok(MetadataAttachmentSet::from_stored(
            &self.live_data()?.metadata.borrow(),
        ))
    }

    /// Crate-internal: the stored attachment set, for the printer and the
    /// verifier, which already work inside the owning module.
    pub(crate) fn metadata_stored(
        &self,
    ) -> core::cell::Ref<'ctx, MetadataAttachmentSet<StoredBrand>> {
        self.data().metadata.borrow()
    }

    /// Debug records attached ahead of this instruction, in attachment order.
    ///
    /// Takes an owned snapshot with the same admission errors as
    /// [`metadata`](Self::metadata). Records already captured remain
    /// historical even if a later edit transfers their attachment.
    pub fn debug_records(
        &self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = DebugRecord<B>> + DoubleEndedIterator + FusedIterator + use<B, C>,
    > {
        let records = self.live_data()?.debug_records.borrow().clone();
        Ok(records
            .into_iter()
            .map(|record| DebugRecord::from_stored(&record)))
    }

    /// Crate-internal: the stored debug records, for the printer, which already
    /// works inside the owning module.
    pub(crate) fn debug_records_stored(&self) -> core::cell::Ref<'ctx, [DebugRecord<StoredBrand>]> {
        core::cell::Ref::map(self.data().debug_records.borrow(), Vec::as_slice)
    }

    /// Set the textual name. [`crate::Value::set_name`] on this instruction.
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidValueName`] for a name `Value::setNameImpl` asserts
    /// against — a `void` instruction refuses any non-empty name; the
    /// instruction keeps its name.
    ///
    /// A foreign layout token or retired value is refused before mutation.
    #[inline]
    pub fn set_name<Name>(&self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.to_erased().set_name(key, name)
    }

    /// Clear the textual name.
    #[inline]
    pub fn clear_name(&self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()>
    where
        C: CanMutate,
    {
        self.to_erased().clear_name(key)
    }

    /// Containing basic block label, or `None` for a live detached
    /// instruction. Returns [`IrError::ErasedValueId`] for a retired
    /// instruction and [`IrError::MutationInterrupted`] when its owner
    /// cannot be observed.
    pub fn parent(&self) -> IrResult<Option<BlockId<Dyn, B>>> {
        Ok(self.parent_id(self.live_data()?))
    }

    /// The enclosing operation already admitted this instruction.
    pub(super) fn stored_parent(&self) -> Option<BlockId<Dyn, B>> {
        self.parent_id(self.data())
    }

    fn parent_id(&self, data: &InstructionData) -> Option<BlockId<Dyn, B>> {
        data.parent
            .get()
            .map(|slot| BlockId::from_raw(self.module.id(), slot))
    }

    /// Crate-internal: the containing block's slot in this instruction's own
    /// module — the slot-level twin of [`Self::parent`] for the crate's own
    /// CFG reads, which would otherwise mint an id only to strip it again.
    #[inline]
    pub(crate) fn parent_slot(&self) -> Option<ValueSlot> {
        self.data().parent.get()
    }

    /// A standalone removal must keep the records at their current position.
    /// LLVM can use a trailing block marker. Here an admitted instruction
    /// with records needs a successor, which compound replacements can supply.
    pub(super) fn require_debug_record_destination(&self, parent: ValueSlot) -> IrResult<()> {
        if self.data().debug_records.borrow().is_empty() {
            return Ok(());
        }
        let ValueKindData::BasicBlock(block) = &self.module.value_data(parent).kind else {
            unreachable!("an admitted instruction's parent is a basic block");
        };
        if block.instructions.borrow().last() == Some(self.id) {
            return Err(IrError::TrailingDebugRecords);
        }
        Ok(())
    }

    /// This instruction paired with its block, for the entries that insert or
    /// move relative to it. Returns [`None`] without a parent or while
    /// the owner is interrupted.
    ///
    /// The one checked mint of [`PlacedInstruction`]; read its docs for what
    /// the witness does and does not prove.
    #[inline]
    pub fn placed(&self) -> Option<PlacedInstruction<'ctx, B, C>> {
        let block = self.parent().ok()??;
        Some(PlacedInstruction::in_block(*self, block))
    }

    pub(crate) fn call_memory_effects(&self) -> Option<MemoryEffects> {
        self.data().kind.call_memory_effects(self.module)
    }

    pub(crate) fn call_parts(&self) -> Option<CallBaseParts<'ctx>> {
        CallBaseParts::of(self.module.context(), &self.data().kind)
    }

    pub(crate) fn called_intrinsic(&self) -> Option<IntrinsicId> {
        self.call_parts()?
            .called_function(self.module)?
            .intrinsic_id()
    }

    pub(crate) fn memory_mod_ref(&self) -> ModRefInfo {
        self.data().kind.memory_mod_ref(self.module)
    }

    /// This instruction's opcode. Ports `Instruction::getOpcode`.
    ///
    /// Total, and independent of [`Self::kind`] / [`Self::terminator_kind`]:
    /// those two hand back typed handles and split at the terminator boundary,
    /// which is the right shape for *acting* on an instruction but forces a
    /// caller who only wants to name the opcode through a two-step match.
    #[inline]
    pub fn opcode(&self) -> Opcode {
        self.data().kind.opcode()
    }

    /// An ordinary instruction cannot be inserted before a PHI or pad.
    /// The callbr landing-pad intrinsic additionally must be first in
    /// its block, as specified by LLVM's `visitIntrinsicCall`.
    pub(super) fn requires_block_prefix(&self) -> bool {
        let kind = &self.data().kind;
        let opcode = kind.opcode();
        opcode == Opcode::Phi
            || opcode.is_eh_pad()
            || matches!(kind, InstructionKindData::Call(call)
                if CallBaseParts::of_call(self.module.context(), call)
                    .intrinsic_id(self.module)
                    .is_some_and(IntrinsicId::requires_first_instruction))
    }

    pub(super) fn is_must_tail_call(&self) -> bool {
        matches!(&self.data().kind, InstructionKindData::Call(call) if call.is_must_tail())
    }

    /// Read-only opcode discriminator for non-terminator opcodes.
    /// Returns `None` if the instruction is a terminator (use
    /// [`Self::terminator_kind`] for those).
    pub fn kind(&self) -> Option<InstructionKind<'ctx, B, C>> {
        let module = self.module;
        let id = self.id;
        let ty = self.ty;
        match &self.data().kind {
            InstructionKindData::Add(operands) => Some(InstructionKind::Add(AddKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Sub(operands) => Some(InstructionKind::Sub(SubKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Mul(operands) => Some(InstructionKind::Mul(MulKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Udiv(operands) => Some(InstructionKind::Udiv(UdivKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Sdiv(operands) => Some(InstructionKind::Sdiv(SdivKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Urem(operands) => Some(InstructionKind::Urem(UremKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Srem(operands) => Some(InstructionKind::Srem(SremKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Shl(operands) => Some(InstructionKind::Shl(ShlKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Lshr(operands) => Some(InstructionKind::Lshr(LshrKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Ashr(operands) => Some(InstructionKind::Ashr(AshrKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::And(operands) => Some(InstructionKind::And(AndKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Or(operands) => Some(InstructionKind::Or(OrKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Xor(operands) => Some(InstructionKind::Xor(XorKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Fadd(operands) => Some(InstructionKind::Fadd(FaddKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Fsub(operands) => Some(InstructionKind::Fsub(FsubKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Fmul(operands) => Some(InstructionKind::Fmul(FmulKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Fdiv(operands) => Some(InstructionKind::Fdiv(FdivKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Frem(operands) => Some(InstructionKind::Frem(FremKind::classify(
                id, module, ty, operands,
            ))),
            InstructionKindData::Fcmp(payload) => Some(InstructionKind::Fcmp(FcmpKind::classify(
                id, module, ty, payload,
            ))),
            InstructionKindData::Alloca(_) => Some(InstructionKind::Alloca(AllocaInst::from_raw(
                id, module, ty,
            ))),
            InstructionKindData::Load(_) => {
                Some(InstructionKind::Load(LoadInst::from_raw(id, module, ty)))
            }
            InstructionKindData::Call(_) => {
                Some(InstructionKind::Call(CallInst::from_raw(id, module, ty)))
            }
            InstructionKindData::Select(_) => Some(InstructionKind::Select(SelectInst::from_raw(
                id, module, ty,
            ))),
            InstructionKindData::Store(_) => {
                Some(InstructionKind::Store(StoreInst::from_raw(id, module, ty)))
            }
            InstructionKindData::Gep(_) => {
                Some(InstructionKind::Gep(GepInst::from_raw(id, module, ty)))
            }
            InstructionKindData::Cast(c) => {
                let cast = match c.kind {
                    CastOpcode::Trunc => CastKind::Trunc(TruncInst::from_raw(id, module, ty)),
                    CastOpcode::Zext => CastKind::Zext(ZextInst::from_raw(id, module, ty)),
                    CastOpcode::Sext => CastKind::Sext(SextInst::from_raw(id, module, ty)),
                    CastOpcode::FpTrunc => CastKind::FpTrunc(FpTruncInst::from_raw(id, module, ty)),
                    CastOpcode::FpExt => CastKind::FpExt(FpExtInst::from_raw(id, module, ty)),
                    CastOpcode::FpToUi => CastKind::FpToUi(FpToUiInst::from_raw(id, module, ty)),
                    CastOpcode::FpToSi => CastKind::FpToSi(FpToSiInst::from_raw(id, module, ty)),
                    CastOpcode::UiToFp => CastKind::UiToFp(UiToFpInst::from_raw(id, module, ty)),
                    CastOpcode::SiToFp => CastKind::SiToFp(SiToFpInst::from_raw(id, module, ty)),
                    CastOpcode::PtrToAddr => {
                        CastKind::PtrToAddr(PtrToAddrInst::from_raw(id, module, ty))
                    }
                    CastOpcode::PtrToInt => {
                        CastKind::PtrToInt(PtrToIntInst::from_raw(id, module, ty))
                    }
                    CastOpcode::IntToPtr => {
                        CastKind::IntToPtr(IntToPtrInst::from_raw(id, module, ty))
                    }
                    CastOpcode::BitCast => CastKind::BitCast(BitCastInst::from_raw(id, module, ty)),
                    CastOpcode::AddrSpaceCast => {
                        CastKind::AddrSpaceCast(AddrSpaceCastInst::from_raw(id, module, ty))
                    }
                };
                Some(InstructionKind::Cast(cast))
            }
            InstructionKindData::Icmp(payload) => Some(InstructionKind::Icmp(IcmpKind::classify(
                id, module, ty, payload,
            ))),
            InstructionKindData::Phi(_) => {
                // Choose the handle from the phi's result type so the
                // narrowing accessor (`as_int_value`/`as_float_value`/
                // `as_pointer_value`) is always sound.
                let phi = match Type::new(ty, module).kind() {
                    TypeKind::Integer { .. } => PhiKind::Int(PhiInst::from_raw(id, module, ty)),
                    TypeKind::Half
                    | TypeKind::Bfloat
                    | TypeKind::Float
                    | TypeKind::Double
                    | TypeKind::X86Fp80
                    | TypeKind::Fp128
                    | TypeKind::PpcFp128 => PhiKind::Fp(FpPhiInst::from_raw(id, module, ty)),
                    TypeKind::Pointer { .. } => {
                        PhiKind::Ptr(PointerPhiInst::from_raw(id, module, ty))
                    }
                    _ => PhiKind::Other(OtherPhiInst::from_raw(id, module, ty)),
                };
                Some(InstructionKind::Phi(phi))
            }
            InstructionKindData::Fneg(payload) => Some(InstructionKind::Fneg(FnegKind::classify(
                id, module, ty, payload,
            ))),
            InstructionKindData::Freeze(_) => Some(InstructionKind::Freeze(FreezeInst::from_raw(
                id, module, ty,
            ))),
            InstructionKindData::VaArg(_) => {
                Some(InstructionKind::VaArg(VaArgInst::from_raw(id, module, ty)))
            }
            InstructionKindData::ExtractValue(_) => Some(InstructionKind::ExtractValue(
                ExtractValueInst::from_raw(id, module, ty),
            )),
            InstructionKindData::InsertValue(_) => Some(InstructionKind::InsertValue(
                InsertValueInst::from_raw(id, module, ty),
            )),
            InstructionKindData::ExtractElement(_) => Some(InstructionKind::ExtractElement(
                ExtractElementInst::from_raw(id, module, ty),
            )),
            InstructionKindData::InsertElement(_) => Some(InstructionKind::InsertElement(
                InsertElementInst::from_raw(id, module, ty),
            )),
            InstructionKindData::ShuffleVector(_) => Some(InstructionKind::ShuffleVector(
                ShuffleVectorInst::from_raw(id, module, ty),
            )),
            InstructionKindData::Fence(_) => {
                Some(InstructionKind::Fence(FenceInst::from_raw(id, module, ty)))
            }
            InstructionKindData::AtomicCmpXchg(_) => Some(InstructionKind::AtomicCmpXchg(
                AtomicCmpXchgInst::from_raw(id, module, ty),
            )),
            InstructionKindData::AtomicRmw(_) => Some(InstructionKind::AtomicRmw(
                AtomicRmwInst::from_raw(id, module, ty),
            )),
            InstructionKindData::LandingPad(_) => Some(InstructionKind::LandingPad(
                LandingPadInst::from_raw(id, module, ty, TermClosed(())),
            )),
            InstructionKindData::CleanupPad(_) => Some(InstructionKind::CleanupPad(
                CleanupPadInst::from_raw(id, module, ty),
            )),
            InstructionKindData::CatchPad(_) => Some(InstructionKind::CatchPad(
                CatchPadInst::from_raw(id, module, ty),
            )),
            InstructionKindData::Ret(_)
            | InstructionKindData::Br(_)
            | InstructionKindData::Switch(_)
            | InstructionKindData::IndirectBr(_)
            | InstructionKindData::Invoke(_)
            | InstructionKindData::CallBr(_)
            | InstructionKindData::Resume(_)
            | InstructionKindData::CatchReturn(_)
            | InstructionKindData::CleanupReturn(_)
            | InstructionKindData::CatchSwitch(_)
            | InstructionKindData::Unreachable(_) => None,
        }
    }

    /// Classify a live instruction for checked computation cloning.
    pub fn as_computation(&self) -> Option<ComputationInstruction<'ctx, B, C>> {
        super::region_clone::is_computation(self.live_data().ok()?.kind.opcode())
            .then_some(ComputationInstruction { view: *self })
    }

    /// Observe a placed branch or switch for a checked CFG replacement.
    pub fn replaceable_terminator(&self) -> Option<ReplaceableTerminator<'ctx, B, C>> {
        if !matches!(
            self.terminator_kind(),
            Some(TerminatorKind::Br(_) | TerminatorKind::Switch(_))
        ) {
            return None;
        }
        let placed = self.placed()?;
        Some(ReplaceableTerminator { placed })
    }

    /// Read-only opcode discriminator for terminators.
    pub fn terminator_kind(&self) -> Option<TerminatorKind<'ctx, B, C>> {
        let module = self.module;
        let id = self.id;
        let ty = self.ty;
        match &self.data().kind {
            InstructionKindData::Ret(_) => {
                Some(TerminatorKind::Ret(RetInst::from_raw(id, module, ty)))
            }
            InstructionKindData::Br(_) => {
                Some(TerminatorKind::Br(BranchInst::from_raw(id, module, ty)))
            }
            InstructionKindData::Unreachable(_) => Some(TerminatorKind::Unreachable(
                UnreachableInst::from_raw(id, module, ty),
            )),
            InstructionKindData::Switch(_) => Some(TerminatorKind::Switch(SwitchInst::from_raw(
                id,
                module,
                ty,
                TermClosed(()),
            ))),
            InstructionKindData::IndirectBr(_) => Some(TerminatorKind::IndirectBr(
                IndirectBrInst::from_raw(id, module, ty, TermClosed(())),
            )),
            InstructionKindData::Invoke(_) => {
                Some(TerminatorKind::Invoke(InvokeInst::from_raw(id, module, ty)))
            }
            InstructionKindData::CallBr(_) => {
                Some(TerminatorKind::CallBr(CallBrInst::from_raw(id, module, ty)))
            }
            InstructionKindData::Resume(_) => {
                Some(TerminatorKind::Resume(ResumeInst::from_raw(id, module, ty)))
            }
            InstructionKindData::CatchReturn(_) => Some(TerminatorKind::CatchReturn(
                CatchReturnInst::from_raw(id, module, ty),
            )),
            InstructionKindData::CleanupReturn(_) => Some(TerminatorKind::CleanupReturn(
                CleanupReturnInst::from_raw(id, module, ty),
            )),
            InstructionKindData::CatchSwitch(_) => Some(TerminatorKind::CatchSwitch(
                CatchSwitchInst::from_raw(id, module, ty, TermClosed(())),
            )),
            _ => None,
        }
    }

    /// `true` if this instruction is a terminator (`ret`, `br`, ...).
    #[inline]
    pub fn is_terminator(&self) -> bool {
        self.data().kind.is_terminator()
    }

    /// Total opcode classification. Always names the category — a
    /// non-terminator [`InstructionKind`] or a terminator
    /// [`TerminatorKind`] — so there is no overloaded `None` to forget.
    /// Prefer this over [`Self::kind`] / [`Self::terminator_kind`] when a
    /// `match` should handle both kinds of instruction.
    pub fn classify(&self) -> Classified<'ctx, B, C> {
        if let Some(kind) = self.kind() {
            Classified::Inst(kind)
        } else if let Some(term) = self.terminator_kind() {
            Classified::Term(term)
        } else {
            unreachable!("every instruction is a non-terminator or a terminator")
        }
    }

    /// Narrow a live instruction to a [`NonTerminator`] for a pass
    /// mutator. Historical classification remains available via [`Self::classify`].
    #[inline]
    pub fn as_non_terminator(self) -> Option<NonTerminator<'ctx, B, C>> {
        NonTerminator::try_from_slot(self.id, self.module)
    }

    /// Operand value-ids in declaration order. Crate-internal helper
    /// used by the use-list machinery.
    pub(super) fn operand_ids(&self) -> Vec<ValueSlot> {
        self.data().kind.operand_ids()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Instruction<'ctx, state::Attached, B> {
    /// Construct an attached handle from raw parts. Crate-internal:
    /// only the IR builder hands these out, and only after the value-id
    /// has been pushed onto the parent block's instruction list.
    #[inline]
    pub(super) fn from_parts<M>(id: ValueSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B>>,
    {
        let module = module.into();
        let data = module.value_data(id);
        Self {
            id,
            module,
            ty: data.ty,
            _state: core::marker::PhantomData,
        }
    }

    /// The current containing block. A second cursor can detach or erase
    /// the instruction, so the retained handle must re-admit attachment.
    pub fn parent(&self) -> IrResult<BlockId<Dyn, B>> {
        Ok(BlockId::from_raw(
            self.module.id(),
            self.require_attached()?,
        ))
    }

    /// The instruction and its current block, as on [`InstructionView::placed`].
    #[inline]
    pub fn placed(&self) -> Option<PlacedInstruction<'ctx, B>> {
        Some(PlacedInstruction::in_block(
            self.as_view(),
            self.parent().ok()?,
        ))
    }

    /// For an instruction whose current attachment has been admitted
    /// under the exclusive edit loan.
    #[inline]
    pub(super) fn parent_slot(&self) -> ValueSlot {
        self.as_view()
            .parent_slot()
            .unwrap_or_else(|| unreachable!("an attached instruction is in a block"))
    }

    // ---- Mutation API (Phase G / T1) ----

    /// Replace every existing use of this instruction's result with
    /// `replacement`. Walks the reverse use-list, rewriting each
    /// operand slot in place, and migrates the entries
    /// onto `replacement`'s use-list. Mirrors `Value::replaceAllUsesWith`
    /// in `lib/IR/Value.cpp`.
    ///
    /// Consumes `self`: the binding is single-use after RAUW. The
    /// underlying instruction's slot is otherwise untouched (it is not
    /// erased); call [`Self::erase_from_parent`] separately if needed.
    /// Mirrors LLVM's two-step pattern
    /// `I->replaceAllUsesWith(V); I->eraseFromParent();`.
    ///
    /// Requires exclusive layout authority. A foreign token or replacement,
    /// stale definition, type mismatch or exhausted revision is refused
    /// before the first change to an operand or use list.
    pub fn replace_all_uses_with<V: IsValue<'ctx, B>>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        replacement: V,
    ) -> IrResult<()> {
        key.admit(self.module.id())?;
        self.replace_all_uses_in(key.publication_authority(), None, replacement)
            .map(|_| ())
    }

    pub(crate) fn replace_all_uses_in<V: IsValue<'ctx, B>>(
        self,
        authority: PublicationAuthority<'_, 'ctx>,
        writer_revision: Option<&core::cell::Cell<u64>>,
        replacement: V,
    ) -> IrResult<bool> {
        let source = self.as_view();
        source.slot_in(authority.core().id())?;
        source
            .parent_slot()
            .ok_or(IrError::InstructionHasNoParent)?;
        let new_value = replacement.as_erased();
        // Boundary: the caller's replacement, admitted before anything reads it.
        let new_id = new_value.slot_in(self.module.id())?;
        if let Some(owner) = self.to_erased().local_parent_function_id() {
            new_value.require_operand_owner(owner)?;
        }
        if new_id == self.id {
            return Ok(false);
        }
        if new_value.ty().slot_trusting_same_module() != self.ty {
            return Err(IrError::TypeIdentityMismatch {
                expected: self.ty().rendered(),
                got: new_value.ty().rendered(),
            });
        }
        if self.to_erased().stored_use_count() == 0 {
            return Ok(false);
        }
        let edit = authority.begin_publication(writer_revision)?;
        self.replace_admitted_uses_in(&edit, new_id);
        edit.complete();
        Ok(true)
    }

    /// The caller already checked both values, their distinct identities
    /// and exact type. Compound edits cannot open a nested publication.
    pub(super) fn replace_and_erase_in(
        self,
        edit: &PendingSemanticEdit<'_>,
        replacement: ValueSlot,
    ) {
        self.replace_admitted_uses_in(edit, replacement);
        self.erase_from_parent_in(edit);
    }

    fn replace_admitted_uses_in(&self, edit: &PendingSemanticEdit<'_>, new_id: ValueSlot) {
        let module = edit.core();
        let self_id = self.id;
        // Snapshot before mutating operands, including any self-reference.
        let user_edges: Vec<ValueUse> = module.context().use_list_of(self_id).borrow().to_vec();
        // For each user, rewrite the storage slot whose edge points at `self_id`
        // so it points at `new_id`. Instruction operands use the exhaustive
        // operand-walker; debug records are outside the operand hierarchy and
        // update their own value slots.
        for edge in &user_edges {
            match *edge {
                ValueUse::Instruction(user_id) => {
                    let user_data = module.context().value_data(user_id);
                    if let ValueKindData::Instruction(idata) = &user_data.kind {
                        rewrite_operand_cells(edit, idata, self_id, new_id);
                    }
                }
                ValueUse::DebugRecord { inst, record } => {
                    rewrite_debug_record_value(edit, inst, record, self_id, new_id);
                }
                ValueUse::Metadata(id) => {
                    edit.rewrite_metadata_value(id, self_id, new_id);
                }
                ValueUse::GlobalField { owner, field } => {
                    module
                        .context()
                        .rewrite_global_field_cell(edit, owner, field, self_id, new_id);
                }
                ValueUse::Constant(_) => {}
            }
        }
        // Migrate use-list entries: drain ours, prepend onto the replacement.
        // `Value::replaceAllUsesWith` takes the *head* of the old list each
        // time round and `Use::set`s it, which prepends to the new list, so
        // the moved run lands reversed — the reversal
        // `AsmWriter::predictValueUseListOrder` names `GetsReversed`.
        edit.clear_uses(self_id);
        // A `ptr @g` replacement is the global: the moved edges join its list.
        edit.prepend_moved_uses(new_id, &user_edges);
    }

    /// Remove this instruction from its parent block and deregister
    /// it from each operand's reverse use-list. Mirrors
    /// `Instruction::eraseFromParent` in `lib/IR/Instruction.cpp`.
    ///
    /// Consumes this handle and borrows the module's [`LayoutToken`]
    /// exclusively, so no builder can be positioned at the instruction
    /// during erasure. Another handle obtained before erasure must still
    /// pass the liveness and attachment checks.
    ///
    /// # Errors
    ///
    /// A foreign token, stale definition, live use, exhausted revision or
    /// debug records with no following owner leave the IR unchanged.
    pub fn erase_from_parent(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        key.admit(self.module.id())?;
        let block = self.require_attached()?;
        if self.to_erased().stored_use_count() != 0 {
            return Err(IrError::InstructionStillUsed);
        }
        self.as_view().require_debug_record_destination(block)?;
        let edit = key.publication_authority().begin_semantic_edit()?;
        self.erase_from_parent_in(&edit);
        edit.complete();
        Ok(())
    }

    fn require_attached(&self) -> IrResult<ValueSlot> {
        self.module.require_live(self.id)?;
        self.as_view()
            .parent_slot()
            .ok_or(IrError::InstructionHasNoParent)
    }

    /// Crate-internal body of [`erase_from_parent`](Self::erase_from_parent),
    /// for a caller that already holds the module's layout permission further
    /// up (a pass context, the SSA builder, a transform reached through one).
    pub(crate) fn erase_from_parent_in(self, edit: &PendingSemanticEdit<'_>) {
        let self_id = self.id;
        let module = edit.core();
        remove_local_name_from_parent(edit, self.to_erased());
        let parent_block_id = self.parent_slot();
        let bb = BasicBlock::<'ctx, Dyn, Unterminated, B>::from_parts(
            parent_block_id,
            self.module,
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        );
        self.transfer_debug_records(edit, &bb);
        deregister_operand_uses(self_id, &self.data().kind, edit);
        bb.remove_instruction(edit, self_id);
        // The instruction is in no block now, and `getParent` answers that.
        edit.place_instruction(self_id, Placement::Erased);
    }

    /// Remove this instruction from its parent block but leave its
    /// operand wiring (and reverse use-list registrations) intact so
    /// it can be reattached elsewhere via [`Instruction::insert_before`] /
    /// [`Instruction::insert_after`] / [`Instruction::append_to`].
    /// Mirrors `Instruction::removeFromParent` in `lib/IR/Instruction.cpp`.
    ///
    /// # Errors
    ///
    /// A foreign layout token or stale instruction refuses detachment.
    /// Debug records require a following instruction to keep their position.
    pub fn detach_from_parent(
        self,
        key: &mut LayoutToken<'ctx, B>,
    ) -> IrResult<Instruction<'ctx, state::Detached, B>> {
        key.admit(self.module.id())?;
        let module_token = key.module();
        let module = module_token.core_ref();
        let self_id = self.id;
        let parent_block_id = self.require_attached()?;
        self.as_view()
            .require_debug_record_destination(parent_block_id)?;
        let edit = key.publication_authority().begin_semantic_edit()?;
        remove_local_name_from_parent(&edit, self.to_erased());
        let bb = BasicBlock::<'ctx, Dyn, Unterminated, B>::from_parts(
            parent_block_id,
            module_token.capability_ref(),
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        );
        self.transfer_debug_records(&edit, &bb);
        bb.remove_instruction(&edit, self_id);
        // `Instruction::removeFromParent` ends with `Parent = nullptr`, so a
        // detached instruction names no block rather than the one that no
        // longer lists it.
        edit.place_instruction(self_id, Placement::Detached);
        edit.complete();
        Ok(Instruction {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _state: core::marker::PhantomData,
        })
    }

    /// Both `Instruction::eraseFromParent` and `removeFromParent` run
    /// `DbgMarker::removeMarker` before unlinking the instruction.
    fn transfer_debug_records(
        &self,
        edit: &PendingSemanticEdit<'_>,
        block: &BasicBlock<'ctx, Dyn, Unterminated, B>,
    ) {
        if !self.data().debug_records.borrow().is_empty()
            && let Some(next) = block.next_instruction_slot(self.id)
        {
            absorb_debug_records(edit, self.id, next, DebugRecordPlacement::Before);
        }
    }

    /// Move this instruction so it appears immediately before `other`
    /// in `other`'s parent block. Mirrors `Instruction::moveBefore` in
    /// `lib/IR/Instruction.cpp`.
    ///
    /// Takes a [`PlacedInstruction`], so an anchor that was never in a block
    /// cannot reach this call (D1).
    ///
    /// Errors with [`IrError::ForeignLayoutToken`] if `key` is another
    /// module's, with [`IrError::ForeignValueId`] if `other` belongs to
    /// another module, and with [`IrError::InstructionHasNoParent`] if it was
    /// detached after the witness was made.
    pub fn move_before<C2: Capability>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        other: PlacedInstruction<'ctx, B, C2>,
    ) -> IrResult<()> {
        key.admit(self.module.id())?;
        let module_token = key.module();
        let (other_id, new_parent) = other.admit(module_token.capability_ref())?;
        let other = other.instruction();
        let module = module_token.core_ref();
        let cur_parent = self.require_attached()?;
        let self_id = self.id;
        if self_id == other_id {
            return Ok(());
        }
        let old_parent_fn = self.to_erased().local_parent_function_id();
        let new_parent_fn = other.to_erased().local_parent_function_id();
        let name = prepare_reinsertion(
            self.to_erased(),
            new_parent_fn.filter(|_| old_parent_fn != new_parent_fn),
        )?;
        let edit = key.publication_authority().begin_semantic_edit()?;
        if old_parent_fn != new_parent_fn {
            remove_local_name_from_parent(&edit, self.to_erased());
        }
        // Remove from current parent.
        let cur_bb = BasicBlock::<'ctx, Dyn, Unterminated, B>::from_parts(
            cur_parent,
            module_token.capability_ref(),
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        );
        cur_bb.remove_instruction(&edit, self_id);
        // Insert before other in other's parent.
        let new_bb = BasicBlock::<'ctx, Dyn, Unterminated, B>::from_parts(
            new_parent,
            module_token.capability_ref(),
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        );
        new_bb.insert_instruction_before(&edit, self_id, other_id)?;
        edit.attach_instruction(self_id, new_parent);
        if let Some(name) = name {
            name.publish(&edit, self.id);
        }
        edit.complete();
        Ok(())
    }

    /// Move this instruction so it appears immediately after `other` in
    /// `other`'s parent block. Mirrors `Instruction::moveAfter`.
    ///
    /// Takes a [`PlacedInstruction`], as [`Self::move_before`] does.
    ///
    /// Errors with [`IrError::ForeignLayoutToken`] if `key` is another
    /// module's, with [`IrError::ForeignValueId`] if `other` belongs to
    /// another module, and with [`IrError::InstructionHasNoParent`] if it was
    /// detached after the witness was made. A terminator anchor returns
    /// [`crate::BuilderError::PositionAfterTerminator`].
    pub fn move_after<C2: Capability>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        other: PlacedInstruction<'ctx, B, C2>,
    ) -> IrResult<()> {
        key.admit(self.module.id())?;
        let module_token = key.module();
        let (other_id, new_parent) = other.admit(module_token.capability_ref())?;
        let other = other.instruction();
        let module = module_token.core_ref();
        let cur_parent = self.require_attached()?;
        let self_id = self.id;
        if self_id == other_id {
            return Ok(());
        }
        if other.is_terminator() {
            return Err(crate::BuilderError::PositionAfterTerminator.into());
        }
        let old_parent_fn = self.to_erased().local_parent_function_id();
        let new_parent_fn = other.to_erased().local_parent_function_id();
        let name = prepare_reinsertion(
            self.to_erased(),
            new_parent_fn.filter(|_| old_parent_fn != new_parent_fn),
        )?;
        let edit = key.publication_authority().begin_semantic_edit()?;
        if old_parent_fn != new_parent_fn {
            remove_local_name_from_parent(&edit, self.to_erased());
        }
        let cur_bb = BasicBlock::<'ctx, Dyn, Unterminated, B>::from_parts(
            cur_parent,
            module_token.capability_ref(),
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        );
        cur_bb.remove_instruction(&edit, self_id);
        let new_bb = BasicBlock::<'ctx, Dyn, Unterminated, B>::from_parts(
            new_parent,
            module_token.capability_ref(),
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        );
        new_bb.insert_instruction_after(&edit, self_id, other_id)?;
        edit.attach_instruction(self_id, new_parent);
        if let Some(name) = name {
            name.publish(&edit, self.id);
        }
        edit.complete();
        Ok(())
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Instruction<'ctx, state::Detached, B> {
    /// Insert this detached instruction immediately before `other` in
    /// `other`'s parent block. Mirrors `Instruction::insertBefore` in
    /// `lib/IR/Instruction.cpp`.
    ///
    /// Takes a [`PlacedInstruction`], as the move entries do.
    ///
    /// Errors with [`IrError::ForeignLayoutToken`] if `key` is another
    /// module's, with [`IrError::ForeignValueId`] if `other` belongs to
    /// another module, and with [`IrError::InstructionHasNoParent`] if it was
    /// detached after the witness was made.
    pub fn insert_before<C2: Capability>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        other: PlacedInstruction<'ctx, B, C2>,
    ) -> IrResult<Instruction<'ctx, state::Attached, B>> {
        key.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        let module_token = key.module();
        let (other_id, parent_id) = other.admit(module_token.capability_ref())?;
        let other = other.instruction();
        let module = module_token.core_ref();
        let parent_fn_id = other.to_erased().local_parent_function_id();
        let name = prepare_reinsertion(self.to_erased(), parent_fn_id)?;
        let bb = BasicBlock::<'ctx, Dyn, Unterminated, B>::from_parts(
            parent_id,
            module_token.capability_ref(),
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        );
        let edit = key.publication_authority().begin_semantic_edit()?;
        bb.insert_instruction_before(&edit, self.id, other_id)?;
        edit.attach_instruction(self.id, parent_id);
        if let Some(name) = name {
            name.publish(&edit, self.id);
        }
        edit.complete();
        Ok(Instruction::from_parts(self.id, self.module))
    }

    /// Insert this detached instruction immediately after `other` in
    /// `other`'s parent block. Mirrors `Instruction::insertAfter`.
    ///
    /// Takes a [`PlacedInstruction`], as the move entries do.
    ///
    /// Errors with [`IrError::ForeignLayoutToken`] if `key` is another
    /// module's, with [`IrError::ForeignValueId`] if `other` belongs to
    /// another module, and with [`IrError::InstructionHasNoParent`] if it was
    /// detached after the witness was made. A terminator anchor returns
    /// [`crate::BuilderError::PositionAfterTerminator`].
    pub fn insert_after<C2: Capability>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        other: PlacedInstruction<'ctx, B, C2>,
    ) -> IrResult<Instruction<'ctx, state::Attached, B>> {
        key.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        let module_token = key.module();
        let (other_id, parent_id) = other.admit(module_token.capability_ref())?;
        let other = other.instruction();
        if other.is_terminator() {
            return Err(crate::BuilderError::PositionAfterTerminator.into());
        }
        let module = module_token.core_ref();
        let parent_fn_id = other.to_erased().local_parent_function_id();
        let name = prepare_reinsertion(self.to_erased(), parent_fn_id)?;
        let bb = BasicBlock::<'ctx, Dyn, Unterminated, B>::from_parts(
            parent_id,
            module_token.capability_ref(),
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        );
        let edit = key.publication_authority().begin_semantic_edit()?;
        bb.insert_instruction_after(&edit, self.id, other_id)?;
        edit.attach_instruction(self.id, parent_id);
        if let Some(name) = name {
            name.publish(&edit, self.id);
        }
        edit.complete();
        Ok(Instruction::from_parts(self.id, self.module))
    }

    /// Append this detached instruction to the end of `block`'s
    /// instruction list. Mirrors `Instruction::insertInto(BB, BB->end())`.
    ///
    /// Errors with [`IrError::ForeignLayoutToken`] if `key` is another
    /// module's, and with [`IrError::ForeignValueId`] if `block` belongs to
    /// another module. A block since terminated through its ID returns
    /// [`crate::BuilderError::PositionAfterTerminator`].
    pub fn append_to<R: ReturnMarker>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        block: &BasicBlock<'ctx, R, Unterminated, B>,
    ) -> IrResult<Instruction<'ctx, state::Attached, B>> {
        key.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        // Boundary: the caller's block, admitted before it is read.
        let parent_id = block.to_erased().slot_in(self.module.id())?;
        if block.terminator_slot().is_some() {
            return Err(crate::BuilderError::PositionAfterTerminator.into());
        }
        let parent_fn_id = block.to_erased().local_parent_function_id();
        let name = prepare_reinsertion(self.to_erased(), parent_fn_id)?;
        let edit = key.publication_authority().begin_semantic_edit()?;
        block.as_dyn().append_instruction(&edit, self.id);
        edit.attach_instruction(self.id, parent_id);
        if let Some(name) = name {
            name.publish(&edit, self.id);
        }
        edit.complete();
        Ok(Instruction::from_parts(self.id, self.module))
    }

    /// Discard a detached instruction without inserting it. Removes the
    /// instruction's id from the use-lists of its operands and leaves
    /// the value-arena slot tombstoned (still occupied for id-stability,
    /// but unreferenced by any block). Mirrors `Instruction::deleteValue`
    /// in `lib/IR/Instruction.cpp`.
    pub fn drop_detached(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        key.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        if self.to_erased().stored_use_count() != 0 {
            return Err(IrError::InstructionStillUsed);
        }
        let edit = key.publication_authority().begin_semantic_edit()?;
        deregister_operand_uses(self.id, &self.data().kind, &edit);
        edit.place_instruction(self.id, Placement::Erased);
        edit.complete();
        Ok(())
    }
}

// --------------------------------------------------------------------------
// Crate-private operand-walker helpers
// --------------------------------------------------------------------------

/// For each operand in `instruction` whose current value is
/// `from`, replace it with `to`. The match arms are exhaustive so
/// future opcodes will fail to compile until they are added here.
pub(super) fn rewrite_operand_cells(
    edit: &PendingSemanticEdit<'_>,
    instruction: &InstructionData,
    from: ValueSlot,
    to: ValueSlot,
) {
    rewrite_matching_operand_cells(edit, instruction, from, to, OperandSelection::All);
}

/// Internal selection in registration order.
pub(super) enum OperandSelection {
    All,
    One(u32),
}

pub(super) fn rewrite_matching_operand_cells(
    edit: &PendingSemanticEdit<'_>,
    instruction: &InstructionData,
    from: ValueSlot,
    to: ValueSlot,
    selection: OperandSelection,
) {
    instruction.invalidate_match();
    let mut position = 0;
    instruction.kind.visit_operand_cells(
        |_| (),
        |cell, role| {
            let selected = match selection {
                OperandSelection::All => true,
                OperandSelection::One(wanted) => {
                    let current = position;
                    position += 1;
                    current == wanted
                }
            };
            if selected && cell.slot() == from {
                // Index 0 strides the source type without selecting a field.
                // All other changes discard the derived path before the write,
                // including rewrites reached through rebuilt constants.
                if let OperandRole::GepIndex(1..) = role
                    && let InstructionKindData::Gep(gep) = &instruction.kind
                {
                    gep.invalidate_indexed_element();
                }
                cell.set(edit, to);
            }
        },
    );
}

/// The optional case carries the present slot from the walk. It contributes
/// one occurrence only while its field holds a value.
enum OperandCell<'a> {
    Required(&'a PublicationCell<ValueSlot>),
    Optional(&'a PublicationCell<Option<ValueSlot>>, ValueSlot),
}

impl OperandCell<'_> {
    fn slot(&self) -> ValueSlot {
        match self {
            Self::Required(cell) => cell.get(),
            Self::Optional(_, slot) => *slot,
        }
    }

    fn set(self, edit: &PendingSemanticEdit<'_>, slot: ValueSlot) {
        match self {
            Self::Required(cell) => cell.set(edit, slot),
            Self::Optional(cell, _) => cell.set(edit, Some(slot)),
        }
    }
}

fn visit_optional_operand<P>(
    cell: &PublicationCell<Option<ValueSlot>>,
    role: OperandRole<P>,
    visit: &mut impl FnMut(OperandCell<'_>, OperandRole<P>),
) {
    if let Some(slot) = cell.get() {
        visit(OperandCell::Optional(cell, slot), role);
    }
}

fn visit_call_operand_cells<P>(
    callee: &PublicationCell<ValueSlot>,
    arguments: &[PublicationCell<ValueSlot>],
    bundles: &[OperandBundleData],
    visit: &mut impl FnMut(OperandCell<'_>, OperandRole<P>),
) {
    visit(OperandCell::Required(callee), OperandRole::Callee);
    for (index, cell) in arguments.iter().enumerate() {
        visit(
            OperandCell::Required(cell),
            OperandRole::CallArgument(index),
        );
    }
    for (bundle, data) in bundles.iter().enumerate() {
        for (input, cell) in data.input_cells().iter().enumerate() {
            visit(
                OperandCell::Required(cell),
                OperandRole::BundleInput { bundle, input },
            );
        }
    }
}

fn visit_pad_operand_cells<P>(
    parent: &PublicationCell<Option<ValueSlot>>,
    arguments: &[PublicationCell<ValueSlot>],
    visit: &mut impl FnMut(OperandCell<'_>, OperandRole<P>),
) {
    visit_optional_operand(parent, OperandRole::ParentPad, visit);
    for (index, cell) in arguments.iter().enumerate() {
        visit(OperandCell::Required(cell), OperandRole::PadArgument(index));
    }
}

/// Remove `inst_id` from the reverse use-list of every operand it
/// references. Used by both `erase_from_parent` and `drop_detached`.
fn deregister_operand_uses(
    inst_id: ValueSlot,
    kind: &InstructionKindData,
    edit: &PendingSemanticEdit<'_>,
) {
    use std::collections::HashMap;
    let mut occurrences: HashMap<ValueSlot, usize> = HashMap::new();
    // Block successors are `Use`s upstream and are registered as such here, so
    // erasing a terminator has to drop them too.
    for op_id in kind
        .operand_ids()
        .into_iter()
        .chain(kind.block_operand_ids())
    {
        *occurrences.entry(op_id).or_insert(0) += 1;
    }
    for (op_id, n) in occurrences {
        for _ in 0..n {
            edit.remove_use(op_id, ValueUse::Instruction(inst_id));
        }
    }
    deregister_debug_record_uses(inst_id, edit);
}

pub(super) fn register_debug_record_uses(
    inst_id: ValueSlot,
    record_index: usize,
    record: &DebugRecord<StoredBrand>,
    edit: &PendingSemanticEdit<'_>,
) {
    record.for_each_value(|value_id| {
        edit.add_use(
            value_id,
            ValueUse::DebugRecord {
                inst: inst_id,
                record: record_index,
            },
        );
    });
}

pub(super) enum DebugRecordPlacement {
    Before,
    After,
}

/// Move the records attached ahead of `from` into the records ahead of
/// `into`. Mirrors `DbgMarker::absorbDebugValues`
/// (`lib/IR/DebugProgramInstruction.cpp`).
///
/// Upstream a record reaches the values it names through `ValueAsMetadata`, not
/// through a `Use`, so moving it disturbs no use list. llvmkit registers each
/// such value as a `ValueUse::DebugRecord { inst, record }` edge, so the edge is
/// rewritten where it stands: removing and re-adding it would move it to the
/// head of the list, a reordering upstream never makes.
pub(super) fn absorb_debug_records(
    edit: &PendingSemanticEdit<'_>,
    from: ValueSlot,
    into: ValueSlot,
    placement: DebugRecordPlacement,
) {
    let module = edit.core();
    let context = module.context();
    let ValueKindData::Instruction(from_data) = &context.value_data(from).kind else {
        return;
    };
    let ValueKindData::Instruction(into_data) = &context.value_data(into).kind else {
        return;
    };
    let mut moved = core::mem::take(&mut *from_data.debug_records.write(edit));
    if moved.is_empty() {
        return;
    }
    from_data.invalidate_match();
    into_data.invalidate_match();
    let mut records = into_data.debug_records.write(edit);
    let move_uses = |record: &DebugRecord<StoredBrand>, old_edge, new_edge| {
        // A record may name one value twice (a `DIArgList`, or a
        // `#dbg_assign` whose value is its address); each visit rewrites the
        // next edge still carrying the old key.
        record.for_each_value(|value_id| {
            edit.replace_first_use(value_id, old_edge, new_edge);
        });
    };
    let offset = match placement {
        DebugRecordPlacement::Before => {
            // Shift from the end so a rewritten edge cannot match a later
            // replacement for an old index within the same instruction.
            for (index, record) in records.iter().enumerate().rev() {
                move_uses(
                    record,
                    ValueUse::DebugRecord {
                        inst: into,
                        record: index,
                    },
                    ValueUse::DebugRecord {
                        inst: into,
                        record: moved.len() + index,
                    },
                );
            }
            0
        }
        DebugRecordPlacement::After => records.len(),
    };
    for (index, record) in moved.iter().enumerate() {
        move_uses(
            record,
            ValueUse::DebugRecord {
                inst: from,
                record: index,
            },
            ValueUse::DebugRecord {
                inst: into,
                record: offset + index,
            },
        );
    }
    match placement {
        DebugRecordPlacement::Before => {
            moved.append(&mut records);
            *records = moved;
        }
        DebugRecordPlacement::After => records.append(&mut moved),
    }
}

fn deregister_debug_record_uses(inst_id: ValueSlot, edit: &PendingSemanticEdit<'_>) {
    let data = edit.core().context().value_data(inst_id);
    let ValueKindData::Instruction(inst) = &data.kind else {
        return;
    };
    for (record_index, record) in inst.debug_records.borrow().iter().enumerate() {
        record.for_each_value(|value_id| {
            let edge = ValueUse::DebugRecord {
                inst: inst_id,
                record: record_index,
            };
            edit.remove_use(value_id, edge);
        });
    }
}

pub(super) fn rewrite_debug_record_value(
    edit: &PendingSemanticEdit<'_>,
    inst_id: ValueSlot,
    record_index: usize,
    from: ValueSlot,
    to: ValueSlot,
) {
    let data = edit.core().context().value_data(inst_id);
    let ValueKindData::Instruction(inst) = &data.kind else {
        return;
    };
    if let Some(record) = inst.debug_records.write(edit).get_mut(record_index) {
        inst.invalidate_match();
        record.replace_value_slot(from, to);
    }
}

fn remove_local_name_from_parent<'ctx, B: ModuleBrand + 'ctx>(
    edit: &PendingSemanticEdit<'_>,
    value: Value<'ctx, B>,
) {
    if let Some(parent_fn_id) = value.local_parent_function_id() {
        let parent_fn = FunctionValue::<Dyn, B>::from_parts_unchecked(parent_fn_id, value.module);
        // Internal: `value` is an instruction of `parent_fn`'s own module.
        parent_fn.remove_local_value_name(edit, value.slot_trusting_same_module());
    }
}

fn prepare_reinsertion<'ctx, B: ModuleBrand + 'ctx>(
    value: Value<'ctx, B>,
    parent_fn_id: Option<ValueSlot>,
) -> IrResult<Option<PreparedLocalName<'ctx>>> {
    let Some(parent) = parent_fn_id else {
        return Ok(None);
    };
    let Some(name) = value.name() else {
        return Ok(None);
    };
    let function = FunctionValue::<Dyn, B>::from_parts_unchecked(parent, value.module);
    Ok(Some(
        function.data().symbol_table.prepare_local_name(&name)?,
    ))
}

impl PendingSemanticEdit<'_> {
    pub(super) fn invalidate_instruction_match(&self, id: ValueSlot) {
        if let ValueKindData::Instruction(data) = &self.core().context().value_data(id).kind {
            data.invalidate_match();
        }
    }

    /// An admitted move also invalidates placement-dependent matches.
    pub(super) fn attach_instruction(&self, inst_id: ValueSlot, new_parent: ValueSlot) {
        self.place_instruction(inst_id, Placement::Attached(new_parent));
    }

    fn place_instruction(&self, inst_id: ValueSlot, placement: Placement) {
        let data = self.core().context().value_data(inst_id);
        if let ValueKindData::Instruction(inst) = &data.kind {
            inst.invalidate_match();
            inst.parent.0.set(self, placement);
            if matches!(inst.kind, InstructionKindData::Phi(_)) {
                self.index_phi_placement(inst_id);
            }
        }
    }

    /// `BI->setDebugLoc(Loc)` on the new branch in a block split.
    pub(super) fn set_split_branch_location(
        &self,
        id: ValueSlot,
        location: Option<MetadataId<StoredBrand>>,
    ) {
        if let Some(location) = location
            && let ValueKindData::Instruction(data) = &self.core().context().value_data(id).kind
        {
            data.invalidate_match();
            data.metadata
                .write(self)
                .insert(MetadataAttachmentKind::Dbg, location);
        }
    }
}

impl<'ctx, S: state::InstructionState, B: ModuleBrand> sealed::Sealed for Instruction<'ctx, S, B> {}
impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for InstructionView<'ctx, B, C> {}
// The linear lifecycle handle is minted only where mutation is authorised,
// so it is `Mutable` by construction (capability rule R7).
impl<S: state::InstructionState, B: ModuleBrand> CapabilityOf for Instruction<'_, S, B> {
    type Capability = Mutable;
}
impl<B: ModuleBrand, C: Capability> CapabilityOf for InstructionView<'_, B, C> {
    type Capability = C;
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IsValue<'ctx, B> for InstructionView<'ctx, B, C> {
    #[inline]
    fn as_erased(self) -> Value<'ctx, B, C> {
        InstructionView::to_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(InstructionView);
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> Typed<'ctx, B> for InstructionView<'ctx, B, C> {
    #[inline]
    fn ty(self) -> Type<'ctx, B, C> {
        InstructionView::ty(&self)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> HasName<'ctx, B> for InstructionView<'ctx, B, C> {
    #[inline]
    fn name(self) -> Option<String> {
        InstructionView::name(&self)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: CanMutate> SetName<'ctx, B> for InstructionView<'ctx, B, C> {
    #[inline]
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        InstructionView::set_name(&self, key, name)
    }
    #[inline]
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        InstructionView::clear_name(&self, key)
    }
}
impl<B: ModuleBrand, C: Capability> HasDebugLoc for InstructionView<'_, B, C> {
    #[inline]
    fn debug_loc(self) -> Option<DebugLoc> {
        self.as_erased().debug_loc()
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> InstructionView<'ctx, B, C> {
    pub(super) fn require_current_operand(
        self,
        role: OperandRole<BlockId<Dyn, B>>,
        index: u32,
        slot: ValueSlot,
    ) -> IrResult<()> {
        self.module.require_live(self.id)?;
        let current = self
            .data()
            .kind
            .find_operand(role, |block| BlockId::from_raw(self.module.id(), block));
        if current == Some((index, slot)) {
            Ok(())
        } else {
            Err(OperandEditError::StaleUse.into())
        }
    }

    fn make_occurrence(
        self,
        index: u32,
        slot: ValueSlot,
        role: OperandRole<BlockId<Dyn, B>>,
    ) -> Use<'ctx, B, C> {
        let value = Value::from_parts(slot, self.module, self.module.value_data(slot).ty);
        Use::new(self, value, role, index)
    }

    pub(super) fn stored_operand_occurrences(
        self,
    ) -> impl DoubleEndedIterator<Item = Use<'ctx, B, C>> + use<'ctx, B, C> {
        // Snapshot the edges before lending them. No downstream callback
        // runs under an operand-list borrow. Inline storage covers the
        // fixed-role instructions, including cmpxchg and insertelement.
        let mut inline = [None; 3];
        let mut spill = Vec::new();
        let mut next_inline = inline.iter_mut();
        let mut index = 0;
        self.data().kind.visit_operand_cells(
            |block| BlockId::from_raw(self.module.id(), block),
            |cell, role| {
                let entry = (index, cell.slot(), role);
                index += 1;
                if let Some(place) = next_inline.next() {
                    *place = Some(entry);
                } else {
                    spill.push(entry);
                }
            },
        );
        inline
            .into_iter()
            .flatten()
            .chain(spill)
            .map(move |(index, slot, role)| self.make_occurrence(index, slot, role))
    }
}

// `IsValue` requires `Copy` (every other implementer is a thin Copy
// handle). `Instruction<state::Attached>` is intentionally `!Copy`
// (Doctrine D2: linear-typed handle for irreversible operations like
// `erase_from_parent`). Use [`Instruction::to_erased`] (inherent,
// `&self`) when an erased view is needed.
impl<'ctx, B: ModuleBrand + 'ctx> Typed<'ctx, B> for Instruction<'ctx, state::Attached, B> {
    #[inline]
    fn ty(self) -> Type<'ctx, B> {
        Instruction::ty(&self)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx> HasName<'ctx, B> for Instruction<'ctx, state::Attached, B> {
    #[inline]
    fn name(self) -> Option<String> {
        Instruction::name(&self)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx> SetName<'ctx, B> for Instruction<'ctx, state::Attached, B> {
    #[inline]
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        Instruction::set_name(&self, key, name)
    }
    #[inline]
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        Instruction::clear_name(&self, key)
    }
}
impl<B: ModuleBrand> HasDebugLoc for Instruction<'_, state::Attached, B> {
    #[inline]
    fn debug_loc(self) -> Option<DebugLoc> {
        self.to_erased().debug_loc()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Value<'ctx, B, C>>
    for InstructionView<'ctx, B, C>
{
    type Error = IrError;
    fn try_from(v: Value<'ctx, B, C>) -> IrResult<Self> {
        // The value retains its owner but can outlive erasure.
        let id = v.slot_trusting_same_module();
        let data = v.module.live_value_data(id)?;
        match data.kind {
            ValueKindData::Instruction(_) => Ok(Self {
                id,
                module: v.module,
                ty: data.ty,
            }),
            _ => Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::Instruction,
                got: v.category().into(),
            }),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> From<Instruction<'ctx, state::Attached, B>> for Value<'ctx, B> {
    #[inline]
    fn from(i: Instruction<'ctx, state::Attached, B>) -> Self {
        Instruction::to_erased(&i)
    }
}

// --------------------------------------------------------------------------
// Analysis enums
// --------------------------------------------------------------------------

/// Per-opcode discriminator for the `cast` family, nested inside
/// [`InstructionKind::Cast`]. Mirrors LLVM's `CastInst` subclass hierarchy
/// (`TruncInst`, `ZExtInst`, ...): a `match` over `CastKind` names the exact
/// opcode instead of branching on a runtime [`CastOpcode`], and each handle
/// exposes the source type the IR grammar guarantees (pointer-source casts
/// return [`PointerValue`](crate::PointerValue) from `src()`).
///
/// Deliberately **exhaustive** for the same reason as [`InstructionKind`].
#[derive(Branded)]
#[branded(Debug)]
pub enum CastKind<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Trunc(TruncInst<'ctx, B, C>),
    Zext(ZextInst<'ctx, B, C>),
    Sext(SextInst<'ctx, B, C>),
    FpTrunc(FpTruncInst<'ctx, B, C>),
    FpExt(FpExtInst<'ctx, B, C>),
    FpToUi(FpToUiInst<'ctx, B, C>),
    FpToSi(FpToSiInst<'ctx, B, C>),
    UiToFp(UiToFpInst<'ctx, B, C>),
    SiToFp(SiToFpInst<'ctx, B, C>),
    PtrToAddr(PtrToAddrInst<'ctx, B, C>),
    PtrToInt(PtrToIntInst<'ctx, B, C>),
    IntToPtr(IntToPtrInst<'ctx, B, C>),
    BitCast(BitCastInst<'ctx, B, C>),
    AddrSpaceCast(AddrSpaceCastInst<'ctx, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for CastKind<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> CastKind<'ctx, B, C> {
    /// The cast opcode, recovered from the active variant.
    pub fn opcode(&self) -> CastOpcode {
        match self {
            Self::Trunc(_) => CastOpcode::Trunc,
            Self::Zext(_) => CastOpcode::Zext,
            Self::Sext(_) => CastOpcode::Sext,
            Self::FpTrunc(_) => CastOpcode::FpTrunc,
            Self::FpExt(_) => CastOpcode::FpExt,
            Self::FpToUi(_) => CastOpcode::FpToUi,
            Self::FpToSi(_) => CastOpcode::FpToSi,
            Self::UiToFp(_) => CastOpcode::UiToFp,
            Self::SiToFp(_) => CastOpcode::SiToFp,
            Self::PtrToAddr(_) => CastOpcode::PtrToAddr,
            Self::PtrToInt(_) => CastOpcode::PtrToInt,
            Self::IntToPtr(_) => CastOpcode::IntToPtr,
            Self::BitCast(_) => CastOpcode::BitCast,
            Self::AddrSpaceCast(_) => CastOpcode::AddrSpaceCast,
        }
    }

    /// The source operand, erased to [`Value`]. Use the concrete handle
    /// inside a variant arm for the pointer-typed `src()` where available.
    pub fn src(&self) -> Value<'ctx, B, C> {
        match self {
            Self::Trunc(i) => i.src(),
            Self::Zext(i) => i.src(),
            Self::Sext(i) => i.src(),
            Self::FpTrunc(i) => i.src(),
            Self::FpExt(i) => i.src(),
            Self::FpToUi(i) => i.src(),
            Self::FpToSi(i) => i.src(),
            Self::UiToFp(i) => i.src(),
            Self::SiToFp(i) => i.src(),
            Self::PtrToAddr(i) => i.src().as_erased(),
            Self::PtrToInt(i) => i.src().as_erased(),
            Self::IntToPtr(i) => i.src(),
            Self::BitCast(i) => i.src(),
            Self::AddrSpaceCast(i) => i.src().as_erased(),
        }
    }

    /// Read-only erased instruction view for this cast.
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        match self {
            Self::Trunc(i) => i.as_view(),
            Self::Zext(i) => i.as_view(),
            Self::Sext(i) => i.as_view(),
            Self::FpTrunc(i) => i.as_view(),
            Self::FpExt(i) => i.as_view(),
            Self::FpToUi(i) => i.as_view(),
            Self::FpToSi(i) => i.as_view(),
            Self::UiToFp(i) => i.as_view(),
            Self::SiToFp(i) => i.as_view(),
            Self::PtrToAddr(i) => i.as_view(),
            Self::PtrToInt(i) => i.as_view(),
            Self::IntToPtr(i) => i.as_view(),
            Self::BitCast(i) => i.as_view(),
            Self::AddrSpaceCast(i) => i.as_view(),
        }
    }

    /// Widen to the erased [`Value`] handle (the cast's result).
    ///
    /// Borrows rather than consumes.
    pub fn to_erased(&self) -> Value<'ctx, B, C> {
        match self {
            Self::Trunc(i) => i.to_erased(),
            Self::Zext(i) => i.to_erased(),
            Self::Sext(i) => i.to_erased(),
            Self::FpTrunc(i) => i.to_erased(),
            Self::FpExt(i) => i.to_erased(),
            Self::FpToUi(i) => i.to_erased(),
            Self::FpToSi(i) => i.to_erased(),
            Self::UiToFp(i) => i.to_erased(),
            Self::SiToFp(i) => i.to_erased(),
            Self::PtrToAddr(i) => i.to_erased(),
            Self::PtrToInt(i) => i.to_erased(),
            Self::IntToPtr(i) => i.to_erased(),
            Self::BitCast(i) => i.to_erased(),
            Self::AddrSpaceCast(i) => i.to_erased(),
        }
    }
}

/// Result-type discriminator for `phi` nodes, nested inside
/// [`InstructionKind::Phi`]. The active variant is chosen from the phi's
/// result type at classification time, so the handle you get back narrows
/// correctly: an integer phi yields [`PhiInst`] (with `as_int_value`), a
/// float phi yields [`FpPhiInst`] (`as_float_value`), a pointer phi yields
/// [`PointerPhiInst`] (`as_pointer_value`), and everything else (vector,
/// array, struct) yields the erased [`OtherPhiInst`]. This removes the old
/// bug where every rediscovered phi came back integer-flavored and
/// `as_int_value()` lied on `f64`/pointer phis.
///
/// Deliberately **exhaustive** for the same reason as [`InstructionKind`].
#[derive(Branded)]
#[branded(Debug)]
pub enum PhiKind<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Int(PhiInst<'ctx, IntDyn, B, C>),
    Fp(FpPhiInst<'ctx, FloatDyn, B, C>),
    Ptr(PointerPhiInst<'ctx, crate::SpaceDyn, B, C>),
    Other(OtherPhiInst<'ctx, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for PhiKind<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> PhiKind<'ctx, B, C> {
    /// Number of incoming `(value, block)` edges, independent of variant.
    pub fn incoming_count(&self) -> usize {
        match self {
            Self::Int(p) => p.incoming_count(),
            Self::Fp(p) => p.incoming_count(),
            Self::Ptr(p) => p.incoming_count(),
            Self::Other(p) => p.incoming_count(),
        }
    }

    /// Read the `(value, block label)` pair at `index`, independent of
    /// variant. The value comes back type-erased (`Value`), which is all a
    /// value-only consumer needs; the per-variant handles keep the narrowed
    /// accessors.
    pub fn incoming(&self, index: usize) -> IrResult<(Value<'ctx, B, C>, BlockId<Dyn, B>)> {
        match self {
            Self::Int(p) => p.incoming(index),
            Self::Fp(p) => p.incoming(index),
            Self::Ptr(p) => p.incoming(index),
            Self::Other(p) => p.incoming(index),
        }
    }

    /// Iterate the `(value, block label)` incoming pairs in declaration
    /// order, independent of variant — the same pairs [`Self::incoming`]
    /// yields by index. Mirrors walking `PHINode::blocks()`/
    /// `incoming_values()`. Snapshots the incoming list up front (like
    /// [`SwitchInst::cases`](crate::SwitchInst::cases)), so callers may
    /// mutate the phi while iterating. The per-variant handles keep the
    /// narrowed accessors.
    pub fn incomings(
        &self,
    ) -> impl ExactSizeIterator<Item = (Value<'ctx, B, C>, BlockId<Dyn, B>)>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, B, C> {
        let entries: Vec<(Value<'ctx, B, C>, BlockId<Dyn, B>)> = match self {
            Self::Int(p) => p.incomings().collect(),
            Self::Fp(p) => p.incomings().collect(),
            Self::Ptr(p) => p.incomings().collect(),
            Self::Other(p) => p.incomings().collect(),
        };
        entries.into_iter()
    }

    /// Remove the incoming `(value, block)` pair at `index` and return the
    /// removed value, independent of variant — the variant-independent form of
    /// [`PhiInst::remove_incoming`](crate::PhiInst::remove_incoming), which is
    /// the shape a CFG rewriter reaching a phi through rediscovery wants.
    /// Mirrors `PHINode::removeIncomingValue`, including its
    /// order-not-preserved backfill; see
    /// [`PhiInst::remove_incoming`](crate::PhiInst::remove_incoming) for the
    /// empty-phi contract.
    pub fn remove_incoming(
        &self,
        layout: &mut LayoutToken<'ctx, B>,
        index: usize,
    ) -> IrResult<Value<'ctx, B, C>>
    where
        C: CanMutate,
    {
        match self {
            Self::Int(p) => p.remove_incoming(layout, index),
            Self::Fp(p) => p.remove_incoming(layout, index),
            Self::Ptr(p) => p.remove_incoming(layout, index),
            Self::Other(p) => p.remove_incoming(layout, index),
        }
    }

    /// Read-only erased instruction view for this phi.
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        match self {
            Self::Int(p) => p.as_view(),
            Self::Fp(p) => p.as_view(),
            Self::Ptr(p) => p.as_view(),
            Self::Other(p) => p.as_view(),
        }
    }

    /// Widen to the erased [`Value`] handle (the phi's result).
    ///
    /// Borrows rather than consumes.
    pub fn to_erased(&self) -> Value<'ctx, B, C> {
        match self {
            Self::Int(p) => p.to_erased(),
            Self::Fp(p) => p.to_erased(),
            Self::Ptr(p) => p.to_erased(),
            Self::Other(p) => p.to_erased(),
        }
    }
}

/// Read-only opcode discriminator for non-terminator opcodes.
///
/// Deliberately **exhaustive**: a downstream `match` over this enum must
/// name every opcode. Adding an opcode is a breaking change that fails to
/// compile in every pass that has not considered it — that compile error
/// is the safety feature (a silent `_` fallthrough would let a new opcode
/// take whatever behavior the wildcard happens to have).
#[derive(Branded)]
#[branded(Debug)]
pub enum InstructionKind<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Add(AddKind<'ctx, B, C>),
    Sub(SubKind<'ctx, B, C>),
    Mul(MulKind<'ctx, B, C>),
    Udiv(UdivKind<'ctx, B, C>),
    Sdiv(SdivKind<'ctx, B, C>),
    Urem(UremKind<'ctx, B, C>),
    Srem(SremKind<'ctx, B, C>),
    Shl(ShlKind<'ctx, B, C>),
    Lshr(LshrKind<'ctx, B, C>),
    Ashr(AshrKind<'ctx, B, C>),
    And(AndKind<'ctx, B, C>),
    Or(OrKind<'ctx, B, C>),
    Xor(XorKind<'ctx, B, C>),
    Fadd(FaddKind<'ctx, B, C>),
    Fsub(FsubKind<'ctx, B, C>),
    Fmul(FmulKind<'ctx, B, C>),
    Fdiv(FdivKind<'ctx, B, C>),
    Frem(FremKind<'ctx, B, C>),
    Fcmp(FcmpKind<'ctx, B, C>),
    Alloca(AllocaInst<'ctx, B, C>),
    Load(LoadInst<'ctx, B, C>),
    Store(StoreInst<'ctx, B, C>),
    Gep(GepInst<'ctx, B, C>),
    Call(CallInst<'ctx, Dyn, B, C>),
    Select(SelectInst<'ctx, B, C>),
    Cast(CastKind<'ctx, B, C>),
    Icmp(IcmpKind<'ctx, B, C>),
    Fneg(FnegKind<'ctx, B, C>),
    Freeze(FreezeInst<'ctx, B, C>),
    VaArg(VaArgInst<'ctx, B, C>),
    ExtractValue(ExtractValueInst<'ctx, B, C>),
    InsertValue(InsertValueInst<'ctx, B, C>),
    ExtractElement(ExtractElementInst<'ctx, B, C>),
    InsertElement(InsertElementInst<'ctx, B, C>),
    ShuffleVector(ShuffleVectorInst<'ctx, B, C>),
    Fence(FenceInst<'ctx, B, C>),
    AtomicCmpXchg(AtomicCmpXchgInst<'ctx, B, C>),
    LandingPad(LandingPadInst<'ctx, TermClosed, B, C>),
    CleanupPad(CleanupPadInst<'ctx, B, C>),
    CatchPad(CatchPadInst<'ctx, B, C>),
    AtomicRmw(AtomicRmwInst<'ctx, B, C>),
    Phi(PhiKind<'ctx, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for InstructionKind<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> InstructionKind<'ctx, B, C> {
    fn as_view(&self) -> InstructionView<'ctx, B, C> {
        match self {
            Self::Add(i) => i.as_view(),
            Self::Sub(i) => i.as_view(),
            Self::Mul(i) => i.as_view(),
            Self::Udiv(i) => i.as_view(),
            Self::Sdiv(i) => i.as_view(),
            Self::Urem(i) => i.as_view(),
            Self::Srem(i) => i.as_view(),
            Self::Shl(i) => i.as_view(),
            Self::Lshr(i) => i.as_view(),
            Self::Ashr(i) => i.as_view(),
            Self::And(i) => i.as_view(),
            Self::Or(i) => i.as_view(),
            Self::Xor(i) => i.as_view(),
            Self::Fadd(i) => i.as_view(),
            Self::Fsub(i) => i.as_view(),
            Self::Fmul(i) => i.as_view(),
            Self::Fdiv(i) => i.as_view(),
            Self::Frem(i) => i.as_view(),
            Self::Fcmp(i) => i.as_view(),
            Self::Alloca(i) => i.as_view(),
            Self::Load(i) => i.as_view(),
            Self::Store(i) => i.as_view(),
            Self::Gep(i) => i.as_view(),
            Self::Call(i) => i.as_view(),
            Self::Select(i) => i.as_view(),
            Self::Cast(i) => i.as_view(),
            Self::Icmp(i) => i.as_view(),
            Self::Fneg(i) => i.as_view(),
            Self::Freeze(i) => i.as_view(),
            Self::VaArg(i) => i.as_view(),
            Self::ExtractValue(i) => i.as_view(),
            Self::InsertValue(i) => i.as_view(),
            Self::ExtractElement(i) => i.as_view(),
            Self::InsertElement(i) => i.as_view(),
            Self::ShuffleVector(i) => i.as_view(),
            Self::Fence(i) => i.as_view(),
            Self::AtomicCmpXchg(i) => i.as_view(),
            Self::LandingPad(i) => i.as_view(),
            Self::CleanupPad(i) => i.as_view(),
            Self::CatchPad(i) => i.as_view(),
            Self::AtomicRmw(i) => i.as_view(),
            Self::Phi(i) => i.as_view(),
        }
    }

    /// If this is a binary operator (`add`..`frem`), a grouped [`BinaryOp`]
    /// view exposing the operand pair and opcode uniformly, so generic
    /// arithmetic code need not match all eighteen opcodes. Mirrors
    /// `dyn_cast<BinaryOperator>`.
    pub fn as_binary_op(&self) -> Option<BinaryOp<'ctx, B, C>> {
        let (value, opcode) = match self {
            Self::Add(h) => (h.erased_result(), BinaryOpcode::Add),
            Self::Sub(h) => (h.erased_result(), BinaryOpcode::Sub),
            Self::Mul(h) => (h.erased_result(), BinaryOpcode::Mul),
            Self::Udiv(h) => (h.erased_result(), BinaryOpcode::Udiv),
            Self::Sdiv(h) => (h.erased_result(), BinaryOpcode::Sdiv),
            Self::Urem(h) => (h.erased_result(), BinaryOpcode::Urem),
            Self::Srem(h) => (h.erased_result(), BinaryOpcode::Srem),
            Self::Shl(h) => (h.erased_result(), BinaryOpcode::Shl),
            Self::Lshr(h) => (h.erased_result(), BinaryOpcode::Lshr),
            Self::Ashr(h) => (h.erased_result(), BinaryOpcode::Ashr),
            Self::And(h) => (h.erased_result(), BinaryOpcode::And),
            Self::Or(h) => (h.erased_result(), BinaryOpcode::Or),
            Self::Xor(h) => (h.erased_result(), BinaryOpcode::Xor),
            Self::Fadd(h) => (h.erased_result(), BinaryOpcode::Fadd),
            Self::Fsub(h) => (h.erased_result(), BinaryOpcode::Fsub),
            Self::Fmul(h) => (h.erased_result(), BinaryOpcode::Fmul),
            Self::Fdiv(h) => (h.erased_result(), BinaryOpcode::Fdiv),
            Self::Frem(h) => (h.erased_result(), BinaryOpcode::Frem),
            _ => return None,
        };
        Some(BinaryOp::from_value(value, opcode))
    }

    /// Group comparisons for predicate inspection while retaining their
    /// classified shapes. Mirrors `dyn_cast<CmpInst>`.
    pub fn as_cmp(&self) -> Option<Cmp<'ctx, B, C>> {
        match self {
            Self::Icmp(h) => Some(Cmp::Integer(*h)),
            Self::Fcmp(h) => Some(Cmp::Floating(*h)),
            _ => None,
        }
    }
}

/// Read-only opcode discriminator for terminators.
///
/// Deliberately **exhaustive** for the same reason as [`InstructionKind`]:
/// a new terminator opcode must break every downstream `match`.
#[derive(Branded)]
#[branded(Debug)]
pub enum TerminatorKind<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Ret(RetInst<'ctx, B, C>),
    Br(BranchInst<'ctx, B, C>),
    Switch(SwitchInst<'ctx, TermClosed, B, IntDyn, C>),
    IndirectBr(IndirectBrInst<'ctx, TermClosed, B, C>),
    Invoke(InvokeInst<'ctx, Dyn, B, C>),
    Resume(ResumeInst<'ctx, B, C>),
    CatchReturn(CatchReturnInst<'ctx, B, C>),
    CleanupReturn(CleanupReturnInst<'ctx, B, C>),
    CatchSwitch(CatchSwitchInst<'ctx, TermClosed, B, C>),
    CallBr(CallBrInst<'ctx, B, C>),
    Unreachable(UnreachableInst<'ctx, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for TerminatorKind<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> TerminatorKind<'ctx, B, C> {
    fn as_view(&self) -> InstructionView<'ctx, B, C> {
        match self {
            Self::Ret(i) => i.as_view(),
            Self::Br(i) => i.as_view(),
            Self::Switch(i) => i.as_view(),
            Self::IndirectBr(i) => i.as_view(),
            Self::Invoke(i) => i.as_view(),
            Self::Resume(i) => i.as_view(),
            Self::CatchReturn(i) => i.as_view(),
            Self::CleanupReturn(i) => i.as_view(),
            Self::CatchSwitch(i) => i.as_view(),
            Self::CallBr(i) => i.as_view(),
            Self::Unreachable(i) => i.as_view(),
        }
    }
}

/// Total classification of an instruction: every instruction is either a
/// non-terminator ([`InstructionKind`]) or a terminator
/// ([`TerminatorKind`]). Unlike [`InstructionView::kind`] /
/// [`InstructionView::terminator_kind`] — which each return `None` for the
/// other category and so require the caller to remember which to call —
/// [`InstructionView::classify`] is total: it always names the category, so
/// a forgotten `is_terminator()` guard cannot mis-handle a terminator.
#[derive(Branded)]
#[branded(Debug)]
pub enum Classified<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    /// A non-terminator instruction.
    Inst(InstructionKind<'ctx, B, C>),
    /// A block terminator.
    Term(TerminatorKind<'ctx, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for Classified<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> Classified<'ctx, B, C> {
    fn view(&self) -> InstructionView<'ctx, B, C> {
        match self {
            Self::Inst(kind) => kind.as_view(),
            Self::Term(kind) => kind.as_view(),
        }
    }

    /// Snapshot the instruction's data operand occurrences in registration
    /// order. Repeated values keep distinct roles. PHI occurrences keep their
    /// predecessor; successor edges are separate from data operands.
    ///
    /// Use the concrete opcode handle for shape-preserving named operands.
    /// Worklists can retain an occurrence's [`Use::operand_id`] explicitly.
    pub fn operand_occurrences(
        &self,
    ) -> IrResult<impl DoubleEndedIterator<Item = Use<'ctx, B, C>> + use<'ctx, B, C>> {
        let view = self.view();
        view.module.require_live(view.id)?;
        Ok(view.stored_operand_occurrences())
    }

    /// Observe the data operand with this role, if present. A PHI role
    /// identifies both its predecessor and its incoming-list occurrence.
    pub fn operand_occurrence(
        &self,
        role: OperandRole<BlockId<Dyn, B>>,
    ) -> IrResult<Option<Use<'ctx, B, C>>> {
        let view = self.view();
        view.module.require_live(view.id)?;
        Ok(view
            .data()
            .kind
            .find_operand(role, |block| BlockId::from_raw(view.module.id(), block))
            .map(|(index, slot)| view.make_occurrence(index, slot, role)))
    }

    /// Retain the current editable occurrence at `role`. Binary arithmetic
    /// and logic, floating-point negation and comparison, loads, stores and
    /// GEP indices support this edit. For a PHI, use [`PhiKind::incoming_target`].
    ///
    /// A later change to the user expires the target, including when a
    /// subsequent edit restores the old operand.
    pub fn operand_target(&self, role: OperandRole<BlockId<Dyn, B>>) -> IrResult<OperandTarget<B>> {
        let user = self.view();
        user.module.require_live(user.id)?;
        let kind = &user.data().kind;
        kind.require_editable_operand(role)?;
        let (_, slot) = kind
            .find_operand(role, |block| BlockId::from_raw(user.module.id(), block))
            .ok_or_else(|| OperandEditError::MissingRole {
                opcode: kind.opcode(),
            })?;
        let expected = ValueId::from_raw(user.module.id(), slot);
        Ok(OperandTarget {
            observed: ObservedOperand::capture(user, expected)?,
            role,
        })
    }
}

/// An instruction view statically known **not** to be a terminator. The
/// checked constructor behind [`InstructionView::as_non_terminator`] also
/// serves pass iterators and worklists. Pass mutators accept only this, so
/// erasing a terminator is a *compile* error rather than a runtime
/// rejection — a terminator-erase that would break a `PatchBody` pass's
/// "CFG preserved" floor is unrepresentable.
///
/// `C` is the wrapped view's capability. The mutators that take one accept
/// any capability: naming the instruction to erase is not mutating it, and
/// the pass context performing the erase carries the authority.
#[derive(Branded)]
pub struct NonTerminator<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    view: InstructionView<'ctx, B, C>,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for NonTerminator<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> NonTerminator<'ctx, B, C> {
    /// The underlying read-only instruction view.
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        self.view
    }

    /// Widen to the erased [`Value`] handle (the instruction's result).
    ///
    /// The handle is `Copy`, so it stays usable afterwards.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        self.view.to_erased()
    }

    /// The caller has admitted the owner. Check liveness, category and
    /// opcode with one arena access, including for a queued value ID.
    #[inline]
    pub(super) fn try_from_slot(id: ValueSlot, module: ModuleRef<'ctx, B, C>) -> Option<Self> {
        Self::from_value_data(id, module, module.live_value_data(id).ok()?)
    }

    /// Classify a live slot when the encompassing walk admitted coherence.
    #[inline]
    pub(super) fn try_from_coherent_slot(
        id: ValueSlot,
        module: ModuleRef<'ctx, B, C>,
    ) -> Option<Self> {
        Self::from_value_data(
            id,
            module,
            module.live_value_data_in_coherent_module(id).ok()?,
        )
    }

    /// Classify a slot from an admitted or historical instruction list.
    /// The arena retains its immutable category, opcode and type after erasure.
    #[inline]
    pub(super) fn from_stored_slot(id: ValueSlot, module: ModuleRef<'ctx, B, C>) -> Option<Self> {
        Self::from_value_data(id, module, module.value_data(id))
    }

    #[inline]
    fn from_value_data(
        id: ValueSlot,
        module: ModuleRef<'ctx, B, C>,
        data: &ValueData,
    ) -> Option<Self> {
        let ValueKindData::Instruction(inst) = &data.kind else {
            return None;
        };
        (!inst.kind.is_terminator()).then_some(Self {
            view: InstructionView {
                id,
                module,
                ty: data.ty,
            },
        })
    }
}

/// Crate-internal: put a new instruction into `module`'s value arena, in
/// block `parent` (or in none), and register it in each operand's use list —
/// the arena half of every `Instruction` constructor. Upstream's constructors
/// thread each `Use` into its operand's use list as they fill the operands
/// (`User::setOperand`, `lib/IR/User.cpp`), and a block successor is a `Use`
/// too (`BranchInst`, `SwitchInst`, `InvokeInst`, …), so the successors are
/// registered after the value operands, which is the operand-index order
/// every one of those constructors uses.
///
/// [`IrBuilder`](crate::IrBuilder) links the result into its insertion block;
/// the detached constructors leave it in none, as `Instruction::Create` with
/// no insert position does. `name` is stored on the value itself, which is
/// where a parentless instruction keeps one until it joins a function.
pub(crate) fn push_instruction(
    edit: &PendingSemanticEdit<'_>,
    ty: TypeSlot,
    parent: Option<ValueSlot>,
    kind: InstructionKindData,
    name: Option<String>,
) -> ValueSlot {
    let module = edit.core();
    let id = edit.push_value(build_instruction_value(ty, parent, kind, name));
    let ValueKindData::Instruction(instruction) = &module.context().value_data(id).kind else {
        unreachable!("new instruction slot");
    };
    register_instruction_uses(edit, id, &instruction.kind);
    id
}

/// Register the operands of an instruction whose operands are finalized.
pub(super) fn register_instruction_uses(
    edit: &PendingSemanticEdit<'_>,
    id: ValueSlot,
    kind: &InstructionKindData,
) {
    if matches!(kind, InstructionKindData::Phi(_)) {
        edit.index_phi_placement(id);
    }
    kind.visit_operand_cells(
        |_| (),
        |cell, _| {
            edit.add_use(cell.slot(), ValueUse::Instruction(id));
        },
    );
    for operand in kind.block_operand_ids() {
        edit.add_use(operand, ValueUse::Instruction(id));
    }
}

/// Crate-internal: create `kind` named `name` in no block, as an `Instruction`
/// constructor with no insert position does, and hand back the linear handle,
/// which the caller must insert or drop. A `void` instruction is left
/// unnamed, as the builders leave one; upstream's `Value::setName` asserts
/// instead, and [`Value::set_name`] refuses (`docs/divergences.md`, the
/// `setNameImpl` assertions entry).
pub(crate) fn create_detached_instruction<'ctx, B: ModuleBrand + 'ctx>(
    layout: &mut LayoutToken<'ctx, B>,
    ty: TypeSlot,
    kind: impl crate::instr_types::IntoInstructionKind,
    name: &str,
    debug_source: Option<ValueSlot>,
) -> IrResult<Instruction<'ctx, state::Detached, B>> {
    let module = layout.module().capability_ref();
    let named = !name.is_empty() && !Type::<B>::new(ty, module).is_void();
    if named {
        crate::value_symbol_table::ValueSymbolTable::validate_name(name)?;
    }
    let edit = layout.publication_authority().begin_semantic_edit()?;
    let id = push_instruction(
        &edit,
        ty,
        None,
        kind.into_kind(&edit),
        named.then(|| name.to_owned()),
    );
    if let Some(source) = debug_source {
        copy_debug_location(&edit, source, id);
    }
    edit.complete();
    Ok(Instruction {
        id,
        module,
        ty,
        _state: core::marker::PhantomData,
    })
}

/// Crate-internal: `To->setDebugLoc(From->getDebugLoc())` — copy `from`'s
/// `!dbg` attachment, and no other, onto `to`. An instruction's debug location
/// is its `!dbg` attachment in llvmkit (the `DebugLoc` handle on a value is
/// reserved and always empty), so this is the whole of the upstream statement.
/// Both are instructions of `module`.
pub(crate) fn copy_debug_location(edit: &PendingSemanticEdit<'_>, from: ValueSlot, to: ValueSlot) {
    let module = edit.core();
    let (ValueKindData::Instruction(from), ValueKindData::Instruction(to)) = (
        &module.context().value_data(from).kind,
        &module.context().value_data(to).kind,
    ) else {
        unreachable!("copy_debug_location invariant: both slots name instructions")
    };
    let location = from.metadata.borrow().get(&MetadataAttachmentKind::Dbg);
    if let Some(location) = location {
        to.invalidate_match();
        to.metadata
            .write(edit)
            .insert(MetadataAttachmentKind::Dbg, location);
    }
}

/// Crate-internal helper: create a `ValueData` for an instruction with
/// the given parent block and kind payload.
pub(super) fn build_instruction_value(
    ty: TypeSlot,
    parent_bb: Option<ValueSlot>,
    kind: InstructionKindData,
    name: Option<String>,
) -> ValueData {
    ValueData {
        ty,
        name: PublicationStorage::new(name),
        debug_loc: None,
        kind: ValueKindData::Instruction(InstructionData::new(parent_bb, kind)),
        use_list: UseListStorage::new(),
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> core::fmt::Display
    for InstructionView<'ctx, B, C>
{
    /// Print a single instruction line. Mirrors LLVM's `Value::print`
    /// for instruction-category values.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let module = self.module.module();
        let label_ty = module
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        // An instruction in no block has no function to number its locals,
        // exactly as one whose block has no parent function: upstream's
        // `Instruction::print` takes the same fallback when `getParent()` is
        // null.
        let parent_fn_id = self.parent_slot().and_then(|parent_id| {
            BasicBlock::<'ctx, Dyn, Unterminated, B, BlockParamsDyn, C>::from_parts(
                parent_id,
                self.module,
                label_ty,
            )
            .parent_id()
        });
        let slots = match parent_fn_id {
            Some(parent_fn_id) => {
                let parent_fn =
                    FunctionValue::<'_, Dyn, B, C>::from_parts_unchecked(parent_fn_id, self.module);
                SlotTracker::for_function(parent_fn)
            }
            None => SlotTracker::empty(),
        };
        fmt_instruction(f, self, &slots)
    }
}

impl<'ctx, S: state::InstructionState, B: ModuleBrand + 'ctx> core::fmt::Display
    for Instruction<'ctx, S, B>
{
    /// Print a single instruction line. Mirrors LLVM's `Value::print`
    /// for instruction-category values.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.as_view().fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        AtomicRmwBinOp, AtomicRmwConfig, AtomicRmwOrdering, BlockError, Dyn, IrBuilder, IrError,
        IrResult, Linkage, Module, SyncScope,
    };

    /// llvmkit-specific. AtomicRMWInst::getValOperand (llvm/include/llvm/IR/Instructions.h)
    /// is operand 1. User::setOperand (llvm/include/llvm/IR/User.h) changes that
    /// occurrence alone, even when both operands originally name the same value.
    #[test]
    fn atomic_exchange_publishes_only_the_selected_use_and_expires_the_match() -> IrResult<()> {
        let mut module = Module::dynamic("exchange")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let pointer = ir.ptr_type_in::<0>().as_type();
        let signature = ir.function_type(ir.void_type().as_type(), [pointer, pointer])?;
        let f = key
            .globals()
            .add_function_dyn("f", signature, Linkage::External)?;
        let g = key
            .globals()
            .add_function_dyn("g", signature, Linkage::External)?;
        let original = ir.resolve(f)?.param(0)?.as_erased();
        let replacement = ir.resolve(f)?.param(1)?.as_erased();
        let unrelated = ir.resolve(g)?.param(0)?.as_erased();
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let builder = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
        let address = crate::PointerValue::<crate::Space<0>, _>::try_from(original)?;
        let exchange = builder.atomicrmw(
            AtomicRmwBinOp::Xchg,
            address,
            original,
            AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System),
            "exchange",
        )?;
        builder.ret_void()?;
        let exchange = ir.resolve(exchange)?;
        let observed = exchange.as_view().data().observe_match();

        exchange.set_value_operand(&mut key, original)?;
        assert!(matches!(
            exchange.set_value_operand(&mut key, unrelated),
            Err(IrError::Block(BlockError::BlockNotInFunction))
        ));
        assert_eq!(observed.strong_count(), 1);
        assert_eq!(original.num_uses()?, 2);
        assert_eq!(unrelated.num_uses()?, 0);

        exchange.set_value_operand(&mut key, replacement)?;
        assert_eq!(observed.strong_count(), 0);
        assert_eq!(exchange.pointer().as_erased().id(), original.id());
        let crate::AtomicRmwValues::ScalarPointer(values) = exchange.values() else {
            panic!("expected pointer exchange");
        };
        assert_eq!(values.value_operand().as_erased().id(), replacement.id());
        assert_eq!(values.result().as_erased().id(), exchange.to_erased().id());
        assert_eq!(original.num_uses()?, 1);
        assert_eq!(replacement.num_uses()?, 1);
        module.verify().map(|_| ())
    }
}
