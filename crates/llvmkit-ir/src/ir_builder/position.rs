//! Availability at an insertion point protected by a builder's layout loan.

use super::{
    BasicBlock, BuilderError, BuilderPositionState, CrateOnly, InsertionPlace, IntValue,
    IntValueId, IntWidth, IntoIntValue, IrBuilder, IrBuilderFolder, IrError, IrResult, ModuleBrand,
    ModuleRef, Positioning, ReturnMarker, TailCallKind, TypeSlotAccess, Value, ValueKindData,
    ValueSlotAccess, ViewIn, state_sealed,
};
use crate::InstructionKind;
use crate::instr_types::Opcode;
use core::marker::PhantomData;

type Invariant<'point> = PhantomData<fn(&'point ()) -> &'point ()>;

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

impl<S: Positioning> state_sealed::Sealed for At<'_, S> {}

impl<S: Positioning> BuilderPositionState for At<'_, S> {
    type Place = Self;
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
        S::Place: InsertionPlace,
        Handler: for<'point, 'loan> FnOnce(
            &mut IrBuilder<'loan, 'context, B, &'loan F, At<'point, S>, R>,
        ) -> IrResult<T>,
    {
        self.module.require_coherent()?;
        self.require_ordinary_insertion()?;
        let block = self.insert_block();
        let block_value = block.to_erased();
        let insert_block = BasicBlock::from_parts(
            block_value.slot_trusting_same_module(),
            self.mutable_ref(),
            block_value.ty().slot_trusting_same_module(),
        );
        handler(&mut IrBuilder {
            module: self.module,
            _key: PhantomData,
            insert_block: Some(insert_block),
            insert_before: self.insert_before,
            folder: &self.folder,
            fmf: self.fmf,
            _state: PhantomData,
        })
    }

    pub(super) fn require_ordinary_insertion(&self) -> IrResult<()> {
        let block = self.insert_block();
        if self.insert_before.is_none()
            && block.terminator().is_some_and(|last| last.is_terminator())
        {
            return Err(BuilderError::PositionAfterTerminator.into());
        }
        let view = |slot| crate::InstructionView::from_parts(slot, self.mutable_ref());
        if self.insert_before.is_some_and(|anchor| {
            let opcode = view(anchor).opcode();
            opcode == Opcode::Phi || opcode.is_eh_pad()
        }) {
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
        if predecessor.is_some_and(|slot| {
            matches!(view(slot).kind(), Some(InstructionKind::Call(call))
                if call.tail_call_kind() == TailCallKind::MustTail)
        }) {
            return Err(BuilderError::IllegalInsertionPosition.into());
        }
        Ok(())
    }

    pub(super) fn require_available(&self, value: Value<'context, B>) -> IrResult<()> {
        let slot = value.slot_trusting_same_module();
        let block = self.insert_block();
        match &self.module.context().value_data(slot).kind {
            ValueKindData::Constant(_) => Ok(()),
            ValueKindData::Argument { parent_fn, .. } if block.parent_id() == Some(*parent_fn) => {
                Ok(())
            }
            ValueKindData::Instruction(instruction)
                if instruction.parent.get() == Some(block.slot_trusting_same_module())
                    && !instruction.kind.is_terminator()
                    && block.contains_instruction_before(slot, self.insert_before) =>
            {
                Ok(())
            }
            _ => Err(BuilderError::OperandUnavailable.into()),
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
    /// Admit a saved integer ID. Constants, parameters of the current
    /// function and definitions earlier in this block are supported. This
    /// admission works while the function's CFG is still being built.
    pub fn admit<W: IntWidth>(
        &self,
        id: IntValueId<W, B>,
    ) -> IrResult<Available<'point, IntValueId<W, B>>> {
        let module: ModuleRef<'context, B> = self.mutable_ref();
        let value = id.resolve_in(module).ok_or(IrError::ForeignValueId)?;
        self.require_available(value.as_erased())?;
        Ok(At::<'point, S>::output(id, CrateOnly(())))
    }
}
