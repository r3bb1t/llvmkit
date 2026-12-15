//! Basic block (`label`-typed value) handle. Mirrors
//! `llvm/include/llvm/IR/BasicBlock.h` and `llvm/lib/IR/BasicBlock.cpp`.
//!
//! ## Storage shape
//!
//! A basic block lives in the value arena under the basic-block
//! category, with type [`LabelType`](crate::LabelType). It owns
//! a list of instruction value-ids, mutated through the [`IrBuilder`]
//! and other future helpers via interior mutability so the same
//! `&'ctx Module<B, Unverified>` borrow can be passed around freely.
//!
//! ## Return-marker propagation
//!
//! [`BasicBlock<'ctx, R>`] inherits its parent function's
//! [`ReturnMarker`]. When the IrBuilder positions itself inside a
//! block, the marker propagates to the builder so its `ret`
//! is statically typed.
//!
//! [`IrBuilder`]: crate::ir_builder::IrBuilder

use super::asm_writer::SlotTracker;
use super::block_params::{BlockParams, BlockParamsDyn};
use super::block_state::{BlockTerminationState, Terminated, Unterminated};
use super::capability::{CanMutate, Capability, CapabilityOf, Mutable};
use super::error::{BlockError, BlockSplit, ValueCategoryLabel};
use super::function::FunctionValue;
use super::function_signature::{CallArgs, FunctionParamList, LoweredCallArguments};
use super::instr_types::Opcode;
use super::instruction::{
    DebugRecordPlacement, InstructionKindData, InstructionView, PlacedInstruction,
    absorb_debug_records,
};
use super::ir_builder::constant_folder::ConstantFolder;
use super::ir_builder::{IrBuilder, PositionedAtEnd};
use super::keyed_list::KeyedList;
use super::layout_token::LayoutToken;
use super::marker::{Dyn, ReturnMarker};
use super::metadata::{
    MetadataAttachmentKind, MetadataField, MetadataFieldValue, MetadataId, MetadataKind,
    SpecializedMetadataKind, SpecializedMetadataNode, StoredBrand,
};
use super::module::{Invariant, ModuleBrand, ModuleRef, ModuleView, PendingSemanticEdit};
use super::r#type::{TypeSlot, TypeSlotAccess};
use super::value::{
    HasDebugLoc, HasName, SetName, Typed, UseListStorage, Value, ValueData, ValueKindData,
    ValueSlot, ValueSlotAccess, sealed,
};
use super::value_id::BlockId;
use super::value_id::ViewIn;
use super::{DebugLoc, IrError, IrResult, Type};
use crate::Branded;
use core::cell::Cell;
use core::iter::FusedIterator;
use core::marker::PhantomData;

// --------------------------------------------------------------------------
// Storage payload
// --------------------------------------------------------------------------

/// Removing a block from a CFG permanently retires the identity. An
/// orphan created without a function still has a live identity.
#[derive(Debug, Copy, Clone)]
enum BlockPlacementState {
    Orphan,
    Attached(ValueSlot),
    Erased,
}

/// How this block admits branch arguments. Only the typed constructor
/// establishes an ordered parameter prefix. Retiring that prefix keeps the
/// block's identity and its original branch-argument policy.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) enum ParameterState {
    Manual,
    Arguments,
    Typed(u8),
    RetiredTyped { seeds_arguments: bool },
}

impl ParameterState {
    pub(super) fn for_erased_count(count: usize) -> Self {
        if count == 0 {
            Self::Manual
        } else {
            Self::Arguments
        }
    }

    fn seeds_arguments(self) -> bool {
        match self {
            Self::Manual => false,
            Self::Arguments => true,
            Self::Typed(arity) => arity != 0,
            Self::RetiredTyped { seeds_arguments } => seeds_arguments,
        }
    }
}

/// Lifetime-free payload stored under
/// [`ValueKindData::BasicBlock`](crate::value::ValueKindData::BasicBlock).
#[derive(Debug)]
pub(super) struct BasicBlockData {
    /// Owning function. `None` for an orphan block (no function yet
    /// attached). Mirrors LLVM's `BasicBlock::Parent`.
    placement: crate::publication_cell::PublicationCell<BlockPlacementState>,
    // Cold until an edit target explicitly observes a neighbourhood.
    placement_observed: Cell<bool>,
    /// The instruction value ids in program order. A [`KeyedList`], as
    /// upstream's `InstList` is an intrusive list: inserting next to an
    /// instruction and erasing one are constant time.
    pub(super) instructions: crate::publication_cell::PublicationStorage<KeyedList<ValueSlot>>,
    parameters: crate::publication_cell::PublicationCell<ParameterState>,
}

impl BasicBlockData {
    pub(super) fn observe_placement(&self) {
        self.placement_observed.set(true);
    }

    pub(super) fn parent_id(&self) -> Option<ValueSlot> {
        match self.placement.get() {
            BlockPlacementState::Attached(function) => Some(function),
            BlockPlacementState::Erased | BlockPlacementState::Orphan => None,
        }
    }

    pub(super) fn retire(&self, edit: &PendingSemanticEdit<'_>) {
        self.placement.set(edit, BlockPlacementState::Erased);
    }

    #[inline]
    pub(super) fn is_erased(&self) -> bool {
        matches!(self.placement.get(), BlockPlacementState::Erased)
    }

    #[inline]
    pub(super) fn admit_parameters<Params: BlockParams>(&self) -> IrResult<()> {
        // The sealed constructor issues only this block's original schema.
        // Admission needs liveness of that interpretation, not a second
        // comparison of the declared arity or LLVM types.
        if crate::block_params::typed_arity::<Params>().is_some()
            && !matches!(self.parameters.get(), ParameterState::Typed(_))
        {
            return Err(IrError::RetiredBlockParameters);
        }
        Ok(())
    }

    fn typed_parameter_count(&self) -> Option<usize> {
        match self.parameters.get() {
            ParameterState::Typed(count) => Some(usize::from(count)),
            _ => None,
        }
    }

    fn retire_parameters(&self, edit: &PendingSemanticEdit<'_>) {
        if let ParameterState::Typed(arity) = self.parameters.get() {
            self.parameters.set(
                edit,
                ParameterState::RetiredTyped {
                    seeds_arguments: arity != 0,
                },
            );
        }
    }

    /// Construct an empty block, optionally already attached to a
    /// parent function.
    pub(super) fn new(parent: Option<ValueSlot>) -> Self {
        Self {
            placement_observed: Cell::new(false),
            placement: crate::publication_cell::PublicationCell::new(
                parent.map_or(BlockPlacementState::Orphan, BlockPlacementState::Attached),
            ),
            instructions: crate::publication_cell::PublicationStorage::new(KeyedList::new()),
            parameters: crate::publication_cell::PublicationCell::new(ParameterState::Manual),
        }
    }
}

// --------------------------------------------------------------------------
// Public handle
// --------------------------------------------------------------------------

/// Typed handle to a basic block. The wrapped value's IR type is
/// always [`LabelType`](crate::derived_types::LabelType); the cached
/// `ty` field carries that label type's id without allocating.
///
/// The `R: ReturnMarker` parameter pins the parent function's return
/// shape at the type level so a typed [`IrBuilder`]
/// positioned inside the block can keep its compile-time `ret`
/// invariant.
///
/// The `Term: BlockTerminationState` parameter (default [`Unterminated`])
/// distinguishes blocks that still accept appended instructions from
/// blocks whose terminator has been emitted. The termination marker is
/// enforced at [`crate::IrBuilder::position_at_end`], which only accepts
/// an [`Unterminated`] block; once a terminator-emitting the emitters
/// consumes the builder, the returned handle names the same block with
/// `Term = Terminated`. `BasicBlock` is intentionally linear (`!Copy` /
/// `!Clone`) so retaining an old unterminated insertion capability cannot
/// reopen a terminated construction path. Use [`id`](Self::id) to mint the
/// copyable [`BlockId`] that names this block at branch-target and
/// PHI-predecessor positions.
///
/// `C` is the [`Capability`] (D8): a block reached from an unverified module
/// is [`Mutable`]; one reached from a verified module or a read-only pass
/// context is [`ReadOnly`](crate::ReadOnly), and has no mutators — and no
/// builder, since [`IrBuilder::position_at_end`](crate::IrBuilder::position_at_end)
/// and [`BlockCursor::at_start`](crate::iter::BlockCursor::at_start) accept
/// only a `Mutable` block.
pub struct BasicBlock<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand,
    Params: BlockParams = BlockParamsDyn,
    C: Capability = Mutable,
> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    pub(super) _r: PhantomData<R>,
    pub(super) _term: PhantomData<Term>,
    pub(super) _params: Invariant<Params>,
}

impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand,
    Params: BlockParams,
    C: Capability,
> PartialEq for BasicBlock<'ctx, R, Term, B, Params, C>
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand,
    Params: BlockParams,
    C: Capability,
> Eq for BasicBlock<'ctx, R, Term, B, Params, C>
{
}
impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand,
    Params: BlockParams,
    C: Capability,
> core::hash::Hash for BasicBlock<'ctx, R, Term, B, Params, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}
impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand,
    Params: BlockParams,
    C: Capability,
> core::fmt::Debug for BasicBlock<'ctx, R, Term, B, Params, C>
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("BasicBlock")
            .field("id", &self.id)
            .field("ty", &self.ty)
            .finish()
    }
}

/// Copyable, borrowing *view* of a basic block — the handle a
/// [`BlockId`] resolves to through
/// [`Module::resolve`](crate::Module::resolve) / [`IrBuilder::resolve`](crate::IrBuilder::resolve).
///
/// Unlike [`BasicBlock`], this is not an insertion capability: it can name a
/// branch target or PHI predecessor, but it cannot be passed to
/// [`IrBuilder::position_at_end`](crate::IrBuilder::position_at_end) — use the
/// checked [`IrBuilder::position_at_end_dyn`](crate::IrBuilder::position_at_end_dyn)
/// with a [`BlockId`] for that.
///
/// Since 0.0.4 this is the ephemeral read view, not the stored currency:
/// producers hand back [`BlockId`] and consumers accept it, so a label is
/// something you *take* to read a block, not something you keep.
///
/// `C` is the [`Capability`], as on [`BasicBlock`]: a label viewed through a
/// verified module is [`ReadOnly`](crate::ReadOnly).
pub struct BasicBlockLabel<
    'ctx,
    R: ReturnMarker,
    B: ModuleBrand,
    Params: BlockParams = BlockParamsDyn,
    C: Capability = Mutable,
> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    pub(super) _r: PhantomData<R>,
    pub(super) _params: Invariant<Params>,
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand, Params: BlockParams, C: Capability> Clone
    for BasicBlockLabel<'ctx, R, B, Params, C>
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, Params: BlockParams, C: Capability> Copy
    for BasicBlockLabel<'ctx, R, B, Params, C>
{
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, Params: BlockParams, C: Capability> PartialEq
    for BasicBlockLabel<'ctx, R, B, Params, C>
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, Params: BlockParams, C: Capability> Eq
    for BasicBlockLabel<'ctx, R, B, Params, C>
{
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, Params: BlockParams, C: Capability> core::hash::Hash
    for BasicBlockLabel<'ctx, R, B, Params, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, Params: BlockParams, C: Capability> core::fmt::Debug
    for BasicBlockLabel<'ctx, R, B, Params, C>
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("BasicBlockLabel")
            .field("id", &self.id)
            .field("ty", &self.ty)
            .finish()
    }
}

impl<R: ReturnMarker, B: ModuleBrand, Params: BlockParams, C: Capability> CapabilityOf
    for BasicBlockLabel<'_, R, B, Params, C>
{
    type Capability = C;
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, Params: BlockParams, C: Capability>
    BasicBlockLabel<'ctx, R, B, Params, C>
{
    /// Widen this copyable label reference to the erased [`Value`] handle,
    /// at the label's capability.
    ///
    /// The label is `Copy`, so it stays usable afterwards.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// The unchecked door for this handle: its erased value's
    /// [`ValueSlotAccess::slot_trusting_same_module`], for a read that stays
    /// inside this block's module. No public route hands out the bare slot;
    /// [`id`](Self::id) mints the storable, module-tagged id.
    #[inline]
    pub(crate) fn slot_trusting_same_module(&self) -> ValueSlot {
        self.to_erased().slot_trusting_same_module()
    }

    /// Storable, module-tagged [`BlockId<R, B, Params>`] for this block
    /// (0.0.4), resolvable via [`Module::resolve`](crate::Module::resolve) /
    /// [`Module::try_view`](crate::Module::try_view) back into a copyable
    /// [`BasicBlockLabel`]. Preserves the return-shape and parameter markers.
    #[inline]
    pub fn id(&self) -> BlockId<R, B, Params> {
        BlockId::from_raw(self.module.id(), self.id)
    }

    /// Drop the typed parameter marker, yielding the parameter-erased
    /// ([`BlockParamsDyn`]) label form. Crate-internal: the typed branch
    /// builders lower a [`BlockCall`] to this erased label before reusing the
    /// erased phi-seeding path, which is written against the `BlockParamsDyn`
    /// label.
    #[inline]
    pub(crate) fn erase_params(self) -> BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C> {
        BasicBlockLabel {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _r: PhantomData,
            _params: PhantomData,
        }
    }

    /// Crate-internal: the label for the block at `id` in `module`, typed
    /// `ty`. Built by [`BlockId`]'s `resolve_in` after it compares the id's
    /// module tag, and by nothing that skips that comparison.
    #[inline]
    pub(crate) fn from_parts(id: ValueSlot, module: ModuleRef<'ctx, B, C>, ty: TypeSlot) -> Self {
        Self {
            id,
            module,
            ty,
            _r: PhantomData,
            _params: PhantomData,
        }
    }

    /// The linear block handle for this label's block, in the label's own
    /// module and at its capability. Crate-internal: the builder reopens a
    /// block it has already admitted — through [`ViewIn::resolve_in`] or
    /// [`IntoBasicBlockLabel`] — as its insertion point.
    #[inline]
    pub(crate) fn to_block<Term: BlockTerminationState>(
        self,
    ) -> BasicBlock<'ctx, R, Term, B, BlockParamsDyn, C> {
        BasicBlock::from_parts(self.id, self.module, self.ty)
    }
}

pub(super) mod block_label_sealed {
    use crate::CrateOnly;
    use crate::module::ModuleId;
    use crate::value::SealedValueSlot;

    /// CFG and dominator snapshots compare identities without minting live
    /// labels. A public trait bound brings these methods into scope, so a
    /// caller still needs the crate's token and cannot extract a raw slot.
    pub trait Sealed {
        fn snapshot_block_slot(self, _: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot>;
    }
}

use crate::CrateOnly;
use crate::module::ModuleId;
use crate::value::SealedValueSlot;

/// Values accepted where an instruction names a basic-block label.
///
/// The storable currency at these positions is [`BlockId`] — that is what a
/// producer hands back and what a struct stores. This trait is the *accepting*
/// bound: it also takes the borrowing block handles directly, so an
/// in-scope [`BasicBlock`] can name its own branch target without a round trip
/// through the module. Resolution is module-checked and fallible, exactly like
/// [`IntoErasedValue`](crate::IntoErasedValue) at operand positions: a
/// [`BlockId`] minted in another module yields
/// [`IrError::ForeignValueId`] instead of silently naming a same-numbered slot
/// here.
///
/// The produced [`BasicBlockLabel`] is the ephemeral *view*, parameter-erased:
/// the typed parameter schema is honoured by the [`BlockCall`] edge
/// ([`BasicBlockLabel::call`] / [`BasicBlock::call`]), not by the plain label
/// positions.
///
/// A block handle of any [`Capability`] is accepted: naming a block as a
/// target is not mutating it. The handle is admitted against `module` and the
/// label is re-minted at `module`'s capability — the capability comes from
/// the receiving authority, never from the operand.
pub trait IntoBasicBlockLabel<'ctx, R: ReturnMarker, B: ModuleBrand>:
    block_label_sealed::Sealed
{
    fn into_basic_block_label<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<BasicBlockLabel<'ctx, R, B, BlockParamsDyn, ModuleCapability>>;
}

impl<R: ReturnMarker, B: ModuleBrand, Params: BlockParams> block_label_sealed::Sealed
    for BlockId<R, B, Params>
{
    fn snapshot_block_slot(self, _: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot> {
        self.snapshot_slot_in(owner).map(SealedValueSlot)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, Params: BlockParams>
    IntoBasicBlockLabel<'ctx, R, B> for BlockId<R, B, Params>
{
    #[inline]
    fn into_basic_block_label<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<BasicBlockLabel<'ctx, R, B, BlockParamsDyn, ModuleCapability>> {
        ViewIn::resolve_checked(self, module).map(BasicBlockLabel::erase_params)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> block_label_sealed::Sealed
    for BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
{
    fn snapshot_block_slot(self, token: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot> {
        self.id().snapshot_block_slot(token, owner)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> IntoBasicBlockLabel<'ctx, R, B>
    for BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
{
    #[inline]
    fn into_basic_block_label<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<BasicBlockLabel<'ctx, R, B, BlockParamsDyn, ModuleCapability>> {
        // Boundary: refuse a block another module minted, then re-mint the
        // label at `module`'s capability.
        let id = self.to_erased().slot_in(module.id())?;
        Ok(BasicBlockLabel::from_parts(id, module, self.ty))
    }
}

impl<'ctx, R, Term, B, Params, C> block_label_sealed::Sealed
    for BasicBlock<'ctx, R, Term, B, Params, C>
where
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
{
    fn snapshot_block_slot(self, token: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot> {
        self.id().snapshot_block_slot(token, owner)
    }
}

impl<'ctx, R, Term, B, Params, C> IntoBasicBlockLabel<'ctx, R, B>
    for BasicBlock<'ctx, R, Term, B, Params, C>
where
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
{
    #[inline]
    fn into_basic_block_label<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<BasicBlockLabel<'ctx, R, B, BlockParamsDyn, ModuleCapability>> {
        // Boundary: refuse a block another module minted, then re-mint the
        // label at `module`'s capability.
        let id = self.to_erased().slot_in(module.id())?;
        Ok(BasicBlockLabel::from_parts(id, module, self.ty))
    }
}

impl<'ctx, R, Term, B, Params, C> block_label_sealed::Sealed
    for &BasicBlock<'ctx, R, Term, B, Params, C>
where
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
{
    fn snapshot_block_slot(self, token: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot> {
        self.id().snapshot_block_slot(token, owner)
    }
}

impl<'ctx, R, Term, B, Params, C> IntoBasicBlockLabel<'ctx, R, B>
    for &BasicBlock<'ctx, R, Term, B, Params, C>
where
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
{
    #[inline]
    fn into_basic_block_label<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<BasicBlockLabel<'ctx, R, B, BlockParamsDyn, ModuleCapability>> {
        // Boundary: refuse a block another module minted, then re-mint the
        // label at `module`'s capability. `IntoBasicBlockLabel` yields the
        // parameter-erased label (its return type pins `BlockParamsDyn`), so
        // construct it directly rather than through `label()`, which threads
        // this block's `Params`.
        let id = self.to_erased().slot_in(module.id())?;
        Ok(BasicBlockLabel::from_parts(id, module, self.ty))
    }
}

impl<R: ReturnMarker, B: ModuleBrand> block_label_sealed::Sealed
    for super::ssa_builder::SsaBlock<R, B>
{
    fn snapshot_block_slot(self, token: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot> {
        self.id().snapshot_block_slot(token, owner)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> IntoBasicBlockLabel<'ctx, R, B>
    for super::ssa_builder::SsaBlock<R, B>
{
    #[inline]
    fn into_basic_block_label<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<BasicBlockLabel<'ctx, R, B, BlockParamsDyn, ModuleCapability>> {
        self.id().into_basic_block_label(module)
    }
}

// --------------------------------------------------------------------------
// Typed control-flow edge bundle
// --------------------------------------------------------------------------

/// A typed control-flow edge: a branch target ([`BlockId`]) stamped
/// with its parameter schema `Params`, paired with the block-argument values
/// that seed the target's leading head-phis on that edge.
///
/// Constructed by [`BasicBlockLabel::call`] (or, ergonomically,
/// [`BasicBlock::call`]) on a **typed** label/block — one produced by
/// [`IrBuilder::append_block_typed`](crate::IrBuilder::append_block_typed). The
/// argument tuple is checked against `Params` at **compile time** through the
/// [`CallArgs<Params>`](crate::CallArgs) bound on `.call()`: a wrong arity has
/// no `CallArgs` impl and a wrong-typed position fails its per-position
/// [`IntoCallArg`](crate::IntoCallArg) bound, so a mismatched edge does not
/// compile — the same machinery that guards typed `call`.
///
/// The arguments are lowered eagerly at construction (the typed label carries
/// its owning module), so `.call()` stays infallible and ergonomic. Any
/// *value-level* lowering failure — the fallibility `CallArgs::lower` carries,
/// e.g. a cross-module constant — is captured and re-surfaced when the bundle
/// is consumed by
/// [`IrBuilder::br_call`](crate::IrBuilder::br_call) /
/// [`IrBuilder::cond_br_call`](crate::IrBuilder::cond_br_call),
/// where a `?` is already expected.
#[derive(Branded)]
#[branded(Debug)]
pub struct BlockCall<R: ReturnMarker, B: ModuleBrand, Params: BlockParams = BlockParamsDyn> {
    target: BlockId<R, B, Params>,
    /// The edge's block-arguments lowered to arena value-ids in declaration
    /// order, or the deferred lowering error to surface at build time. The
    /// arity and per-position types are already fixed by the compile-time
    /// [`CallArgs<Params>`](crate::CallArgs) bound, so this only carries the
    /// value-level fallibility of `CallArgs::lower`.
    lowered: IrResult<LoweredCallArguments>,
}

impl<'ctx, R, B, Params, C> BasicBlockLabel<'ctx, R, B, Params, C>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    Params: BlockParams + FunctionParamList,
    C: Capability,
{
    /// Bundle this typed branch target with the block-arguments that seed its
    /// leading head-phis, forming a [`BlockCall`] edge for
    /// [`IrBuilder::br_call`](crate::IrBuilder::br_call) /
    /// [`IrBuilder::cond_br_call`](crate::IrBuilder::cond_br_call).
    ///
    /// `args` must be an argument tuple matching this block's `Params` schema:
    /// the [`CallArgs<'ctx, Params, B>`](crate::CallArgs) bound makes a wrong
    /// arity or a wrong-typed position a **compile** error, reusing the exact
    /// machinery of a typed `call`. The values are lowered here (this
    /// label carries its module), so `.call()` is infallible; a value-level
    /// lowering failure is deferred into the returned [`BlockCall`] and surfaces
    /// when the branch builder consumes it.
    ///
    /// The prepared call rechecks the typed parameter interpretation when the
    /// builder admits it, since the prefix can change after lowering.
    ///
    /// The label must [`CanMutate`]: lowering admits the arguments into the
    /// label's module, which is authoring an edge, not reading one.
    #[inline]
    pub fn call<A>(self, args: A) -> BlockCall<R, B, Params>
    where
        A: CallArgs<'ctx, Params, B>,
        C: CanMutate,
    {
        let lowered = args.lower(self.module.proven_mutable(), crate::CrateOnly(()));
        BlockCall {
            target: self.id(),
            lowered,
        }
    }
}

impl<'ctx, R, Term, B, Params, C> BasicBlock<'ctx, R, Term, B, Params, C>
where
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams + FunctionParamList,
    C: Capability,
{
    /// Convenience wrapper for `self.label().call(args)`: bundle this typed
    /// block as a branch target with the block-arguments that seed its head-phis.
    /// Borrows the block, so the handle stays usable (e.g. to reposition the
    /// builder into it afterwards). See [`BasicBlockLabel::call`]; like it, the
    /// block must [`CanMutate`].
    #[inline]
    pub fn call<A>(&self, args: A) -> BlockCall<R, B, Params>
    where
        A: CallArgs<'ctx, Params, B>,
        C: CanMutate,
    {
        self.label().call(args)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, Params: BlockParams>
    BasicBlock<'ctx, R, Unterminated, B, Params>
{
    /// A builder positioned at the end of this block. `bb.builder(&mut key)`
    /// is exactly [`IrBuilder::at_end(&mut key, bb)`](crate::IrBuilder::at_end)
    /// — the return marker `R` is inferred from the block, so no turbofish is
    /// needed. Reads better when `bb` is already in hand.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignValueId`] if this block is not in `key`'s
    /// module, as [`IrBuilder::at_end`](crate::IrBuilder::at_end) refuses.
    #[inline]
    pub fn builder<'m>(
        self,
        key: &'m mut LayoutToken<'ctx, B>,
    ) -> IrResult<IrBuilder<'m, 'ctx, B, ConstantFolder, PositionedAtEnd, R>> {
        IrBuilder::at_end(key, self)
    }
}

impl<R: ReturnMarker, B: ModuleBrand, Params: BlockParams> BlockCall<R, B, Params> {
    /// The target owns all the lowered slots. Admit it before looking up
    /// any of them, even if the receiving module shares its brand. A saved
    /// edge may also outlive one of its arguments.
    pub(super) fn admit(self, module: ModuleRef<'_, B>) -> IrResult<AdmittedBlockCall<'_, R, B>> {
        let target = self.target.resolve_checked(module)?.erase_params();
        let LoweredCallArguments { slots, check_types } = self.lowered?;
        let args = slots
            .iter()
            .map(|&slot| {
                let data = module.live_value_data(slot)?;
                Ok(Value::from_parts(slot, module, data.ty))
            })
            .collect::<IrResult<_>>()?;
        Ok(AdmittedBlockCall {
            target,
            args,
            check_types,
        })
    }
}

pub(super) struct AdmittedBlockCall<'ctx, R: ReturnMarker, B: ModuleBrand> {
    pub(super) target: BasicBlockLabel<'ctx, R, B>,
    pub(super) args: Vec<Value<'ctx, B>>,
    /// The schema and arity have survived. An open projection can still
    /// return an independently typed argument that needs a type check.
    pub(super) check_types: bool,
}

impl<'ctx, B: ModuleBrand + 'ctx> BasicBlock<'ctx, Dyn, Unterminated, B> {
    /// A block in no function. Port of `BasicBlock::Create(LLVMContext
    /// &Context, const Twine &Name)` with no parent and no block to insert
    /// before (`IR/BasicBlock.h`): an empty, unterminated block named `name`
    /// (an empty `name` leaves it unnamed), whose
    /// [`parent_function`](Self::parent_function) is `None` — upstream's
    /// `getParent()` is null — and which prints through the orphan-block
    /// branch of its `Display`.
    ///
    /// Its return marker is [`Dyn`], since no function decides one. What it
    /// is for today is naming the destinations of a call site created in no
    /// block ([`InvokeInst::create_detached`](crate::InvokeInst::create_detached)),
    /// as upstream's `InstructionsTest.AlterInvokeBundles` does; llvmkit does
    /// not yet port `BasicBlock::insertInto`, so an orphan cannot later join a
    /// function (`docs/future-work.md`).
    ///
    /// The layout token admits the owning module. Refuses an invalid
    /// local name or an unavailable revision before allocating a slot.
    pub fn create_orphan<Name>(
        layout: &mut LayoutToken<'ctx, B>,
        name: Name,
    ) -> Result<Self, crate::NamedPublicationError>
    where
        Name: Into<String>,
    {
        let module_token = layout.module();
        let module = module_token.core_ref();
        let name = name.into();
        crate::value_symbol_table::ValueSymbolTable::validate_name(&name)?;
        let label_ty = module
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let edit = layout.publication_authority().begin_publication(None)?;
        let id = edit.push_value(ValueData {
            ty: label_ty,
            name: crate::publication_cell::PublicationStorage::new(
                (!name.is_empty()).then_some(name),
            ),
            debug_loc: None,
            kind: ValueKindData::BasicBlock(BasicBlockData::new(None)),
            use_list: UseListStorage::new(),
        });
        edit.complete();
        Ok(Self::from_parts(
            id,
            module_token.capability_ref(),
            label_ty,
        ))
    }
}

impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> BasicBlock<'ctx, R, Term, B, Params, C>
{
    /// Parent function at this block's capability, or `None` for a live
    /// orphan. Returns [`IrError::ErasedValueId`] for a retired block and
    /// [`IrError::MutationInterrupted`] when its owner cannot be observed.
    pub fn parent_function(&self) -> IrResult<Option<FunctionValue<'ctx, Dyn, B, C>>> {
        Ok(self
            .live_data()?
            .parent_id()
            .map(|id| self.parent_handle(id)))
    }

    /// The enclosing read already admitted this block.
    pub(super) fn stored_parent_function(&self) -> Option<FunctionValue<'ctx, Dyn, B, C>> {
        self.parent_id().map(|id| self.parent_handle(id))
    }

    fn parent_handle(&self, id: ValueSlot) -> FunctionValue<'ctx, Dyn, B, C> {
        FunctionValue::from_parts_unchecked(id, self.module)
    }
}

impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> BasicBlock<'ctx, R, Term, B, Params, C>
{
    #[inline]
    pub(super) fn from_parts<M>(id: ValueSlot, module: M, ty: TypeSlot) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            _r: PhantomData,
            _term: PhantomData,
            _params: PhantomData,
        }
    }

    #[inline]
    pub(crate) fn copy_handle(&self) -> Self {
        Self {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _r: PhantomData,
            _term: PhantomData,
            _params: PhantomData,
        }
    }

    /// Copyable label *view* of this block.
    ///
    /// Crate-internal since 0.0.4: [`BlockId`] is the branch-target and
    /// PHI-predecessor currency a caller stores and passes around, minted with
    /// [`id`](Self::id); [`BasicBlockLabel`] is the ephemeral view, reached
    /// publicly through [`Module::resolve`](crate::Module::resolve) /
    /// [`IrBuilder::resolve`](crate::IrBuilder::resolve) like every other handle.
    /// In-crate this stays the cheap way to get a label from a block that
    /// already carries its module.
    ///
    /// The returned label threads this block's `Params` marker through, so a
    /// typed block (`BasicBlock<…, Params>`) yields a typed label
    /// (`BasicBlockLabel<…, Params>`) that keeps the parameter promise; a
    /// parameter-erased block (the [`BlockParamsDyn`] default) yields the
    /// erased label form, unchanged.
    #[inline]
    pub(crate) fn label(&self) -> BasicBlockLabel<'ctx, R, B, Params, C> {
        BasicBlockLabel {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _r: PhantomData,
            _params: PhantomData,
        }
    }

    /// Widen to the erased [`Value`] handle, at the block's capability.
    ///
    /// Borrows rather than consumes, so the block stays usable afterwards.
    #[inline]
    pub fn to_erased(&self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// The unchecked door for this handle: its erased value's
    /// [`ValueSlotAccess::slot_trusting_same_module`], for a read that stays
    /// inside this block's module. No public route hands out the bare slot;
    /// [`id`](Self::id) mints the storable, module-tagged id.
    #[inline]
    pub(crate) fn slot_trusting_same_module(&self) -> ValueSlot {
        self.to_erased().slot_trusting_same_module()
    }

    /// Storable, module-tagged [`BlockId<R, B, Params>`] for this block
    /// (0.0.4), resolvable via [`Module::resolve`](crate::Module::resolve) /
    /// [`Module::try_view`](crate::Module::try_view) back into a copyable
    /// [`BasicBlockLabel`]. The block handle is linear (`!Copy`), so this
    /// borrows `self` and leaves it usable — minting a `Copy` id from a
    /// non-`Copy` block.
    #[inline]
    pub fn id(&self) -> BlockId<R, B, Params> {
        BlockId::from_raw(self.module.id(), self.id)
    }

    /// Erase the return-shape marker (and the parameter marker), producing
    /// the runtime-checked [`Dyn`] / [`BlockParamsDyn`] form. Crate-internal
    /// only: this duplicates the handle for storage and printing helpers, so
    /// public code should use [`label`](Self::label) when it needs a copyable
    /// non-insertion reference.
    #[inline]
    pub(crate) fn as_dyn(&self) -> BasicBlock<'ctx, Dyn, Term, B, BlockParamsDyn, C> {
        BasicBlock {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _r: PhantomData,
            _term: PhantomData,
            _params: PhantomData,
        }
    }

    /// Re-tag the termination-state marker. Crate-internal: only the
    /// terminator-emitting build path produces a terminated view from
    /// an unterminated builder block.
    #[inline]
    pub(super) fn retag_termination<S2: BlockTerminationState>(
        self,
    ) -> BasicBlock<'ctx, R, S2, B, BlockParamsDyn, C> {
        BasicBlock {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _r: PhantomData,
            _term: PhantomData,
            _params: PhantomData,
        }
    }

    /// Re-tag the block-parameter marker, keeping the return-shape and
    /// termination markers. Crate-internal: only the typed constructor
    /// [`crate::IrBuilder::append_block_typed`] stamps a freshly appended
    /// block with the `Params` schema whose head-phis it just built.
    #[inline]
    pub(crate) fn retag_params<P2: BlockParams>(self) -> BasicBlock<'ctx, R, Term, B, P2, C> {
        BasicBlock {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _r: PhantomData,
            _term: PhantomData,
            _params: PhantomData,
        }
    }

    /// Whether `instruction` is in this block's instruction list now.
    pub(crate) fn holds_instruction(&self, instruction: ValueSlot) -> bool {
        self.data().instructions.borrow().contains(instruction)
    }

    /// Borrow the storage payload.
    fn data(&self) -> &'ctx BasicBlockData {
        match &self.to_erased().data().kind {
            ValueKindData::BasicBlock(b) => b,
            // The handle was produced by a constructor that pushed a
            // BasicBlock variant; the kind cannot have changed.
            _ => unreachable!("BasicBlock handle invariant: kind is BasicBlock"),
        }
    }

    /// Optional textual name. Mirrors `BasicBlock::getName`.
    #[inline]
    pub fn name(&self) -> Option<String> {
        self.to_erased().name()
    }

    /// Set the textual name. [`crate::Value::set_name`] on this block.
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidValueName`] for a name `Value::setNameImpl` asserts
    /// against; the block keeps its name.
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

    /// Owning module reference.
    #[inline]
    pub fn module(&self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.module.module())
    }

    /// Owning module reference with the compile-time brand, at the block's
    /// capability.
    #[inline]
    pub(super) fn module_ref(&self) -> ModuleRef<'ctx, B, C> {
        self.module
    }

    /// Owning function value-id, or `None` if the block is an orphan.
    pub(super) fn parent_id(&self) -> Option<ValueSlot> {
        self.data().parent_id()
    }

    /// Iterate the instruction value-ids in program order. Returns
    /// `ValueSlot`s rather than full instruction handles so the caller
    /// can decide which view (raw operand-traversal vs typed
    /// `Instruction<'ctx>` handle) it wants.
    pub(crate) fn instruction_ids(&self) -> Vec<ValueSlot> {
        self.data().instructions.borrow().to_vec()
    }

    pub(super) fn next_instruction_slot(&self, instruction: ValueSlot) -> Option<ValueSlot> {
        self.data().instructions.borrow().next(instruction)
    }

    pub(super) fn contains_instruction_before(
        &self,
        instruction: ValueSlot,
        anchor: Option<ValueSlot>,
    ) -> bool {
        let instructions = self.data().instructions.borrow();
        match anchor {
            Some(anchor) => instructions
                .iter()
                .take_while(|slot| *slot != anchor)
                .any(|slot| slot == instruction),
            None => instructions.contains(instruction),
        }
    }

    pub(super) fn instruction_preceding(&self, anchor: Option<ValueSlot>) -> Option<ValueSlot> {
        let instructions = self.data().instructions.borrow();
        match anchor {
            Some(anchor) => instructions.prev(anchor),
            None => instructions.last(),
        }
    }

    /// Snapshot this live block's instruction views in program order.
    ///
    /// An interrupted owner or retired block refuses a fresh capture. The
    /// iterator owns its slots and can outlive this block handle. An older
    /// snapshot retains its order across an edit. Resolve a saved ID again
    /// to admit an instruction's current liveness or placement.
    pub fn instructions(
        &self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = InstructionView<'ctx, B, C>>
        + DoubleEndedIterator
        + FusedIterator
        + use<'ctx, R, Term, B, Params, C>,
    > {
        Ok(self.instruction_views(self.admitted_instruction_ids()?))
    }

    /// The diagnostic printer and admitted traversals already have a block
    /// payload and use its stored instruction list.
    pub(crate) fn stored_instructions(
        &self,
    ) -> impl ExactSizeIterator<Item = InstructionView<'ctx, B, C>>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, R, Term, B, Params, C> {
        self.instruction_views(self.instruction_ids())
    }

    fn instruction_views(
        &self,
        ids: Vec<ValueSlot>,
    ) -> impl ExactSizeIterator<Item = InstructionView<'ctx, B, C>>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, R, Term, B, Params, C> {
        let module = self.module;
        ids.into_iter()
            .map(move |id| InstructionView::from_parts(id, module))
    }

    pub(crate) fn admitted_instruction_ids(&self) -> IrResult<Vec<ValueSlot>> {
        Ok(self.live_data()?.instructions.borrow().to_vec())
    }

    fn live_data(&self) -> IrResult<&'ctx BasicBlockData> {
        self.module.module().require_coherent()?;
        let block = self.data();
        if block.is_erased() {
            return Err(IrError::ErasedValueId);
        }
        Ok(block)
    }

    /// Iterate this block's instructions in program order, each already paired
    /// with this block as a [`PlacedInstruction`] — the witness the entries
    /// that insert or move relative to an instruction take.
    ///
    /// Checks the block's liveness and its owner's coherence once before
    /// taking the snapshot. Every instruction in the admitted list belongs
    /// to this block, so there is no per-element parent lookup or failure.
    ///
    /// A snapshot, exactly as [`instructions`](Self::instructions) is: the ids
    /// are read out once and the iterator owns them, so an edit during the walk
    /// cannot disturb it. That is also the limit of the proof — a witness says
    /// *was placed*, never *is placed*, so detaching an instruction mid-walk
    /// leaves the witnesses already yielded stale, and the entries that take
    /// one re-read the current block and refuse a stale one with
    /// [`IrError::InstructionHasNoParent`].
    ///
    /// The iterator owns the snapshot and can outlive the block handle,
    /// as with [`instructions`](Self::instructions).
    ///
    /// No upstream counterpart: `BasicBlock::iterator` yields `Instruction &`,
    /// whose `getParent()` upstream's callers dereference without asking
    /// whether it is null.
    pub fn placed_instructions(
        &self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = PlacedInstruction<'ctx, B, C>>
        + DoubleEndedIterator
        + FusedIterator
        + use<'ctx, R, Term, B, Params, C>,
    > {
        Ok(self.placed_instruction_views(self.admitted_instruction_ids()?))
    }

    pub(super) fn stored_placed_instructions(
        &self,
    ) -> impl ExactSizeIterator<Item = PlacedInstruction<'ctx, B, C>>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, R, Term, B, Params, C> {
        self.placed_instruction_views(self.instruction_ids())
    }

    fn placed_instruction_views(
        &self,
        ids: Vec<ValueSlot>,
    ) -> impl ExactSizeIterator<Item = PlacedInstruction<'ctx, B, C>>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, R, Term, B, Params, C> {
        let block = BlockId::<Dyn, B>::from_raw(self.module.id(), self.id);
        self.instruction_views(ids)
            .map(move |instruction| PlacedInstruction::in_block(instruction, block))
    }

    /// The instruction anchor after this block's leading PHIs and EH pad.
    ///
    /// Selects the instruction at LLVM's `BasicBlock::getFirstInsertionPt`.
    /// Returns `Ok(None)` if that position is at the end of the block,
    /// including when a `catchswitch` is both the pad and terminator.
    /// Returns the same admission errors as [`Self::instructions`].
    /// The anchor uses llvmkit's usual builder placement for attached records.
    pub fn first_insertion_anchor(&self) -> IrResult<Option<PlacedInstruction<'ctx, B, C>>> {
        Ok(self.first_anchor_in(self.live_data()?))
    }

    pub(super) fn stored_first_insertion_anchor(&self) -> Option<PlacedInstruction<'ctx, B, C>> {
        self.first_anchor_in(self.data())
    }

    fn first_anchor_in(&self, block: &BasicBlockData) -> Option<PlacedInstruction<'ctx, B, C>> {
        let list = block.instructions.borrow();
        let mut instructions = list
            .iter()
            .map(|id| InstructionView::from_parts(id, self.module));
        let first = instructions.find(|view| view.opcode() != Opcode::Phi)?;
        let anchor = if first.opcode().is_eh_pad() {
            instructions.next()
        } else {
            Some(first)
        };
        let block = BlockId::<Dyn, B>::from_raw(self.module.id(), self.id);
        anchor.map(|instruction| PlacedInstruction::in_block(instruction, block))
    }

    /// Number of instructions currently linked in this block.
    ///
    /// Returns [`IrError::ErasedValueId`] for a retired block and
    /// [`IrError::MutationInterrupted`] after an incomplete publication.
    /// Counting is constant time and does not capture an instruction snapshot.
    pub fn instruction_count(&self) -> IrResult<usize> {
        Ok(self.live_data()?.instructions.borrow().len())
    }

    pub(super) fn stored_instruction_count(&self) -> usize {
        self.data().instructions.borrow().len()
    }

    /// Whether this live block currently has no instructions.
    /// Returns the same admission errors as [`Self::instruction_count`].
    pub fn is_empty(&self) -> IrResult<bool> {
        Ok(self.instruction_count()? == 0)
    }

    /// The last instruction of this live block. In a well-formed block
    /// that is the terminator. An empty block returns `Ok(None)`.
    /// Returns the same admission errors as [`Self::instructions`].
    pub fn terminator(&self) -> IrResult<Option<InstructionView<'ctx, B, C>>> {
        Ok(self.last_instruction_view(self.live_data()?))
    }

    /// The last instruction while observing already admitted internal state.
    /// A closed publication may need to inspect a staged block.
    pub(super) fn stored_last_instruction(&self) -> Option<InstructionView<'ctx, B, C>> {
        self.last_instruction_view(self.data())
    }

    fn last_instruction_view(&self, block: &BasicBlockData) -> Option<InstructionView<'ctx, B, C>> {
        let last = block.instructions.borrow().last()?;
        Some(InstructionView::from_parts(last, self.module))
    }

    /// Snapshot the terminator's successor IDs, preserving duplicate CFG
    /// edges. A live unterminated block or a terminator without successors
    /// yields an empty snapshot. An interrupted or retired block returns the
    /// same admission errors as [`Self::instructions`].
    ///
    /// The iterator owns the IDs. Resolve a saved ID again to obtain its
    /// current block view.
    pub fn successors(
        &self,
    ) -> IrResult<
        impl ExactSizeIterator<Item = BlockId<Dyn, B>>
        + DoubleEndedIterator
        + FusedIterator
        + use<'ctx, R, Term, B, Params, C>,
    > {
        let successors = self
            .terminator()?
            .as_ref()
            .map(crate::cfg::instruction_successor_ids)
            .unwrap_or_default();
        let tag = self.module.id();
        Ok(successors
            .into_iter()
            .map(move |slot| BlockId::<Dyn, B>::from_raw(tag, slot)))
    }

    /// Retire only matches that observed a changed link. Comparing the
    /// current links at application time alone would miss an edit followed
    /// by its inverse. Ordinary construction never requests a match.
    fn invalidate_neighbours(&self, list: &KeyedList<ValueSlot>, id: ValueSlot) {
        if self.data().placement_observed.get() {
            self.invalidate_adjacent(list.prev(id));
            self.invalidate_adjacent(list.next(id));
        }
    }

    fn invalidate_adjacent(&self, slot: Option<ValueSlot>) {
        if let Some(slot) = slot
            && let ValueKindData::Instruction(inst) = &self.module.value_data(slot).kind
        {
            inst.invalidate_neighbours();
        }
    }

    /// Whether a list write changes the declared prefix. The block may
    /// contain an ordinary instruction followed by a PHI during construction.
    /// Search only the established typed prefix and its immediate boundary.
    fn alters_parameter_prefix(
        data: &BasicBlockData,
        list: &KeyedList<ValueSlot>,
        anchor: ValueSlot,
        boundary_is_phi: impl FnOnce() -> bool,
    ) -> bool {
        let Some(count) = data.typed_parameter_count() else {
            return false;
        };
        let mut members = list.iter();
        members.by_ref().take(count).any(|member| member == anchor)
            || (members.next() == Some(anchor) && boundary_is_phi())
    }

    /// Append an instruction under the same guard as its use-list updates.
    pub(super) fn append_instruction(&self, edit: &PendingSemanticEdit<'_>, instr: ValueSlot)
    where
        C: CanMutate,
    {
        let data = edit.block(self.id);
        let mut list = data.instructions.write(edit);
        if data.placement_observed.get() {
            self.invalidate_adjacent(list.last());
        }
        if data.typed_parameter_count() == Some(list.len()) && is_phi(edit, instr) {
            data.retire_parameters(edit);
        }
        list.push_back(instr);
    }

    /// Remove `instr` from this block's instruction list. Returns
    /// `true` if the id was present and removed, `false` if the
    /// block did not contain it. Crate-internal: only the mutation
    /// API ([`Instruction::erase_from_parent`](crate::Instruction))
    /// reaches for this.
    ///
    /// Mirrors LLVM's `BasicBlock::getInstList().remove(I)`
    /// (`lib/IR/BasicBlock.cpp`), in constant time as its unlinking is.
    pub(super) fn remove_instruction(
        &self,
        edit: &PendingSemanticEdit<'_>,
        instr: ValueSlot,
    ) -> bool
    where
        C: CanMutate,
    {
        let data = edit.block(self.id);
        let mut list = data.instructions.write(edit);
        let affects_parameters = Self::alters_parameter_prefix(data, &list, instr, || {
            list.next(instr).is_some_and(|next| is_phi(edit, next))
        });
        self.invalidate_neighbours(&list, instr);
        let removed = list.remove(instr);
        if removed && affects_parameters {
            data.retire_parameters(edit);
        }
        removed
    }

    /// Insert `instr` immediately before `before` in this block's
    /// instruction list. Errors with [`BlockError::AnchorNotInBlock`] if
    /// `before` is not present in this block. Crate-internal: lifecycle
    /// primitives in [`crate::instruction`] reach for this.
    ///
    /// Mirrors `BasicBlock::getInstList().insert(before, I)`
    /// (`lib/IR/BasicBlock.cpp`).
    pub(super) fn insert_instruction_before(
        &self,
        edit: &PendingSemanticEdit<'_>,
        instr: ValueSlot,
        before: ValueSlot,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        let data = edit.block(self.id);
        let mut list = data.instructions.write(edit);
        let affects_parameters =
            Self::alters_parameter_prefix(data, &list, before, || is_phi(edit, instr));
        if list.insert_before(before, instr) {
            if affects_parameters {
                data.retire_parameters(edit);
            }
            self.invalidate_neighbours(&list, instr);
            Ok(())
        } else {
            Err(BlockError::AnchorNotInBlock.into())
        }
    }

    /// Insert `instr` immediately after `after` in this block's
    /// instruction list. Errors with [`BlockError::AnchorNotInBlock`] if
    /// `after` is not present in this block.
    pub(super) fn insert_instruction_after(
        &self,
        edit: &PendingSemanticEdit<'_>,
        instr: ValueSlot,
        after: ValueSlot,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        let data = edit.block(self.id);
        let mut list = data.instructions.write(edit);
        let affects_parameters = data.typed_parameter_count().is_some_and(|count| {
            list.iter()
                .take(count)
                .position(|slot| slot == after)
                .is_some_and(|index| index + 1 < count || is_phi(edit, instr))
        });
        if list.insert_after(after, instr) {
            if affects_parameters {
                data.retire_parameters(edit);
            }
            self.invalidate_neighbours(&list, instr);
            Ok(())
        } else {
            Err(BlockError::AnchorNotInBlock.into())
        }
    }

    /// Insert `id` after the block's existing leading phis and before its
    /// first non-phi instruction. Keeps the "phis grouped at the top"
    /// invariant a construction-time fact instead of a verifier-time one:
    /// the IR builder routes every phi through here, so a phi built while
    /// the cursor sits past a non-phi still lands at the phi head. Mirrors
    /// the placement `IRBuilder::SetInsertPoint(&BB.getFirstNonPHI())`
    /// gives phis in `llvm/lib/IR/IRBuilder.cpp`.
    pub(crate) fn insert_instruction_at_phi_head(
        &self,
        edit: &PendingSemanticEdit<'_>,
        id: ValueSlot,
    ) where
        C: CanMutate,
    {
        let data = edit.block(self.id);
        data.retire_parameters(edit);
        let mut list = data.instructions.write(edit);
        // The first instruction that is not a phi; the walk costs the
        // leading phis, as `getFirstNonPHI` does.
        let first_non_phi = list.iter().find(|iid| {
            !matches!(
                &edit.core().context().value_data(*iid).kind,
                ValueKindData::Instruction(i)
                    if matches!(i.kind, InstructionKindData::Phi(_))
            )
        });
        match first_non_phi {
            Some(anchor) => {
                list.insert_before(anchor, id);
            }
            None => list.push_back(id),
        }
        self.invalidate_neighbours(&list, id);
    }

    /// Prepend a phi before any existing phis, as in PromoteMem2Reg::QueuePhiNode.
    pub(super) fn prepend_phi(&self, edit: &PendingSemanticEdit<'_>, id: ValueSlot)
    where
        C: CanMutate,
    {
        let data = edit.block(self.id);
        data.retire_parameters(edit);
        let mut instructions = data.instructions.write(edit);
        let first = instructions.iter().next();
        if let Some(first) = first {
            instructions.insert_before(first, id);
            self.invalidate_neighbours(&instructions, id);
        } else {
            instructions.push_back(id);
        }
    }

    /// Record the declared branch-argument interpretation before completing
    /// the same publication that linked the original head PHIs.
    #[inline]
    pub(super) fn set_parameters(&self, edit: &PendingSemanticEdit<'_>, state: ParameterState)
    where
        C: CanMutate,
    {
        edit.block(self.id).parameters.set(edit, state);
    }
}

fn is_phi(edit: &PendingSemanticEdit<'_>, slot: ValueSlot) -> bool {
    matches!(&edit.core().context().value_data(slot).kind,
        ValueKindData::Instruction(inst) if matches!(inst.kind, InstructionKindData::Phi(_)))
}

impl PendingSemanticEdit<'_> {
    /// The caller has admitted an existing destination or just created it
    /// in this edit. A second public admission would see an active writer.
    fn block(&self, id: ValueSlot) -> &BasicBlockData {
        match &self.core().context().value_data(id).kind {
            ValueKindData::BasicBlock(block) => block,
            _ => unreachable!("the destination was admitted as a basic block"),
        }
    }
}

// --------------------------------------------------------------------------
// Block parameters (the block-argument authoring model)
// --------------------------------------------------------------------------

/// Borrow a block's storage payload straight from the arena, given its slot.
///
/// The slot comes from a resolved [`BasicBlockLabel`] or its function's
/// own list of blocks. Both have the same invariant
/// [`BasicBlock::data`] relies on.
fn block_data<'ctx, B: ModuleBrand>(
    module: ModuleRef<'ctx, B, impl Capability>,
    block: ValueSlot,
) -> &'ctx BasicBlockData {
    match &module.module().context().value_data(block).kind {
        ValueKindData::BasicBlock(data) => data,
        _ => unreachable!("branch-target invariant: a resolved label names a basic block"),
    }
}

/// The function owns these block slots. No iterator or borrow escapes
/// this call, so reading the lengths does not need a snapshot.
pub(super) fn count_instructions<B: ModuleBrand>(
    function: FunctionValue<'_, Dyn, B, impl Capability>,
) -> usize {
    let module = function.module;
    function
        .data()
        .basic_blocks
        .borrow()
        .iter()
        .map(|slot| block_data(module, slot).instructions.borrow().len())
        .sum()
}

/// Visit linked instruction slots in program order. The enclosing operation
/// has admitted a coherent function. Keep the raw list borrows inside the
/// visit, and use only internal callbacks that cannot edit the module.
pub(super) fn visit_stored_instruction_slots<B: ModuleBrand>(
    function: FunctionValue<'_, Dyn, B, impl Capability>,
    mut visit: impl FnMut(ValueSlot),
) {
    let module = function.module;
    for block in function.data().basic_blocks.borrow().iter() {
        let data = block_data(module, block);
        data.instructions.borrow().iter().for_each(&mut visit);
    }
}

/// A leading PHI resolved during the scan. Keep the type and payload
/// together so seeding never has to look up or classify the result again.
pub(super) struct ParameterPhi<'ctx> {
    pub(super) id: ValueSlot,
    pub(super) ty: TypeSlot,
    pub(super) payload: &'ctx super::instr_types::PhiData,
}

/// The leading head-phis of `block` in
/// declaration order.
///
/// Scans from the block top and stops at the first non-phi — phis are grouped
/// at the head (an invariant `insert_instruction_at_phi_head` keeps at
/// construction time and the verifier re-checks), so the leading run of phis
/// *is* the parameter list.
///
/// Single source of truth for "how many parameters does this block have":
/// shared by the block-argument seeding path
/// (`IrBuilder::admit_edge`) and by [`require_no_block_parameters`],
/// so the arity a `_with_args` builder checks against and the arity a plain
/// branch is rejected for cannot drift apart.
pub(crate) fn block_parameter_phis<'ctx, B: ModuleBrand>(
    module: ModuleRef<'ctx, B>,
    block: ValueSlot,
) -> Vec<ParameterPhi<'ctx>> {
    let context = module.module().context();
    let instructions = block_data(module, block).instructions.borrow();
    let mut params = Vec::new();
    for id in instructions.iter() {
        let data = context.value_data(id);
        let ValueKindData::Instruction(inst) = &data.kind else {
            continue;
        };
        let InstructionKindData::Phi(payload) = &inst.kind else {
            break;
        };
        params.push(ParameterPhi {
            id,
            ty: data.ty,
            payload,
        });
    }
    params
}

/// Reject an edge that carries **no** block arguments into a block created
/// *with* block parameters.
///
/// This is the guard on the plain terminator builders — `br`,
/// `cond_br`, `switch`/`switch_dyn`'s default target and
/// [`SwitchInst::add_case`](crate::SwitchInst::add_case), both edges of every
/// `invoke*`, `callbr*`'s default and indirect destinations, and
/// [`IndirectBrInst::add_destination`](crate::IndirectBrInst::add_destination).
/// Branching
/// into a parameterised block without arguments adds no incomings, so the
/// target's parameter-phis stay one entry short — an incomplete phi that used
/// to surface only at [`Module::verify`](crate::Module::verify), through the
/// shared `check_phi` count guard. The caller must use the argument-carrying
/// builder for that edge instead.
///
/// Reports the same [`IrError::PhiArgArityMismatch`] the `_with_args` builders
/// already produce for a wrong argument count, so one wrong count reads the
/// same wherever it is caught.
///
/// **Hot path.** Every unconditional branch in every program reaches here, and
/// the overwhelming majority target param-less blocks. The declared-parameter
/// [`Cell`] read is the early-out: only a block that was *created* with
/// parameters walks its instruction list, and only to name the arity in the
/// error. A parsed `.ll` block, an auto-SSA block mid-Braun-construction, and a
/// pass-created block all leave on the first line even when they carry leading
/// phis — those phis are not block parameters and their incomings arrive
/// through their own checked paths.
pub(crate) fn require_no_block_parameters<'ctx, B: ModuleBrand>(
    module: ModuleRef<'ctx, B>,
    target: ValueSlot,
) -> IrResult<()> {
    if !block_data(module, target)
        .parameters
        .get()
        .seeds_arguments()
    {
        return Ok(());
    }
    // The parameters are the leading head-phis, not the recorded count: if a
    // pass has since erased them there is nothing left to seed, and rejecting
    // with `expected: 0` would be a nonsense diagnostic.
    let expected = block_parameter_phis(module, target).len();
    if expected == 0 {
        return Ok(());
    }
    Err(IrError::PhiArgArityMismatch { expected, got: 0 })
}

// --------------------------------------------------------------------------
// Splice helpers (T1)
// --------------------------------------------------------------------------

impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> BasicBlock<'ctx, R, Term, B, Params, C>
{
    /// Move every instruction from `self` into `dest`, appending at the
    /// end. After the call, `self` is empty and every moved instruction's
    /// `parent` field has been re-pointed at `dest`. Mirrors
    /// `BasicBlock::splice` in `lib/IR/BasicBlock.cpp`.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignLayoutToken`] if `key` is another module's, and
    /// [`IrError::ForeignValueId`] if `dest` is. Appending a nonempty
    /// list past a terminator returns [`crate::BuilderError::PositionAfterTerminator`].
    pub fn splice_into<R2: ReturnMarker, S2: BlockTerminationState>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        dest: BasicBlock<'ctx, R2, S2, B>,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        key.admit(self.module.id())?;
        let own = self.module.proven_mutable();
        // Boundary: the caller's destination block, admitted against this
        // block's module before either block is read or drained.
        let dest_id = dest.to_erased().slot_in(self.module.id())?;
        self.module.require_live(self.id)?;
        let source_fn_id = self.parent_id();
        let dest_fn_id = dest.parent_id();
        let rehome_names = source_fn_id != dest_fn_id;
        if self.id == dest_id || self.data().instructions.borrow().is_empty() {
            return Ok(());
        }
        if dest.terminator_slot().is_some() {
            return Err(crate::BuilderError::PositionAfterTerminator.into());
        }
        let names = if rehome_names && let Some(dest_fn_id) = dest_fn_id {
            let dest_fn = FunctionValue::<Dyn, B>::from_parts_unchecked(dest_fn_id, own);
            let requested: Vec<_> = self
                .stored_instructions()
                .map(|instruction| instruction.name().unwrap_or_default())
                .collect();
            dest_fn
                .data()
                .symbol_table
                .prepare_local_names(requested.iter().map(String::as_str))?
        } else {
            Vec::new()
        };
        let edit = key.publication_authority().begin_semantic_edit()?;
        let drained: Vec<ValueSlot> = {
            let data = edit.block(self.id);
            if data.typed_parameter_count().is_some_and(|count| count != 0) {
                data.retire_parameters(&edit);
            }
            let mut src = data.instructions.write(&edit);
            core::mem::take(&mut *src).to_vec()
        };
        if rehome_names && let Some(source_fn_id) = source_fn_id {
            let source_fn = FunctionValue::<Dyn, B>::from_parts_unchecked(source_fn_id, own);
            for id in &drained {
                source_fn.remove_local_value_name(&edit, *id);
            }
        }
        {
            let data = edit.block(dest_id);
            let mut dst = data.instructions.write(&edit);
            if data.typed_parameter_count() == Some(dst.len())
                && drained.first().is_some_and(|&first| is_phi(&edit, first))
            {
                data.retire_parameters(&edit);
            }
            dest.invalidate_adjacent(dst.last());
            dst.extend(drained.iter().copied());
        }
        for id in &drained {
            edit.attach_instruction(*id, dest_id);
        }
        for (name, &id) in names.into_iter().zip(&drained) {
            name.publish(&edit, id);
        }
        edit.complete();
        Ok(())
    }

    /// The terminator's slot, or `None` when the block is empty or its last
    /// instruction is not a terminator. Ports `BasicBlock::getTerminator`.
    pub(super) fn terminator_slot(&self) -> Option<ValueSlot> {
        let last = self.data().instructions.borrow().last()?;
        match &self.module.value_data(last).kind {
            ValueKindData::Instruction(data) if data.kind.is_terminator() => Some(last),
            _ => None,
        }
    }

    /// Where `instruction` sits in this block's list. The split routines take
    /// an [`InstructionView`], which can name an instruction of any block;
    /// upstream takes an iterator into this block's own list, so it has no
    /// counterpart to this refusal.
    fn split_point(&self, instruction: ValueSlot) -> IrResult<ValueSlot> {
        if self.data().instructions.borrow().contains(instruction) {
            Ok(instruction)
        } else {
            Err(BlockError::SplitPointNotInBlock.into())
        }
    }

    /// The parent function, whose block list holds this block. Upstream's
    /// `BasicBlock::Create` accepts a null parent and makes a parentless
    /// block; llvmkit refuses to split an orphan instead.
    fn parent_holding_this(&self) -> IrResult<FunctionValue<'ctx, R, B>>
    where
        C: CanMutate,
    {
        let parent_fn_id = self.parent_id().ok_or(BlockError::SplitOrphanBlock)?;
        let parent_fn = FunctionValue::<'ctx, R, B>::from_parts_unchecked(
            parent_fn_id,
            self.module.proven_mutable(),
        );
        if parent_fn.data().basic_blocks.borrow().contains(self.id) {
            Ok(parent_fn)
        } else {
            // The parent was read off this block, so its list lacking the
            // block is a block list out of step with its parents.
            Err(BlockError::ParentListMissingBlock.into())
        }
    }

    /// Ports `BasicBlock::replacePhiUsesWith`: every incoming entry of this
    /// block's leading phis that names `old` names `new` instead
    /// (`PHINode::replaceIncomingBlockWith`). A phi's incoming blocks are not
    /// `Use`s upstream or here, so no use list changes.
    fn replace_phi_uses_with(&self, edit: &PendingSemanticEdit<'_>, old: ValueSlot, new: ValueSlot)
    where
        C: CanMutate,
    {
        // N.B. This might not be a complete BasicBlock, so don't assume
        // that it ends with a non-phi instruction.
        for instruction in self.instruction_ids() {
            let ValueKindData::Instruction(data) =
                &edit.core().context().value_data(instruction).kind
            else {
                break;
            };
            let InstructionKindData::Phi(phi) = &data.kind else {
                break;
            };
            for incoming in phi.incoming.write(edit).iter_mut() {
                if incoming.1 == old && old != new {
                    data.invalidate_match();
                    incoming.1 = new;
                }
            }
        }
    }

    /// Ports `BasicBlock::replaceSuccessorsPhiUsesWith(Old, New)`: the phi
    /// rewrite, applied to each successor of this block's terminator,
    /// duplicate edges included.
    fn replace_successors_phi_uses_with(
        &self,
        edit: &PendingSemanticEdit<'_>,
        old: ValueSlot,
        new: ValueSlot,
    ) where
        C: CanMutate,
    {
        let Some(terminator) = self.terminator_slot() else {
            // Cope with being called on a BasicBlock that doesn't have a
            // terminator yet.
            return;
        };
        let ValueKindData::Instruction(data) = &self.module.value_data(terminator).kind else {
            return;
        };
        for successor in crate::cfg::kind_successor_ids(&data.kind) {
            BasicBlock::<'ctx, Dyn, Terminated, B, BlockParamsDyn, C>::from_parts(
                successor,
                self.module,
                self.ty,
            )
            .replace_phi_uses_with(edit, old, new);
        }
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, Params: BlockParams, C: Capability>
    BasicBlock<'ctx, R, Terminated, B, Params, C>
{
    /// Split this block in two at `before` and return the new block.
    ///
    /// Ports `BasicBlock::splitBasicBlock` (`lib/IR/BasicBlock.cpp`) with
    /// `Before = false`; [`split_before`](Self::split_before) is the
    /// `Before = true` form. A block named `name` is created right after this
    /// one, `before` and every instruction after it move into it, this block
    /// gains `br label %name` carrying `before`'s location without its atom,
    /// and the phis of the moved terminator's successors are rewritten to name
    /// the new block. Both blocks end in a terminator afterwards.
    ///
    /// The debug records attached ahead of `before` stay in this block, ahead
    /// of the new branch. `splitBasicBlock` splices from an iterator whose head
    /// bit is clear, which leaves them behind for the branch to adopt.
    ///
    /// `before` may be a view of any capability: naming the split point is not
    /// mutating it, and it is admitted against this block's module. The block
    /// split is the mutation, so it must [`CanMutate`].
    ///
    /// # Errors
    ///
    /// Every refusal happens before anything is created, moved or rewritten:
    ///
    /// - [`IrError::ForeignLayoutToken`] if `key` is another module's.
    /// - [`IrError::ForeignValueId`] if `before` belongs to another module.
    /// - [`BlockError`] (inside [`IrError::Block`]) if this block has no
    ///   terminator (upstream's `assert(getTerminator())`; a `Terminated` handle is not
    ///   proof on its own, because [`FunctionValue::basic_blocks`] hands one
    ///   out for every block), if `before` is not one of its instructions, or
    ///   if this block has no parent function or is missing from its block
    ///   list.
    pub fn split_at<Name, C2>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        before: &InstructionView<'ctx, B, C2>,
        name: Name,
    ) -> IrResult<BasicBlock<'ctx, R, Terminated, B>>
    where
        Name: Into<String>,
        C: CanMutate,
        C2: Capability,
    {
        let (block, edit) = self.split_at_in(key, before, name, None)?;
        edit.complete();
        Ok(block)
    }

    /// Leave publication open until the caller has recorded the split in
    /// its CFG update log. Both callers hold this owner's layout authority.
    pub(super) fn split_at_in<C2>(
        self,
        layout: &mut LayoutToken<'ctx, B>,
        before: &InstructionView<'ctx, B, C2>,
        name: impl Into<String>,
        writer_revision: Option<&Cell<u64>>,
    ) -> IrResult<(
        BasicBlock<'ctx, R, Terminated, B>,
        PendingSemanticEdit<'ctx>,
    )>
    where
        C: CanMutate,
        C2: Capability,
    {
        layout.admit(self.module.id())?;
        let name = name.into();
        self.module.require_live(self.id)?;
        let own = self.module.proven_mutable();
        // Boundary: the caller's split point, admitted before the block is
        // read or a new block created.
        let split_id = before.slot_in(self.module.id())?;
        // assert(getTerminator() && "Can't use splitBasicBlock on degenerate BB!");
        if self.terminator_slot().is_none() {
            return Err(BlockError::DegenerateSplit {
                split: BlockSplit::At,
            }
            .into());
        }
        // assert(I != InstList.end() && "Trying to get me to create degenerate
        // basic block!"): an `InstructionView` always names an instruction.
        let split_point = self.split_point(split_id)?;
        let parent_fn = self.parent_holding_this()?;
        // DebugLoc Loc = I->getStableDebugLoc(); if (Loc) Loc = Loc->getWithoutAtom();
        // The source is in this owner. If removing the atom creates a
        // metadata node it belongs to the same publication as the splice.
        let name = parent_fn.data().symbol_table.prepare_local_name(&name)?;
        // Removing the atom can itself publish a fresh metadata node.
        let edit = layout
            .publication_authority()
            .begin_publication(writer_revision)?;
        let location = split_point_location(&edit, before);

        // BasicBlock *New = BasicBlock::Create(getContext(), BBName, getParent(),
        //                                      this->getNextNode());
        let new_block = parent_fn.insert_basic_block_unchecked(
            &edit,
            crate::function::BlockPlacement::After(self.id),
            name,
        );
        // Internal: the block was minted in this module just above.
        let new_id = new_block.slot_trusting_same_module();

        // New->splice(New->end(), this, I, end());
        let suffix: Vec<ValueSlot> = {
            let data = edit.block(self.id);
            let mut source = data.instructions.write(&edit);
            if Self::alters_parameter_prefix(data, &source, split_point, || false) {
                data.retire_parameters(&edit);
            }
            source.split_off_from(split_point)
        };
        edit.block(new_id)
            .instructions
            .write(&edit)
            .extend(suffix.iter().copied());
        for id in &suffix {
            edit.attach_instruction(*id, new_id);
        }

        // BranchInst *BI = BranchInst::Create(New, this);
        // Same-module block: the block being split, re-minted in its own module.
        let (_, branch) = IrBuilder::new_for::<R>(layout)
            .position_at_end_trusting_same_module(
                BasicBlock::<'ctx, R, Unterminated, B>::from_parts(self.id, own, self.ty),
            )
            .br_to_slot_in(new_id, &edit);
        // The splice left `I`'s records at this block's end, and inserting the
        // branch there adopts them (`Instruction::insertBefore`).
        // Internal: the branch was minted in this module just above.
        absorb_debug_records(
            &edit,
            split_id,
            branch.slot_trusting_same_module(),
            DebugRecordPlacement::After,
        );
        // BI->setDebugLoc(Loc);
        edit.set_split_branch_location(branch.slot_trusting_same_module(), location);

        // New->replaceSuccessorsPhiUsesWith(this, New);
        new_block.replace_successors_phi_uses_with(&edit, self.id, new_id);
        Ok((new_block.retag_termination::<Terminated>(), edit))
    }

    /// Split this block in two before `before` and return the new block, which
    /// comes first.
    ///
    /// Ports `BasicBlock::splitBasicBlockBefore` (`lib/IR/BasicBlock.cpp`), the
    /// `Before = true` form of `splitBasicBlock`. A block named `name` is
    /// created right before this one and every instruction ahead of `before`
    /// moves into it. Each predecessor's terminator is retargeted to it, this
    /// block's phis name it in place of each predecessor, and it ends in a
    /// branch to this block carrying `before`'s location without its atom. Both
    /// blocks end in a terminator afterwards.
    ///
    /// The debug records attached ahead of `before` move into the new block,
    /// ahead of its branch: the splice ends at `before` with its tail bit
    /// clear, which carries them along for the branch to adopt.
    ///
    /// # Errors
    ///
    /// Every refusal happens before anything is created, moved or retargeted:
    ///
    /// - [`IrError::ForeignLayoutToken`] if `key` is another module's.
    /// - [`IrError::ForeignValueId`] if `before` belongs to another module.
    /// - [`BlockError`] (inside [`IrError::Block`]) if this block has no
    ///   terminator (upstream's `assert(getTerminator())`, which a `Terminated` handle does
    ///   not prove on its own), if `before` is not one of its instructions, if
    ///   `before` is a phi and this block does not have exactly one predecessor
    ///   edge (upstream's `assert(!isa<PHINode>(*I) || getSinglePredecessor())`),
    ///   or if this block has no parent function or is missing from its block
    ///   list.
    ///
    /// `before` may be a view of any capability, and the block must
    /// [`CanMutate`], as on [`split_at`](Self::split_at).
    pub fn split_before<Name, C2>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        before: &InstructionView<'ctx, B, C2>,
        name: Name,
    ) -> IrResult<BasicBlock<'ctx, R, Terminated, B>>
    where
        Name: Into<String>,
        C: CanMutate,
        C2: Capability,
    {
        key.admit(self.module.id())?;
        let name = name.into();
        self.module.require_live(self.id)?;
        let own = self.module.proven_mutable();
        // Boundary: the caller's split point, admitted before the block is
        // read or a new block created.
        let split_id = before.slot_in(self.module.id())?;
        // assert(getTerminator() && "Can't use splitBasicBlockBefore on degenerate BB!");
        if self.terminator_slot().is_none() {
            return Err(BlockError::DegenerateSplit {
                split: BlockSplit::Before,
            }
            .into());
        }
        // assert(I != InstList.end() && "Trying to get me to create degenerate
        // basic block!"): an `InstructionView` always names an instruction.
        let split_point = self.split_point(split_id)?;
        // assert((!isa<PHINode>(*I) || getSinglePredecessor()) &&
        //        "cannot split on multi incoming phis");
        let split_point_is_phi = matches!(
            &self.module.value_data(split_id).kind,
            ValueKindData::Instruction(data) if matches!(data.kind, InstructionKindData::Phi(_))
        );
        if split_point_is_phi && crate::cfg::single_predecessor(self.to_erased()).is_none() {
            return Err(BlockError::SplitBeforeMultiIncomingPhis.into());
        }
        let parent_fn = self.parent_holding_this()?;
        // DebugLoc Loc = I->getDebugLoc(); if (Loc) Loc = Loc->getWithoutAtom();
        let name = parent_fn.data().symbol_table.prepare_local_name(&name)?;
        // Removing the atom can itself publish a fresh metadata node.
        let edit = key.publication_authority().begin_semantic_edit()?;
        let location = split_point_location(&edit, before);

        // BasicBlock *New = BasicBlock::Create(getContext(), BBName, getParent(), this);
        let new_block = parent_fn.insert_basic_block_unchecked(
            &edit,
            crate::function::BlockPlacement::Before(self.id),
            name,
        );
        // Internal: the block was minted in this module just above.
        let new_id = new_block.slot_trusting_same_module();

        // New->splice(New->end(), this, begin(), I);
        let prefix: Vec<ValueSlot> = edit
            .block(self.id)
            .instructions
            .write(&edit)
            .take_before(split_point);
        if !prefix.is_empty() {
            let data = edit.block(self.id);
            if data
                .typed_parameter_count()
                .is_some_and(|arity| arity != 0 || split_point_is_phi)
            {
                data.retire_parameters(&edit);
            }
            self.invalidate_adjacent(Some(split_point));
        }
        edit.block(new_id)
            .instructions
            .write(&edit)
            .extend(prefix.iter().copied());
        for id in &prefix {
            edit.attach_instruction(*id, new_id);
        }

        // SmallVector<BasicBlock *, 4> Predecessors(predecessors(this));
        let predecessors = crate::cfg::block_predecessors(self.to_erased());
        for predecessor in predecessors {
            // Instruction *TI = Pred->getTerminator();
            let predecessor_block =
                BasicBlock::<'ctx, Dyn, Terminated, B>::from_parts(predecessor, own, self.ty);
            // A predecessor is found through a terminator that uses this block,
            // so it has one unless instructions follow that terminator. Upstream
            // would dereference a null `TI` there; llvmkit leaves such a
            // malformed predecessor alone rather than crash.
            let Some(terminator) = predecessor_block.terminator_slot() else {
                continue;
            };
            // TI->replaceSuccessorWith(this, New);
            if let ValueKindData::Instruction(data) = &self.module.value_data(terminator).kind {
                crate::cfg::replace_successor_with(&edit, data, self.id, new_id);
            }
            crate::cfg::sync_block_uses(&edit, terminator, self.id);
            crate::cfg::sync_block_uses(&edit, terminator, new_id);
            // this->replacePhiUsesWith(Pred, New);
            self.replace_phi_uses_with(&edit, predecessor, new_id);
        }

        // BranchInst *BI = BranchInst::Create(this, New);
        // Same-module block: `new_block` was created in the token's module above.
        let (_, branch) = IrBuilder::new_for::<R>(key)
            .position_at_end_trusting_same_module(new_block)
            .br_to_slot_in(self.id, &edit);
        // The splice moved `I`'s records to the new block's end, and inserting
        // the branch there adopts them (`Instruction::insertBefore`).
        // Internal: the branch was minted in this module just above.
        absorb_debug_records(
            &edit,
            split_id,
            branch.slot_trusting_same_module(),
            DebugRecordPlacement::After,
        );
        // BI->setDebugLoc(Loc);
        edit.set_split_branch_location(branch.slot_trusting_same_module(), location);
        edit.complete();
        Ok(BasicBlock::from_parts(new_id, own, self.ty))
    }
}

/// `I->getStableDebugLoc()` followed by `Loc->getWithoutAtom()`, in stored form.
///
/// `Instruction::getStableDebugLoc` returns `getDebugLoc()`
/// (`lib/IR/Instruction.cpp`), which llvmkit keeps as the `!dbg` attachment.
/// `DILocation::getWithoutAtom` returns the location itself when its
/// `atomGroup` and `atomRank` are both zero, and otherwise the uniqued location
/// with the same `line`, `column`, `scope`, `inlinedAt` and `isImplicitCode`
/// and no atom. A `!dbg` attachment that is not a `DILocation` node has no atom
/// to drop and is kept as it is.
fn split_point_location<B: ModuleBrand, C: Capability>(
    edit: &PendingSemanticEdit<'_>,
    split_point: &InstructionView<'_, B, C>,
) -> Option<MetadataId<StoredBrand>> {
    let location = split_point
        .metadata_stored()
        .get(&MetadataAttachmentKind::Dbg)?;
    let store = edit.core().metadata_store();
    let Some(MetadataKind::Specialized(node)) = store.get(location.slot_trusting_same_module())
    else {
        return Some(location);
    };
    if node.kind() != SpecializedMetadataKind::DiLocation
        || !node.fields().iter().any(is_nonzero_atom_field)
    {
        return Some(location);
    }
    let without_atom = SpecializedMetadataNode::new(SpecializedMetadataKind::DiLocation)
        .with_fields(
            node.fields()
                .iter()
                .filter(|field| !is_atom_field(field))
                .cloned(),
        );
    drop(store);
    Some(edit.push_specialized(without_atom))
}

/// Whether `field` is one of `DILocation`'s two atom fields.
fn is_atom_field<B: ModuleBrand>(field: &MetadataField<B>) -> bool {
    matches!(field.name(), "atomGroup" | "atomRank")
}

/// Whether `field` is an atom field holding a non-zero value, the condition
/// under which `DILocation::getWithoutAtom` builds a new location.
fn is_nonzero_atom_field<B: ModuleBrand>(field: &MetadataField<B>) -> bool {
    is_atom_field(field) && !matches!(field.value(), MetadataFieldValue::Integer(0))
}

impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> sealed::Sealed for BasicBlock<'ctx, R, Term, B, Params, C>
{
}
impl<
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand,
    Params: BlockParams,
    C: Capability,
> CapabilityOf for BasicBlock<'_, R, Term, B, Params, C>
{
    type Capability = C;
}
impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> Typed<'ctx, B> for BasicBlock<'ctx, R, Term, B, Params, C>
{
    #[inline]
    fn ty(self) -> Type<'ctx, B, C> {
        self.to_erased().ty()
    }
}
impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> HasName<'ctx, B> for BasicBlock<'ctx, R, Term, B, Params, C>
{
    #[inline]
    fn name(self) -> Option<String> {
        BasicBlock::name(&self)
    }
}
impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: CanMutate,
> SetName<'ctx, B> for BasicBlock<'ctx, R, Term, B, Params, C>
{
    #[inline]
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        BasicBlock::set_name(&self, key, name)
    }
    #[inline]
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        BasicBlock::clear_name(&self, key)
    }
}
impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> HasDebugLoc for BasicBlock<'ctx, R, Term, B, Params, C>
{
    #[inline]
    fn debug_loc(self) -> Option<DebugLoc> {
        self.to_erased().debug_loc()
    }
}

impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> From<BasicBlock<'ctx, R, Term, B, Params, C>> for Value<'ctx, B, C>
{
    #[inline]
    fn from(b: BasicBlock<'ctx, R, Term, B, Params, C>) -> Self {
        b.to_erased()
    }
}

// Erased narrowing: a `Value` that is a basic block lands in the
// parameter-erased [`BlockParamsDyn`] label. This is the non-leak point —
// a label recovered from an untyped `Value` legitimately carries no static
// parameter promise, so `BlockParamsDyn` is the correct marker. The label
// keeps the value's capability.
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Value<'ctx, B, C>>
    for BasicBlockLabel<'ctx, Dyn, B, BlockParamsDyn, C>
{
    type Error = IrError;

    fn try_from(v: Value<'ctx, B, C>) -> IrResult<Self> {
        // The value retains its owner but can outlive erasure.
        let id = v.slot_trusting_same_module();
        let data = v.module.live_value_data(id)?;
        match data.kind {
            ValueKindData::BasicBlock(_) => Ok(Self {
                id,
                module: v.module,
                ty: data.ty,
                _r: PhantomData,
                _params: PhantomData,
            }),
            _ => Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::BasicBlock,
                got: v.category().into(),
            }),
        }
    }
}

impl<
    'ctx,
    R: ReturnMarker,
    Term: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    Params: BlockParams,
    C: Capability,
> core::fmt::Display for BasicBlock<'ctx, R, Term, B, Params, C>
{
    /// Print the basic block including its label and instructions.
    /// Mirrors LLVM's `BasicBlock::print`.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Without an enclosing function, build a one-block slot tracker
        // ad hoc.
        if let Some(parent_id) = self.parent_id() {
            let parent =
                FunctionValue::<'_, Dyn, B, C>::from_parts_unchecked(parent_id, self.module);
            let slots = SlotTracker::for_function(parent);
            // `bool IsEntryBlock = BB->getParent() && BB->isEntryBlock();`
            let is_entry_block = parent
                .stored_entry_block()
                // Internal: `entry` is this block's own function's entry.
                .is_some_and(|entry| {
                    entry.slot_trusting_same_module() == self.slot_trusting_same_module()
                });
            crate::asm_writer::fmt_basic_block(f, self.as_dyn(), &slots, is_entry_block)
        } else {
            // Orphan block: no slot tracker, and `BB->getParent()` is null so
            // `IsEntryBlock` is false — upstream prints the label *and* a
            // predecessors comment, which for a detached block reads
            // `; No predecessors!`.
            let slots = SlotTracker::empty();
            crate::asm_writer::fmt_basic_block(f, self.as_dyn(), &slots, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Linkage;

    /// llvmkit-specific. BasicBlock::splitBasicBlock gets the owner
    /// from the block. Its internal branch builder must use that same
    /// layout, including when invoked by a pass.
    #[test]
    fn split_requires_its_own_layout_before_publication() -> IrResult<()> {
        let mut owned = crate::Module::dynamic("split")?;
        let mut other = crate::Module::dynamic("other")?;
        let mut key = owned.layout_token();
        let module = key.module();
        let id = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let entry = module.resolve(id)?.append_basic_block(&mut key, "entry")?;
        let (block, ret) = IrBuilder::at_end(&mut key, entry)?.ret_void()?;
        assert!(matches!(
            block.split_at_in(&mut other.layout_token(), &ret.as_view(), "new", None),
            Err(IrError::ForeignLayoutToken)
        ));
        assert_eq!(module.instruction_count()?, 1);
        assert_eq!(other.instruction_count()?, 0);
        owned.verify()?;
        other.verify()?;
        Ok(())
    }

    /// Accepts only the parameter-erased label form. Passing a recovered
    /// label here is a compile-time assertion that the erased `TryFrom`
    /// lands in [`BlockParamsDyn`] — the non-leak point of this slice.
    fn assert_dyn_params<'ctx, B: ModuleBrand + 'ctx>(
        _label: BasicBlockLabel<'ctx, Dyn, B, BlockParamsDyn>,
    ) {
    }

    #[test]
    fn erased_block_value_narrows_to_dyn_params_label() {
        let mut m_owner = crate::module_new!("bp-slice1-narrow").expect("fresh module");
        let mut m_layout = m_owner.layout_token();
        let m = m_layout.module();
        let void_ty = m.void_type().as_type();
        let fn_ty = m
            .function_type_no_parameters(void_ty)
            .expect("valid function type");
        let f = m_layout
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)
            .unwrap();
        let bb = m
            .resolve(f)
            .expect("live ID")
            .append_basic_block(&mut m_layout, "entry")
            .expect("append block");

        // A label recovered from an untyped `Value` carries no static
        // parameter promise, so it must land in the `BlockParamsDyn`
        // form (proved at compile time by `assert_dyn_params`).
        let v: Value<'_, _> = bb.to_erased();
        let recovered: BasicBlockLabel<'_, Dyn, _, BlockParamsDyn> = v
            .try_into()
            .expect("a basic-block value narrows to a label");
        assert_eq!(
            recovered.slot_trusting_same_module(),
            bb.slot_trusting_same_module()
        );
        assert_dyn_params(recovered);
    }

    #[test]
    fn label_to_erased_round_trips_to_dyn_params() {
        let mut m_owner = crate::module_new!("bp-slice1-roundtrip").expect("fresh module");
        let mut m_layout = m_owner.layout_token();
        let m = m_layout.module();
        let void_ty = m.void_type().as_type();
        let fn_ty = m
            .function_type_no_parameters(void_ty)
            .expect("valid function type");
        let f = m_layout
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)
            .unwrap();
        let bb = m
            .resolve(f)
            .expect("live ID")
            .append_basic_block(&mut m_layout, "entry")
            .expect("append block");
        let label = bb.label();

        let round: BasicBlockLabel<'_, Dyn, _, BlockParamsDyn> = label
            .to_erased()
            .try_into()
            .expect("a label's value round-trips to a label");
        assert_eq!(
            round.slot_trusting_same_module(),
            label.slot_trusting_same_module()
        );
        assert_dyn_params(round);
    }

    #[test]
    fn non_block_value_is_rejected() {
        let m = crate::module_new!("bp-slice1-reject").expect("fresh module");
        let v = m.i32_type().const_zero().as_erased();
        let narrowed: IrResult<BasicBlockLabel<'_, Dyn, _, BlockParamsDyn>> = v.try_into();
        assert!(
            narrowed.is_err(),
            "a non-block value must not narrow to a label"
        );
    }
}
