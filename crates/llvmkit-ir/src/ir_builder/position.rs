//! Availability at an insertion point protected by a builder's layout loan.

use super::PositionFolder;
use super::{
    BasicBlock, BuilderError, BuilderPositionState, CrateOnly, InsertionPlace, IntValue,
    IntValueId, IntWidth, IntoIntValue, IrBuilder, IrBuilderFolder, IrResult, ModuleBrand,
    ModuleRef, OrdinaryPosition, Positioning, ReadOnly, ReturnMarker, TypeSlotAccess, Value,
    ValueKindData, ValueSlotAccess, ViewIn, state_sealed,
};
use crate::instr_types::Opcode;
use crate::{
    AddrSpace, Capability, DominatorTree, FloatKind, FloatValueId, InstructionView, IsValue,
    PointerValueId,
};
use core::marker::PhantomData;
use std::collections::HashSet;

type Invariant<'point> = PhantomData<fn(&'point ()) -> &'point ()>;

enum Availability {
    Available,
    Unavailable,
    Unknown,
}

/// A real typed ID whose definition is available at one protected position.
#[derive(Clone, Copy, Debug)]
pub struct Available<'point, K> {
    id: K,
    point: Invariant<'point>,
}

impl<K> Available<'_, K> {
    /// Keep the typed ID without retaining its position proof.
    pub fn id(self) -> K {
        self.id
    }
}

/// The temporary insertion state inside `IrBuilder::with_position`.
#[doc(hidden)]
pub struct At<'point, S>(Invariant<'point>, PhantomData<S>);

impl<S: Positioning> state_sealed::Sealed for At<'_, S> {
    type Publication = core::cell::Cell<u64>;

    fn writer_revision(last: &Self::Publication) -> Option<&core::cell::Cell<u64>> {
        Some(last)
    }
}

impl<S: Positioning> BuilderPositionState for At<'_, S> {
    type Place = Self;
    type ViewCapability = ReadOnly;

    fn view_ref<B: ModuleBrand>(
        module: ModuleRef<'_, B>,
        _: CrateOnly,
    ) -> ModuleRef<'_, B, ReadOnly> {
        module.read_only()
    }
}

impl<'point, S: Positioning> Positioning for At<'point, S> {
    type Output<K: Copy> = Available<'point, K>;
    const CHECK_AVAILABILITY: bool = true;

    fn output<K: Copy>(id: K, _: CrateOnly) -> Self::Output<K> {
        Available {
            id,
            point: PhantomData,
        }
    }
}

mod operand {
    pub trait Sealed<'context, W, B, S> {}
}

mod available_id {
    pub trait Sealed {}
}

/// A typed SSA value ID supported by a protected insertion position.
#[doc(hidden)]
pub trait AvailabilityValueId<'context, B: ModuleBrand>:
    ViewIn<'context, B, View<ReadOnly>: IsValue<'context, B, Capability = ReadOnly>>
    + available_id::Sealed
{
}

macro_rules! available_ids {
    ($($id:ident<$marker:ident: $bound:ident>),+ $(,)?) => {$(
        impl<$marker: $bound, B: ModuleBrand> available_id::Sealed for $id<$marker, B> {}
        impl<'context, $marker: $bound, B: ModuleBrand> AvailabilityValueId<'context, B>
            for $id<$marker, B> {}
    )+};
}

available_ids! {
    IntValueId<W: IntWidth>,
    FloatValueId<K: FloatKind>,
    PointerValueId<A: AddrSpace>,
}

/// An integer operand understood by this builder state. Ordinary typed
/// operands use the existing lift. An `Available` operand also establishes
/// availability when its position matches the builder.
pub trait IntoPositionedIntValue<'context, W, B, S>: operand::Sealed<'context, W, B, S>
where
    W: IntWidth,
    B: ModuleBrand,
    S: Positioning,
{
    #[doc(hidden)]
    fn lift<F: IrBuilderFolder<'context, B>, R: ReturnMarker>(
        self,
        builder: &IrBuilder<'_, 'context, B, F, S, R>,
        evidence: CrateOnly,
    ) -> IrResult<IntValue<'context, W, B>>;
}

impl<'context, W: IntWidth, B: ModuleBrand, S, V: IntoIntValue<'context, W, B>>
    operand::Sealed<'context, W, B, S> for V
{
}

impl<'context, W, B, S, V> IntoPositionedIntValue<'context, W, B, S> for V
where
    W: IntWidth,
    B: ModuleBrand,
    S: Positioning,
    V: IntoIntValue<'context, W, B>,
{
    fn lift<F: IrBuilderFolder<'context, B>, R: ReturnMarker>(
        self,
        builder: &IrBuilder<'_, 'context, B, F, S, R>,
        _: CrateOnly,
    ) -> IrResult<IntValue<'context, W, B>> {
        let value = self.into_int_value(builder.mutable_ref())?;
        if S::CHECK_AVAILABILITY {
            builder.require_available(value.as_erased())?;
        }
        Ok(value)
    }
}

impl<'point, 'context, W, B, S> operand::Sealed<'context, W, B, At<'point, S>>
    for Available<'point, IntValueId<W, B>>
where
    W: IntWidth,
    B: ModuleBrand,
{
}

impl<'point, 'context, W, B, S> IntoPositionedIntValue<'context, W, B, At<'point, S>>
    for Available<'point, IntValueId<W, B>>
where
    W: IntWidth,
    B: ModuleBrand,
    S: Positioning,
{
    fn lift<F: IrBuilderFolder<'context, B>, R: ReturnMarker>(
        self,
        builder: &IrBuilder<'_, 'context, B, F, At<'point, S>, R>,
        _: CrateOnly,
    ) -> IrResult<IntValue<'context, W, B>> {
        Ok(IntValueId::resolve_available(self, builder))
    }
}

impl<'context, B, F, S, R> IrBuilder<'_, 'context, B, F, S, R>
where
    B: ModuleBrand,
    F: IrBuilderFolder<'context, B>,
    S: Positioning,
    R: ReturnMarker,
{
    /// Reborrow this builder at its current position. Emission is immediate
    /// and an error preserves earlier successful operations. The protected
    /// position cannot be moved or used to build a terminator.
    pub fn with_position<T, Handler>(&mut self, handler: Handler) -> IrResult<T>
    where
        S: OrdinaryPosition,
        S::Place: InsertionPlace,
        Handler: for<'point, 'loan> FnOnce(
            &mut IrBuilder<'loan, 'context, B, PositionFolder<'loan, F>, At<'point, S>, R>,
        ) -> IrResult<T>,
    {
        self.module.require_coherent()?;
        self.require_ordinary_insertion()?;
        let block = self.positioned_block();
        let block_value = block.to_erased();
        let insert_block = BasicBlock::from_parts(
            block_value.slot_trusting_same_module(),
            self.mutable_ref(),
            block_value.ty().slot_trusting_same_module(),
        );
        let result = handler(&mut IrBuilder {
            module: self.module,
            _key: PhantomData,
            publication: Default::default(),
            insert_block: Some(insert_block),
            insert_before: self.insert_before,
            folder: PositionFolder(&self.folder),
            fmf: self.fmf,
            _state: PhantomData,
        });
        // A callback can catch an unwind after storage was touched and
        // return Ok. Only the owner can attest that publication finished.
        self.module.require_coherent()?;
        result
    }

    pub(super) fn require_ordinary_insertion(&self) -> IrResult<()> {
        let block = self.positioned_block();
        if self.insert_before.is_none()
            && block.terminator().is_some_and(|last| last.is_terminator())
        {
            return Err(BuilderError::PositionAfterTerminator.into());
        }
        let view = |slot| crate::InstructionView::from_parts(slot, self.mutable_ref());
        if self
            .insert_before
            .is_some_and(|anchor| view(anchor).requires_block_prefix())
        {
            return Err(BuilderError::IllegalInsertionPosition.into());
        }
        // LLVM permits a bitcast between musttail and ret. Keep both possible
        // suffixes intact, including a musttail inserted during this loan.
        let mut predecessor = block.instruction_preceding(self.insert_before);
        if let Some(slot) = predecessor
            && view(slot).opcode() == Opcode::BitCast
        {
            predecessor = block.instruction_preceding(Some(slot));
        }
        if predecessor.is_some_and(|slot| view(slot).is_must_tail_call()) {
            return Err(BuilderError::IllegalInsertionPosition.into());
        }
        Ok(())
    }

    pub(super) fn require_available(
        &self,
        value: Value<'context, B, impl Capability>,
    ) -> IrResult<()> {
        match self.availability(value) {
            Availability::Available => Ok(()),
            Availability::Unavailable | Availability::Unknown => {
                Err(BuilderError::OperandUnavailable.into())
            }
        }
    }

    pub(super) fn admit_fold_availability(
        &self,
        value: Value<'context, B, impl Capability>,
    ) -> IrResult<()> {
        match self.availability(value) {
            Availability::Available => Ok(()),
            // Ordinary construction admits forward operands and leaves
            // unchecked cross-block uses to the verifier. Keep the folder's
            // chosen value when we lack evidence either way.
            Availability::Unknown if !S::CHECK_AVAILABILITY => Ok(()),
            Availability::Unknown | Availability::Unavailable => {
                Err(BuilderError::OperandUnavailable.into())
            }
        }
    }

    fn availability(&self, value: Value<'context, B, impl Capability>) -> Availability {
        let slot = value.slot_trusting_same_module();
        let block = self.positioned_block();
        match &self.module.context().value_data(slot).kind {
            ValueKindData::Constant(data) => {
                // Incomplete construction may carry parser sentinels, but
                // neither a sentinel nor a constant using one proves availability.
                if data
                    .walk(self.module, slot, &mut HashSet::new(), |_, _| Ok(()))
                    .is_ok()
                {
                    Availability::Available
                } else {
                    Availability::Unknown
                }
            }
            ValueKindData::Function(_)
            | ValueKindData::GlobalVariable(_)
            | ValueKindData::GlobalAlias(_)
            | ValueKindData::GlobalIfunc(_) => Availability::Available,
            ValueKindData::Argument { parent_fn, .. } if block.parent_id() == Some(*parent_fn) => {
                Availability::Available
            }
            ValueKindData::Instruction(instruction) => {
                let Some(parent) = instruction.parent.get() else {
                    return Availability::Unavailable;
                };
                if parent == block.slot_trusting_same_module() {
                    if !instruction.kind.is_terminator()
                        && block.contains_instruction_before(slot, self.insert_before)
                    {
                        Availability::Available
                    } else {
                        Availability::Unavailable
                    }
                } else {
                    self.cross_block_availability(
                        InstructionView::from_parts(slot, value.module),
                        parent,
                    )
                }
            }
            _ => Availability::Unavailable,
        }
    }

    #[cold]
    fn cross_block_availability(
        &self,
        definition: InstructionView<'context, B, impl Capability>,
        parent: super::ValueSlot,
    ) -> Availability {
        let target = self.positioned_block();
        let Some(function) = target.parent_function() else {
            return Availability::Unavailable;
        };
        let ValueKindData::BasicBlock(data) = &self.module.context().value_data(parent).kind else {
            return Availability::Unavailable;
        };
        if data.parent_id() != target.parent_id()
            || !data
                .instructions
                .borrow()
                .contains(definition.slot_trusting_same_module())
        {
            return Availability::Unavailable;
        }
        // The protected loan proves local availability only.
        if S::CHECK_AVAILABILITY {
            return Availability::Unknown;
        }
        let blocks: HashSet<_> = function
            .basic_blocks()
            .map(|block| block.slot_trusting_same_module())
            .collect();
        if !blocks.contains(&parent) || !blocks.contains(&target.slot_trusting_same_module()) {
            return Availability::Unavailable;
        }
        // An open block or a forward successor can still add a path. Avoid
        // treating a temporary dominance answer as evidence.
        if function.basic_blocks().any(|block| {
            !block.terminator().is_some_and(|last| last.is_terminator())
                || crate::cfg::successor_ids(&block)
                    .iter()
                    .any(|slot| !blocks.contains(slot))
        }) {
            return Availability::Unknown;
        }
        if DominatorTree::new(function).dominates_instruction_block(&definition, target) {
            Availability::Available
        } else {
            Availability::Unavailable
        }
    }
}

impl<'point, 'context, B, F, S, R> IrBuilder<'_, 'context, B, F, At<'point, S>, R>
where
    B: ModuleBrand,
    F: IrBuilderFolder<'context, B>,
    S: Positioning,
    R: ReturnMarker,
{
    /// Resolve a typed integer, floating-point, or pointer ID that is
    /// available at this position. Constants, globals, parameters of the
    /// current function, and preceding definitions in the block are supported.
    pub fn available_value<K>(&self, id: K) -> IrResult<Available<'point, K>>
    where
        K: AvailabilityValueId<'context, B>,
    {
        let value = id.resolve_checked(self.mutable_ref().read_only())?;
        self.require_available(value.as_erased())?;
        Ok(At::<'point, S>::output(id, CrateOnly(())))
    }
}
