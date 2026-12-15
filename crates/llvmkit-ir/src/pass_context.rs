//! Pass-author context types.
//!
//! The pass drivers hand these narrow contexts to a pass's `run` instead of raw
//! module storage. A read-only ([`Inspect`]) context exposes verified views and
//! infallible analysis queries but no `mutate()`; a mutating rung's context
//! yields its mutator ([`FnPatch`]/[`FnReshape`]/[`ModuleEditor`]) only through
//! the *consuming* [`FnCx::mutate`]/[`ModCx::mutate`], so once a pass has begun
//! mutating, the all-preserved report is no longer spellable (the context was
//! moved). The mutator's `done()` reports exactly the rung's preservation
//! floor, and its surface is cut to match that floor: only [`ModuleEditor`],
//! whose floor is `none()`, hands out the module's declaration capability
//! ([`ModuleEditor::module_mut`] `-> &Module<Unverified>`). The function rungs see
//! the module through the read-only [`FnPatch::module`], which still carries the
//! preservation-neutral type constructors — so "declared body-patching, then
//! declared a global" has no spelling.
//!
//! [`Inspect`]: crate::Inspect
//!
//! # Example: a mutating module pass
//!
//! A `RewriteModule` module pass reaches the raw module token through its
//! mutator and adds a global; because the rung mutates, the driver returns
//! `Module<Unverified>`.
//!
//! ```
//! use llvmkit_ir::{Analyses, IrError, IrResult, ModCx, ModReport, Module, ModuleBrand,
//!     ModulePass, RewriteModule, Unverified, module_new, run_module_pass};
//!
//! struct AddMarkerGlobal;
//!
//! impl<B: ModuleBrand> ModulePass<B> for AddMarkerGlobal {
//!     type Access = RewriteModule;
//!     type Requires = ();
//!     const NAME: &'static str = "add-marker-global";
//!
//!     fn run<'edit, 'context>(
//!         &mut self,
//!         cx: ModCx<'edit, '_, '_, 'context, B, RewriteModule, ()>,
//!     ) -> IrResult<ModReport>
//!     where
//!         'context: 'edit,
//!         Self: 'context,
//!     {
//!         let mut rewrite = cx.mutate(); // consumes `cx`; no all-preserved report left
//!         rewrite.globals().add_global("marker", 0i32)?; // literal initializer
//!         Ok(rewrite.done()) // RewriteModule floor: nothing preserved
//!     }
//! }
//!
//! fn main() -> Result<(), IrError> {
//!     let m = module_new!("mod-pass-doc")?;
//!     let verified = m.verify()?;
//!     let mut analyses = Analyses::new();
//!     let rewritten: Module<_, Unverified> =
//!         run_module_pass(AddMarkerGlobal, verified, &mut analyses)?;
//!     assert_eq!(rewritten.globals()?.len(), 1);
//!     let _ = rewritten.verify()?;
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use crate::layout_token::ConstantPublication;
use crate::{Branded, CrateOnly};
use core::iter::FusedIterator;
use core::marker::PhantomData;

use super::BasicBlock;
use super::IrResult;
use super::analysis::memory_ssa::RedundantLoads;
use super::basic_block::IntoBasicBlockLabel;
use super::block_params::BlockParamsDyn;
use super::block_state::{Terminated, Unterminated};
use super::capability::{Capability, ReadOnly};
use super::constants::ConstantIntValue;
use super::error::{
    BlockError, CfgEditError, EditedTerminator, InstructionCloneError, IrError, OperandEditError,
    PhiEditError, PhiInsertionError, SwitchSuccessorEdit,
};
use super::function::{BlockPlacement, FunctionBasicBlocks, FunctionBlock, FunctionValue};
use super::instr_types::{BranchInstData, BranchKind, Opcode};
use super::instruction::InstructionKindData;
use super::instruction::{
    ComputationInstruction, ComputationTarget, Instruction, InstructionView, NonTerminator,
    OperandTarget, PhiIncomingTarget, PlacedInstruction, ReplaceableTerminator, TerminatorKind,
    state,
};
use super::intrinsics::IntrinsicId;
use super::ir_builder::constant_folder::ConstantFolder;
use super::ir_builder::folder::IrBuilderFolder;
use super::ir_builder::{InPass, InsertPoint, InsertionPlace, IrBuilder, PositionedBefore};
use super::layout_token::LayoutToken;
use super::marker::{Dyn, ReturnMarker};
use super::module::{
    AnalysisRevision, Module, ModuleBrand, ModuleId, ModuleRef, ModuleView, Unverified,
};
use super::pass_access::{
    FnAccess, ModAccess, MutatingFn, MutatingModule, PatchBody, ReshapeCfg, RewriteModule,
};
use super::phi_check::{
    check_incoming_availability, check_phi_incoming, describe_phi_violation, valid_phi_result_type,
};
use super::phi_insertion::{PhiInsertion, insert_phi_batch};
use super::r#type::{IrType, Type, TypeSlot, TypeSlotAccess};
use super::value::{IntoErasedValue, IsValue, Typed, Value, ValueSlot, ValueSlotAccess};
use super::value::{SealedValueSlot, ValueKindData, ValueUse};
use super::value_id::{BlockId, FunctionId, IntValueId, PhiValueId, ValueId, ViewIn};
use crate::dominators::{DominatorTree, DominatorTreeAnalysis};
use crate::pass_manager::analysis_manager::{
    AnalysisSelector, CfgIncremental, FunctionAnalysis, FunctionAnalysisList,
    FunctionAnalysisManager, ModuleAnalysis, ModuleAnalysisList, ModuleAnalysisManager,
    ModuleAnalysisSelector, PreservedAnalyses, RepairOutcome,
};
use crate::support::cfg_update::CfgUpdate;
use crate::transforms::utils::instruction_worklist::Worklist;
use crate::transforms::utils::local::{prepare_dead_instruction, salvage_debug_info};
use crate::{IntWidth, MetadataAttachmentKind, OperandRole, TailCallKind};

type InPassBeforeBuilder<'edit, 'module, B> =
    IrBuilder<'edit, 'module, B, ConstantFolder, InPass<PositionedBefore>, Dyn>;

/// Read-only view of a basic block under its owning module brand.
///
/// Stores the raw parts of the viewed block rather than a [`BasicBlock`]
/// (which is a deliberately non-`Copy` linear handle), so the read-only view
/// is `Copy` like its sibling [`FunctionView`].
///
/// Read-only by type (D8): the block and instruction handles it hands out are
/// [`ReadOnly`], so a walk reached through a pass context — an `Inspect` pass
/// included — cannot call a setter on them. A mutating rung edits through its
/// context's own entries, which take ids and witnesses of any capability.
#[derive(Branded)]
pub struct BasicBlockView<'ctx, B: ModuleBrand, Scope = ()> {
    id: ValueSlot,
    module: ModuleRef<'ctx, B, ReadOnly>,
    ty: TypeSlot,
    scope: PhantomData<fn(Scope) -> Scope>,
}

impl<'ctx, B: ModuleBrand + 'ctx> BasicBlockView<'ctx, B> {
    #[inline]
    pub(super) fn new<C: Capability>(
        block: BasicBlock<'ctx, Dyn, Terminated, B, BlockParamsDyn, C>,
    ) -> Self {
        // Internal: the view keeps the block's own parts, with its own module.
        Self {
            id: block.slot_trusting_same_module(),
            module: block.module.read_only(),
            ty: block.to_erased().ty().slot_trusting_same_module(),
            scope: PhantomData,
        }
    }
}

impl<'context, B: ModuleBrand> BasicBlockView<'context, B> {
    pub(super) fn with_function_scope<'module, 'function>(
        self,
        _: crate::InFunction<'module, 'function>,
    ) -> BasicBlockView<'context, B, crate::InFunction<'module, 'function>> {
        BasicBlockView {
            id: self.id,
            module: self.module,
            ty: self.ty,
            scope: PhantomData,
        }
    }
}

impl<'ctx, B: ModuleBrand, Scope> BasicBlockView<'ctx, B, Scope> {
    /// Underlying basic-block handle, at [`ReadOnly`].
    #[inline]
    pub(super) fn as_basic_block(
        &self,
    ) -> BasicBlock<'ctx, Dyn, Terminated, B, BlockParamsDyn, ReadOnly> {
        BasicBlock::from_parts(self.id, self.module, self.ty)
    }

    /// Storable, module-tagged id for the viewed block — the currency the
    /// CFG-edit surface speaks ([`FnReshape::edit_terminator`],
    /// [`FnReshape::split_block`], every `redirect_*`). The view itself borrows
    /// `'ctx`; the id does not, so this is how a pass stashes "which block" in
    /// a `Vec`, a map key, or a struct field.
    #[inline]
    pub fn id(&self) -> BlockId<Dyn, B> {
        self.as_basic_block().id()
    }

    /// Optional textual name.
    #[inline]
    pub fn name(&self) -> Option<String> {
        self.as_basic_block().name()
    }

    /// Read the stored list after the enclosing operation admitted the body.
    #[inline]
    pub(crate) fn stored_instructions(&self) -> BlockInstructionViews<'ctx, B> {
        self.instruction_views(self.as_basic_block().instruction_ids())
    }

    fn instruction_views(&self, ids: Vec<ValueSlot>) -> BlockInstructionViews<'ctx, B> {
        BlockInstructionViews {
            ids: ids.into_iter(),
            module: self.module,
        }
    }
}

impl<'ctx, B: ModuleBrand> BasicBlockView<'ctx, B> {
    /// Parent function of a live block, if attached. See
    /// [`BasicBlock::parent_function`] for admission errors.
    #[inline]
    pub fn parent_function(&self) -> IrResult<Option<FunctionView<'ctx, B>>> {
        Ok(self
            .as_basic_block()
            .parent_function()?
            .map(FunctionView::new))
    }

    /// Number of instructions in this live block. See
    /// [`BasicBlock::instruction_count`] for admission errors.
    #[inline]
    pub fn instruction_count(&self) -> IrResult<usize> {
        self.as_basic_block().instruction_count()
    }

    /// Snapshot this live block's read-only instruction views in program
    /// order. See [`BasicBlock::instructions`] for admission and the lifetime
    /// of the captured list.
    #[inline]
    pub fn instructions(&self) -> IrResult<BlockInstructionViews<'ctx, B>> {
        Ok(self.instruction_views(self.as_basic_block().admitted_instruction_ids()?))
    }

    /// Instructions in program order, each already paired with this block as a
    /// [`PlacedInstruction`]. Snapshot admission checks the block's liveness
    /// and owner once. The walk needs no per-item placement check.
    ///
    /// The view twin of
    /// [`BasicBlock::placed_instructions`](crate::BasicBlock::placed_instructions),
    /// and it exists for the same reason [`Self::instructions`] does: this is
    /// the block surface the read-only walk from
    /// [`ModuleView::functions`](crate::ModuleView::functions) hands out, so
    /// without it that walk would have to fall back to
    /// [`InstructionView::placed`]'s `Option` to reach the insert and move
    /// entries. Read the `BasicBlock` method's docs for what the witness does
    /// and does not prove.
    #[inline]
    pub fn placed_instructions(
        &self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = PlacedInstruction<'ctx, B, ReadOnly>>
        + DoubleEndedIterator
        + FusedIterator
        + use<'ctx, B>,
    > {
        self.as_basic_block().placed_instructions()
    }

    /// The first instruction anchor after PHIs and an EH pad, if present.
    /// See [`BasicBlock::first_insertion_anchor`] for the placement contract.
    #[inline]
    pub fn first_insertion_anchor(&self) -> IrResult<Option<PlacedInstruction<'ctx, B, ReadOnly>>> {
        self.as_basic_block().first_insertion_anchor()
    }

    /// Whether this live block currently has no instructions.
    /// Returns the same admission errors as [`Self::instruction_count`].
    #[inline]
    pub fn is_empty(&self) -> IrResult<bool> {
        self.as_basic_block().is_empty()
    }
}

impl<'ctx, 'module, 'function, B: ModuleBrand>
    BasicBlockView<'ctx, B, crate::InFunction<'module, 'function>>
{
    /// Parent function of this block during the admitted function read.
    #[inline]
    pub fn parent_function(&self) -> Option<FunctionView<'ctx, B>> {
        self.as_basic_block()
            .stored_parent_function()
            .map(FunctionView::new)
    }

    /// Capture the read-only instruction views in program order during
    /// this handler's admitted function read.
    pub fn instructions(&self) -> BlockInstructionViews<'ctx, B> {
        self.stored_instructions()
    }

    /// Number of instructions in this admitted block.
    #[inline]
    pub fn instruction_count(&self) -> usize {
        self.as_basic_block().stored_instruction_count()
    }

    /// Whether this admitted block has no instructions.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.instruction_count() == 0
    }

    /// Instruction views paired with their placement in this admitted block.
    pub fn placed_instructions(
        &self,
    ) -> impl ExactSizeIterator<Item = PlacedInstruction<'ctx, B, ReadOnly>>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, 'module, 'function, B> {
        self.as_basic_block().stored_placed_instructions()
    }

    /// The first legal insertion anchor in this admitted block, if present.
    pub fn first_insertion_anchor(&self) -> Option<PlacedInstruction<'ctx, B, ReadOnly>> {
        self.as_basic_block().stored_first_insertion_anchor()
    }
}

/// Historical instruction membership in program order, captured during a
/// block observation.
#[derive(Branded)]
#[branded(Debug)]
pub struct BlockInstructionViews<'ctx, B: ModuleBrand> {
    ids: std::vec::IntoIter<ValueSlot>,
    module: ModuleRef<'ctx, B, ReadOnly>,
}

impl<'ctx, B: ModuleBrand + 'ctx> Iterator for BlockInstructionViews<'ctx, B> {
    type Item = InstructionView<'ctx, B, ReadOnly>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let id = self.ids.next()?;
        Some(InstructionView::from_parts(id, self.module))
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.ids.size_hint()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> ExactSizeIterator for BlockInstructionViews<'ctx, B> {
    #[inline]
    fn len(&self) -> usize {
        self.ids.len()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DoubleEndedIterator for BlockInstructionViews<'ctx, B> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        let id = self.ids.next_back()?;
        Some(InstructionView::from_parts(id, self.module))
    }
}

// The inner `vec::IntoIter` is fused, and `next` forwards to it directly.
impl<'ctx, B: ModuleBrand + 'ctx> FusedIterator for BlockInstructionViews<'ctx, B> {}

impl<'ctx, 'module, 'function, B: ModuleBrand> IntoIterator
    for BasicBlockView<'ctx, B, crate::InFunction<'module, 'function>>
{
    type Item = InstructionView<'ctx, B, ReadOnly>;
    type IntoIter = BlockInstructionViews<'ctx, B>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.instructions()
    }
}

/// Read-only view of a function under its owning module brand. The function
/// it holds is [`ReadOnly`] (D8), whatever route it was reached by.
#[derive(Branded)]
pub struct FunctionView<'ctx, B: ModuleBrand> {
    function: FunctionValue<'ctx, Dyn, B, ReadOnly>,
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionView<'ctx, B> {
    /// The view of `function`, read-only whatever its capability.
    #[inline]
    pub(super) fn new<C: Capability>(function: FunctionValue<'ctx, Dyn, B, C>) -> Self {
        Self {
            function: function.read_only(),
        }
    }

    /// Underlying typed function handle in erased-return form, at
    /// [`ReadOnly`].
    #[inline]
    pub(super) fn as_function(self) -> FunctionValue<'ctx, Dyn, B, ReadOnly> {
        self.function
    }

    /// Storable, module-tagged id for the viewed function. The lifetime-free
    /// half of this view: stash the id, re-`view` it when a read is needed.
    #[inline]
    pub fn id(self) -> FunctionId<Dyn, B> {
        self.function.id()
    }

    /// Function name; [`None`] for an unnamed function.
    #[inline]
    pub fn name(self) -> Option<String> {
        self.function.name()
    }

    /// Owning module.
    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        self.function.module()
    }

    /// Entry block if the function is a definition. See
    /// [`FunctionValue::entry_block`] for admission.
    #[inline]
    pub fn entry_block(self) -> IrResult<Option<BasicBlockView<'ctx, B>>> {
        Ok(self.function.entry_block()?.map(BasicBlockView::new))
    }

    /// Snapshot this live function's basic blocks in insertion order. See
    /// [`FunctionValue::basic_blocks`] for admission.
    #[inline]
    pub fn basic_blocks(self) -> IrResult<FunctionBasicBlockViews<'ctx, B>> {
        Ok(FunctionBasicBlockViews {
            inner: self.function.basic_blocks()?,
        })
    }

    /// Block membership inside a verified or already admitted read.
    #[inline]
    pub(super) fn stored_basic_blocks(self) -> FunctionBasicBlockViews<'ctx, B> {
        FunctionBasicBlockViews {
            inner: self.function.stored_basic_blocks(),
        }
    }
}

/// Historical block membership of a read-only function view, in insertion
/// order. Returned by [`FunctionView::basic_blocks`].
#[derive(Branded)]
#[branded(Debug)]
pub struct FunctionBasicBlockViews<'ctx, B: ModuleBrand> {
    inner: FunctionBasicBlocks<'ctx, Dyn, B, ReadOnly>,
}

impl<'ctx, B: ModuleBrand + 'ctx> Iterator for FunctionBasicBlockViews<'ctx, B> {
    type Item = BasicBlockView<'ctx, B>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(BasicBlockView::new)
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> ExactSizeIterator for FunctionBasicBlockViews<'ctx, B> {
    #[inline]
    fn len(&self) -> usize {
        self.inner.len()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DoubleEndedIterator for FunctionBasicBlockViews<'ctx, B> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        self.inner.next_back().map(BasicBlockView::new)
    }
}

// The inner [`FunctionBasicBlocks`] is fused, and `next` forwards to it
// directly.
impl<'ctx, B: ModuleBrand + 'ctx> FusedIterator for FunctionBasicBlockViews<'ctx, B> {}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> From<FunctionValue<'ctx, R, B, C>>
    for FunctionView<'ctx, B>
{
    #[inline]
    fn from(function: FunctionValue<'ctx, R, B, C>) -> Self {
        Self::new(function.as_dyn())
    }
}

/// Names one function of a module **without borrowing it** — the argument shape
/// of every pass driver.
///
/// A driver consumes its `Module` by value (the `Verified` → `Unverified`
/// typestate move) and mints the function view *inside*, against the module it
/// now owns. A caller therefore cannot hand it a [`FunctionView`] carried across
/// that move; it hands over the lifetime-free id instead, which is the cycle-B
/// currency every declaration constructor already returns. Implemented for the
/// ids and, for convenience at call sites that are not moving the module, for
/// the borrowing handles too.
pub trait IntoFunctionId<B: ModuleBrand>: Copy {
    /// The named function's return-erased, module-tagged id.
    fn into_function_id(self) -> FunctionId<Dyn, B>;
}

impl<R: ReturnMarker, B: ModuleBrand> IntoFunctionId<B> for FunctionId<R, B> {
    #[inline]
    fn into_function_id(self) -> FunctionId<Dyn, B> {
        self.as_dyn()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> IntoFunctionId<B> for FunctionView<'ctx, B> {
    #[inline]
    fn into_function_id(self) -> FunctionId<Dyn, B> {
        self.id()
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> IntoFunctionId<B>
    for FunctionValue<'ctx, R, B, C>
{
    #[inline]
    fn into_function_id(self) -> FunctionId<Dyn, B> {
        self.as_dyn().id()
    }
}

/// Mutation-capable view of one function body.
#[derive(Branded)]
pub struct FunctionBody<'ctx, B: ModuleBrand> {
    function: FunctionValue<'ctx, Dyn, B, ReadOnly>,
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionBody<'ctx, B> {
    #[inline]
    pub(super) fn new(function: FunctionValue<'ctx, Dyn, B, ReadOnly>) -> Self {
        Self { function }
    }

    /// Read-only view of the same function.
    #[inline]
    pub fn as_view(self) -> FunctionView<'ctx, B> {
        FunctionView::new(self.function)
    }

    /// The function itself, at [`ReadOnly`]: a body's mutation goes through
    /// its blocks and the rung's mutator, never through the function's own
    /// setters — linkage, attributes and the like are module-level state no
    /// function rung's preservation floor accounts for (D8).
    #[inline]
    pub fn as_function(self) -> FunctionValue<'ctx, Dyn, B, ReadOnly> {
        self.function
    }

    /// Storable, module-tagged id for this function. Mirrors
    /// [`FunctionView::id`].
    #[inline]
    pub fn id(self) -> FunctionId<Dyn, B> {
        self.function.id()
    }

    /// Function name; [`None`] for an unnamed function.
    #[inline]
    pub fn name(self) -> Option<String> {
        self.function.name()
    }

    /// Entry block if the function is a definition, at [`ReadOnly`].
    /// Returns the same admission errors as [`FunctionValue::entry_block`].
    #[inline]
    pub fn entry_block(self) -> IrResult<Option<FunctionBlock<'ctx, Dyn, B, ReadOnly>>> {
        self.function.entry_block()
    }

    /// Snapshot this function's basic blocks in insertion order.
    #[inline]
    pub fn basic_blocks(self) -> IrResult<FunctionBasicBlocks<'ctx, Dyn, B, ReadOnly>> {
        self.function.basic_blocks()
    }
}

/// Iterator over read-only function views in module order.
pub struct ModuleFunctionViews<'ctx, B: ModuleBrand> {
    inner: Box<dyn ExactSizeIterator<Item = FunctionView<'ctx, B>> + 'ctx>,
}

impl<'ctx, B: ModuleBrand + 'ctx> ModuleFunctionViews<'ctx, B> {
    #[inline]
    pub(super) fn new(module: ModuleView<'ctx, B>) -> IrResult<Self> {
        Ok(Self {
            inner: Box::new(module.functions()?),
        })
    }
}

/// Prints how many views are left, not the views. The iterator is a
/// `Box<dyn ExactSizeIterator>`, which has no `Debug`; the remaining length
/// is the only thing about it that is both knowable and stable.
impl<B: ModuleBrand> core::fmt::Debug for ModuleFunctionViews<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ModuleFunctionViews")
            .field("remaining", &self.inner.len())
            .finish()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Iterator for ModuleFunctionViews<'ctx, B> {
    type Item = FunctionView<'ctx, B>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next()
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> ExactSizeIterator for ModuleFunctionViews<'ctx, B> {
    #[inline]
    fn len(&self) -> usize {
        self.inner.len()
    }
}

// Legitimate even through the `Box<dyn ExactSizeIterator>`: the sole
// constructor ([`Self::new`]) boxes [`ModuleView::functions`], whose concrete
// iterator is a `Map` over `vec::IntoIter` — fused — and `next` forwards to it
// directly. (`DoubleEndedIterator` is deliberately NOT offered here: the boxed
// `dyn ExactSizeIterator` erases it.)
impl<'ctx, B: ModuleBrand + 'ctx> FusedIterator for ModuleFunctionViews<'ctx, B> {}

// ==========================================================================
// capability-graded pass API — function report, entry context, and mutators
// ==========================================================================

/// The preservation and CFG edits witnessed when a function pass finishes.
///
/// Consuming [`FnCx::mutate`] fixes the editor's preservation floor. A
/// report is owned, so a pass could return one saved from an earlier run.
/// The driver checks the function and final analysis revision before
/// using the report to carry any cached result forward.
#[derive(Branded)]
#[branded(Debug)]
pub struct FnReport<B: ModuleBrand> {
    function: FunctionId<Dyn, B>,
    revision: AnalysisRevision,
    pa: PreservedAnalyses,
    cfg_updates: Vec<CfgUpdate<B>>,
}

impl<B: ModuleBrand> FnReport<B> {
    #[inline]
    pub(crate) fn from_pa(function: FunctionView<'_, B>, pa: PreservedAnalyses) -> Self {
        Self {
            function: function.id(),
            revision: function.module().analysis_revision(),
            pa,
            cfg_updates: Vec::new(),
        }
    }

    fn from_editor<A: FnAccess>(
        function: FunctionView<'_, B>,
        before: AnalysisRevision,
        cfg_updates: Vec<CfgUpdate<B>>,
    ) -> Self {
        let revision = function.module().analysis_revision();
        let pa = if revision == before {
            PreservedAnalyses::all()
        } else if before.same_shared_state(revision) {
            A::preserved_floor()
        } else {
            // A new constant user may change reverse uses beyond this body.
            PreservedAnalyses::none()
        };
        Self {
            function: function.id(),
            revision,
            pa,
            cfg_updates,
        }
    }

    /// The driver observed `before` at entry, fencing the first write.
    /// A report predating a write cannot name the resulting revision.
    /// With no write, a nonempty log would replay a previous transition.
    pub(crate) fn for_run(
        mut self,
        function: FunctionView<'_, B>,
        before: AnalysisRevision,
    ) -> (PreservedAnalyses, Vec<CfgUpdate<B>>) {
        if self.function != function.id()
            || !function.module().matches_analysis_revision(self.revision)
            || (self.revision == before && !self.cfg_updates.is_empty())
        {
            return (PreservedAnalyses::none(), Vec::new());
        }
        // The entire run can include several editor loans. Shared changes
        // invalidate across functions. Keep the log for CFG verification.
        if !before.same_shared_state(self.revision)
            || (self.revision != before && self.pa.are_all_preserved())
        {
            self.pa = PreservedAnalyses::none();
        }
        self.into_parts()
    }

    fn into_parts(self) -> (PreservedAnalyses, Vec<CfgUpdate<B>>) {
        (self.pa, self.cfg_updates)
    }
}

/// Consuming entry context handed to a function pass at capability rung `A`.
///
/// Parameterized by the access marker `A` (which rung) and the `Requires` list
/// `R` (which analyses were prefetched) rather than by a pass trait, so the
/// context type stands alone. The `FunctionPass` trait spells its `run` signature
/// as `FnCx<'m, '_, 'ctx, B, Self::Access, Self::Requires>`, with **both** `'m`
/// and `'ctx` bound by `run` itself — the driver, not the pass impl, picks the
/// region it borrows the module for.
///
/// A pass can finish through [`FnCx::done`] before consuming the context
/// or call [`FnCx::mutate`] and finish through the resulting editor. The
/// driver checks the returned [`FnReport`] against this run.
///
/// The module `token` (`'m`) and the
/// prefetched `results` (`'r`) carry distinct lifetimes: the token borrows the
/// long-lived pipeline module while the results borrow the analysis manager only
/// for the pass's scope. (llvmkit-specific capability-context lock — no upstream
/// analog: LLVM pass contexts are untyped `Function&` + `FAM&`.)
pub struct FnCx<'m, 'r, 'ctx, B, A, R>
where
    B: ModuleBrand + 'ctx,
    A: FnAccess,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    token: A::Token<'m, B>,
    function: FunctionView<'m, B>,
    results: R::ResultRefs<'r>,
}

/// Names the pass's subject and its rung, which is all a context *is* —
/// everything else it holds is either the caller's mutation token or the
/// prefetched analysis results, an associated type carrying no `Debug` bound.
impl<'m, 'r, 'ctx, B, A, R> core::fmt::Debug for FnCx<'m, 'r, 'ctx, B, A, R>
where
    B: ModuleBrand + 'ctx,
    A: FnAccess,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FnCx")
            .field("function", &self.function.name())
            .field("access", &core::any::type_name::<A>())
            .finish()
    }
}

impl<'m, 'r, 'ctx, B, A, R> FnCx<'m, 'r, 'ctx, B, A, R>
where
    B: ModuleBrand + 'ctx,
    A: FnAccess,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Assemble a context from the driver-prefetched parts. The driver-facing
    /// seam: [`crate::pass_manager::run_function_pass`] (in-crate) and these
    /// tests construct contexts here. `pub(crate)` — the honesty guarantee rests
    /// on [`FnReport::from_pa`] being non-public, not on this constructor, and
    /// the single-pass driver is now its sole non-test caller.
    #[inline]
    pub(crate) fn new(
        token: A::Token<'m, B>,
        function: FunctionView<'m, B>,
        results: R::ResultRefs<'r>,
    ) -> Self {
        Self {
            token,
            function,
            results,
        }
    }

    /// Read-only function view.
    #[inline]
    pub fn function(&self) -> FunctionView<'m, B> {
        self.function
    }

    /// Owning module view.
    #[inline]
    pub fn module(&self) -> ModuleView<'m, B> {
        self.function.module()
    }

    /// Infallible access to a `Requires`-declared analysis result. The position
    /// index `I` is inferred; an undeclared analysis has no [`AnalysisSelector`]
    /// impl and fails to compile.
    #[inline]
    pub fn analysis<A2, I>(&self) -> &A2::Result
    where
        A2: FunctionAnalysis<'ctx, B>,
        R: AnalysisSelector<'ctx, B, A2, I>,
    {
        R::select(&self.results)
    }

    /// Finish without mutating: report everything preserved. Available at every
    /// rung ("I inspected / changed nothing"). Consumes the context.
    #[inline]
    pub fn done(self) -> FnReport<B> {
        FnReport::from_pa(self.function, PreservedAnalyses::all())
    }
}

impl<'m, 'r, 'ctx, B, A, R> FnCx<'m, 'r, 'ctx, B, A, R>
where
    B: ModuleBrand + 'ctx,
    A: MutatingFn,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Transition into mutation: **consumes** the context and moves its token,
    /// function, and prefetched results into the rung's mutator. Once called,
    /// `done()` on the context is unspellable — the only report
    /// left is the mutator's `done()`, which carries the rung's preservation
    /// floor. This is the core honesty mechanism.
    #[inline]
    pub fn mutate(self) -> <A as MutatingFn>::Mutator<'m, 'r, 'ctx, B, R> {
        A::into_mutator(CrateOnly(()), self.token, self.function, self.results)
    }
}

/// Instruction-level mutator for the [`PatchBody`] rung — the workhorse. Edits
/// instructions within existing blocks; it has **no** terminator or CFG method,
/// which is exactly what makes its `done()` floor ("CFG analyses preserved")
/// sound by construction. Editing requires a mutable borrow of this patch.
/// Read handles identify the values involved in an edit.
///
/// Analysis results are available in the read phase before this editor opens.
/// CFG editors use the prefetched tree internally when preparing repairs.
pub struct FnPatch<'m, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    layout: LayoutToken<'m, B>,
    function: FunctionView<'m, B>,
    results: R::ResultRefs<'r>,
    /// The observed key at editor entry covers body edits and constant
    /// users created by folds. Comparing it never fences the next write.
    start: AnalysisRevision,
    writer_revision: core::cell::Cell<u64>,
    /// Opt-in instruction worklist. When `Some`, [`Self::erase`] /
    /// [`Self::replace_all_uses`] maintain it (push cascade + self-remove), so a
    /// worklist pass reaches a fixpoint without a restart-scan. `None` (the
    /// default) is exactly today's behavior — no overhead, no behavior change.
    worklist: Option<Worklist<B>>,
}

/// Prints the mutator's *state*, not its contents: which function it is
/// patching, whether it has witnessed a mutation, and whether the optional
/// worklist is disabled, drained, or still pending. The prefetched analysis
/// results (`R::ResultRefs`) are an associated type with no `Debug` bound.
impl<'m, 'r, 'ctx, B, R> core::fmt::Debug for FnPatch<'m, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FnPatch")
            .field("function", &self.function.name())
            .field("dirty", &self.is_dirty())
            .field("worklist", &worklist_summary(self.worklist.as_ref()))
            .finish()
    }
}

/// The optional worklist's state for [`FnPatch`]'s `Debug`, without printing
/// the ids themselves (a fixpoint pass's worklist is arbitrarily long).
fn worklist_summary<B: ModuleBrand>(worklist: Option<&Worklist<B>>) -> WorklistSummary {
    match worklist {
        None => WorklistSummary::Disabled,
        Some(list) if list.is_empty() => WorklistSummary::Drained,
        Some(_) => WorklistSummary::Pending,
    }
}

enum WorklistSummary {
    Disabled,
    Drained,
    Pending,
}

impl core::fmt::Debug for WorklistSummary {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Disabled => "disabled",
            Self::Drained => "drained",
            Self::Pending => "pending",
        })
    }
}

impl<'m, 'r, 'ctx, B, R> FnPatch<'m, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    #[inline]
    pub(super) fn new(
        layout: LayoutToken<'m, B>,
        function: FunctionView<'m, B>,
        results: R::ResultRefs<'r>,
    ) -> Self {
        Self {
            layout,
            function,
            results,
            start: function.module().analysis_revision(),
            writer_revision: core::cell::Cell::new(0),
            worklist: None,
        }
    }

    /// Whether a publication changed the analysis key during this loan.
    /// This includes fresh constant users. Lending a builder and reusing a
    /// cached constant leave the key alone.
    #[inline]
    pub fn is_dirty(&self) -> bool {
        !self.function.module().matches_analysis_revision(self.start)
    }

    /// Insert a group of complete phis without changing the CFG. Declarations
    /// are prepended in order, and returned IDs follow declaration order.
    ///
    /// A phi may refer to another declaration in this group, including itself.
    /// The editor checks types, ownership, predecessor multiplicity and edge
    /// dominance before inserting anything. Blocks authored with block
    /// parameters are refused to preserve their argument schema.
    pub fn insert_phi_batch_erased(
        &mut self,
        declarations: &[PhiInsertion<'_, B>],
    ) -> IrResult<Vec<ValueId<B>>> {
        let values = insert_phi_batch(
            &mut self.layout,
            self.function,
            declarations,
            &self.writer_revision,
        )?;
        if !values.is_empty()
            && let Some(worklist) = self.worklist.as_mut()
        {
            for &value in &values {
                worklist.push(value);
            }
        }
        Ok(values)
    }

    /// Resolve a value from block-end definitions, inserting any required
    /// PHIs as one checked batch. The current CFG is read on each call.
    /// A query before a local definition merges the values from its
    /// predecessors. Paths with no reaching definition contribute poison.
    pub fn repair_ssa_erased(
        &mut self,
        position: crate::SsaPosition<B>,
        result_type: Type<'m, B, ReadOnly>,
        name: &str,
        definitions: &[crate::SsaDefinition<B>],
    ) -> IrResult<crate::SsaRepairResult<B>> {
        crate::ssa_repair::resolve(
            self.module_mut(),
            self.function,
            position,
            result_type,
            name,
            definitions,
            |declarations| self.insert_phi_batch_erased(declarations),
        )
    }

    /// Apply one set of same-block replacements from
    /// [`MemorySsaRead::redundant_loads`](crate::MemorySsaRead::redundant_loads).
    /// A different function or a stale analysis premise is refused before
    /// rewriting any use, even after earlier edits in this patch.
    pub fn eliminate_redundant_loads(&mut self, plan: RedundantLoads<B>) -> IrResult<()> {
        let replacements = plan.admit(self.function())?;
        let edit = self
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        // Simultaneous substitutions from a single read. All replacements
        // dominate the corresponding loads, no replacement is erased and
        // removing an ordinary load does not add a memory definition.
        for (redundant, previous) in replacements {
            let load = Instruction::<state::Attached, B>::from_parts(
                redundant,
                self.module_mut().capability_ref(),
            );
            load.replace_and_erase_in(&edit, previous);
        }
        edit.complete();
        Ok(())
    }

    /// Re-admit an owned computation match and clone it at a fresh anchor.
    /// Both the source and anchor must still belong to this function.
    /// The editor checks retained computation and analysis dependencies
    /// before inserting the clone, even after earlier writes in this edit.
    pub fn clone_target_before<A: Capability>(
        &mut self,
        target: &ComputationTarget<B>,
        anchor: PlacedInstruction<'m, B, A>,
        name: &str,
    ) -> IrResult<ValueId<B>> {
        let source = target.admit(self.module_mut().module_ref())?;
        self.clone_computation_before(source, anchor, name)
    }

    /// Clone a computation before a placed instruction in this function.
    ///
    /// Supports unary and binary arithmetic, comparisons, casts, select,
    /// freeze, and vector and aggregate element operations. The clone has
    /// a fresh ID, the source's opcode and flags, and the same operands
    /// and debug location. Operands must dominate the insertion point.
    /// Other metadata attachments require a remapping policy.
    pub fn clone_computation_before<C: Capability, A: Capability>(
        &mut self,
        source: ComputationInstruction<'m, B, C>,
        anchor: PlacedInstruction<'m, B, A>,
        name: &str,
    ) -> IrResult<ValueId<B>> {
        let source = source.instruction();
        let source_slot = self.admit_instruction(&source)?;
        let before = anchor.instruction();
        let before_slot = self.admit_instruction(&before)?;
        if before.stored_parent() != Some(anchor.block()) {
            return Err(BlockError::AnchorNotInBlock.into());
        }
        if before.opcode() == Opcode::Phi || before.opcode().is_eh_pad() {
            return Err(InstructionCloneError::InvalidAnchor.into());
        }
        let block = self
            .module_mut()
            .resolve(anchor.block())?
            .to_block::<Terminated>();
        // Verifier::verifyMustTailCall requires the suffix to stay contiguous.
        if block
            .stored_instructions()
            .take_while(|instruction| instruction.slot_trusting_same_module() != before_slot)
            .any(|instruction| {
                matches!(instruction.kind(), Some(crate::InstructionKind::Call(call))
                    if call.tail_call_kind() == TailCallKind::MustTail)
            })
        {
            return Err(InstructionCloneError::InvalidAnchor.into());
        }
        if source
            .metadata_stored()
            .iter()
            .any(|(kind, _)| *kind != MetadataAttachmentKind::Dbg)
        {
            return Err(InstructionCloneError::MetadataRequiresRemapping.into());
        }
        let function = self.function.as_function();
        let dominance = DominatorTree::from_admitted(function);
        for occurrence in source.stored_operand_occurrences() {
            let operand = occurrence.erased_operand();
            operand.require_operand_owner(function.slot_trusting_same_module())?;
            if let Ok(definition) = InstructionView::try_from(operand)
                && (definition.parent_slot().is_none()
                    || !dominance.dominates_instruction(&definition, &before))
            {
                return Err(InstructionCloneError::OperandNotDominating {
                    index: occurrence.index(),
                }
                .into());
            }
        }

        let module = self.module_mut().capability_ref();
        let context = self.module_mut().core_ref().context();
        let ValueKindData::Instruction(instruction) = &context.value_data(source_slot).kind else {
            unreachable!("source was admitted as an instruction");
        };
        let authority = self.publication_authority();
        let writer = Some(&self.writer_revision);
        let insert = |edit: &crate::module::PendingSemanticEdit<'_>, binding| -> IrResult<_> {
            let id = super::instruction::push_instruction(
                edit,
                source.ty().slot_trusting_same_module(),
                Some(block.slot_trusting_same_module()),
                instruction.kind.clone(),
                binding,
            );
            super::instruction::copy_debug_location(edit, source_slot, id);
            block.insert_instruction_before(edit, id, before_slot)?;
            Ok(id)
        };
        let id = if name.is_empty() {
            let edit = authority.begin_publication(writer)?;
            let id = insert(&edit, None)?;
            edit.complete();
            id
        } else {
            function.data().symbol_table.insert_local_name(
                authority,
                writer,
                name,
                |edit, binding| -> IrResult<_> {
                    let id = insert(edit, Some(binding))?;
                    Ok((id, id))
                },
            )?
        };
        let id = ValueId::from_raw(module.id(), id);
        if let Some(worklist) = self.worklist.as_mut() {
            worklist.push(id);
        }
        Ok(id)
    }

    /// Replace the occurrence retained by [`crate::Classified::operand_target`].
    ///
    /// The editor checks the user, placement, revision, exact old operand,
    /// type, dominance and any opcode-specific operand rules before changing
    /// uses. For a GEP index, this includes admitting the new indexing path.
    /// Access flags and other unchanged operand roles retain their values.
    /// PHIs use [`Self::replace_phi_incoming_erased`].
    ///
    /// A borrowed [`crate::Use`] can be historical, even if its operand
    /// still matches. It cannot be handed to the editor.
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{BodyEditor, DynBrand, IrResult, ReadOnly, Use, ValueId};
    /// fn apply<'a>(
    ///     editor: &mut BodyEditor<'a, DynBrand>,
    ///     old: Use<'a, DynBrand, ReadOnly>,
    ///     new: ValueId<DynBrand>,
    /// ) -> IrResult<()> {
    ///     editor.replace_operand_erased(old, new)
    /// }
    /// ```
    pub fn replace_operand_erased(
        &mut self,
        observed: &OperandTarget<B>,
        replacement: ValueId<B>,
    ) -> IrResult<()> {
        let module = self.module_mut().capability_ref();
        let admitted = observed.admit(module)?;
        let user = admitted.user;
        self.require_local_instruction(&user)?;
        let user_slot = user.slot_trusting_same_module();
        let current = admitted.edge;
        let old = current.erased_operand();
        let replacement = replacement.resolve_checked(module)?;
        if old.id() == replacement.id() {
            return Ok(());
        }
        if old.ty().slot_trusting_same_module() != replacement.ty().slot_trusting_same_module() {
            return Err(IrError::TypeIdentityMismatch {
                expected: old.ty().rendered(),
                got: replacement.ty().rendered(),
            });
        }
        let function = self.function.as_function();
        let owner = function.slot_trusting_same_module();
        replacement.require_operand_owner(owner)?;
        if !DominatorTree::from_admitted(function).dominates_use(replacement, current) {
            return Err(OperandEditError::NotDominating.into());
        }
        let core = self.module_mut().core_ref();
        let context = core.context();
        let ValueKindData::Instruction(instruction) = &context.value_data(user_slot).kind else {
            unreachable!("the admitted view names an instruction");
        };
        let from = old.slot_trusting_same_module();
        let to = replacement.slot_trusting_same_module();
        if let InstructionKindData::Store(store) = &instruction.kind {
            // Verifier::verifySwiftErrorValue requires any swifterror user
            // that is a store to use that value as its address.
            let invalid = if current.role() == OperandRole::StoredValue {
                replacement.is_swift_error() && store.ptr.get() != to
            } else {
                let slot = store.value.get();
                let stored = Value::from_parts(slot, module, context.value_data(slot).ty);
                slot != to && stored.is_swift_error()
            };
            if invalid {
                return Err(OperandEditError::SwiftErrorStoreOperand.into());
            }
        }
        let gep_projection = match (&instruction.kind, current.role()) {
            (InstructionKindData::Gep(gep), OperandRole::GepIndex(index @ 1..)) => {
                Some((gep, gep.indexed_element_after_replacement(core, index, to)?))
            }
            _ => None,
        };
        let edit = self
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        super::instruction::rewrite_matching_operand_cells(
            &edit,
            instruction,
            from,
            to,
            super::instruction::OperandSelection::One(current.index()),
        );
        edit.remove_use(from, ValueUse::Instruction(user_slot));
        edit.add_use(to, ValueUse::Instruction(user_slot));
        if let Some((gep, indexed)) = gep_projection {
            gep.remember_indexed_element(indexed);
        }
        edit.complete();
        if let Some(worklist) = self.worklist.as_mut() {
            worklist.push(old.id());
            worklist.push(ValueId::from_raw(module.id(), user_slot));
        }
        Ok(())
    }

    /// Replace the value supplied to a PHI by one predecessor, preserving
    /// the result type, predecessor multiset, and incoming order. Parallel
    /// edges from that predecessor receive the same value.
    ///
    /// Obtain the target with [`crate::PhiKind::incoming_target`]. A stale
    /// observation or unavailable replacement is rejected before mutation.
    pub fn replace_phi_incoming_erased(
        &mut self,
        observed: &PhiIncomingTarget<B>,
        replacement: ValueId<B>,
    ) -> IrResult<()> {
        let module = self.module_mut().capability_ref();
        let view = observed.admit(module)?;
        self.require_local_instruction(&view)?;
        let result = view.slot_trusting_same_module();
        let predecessor = observed.predecessor();
        let expected = observed.expected();
        let predecessor = predecessor.into_basic_block_label(module)?;
        let predecessor_slot = predecessor.slot_trusting_same_module();
        let old = expected.slot_in(module)?;
        let replacement = replacement.resolve_checked(module)?;
        let replacement_slot = replacement.slot_trusting_same_module();
        let function = self.function.as_function();
        let owner = function.slot_trusting_same_module();
        if predecessor.to_erased().local_parent_function_id() != Some(owner) {
            return Err(BlockError::BlockNotInFunction.into());
        }
        let target = view.parent_slot().ok_or(IrError::InstructionHasNoParent)?;
        let context = self.module_mut().core_ref().context();
        let ValueKindData::Instruction(instruction) = &context.value_data(result).kind else {
            unreachable!("a PHI view names an instruction");
        };
        let InstructionKindData::Phi(data) = &instruction.kind else {
            unreachable!("a PHI view names a PHI payload");
        };
        let incoming = data.incoming.borrow();
        let values = || {
            incoming
                .iter()
                .filter(|(_, block)| *block == predecessor_slot)
        };
        if incoming
            .get(observed.first_index())
            .is_none_or(|(value, block)| *block != predecessor_slot || value.get() != old)
            || values().any(|(value, _)| value.get() != old)
        {
            return Err(PhiEditError::StaleIncomingValue.into());
        }
        if old == replacement_slot {
            return Ok(());
        }
        if replacement.ty().slot_trusting_same_module() != view.ty().slot_trusting_same_module() {
            return Err(IrError::TypeIdentityMismatch {
                expected: view.ty().rendered(),
                got: replacement.ty().rendered(),
            });
        }
        check_incoming_availability(
            &DominatorTree::from_admitted(function),
            owner,
            replacement,
            predecessor_slot,
            target,
        )?;
        let edit = self
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        instruction.invalidate_match();
        for (value, _) in values() {
            // Mirrors PHINode::setIncomingValue and Use::set.
            value.set(&edit, replacement_slot);
            edit.remove_use(old, ValueUse::Instruction(result));
            edit.add_use(replacement_slot, ValueUse::Instruction(result));
        }
        edit.complete();
        if let Some(worklist) = self.worklist.as_mut() {
            worklist.push(expected);
            worklist.push(ValueId::from_raw(module.id(), result));
        }
        Ok(())
    }

    /// Read-only function view.
    #[inline]
    pub fn function(&self) -> FunctionView<'m, B> {
        self.function
    }

    /// Mutation-capable function-body view.
    #[inline]
    pub fn function_mut(&self) -> FunctionBody<'m, B> {
        FunctionBody::new(self.function.as_function())
    }

    /// Read-only module view. This is the whole module surface a body-patching
    /// pass gets, and it is enough: type and constant construction live on
    /// [`ModuleView`] because interning a type touches no function and no
    /// global, so it invalidates nothing. Module *declarations* (`add_global`,
    /// `add_function_dyn`, `set_struct_body`) are module-structural and belong
    /// to the [`RewriteModule`] rung — reaching them from here would mean
    /// mutating the module while reporting only the body-level preservation
    /// floor, so they are unreachable rather than merely discouraged. Mirrors
    /// [`ModuleEditor::module`].
    #[inline]
    pub fn module(&self) -> ModuleView<'m, B> {
        self.module_mut().as_view()
    }

    /// Borrow the unverified module for internal operand and payload access.
    /// Constructing a builder also requires an exclusive loan of the layout.
    /// Pass authors use [`Self::module`] for types and [`Self::builder_before`]
    /// or [`Self::builder_at`] for insertion in this function.
    #[inline]
    pub(crate) fn module_mut(&self) -> &'m Module<B, Unverified> {
        self.layout.module()
    }

    /// A builder positioned before `anchor`, an instruction of this function.
    /// Mirrors constructing `IRBuilder<> B(I)` inside a pass: new
    /// instructions go in front of `anchor`. The builder borrows this context
    /// `&mut`, exactly as [`Self::builder_at`]'s does, so no other edit runs
    /// on the function while it lives. Its return marker is [`Dyn`]: this
    /// context sees the function erased, so `ret` checks the type at run time.
    ///
    /// The builder is lent in the [`InPass`] state, which keeps it to this
    /// function's body: it cannot be repositioned, and it emits no
    /// terminator, which at this rung would change the CFG the rung reports
    /// preserved.
    ///
    /// As with [`Self::builder_at`], only published changes affect preservation.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignValueId`] for an anchor of another module,
    /// [`IrError::InstructionHasNoParent`] for one detached since its witness
    /// was made, and [`BlockError::BlockNotInFunction`] for one in another
    /// function: a function pass builds into its own function and no other.
    #[inline]
    pub fn builder_before<C2: Capability>(
        &mut self,
        anchor: PlacedInstruction<'m, B, C2>,
    ) -> IrResult<IrBuilder<'_, 'm, B, ConstantFolder, InPass<PositionedBefore>, Dyn>> {
        let builder = IrBuilder::new(&mut self.layout).position_before(anchor)?;
        Self::lend(self.function, builder)
    }

    /// Position at a computation match without admitting its placement twice.
    pub(super) fn verified_builder_before_match(
        &mut self,
        target: &ComputationTarget<B>,
    ) -> IrResult<(ValueSlot, InPassBeforeBuilder<'_, 'm, B>)> {
        let module = self.module_mut().module_ref();
        let (source, block) = target.admit_with_block(module)?;
        // Verification covers only blocks linked into this function.
        let function = self.function.as_function();
        if !function.data().basic_blocks.borrow().contains(block) {
            return Err(BlockError::BlockNotInFunction.into());
        }
        if !module.as_view().verified_for_pass() {
            return Err(crate::BuilderError::OperandUnavailable.into());
        }
        let anchor = source.instruction().slot_trusting_same_module();
        let builder = IrBuilder::new(&mut self.layout)
            .position_before_admitted(anchor, block)
            .lent_to_pass();
        Ok((anchor, builder))
    }

    /// Check that the insertion point belongs to this function and restrict
    /// the lent builder to its body.
    fn lend<'s, P, R2>(
        function: FunctionView<'m, B>,
        builder: IrBuilder<'s, 'm, B, ConstantFolder, P, R2>,
    ) -> IrResult<IrBuilder<'s, 'm, B, ConstantFolder, InPass<P>, R2>>
    where
        P: InsertionPlace,
        R2: ReturnMarker,
    {
        // Internal: the pass's own function, read in its own module.
        let own_function = function.as_function().slot_trusting_same_module();
        if builder.insert_block().parent_id() != Some(own_function) {
            return Err(BlockError::BlockNotInFunction.into());
        }
        Ok(builder.lent_to_pass())
    }

    /// A builder restored at a previously saved [`InsertPoint`], anchored in
    /// this function's module, in the state the insert point was saved in.
    /// It hands back exactly a positioned builder, never the module's
    /// declaration surface. Errors the same way
    /// [`IrBuilder::restore_insert_point`] does: a block that has since grown
    /// a terminator, or an anchor that has since left its block. And a block
    /// of another function in this module, or of no function, is refused with
    /// [`BlockError::BlockNotInFunction`]: a function pass builds into its own
    /// function and no other. The builder borrows this context `&mut`.
    ///
    /// The builder borrows the editor until it is released. An unused loan
    /// preserves analyses. The editor observes publications through the same
    /// revision used by the analysis managers.
    #[inline]
    pub fn builder_at<R2, Saved>(
        &mut self,
        ip: InsertPoint<'m, R2, B, Saved>,
    ) -> IrResult<IrBuilder<'_, 'm, B, ConstantFolder, InPass<Saved>, R2>>
    where
        R2: ReturnMarker,
        Saved: InsertionPlace,
    {
        // The builder's key borrow is this `&mut self`: while it lives, no
        // other context edit, and no second builder, can run on the function.
        let builder = IrBuilder::new_for::<R2>(&mut self.layout).restore_insert_point(ip)?;
        Self::lend(self.function, builder)
    }

    /// Erase a non-terminator instruction from its parent block, deregistering
    /// its operand uses. Mirrors the DCE pass's erase step
    /// ([`Instruction::erase_from_parent`]).
    ///
    /// Accepts only a [`NonTerminator`] — obtained from
    /// [`InstructionView::as_non_terminator`] — so a terminator-erase (which
    /// would break the "CFG preserved" floor this rung rests on) is a compile
    /// error. Refuses a foreign, detached, or out-of-function instruction
    /// before touching the worklist or the IR.
    ///
    /// `target` may be of any capability — one a [`BasicBlockView`] walk hands
    /// out is [`ReadOnly`]: naming the instruction is not mutating it, and this
    /// context carries the authority to erase.
    ///
    /// The editor must be exclusively borrowed even for a single deletion.
    ///
    /// ```compile_fail,E0596
    /// use llvmkit_ir::{BodyEditor, DynBrand, IrResult, NonTerminator, ReadOnly};
    /// fn erase<'m>(
    ///     editor: &BodyEditor<'m, DynBrand>,
    ///     dead: &NonTerminator<'m, DynBrand, ReadOnly>,
    /// ) -> IrResult<()> {
    ///     editor.erase(dead)
    /// }
    /// ```
    #[inline]
    pub fn erase<C2: Capability>(&mut self, target: &NonTerminator<'m, B, C2>) -> IrResult<()> {
        let id = self.admit_instruction(&target.as_view())?;
        if target.to_erased().stored_use_count() != 0 {
            return Err(IrError::InstructionStillUsed);
        }
        let instruction =
            Instruction::<state::Attached, B>::from_parts(id, self.module_mut().capability_ref());
        instruction
            .as_view()
            .require_debug_record_destination(instruction.parent_slot())?;
        let edit = self
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        self.erase_unused_in(&edit, instruction);
        edit.complete();
        Ok(())
    }

    // The caller has admitted an attached non-terminator, armed publication
    // and ruled out every remaining use, including debug records.
    fn erase_unused_in(
        &mut self,
        edit: &crate::module::PendingSemanticEdit<'_>,
        inst: Instruction<'m, state::Attached, B>,
    ) {
        // Capture operand ids before erasing (erase drops their uses). Push them
        // all unconditionally — `Worklist::pop` is panic-safe and skips any id that
        // is not an instruction (constant/param operands), so no filter is needed
        // here. Then remove `id` itself so the erased instruction never surfaces.
        if let Some(wl) = self.worklist.as_mut() {
            let tag = edit.core().id();
            let view = inst.as_view();
            for op_id in view.operand_ids() {
                wl.push(ValueId::from_raw(tag, op_id));
            }
            wl.remove(view.to_erased().id());
        }
        inst.erase_from_parent_in(edit);
    }

    /// Erase an instruction after checking its liveness and salvaging its
    /// direct debug-record references.
    ///
    /// Returns whether the instruction was erased.
    pub fn erase_trivially_dead<C2: Capability>(
        &mut self,
        target: &NonTerminator<'m, B, C2>,
    ) -> IrResult<bool> {
        let id = self.admit_instruction(&target.as_view())?;
        let inst =
            Instruction::<state::Attached, B>::from_parts(id, self.module_mut().capability_ref());
        let instruction = inst.as_view();
        let Some(plan) = prepare_dead_instruction(&instruction) else {
            return Ok(false);
        };
        instruction.require_debug_record_destination(inst.parent_slot())?;
        // A debug record may be the only remaining use. Reserve before
        // changing *any* record and guard the entire salvage and unlink.
        let edit = self
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        salvage_debug_info(&edit, plan);
        if instruction.to_erased().stored_use_count() != 0 {
            // Never retire an identity still named by a record.
            edit.complete();
            return Ok(false);
        }
        self.erase_unused_in(&edit, inst);
        edit.complete();
        Ok(true)
    }

    /// Capture every non-terminator of the live function body in program
    /// order. The iterator owns the instruction IDs, so later insertions and
    /// erasures leave the captured membership intact. The editor admits any
    /// retained instruction again when applying an edit.
    ///
    /// # Errors
    ///
    /// Returns [`IrError::MutationInterrupted`] after a partial publication.
    #[inline]
    pub fn body_instructions(
        &self,
    ) -> IrResult<impl Iterator<Item = NonTerminator<'m, B, ReadOnly>> + use<'m, 'r, 'ctx, B, R>>
    {
        let function = self.function.as_function();
        let module = function.module;
        module.module().require_coherent()?;
        let mut ids = Vec::with_capacity(crate::basic_block::count_instructions(function));
        crate::basic_block::visit_stored_instruction_slots(function, |id| ids.push(id));
        Ok(ids
            .into_iter()
            .filter_map(move |id| NonTerminator::from_stored_slot(id, module)))
    }

    /// Replace every use of `view`'s result with `replacement`, leaving the
    /// instruction itself in place. Mirrors
    /// [`Instruction::replace_all_uses_with`].
    ///
    /// `replacement` is an erased-by-design operand position, so it takes a
    /// handle *or* a storable id ([`IntoErasedValue`]) — a pass that holds a
    /// builder result needs no intervening `view`.
    ///
    /// Refuses a foreign, detached, or out-of-function instruction and a
    /// foreign or out-of-function replacement.
    ///
    /// `view` may be of any capability, as on [`Self::erase`].
    #[inline]
    pub fn replace_all_uses<V, C2>(
        &mut self,
        view: &InstructionView<'m, B, C2>,
        replacement: V,
    ) -> IrResult<()>
    where
        V: IntoErasedValue<'m, B>,
        C2: Capability,
    {
        let id = self.admit_instruction(view)?;
        let replacement = replacement.into_erased_value(self.module_mut().capability_ref())?;
        // Capture the former users only when a worklist is active — the
        // inactive path stays allocation-free. RAUW rewires these users.
        let users: Vec<ValueId<B>> = if self.worklist.is_some() {
            view.as_erased()
                .stored_users()
                .map(|u| u.to_erased().id())
                .collect()
        } else {
            Vec::new()
        };
        let inst =
            Instruction::<state::Attached, B>::from_parts(id, self.module_mut().capability_ref());
        if !inst.replace_all_uses_in(
            self.publication_authority(),
            Some(&self.writer_revision),
            replacement,
        )? {
            return Ok(());
        }
        if let Some(wl) = self.worklist.as_mut() {
            for user_id in users {
                wl.push(user_id);
            }
        }
        Ok(())
    }

    /// Fold a live instruction of this function. The patch grants authority
    /// to publish constant users even when the worklist exposes read handles.
    pub fn constant_fold_instruction(
        &mut self,
        instruction: &InstructionView<'m, B, ReadOnly>,
        dl: &crate::DataLayout,
        tli: Option<&crate::TargetLibraryInfo>,
    ) -> IrResult<Option<crate::Constant<'m, B, ReadOnly>>> {
        self.admit_instruction(instruction)?;
        crate::analysis::constant_folding::constant_fold_instruction_in(
            ConstantPublication::from_patch(self),
            instruction,
            dl,
            tli,
        )
    }

    fn admit_instruction<C2: Capability>(
        &self,
        instruction: &InstructionView<'m, B, C2>,
    ) -> IrResult<ValueSlot> {
        let slot = instruction.slot_in(self.module_mut().id())?;
        self.require_local_instruction(instruction)?;
        Ok(slot)
    }

    // The editor has already admitted the user ID or view in its module.
    fn require_local_instruction<C2: Capability>(
        &self,
        instruction: &InstructionView<'m, B, C2>,
    ) -> IrResult<()> {
        let value = instruction.to_erased();
        let parent = value
            .local_parent_function_id()
            .ok_or(IrError::InstructionHasNoParent)?;
        if parent != self.function.as_function().slot_trusting_same_module() {
            return Err(BlockError::BlockNotInFunction.into());
        }
        Ok(())
    }

    /// Seed a fixpoint traversal with the live function's non-terminators.
    /// The scope exclusively borrows this patch until dropped. Drive it
    /// with [`WorklistScope::step`] and edit through the scope to schedule
    /// dependent instructions. A subsequent traversal starts with a new seed.
    ///
    /// # Errors
    ///
    /// Returns [`IrError::MutationInterrupted`] after a partial publication.
    pub fn worklist(&mut self) -> IrResult<WorklistScope<'_, 'm, 'r, 'ctx, B, R>> {
        let function = self.function.as_function();
        let module = function.module;
        module.module().require_coherent()?;
        let mut wl = Worklist::new();
        crate::basic_block::visit_stored_instruction_slots(function, |slot| {
            if let Some(inst) = NonTerminator::from_stored_slot(slot, module) {
                wl.push(inst.to_erased().id());
            }
        });
        self.worklist = Some(wl);
        Ok(WorklistScope { patch: self })
    }

    /// A body edit preserves CFG analyses. Publishing a constant user
    /// discards that guarantee. An unchanged loan preserves every analysis.
    #[inline]
    pub fn done(self) -> FnReport<B> {
        FnReport::from_editor::<PatchBody>(self.function, self.start, Vec::new())
    }
}

/// RAII handle activating a [`Worklist`] on an [`FnPatch`] for the duration of
/// a fixpoint transform. Created by [`FnPatch::worklist`]: it seeds the
/// worklist with every non-terminator of the function body and, on drop,
/// deactivates it. [`Self::step`] pops the next instruction to process.
/// Erasure, use replacement and checked operand edits update the active
/// worklist. Nested traversal of this patch is excluded by the loan.
#[derive(Branded)]
#[branded(Debug)]
pub struct WorklistScope<'p, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    patch: &'p mut FnPatch<'m, 'r, 'ctx, B, R>,
}

impl<'p, 'm, 'r, 'ctx, B, R> WorklistScope<'p, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Fold the current instruction under this patch's permission.
    pub fn constant_fold_instruction(
        &mut self,
        instruction: &InstructionView<'m, B, ReadOnly>,
        dl: &crate::DataLayout,
        tli: Option<&crate::TargetLibraryInfo>,
    ) -> IrResult<Option<crate::Constant<'m, B, ReadOnly>>> {
        self.patch.constant_fold_instruction(instruction, dl, tli)
    }

    /// Revisit the former users of a replaced instruction.
    pub fn replace_all_uses<V: IntoErasedValue<'m, B>, C: Capability>(
        &mut self,
        view: &InstructionView<'m, B, C>,
        replacement: V,
    ) -> IrResult<()> {
        self.patch.replace_all_uses(view, replacement)
    }

    /// Erase the instruction and schedule its operand definitions.
    pub fn erase<C: Capability>(&mut self, target: &NonTerminator<'m, B, C>) -> IrResult<()> {
        self.patch.erase(target)
    }

    /// Salvage debug information and erase a trivially dead instruction.
    pub fn erase_trivially_dead<C: Capability>(
        &mut self,
        target: &NonTerminator<'m, B, C>,
    ) -> IrResult<bool> {
        self.patch.erase_trivially_dead(target)
    }

    /// Apply [`FnPatch::replace_operand_erased`] while this scope holds
    /// the worklist. A changed operand schedules the user and previous definition.
    pub fn replace_operand_erased(
        &mut self,
        observed: &OperandTarget<B>,
        replacement: ValueId<B>,
    ) -> IrResult<()> {
        self.patch.replace_operand_erased(observed, replacement)
    }

    /// Apply [`FnPatch::replace_phi_incoming_erased`] while this scope holds
    /// the worklist. A changed operand schedules the user and previous definition.
    pub fn replace_phi_incoming_erased(
        &mut self,
        observed: &PhiIncomingTarget<B>,
        replacement: ValueId<B>,
    ) -> IrResult<()> {
        self.patch
            .replace_phi_incoming_erased(observed, replacement)
    }

    /// Pop the next instruction to process, or `None` when the fixpoint is
    /// reached. Skips terminators and erased IDs.
    ///
    /// # Errors
    ///
    /// Returns [`IrError::MutationInterrupted`] without draining the queue.
    #[inline]
    pub fn step(&mut self) -> IrResult<Option<NonTerminator<'m, B, ReadOnly>>> {
        let module = self.patch.module_mut().module_ref();
        self.patch
            .worklist
            .as_mut()
            .map_or(Ok(None), |wl| wl.pop(module))
    }
}

impl<'p, 'm, 'r, 'ctx, B, R> Drop for WorklistScope<'p, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    #[inline]
    fn drop(&mut self) {
        self.patch.worklist = None;
    }
}

/// Which single successor slot of a `switch`/`br`/`cond_br` terminator an edge
/// edit acts on. Fixed by the typed terminator-edit handles (e.g.
/// [`SwitchEdit::redirect_successor`], [`CondBrEdit::remove_then`]) — each hands
/// a constant slot to the mechanical mutation helpers
/// ([`FnReshape::remove_slot`]/[`FnReshape::redirect_slot`]).
///
/// The `br`/`cond_br` slots are *role-based* (which arm), so the helper reads
/// the old target off the current terminator; the switch case slot is
/// *target-based* — it carries the old destination id because a switch edit
/// touches *every* case pointing at that block. The `invoke`/`callbr` slots are
/// role-based too, and — unlike the switch/branch slots — appear only in
/// [`FnReshape::redirect_slot`]: an `invoke`/`callbr` edge is not removable, so
/// there is deliberately no [`FnReshape::remove_slot`] arm for them (the absence
/// is the mechanical-layer half of the "no remove" guarantee the typed handles
/// enforce at compile time).
#[derive(Clone, Copy)]
enum EditSlot {
    /// Every `switch` case whose destination is the carried id.
    SwitchCase(ValueSlot),
    /// The `switch` default edge.
    SwitchDefault,
    /// The `then` arm of a `cond_br`.
    BrThen,
    /// The `else` arm of a `cond_br`.
    BrElse,
    /// The sole target of an unconditional `br`.
    BrUncond,
    /// The normal (non-unwind) destination of an `invoke`.
    InvokeNormal,
    /// The unwind destination of an `invoke`.
    InvokeUnwind,
    /// The default (fallthrough) destination of a `callbr`.
    CallBrDefault,
    /// The `i`-th indirect destination of a `callbr`.
    CallBrIndirect(usize),
}

enum SplitSuccessor {
    Unconditional,
    Then,
    Else,
    SwitchDefault,
    SwitchCase(ValueSlot),
    InvokeNormal,
    CallBrDefault,
    CallBrIndirect(usize),
}

/// A branch to install in place of an ordinary branch or switch.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub enum BranchReplacement<B: ModuleBrand> {
    /// Branch to the sole successor.
    Direct(BlockId<Dyn, B>),
    /// Branch to one of two successor occurrences.
    Conditional {
        /// The scalar `i1` condition.
        condition: IntValueId<bool, B>,
        /// The destination when the condition is true.
        then_target: BlockId<Dyn, B>,
        /// The destination when the condition is false.
        else_target: BlockId<Dyn, B>,
    },
}

/// CFG-rewriting mutator for the [`ReshapeCfg`] rung — minimal but real. It has
/// everything [`FnPatch`] exposes (by composition) **plus** at least one genuine
/// control-flow operation ([`FnReshape::split_block`], wired to
/// [`BasicBlock::split_at`]), so the rung is distinct from `FnPatch` and its
/// `done()` floor is `none()` — nothing preserved.
///
/// Structural ops maintain the phis of every block they touch as part of the op
/// itself (split_block rewrites successor incomings; there is no separate fixup
/// call to forget). Ops that make phis *gain* entries take the new values as
/// typed arguments and witness every SSA obligation at the call:
/// [`FnReshape::insert_phi`] creates a phi that is complete against `block`'s
/// predecessors, correctly typed, free of differing duplicates, and whose every
/// incoming value dominates its edge — all checkable because a `ReshapeCfg` pass
/// sees the whole CFG. A general in-pass `IrBuilder` surface and fuller
/// terminator surgery — rewiring branches, deleting blocks — remain future work.
#[derive(Branded)]
#[branded(Debug)]
pub struct FnReshape<'m, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    patch: FnPatch<'m, 'r, 'ctx, B, R>,
    /// Mid-pass repairs borrow the log. The driver consumes it on completion.
    cfg_updates: Vec<CfgUpdate<B>>,
    /// Graveyard of freshly-repaired/recomputed analysis results produced by
    /// [`Self::analysis_repaired`]. Each mid-pass repair pushes its owned result
    /// here and hands back a borrow into it whose lifetime is tied to the
    /// `&mut self` receiver — so holding a repaired CFG-analysis reference across
    /// a later structural edit is a *compile error*, and the stale-read footgun
    /// is unrepresentable rather than merely discouraged. Grows by one entry per
    /// `analysis_repaired` call for the mutator's lifetime (a pass runs finitely
    /// many repairs).
    repaired: Vec<Box<dyn core::any::Any>>,
}

impl crate::module::PendingSemanticEdit<'_> {
    /// A clone or plan can discover adjacency changes before it finishes
    /// repairing PHIs and retiring instructions. Keep them private until
    /// then so a caught unwind exposes only earlier completed updates.
    pub(super) fn complete_cfg_changes<B: ModuleBrand>(
        self,
        committed: &mut Vec<CfgUpdate<B>>,
        staged: Vec<CfgUpdate<B>>,
    ) {
        if committed.is_empty() {
            *committed = staged;
        } else {
            committed.extend(staged);
        }
        self.complete();
    }
}

impl<'m, 'r, 'ctx, B, R> FnReshape<'m, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    #[inline]
    pub(super) fn new(
        layout: LayoutToken<'m, B>,
        function: FunctionView<'m, B>,
        results: R::ResultRefs<'r>,
    ) -> Self {
        Self {
            patch: FnPatch::new(layout, function, results),
            cfg_updates: Vec::new(),
            repaired: Vec::new(),
        }
    }

    /// The CFG edits recorded by structural edit methods so far, in the order
    /// they were performed. Each [`CfgUpdate`] was minted by the mutator itself
    /// as it edited — the log is a *witnessed* fact, not an author claim. The
    /// driver drains this to decide which cached CFG analyses it can mark
    /// preserved (via the [`CfgIncremental`](crate::pass_manager::analysis_manager) hook); exposed
    /// here so tests and the driver can inspect it.
    ///
    /// If a compound edit is interrupted, its partial updates stay out of
    /// this snapshot. The owner remains unavailable for repair or further edits.
    ///
    /// Each update describes the first edge added or last edge removed for
    /// an ordered pair of blocks. The iterator owns a snapshot that can
    /// be retained across further edits. The `use<..>` bound keeps `&self`
    /// out of the opaque type.
    #[inline]
    pub fn pending_cfg_updates(
        &self,
    ) -> impl ExactSizeIterator<Item = CfgUpdate<B>> + DoubleEndedIterator + FusedIterator + use<B, R>
    {
        self.cfg_updates.clone().into_iter()
    }

    /// Apply a group of new blocks and terminator changes in one checked edit.
    /// Ownership, PHI inputs and dominance are checked against the resulting
    /// graph. A rejected plan leaves the function and analysis update log intact.
    pub fn apply_cfg_edit(
        &mut self,
        plan: crate::CfgEditPlan<B>,
    ) -> IrResult<crate::CfgEditResult<B>> {
        crate::cfg_edit_plan::apply(
            &mut self.patch.layout,
            self.patch.function,
            plan,
            &mut self.cfg_updates,
            &self.patch.writer_revision,
        )
    }

    /// Clone a single-entry computation region and branch to the clone when
    /// `condition` is true. The dispatch block must originally branch
    /// unconditionally to the region entry. Other incoming edges must
    /// originate inside the region.
    ///
    /// Supported bodies contain computations and PHIs. Terminators can be
    /// branches, switches, returns or `unreachable`. A value used outside
    /// the region must flow through an exit PHI. Debug locations and
    /// same-function debug records with direct value operands are retained.
    /// The caller supplies a condition safe to evaluate as a branch.
    pub fn clone_computation_region(
        &mut self,
        blocks: &[BlockId<Dyn, B>],
        dispatch: BlockId<Dyn, B>,
        condition: IntValueId<bool, B>,
        suffix: &str,
    ) -> IrResult<crate::ClonedRegion<B>> {
        super::region_clone::clone_region(
            &mut self.patch.layout,
            self.patch.function,
            super::region_clone::RegionSelection {
                blocks,
                dispatch,
                condition,
            },
            suffix,
            &mut self.cfg_updates,
            &self.patch.writer_revision,
        )
    }

    fn split_edited_edge(
        &mut self,
        from: &BasicBlockView<'m, B>,
        terminator_slot: ValueSlot,
        occurrence: SplitSuccessor,
        name: &str,
    ) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        let module = self.patch.module_mut();
        module.core_ref().require_coherent()?;
        let module_ref = module.capability_ref();
        // The exclusive terminator editor already admitted this block in
        // the current function. Check its current tail before splitting.
        let source_block = from.as_basic_block();
        let source = source_block.slot_trusting_same_module();
        let terminator = source_block
            .stored_last_instruction()
            .filter(|terminator| terminator.slot_trusting_same_module() == terminator_slot)
            .ok_or(CfgEditError::MissingSuccessorOccurrence)?;
        if terminator
            .metadata_stored()
            .get(&MetadataAttachmentKind::Loop)
            .is_some()
        {
            return Err(CfgEditError::SplitEdgeWithLoopMetadata.into());
        }

        let context = module.core_ref().context();
        let ValueKindData::Instruction(instruction) = &context.value_data(terminator_slot).kind
        else {
            unreachable!("the terminator view names an instruction");
        };
        // Resolve the destination and preserve the exact occurrence to change.
        // Each cell is written only after the new block has its terminator.
        let target;
        let forwarding;
        let forwarding_branch;
        let edit;
        match (&instruction.kind, occurrence) {
            (InstructionKindData::Br(branch), occurrence) => {
                let mut kind = branch.kind.borrow().clone();
                let destination = match (&mut kind, occurrence) {
                    (BranchKind::Unconditional(destination), SplitSuccessor::Unconditional)
                    | (
                        BranchKind::Conditional {
                            then_bb: destination,
                            ..
                        },
                        SplitSuccessor::Then,
                    )
                    | (
                        BranchKind::Conditional {
                            else_bb: destination,
                            ..
                        },
                        SplitSuccessor::Else,
                    ) => destination,
                    _ => return Err(CfgEditError::MissingSuccessorOccurrence.into()),
                };
                target = *destination;
                (forwarding, forwarding_branch, edit) =
                    self.forwarding_block(source, terminator_slot, target, name)?;
                *destination = forwarding.slot_trusting_same_module();
                *branch.kind.write(&edit) = kind;
            }
            (InstructionKindData::Switch(switch), SplitSuccessor::SwitchDefault) => {
                target = switch.default_bb.get();
                (forwarding, forwarding_branch, edit) =
                    self.forwarding_block(source, terminator_slot, target, name)?;
                switch
                    .default_bb
                    .set(&edit, forwarding.slot_trusting_same_module());
            }
            (InstructionKindData::Switch(switch), SplitSuccessor::SwitchCase(case)) => {
                let cases = switch.cases.borrow();
                let index = cases
                    .iter()
                    .position(|(value, _)| value.get() == case)
                    .ok_or(CfgEditError::MissingSuccessorOccurrence)?;
                target = cases[index].1;
                drop(cases);
                (forwarding, forwarding_branch, edit) =
                    self.forwarding_block(source, terminator_slot, target, name)?;
                switch.cases.write(&edit)[index].1 = forwarding.slot_trusting_same_module();
            }
            (InstructionKindData::Invoke(invoke), SplitSuccessor::InvokeNormal) => {
                target = invoke.normal_dest.get();
                (forwarding, forwarding_branch, edit) =
                    self.forwarding_block(source, terminator_slot, target, name)?;
                invoke
                    .normal_dest
                    .set(&edit, forwarding.slot_trusting_same_module());
            }
            (
                InstructionKindData::CallBr(call),
                occurrence @ (SplitSuccessor::CallBrDefault | SplitSuccessor::CallBrIndirect(_)),
            ) => {
                let destination = if let SplitSuccessor::CallBrIndirect(index) = occurrence {
                    let destination = call
                        .indirect_dests
                        .get(index)
                        .ok_or(CfgEditError::MissingSuccessorOccurrence)?;
                    // Intrinsic callbr can require an unreachable indirect
                    // target (Verifier::visitCallBrInst).
                    if !matches!(
                        &context.value_data(call.callee.get()).kind,
                        ValueKindData::InlineAsm(_)
                    ) {
                        return Err(CfgEditError::SplitCallBrIntrinsicEdge.into());
                    }
                    destination
                } else {
                    &call.default_dest
                };
                target = destination.get();
                let target_id = BlockId::from_raw(module.id(), target);
                let target_block = self.resolve_basic_block(target_id)?;
                // Verifier::visitIntrinsicCall requires this intrinsic to be
                // first in an indirect destination reached only by its callbr.
                // Splitting a shared fallthrough edge can also violate that.
                if target_block
                    .stored_instructions()
                    .next()
                    .is_some_and(|first| {
                        first.called_intrinsic() == Some(IntrinsicId::CALLBR_LANDINGPAD)
                    })
                {
                    return Err(CfgEditError::SplitCallBrLandingPadEdge.into());
                }
                (forwarding, forwarding_branch, edit) =
                    self.forwarding_block(source, terminator_slot, target, name)?;
                destination.set(&edit, forwarding.slot_trusting_same_module());
            }
            _ => return Err(CfgEditError::MissingSuccessorOccurrence.into()),
        }

        let forwarding_slot = forwarding.slot_trusting_same_module();
        let destination = BasicBlock::<Dyn, Terminated, B>::from_parts(
            target,
            module_ref,
            forwarding.to_erased().ty().slot_trusting_same_module(),
        );
        for instruction in destination.instruction_ids() {
            let ValueKindData::Instruction(data) = &context.value_data(instruction).kind else {
                break;
            };
            let InstructionKindData::Phi(phi) = &data.kind else {
                break;
            };
            if let Some((_, predecessor)) = phi
                .incoming
                .write(&edit)
                .iter_mut()
                .find(|(_, predecessor)| *predecessor == source)
            {
                data.invalidate_match();
                *predecessor = forwarding_slot;
            }
        }
        let surviving = crate::cfg::sync_block_uses(&edit, terminator_slot, target);
        crate::cfg::sync_block_uses(&edit, terminator_slot, forwarding_slot);

        let raw_id = |slot| BlockId::from_raw(module.id(), slot);
        let updates = &mut self.cfg_updates;
        // SplitKnownCriticalEdge installs the new path first. A sibling
        // occurrence keeps the original block-to-block edge alive.
        let forwarding = forwarding.id();
        updates.push(CfgUpdate::insert(raw_id(source), forwarding));
        updates.push(CfgUpdate::insert(forwarding, raw_id(target)));
        if surviving == 0 {
            updates.push(CfgUpdate::delete(raw_id(source), raw_id(target)));
        }
        edit.complete();
        // This is the branch just linked in the forwarding block under
        // this edit. Mint the placement observation after publication.
        Ok(PlacedInstruction::in_block(
            InstructionView::from_parts(forwarding_branch, module_ref.read_only()),
            forwarding,
        ))
    }

    /// Reserve after admission and expire retained CFG plans before the
    /// first write. A subsequent inverse edit cannot revive their evidence.
    fn begin_terminator_edit(
        &mut self,
        id: ValueSlot,
    ) -> Result<crate::module::PendingSemanticEdit<'m>, crate::PublicationError> {
        let edit = self
            .publication_authority()
            .begin_publication(Some(&self.patch.writer_revision))?;
        edit.invalidate_instruction_match(id);
        Ok(edit)
    }

    fn forwarding_block(
        &mut self,
        source: ValueSlot,
        source_terminator: ValueSlot,
        target: ValueSlot,
        name: &str,
    ) -> IrResult<(
        BasicBlock<'m, Dyn, Terminated, B>,
        ValueSlot,
        crate::module::PendingSemanticEdit<'m>,
    )> {
        let module = self.patch.module_mut();
        let function = self
            .function()
            .as_function()
            .admitted_at(module.capability_ref())?;
        self.resolve_basic_block(BlockId::from_raw(module.id(), target))?;
        let name = function.data().symbol_table.prepare_local_name(name)?;
        let edit = self.begin_terminator_edit(source_terminator)?;
        let block =
            function.insert_basic_block_unchecked(&edit, BlockPlacement::After(source), name);
        let terminator = super::instruction::push_instruction(
            &edit,
            module.void_type().as_type().slot_trusting_same_module(),
            Some(block.slot_trusting_same_module()),
            InstructionKindData::Br(BranchInstData {
                kind: crate::publication_cell::PublicationStorage::new(BranchKind::Unconditional(
                    target,
                )),
            }),
            None,
        );
        // Same location rule as SplitKnownCriticalEdge (BreakCriticalEdges.cpp).
        super::instruction::copy_debug_location(&edit, source_terminator, terminator);
        block.append_instruction(&edit, terminator);
        Ok((block.retag_termination(), terminator, edit))
    }

    /// Replace an ordinary branch or switch with a branch while preserving
    /// its successor multiset. The existing PHI entries remain valid.
    ///
    /// The condition must belong to this function or be a module-level value,
    /// and must dominate the replaced terminator. Debug location and records
    /// are preserved. Other terminator metadata is refused because it can
    /// depend on the opcode or order of the successors.
    pub fn replace_with_branch<C: Capability>(
        &mut self,
        terminator: ReplaceableTerminator<'m, B, C>,
        replacement: BranchReplacement<B>,
    ) -> IrResult<ValueId<B>> {
        let placed = terminator.placed();
        let terminator = placed.instruction();
        let old = self.patch.admit_instruction(&terminator)?;
        let module = self.patch.module_mut();
        let module_ref = module.capability_ref();
        let block = self.resolve_basic_block(placed.block())?;
        if block
            .stored_last_instruction()
            .is_none_or(|current| current.slot_trusting_same_module() != old)
            || !matches!(
                terminator.terminator_kind(),
                Some(TerminatorKind::Br(_) | TerminatorKind::Switch(_))
            )
        {
            return Err(CfgEditError::MissingSuccessorOccurrence.into());
        }
        if terminator.to_erased().stored_use_count() != 0 {
            return Err(crate::IrError::InstructionStillUsed);
        }
        let metadata = terminator.metadata_stored();
        if metadata
            .iter()
            .any(|(kind, _)| *kind != MetadataAttachmentKind::Dbg)
        {
            return Err(CfgEditError::ReplacementRequiresMetadataRemapping.into());
        }

        let resolve = |target| {
            self.resolve_basic_block(target)
                .map(|block| block.slot_trusting_same_module())
        };
        let branch = match replacement {
            BranchReplacement::Direct(target) => BranchKind::Unconditional(resolve(target)?),
            BranchReplacement::Conditional {
                condition,
                then_target,
                else_target,
            } => {
                let condition = condition.resolve_checked(module_ref)?;
                let value = condition.as_erased();
                let function = self.function().as_function();
                value.require_operand_owner(function.slot_trusting_same_module())?;
                if let Ok(instruction) = InstructionView::try_from(value) {
                    if instruction.parent_slot().is_none() {
                        return Err(IrError::InstructionHasNoParent);
                    }
                    if !DominatorTree::from_admitted(function)
                        .dominates_instruction(&instruction, &terminator)
                    {
                        return Err(CfgEditError::ReplacementConditionNotDominating.into());
                    }
                }
                BranchKind::Conditional {
                    cond: crate::publication_cell::PublicationCell::new(
                        value.slot_trusting_same_module(),
                    ),
                    then_bb: resolve(then_target)?,
                    else_bb: resolve(else_target)?,
                }
            }
        };
        let kind = InstructionKindData::Br(BranchInstData {
            kind: crate::publication_cell::PublicationStorage::new(branch),
        });
        let mut old_successors = crate::cfg::successor_ids(&block);
        let mut new_successors = crate::cfg::kind_successor_ids(&kind);
        old_successors.sort_unstable();
        new_successors.sort_unstable();
        if old_successors != new_successors {
            return Err(CfgEditError::ReplacementChangesSuccessors.into());
        }

        let parent = block.slot_trusting_same_module();
        let edit = self
            .publication_authority()
            .begin_publication(Some(&self.patch.writer_revision))?;
        let id = super::instruction::push_instruction(
            &edit,
            module.void_type().as_type().slot_trusting_same_module(),
            Some(parent),
            kind,
            None,
        );
        let new = InstructionView::from_parts(id, module_ref);
        super::instruction::copy_debug_location(&edit, old, id);
        // The current terminator was admitted as the final instruction.
        // Appending is infallible and lets erasure transfer debug records.
        block.append_instruction(&edit, id);
        Instruction::<state::Attached, B>::from_parts(old, module_ref).erase_from_parent_in(&edit);
        edit.complete();
        Ok(new.to_erased().id())
    }

    // Delegate the in-block operations that preserve CFG analyses. CFG
    // results can be read through `analysis_repaired`, whose `&mut self`
    // borrow prevents a reshape while the result is in use.

    /// Read-only function view. Delegated from the inner [`FnPatch`].
    #[inline]
    pub fn function(&self) -> FunctionView<'m, B> {
        self.patch.function()
    }

    /// Mutation-capable function-body view. Delegated from the inner [`FnPatch`].
    #[inline]
    pub fn function_mut(&self) -> FunctionBody<'m, B> {
        self.patch.function_mut()
    }

    /// Whether any mutation has been performed through this mutator (including
    /// its inner [`FnPatch`] surface). Delegated from the inner [`FnPatch`].
    #[inline]
    pub fn is_dirty(&self) -> bool {
        self.patch.is_dirty()
    }

    /// Read-only module view. Delegated from the inner [`FnPatch`]; carries the
    /// preservation-neutral type constructors, not the module's declaration
    /// surface.
    #[inline]
    pub fn module(&self) -> ModuleView<'m, B> {
        self.patch.module()
    }

    /// A builder positioned before `anchor`, an instruction of this function,
    /// delegated from [`FnPatch::builder_before`] with its refusals. Lent in
    /// the [`InPass`] state like the [`FnPatch`] one, so it builds only the
    /// body: this rung's CFG edits go through [`Self::split_block`],
    /// [`Self::edit_terminator`] and the `redirect_*` family, which log each
    /// edge change for the analyses the driver repairs.
    #[inline]
    pub fn builder_before<C2: Capability>(
        &mut self,
        anchor: PlacedInstruction<'m, B, C2>,
    ) -> IrResult<IrBuilder<'_, 'm, B, ConstantFolder, InPass<PositionedBefore>, Dyn>> {
        self.patch.builder_before(anchor)
    }

    /// A builder restored at a previously saved [`InsertPoint`]. Delegated from
    /// the inner [`FnPatch`], and lent in the [`InPass`] state like
    /// [`Self::builder_before`]'s; the way back to a position saved earlier
    /// in this pass ([`IrBuilder::save_insert_point`]). The snapshot is
    /// re-checked: one saved before an instruction that has since moved, for
    /// example into the tail block of a [`Self::split_block`], is refused
    /// with [`BlockError::AnchorNotInBlock`]; build there with
    /// [`Self::builder_before`] on one of the tail's own instructions.
    #[inline]
    pub fn builder_at<R2, Saved>(
        &mut self,
        ip: InsertPoint<'m, R2, B, Saved>,
    ) -> IrResult<IrBuilder<'_, 'm, B, ConstantFolder, InPass<Saved>, R2>>
    where
        R2: ReturnMarker,
        Saved: InsertionPlace,
    {
        self.patch.builder_at(ip)
    }

    // NB: no `module_mut` delegate. `FnPatch::module_mut` is `pub(crate)`
    // (the `ReshapeCfg` floor covers this function's CFG, not the module's
    // declarations) and every in-crate reshape method reaches the token through
    // `self.patch.module_mut()` directly, so a re-export here would be dead
    // code as well as a wider surface.

    /// Erase a non-terminator instruction. Delegated from the inner [`FnPatch`];
    /// an in-block erase preserves the CFG, so it records no [`CfgUpdate`].
    #[inline]
    pub fn erase<C2: Capability>(&mut self, target: &NonTerminator<'m, B, C2>) -> IrResult<()> {
        self.patch.erase(target)
    }

    /// Clone a computation before a placed instruction, as in
    /// [`FnPatch::clone_computation_before`], using the current CFG.
    pub fn clone_computation_before<C: Capability, A: Capability>(
        &mut self,
        source: ComputationInstruction<'m, B, C>,
        anchor: PlacedInstruction<'m, B, A>,
        name: &str,
    ) -> IrResult<ValueId<B>> {
        self.patch.clone_computation_before(source, anchor, name)
    }

    /// Resolve a value from block-end definitions in the current CFG, as in
    /// [`FnPatch::repair_ssa_erased`].
    pub fn repair_ssa_erased(
        &mut self,
        position: crate::SsaPosition<B>,
        result_type: Type<'m, B, ReadOnly>,
        name: &str,
        definitions: &[crate::SsaDefinition<B>],
    ) -> IrResult<crate::SsaRepairResult<B>> {
        self.patch
            .repair_ssa_erased(position, result_type, name, definitions)
    }

    /// Replace one observed operand, as in
    /// [`FnPatch::replace_operand_erased`], using the current CFG.
    pub fn replace_operand_erased(
        &mut self,
        observed: &OperandTarget<B>,
        replacement: ValueId<B>,
    ) -> IrResult<()> {
        self.patch.replace_operand_erased(observed, replacement)
    }

    /// Replace the value contributed to a PHI by one predecessor, as in
    /// [`FnPatch::replace_phi_incoming_erased`]. Checks availability against
    /// the current CFG, including edits made earlier in this pass.
    pub fn replace_phi_incoming_erased(
        &mut self,
        observed: &PhiIncomingTarget<B>,
        replacement: ValueId<B>,
    ) -> IrResult<()> {
        self.patch
            .replace_phi_incoming_erased(observed, replacement)
    }

    /// Replace every use of `view`'s result with `replacement`. Delegated from
    /// the inner [`FnPatch`]; preserves the CFG. Takes a handle or a storable
    /// id, exactly as [`FnPatch::replace_all_uses`] does.
    #[inline]
    pub fn replace_all_uses<V, C2>(
        &mut self,
        view: &InstructionView<'m, B, C2>,
        replacement: V,
    ) -> IrResult<()>
    where
        V: IntoErasedValue<'m, B>,
        C2: Capability,
    {
        self.patch.replace_all_uses(view, replacement)
    }

    /// Read a `Requires`-declared **CFG analysis** mid-reshape, brought up to
    /// date with every structural edit recorded so far.
    ///
    /// This is the *only* way to read a CFG analysis on a reshape mutator, and
    /// it is what makes the stale-read footgun unrepresentable. The returned
    /// reference borrows `&mut self`, so the borrow checker forbids holding it
    /// across any later mutator call (a structural edit, another repair, even an
    /// erase): a stale read cannot be written down. To read again after an edit,
    /// call this again — it re-derives from the freshly recorded edits.
    ///
    /// Verification precedes the repair hook, including when the update
    /// log is empty. A refused read leaves completed edits and their log
    /// available for correction. An interrupted publication prevents reuse.
    ///
    /// The recorded [`CfgUpdate`]s are offered to a working
    /// copy of the cached result through
    /// [`CfgIncremental::apply_updates`]. If the analysis absorbs them
    /// ([`RepairOutcome::Repaired`]) that copy is used; otherwise
    /// ([`RepairOutcome::PreferRecompute`]) the result is recomputed from
    /// scratch. Either way the fresh result is stored in the
    /// mutator and a borrow into it is returned. The framework *witnesses* the
    /// repair; the author never claims it.
    ///
    /// The bound `A::Result: CfgIncremental` is precisely the "this is a CFG
    /// analysis" marker: value analyses (which a reshape edit cannot make stale)
    /// have no such hook and are not read through here.
    #[inline]
    pub fn analysis_repaired<A, I>(&mut self) -> IrResult<&A::Result>
    where
        A: FunctionAnalysis<'ctx, B>,
        A::Result: CfgIncremental<'ctx, B> + Clone,
        R: AnalysisSelector<'ctx, B, A, I>,
    {
        let function = self.patch.function();
        function.module().verify_for_pass()?;
        // Keep the log for the driver's repair of the cached result.
        let updates = &self.cfg_updates;
        // Offer the recorded edits to a working copy of the cached result; fall
        // back to a from-scratch recompute when the analysis declines them.
        let mut working = R::select(&self.patch.results).clone();
        let fresh = match working.apply_updates(updates, function) {
            RepairOutcome::Repaired => working,
            RepairOutcome::PreferRecompute => {
                <A::Result as CfgIncremental<'ctx, B>>::recompute(function)?
            }
        };
        self.repaired.push(Box::new(fresh));
        Ok(self
            .repaired
            .last()
            .expect("just pushed a result")
            .downcast_ref::<A::Result>()
            .expect("pushed value is A::Result"))
    }

    /// Resolve a caller-supplied [`BlockId`] into the block the mutator's
    /// internals work through. The single choke point for the reshape
    /// surface's block arguments: an id from another module is refused with
    /// [`IrError::ForeignValueId`], and a block of another function in this
    /// module, or of no function, with [`BlockError::BlockNotInFunction`] —
    /// both before any successor scan, phi read, or arena write. A function
    /// pass reshapes its own function and no other: upstream states the rule
    /// (`ModuleToFunctionPassAdaptor`'s comment in `PassManager.h`: function
    /// passes "should not read or modify any other functions!") and llvmkit
    /// checks it.
    ///
    /// The block is minted at this context's own reference — the unverified
    /// module the edit runs under — so it is [`Mutable`]; a
    /// [`BasicBlockView`] built from it hands out [`ReadOnly`] handles.
    #[inline]
    fn resolve_basic_block(
        &self,
        block: BlockId<Dyn, B>,
    ) -> IrResult<BasicBlock<'m, Dyn, Terminated, B>> {
        let module_ref = self.patch.module_mut().capability_ref();
        // Internal: admitted by `into_basic_block_label` on this line.
        let slot = block
            .into_basic_block_label(module_ref)?
            .slot_trusting_same_module();
        let label_ty = module_ref
            .module()
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let resolved = BasicBlock::from_parts(slot, module_ref, label_ty);
        // Internal: the pass's own function, read in its own module.
        let own_function = self.function().as_function().slot_trusting_same_module();
        if resolved.parent_id() != Some(own_function) {
            return Err(BlockError::BlockNotInFunction.into());
        }
        Ok(resolved)
    }

    /// Split `block` in two at `before` and return the new block's id. The
    /// genuine CFG operation that makes this rung distinct from [`FnPatch`];
    /// wired to [`BasicBlock::split_at`], the port of
    /// `BasicBlock::splitBasicBlock`: the new block is placed right after
    /// `block`, `before` and everything after it move into it, `block` gains a
    /// branch to it, and the phis of the moved terminator's successors name it.
    ///
    /// `block` is a storable [`BlockId`] — the same currency the `redirect_*`
    /// surface takes — resolved against this function's module before any arena
    /// work, so a foreign id is rejected with [`IrError::ForeignValueId`]. The
    /// return is an id as well: after the split both blocks end in a
    /// terminator, so the new block owes nothing that a linear handle would
    /// have to carry.
    ///
    /// `before` may be a view of any capability — one a [`BasicBlockView`]
    /// walk hands out is [`ReadOnly`].
    ///
    /// Errors: [`IrError::ForeignValueId`] if `block` is not from this module;
    /// otherwise the errors of [`BasicBlock::split_at`] but
    /// [`IrError::ForeignLayoutToken`], which this entry cannot raise: it
    /// takes no token (the context holds the module's mutation authority).
    #[inline]
    pub fn split_block<Name, C2>(
        &mut self,
        block: BlockId<Dyn, B>,
        before: &InstructionView<'m, B, C2>,
        name: Name,
    ) -> IrResult<BlockId<Dyn, B>>
    where
        Name: Into<String>,
        C2: Capability,
    {
        // Finish the caller's conversion before any layout observation.
        let name = name.into();
        // Capture the successors of `block`'s terminator *before* the split
        // moves that terminator into the new block. The split's effect on the
        // CFG is exactly: each edge `block → s` becomes `new_block → s`, and
        // the branch the split inserts adds `block → new_block`.
        let source = self.resolve_basic_block(block)?;
        // Internal: `source` was resolved against this module, and the split
        // mints `new_block` there; the successors are `source`'s own.
        let source_id = source.id().as_dyn();
        let successors = crate::cfg::distinct_successors(crate::cfg::block_successors(&source));

        let (new_block, edit) = source.split_at_in(
            &mut self.patch.layout,
            before,
            name,
            Some(&self.patch.writer_revision),
        )?;
        let new_id = new_block.id().as_dyn();

        let log = &mut self.cfg_updates;
        for &succ_id in &successors {
            log.push(CfgUpdate::delete(source_id, succ_id));
            log.push(CfgUpdate::insert(new_id, succ_id));
        }
        log.push(CfgUpdate::insert(source_id, new_id));
        edit.complete();
        Ok(new_id)
    }

    /// Drop `block`'s leading-phi incomings whose predecessor is `pred_id`,
    /// retaining exactly `keep` of them per phi and deregistering the phi from
    /// each removed value's use-list so reverse-use bookkeeping (and hence RAUW)
    /// stays correct. `keep` is the number of `pred_id → block` edges that
    /// *survive* the terminator edit, so each head phi must end with exactly
    /// `keep` incomings from `pred_id`. Phis are grouped at the block top, so the
    /// scan stops at the first non-phi.
    ///
    /// `keep == 0` is the full LLVM `BasicBlock::removePredecessor`: `pred_id` no
    /// longer reaches `block`, so every `(value, pred_id)` pair leaves each head
    /// phi, and a phi that thereby loses its *last* incoming is RAUW'd with
    /// poison (of its own result type) and erased, since `%p = phi i32` with no
    /// `[ … ]` pairs has no legal textual form.
    ///
    /// `keep > 0` is the surviving-parallel-edge case: a terminator edit removed
    /// some but not all of the `pred_id → block` edges (one arm of a
    /// `cond_br %c, X, X`; one `switch` case when the default also targets that
    /// block), so `pred_id` still reaches `block`. Only the excess incomings
    /// beyond the first `keep` are dropped and no phi is erased — a phi that
    /// retains an incoming has a legal textual form. A verified module carries
    /// the same value for every incoming of a given predecessor (differing
    /// duplicates for one block are a coherence error), so *which* `keep` copies
    /// remain is immaterial.
    ///
    /// Two passes, collect-then-mutate: pass 1 does the `retain` +
    /// use-list-deregister and records which phis emptied; pass 2 RAUWs and
    /// erases them. The split is required — RAUW/erase re-enter the phi's
    /// storage and the block instruction list, so they cannot run while pass 1
    /// holds those borrows or walks the (owned) id snapshot. An emptied phi has
    /// zero incomings, so it references no other emptied phi: the pass-2 order is
    /// immaterial.
    fn drop_incoming_from_pred(
        &self,
        edit: &crate::module::PendingSemanticEdit<'_>,
        block: &BasicBlock<'m, Dyn, Terminated, B>,
        pred_id: ValueSlot,
        keep: usize,
    ) {
        let ctx = edit.core().context();
        // Pass 1: drop `pred_id`'s incomings beyond the first `keep`, collecting
        // phis left with none.
        let mut emptied: Vec<ValueSlot> = Vec::new();
        for inst_id in block.instruction_ids() {
            let ValueKindData::Instruction(inst) = &ctx.value_data(inst_id).kind else {
                continue;
            };
            let InstructionKindData::Phi(p) = &inst.kind else {
                break;
            };
            let mut dropped_values: Vec<ValueSlot> = Vec::new();
            {
                // Retain the first `keep` incomings from `pred_id` (one per
                // surviving parallel edge); drop the rest.
                let mut kept = 0_usize;
                let mut incoming = p.incoming.write(edit);
                incoming.retain(|(value, pred)| {
                    if *pred == pred_id {
                        if kept < keep {
                            kept += 1;
                            true
                        } else {
                            dropped_values.push(value.get());
                            false
                        }
                    } else {
                        true
                    }
                });
            }
            if !dropped_values.is_empty() {
                inst.invalidate_match();
            }
            for val_id in dropped_values {
                edit.remove_use(val_id, ValueUse::Instruction(inst_id));
            }
            // Release this read borrow immediately — it must not be held into
            // pass 2, whose RAUW/erase re-enter the same phi storage. Only a
            // fully-emptied phi (`keep == 0` and `pred_id` was its last
            // predecessor) is collected; a `keep > 0` phi retains an incoming
            // and never reaches here.
            if p.incoming.borrow().is_empty() {
                emptied.push(inst_id);
            }
        }

        // Pass 2: an emptied phi is unprintable, so replace its uses with poison
        // (of its own type, so RAUW cannot type-mismatch) and detach it. RAUW
        // first (redirect users), erase second (unlink from the block).
        let module = self.patch.module_mut().capability_ref();
        for inst_id in emptied {
            let inst = Instruction::<state::Attached, B>::from_parts(inst_id, module);
            let poison = inst.as_view().ty().poison();
            inst.replace_and_erase_in(edit, poison.slot_trusting_same_module());
        }
    }

    // Confirm the source still ends in the selected terminator.
    fn admit_terminator(
        &self,
        block: &BasicBlock<'m, Dyn, Terminated, B>,
        expected: ValueSlot,
    ) -> IrResult<()> {
        if block
            .stored_last_instruction()
            .is_none_or(|current| current.slot_trusting_same_module() != expected)
        {
            return Err(CfgEditError::MissingSuccessorOccurrence.into());
        }
        Ok(())
    }

    /// Mechanical body of the typed handles' edge-removal ops
    /// ([`CondBrEdit::remove_then`]/[`CondBrEdit::remove_else`]/
    /// [`SwitchEdit::remove_successor`]): perform the terminator mutation
    /// selected by `slot`, drop the corresponding PHI inputs and record a
    /// deletion when the last parallel edge disappears. The preconditions are
    /// witnessed by the handle before the slot is built, so this helper does no
    /// validation; a `SwitchDefault`/`BrUncond` slot is unremovable (no handle
    /// method builds one) and never reaches here.
    ///
    /// A `SwitchCase(to)` drops every case targeting `to` (deregistering each
    /// dropped case value's use of the switch); a `BrThen`/`BrElse` collapses
    /// the `cond_br` to an unconditional `br` to the surviving arm and
    /// deregisters the now-dead condition operand. The removed target id — the
    /// block whose `from`-incoming phis are dropped and the delete-edge sink —
    /// is `to` for the switch case and the named arm's current destination for
    /// the branch, read off the terminator before the collapse.
    fn remove_slot(
        &mut self,
        from: &BasicBlockView<'m, B>,
        term_id: ValueSlot,
        slot: EditSlot,
    ) -> IrResult<()> {
        // The edit mutates `from`'s terminator, so the block is re-resolved at
        // this context's own `Mutable` reference; the view is `ReadOnly`.
        let from_block = self.resolve_basic_block(from.id())?;
        self.admit_terminator(&from_block, term_id)?;
        // Internal: the pass's own block, read in its own module.
        let from_id = from_block.slot_trusting_same_module();
        let ctx = self.patch.module_mut().core_ref().context();

        // Reserve only once the occurrence is known to be current.
        let edit;
        let target_id = match slot {
            EditSlot::SwitchCase(id) => {
                let ValueKindData::Instruction(i) = &ctx.value_data(term_id).kind else {
                    unreachable!("remove_slot: terminator is not an instruction");
                };
                let InstructionKindData::Switch(switch) = &i.kind else {
                    unreachable!("remove_slot: `SwitchCase` slot on a non-switch terminator");
                };
                // Drop every case targeting `to`, deregistering the switch from
                // each dropped case-value's use-list (the case value is an SSA
                // operand of the switch).
                let mut dropped_case_values: Vec<ValueSlot> = Vec::new();
                edit = self.begin_terminator_edit(term_id)?;
                switch.cases.write(&edit).retain(|(case_val, dest)| {
                    if *dest == id {
                        dropped_case_values.push(case_val.get());
                        false
                    } else {
                        true
                    }
                });
                for val_id in dropped_case_values {
                    edit.remove_use(val_id, ValueUse::Instruction(term_id));
                }
                id
            }
            EditSlot::BrThen | EditSlot::BrElse => {
                let ValueKindData::Instruction(i) = &ctx.value_data(term_id).kind else {
                    unreachable!("remove_slot: terminator is not an instruction");
                };
                let InstructionKindData::Br(branch) = &i.kind else {
                    unreachable!("remove_slot: branch-arm slot on a non-branch terminator");
                };
                // Collapse the `cond_br` to an unconditional `br` to the
                // surviving arm; the removed arm's target is the drop/delete
                // sink and the dead condition operand is deregistered.
                let (cond_id, removed, surviving) = {
                    let kind = branch.kind.borrow();
                    let BranchKind::Conditional {
                        cond,
                        then_bb,
                        else_bb,
                    } = &*kind
                    else {
                        return Err(CfgEditError::MissingSuccessorOccurrence.into());
                    };
                    match slot {
                        EditSlot::BrThen => (cond.get(), *then_bb, *else_bb),
                        EditSlot::BrElse => (cond.get(), *else_bb, *then_bb),
                        _ => unreachable!("remove_slot: outer arm restricts slot to a branch arm"),
                    }
                };
                edit = self.begin_terminator_edit(term_id)?;
                *branch.kind.write(&edit) = BranchKind::Unconditional(surviving);
                edit.remove_use(cond_id, ValueUse::Instruction(term_id));
                removed
            }
            EditSlot::SwitchDefault
            | EditSlot::BrUncond
            | EditSlot::InvokeNormal
            | EditSlot::InvokeUnwind
            | EditSlot::CallBrDefault
            | EditSlot::CallBrIndirect(_) => {
                unreachable!("remove_slot: slot is not removable")
            }
        };

        // Mechanically drop the removed target's phi incomings that named
        // `from`, but keep one per surviving parallel `from → target` edge.
        // Removing one arm of a `cond_br %c, X, X` collapses to `br X`, so
        // `from` STILL reaches `X` through the surviving arm; the survivor count
        // is read off the now-mutated terminator (0 for the normal single-edge
        // removal, 1 when the sibling arm targeted the same block). All blocks
        // share the module's label type, so `from`'s block carries the same
        // module ref and label type as the target.
        let target_block =
            BasicBlock::<Dyn, Terminated, B>::from_parts(target_id, from_block.module, from.ty);
        let surviving = crate::cfg::sync_block_uses(&edit, term_id, target_id);
        self.drop_incoming_from_pred(&edit, &target_block, from_id, surviving);

        // Internal: both are blocks of the function under edit.
        let module_id = from_block.module_ref().id();
        if surviving == 0 {
            self.cfg_updates.push(CfgUpdate::delete(
                BlockId::from_raw(module_id, from_id),
                BlockId::from_raw(module_id, target_id),
            ));
        }
        edit.complete();
        Ok(())
    }

    /// Mechanical body of every typed terminator-edit handle's `redirect_*`:
    /// reject `from` already reaching
    /// `new_to`, validate `phi_values` against `new_to`'s leading phis,
    /// retarget each occurrence selected by `slot` onto `new_to`, update
    /// both destinations' PHIs and log the changes in block adjacency.
    ///
    /// This is the single validated mutation path, so both the "`from` already
    /// reaches `new_to`" edge precondition and the `phi_values` arity/type
    /// check live here (the former first, preserving the
    /// edge-precondition-before-phi-arity error priority); every typed redirect
    /// handle inherits them for
    /// free. Both are checked *before* any mutation, so a rejected call leaves
    /// the terminator and every phi untouched. The remaining "find-the-slot"
    /// precondition (that `old_to` names a live case) is witnessed by the
    /// target-based [`SwitchEdit::redirect_successor`] via
    /// [`Self::switch_has_case_successor`]; the role-named ops read their arm
    /// off the current terminator and need no such lookup.
    ///
    /// For the role slots (`BrThen`/`BrElse`/`BrUncond`/`InvokeNormal`/
    /// `InvokeUnwind`/`CallBrDefault`/`CallBrIndirect`) the old target is read
    /// off the current terminator; for `SwitchCase(old)` it is carried in the
    /// slot.
    fn redirect_slot(
        &mut self,
        from: &BasicBlockView<'m, B>,
        term_id: ValueSlot,
        slot: EditSlot,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        // The edit mutates `from`'s terminator, so the block is re-resolved at
        // this context's own `Mutable` reference; the view is `ReadOnly`.
        let from_block = self.resolve_basic_block(from.id())?;
        self.admit_terminator(&from_block, term_id)?;
        // Internal: the pass's own block, read in its own module.
        let from_id = from_block.slot_trusting_same_module();
        // Resolve the target *first*: an id from another module, or a block of
        // another function or of none, is refused here, before any successor
        // scan or phi read touches the arena. A branch may only name a block
        // of its own function.
        let new_block = self.resolve_basic_block(new_to)?;
        // Internal: admitted by `resolve_basic_block` just above.
        let new_id = new_block.slot_trusting_same_module();
        // Same for the seed values: resolve every caller-supplied `ValueId`
        // against this module *before* any precondition scan, so a foreign id
        // is rejected while the terminator and every phi are still untouched.
        // These views are ephemeral — they live only for the rest of this call.
        let phi_values: Vec<Value<'m, B>> = phi_values
            .iter()
            .map(|id| id.resolve_checked(from_block.module_ref()))
            .collect::<IrResult<_>>()?;
        let phi_values = &phi_values[..];
        let ctx = self.patch.module_mut().core_ref().context();

        // Centralized edge precondition: `from` must not already reach
        // `new_to`. Redirect mints a fresh edge, so each new-target phi gains
        // exactly one `(value, from)` incoming; if `from` already reached
        // `new_to`, seeding would add a duplicate for the same predecessor.
        // Checked here (over the terminator's live successor set, which covers
        // every terminator kind uniformly) and BEFORE the phi-values check, so
        // every redirect path — legacy and typed — shares it at the same error
        // priority.
        if crate::cfg::successor_ids(&from_block).contains(&new_id) {
            return Err(CfgEditError::AlreadyReaches.into());
        }
        let function = self.function().as_function();
        if function
            .stored_entry_block()
            .is_some_and(|entry| entry.slot_trusting_same_module() == new_id)
        {
            return Err(CfgEditError::EntryBlockTarget.into());
        }

        // Collect `new_to`'s leading phis (its block parameters) and validate
        // `phi_values` against them BEFORE mutating — all-or-nothing, mirroring
        // the block-argument branch builder.
        let param_phis = crate::basic_block::block_parameter_phis(from_block.module_ref(), new_id);
        if param_phis.len() != phi_values.len() {
            return Err(IrError::PhiArgArityMismatch {
                expected: param_phis.len(),
                got: phi_values.len(),
            });
        }
        for (phi, value) in param_phis.iter().zip(phi_values.iter()) {
            let phi_ty = phi.ty;
            // Internal: each value was resolved against this module above.
            let value_ty = value.ty().slot_trusting_same_module();
            if value_ty != phi_ty {
                return Err(IrError::TypeMismatch {
                    expected: Type::new(phi_ty, from_block.module_ref()).kind_label(),
                    got: Type::new(value_ty, from_block.module_ref()).kind_label(),
                });
            }
        }

        if !phi_values.is_empty() {
            // Paths reaching the predecessor are unaffected by a redirect
            // of its outgoing edge. Its own invoke result moves with the
            // normal edge, identified here by its current destination.
            let mut dominance_target = new_id;
            if matches!(slot, EditSlot::InvokeNormal)
                && let ValueKindData::Instruction(instruction) = &ctx.value_data(term_id).kind
                && let InstructionKindData::Invoke(invoke) = &instruction.kind
            {
                dominance_target = invoke.normal_dest.get();
            }
            let dominators = DominatorTree::from_admitted(function);
            let owner = function.slot_trusting_same_module();
            for &value in phi_values {
                check_incoming_availability(&dominators, owner, value, from_id, dominance_target)?;
            }
        }

        // Match the current occurrence and check the indirect index before
        // reserving the revision. No fallible admission follows the write.
        let ValueKindData::Instruction(instruction) = &ctx.value_data(term_id).kind else {
            return Err(CfgEditError::MissingSuccessorOccurrence.into());
        };
        // A switch edit redirects every matching case. Count its actual
        // multiplicity before the publication, while the old targets exist.
        let redirected = match (&instruction.kind, slot) {
            (InstructionKindData::Switch(switch), EditSlot::SwitchCase(old)) => {
                let count = switch
                    .cases
                    .borrow()
                    .iter()
                    .filter(|(_, target)| *target == old)
                    .count();
                if count == 0 {
                    return Err(CfgEditError::MissingSuccessorOccurrence.into());
                }
                count
            }
            _ => 1,
        };
        for phi in &param_phis {
            crate::instr_types::HungOffOperands::Phi
                .require_room(phi.payload.incoming.borrow().len(), redirected)?;
        }
        let edit;
        let old_id = match (&instruction.kind, slot) {
            (InstructionKindData::Switch(switch), EditSlot::SwitchCase(old)) => {
                edit = self.begin_terminator_edit(term_id)?;
                for (_, target) in switch.cases.write(&edit).iter_mut() {
                    if *target == old {
                        *target = new_id;
                    }
                }
                old
            }
            (InstructionKindData::Br(branch), slot) => {
                let mut kind = branch.kind.borrow().clone();
                let destination = match (&mut kind, slot) {
                    (BranchKind::Unconditional(target), EditSlot::BrUncond) => target,
                    (BranchKind::Conditional { then_bb, .. }, EditSlot::BrThen) => then_bb,
                    (BranchKind::Conditional { else_bb, .. }, EditSlot::BrElse) => else_bb,
                    _ => return Err(CfgEditError::MissingSuccessorOccurrence.into()),
                };
                edit = self.begin_terminator_edit(term_id)?;
                let old = core::mem::replace(destination, new_id);
                *branch.kind.write(&edit) = kind;
                old
            }
            (kind, slot) => {
                let destination = match (kind, slot) {
                    (InstructionKindData::Switch(switch), EditSlot::SwitchDefault) => {
                        &switch.default_bb
                    }
                    (InstructionKindData::Invoke(invoke), EditSlot::InvokeNormal) => {
                        &invoke.normal_dest
                    }
                    (InstructionKindData::Invoke(invoke), EditSlot::InvokeUnwind) => {
                        &invoke.unwind_dest
                    }
                    (InstructionKindData::CallBr(callbr), EditSlot::CallBrDefault) => {
                        &callbr.default_dest
                    }
                    (InstructionKindData::CallBr(callbr), EditSlot::CallBrIndirect(index)) => {
                        callbr.indirect_dests.get(index).ok_or(
                            CfgEditError::IndirectDestinationOutOfRange {
                                index,
                                count: callbr.indirect_dests.len(),
                            },
                        )?
                    }
                    _ => return Err(CfgEditError::MissingSuccessorOccurrence.into()),
                };
                edit = self.begin_terminator_edit(term_id)?;
                destination.replace(&edit, new_id)
            }
        };

        // Count the surviving parallel edges in the new CFG.
        let old_block =
            BasicBlock::<Dyn, Terminated, B>::from_parts(old_id, from_block.module, from.ty);
        let surviving = crate::cfg::sync_block_uses(&edit, term_id, old_id);
        crate::cfg::sync_block_uses(&edit, term_id, new_id);
        // Publish the new uses first. If removing an old incoming empties
        // its PHI, replacement with poison must reach these uses too.
        for (phi, value) in param_phis.iter().zip(phi_values) {
            for _ in 0..redirected {
                edit.append_checked_phi_incoming(
                    phi.payload,
                    phi.id,
                    value.slot_trusting_same_module(),
                    from_id,
                );
            }
        }
        self.drop_incoming_from_pred(&edit, &old_block, from_id, surviving);

        {
            // Internal: all three are blocks of the function under edit.
            let module_id = from_block.module_ref().id();
            let block = |slot| BlockId::<Dyn, B>::from_raw(module_id, slot);
            let log = &mut self.cfg_updates;
            if surviving == 0 {
                log.push(CfgUpdate::delete(block(from_id), block(old_id)));
            }
            log.push(CfgUpdate::insert(block(from_id), block(new_id)));
        }
        edit.complete();
        Ok(())
    }

    /// Read the current `default` destination id of the `switch` terminator
    /// `term_id`. Used by [`SwitchEdit::remove_successor`] to reject removing
    /// the default edge (a `switch` must keep its default).
    fn switch_default_dest(&self, term_id: ValueSlot) -> ValueSlot {
        let ctx = self.patch.module_mut().core_ref().context();
        let ValueKindData::Instruction(i) = &ctx.value_data(term_id).kind else {
            unreachable!("switch_default_dest: terminator is not an instruction");
        };
        let InstructionKindData::Switch(switch) = &i.kind else {
            unreachable!("switch_default_dest: `SwitchEdit` term is not a switch");
        };
        switch.default_bb.get()
    }

    /// Whether any case of the `switch` terminator `term_id` targets `dest_id`.
    /// Used by [`SwitchEdit::redirect_successor`]/[`SwitchEdit::remove_successor`]
    /// to reject an `old_to` that is not a live case successor of the switch
    /// (the target-based typed ops carry `old_to` in the slot, so — unlike the
    /// role-named ops — they must witness that it names a real case; the
    /// classic "is not a successor" rejection). The
    /// default edge is deliberately not a case, so this returns `false` for it.
    fn switch_has_case_successor(&self, term_id: ValueSlot, dest_id: ValueSlot) -> bool {
        let ctx = self.patch.module_mut().core_ref().context();
        let ValueKindData::Instruction(i) = &ctx.value_data(term_id).kind else {
            unreachable!("switch_has_case_successor: terminator is not an instruction");
        };
        let InstructionKindData::Switch(switch) = &i.kind else {
            unreachable!("switch_has_case_successor: `SwitchEdit` term is not a switch");
        };
        switch.cases.borrow().iter().any(|entry| entry.1 == dest_id)
    }

    /// Narrow `from`'s terminator into a typed edit handle, choosing the arm
    /// by opcode (and splitting `br` from `cond_br` by
    /// [`is_conditional`](crate::BranchInst::is_conditional)). The returned
    /// [`TermEdit`] *type* fixes which edge ops exist — a `br` yields a
    /// [`BrEdit`] with only `redirect`, a `cond_br` a [`CondBrEdit`] with
    /// `remove_then`/`remove_else`, an `invoke`/`callbr` a handle with no
    /// `remove_*` at all — so a structurally-invalid edge edit (e.g. removing
    /// an `invoke`'s normal edge) is a *compile* error rather than a runtime
    /// rejection. Terminators with no editable edges here (`ret`,
    /// `unreachable`, `indirectbr`, and the exception-handling terminators)
    /// come back as [`TermEdit::Uneditable`] carrying the raw view.
    ///
    /// An editable handle exclusively borrows this editor. Reuse it for
    /// successive edits to the same terminator. Collapsing a conditional
    /// branch consumes its handle. Obtain a new handle after the collapse
    /// or after returning to the editor for other operations.
    ///
    /// `from` is a storable [`BlockId`] — the whole CFG-edit surface speaks one
    /// currency: block ids in (`from`, `new_to`, `old_to`), value ids for the
    /// phi seeds. Take an id off a [`BasicBlockView`] with
    /// [`BasicBlockView::id`].
    ///
    /// Errors: [`IrError::ForeignValueId`] if `from` is not from this module;
    /// [`CfgEditError::NoTerminator`] / [`CfgEditError::LastInstructionNotTerminator`]
    /// if `from` has no terminator.
    #[inline]
    pub fn edit_terminator<'e>(
        &'e mut self,
        from: BlockId<Dyn, B>,
    ) -> IrResult<TermEdit<'e, 'm, 'r, 'ctx, B, R>> {
        let from_block = self.resolve_basic_block(from)?;
        let from_view = BasicBlockView::new(from_block.copy_handle());
        let term = from_block
            .stored_last_instruction()
            .ok_or(CfgEditError::NoTerminator)?;
        // Internal: the terminator of a block resolved against this module.
        let term_id = term.slot_trusting_same_module();
        let kind = term
            .terminator_kind()
            .ok_or(CfgEditError::LastInstructionNotTerminator)?;
        Ok(match kind {
            TerminatorKind::Br(branch) => {
                if branch.is_conditional() {
                    TermEdit::CondBr(CondBrEdit {
                        reshape: self,
                        from: from_view,
                        term_id,
                    })
                } else {
                    TermEdit::Br(BrEdit {
                        reshape: self,
                        from: from_view,
                        term_id,
                    })
                }
            }
            TerminatorKind::Switch(_) => TermEdit::Switch(SwitchEdit {
                reshape: self,
                from: from_view,
                term_id,
            }),
            TerminatorKind::Invoke(_) => TermEdit::Invoke(InvokeEdit {
                reshape: self,
                from: from_view,
                term_id,
            }),
            TerminatorKind::CallBr(_) => TermEdit::CallBr(CallBrEdit {
                reshape: self,
                from: from_view,
                term_id,
            }),
            TerminatorKind::Ret(_)
            | TerminatorKind::IndirectBr(_)
            | TerminatorKind::Resume(_)
            | TerminatorKind::CatchReturn(_)
            | TerminatorKind::CleanupReturn(_)
            | TerminatorKind::CatchSwitch(_)
            | TerminatorKind::Unreachable(_) => TermEdit::Uneditable(InstructionView::from_parts(
                term_id,
                term.module.read_only(),
            )),
        })
    }

    /// `dyn_cast`-style narrow to a [`SwitchEdit`]: `Err` if `from`'s
    /// terminator is not a `switch`.
    ///
    /// Errors: as [`Self::edit_terminator`], or
    /// [`CfgEditError::TerminatorKindMismatch`] if its terminator is not a
    /// `switch`.
    #[inline]
    pub fn edit_switch<'e>(
        &'e mut self,
        from: BlockId<Dyn, B>,
    ) -> IrResult<SwitchEdit<'e, 'm, 'r, 'ctx, B, R>> {
        match self.edit_terminator(from)? {
            TermEdit::Switch(edit) => Ok(edit),
            _ => Err(CfgEditError::TerminatorKindMismatch {
                expected: EditedTerminator::Switch,
            }
            .into()),
        }
    }

    /// `dyn_cast`-style narrow to a [`CondBrEdit`]: `Err` if `from`'s
    /// terminator is not a conditional `br`.
    ///
    /// Errors: as [`Self::edit_terminator`], or
    /// [`CfgEditError::TerminatorKindMismatch`] if its terminator is not a
    /// `cond_br`.
    #[inline]
    pub fn edit_cond_br<'e>(
        &'e mut self,
        from: BlockId<Dyn, B>,
    ) -> IrResult<CondBrEdit<'e, 'm, 'r, 'ctx, B, R>> {
        match self.edit_terminator(from)? {
            TermEdit::CondBr(edit) => Ok(edit),
            _ => Err(CfgEditError::TerminatorKindMismatch {
                expected: EditedTerminator::ConditionalBranch,
            }
            .into()),
        }
    }

    /// `dyn_cast`-style narrow to a [`BrEdit`]: `Err` if `from`'s terminator is
    /// not an *unconditional* `br` (a `cond_br` is rejected — narrow it with
    /// [`Self::edit_cond_br`] instead).
    ///
    /// Errors: as [`Self::edit_terminator`], or
    /// [`CfgEditError::TerminatorKindMismatch`] if its terminator is not an
    /// unconditional `br`.
    #[inline]
    pub fn edit_br<'e>(
        &'e mut self,
        from: BlockId<Dyn, B>,
    ) -> IrResult<BrEdit<'e, 'm, 'r, 'ctx, B, R>> {
        match self.edit_terminator(from)? {
            TermEdit::Br(edit) => Ok(edit),
            _ => Err(CfgEditError::TerminatorKindMismatch {
                expected: EditedTerminator::Branch,
            }
            .into()),
        }
    }

    /// `dyn_cast`-style narrow to an [`InvokeEdit`]: `Err` if `from`'s
    /// terminator is not an `invoke`.
    ///
    /// Errors: as [`Self::edit_terminator`], or
    /// [`CfgEditError::TerminatorKindMismatch`] if its terminator is not an
    /// `invoke`.
    #[inline]
    pub fn edit_invoke<'e>(
        &'e mut self,
        from: BlockId<Dyn, B>,
    ) -> IrResult<InvokeEdit<'e, 'm, 'r, 'ctx, B, R>> {
        match self.edit_terminator(from)? {
            TermEdit::Invoke(edit) => Ok(edit),
            _ => Err(CfgEditError::TerminatorKindMismatch {
                expected: EditedTerminator::Invoke,
            }
            .into()),
        }
    }

    /// `dyn_cast`-style narrow to a [`CallBrEdit`]: `Err` if `from`'s
    /// terminator is not a `callbr`.
    ///
    /// Errors: as [`Self::edit_terminator`], or
    /// [`CfgEditError::TerminatorKindMismatch`] if its terminator is not a
    /// `callbr`.
    #[inline]
    pub fn edit_callbr<'e>(
        &'e mut self,
        from: BlockId<Dyn, B>,
    ) -> IrResult<CallBrEdit<'e, 'm, 'r, 'ctx, B, R>> {
        match self.edit_terminator(from)? {
            TermEdit::CallBr(edit) => Ok(edit),
            _ => Err(CfgEditError::TerminatorKindMismatch {
                expected: EditedTerminator::CallBr,
            }
            .into()),
        }
    }

    /// Insert a fully-witnessed phi at `block`'s phi head from **typed**
    /// incomings, and return its result as the same typed id `Id`.
    ///
    /// Every incoming shares the one id type `Id`, so the phi's result type is
    /// derived from them (no restated type argument — the erased
    /// [`Self::insert_phi_dyn`] is what takes a `Type`), and mixing a wrong-typed
    /// incoming is a **compile error** rather than the runtime coherence error
    /// the erased path raises. For a statically-marked `Id` (`IntValueId<i32>`,
    /// `PointerValueId`, `FloatValueId<f64>`, …) the type-agreement obligation the
    /// verifier and parser check is discharged at compile time; for an
    /// erased-marker `Id` (`IntValueId<IntDyn>`) the width still varies per id,
    /// so the shared runtime coherence check still applies.
    ///
    /// In *and* out this is id currency: the incomings are the storable ids the
    /// builders hand back, and the result is the storable id of the new phi —
    /// view it with [`Module::resolve`](crate::Module::resolve) when a read is needed.
    ///
    /// The completeness and dominance obligations are *not* in the type (the CFG
    /// shape is dynamic), so they are witnessed at the call exactly as
    /// [`Self::insert_phi_dyn`] describes.
    ///
    /// Requires at least one incoming (the result type is read from the first);
    /// a zero-incoming phi has no type to give — use [`Self::insert_phi_dyn`] for
    /// that degenerate case.
    ///
    /// Errors: [`CfgEditError::PhiWithoutIncoming`] if `incomings` is empty;
    /// [`IrError::ForeignValueId`] if an incoming id is not from this module;
    /// otherwise the same errors as [`Self::insert_phi_dyn`] (dominance /
    /// coherence).
    ///
    /// [`PhiValueId`] restricts `Id` to typed value IDs that a PHI can produce.
    /// Use [`Self::insert_phi_dyn`] when the incoming values are erased.
    #[inline]
    pub fn insert_phi<Id, I>(
        &mut self,
        block: BlockId<Dyn, B>,
        incomings: &[(Id, BlockId<Dyn, B>)],
    ) -> IrResult<Id>
    where
        Id: PhiValueId<'m, B>,
        R: AnalysisSelector<'ctx, B, DominatorTreeAnalysis, I>,
    {
        let module_ref = self.patch.module_mut().capability_ref();
        let (first, _) = *incomings.first().ok_or(CfgEditError::PhiWithoutIncoming)?;
        // Resolve each incoming id to its ephemeral handle (tag-checked) and
        // widen; a foreign id is rejected before any arena work.
        let mut erased: Vec<(Value<'m, B>, BlockId<Dyn, B>)> = Vec::with_capacity(incomings.len());
        for (id, pred) in incomings {
            let view = id.resolve_checked(module_ref)?;
            erased.push((view.as_erased(), *pred));
        }
        let ty = first.resolve_checked(module_ref)?.ty();
        let phi = self.insert_phi_value::<I, _>(block, ty, &erased)?;
        // The PHI has the first incoming's exact type, which witnesses Id.
        Ok(Id::phi_id_from_slot(
            module_ref.id(),
            SealedValueSlot(phi.slot_trusting_same_module()),
        ))
    }

    /// Insert a fully-witnessed phi at `block`'s phi head from erased incomings,
    /// and return its erased result [`Value`]. The `_dyn` (erased-type) twin of
    /// [`Self::insert_phi`]; also the zero-incoming path, since it takes the
    /// result `ty` explicitly instead of deriving it.
    ///
    /// Do not insert into a block whose leading phis are block parameters
    /// (created by [`IrBuilder::append_block_with_params`](crate::IrBuilder)):
    /// the new phi lands in that same head group, where the block-argument path
    /// would miscount it as an extra block parameter.
    ///
    /// Because a [`ReshapeCfg`] pass sees a *complete* CFG, every SSA obligation
    /// a phi carries is witnessed here at the call — none is deferred to
    /// [`Module::verify`](crate::Module::verify):
    ///
    /// 1. **Completeness / type / differing-duplicate** — `block`'s predecessor
    ///    multiset is rebuilt by inverting the CFG successors of the function's
    ///    blocks (edge multiplicity preserved), then the authoritative
    ///    per-phi coherence check the verifier and parser share is run over the
    ///    incomings.
    /// 2. **Incoming-value dominance** — each incoming value must dominate the
    ///    edge it flows in on. An invoke result is available through the
    ///    normal edge, including a PHI incoming on that edge. The
    ///    verdicts are read from the **repaired** dominator tree via
    ///    [`Self::analysis_repaired`].
    ///
    /// The borrow of the dominator tree is `&mut self`-tied, so it is read and
    /// every dominance verdict is settled *before* any IR mutation; the phi is
    /// created only once all obligations are witnessed. A phi insertion adds no
    /// CFG edge. Its publication changes the module revision without adding
    /// a [`CfgUpdate`].
    ///
    /// The pass must declare [`DominatorTreeAnalysis`] in its `Requires`: the
    /// `R: AnalysisSelector<.., DominatorTreeAnalysis, _>` bound below is
    /// unsatisfiable otherwise, so a pass that forgot it fails to compile — a
    /// type-level nudge rather than a runtime surprise.
    ///
    /// `ty` may be a type of any capability — one read through
    /// [`Self::module`] is [`ReadOnly`]. Naming a type is not
    /// mutating it; the type is admitted against this module.
    ///
    /// Errors: [`IrError::ForeignType`] if `ty` belongs to another module;
    /// [`IrError::PhiIncomingNotDominating`] if some incoming value does
    /// not dominate its edge; a coherence [`IrError`] (mapped from the shared
    /// phi check) if the incomings are incomplete, mistyped, or carry a
    /// differing duplicate for one predecessor.
    #[inline]
    pub fn insert_phi_dyn<I, T>(
        &mut self,
        block: BlockId<Dyn, B>,
        ty: T,
        incomings: &[(ValueId<B>, BlockId<Dyn, B>)],
    ) -> IrResult<ValueId<B>>
    where
        R: AnalysisSelector<'ctx, B, DominatorTreeAnalysis, I>,
        T: IrType<'m, B>,
    {
        let module_ref = self.patch.module_mut().capability_ref();
        // Resolve the caller's value ids to ephemeral handles (tag-checked)
        // before anything else; a foreign id is rejected with
        // `IrError::ForeignValueId` while nothing has been touched.
        let mut resolved: Vec<(Value<'m, B>, BlockId<Dyn, B>)> =
            Vec::with_capacity(incomings.len());
        for (id, pred) in incomings {
            resolved.push((id.resolve_checked(module_ref)?, *pred));
        }
        self.insert_phi_value::<I, _>(block, ty, &resolved)
            .map(|phi| phi.id())
    }

    /// Shared core of [`Self::insert_phi`] / [`Self::insert_phi_dyn`]: every
    /// obligation is witnessed here and the freshly created phi is handed back
    /// as the ephemeral [`Value`] handle. Crate-private on purpose — the two
    /// public wrappers are what mint the storable id (typed and erased
    /// respectively), so the handle never escapes the module.
    fn insert_phi_value<I, T>(
        &mut self,
        block: BlockId<Dyn, B>,
        ty: T,
        incomings: &[(Value<'m, B>, BlockId<Dyn, B>)],
    ) -> IrResult<Value<'m, B>>
    where
        R: AnalysisSelector<'ctx, B, DominatorTreeAnalysis, I>,
        T: IrType<'m, B>,
    {
        // Boundary: the caller's phi type (from `insert_phi_dyn`), admitted
        // before any coherence, dominance or arena work reads it.
        let ty = ty.as_type();
        let ty_id = ty.slot_in(self.patch.module_mut().id())?;
        if !valid_phi_result_type(ty) {
            return Err(PhiInsertionError::InvalidResultType {
                result_type: ty.rendered(),
            }
            .into());
        }
        let target_block = self.resolve_basic_block(block)?;
        // Internal: resolved against this module by `resolve_basic_block`. The
        // incoming values below were resolved from tagged ids by both callers.
        let target_id = target_block.slot_trusting_same_module();
        crate::basic_block::require_no_block_parameters(target_block.module_ref(), target_id)?;
        // Resolve every predecessor id against this function's module up front:
        // a foreign `BlockId` is rejected before any coherence, dominance, or
        // arena work runs. The resolved labels are the ephemeral views the rest
        // of this method reads through.
        let module_ref = target_block.module_ref();
        let incomings: Vec<_> = incomings
            .iter()
            .map(|(value, pred)| pred.into_basic_block_label(module_ref).map(|l| (*value, l)))
            .collect::<IrResult<_>>()?;
        let incomings = &incomings[..];

        // (1) Predecessor multiset of `block`: invert `block_successors` over
        // the function's blocks (the pattern `check_function_phi_coherence`
        // uses), keeping edge multiplicity so a multi-edge is counted once per
        // edge.
        let mut preds: Vec<ValueSlot> = Vec::new();
        for bb in self.function().stored_basic_blocks() {
            let handle = bb.as_basic_block();
            let pred_id = handle.slot_trusting_same_module();
            for succ in crate::cfg::successor_ids(&handle) {
                if succ == target_id {
                    preds.push(pred_id);
                }
            }
        }

        // (2) Completeness / type / differing-duplicate: the authoritative
        // per-phi coherence algorithm, mapped to an `IrError` on failure.
        crate::instr_types::HungOffOperands::Phi.require_room(0, incomings.len())?;
        let incoming_ids: Vec<(ValueSlot, ValueSlot)> = incomings
            .iter()
            .map(|(value, pred)| {
                (
                    value.slot_trusting_same_module(),
                    pred.slot_trusting_same_module(),
                )
            })
            .collect();
        let ctx = self.patch.module_mut().core_ref().context();
        let value_ty_of = |id: ValueSlot| ctx.value_data(id).ty;
        if let Err(violation) = check_phi_incoming(ty_id, &incoming_ids, &preds, &value_ty_of) {
            // Same renderer the .ll parser uses for its coherence diagnostics,
            // so a pass-side insert and a parse report the same message for the
            // same failure.
            return Err(describe_phi_violation(
                violation,
                ty_id,
                self.patch.module_mut().module_ref(),
            )
            .into());
        }
        // (3) SSA dominance, witnessed before any IR mutation.
        let owner = self.function().as_function().slot_trusting_same_module();
        {
            let dt = self.analysis_repaired::<DominatorTreeAnalysis, _>()?;
            for (value, pred) in incomings {
                check_incoming_availability(
                    dt,
                    owner,
                    *value,
                    pred.slot_trusting_same_module(),
                    target_id,
                )?;
            }
        }
        // (4) All witnessed — create the phi at `block`'s phi head and record
        // every incoming. `make_phi_in_block` is cursor-independent, so an
        // Unpositioned builder is fine.
        let builder = IrBuilder::new(&mut self.patch.layout);
        let edit = builder
            .publication_authority()
            .begin_publication(Some(&self.patch.writer_revision))?;
        let phi_val = builder.make_phi_in_block(&edit, target_id, ty_id);
        let ValueKindData::Instruction(instruction) = &phi_val.data().kind else {
            unreachable!("the PHI builder emits an instruction");
        };
        let InstructionKindData::Phi(payload) = &instruction.kind else {
            unreachable!("the PHI builder emits a PHI");
        };
        for (incoming, predecessor) in incoming_ids {
            edit.append_checked_phi_incoming(
                payload,
                phi_val.slot_trusting_same_module(),
                incoming,
                predecessor,
            );
        }
        edit.complete();
        Ok(phi_val)
    }

    /// An unchanged loan preserves every analysis. After an edit the driver
    /// can preserve a cached CFG analysis if it repairs the recorded updates.
    #[inline]
    pub fn done(self) -> FnReport<B> {
        FnReport::from_editor::<ReshapeCfg>(self.patch.function, self.patch.start, self.cfg_updates)
    }
}

// ==========================================================================
// Typed terminator edit handles
// ==========================================================================
//
// Each handle narrows one terminator into a value whose *type* fixes which edge
// ops exist, so a structurally-invalid CFG edge edit is a *compile* error, not a
// runtime rejection:
//
//   * an unconditional `br` has exactly one edge that cannot be removed (nothing
//     would remain), so [`BrEdit`] has `redirect` but no `remove`;
//   * an `invoke`/`callbr` edge is never removable, so [`InvokeEdit`]/
//     [`CallBrEdit`] carry only `redirect_*`;
//   * a `switch` must keep its default, so [`SwitchEdit`] has `remove_successor`
//     but no `remove_default`;
//   * collapsing a `cond_br` consumes one arm, so [`CondBrEdit::remove_then`]/
//     `remove_else` take `self` by value (a second collapse is a use-after-move).
//
// The `remove_*` methods live on NO shared trait — they are inherent methods on
// the one handle each belongs to — so `invoke_edit.remove_normal(..)` is an
// `E0599 no method`, proven by the compile-fail fixtures. Every method delegates
// to the shared, single-validated [`FnReshape::redirect_slot`]/
// [`FnReshape::remove_slot`], so the typed surface inherits the same phi and
// edge validation as the legacy edge ops for free.

/// Typed edit handle for an unconditional `br` terminator. Its sole edge cannot
/// be removed. This handle can split or redirect it.
#[derive(Branded)]
#[branded(Debug)]
pub struct BrEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    reshape: &'e mut FnReshape<'m, 'r, 'ctx, B, R>,
    from: BasicBlockView<'m, B>,
    term_id: ValueSlot,
}

impl<'e, 'm, 'r, 'ctx, B, R> BrEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Insert a forwarding block and retarget the destination's PHI incomings.
    /// A terminator carrying loop metadata requires a specialized edit.
    ///
    /// Returns the forwarding branch as an insertion anchor.
    pub fn split(&mut self, name: &str) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        self.reshape.split_edited_edge(
            &self.from,
            self.term_id,
            SplitSuccessor::Unconditional,
            name,
        )
    }

    /// Retarget the branch's sole edge onto `new_to`, seeding `new_to`'s leading
    /// phis with `phi_values`. Runs through the shared, single-validated redirect
    /// path; see [`SwitchEdit::redirect_successor`] for the phi-values contract
    /// and errors.
    #[inline]
    pub fn redirect(&mut self, new_to: BlockId<Dyn, B>, phi_values: &[ValueId<B>]) -> IrResult<()> {
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::BrUncond,
            new_to,
            phi_values,
        )
    }
}

/// Typed edit handle for a conditional `br` (`cond_br`). Either arm may be
/// redirected; removing an arm collapses the `cond_br` to an unconditional `br`
/// to the survivor, so the `remove_*` methods consume `self` — a `cond_br` has
/// exactly one collapse, and a second would be a use-after-move.
#[derive(Branded)]
#[branded(Debug)]
pub struct CondBrEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    reshape: &'e mut FnReshape<'m, 'r, 'ctx, B, R>,
    from: BasicBlockView<'m, B>,
    term_id: ValueSlot,
}

impl<'e, 'm, 'r, 'ctx, B, R> CondBrEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Insert a forwarding block on the true edge and retarget its PHIs.
    /// A terminator carrying loop metadata requires a specialized edit.
    ///
    /// Returns the forwarding branch as an insertion anchor.
    pub fn split_then(&mut self, name: &str) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        self.reshape
            .split_edited_edge(&self.from, self.term_id, SplitSuccessor::Then, name)
    }

    /// Insert a forwarding block on the false edge and retarget its PHIs.
    /// A terminator carrying loop metadata requires a specialized edit.
    ///
    /// Returns the forwarding branch as an insertion anchor.
    pub fn split_else(&mut self, name: &str) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        self.reshape
            .split_edited_edge(&self.from, self.term_id, SplitSuccessor::Else, name)
    }

    /// Retarget the `then` arm onto `new_to`, seeding `new_to`'s leading phis
    /// with `phi_values`. See [`SwitchEdit::redirect_successor`] for the
    /// phi-values contract and errors.
    #[inline]
    pub fn redirect_then(
        &mut self,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::BrThen,
            new_to,
            phi_values,
        )
    }

    /// Retarget the `else` arm onto `new_to`, seeding `new_to`'s leading phis
    /// with `phi_values`. See [`SwitchEdit::redirect_successor`] for the
    /// phi-values contract and errors.
    #[inline]
    pub fn redirect_else(
        &mut self,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::BrElse,
            new_to,
            phi_values,
        )
    }

    /// Remove the `then` edge, collapsing the `cond_br` to an unconditional `br`
    /// to the surviving `else` target and deregistering the now-dead condition
    /// operand. Consumes `self`: the `cond_br` no longer exists after the
    /// collapse, so a second removal cannot be spelled. See
    /// [`SwitchEdit::remove_successor`] for the shared phi maintenance.
    #[inline]
    pub fn remove_then(self) -> IrResult<()> {
        self.reshape
            .remove_slot(&self.from, self.term_id, EditSlot::BrThen)
    }

    /// Remove the `else` edge, collapsing the `cond_br` to an unconditional `br`
    /// to the surviving `then` target. Consumes `self` (see
    /// [`Self::remove_then`]).
    #[inline]
    pub fn remove_else(self) -> IrResult<()> {
        self.reshape
            .remove_slot(&self.from, self.term_id, EditSlot::BrElse)
    }
}

/// Typed edit handle for a `switch`. A case edge (identified by its old target)
/// or the default edge may be redirected; a case edge may be removed, but the
/// default may not — a `switch` must keep its default — so there is no
/// `remove_default`.
#[derive(Branded)]
#[branded(Debug)]
pub struct SwitchEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    reshape: &'e mut FnReshape<'m, 'r, 'ctx, B, R>,
    from: BasicBlockView<'m, B>,
    term_id: ValueSlot,
}

impl<'e, 'm, 'r, 'ctx, B, R> SwitchEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Insert a forwarding block on the default edge and retarget its PHIs.
    /// A terminator carrying loop metadata requires a specialized edit.
    ///
    /// Returns the forwarding branch as an insertion anchor.
    pub fn split_default(&mut self, name: &str) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        self.reshape.split_edited_edge(
            &self.from,
            self.term_id,
            SplitSuccessor::SwitchDefault,
            name,
        )
    }

    /// Insert a forwarding block for the case identified by this integer
    /// constant. Other cases with the same destination keep their edges.
    /// A terminator carrying loop metadata requires a specialized edit.
    ///
    /// Returns the forwarding branch as an insertion anchor.
    pub fn split_case<W: IntWidth, C: Capability>(
        &mut self,
        case: ConstantIntValue<'_, W, B, C>,
        name: &str,
    ) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        let case = case
            .as_erased()
            .slot_in(self.reshape.patch.module_mut().id())?;
        self.reshape.split_edited_edge(
            &self.from,
            self.term_id,
            SplitSuccessor::SwitchCase(case),
            name,
        )
    }

    /// Retarget every case whose destination is `old_to` onto `new_to`,
    /// dropping `old_to`'s `from`-incomings and seeding `new_to`'s leading phis
    /// with `phi_values` — all as one op. This is the **canonical redirect
    /// contract**; every other `redirect_*` on the typed edit handles shares it.
    ///
    /// **Typed phi values.** `phi_values` is aligned to `new_to`'s leading phis
    /// (its block parameters), one storable [`ValueId`] per phi: its length must
    /// equal that count ([`IrError::PhiArgArityMismatch`]) and each value's type
    /// must match its phi ([`IrError::TypeMismatch`]). Every id is resolved
    /// against this module first, so a foreign one is rejected with
    /// [`IrError::ForeignValueId`]. All three checks run, together with the edge
    /// precondition, *before* any mutation, so a rejected call leaves the
    /// terminator and every phi untouched. The editor also checks each supplied
    /// value's availability on the redirected edge before mutating.
    ///
    /// **Phi maintenance.** `old_to`'s leading phis lose their `from` incomings;
    /// if `from` was `old_to`'s only predecessor, a phi thereby emptied is
    /// replaced with poison of its own type and erased (LLVM `removePredecessor`
    /// parity, keeping the result round-trippable). `new_to`'s leading phis each
    /// gain a `(phi_values[i], from)` incoming for each redirected case,
    /// with a corresponding use-list entry per incoming.
    ///
    /// Records one insertion for the driver, and a deletion when the old
    /// destination loses its last edge from this source.
    ///
    /// Errors: [`CfgEditError::NotACaseSuccessor`] / [`CfgEditError::AlreadyReaches`] if `old_to` is not a case successor
    /// of this switch or `from` already reaches `new_to`;
    /// [`IrError::PhiArgArityMismatch`] / [`IrError::TypeMismatch`] for a
    /// mis-sized or mistyped `phi_values`.
    #[inline]
    pub fn redirect_successor(
        &mut self,
        old_to: BlockId<Dyn, B>,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        let old_id = old_to
            .into_basic_block_label(self.reshape.patch.module_mut().module_ref())?
            // Internal: admitted by `into_basic_block_label` just above.
            .slot_trusting_same_module();
        // `old_to` is target-based, so witness it names a live case before
        // delegating: a bogus `old_to` retargets zero cases yet the shared tail
        // would still seed `new_to`'s phis / log a spurious `CfgUpdate`. This
        // also rejects `old_to == default` (the default is not a case; edit it
        // with [`Self::redirect_default`]).
        if !self.reshape.switch_has_case_successor(self.term_id, old_id) {
            return Err(CfgEditError::NotACaseSuccessor {
                edit: SwitchSuccessorEdit::Redirect,
            }
            .into());
        }
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::SwitchCase(old_id),
            new_to,
            phi_values,
        )
    }

    /// Retarget the default edge onto `new_to`, seeding `new_to`'s leading phis
    /// with `phi_values`. See [`Self::redirect_successor`] for the phi-values
    /// contract and errors.
    #[inline]
    pub fn redirect_default(
        &mut self,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::SwitchDefault,
            new_to,
            phi_values,
        )
    }

    /// Remove every case whose destination is `old_to`, collapsing the
    /// `from → old_to` edge (the leftover `switch` keeps its default). This is
    /// the **canonical edge-removal contract** for its phi maintenance, shared
    /// by [`CondBrEdit::remove_then`]/[`CondBrEdit::remove_else`].
    ///
    /// **Phi maintenance.** Once the edge is gone `from` is no longer a
    /// predecessor of `old_to`, so every leading phi in `old_to` loses all its
    /// `(value, from)` incomings (LLVM `removePredecessor`), each removed value's
    /// use-list updated so RAUW stays correct. A phi left with a single entry is
    /// legal (the uniform-phi fold cleans it later); if `from` was `old_to`'s
    /// *only* predecessor, a phi left with **zero** incomings — which has no
    /// legal textual form, so the module would not round-trip — is replaced with
    /// poison of its own type and erased.
    ///
    /// Records a [`CfgUpdate`] delete for the driver.
    ///
    /// Errors: [`CfgEditError::RemoveSwitchDefault`] if `old_to` is the
    /// switch's default edge (a `switch` must keep its default), or
    /// [`CfgEditError::NotACaseSuccessor`] if it is not a case successor.
    #[inline]
    pub fn remove_successor(&mut self, old_to: BlockId<Dyn, B>) -> IrResult<()> {
        let old_id = old_to
            .into_basic_block_label(self.reshape.patch.module_mut().module_ref())?
            // Internal: admitted by `into_basic_block_label` just above.
            .slot_trusting_same_module();
        if self.reshape.switch_default_dest(self.term_id) == old_id {
            return Err(CfgEditError::RemoveSwitchDefault.into());
        }
        // `old_to` is target-based: witness it names a live case before
        // delegating, else `remove_slot` drops zero cases yet still logs a
        // spurious `CfgUpdate::delete` that corrupts incremental CFG analysis.
        if !self.reshape.switch_has_case_successor(self.term_id, old_id) {
            return Err(CfgEditError::NotACaseSuccessor {
                edit: SwitchSuccessorEdit::Remove,
            }
            .into());
        }
        self.reshape
            .remove_slot(&self.from, self.term_id, EditSlot::SwitchCase(old_id))
    }
}

/// Typed edit handle for an `invoke`. Both destinations (normal and unwind) may
/// be redirected. The normal edge may also be split. An `invoke` always has
/// exactly two edges.
#[derive(Branded)]
#[branded(Debug)]
pub struct InvokeEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    reshape: &'e mut FnReshape<'m, 'r, 'ctx, B, R>,
    from: BasicBlockView<'m, B>,
    term_id: ValueSlot,
}

impl<'e, 'm, 'r, 'ctx, B, R> InvokeEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Insert a forwarding block on the normal (non-unwind) edge.
    ///
    /// The invoke result is available in the forwarding block. PHIs in the
    /// original destination keep their incoming values and name the forwarding
    /// block as the predecessor for this edge. The unwind edge is left intact.
    /// Loop metadata requires a metadata-aware edit and is refused.
    ///
    /// Returns the forwarding branch as an insertion anchor.
    pub fn split_normal(&mut self, name: &str) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        self.reshape
            .split_edited_edge(&self.from, self.term_id, SplitSuccessor::InvokeNormal, name)
    }

    /// Retarget the normal (non-unwind) edge onto `new_to`, seeding `new_to`'s
    /// leading phis with `phi_values`. See [`SwitchEdit::redirect_successor`] for
    /// the phi-values contract and errors.
    #[inline]
    pub fn redirect_normal(
        &mut self,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::InvokeNormal,
            new_to,
            phi_values,
        )
    }

    /// Retarget the unwind edge onto `new_to`, seeding `new_to`'s leading phis
    /// with `phi_values`. See [`SwitchEdit::redirect_successor`] for the
    /// phi-values contract and errors.
    #[inline]
    pub fn redirect_unwind(
        &mut self,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::InvokeUnwind,
            new_to,
            phi_values,
        )
    }
}

/// Typed edit handle for a `callbr`. The default (fallthrough) edge and each
/// indirect edge may be redirected. The fallthrough and eligible indirect
/// edges may also be split. A `callbr` keeps its successor count.
#[derive(Branded)]
#[branded(Debug)]
pub struct CallBrEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    reshape: &'e mut FnReshape<'m, 'r, 'ctx, B, R>,
    from: BasicBlockView<'m, B>,
    term_id: ValueSlot,
}

impl<'e, 'm, 'r, 'ctx, B, R> CallBrEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Insert a forwarding block on the fallthrough edge, retargeting the
    /// destination's PHIs for that occurrence.
    ///
    /// A target shared with an indirect edge that begins with
    /// `llvm.callbr.landingpad` needs a specialized edit.
    ///
    /// Returns the forwarding branch as an insertion anchor.
    pub fn split_default(&mut self, name: &str) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        self.reshape.split_edited_edge(
            &self.from,
            self.term_id,
            SplitSuccessor::CallBrDefault,
            name,
        )
    }

    /// Insert a forwarding block on one inline-assembly label edge. The
    /// destination's PHIs retain the original value for this occurrence.
    ///
    /// The index is zero-based among the indirect destinations only.
    /// Intrinsic terminators and targets with `llvm.callbr.landingpad`
    /// require an editor that preserves their placement contracts.
    ///
    /// Returns the forwarding branch as an insertion anchor.
    pub fn split_indirect(
        &mut self,
        index: usize,
        name: &str,
    ) -> IrResult<PlacedInstruction<'m, B, ReadOnly>> {
        self.reshape.split_edited_edge(
            &self.from,
            self.term_id,
            SplitSuccessor::CallBrIndirect(index),
            name,
        )
    }

    /// Retarget the default (fallthrough) edge onto `new_to`, seeding `new_to`'s
    /// leading phis with `phi_values`. See [`SwitchEdit::redirect_successor`] for
    /// the phi-values contract and errors.
    #[inline]
    pub fn redirect_default(
        &mut self,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::CallBrDefault,
            new_to,
            phi_values,
        )
    }

    /// Retarget the `index`-th indirect edge onto `new_to`, seeding `new_to`'s
    /// leading phis with `phi_values`. An out-of-range `index` is rejected with
    /// [`CfgEditError::IndirectDestinationOutOfRange`]. See [`SwitchEdit::redirect_successor`] for
    /// the phi-values contract.
    #[inline]
    pub fn redirect_indirect(
        &mut self,
        index: usize,
        new_to: BlockId<Dyn, B>,
        phi_values: &[ValueId<B>],
    ) -> IrResult<()> {
        self.reshape.redirect_slot(
            &self.from,
            self.term_id,
            EditSlot::CallBrIndirect(index),
            new_to,
            phi_values,
        )
    }
}

/// A terminator narrowed by [`FnReshape::edit_terminator`] into whichever typed
/// edit handle its opcode admits. Matching on this enum recovers the concrete
/// handle whose method set encodes the legal edge ops (see the module-level
/// note on the typed edit handles). Terminators with no editable edges here
/// (`ret`, `unreachable`, `indirectbr`, and the exception-handling terminators)
/// come back as [`Self::Uneditable`].
#[derive(Branded)]
#[branded(Debug)]
pub enum TermEdit<'e, 'm, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// An unconditional `br`.
    Br(BrEdit<'e, 'm, 'r, 'ctx, B, R>),
    /// A conditional `br` (`cond_br`).
    CondBr(CondBrEdit<'e, 'm, 'r, 'ctx, B, R>),
    /// A `switch`.
    Switch(SwitchEdit<'e, 'm, 'r, 'ctx, B, R>),
    /// An `invoke`.
    Invoke(InvokeEdit<'e, 'm, 'r, 'ctx, B, R>),
    /// A `callbr`.
    CallBr(CallBrEdit<'e, 'm, 'r, 'ctx, B, R>),
    /// A terminator this surface does not edge-edit (`ret`, `unreachable`,
    /// `indirectbr`, `resume`, `catchret`, `cleanupret`, `catchswitch`),
    /// carrying its raw read-only view.
    Uneditable(InstructionView<'m, B, ReadOnly>),
}

impl MutatingFn for PatchBody {
    type Mutator<'m, 'r, 'ctx, B, R>
        = FnPatch<'m, 'r, 'ctx, B, R>
    where
        'ctx: 'm,
        'ctx: 'r,
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>;

    #[inline]
    fn borrow_token<'loan, 'm: 'loan, B: ModuleBrand>(
        _: CrateOnly,
        token: &'loan mut Self::Token<'m, B>,
    ) -> Self::Token<'loan, B> {
        token.reborrow()
    }

    #[inline]
    fn into_mutator<'m, 'r, 'ctx, B, R>(
        _: CrateOnly,
        token: Self::Token<'m, B>,
        function: FunctionView<'m, B>,
        results: R::ResultRefs<'r>,
    ) -> Self::Mutator<'m, 'r, 'ctx, B, R>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        'ctx: 'm,
        'ctx: 'r,
    {
        FnPatch::new(token, function, results)
    }

    fn finish_editor<B: ModuleBrand>(
        _: CrateOnly,
        editor: Self::Mutator<'_, '_, '_, B, ()>,
    ) -> FnReport<B> {
        editor.done()
    }
}

impl MutatingFn for ReshapeCfg {
    type Mutator<'m, 'r, 'ctx, B, R>
        = FnReshape<'m, 'r, 'ctx, B, R>
    where
        'ctx: 'm,
        'ctx: 'r,
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>;

    #[inline]
    fn borrow_token<'loan, 'm: 'loan, B: ModuleBrand>(
        _: CrateOnly,
        token: &'loan mut Self::Token<'m, B>,
    ) -> Self::Token<'loan, B> {
        token.reborrow()
    }

    #[inline]
    fn into_mutator<'m, 'r, 'ctx, B, R>(
        _: CrateOnly,
        token: Self::Token<'m, B>,
        function: FunctionView<'m, B>,
        results: R::ResultRefs<'r>,
    ) -> Self::Mutator<'m, 'r, 'ctx, B, R>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        'ctx: 'm,
        'ctx: 'r,
    {
        FnReshape::new(token, function, results)
    }

    fn finish_editor<B: ModuleBrand>(
        _: CrateOnly,
        editor: Self::Mutator<'_, '_, '_, B, ()>,
    ) -> FnReport<B> {
        editor.done()
    }
}

// ==========================================================================
// capability-graded pass API — module report, entry context, and mutator
// ==========================================================================

/// The preservation witnessed when a module pass finishes. As with
/// [`FnReport`], a saved report for a different owner or an earlier
/// revision cannot establish preservation.
#[derive(Debug)]
pub struct ModReport {
    module: ModuleId,
    revision: AnalysisRevision,
    pa: PreservedAnalyses,
}

impl ModReport {
    #[inline]
    pub(crate) fn from_pa<B: ModuleBrand>(
        module: ModuleView<'_, B>,
        pa: PreservedAnalyses,
    ) -> Self {
        Self {
            module: module.id(),
            revision: module.analysis_revision(),
            pa,
        }
    }

    pub(crate) fn into_pa<B: ModuleBrand>(
        self,
        module: ModuleView<'_, B>,
        before: AnalysisRevision,
    ) -> PreservedAnalyses {
        // A module rewrite has no preservation floor beyond an unchanged
        // key. A matching completion key alone says nothing about entry.
        if self.module == module.id()
            && self.revision == before
            && module.matches_analysis_revision(self.revision)
        {
            self.pa
        } else {
            PreservedAnalyses::none()
        }
    }
}

/// Consuming entry context handed to a module pass at capability rung `A` — the
/// module-level mirror of [`FnCx`], with a four-lifetime shape plus the
/// [`FnCx`] report/mutate flow.
///
/// Parameterized by the access marker `A` (which rung) and the module `Requires`
/// list `R` rather than by a pass trait, so the context type stands alone. The
/// `ModulePass` trait spells its `run` signature as
/// `ModCx<'m, '_, '_, 'ctx, B, Self::Access, Self::Requires>`, with both `'m` and
/// `'ctx` bound by `run` itself (see [`FnCx`]).
///
/// A pass may finish through [`ModCx::done`] before consuming the context.
/// A rewrite instead calls [`ModCx::mutate`] and finishes through its editor.
/// The driver checks the [`ModReport`] against the resulting module.
///
/// The module `token` (`'m`) borrows the
/// long-lived pipeline module, the prefetched `results` (`'r`) borrow the module
/// analysis manager only for the pass's scope, `mam` (`'r`) is a shared
/// cache-peek borrow, and `fam` (`'f`) is a reborrowed `&mut` for the fallible
/// per-function queries. (llvmkit-specific capability-context lock — no upstream
/// analog: LLVM module-pass contexts are untyped `Module&` + `MAM&`.)
pub struct ModCx<'m, 'r, 'f, 'ctx, B, A, R>
where
    B: ModuleBrand + 'ctx,
    A: ModAccess,
    R: ModuleAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
    'ctx: 'f,
{
    module: ModuleView<'m, B>,
    token: A::Token<'m, B>,
    results: R::ResultRefs<'r>,
    mam: &'r ModuleAnalysisManager<'ctx, B>,
    fam: &'f mut FunctionAnalysisManager<'ctx, B>,
}

/// Names the pass's subject and its rung. See [`FnCx`]'s `Debug` for why the
/// analysis results and the two managers are summarised out.
impl<'m, 'r, 'f, 'ctx, B, A, R> core::fmt::Debug for ModCx<'m, 'r, 'f, 'ctx, B, A, R>
where
    B: ModuleBrand + 'ctx,
    A: ModAccess,
    R: ModuleAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
    'ctx: 'f,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ModCx")
            .field("module", &self.module.name())
            .field("access", &core::any::type_name::<A>())
            .finish()
    }
}

impl<'m, 'r, 'f, 'ctx, B, A, R> ModCx<'m, 'r, 'f, 'ctx, B, A, R>
where
    B: ModuleBrand + 'ctx,
    A: ModAccess,
    R: ModuleAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
    'ctx: 'f,
{
    /// Assemble a context from the driver-prefetched parts. The driver-facing
    /// seam: [`crate::pass_manager::run_module_pass`] (in-crate) and these tests
    /// construct contexts here. `pub(crate)` — the honesty guarantee rests on
    /// [`ModReport::from_pa`] being non-public, not on this constructor, and the
    /// single-pass driver is now its sole non-test caller.
    #[inline]
    pub(crate) fn new(
        module: ModuleView<'m, B>,
        token: A::Token<'m, B>,
        results: R::ResultRefs<'r>,
        mam: &'r ModuleAnalysisManager<'ctx, B>,
        fam: &'f mut FunctionAnalysisManager<'ctx, B>,
    ) -> Self {
        Self {
            module,
            token,
            results,
            mam,
            fam,
        }
    }

    /// Read-only module view.
    #[inline]
    pub fn module(&self) -> ModuleView<'m, B> {
        self.module
    }

    /// Function views in declaration order.
    #[inline]
    pub fn functions(&self) -> IrResult<ModuleFunctionViews<'m, B>> {
        ModuleFunctionViews::new(self.module)
    }

    /// Infallible access to a `Requires`-declared module analysis result. The
    /// position index `I` is inferred; an undeclared analysis has no
    /// [`ModuleAnalysisSelector`] impl and fails to compile.
    #[inline]
    pub fn analysis<A2, I>(&self) -> &A2::Result
    where
        A2: ModuleAnalysis<'ctx, B>,
        R: ModuleAnalysisSelector<'ctx, B, A2, I>,
    {
        R::select(&self.results)
    }

    /// Query a function analysis for a function in this module. Deliberately
    /// dynamic (fallible): unlike module-level `Requires`, there is no static
    /// list of which functions a module pass will visit, so per-function analysis
    /// access cannot be prefetched into an infallible accessor.
    #[inline]
    pub fn function_analysis<A2>(&mut self, function: FunctionView<'m, B>) -> IrResult<&A2::Result>
    where
        A2: FunctionAnalysis<'ctx, B>,
    {
        if function.module().id() != self.module.id() {
            return Err(IrError::ForeignValueId);
        }
        self.fam.result_view::<A2>(function)
    }

    /// Read a cached module analysis without computing it.
    #[inline]
    pub fn cached_module_analysis<A2>(&self) -> Option<&A2::Result>
    where
        A2: ModuleAnalysis<'ctx, B>,
    {
        self.mam.cached_result_view::<A2, _>(self.module)
    }

    /// Finish without mutating: report everything preserved. Available at every
    /// rung ("I inspected / changed nothing"). Consumes the context.
    #[inline]
    pub fn done(self) -> ModReport {
        ModReport::from_pa(self.module, PreservedAnalyses::all())
    }
}

impl<'m, 'r, 'f, 'ctx, B, A, R> ModCx<'m, 'r, 'f, 'ctx, B, A, R>
where
    B: ModuleBrand + 'ctx,
    A: MutatingModule,
    R: ModuleAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
    'ctx: 'f,
{
    /// Transition into mutation: **consumes** the context and moves its module
    /// token into the rung's mutator. The `mam`/`fam`
    /// cache-peek borrows end here — the read-only query phase is over (today's
    /// per-function descent needs no per-function prefetch). Once called,
    /// `done()` on the context is unspellable — the only report
    /// left is the mutator's `done()`, which carries the rung's preservation
    /// floor. This is the core honesty mechanism.
    #[inline]
    pub fn mutate(self) -> <A as MutatingModule>::Mutator<'m, B> {
        A::into_mutator(CrateOnly(()), self.token)
    }
}

/// Exclusive authority for a global declaration or an editor on a live
/// variable, alias, ifunc or function. Obtain it from [`LayoutToken::globals`] while
/// constructing a module or [`ModuleEditor::globals`] in a module rewrite.
///
/// The authority keeps the exclusive loan until the builder or editor is
/// released. The underlying module reference can still supply operands.
///
/// ```
/// use llvmkit_ir::{IrResult, Module};
/// # fn example() -> IrResult<()> {
/// let mut module = Module::dynamic("example")?;
/// let mut layout = module.layout_token();
/// let ir = layout.module();
/// let id = layout.globals().add_global("answer", 0i32)?;
/// let mut global = layout.globals().edit_global(id)?;
/// global.set_initializer(ir.i32_type().const_int(42i32))?;
/// # Ok(())
/// # }
/// # example().unwrap();
/// ```
#[derive(Branded)]
#[branded(Debug)]
pub struct Globals<'edit, 'ctx, B: ModuleBrand> {
    module: ModuleRef<'ctx, B>,
    loan: PhantomData<&'edit mut ()>,
}

impl<'edit, 'ctx, B: ModuleBrand> Globals<'edit, 'ctx, B> {
    pub(super) fn module(&self) -> ModuleRef<'ctx, B> {
        self.module
    }

    /// CreateGlobalString is a declaration. A builder lent to a function
    /// pass has no such permission, even though it can emit instructions.
    pub(super) fn from_builder<F, S, R>(builder: &'edit mut IrBuilder<'_, 'ctx, B, F, S, R>) -> Self
    where
        F: IrBuilderFolder<'ctx, B>,
        S: InsertionPlace,
        R: ReturnMarker,
    {
        Self {
            module: builder.mutable_ref(),
            loan: PhantomData,
        }
    }
}

impl<'ctx, B: ModuleBrand> LayoutToken<'ctx, B> {
    /// Borrow the module's global declaration and editing authority.
    pub fn globals(&mut self) -> Globals<'_, 'ctx, B> {
        Globals {
            module: self.module().capability_ref(),
            loan: PhantomData,
        }
    }
}

impl<'ctx, B: ModuleBrand> ModuleEditor<'ctx, B> {
    /// Append a block during a module rewrite. The editor loan excludes
    /// simultaneous patches and new verified reads.
    pub fn append_basic_block<R: ReturnMarker, Name: Into<String>>(
        &mut self,
        function: FunctionId<R, B>,
        name: Name,
    ) -> IrResult<BasicBlock<'ctx, R, Unterminated, B>> {
        self.block_declarations_by_id(function)?.append(name)
    }

    /// Borrow global editing authority for this module rewrite.
    pub fn globals(&mut self) -> Globals<'_, 'ctx, B> {
        Globals {
            module: self.token.module().capability_ref(),
            loan: PhantomData,
        }
    }
}

impl<'ctx, B: ModuleBrand> PatchFunctions<'_, 'ctx, B> {
    /// Declare or edit a global between steps of a module rewrite.
    /// A live function mutator excludes this loan.
    pub fn globals(&mut self) -> Globals<'_, 'ctx, B> {
        Globals {
            module: self.token.module().capability_ref(),
            loan: PhantomData,
        }
    }
}

/// Module-level mutator. Borrow [`Self::globals`] to declare and update
/// globals, or lend a function cursor. A publication in either scope
/// invalidates the module's analyses.
pub struct ModuleEditor<'m, B: ModuleBrand> {
    token: LayoutToken<'m, B>,
    before: AnalysisRevision,
}

impl<B: ModuleBrand> core::fmt::Debug for ModuleEditor<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ModuleEditor")
            .field("module", &self.token.module().name())
            .finish()
    }
}

impl<'m, B: ModuleBrand> ModuleEditor<'m, B> {
    #[inline]
    pub(super) fn new(token: LayoutToken<'m, B>) -> Self {
        Self {
            before: token.module().as_view().analysis_revision(),
            token,
        }
    }

    /// Keep layout authority within a reborrow of the editor.
    pub(super) fn borrow_layout(&mut self) -> LayoutToken<'_, B> {
        self.token.reborrow()
    }

    pub(crate) fn start_revision(&self) -> AnalysisRevision {
        self.before
    }

    /// Read-only module view.
    #[inline]
    pub fn module(&self) -> ModuleView<'m, B> {
        self.token.module().as_view()
    }

    /// Borrow the unverified module for existing type and metadata operations.
    /// Use [`Self::globals`] to declare or edit functions and other global values.
    #[inline]
    pub fn module_mut(&self) -> &'m Module<B, Unverified> {
        self.token.module()
    }

    /// Walk every function *definition* in module order as a [`PatchBody`]
    /// mutator built from this module's mutation token. Declarations (no entry
    /// block) are skipped. This is the load-bearing module→function descent for
    /// hand-written module passes:
    ///
    /// ```ignore
    /// let m = rewrite.module_mut();          // fetched first: `&'m Module`
    /// let mut functions = rewrite.patch_functions()?;
    /// while let Some(patch) = functions.step()? {
    ///     // The shared module can still supply types for the current function.
    /// }
    /// ```
    ///
    /// [`Self::reshape_functions`] is the [`ReshapeCfg`] twin. The rung is the
    /// method name rather than a turbofished access marker, so nothing here is
    /// generic over the rung and no `MutatingFn::Mutator` GAT has to be spelled.
    ///
    /// The cursor borrows `self` `&mut`, and each [`PatchFunctions::step`]
    /// lends one mutator borrowing the cursor, so a pass holds at most one
    /// function mutator at a time. That is what makes a mutator's builder the
    /// module's one editor: two mutators alive at once could each make a
    /// builder, and one could erase the other's anchor (see
    /// [`LayoutToken`]). The cursor walks the same function
    /// *snapshot* [`ModuleView::functions`](crate::ModuleView::functions)
    /// always takes, so functions added while walking are not visited.
    /// [`PatchFunctions::globals`] lends global editing authority between steps.
    ///
    /// Use a module read phase to query per-function analyses before editing.
    #[inline]
    pub fn patch_functions(&mut self) -> IrResult<PatchFunctions<'_, 'm, B>> {
        Ok(PatchFunctions {
            functions: ModuleFunctionViews::new(self.module())?,
            token: &mut self.token,
        })
    }

    /// Walk every function *definition* in module order as a [`ReshapeCfg`]
    /// mutator — the CFG-editing twin of [`Self::patch_functions`], with the
    /// same one-at-a-time lending, snapshot and skip-declarations semantics.
    ///
    /// A function's CFG change log is local to this cursor. After the first
    /// publication this module pass discards the module's analysis results,
    /// including the cached function analyses.
    #[inline]
    pub fn reshape_functions(&mut self) -> IrResult<ReshapeFunctions<'_, 'm, B>> {
        Ok(ReshapeFunctions {
            functions: ModuleFunctionViews::new(self.module())?,
            token: &mut self.token,
        })
    }

    /// A loan without a publication preserves the input analyses.
    #[inline]
    pub fn done(self) -> ModReport {
        let module = self.module();
        let preserved = if module.matches_analysis_revision(self.before) {
            PreservedAnalyses::all()
        } else {
            <RewriteModule as ModAccess>::preserved_floor()
        };
        ModReport::from_pa(module, preserved)
    }
}

/// Cursor over per-function [`FnPatch`] mutators, one per function
/// *definition* in module order. Returned by [`ModuleEditor::patch_functions`].
///
/// A lending cursor, not an `Iterator`: [`step`](Self::step) lends one
/// mutator borrowing the cursor, and the cursor borrows the [`ModuleEditor`]
/// `&mut`, so at most one function mutator of a module pass is alive at a
/// time. Two at once could each hand out a builder (`builder_at`), and one
/// mutator's edit could then invalidate the other's builder, which the
/// [`LayoutToken`] design rules out.
///
/// Dropping a lent mutator without calling its `done()` discards that
/// function's report. Sound by construction: [`ModuleEditor::done`]'s floor is
/// `none()`, so the module report already claims nothing.
#[derive(Branded)]
#[branded(Debug)]
pub struct PatchFunctions<'a, 'm, B: ModuleBrand> {
    token: &'a mut LayoutToken<'m, B>,
    functions: ModuleFunctionViews<'m, B>,
}

impl<B: ModuleBrand> PatchFunctions<'_, '_, B> {
    /// The next function definition's mutator, or `None` once every one has
    /// been lent. Refuses an interrupted owner before lending an editor.
    /// The mutator borrows this cursor, so it is gone before the
    /// next one is lent. Named `step`, like the other cursors
    /// ([`BlockCursor::step`](crate::iter::BlockCursor::step)), because it is
    /// not `Iterator::next`. The `'r` (prefetched-results) slot is the same
    /// borrow: the `Requires` list is `()`, so it carries nothing.
    #[inline]
    pub fn step(&mut self) -> IrResult<Option<FnPatch<'_, '_, '_, B, ()>>> {
        self.token.module().core_ref().require_coherent()?;
        let Some(function) = self
            .functions
            .find(|f| f.as_function().stored_entry_block().is_some())
        else {
            return Ok(None);
        };
        Ok(Some(FnPatch::new(self.token.reborrow(), function, ())))
    }
}

/// Cursor over per-function [`FnReshape`] mutators, one per function
/// *definition* in module order. Returned by
/// [`ModuleEditor::reshape_functions`]; the CFG-editing twin of
/// [`PatchFunctions`], lending one mutator at a time for the same reason.
#[derive(Branded)]
#[branded(Debug)]
pub struct ReshapeFunctions<'a, 'm, B: ModuleBrand> {
    token: &'a mut LayoutToken<'m, B>,
    functions: ModuleFunctionViews<'m, B>,
}

impl<B: ModuleBrand> ReshapeFunctions<'_, '_, B> {
    /// The next function definition's mutator, or `None` once every one has
    /// been lent; see [`PatchFunctions::step`].
    #[inline]
    pub fn step(&mut self) -> IrResult<Option<FnReshape<'_, '_, '_, B, ()>>> {
        self.token.module().core_ref().require_coherent()?;
        let Some(function) = self
            .functions
            .find(|f| f.as_function().stored_entry_block().is_some())
        else {
            return Ok(None);
        };
        Ok(Some(FnReshape::new(self.token.reborrow(), function, ())))
    }
}

impl MutatingModule for RewriteModule {
    type Mutator<'m, B: ModuleBrand> = ModuleEditor<'m, B>;

    #[inline]
    fn into_mutator<'m, B: ModuleBrand>(
        _: CrateOnly,
        token: Self::Token<'m, B>,
    ) -> Self::Mutator<'m, B> {
        ModuleEditor::new(token)
    }
}

#[cfg(test)]
mod tests {
    use super::{FnCx, FunctionView, ModCx};
    use crate::CrateOnly;
    use crate::dominators::DominatorTreeAnalysis;
    use crate::instruction::InstructionView;
    use crate::pass_access::{Inspect, PatchBody, ReshapeCfg, RewriteModule};
    use crate::pass_manager::analysis_manager::{
        CfgAnalyses, FunctionAnalysisList, FunctionAnalysisManager, ModuleAnalysisManager,
    };
    use crate::value::ValueSlotAccess;
    use crate::{Dyn, IntValue, IrBuilder, IrError, Linkage, ModuleView, NoFolder};

    /// The `Requires` list shared by these tests: a single CFG-shaped analysis
    /// so both the infallible accessor and the preservation floors have a
    /// concrete member to check against.
    type Reqs = (DominatorTreeAnalysis,);

    /// Read-only [`FnCx`] over an [`Inspect`] rung reads its prefetched analysis
    /// and reports everything preserved. (Inspect has no `.mutate()`; that its
    /// absence fails to compile is the compile-fail lock — here we exercise the
    /// read + `done()` path.) llvmkit-specific capability-context lock (no
    /// upstream analog: LLVM pass contexts are untyped `Function&` + `FAM&`).
    #[test]
    fn inspect_cx_reads_analysis_and_reports_all() -> Result<(), IrError> {
        let mut owned = crate::module_new!("inspect-cx")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        b.ret(i32_ty.const_int(1_u32))?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        let cx: FnCx<'_, '_, '_, _, Inspect, Reqs> = FnCx::new((), function, results);

        // The prefetched analysis is reachable through the infallible
        // accessor, and the entry block is reachable from itself.
        let dt = cx.analysis::<DominatorTreeAnalysis, _>();
        let entry_view = function
            .entry_block()?
            .expect("definition has an entry block");
        assert!(dt.is_reachable_from_entry(entry_view));

        // An inspect context can only report "all preserved".
        let report = cx.done();
        assert!(report.into_parts().0.are_all_preserved());
        Ok(())
    }

    /// `FnCx::mutate` on a [`PatchBody`] rung yields an [`super::FnPatch`] that
    /// erases an instruction; its `done()` reports the CFG-preserved floor (the
    /// CFG set survives, an arbitrary analysis does not) — mirroring the
    /// `preserved_floor_values` checker idiom. llvmkit-specific
    /// capability-context lock (no upstream analog: LLVM pass contexts are
    /// untyped `Function&` + `FAM&`).
    #[test]
    fn patchbody_mutate_erase_reports_cfg_floor() -> Result<(), IrError> {
        let mut owned = crate::module_new!("patch-cx")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        // `%dead` has no uses — a non-terminator we can erase.
        let dead = b.int_add(x, 1_i32, "dead")?;
        b.ret(x)?;

        let function = FunctionView::from(m.resolve(f)?);
        let dead_view = InstructionView::try_from(m.resolve(dead)?.as_erased())?;

        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        // Before mutation: entry holds `%dead` and `ret`.
        assert_eq!(
            function
                .entry_block()?
                .expect("definition has an entry block")
                .instruction_count()?,
            2
        );

        let cx: FnCx<'_, '_, '_, _, PatchBody, Reqs> = FnCx::new(key, function, results);
        let mut patch = cx.mutate();
        patch.erase(
            &dead_view
                .as_non_terminator()
                .expect("dead add is a non-terminator"),
        )?;

        // After mutation: only `ret` remains.
        assert_eq!(
            function
                .entry_block()?
                .expect("definition has an entry block")
                .instruction_count()?,
            1
        );

        let report = patch.done();
        let pa = report.into_parts().0;
        let checker = pa.checker::<DominatorTreeAnalysis>();
        // CFG analyses survive an in-block edit; an arbitrary analysis does not.
        assert!(checker.preserved_set::<CfgAnalyses>());
        assert!(!checker.preserved());
        Ok(())
    }

    /// Type and constant construction is preservation-**neutral**, so it stays
    /// available at the body-patching rung through the read-only
    /// [`super::FnPatch::module`] view: interning a type touches the context's
    /// type table, never a function or a global, so it can invalidate nothing.
    /// The revision agrees — a run that only names a type and mints
    /// a constant still reports everything preserved. The module's
    /// *declaration* surface is what this rung cannot reach (pinned by the
    /// `function_rung_cannot_declare_globals` trybuild fixture).
    /// llvmkit-specific capability-context lock (no upstream analog).
    #[test]
    fn patchbody_reaches_types_through_module_view() -> Result<(), IrError> {
        let mut owned = crate::module_new!("patch-types")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        b.ret(i32_ty.const_int(0_u32))?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        let cx: FnCx<'_, '_, '_, _, PatchBody, Reqs> = FnCx::new(key, function, results);
        let patch = cx.mutate();

        // The read-only view carries the type constructors, and the type it
        // hands back is the very same interned type the module named — at
        // the view's read-only capability, so the module's is lowered to
        // compare.
        let ty = patch.module().i32_type();
        assert_eq!(ty.as_type(), i32_ty.as_type().read_only());
        // A constant mints against it with no module mutation at all.
        let seven = ty.const_int(7_u32);
        assert_eq!(seven.value_zext_u128(), Some(7));

        // Nothing structural happened: no global appeared, and the
        // observed key never changed — so the honest report is
        // still "everything preserved", not the rung floor.
        assert_eq!(m.globals()?.len(), 0);
        assert!(!patch.is_dirty());
        assert!(patch.done().into_parts().0.are_all_preserved());
        Ok(())
    }

    /// llvmkit-specific publication check for llvm/include/llvm/IR/IRBuilder.h,
    /// IRBuilderBase::restoreIP. Lending an unused builder leaves preservation
    /// intact. A subsequent insertion through the same saved position changes it.
    #[test]
    fn patchbody_builder_at_witnesses_dirty() -> Result<(), IrError> {
        let mut owned = crate::module_new!("patch-builder-dirty")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        // A second, deliberately-open block so an end-of-block insert point
        // restores successfully (the terminated-block guard rejects only an
        // end-of-block ip whose block has since grown a terminator).
        let scratch = m.resolve(f)?.append_basic_block(&mut key, "scratch")?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(entry)?
            .ret(x)?;
        let ip = IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(scratch)?
            .save_insert_point();

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        let cx: FnCx<'_, '_, '_, _, PatchBody, Reqs> = FnCx::new(key.reborrow(), function, results);
        let mut patch = cx.mutate();

        assert!(!patch.is_dirty());
        let ip = patch.builder_at(ip)?.save_insert_point();
        assert!(!patch.is_dirty());
        assert!(patch.done().into_parts().0.are_all_preserved());

        let cx: FnCx<'_, '_, '_, _, PatchBody, Reqs> = FnCx::new(key, function, results);
        let mut patch = cx.mutate();
        patch.builder_at(ip)?.alloca(i32_ty, "slot")?;
        assert!(patch.is_dirty());
        assert!(!patch.done().into_parts().0.are_all_preserved());
        Ok(())
    }

    /// Mirrors constructing `IRBuilder<> B(I)` inside a pass. An emitted
    /// alloca through [`super::FnPatch::builder_before`] changes the key.
    #[test]
    fn patchbody_builder_before_builds_in_front_and_witnesses_dirty() -> Result<(), IrError> {
        let mut owned = crate::module_new!("patch-builder-before")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(entry)?
            .ret(x)?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        let cx: FnCx<'_, '_, '_, _, PatchBody, Reqs> = FnCx::new(key, function, results);
        let mut patch = cx.mutate();
        let terminator = patch
            .function()
            .entry_block()?
            .expect("definition has entry")
            .placed_instructions()?
            .last()
            .expect("the entry block ends in its terminator");

        assert!(!patch.is_dirty());
        patch.builder_before(terminator)?.alloca(i32_ty, "slot")?;
        assert!(patch.is_dirty());
        assert!(!patch.done().into_parts().0.are_all_preserved());
        let printed = format!("{owned}");
        assert!(
            printed.contains("entry:\n  %slot = alloca i32, align 4\n  ret i32 %0"),
            "{printed}"
        );
        Ok(())
    }

    /// A terminator cannot be narrowed to a [`NonTerminator`], which is the
    /// only thing [`super::FnPatch::erase`] accepts — so a terminator-erase is
    /// unrepresentable (a compile error, pinned by the `patchbody_cannot_erase_terminator`
    /// trybuild fixture) rather than a runtime rejection. This is what keeps the
    /// CFG-preserved floor sound. llvmkit-specific capability-context lock.
    #[test]
    fn terminator_does_not_narrow_to_non_terminator() -> Result<(), IrError> {
        let mut owned = crate::module_new!("patch-term")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        b.ret(x)?;

        let function = FunctionView::from(m.resolve(f)?);
        let terminator = function
            .entry_block()?
            .expect("definition has an entry block")
            .as_basic_block()
            .terminator()?
            .expect("block is terminated by the ret");

        // The `ret` refuses to narrow, so it can never reach `erase`.
        assert!(terminator.as_non_terminator().is_none());
        Ok(())
    }

    /// The inspection phase resolves the prefetched analysis before mutation.
    /// llvmkit-specific capability-context lock (no upstream analog).
    #[test]
    fn patchbody_analysis_available_before_mutation() -> Result<(), IrError> {
        let mut owned = crate::module_new!("patch-analysis")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        b.ret(x)?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        let cx: FnCx<'_, '_, '_, _, PatchBody, Reqs> = FnCx::new(key, function, results);
        let dt = cx.analysis::<DominatorTreeAnalysis, _>();
        let entry_view = function
            .entry_block()?
            .expect("definition has an entry block");
        assert!(dt.is_reachable_from_entry(entry_view));
        let (preserved, edits) = cx.mutate().done().into_parts();
        assert!(preserved.are_all_preserved());
        assert!(edits.is_empty());
        Ok(())
    }

    /// `body_instructions()` yields every non-terminator once in program order,
    /// never the terminator, and erasing the yielded instruction mid-iteration
    /// does not disturb the walk (early-increment). llvmkit-specific pass-authoring
    /// primitive (no upstream analog: LLVM's make_early_inc_range is untyped).
    #[test]
    fn body_instructions_early_inc_erase_of_yielded() -> Result<(), IrError> {
        let mut owned = crate::module_new!("body-cursor")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        let _d1 = b.int_add(x, 1_i32, "d1")?;
        let _d2 = b.int_add(x, 2_i32, "d2")?;
        b.ret(x)?;

        let function = FunctionView::from(m.resolve(f)?);
        let cx: FnCx<'_, '_, '_, _, PatchBody, ()> = FnCx::new(key, function, ());
        let mut patch = cx.mutate();

        // Two non-terminators visited; the ret is never yielded. Erase each as
        // it is yielded — early-inc means the walk is unperturbed.
        let mut count = 0;
        let names: Vec<_> = patch
            .body_instructions()?
            .map(|nt| {
                count += 1;
                let name = nt.as_view().name();
                patch.erase(&nt)?; // erase the yielded instruction
                Ok::<_, IrError>(name)
            })
            .collect::<Result<_, _>>()?;
        assert_eq!(count, 2);
        assert_eq!(names.len(), 2);
        // Both dead adds gone; only ret remains.
        assert_eq!(
            function.entry_block()?.expect("def").instruction_count()?,
            1
        );
        let _ = patch.done();
        Ok(())
    }

    /// llvmkit-specific. InstSimplifyPass.cpp seeds an instruction worklist
    /// from a coherent function. An owned snapshot records later blocks
    /// before the editor can change them. An interrupted writer cannot
    /// provide a fresh body read or consume a queued instruction.
    #[test]
    fn body_snapshot_and_worklist_require_coherence_at_capture() -> Result<(), IrError> {
        let mut owned = crate::Module::dynamic("body-read")?;
        let mut key = owned.layout_token();
        let ir = key.module();
        let function = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
        let function = ir.resolve(function)?;
        let (input,) = function.params();
        let entry = function.append_basic_block(&mut key, "entry")?;
        let tail = function.append_basic_block(&mut key, "tail")?;
        let builder = IrBuilder::at_end(&mut key, entry)?;
        let original = builder.int_add(input, 1_i32, "original")?;
        builder.br(tail.id())?;
        let (_, ret) = IrBuilder::at_end(&mut key, tail)?.ret(original)?;
        let original = ir.resolve(original)?.as_erased().id();
        let function = FunctionView::from(function.as_function());
        let cx: FnCx<'_, '_, '_, _, PatchBody, ()> = FnCx::new(key, function, ());
        let mut patch = cx.mutate();

        let mut before_insertion = patch.body_instructions()?;
        assert_eq!(
            before_insertion
                .next()
                .expect("entry instruction")
                .to_erased()
                .id(),
            original
        );
        let inserted = patch
            .builder_before(ret.as_view().placed().expect("linked return"))?
            .int_add(input, 2_i32, "inserted")?;
        let inserted = ir.resolve(inserted)?.as_erased().id();
        assert!(before_insertion.next().is_none());

        let history = patch.body_instructions()?;
        let mut scope = patch.worklist()?;
        assert_eq!(
            scope.step()?.expect("tail instruction").to_erased().id(),
            inserted
        );
        {
            let _unfinished = ir.core_ref().begin_semantic_edit()?;
        }
        assert!(matches!(scope.step(), Err(IrError::MutationInterrupted)));
        drop(scope);
        assert!(matches!(
            patch.body_instructions(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            patch.worklist(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(
            history
                .map(|inst| inst.to_erased().id())
                .eq([original, inserted])
        );
        Ok(())
    }

    /// An [`super::FnReshape`] (`ReshapeCfg` rung) `done()` reports nothing
    /// preserved — not even the CFG set — *once it has actually mutated* (the
    /// revision changes). llvmkit-specific capability-context lock (no upstream
    /// analog).
    #[test]
    fn reshape_cfg_floor_is_none() -> Result<(), IrError> {
        let mut owned = crate::module_new!("reshape-cx")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
        let dead =
            b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "dead")?;
        b.ret(i32_ty.const_int(0_u32))?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        let cx: FnCx<'_, '_, '_, _, ReshapeCfg, Reqs> = FnCx::new(key, function, results);
        let mut reshape = cx.mutate();
        // Erase the dead instruction so the revision changes; only then
        // does `done()` report the ReshapeCfg floor.
        let dead_view = InstructionView::try_from(m.resolve(dead)?.as_erased())?;
        reshape.erase(
            &dead_view
                .as_non_terminator()
                .expect("dead add is a non-terminator"),
        )?;
        let report = reshape.done();
        let pa = report.into_parts().0;
        let checker = pa.checker::<DominatorTreeAnalysis>();
        assert!(!checker.preserved());
        assert!(!checker.preserved_set::<CfgAnalyses>());
        Ok(())
    }

    /// A witnessed no-op `ReshapeCfg` run — `mutate()` then `done()` with no
    /// edit — reports everything preserved (the key stayed unchanged), so the
    /// mutating rung's floor is *not* forced on a run that changed nothing.
    #[test]
    fn reshape_cfg_noop_preserves_everything() -> Result<(), IrError> {
        let mut owned = crate::module_new!("reshape-noop")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        b.ret(i32_ty.const_int(0_u32))?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        let cx: FnCx<'_, '_, '_, _, ReshapeCfg, Reqs> = FnCx::new(key, function, results);
        let report = cx.mutate().done();
        let pa = report.into_parts().0;
        assert!(pa.checker::<DominatorTreeAnalysis>().preserved());
        assert!(
            pa.checker::<DominatorTreeAnalysis>()
                .preserved_set::<CfgAnalyses>()
        );
        Ok(())
    }

    /// `split_block` records its own CFG-edge decomposition as witnessed
    /// [`CfgUpdate`](crate::CfgUpdate)s: the split moves the block's terminator
    /// — and thus every out-edge — into the fresh block, so each `block → succ`
    /// edge is logged as a delete paired with a `new_block → succ` insert, and
    /// the branch the split inserts adds the `block → new_block` edge.
    /// llvmkit-specific witnessed-preservation plumbing (no upstream analog:
    /// LLVM's `DomTreeUpdater` is hand-fed its updates).
    #[test]
    fn split_block_records_edge_decomposition() -> Result<(), IrError> {
        use crate::CfgUpdate;
        let mut owned = crate::module_new!("reshape-cfgupdate")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let next = m.resolve(f)?.append_basic_block(&mut key, "next")?;
        // Ids captured up front — the block handles are consumed by the
        // builders below.
        let entry_id = entry.id().as_dyn();
        let next_id = next.id().as_dyn();

        // entry: %x = add 1, 2 ; br label %next
        let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
        let _x =
            b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "x")?;
        b.br(next.id())?;
        // next: ret 0
        let b2 = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(next)?;
        b2.ret(i32_ty.const_int(0_u32))?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;

        let cx: FnCx<'_, '_, '_, _, ReshapeCfg, Reqs> = FnCx::new(key, function, results);
        let mut reshape = cx.mutate();

        // Nothing recorded before any structural edit.
        assert!(reshape.pending_cfg_updates().next().is_none());

        // Split the entry at its terminator: `br next` (with its out-edge)
        // moves into the fresh block, and entry gains a branch to it.
        let entry_view = function
            .entry_block()?
            .expect("definition has an entry block");
        let terminator = entry_view
            .as_basic_block()
            .terminator()?
            .expect("entry is terminated by the br");
        let new_id = reshape.split_block(entry_view.id(), &terminator, "entry.split")?;

        // Exactly the rewiring: entry loses `→ next`, the new block gains it,
        // and entry gains `→ new block`.
        assert_eq!(
            reshape.pending_cfg_updates().collect::<Vec<_>>(),
            vec![
                CfgUpdate::delete(entry_id, next_id),
                CfgUpdate::insert(new_id, next_id),
                CfgUpdate::insert(entry_id, new_id),
            ],
        );
        Ok(())
    }

    /// [`super::FnReshape::analysis_repaired`] returns a CFG analysis rebuilt
    /// from the *current* (post-edit) CFG, not the stale cached one. Splitting
    /// the entry at its terminator moves the `entry → next` edge into
    /// `entry.split` and gives `entry` a branch to it, so `entry.split` now
    /// dominates `next` — a block the pre-edit cached tree has never seen, and
    /// the repaired tree correctly places. llvmkit-specific
    /// witnessed-preservation plumbing (no upstream analog).
    #[test]
    fn analysis_repaired_reflects_the_edit() -> Result<(), IrError> {
        let mut owned = crate::module_new!("reshape-repaired")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let next = m.resolve(f)?.append_basic_block(&mut key, "next")?;
        let next_label = next.id();

        // entry: %x = add 1, 2 ; br label %next    next: ret 0
        let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
        let _x =
            b.int_add::<i32, _, _, _>(i32_ty.const_int(1_u32), i32_ty.const_int(2_u32), "x")?;
        b.br(next.id())?;
        let b2 = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(next)?;
        b2.ret(i32_ty.const_int(0_u32))?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;

        // Pre-edit cached tree: `next` is reachable (entry → next).
        assert!(
            fam.cached_result_view::<DominatorTreeAnalysis>(function)
                .expect("dom tree was prefetched")
                .is_reachable_from_entry(next_label)
        );

        let results = Reqs::collect(CrateOnly(()), &fam, function)?;
        let cx: FnCx<'_, '_, '_, _, ReshapeCfg, Reqs> = FnCx::new(key, function, results);
        let mut reshape = cx.mutate();

        // This hand-built editor has never been through pass admission.
        // Repair must establish the initial witness even with an empty log.
        assert!(!function.module().verified_for_pass());
        let initial = reshape.analysis_repaired::<DominatorTreeAnalysis, _>()?;
        assert!(initial.is_reachable_from_entry(next_label));
        assert!(function.module().verified_for_pass());

        let entry_view = function
            .entry_block()?
            .expect("definition has an entry block");
        let terminator = entry_view
            .as_basic_block()
            .terminator()?
            .expect("entry is terminated by the br");
        let new_block = reshape.split_block(entry_view.id(), &terminator, "entry.split")?;

        // The repaired tree recomputed from the current CFG, in which
        // `entry.split` dominates `next` — proving it is not the stale cache,
        // which has never seen `entry.split`.
        let dt = reshape.analysis_repaired::<DominatorTreeAnalysis, _>()?;
        assert!(dt.dominates_block(new_block, next_label));

        // A later interrupted publication blocks repair even when the pass
        // still holds its original prefetched analysis.
        let _pending = m.core_ref().begin_semantic_edit()?;
        assert!(matches!(
            reshape.analysis_repaired::<DominatorTreeAnalysis, _>(),
            Err(IrError::MutationInterrupted)
        ));
        Ok(())
    }

    /// llvmkit-specific verification boundary for the repair offered during
    /// llvm/include/llvm/IR/PassManagerImpl.h, AnalysisManager::invalidate.
    /// Verifier::visitBasicBlock must run before a cached tree sees this CFG.
    #[test]
    fn cfg_repair_refuses_a_malformed_body() -> Result<(), IrError> {
        let mut owned = crate::module_new!("malformed-cfg")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let ty = m.function_type_no_parameters(m.i32_type())?;
        let f = key.globals().add_function_dyn("f", ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        IrBuilder::new_for::<Dyn>(&mut key)
            .position_at_end(entry)?
            .ret(m.i32_type().const_zero())?;
        let function = FunctionView::from(m.resolve(f)?);
        let mut fam = FunctionAnalysisManager::new();
        function.module().verify_for_pass()?;
        let before = function.module().analysis_revision();
        Reqs::prefetch(CrateOnly(()), &mut fam, function)?;
        let results = Reqs::collect(CrateOnly(()), &fam, function)?;
        let cx: FnCx<'_, '_, '_, _, ReshapeCfg, Reqs> =
            FnCx::new(key.reborrow(), function, results);
        let mut reshape = cx.mutate();
        let entry = function.entry_block()?.unwrap();
        let ret = entry.instructions()?.next().unwrap();
        reshape.split_block(entry.id(), &ret, "split")?;
        let (mut preservation, changes) = reshape.done().into_parts();
        assert!(!changes.is_empty());

        // Simulate an incomplete CFG at repair time after a completed edit.
        m.resolve(f)?.append_basic_block(&mut key, "unfinished")?;
        assert!(matches!(
            fam.flush_cfg_updates(function, before, &changes, &mut preservation),
            Err(IrError::VerifierFailure { .. })
        ));
        assert!(!preservation.checker::<DominatorTreeAnalysis>().preserved());
        Ok(())
    }

    /// Read-only [`ModCx`] over an [`Inspect`] rung reads a per-function analysis
    /// (empty module `Requires`, so the fallible per-function accessor is the
    /// path, mirroring `pass_manager::tests::LogModulePass`) and reports
    /// everything preserved. Inspect has no `.mutate()`. llvmkit-specific
    /// capability-context lock (no upstream analog: LLVM module-pass contexts are
    /// untyped `Module&` + `MAM&`).
    #[test]
    fn inspect_modcx_reads_analysis_and_reports_all() -> Result<(), IrError> {
        let mut owned = crate::module_new!("inspect-modcx")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        b.ret(i32_ty.const_int(1_u32))?;

        let module = m.as_view();
        let function = FunctionView::from(m.resolve(f)?);

        let mam = ModuleAnalysisManager::new();
        let mut fam = FunctionAnalysisManager::new();
        // `function_analysis` is deliberately fallible, so — like every other
        // caller of this accessor — the analysis must be registered first.
        fam.register_pass(DominatorTreeAnalysis);

        let mut cx: ModCx<'_, '_, '_, '_, _, Inspect, ()> =
            ModCx::new(module, (), (), &mam, &mut fam);

        // The per-function analysis is reachable through the fallible
        // accessor, and the entry block is reachable from itself.
        let dt = cx.function_analysis::<DominatorTreeAnalysis>(function)?;
        let entry_view = function
            .entry_block()?
            .expect("definition has an entry block");
        assert!(dt.is_reachable_from_entry(entry_view));

        // An inspect module context can only report "all preserved".
        let report = cx.done();
        assert!(
            report
                .into_pa(module, module.analysis_revision())
                .are_all_preserved()
        );
        Ok(())
    }

    /// llvmkit-specific. ModuleToFunctionPassAdaptor::run gives each
    /// function pass a turn. Its body and CFG editors must take a layout
    /// loan, even when a shared reference to the same module is in scope.
    #[test]
    fn function_editors_require_the_layout_loan() -> Result<(), IrError> {
        let mut owned = crate::module_new!("function-editors")?;
        let mut key = owned.layout_token();
        let module = key.module();
        let id = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let entry = module.resolve(id)?.append_basic_block(&mut key, "entry")?;
        IrBuilder::at_end(&mut key, entry)?.ret_void()?;
        module.as_view().verify_for_pass()?;
        let function = FunctionView::from(module.resolve(id.as_function())?);
        let patch: <PatchBody as crate::FnAccess>::Token<'_, _> = key.reborrow();
        let body = super::FnPatch::<_, ()>::new(patch, function, ());
        assert!(body.done().into_parts().0.are_all_preserved());
        let reshape: <ReshapeCfg as crate::FnAccess>::Token<'_, _> = key;
        let cfg = super::FnReshape::<_, ()>::new(reshape, function, ());
        assert!(cfg.done().into_parts().0.are_all_preserved());
        owned.verify()?;
        Ok(())
    }

    /// llvmkit-specific. PassManager::run lends the module to one pass
    /// at a time. The rewrite token and the constructor must both require
    /// layout authority, even for a caller inside this crate.
    #[test]
    fn module_editor_consumes_layout_authority() -> Result<(), IrError> {
        fn issue<B: crate::ModuleBrand>(
            layout: crate::LayoutToken<'_, B>,
        ) -> super::ModuleEditor<'_, B> {
            let token: <RewriteModule as crate::ModAccess>::Token<'_, B> = layout;
            super::ModuleEditor::new(token)
        }

        let mut owned = crate::module_new!("module-editor")?
            .verify()?
            .into_pass_token();
        let layout = owned.layout_token();
        let module = layout.module();
        let mut editor = issue(layout);
        let before = editor.start_revision();
        editor.globals().add_global("marker", 1_i32)?;
        assert!(!module.as_view().matches_analysis_revision(before));
        assert_eq!(module.globals()?.len(), 1);
        editor.done();
        owned.verify()?;
        Ok(())
    }

    /// A [`RewriteModule`] [`ModCx`] transitions through `mutate()` into a
    /// [`super::ModuleEditor`], adds a global straight through the raw module token
    /// (no sugar), and its `done()` reports the `none()` floor — nothing
    /// preserved, not even the CFG set. llvmkit-specific capability-context lock
    /// (no upstream analog).
    #[test]
    fn rewrite_module_mutate_reports_none_floor() -> Result<(), IrError> {
        let mut owned = crate::module_new!("rewrite-modcx")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        b.ret(i32_ty.const_int(0_u32))?;

        let module = m.as_view();
        let mam = ModuleAnalysisManager::new();
        let mut fam = FunctionAnalysisManager::new();

        // No globals yet.
        assert_eq!(module.globals()?.len(), 0);
        let before = module.analysis_revision();

        let cx: ModCx<'_, '_, '_, '_, _, RewriteModule, ()> =
            ModCx::new(module, key, (), &mam, &mut fam);
        let mut r = cx.mutate();
        r.globals().add_global("g", i32_ty.const_zero())?;

        // The mutation is visible on the module.
        assert_eq!(module.globals()?.len(), 1);

        let rep = r.done();
        let pa = rep.into_pa(module, before);
        let checker = pa.checker::<DominatorTreeAnalysis>();
        // A module rewrite preserves nothing — the heaviest rung's floor.
        assert!(!checker.preserved());
        assert!(!checker.preserved_set::<CfgAnalyses>());
        Ok(())
    }

    /// [`super::ModuleEditor::patch_functions`] yields every function *definition*
    /// in module order (skipping the declaration) as a [`super::FnPatch`] that
    /// erases the function's dead instruction. Also locks that the iterator does
    /// not borrow the mutator: `module_mut` is called *inside* the loop.
    /// llvmkit-specific capability-context lock (no upstream analog).
    #[test]
    fn patch_functions_visits_defs_and_can_patch() -> Result<(), IrError> {
        let mut owned = crate::module_new!("foreach-modcx")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;

        // Definition `f1` with a dead `add` we can erase.
        let f1 = key
            .globals()
            .add_function_dyn("f1", fn_ty, Linkage::External)?;
        let e1 = m.resolve(f1)?.append_basic_block(&mut key, "entry")?;
        let b1 = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(e1)?;
        let x1: IntValue<'_, i32, _> = m.resolve(f1)?.param(0)?.try_into()?;
        let dead1 = b1.int_add(x1, 1_i32, "dead")?;
        b1.ret(x1)?;

        // Definition `f2`, likewise.
        let f2 = key
            .globals()
            .add_function_dyn("f2", fn_ty, Linkage::External)?;
        let e2 = m.resolve(f2)?.append_basic_block(&mut key, "entry")?;
        let b2 = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(e2)?;
        let x2: IntValue<'_, i32, _> = m.resolve(f2)?.param(0)?.try_into()?;
        let dead2 = b2.int_add(x2, 1_i32, "dead")?;
        b2.ret(x2)?;

        // A declaration (no body) — must be skipped.
        let decl = key
            .globals()
            .add_function_dyn("ext", fn_ty, Linkage::External)?;

        let fv1 = FunctionView::from(m.resolve(f1)?);
        let fv2 = FunctionView::from(m.resolve(f2)?);
        let decl_view = FunctionView::from(m.resolve(decl)?);
        let dead1_view = InstructionView::try_from(m.resolve(dead1)?.as_erased())?;
        let dead2_view = InstructionView::try_from(m.resolve(dead2)?.as_erased())?;

        // Each def starts with `dead` + `ret`.
        assert_eq!(fv1.entry_block()?.expect("def").instruction_count()?, 2);
        assert_eq!(fv2.entry_block()?.expect("def").instruction_count()?, 2);

        let module = m.as_view();
        let mam = ModuleAnalysisManager::new();
        let mut fam = FunctionAnalysisManager::new();

        let dead_by_fn = [(fv1, dead1_view), (fv2, dead2_view)];

        let cx: ModCx<'_, '_, '_, '_, _, RewriteModule, ()> =
            ModCx::new(module, key, (), &mam, &mut fam);
        let mut r = cx.mutate();

        // The cursor lends one mutator at a time, so its views do not outlive
        // the step; the walk records storable ids instead.
        let id_of = |view: FunctionView<'_, _>| view.as_function().id();
        let mut visited = Vec::new();
        let mut functions = r.patch_functions()?;
        let mut i = 0_usize;
        while let Some(mut p) = functions.step()? {
            let fv = p.function();
            visited.push(id_of(fv));
            for (f, dead) in &dead_by_fn {
                if id_of(*f) == id_of(fv) {
                    p.erase(&dead.as_non_terminator().expect("dead is a non-terminator"))?;
                }
            }
            functions
                .globals()
                .add_global(format!("seen.{i}"), i32_ty.const_zero())?;
            i += 1;
        }

        // Both definitions were visited; the declaration was skipped.
        assert_eq!(visited.len(), 2);
        // One global per visited definition, declared from inside the loop.
        assert_eq!(module.globals()?.count(), 2);
        assert!(visited.contains(&id_of(fv1)));
        assert!(visited.contains(&id_of(fv2)));
        assert!(!visited.contains(&id_of(decl_view)));

        // Each visited def now holds only `ret` — the dead `add` is gone.
        assert_eq!(fv1.entry_block()?.expect("def").instruction_count()?, 1);
        assert_eq!(fv2.entry_block()?.expect("def").instruction_count()?, 1);
        Ok(())
    }

    /// A straight-line chain `a -> b -> c` of dead instructions (each only used
    /// by the next) drains to the transitive-dead fixpoint in ONE seed+drain,
    /// with no restart scan: the pre-seeded LIFO visits uses before defs, so
    /// erasing each dead instruction as it surfaces clears the whole chain in a
    /// single pass. (The operand-push cascade is exercised directly by
    /// `erase_pushes_operands_onto_active_worklist`; here the point is the
    /// fixpoint-in-one-drain, not the re-push.) llvmkit-specific pass-authoring
    /// primitive (no upstream analog).
    #[test]
    fn worklist_operand_cascade_reaches_fixpoint() -> Result<(), IrError> {
        let mut owned = crate::module_new!("wl-cascade")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        // a = x+1 (used by b), b = a+1 (used by c), c = b+1 (unused/dead).
        let a = b.int_add(x, 1_i32, "a")?;
        let bb = b.int_add(a, 1_i32, "b")?;
        let _c = b.int_add(bb, 1_i32, "c")?;
        b.ret(x)?;

        let function = FunctionView::from(m.resolve(f)?);
        let cx: FnCx<'_, '_, '_, _, PatchBody, ()> = FnCx::new(key, function, ());
        let mut patch = cx.mutate();

        // Seed + drain once: only `c` is dead initially, but erasing it makes
        // `b` dead, then `a`. One drain removes all three.
        let mut scope = patch.worklist()?;
        while let Some(inst) = scope.step()? {
            if crate::transforms::utils::local::is_trivially_dead(&inst.as_view()) {
                scope.erase(&inst)?;
            }
        }
        drop(scope);
        // Only the ret survives.
        assert_eq!(
            function.entry_block()?.expect("def").instruction_count()?,
            1
        );
        let _ = patch.done();
        Ok(())
    }

    /// `erase` on an active worklist re-pushes the erased instruction's
    /// operand-defining instructions — the cascade's engine. Directly
    /// discriminating: with the seed already fully drained, the erased `%b`'s
    /// instruction operand `%a` resurfaces ONLY because `erase` re-pushed it (a
    /// non-instruction operand — the constant `1` — is skipped by the
    /// panic-safe pop). Deleting the push loop in `erase` makes the final
    /// `scope.step()` return `None` and this test fail. llvmkit-specific
    /// pass-authoring primitive (no upstream analog).
    #[test]
    fn erase_pushes_operands_onto_active_worklist() -> Result<(), IrError> {
        let mut owned = crate::module_new!("wl-erase-push")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        // a = x+1 ; b = a+1 (so b's operand `a` IS an instruction) ; ret x.
        let a = b.int_add(x, 1_i32, "a")?;
        let bb = b.int_add(a, 1_i32, "b")?;
        b.ret(x)?;
        let a_id = m.resolve(a)?.slot_trusting_same_module();
        let b_id = m.resolve(bb)?.slot_trusting_same_module();

        let function = FunctionView::from(m.resolve(f)?);
        let cx: FnCx<'_, '_, '_, _, PatchBody, ()> = FnCx::new(key, function, ());
        let mut patch = cx.mutate();

        // Seed [a, b]; drain the seed WITHOUT erasing, saving `b`'s handle.
        // LIFO pops `b` first, then `a`; then the worklist is empty and both
        // instructions are still attached.
        let mut scope = patch.worklist()?;
        let first = scope.step()?.expect("seed pops b first (LIFO)");
        assert_eq!(
            first.to_erased().slot_trusting_same_module(),
            b_id,
            "LIFO seed order: b before a"
        );
        let second = scope.step()?.expect("seed pops a second");
        assert_eq!(second.to_erased().slot_trusting_same_module(), a_id);
        assert!(scope.step()?.is_none(), "seed fully drained");

        // Erase `b` through the active worklist: this must push `b`'s
        // operand defs, including the instruction `%a` (the constant `1` is
        // skipped by the panic-safe pop).
        scope.erase(&first)?;

        // `%a` resurfaces ONLY because `erase` re-pushed it. Without the
        // push loop this is `None`.
        let resurfaced = scope.step()?;
        assert_eq!(
            resurfaced
                .expect("a re-pushed by erase's operand cascade")
                .to_erased()
                .slot_trusting_same_module(),
            a_id,
        );
        drop(scope);
        let _ = patch.done();
        Ok(())
    }

    /// A function snapshot yields the declarations in module order through
    /// both iterator adapters and a for loop.
    #[test]
    fn module_view_into_iter_yields_functions_in_order() -> Result<(), IrError> {
        let mut m_owner = crate::module_new!("mv-into-iter")?;
        let mut m_layout = m_owner.layout_token();
        let m = m_layout.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        m_layout
            .globals()
            .add_function_dyn("first", fn_ty, Linkage::External)?;
        m_layout
            .globals()
            .add_function_dyn("second", fn_ty, Linkage::External)?;
        m_layout
            .globals()
            .add_function_dyn("third", fn_ty, Linkage::External)?;

        let module = ModuleView::from(m);
        let named: Vec<String> = module
            .functions()?
            .map(|f| f.name().unwrap_or_default())
            .collect();
        let mut walked = Vec::new();
        for f in module.functions()? {
            walked.push(f.name().unwrap_or_default());
        }
        assert_eq!(walked, named);
        assert_eq!(walked, ["first", "second", "third"]);
        Ok(())
    }

    /// llvmkit-specific. LLVM Function::iterator follows the basic-block
    /// list in insertion order. A checked snapshot preserves that order.
    #[test]
    fn checked_function_view_walk_yields_blocks_in_order() -> Result<(), IrError> {
        let mut owned = crate::module_new!("fv-into-iter")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type_no_parameters(i32_ty)?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let exit = m.resolve(f)?.append_basic_block(&mut key, "exit")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        b.br(&exit)?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(exit)?;
        b.ret(i32_ty.const_int(0_u32))?;

        let function = FunctionView::from(m.resolve(f)?);
        let mut blocks = function.basic_blocks()?;
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks.next().and_then(|block| block.name()).as_deref(),
            Some("entry")
        );
        assert_eq!(
            blocks.next_back().and_then(|block| block.name()).as_deref(),
            Some("exit")
        );
        assert!(blocks.next().is_none());
        assert!(blocks.next_back().is_none());
        Ok(())
    }

    /// llvmkit-specific. LLVM BasicBlock::iterator yields the current
    /// instruction list. A checked snapshot keeps that order and supports
    /// walking from both ends.
    #[test]
    fn checked_block_view_walk_yields_instructions_in_order() -> Result<(), IrError> {
        let mut owned = crate::module_new!("bbv-into-iter")?;
        let mut key = owned.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
        let sum = b.int_add(x, 1_i32, "sum")?;
        b.ret(sum)?;

        let function = FunctionView::from(m.resolve(f)?);
        let block = function
            .entry_block()?
            .expect("definition has an entry block");
        let mut instructions = block.instructions()?;
        assert_eq!(instructions.len(), 2);
        assert_eq!(
            instructions.next().map(|view| view.opcode()),
            Some(crate::instr_types::Opcode::Add)
        );
        assert_eq!(
            instructions.next_back().map(|view| view.opcode()),
            Some(crate::instr_types::Opcode::Ret)
        );
        assert!(instructions.next().is_none());
        assert!(instructions.next_back().is_none());
        assert_eq!(block.instruction_count()?, 2, "add + ret");
        Ok(())
    }
}
