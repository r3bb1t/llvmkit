//! Availability at an insertion point protected by a builder's layout loan.

use super::{
    BasicBlock, BuilderError, BuilderPositionState, CrateOnly, InsertionPlace, IntValue,
    IntValueId, IntWidth, IntoIntValue, IrBuilder, IrBuilderFolder, IrResult, ModuleBrand,
    ModuleRef, OrdinaryPosition, Positioning, ReadOnly, ReturnMarker, TypeSlotAccess, Value,
    ValueKindData, ValueSlotAccess, ViewIn, state_sealed,
};
use super::{PositionFolder, field_gep_indices};
use crate::instr_types::{
    AllocaFlags, AllocaInstData, BinaryOpData, GepInstData, LoadInstData, Opcode, StoreInstData,
};
use crate::instruction::InstructionKindData;
use crate::layout_token::ConstantPublication;
use crate::module::PendingSemanticEdit;
use crate::support::alignment::MaybeAlign;
use crate::support::ap_int::ApInt;
use crate::r#type::TypeSlot;
use crate::value::ValueSlot;
use crate::{
    AddrSpace, AddressSpace, Branded, Capability, Constant, DominatorTree, FieldLiteral, FieldOf,
    FieldSelector, FloatKind, FloatValueId, GepNoWrapFlags, InstructionView, IntDyn, IntType,
    IntegerPairTypeMismatch, IrField, LiteralFieldLayout, MutationInterrupted, PointerValue,
    PointerValueId, PublicationError, SameOperands, SizedType, SpaceDyn, StaticAccessValue,
    StaticAccessValueId, StaticIntWidth, StructFieldAt, StructSchema, SyncScope, TrustedFolder,
    Type, TypedPointerValue, TypedPointerValueId, ValueId,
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

impl<'point, K> Available<'point, K> {
    pub(crate) fn new(id: K, _: CrateOnly) -> Self {
        Self {
            id,
            point: PhantomData,
        }
    }

    /// Keep the typed ID without retaining its position proof.
    pub fn id(self) -> K {
        self.id
    }

    /// Project the same identity in a different representation.
    fn project<J>(self, project: impl FnOnce(K) -> J) -> Available<'point, J> {
        Available {
            id: project(self.id),
            point: self.point,
        }
    }
}

/// A live scalar address available at a protected point and admitted for
/// ordinary loads and stores with the default ABI alignment.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct AvailableAddress<'point, T: IrField, A: AddrSpace, B: ModuleBrand> {
    address: Available<'point, TypedPointerValueId<T, A, B>>,
    align: MaybeAlign,
}

impl<T: IrField, A: AddrSpace, B: ModuleBrand> AvailableAddress<'_, T, A, B> {
    /// Keep the schema and address identity. A new point needs fresh
    /// availability and access admission.
    pub fn id(self) -> TypedPointerValueId<T, A, B> {
        self.address.id()
    }
}

/// An available address produced by this writer's stack allocation or field
/// projection. It is an instruction result and does not carry `swifterror`.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct StackAddress<'point, T: IrField, A: AddrSpace, B: ModuleBrand>(
    AvailableAddress<'point, T, A, B>,
);

impl<T: IrField, A: AddrSpace, B: ModuleBrand> StackAddress<'_, T, A, B> {
    /// Keep the schema and the address identity beyond the protected point.
    pub fn id(self) -> TypedPointerValueId<T, A, B> {
        self.0.id()
    }
}

mod protected_address {
    use super::*;

    pub trait Sealed<'point, T: IrField, A: AddrSpace, B: ModuleBrand> {
        fn address(self) -> AvailableAddress<'point, T, A, B>;
    }

    impl<'point, T: IrField, A: AddrSpace, B: ModuleBrand> Sealed<'point, T, A, B>
        for AvailableAddress<'point, T, A, B>
    {
        fn address(self) -> AvailableAddress<'point, T, A, B> {
            self
        }
    }

    impl<'point, T: IrField, A: AddrSpace, B: ModuleBrand> Sealed<'point, T, A, B>
        for StackAddress<'point, T, A, B>
    {
        fn address(self) -> AvailableAddress<'point, T, A, B> {
            self.0
        }
    }
}

/// A scalar address already admitted for load and store at this point.
pub trait ProtectedAddress<'point, T: IrField, A: AddrSpace, B: ModuleBrand>:
    protected_address::Sealed<'point, T, A, B>
{
}

impl<'point, T: IrField, A: AddrSpace, B: ModuleBrand> ProtectedAddress<'point, T, A, B>
    for AvailableAddress<'point, T, A, B>
{
}

impl<'point, T: IrField, A: AddrSpace, B: ModuleBrand> ProtectedAddress<'point, T, A, B>
    for StackAddress<'point, T, A, B>
{
}

/// A registered stack allocation layout in a protected writer. It can
/// be used for multiple unnamed allocations in that writer.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct StackSchema<'point, T: IrField, B: ModuleBrand> {
    layout: TypeSlot,
    pointer_type: TypeSlot,
    address_space: AddressSpace,
    preferred_align: MaybeAlign,
    abi_align: MaybeAlign,
    schema: crate::module::Invariant<(T, B)>,
    point: Invariant<'point>,
}

pub(crate) mod protected_store {
    use super::*;

    pub trait Sealed<'point, T: IrField, B: ModuleBrand> {
        fn materialize(
            self,
            owner: ModuleRef<'_, B>,
            token: CrateOnly,
        ) -> Available<'point, ValueId<B>>;
    }

    impl<'point, T: IrField, B: ModuleBrand> Sealed<'point, T, B>
        for Available<'point, StaticAccessValueId<T, B>>
    {
        fn materialize(self, _: ModuleRef<'_, B>, _: CrateOnly) -> Available<'point, ValueId<B>> {
            self.project(StaticAccessValueId::as_erased)
        }
    }

    impl<'point, W, B> Sealed<'point, W, B> for Available<'point, IntValueId<W, B>>
    where
        W: StaticIntWidth + IrField<Layout = W>,
        B: ModuleBrand,
    {
        fn materialize(self, _: ModuleRef<'_, B>, _: CrateOnly) -> Available<'point, ValueId<B>> {
            self.project(IntValueId::erase_shape)
        }
    }
}

/// A schema-compatible store operand whose availability follows from
/// this position's evidence or from a trusted host literal.
pub trait ProtectedStoreOperand<'point, T: IrField, B: ModuleBrand>:
    protected_store::Sealed<'point, T, B>
{
}

impl<'point, T: IrField, B: ModuleBrand, V: protected_store::Sealed<'point, T, B>>
    ProtectedStoreOperand<'point, T, B> for V
{
}

/// An exact-width integer literal or a value available at this protected
/// position. Literal interning is deferred until publication is admitted.
pub trait ProtectedIntOperand<'point, W: StaticIntWidth, B: ModuleBrand>:
    protected_int::Sealed<'point, W, B>
{
}

impl<'point, W, B, V> ProtectedIntOperand<'point, W, B> for V
where
    W: StaticIntWidth,
    B: ModuleBrand,
    V: protected_int::Sealed<'point, W, B>,
{
}

mod protected_int {
    use super::*;

    pub enum Operand<'point, W: StaticIntWidth, B: ModuleBrand> {
        Available(Available<'point, IntValueId<W, B>>),
        Literal(u128),
    }

    pub trait Sealed<'point, W: StaticIntWidth, B: ModuleBrand> {
        fn prepare(self, token: CrateOnly) -> Operand<'point, W, B>;
    }

    impl<'point, W: StaticIntWidth, B: ModuleBrand> Sealed<'point, W, B>
        for Available<'point, IntValueId<W, B>>
    {
        fn prepare(self, _: CrateOnly) -> Operand<'point, W, B> {
            Operand::Available(self)
        }
    }

    impl<'point, W, B> Sealed<'point, W, B> for Available<'point, StaticAccessValueId<W, B>>
    where
        W: StaticIntWidth + IrField<Layout = W>,
        B: ModuleBrand,
    {
        fn prepare(self, _: CrateOnly) -> Operand<'point, W, B> {
            Operand::Available(self.project(IntValueId::from_access_id))
        }
    }

    macro_rules! literals {
        ($($ty:ty => $width:ty),+ $(,)?) => {$(
            impl<'point, B: ModuleBrand> Sealed<'point, $width, B> for $ty {
                fn prepare(self, _: CrateOnly) -> Operand<'point, $width, B> {
                    Operand::Literal(self as u128)
                }
            }
        )+};
    }

    literals!(
        bool => bool,
        i8 => i8, u8 => i8,
        i16 => i16, u16 => i16,
        i32 => i32, u32 => i32,
        i64 => i64, u64 => i64,
        i128 => i128, u128 => i128,
    );
}

/// The all-constant branch is selected without interning a literal or
/// obtaining a second availability proof.
enum PlannedIntConstant<'context, B: ModuleBrand> {
    Existing(Constant<'context, B>),
    Literal(u128),
}

impl<'context, B: ModuleBrand> PlannedIntConstant<'context, B> {
    fn materialize<W: StaticIntWidth>(self, ty: IntType<'context, W, B>) -> Constant<'context, B> {
        match self {
            Self::Existing(value) => value,
            Self::Literal(bits) => materialize_int_literal(ty, bits),
        }
    }
}

fn materialize_int_literal<'context, W: StaticIntWidth, B: ModuleBrand>(
    ty: IntType<'context, W, B>,
    bits: u128,
) -> Constant<'context, B> {
    // Taking the low W bits works for both signed and unsigned sources.
    let value = ApInt::from_words(W::STATIC_BITS, &[bits as u64, (bits >> 64) as u64]);
    ty.const_ap_int_admitted(&value).as_constant()
}

/// A point-admitted identity remains live for the scope. Only its constant
/// category is unknown here.
fn available_constant<'context, B: ModuleBrand>(
    owner: ModuleRef<'context, B>,
    slot: ValueSlot,
) -> Option<Constant<'context, B>> {
    let data = owner.value_data(slot);
    matches!(data.kind, ValueKindData::Constant(_))
        .then(|| Constant::from_parts(Value::from_parts(slot, owner, data.ty)))
}

impl<'point, W: StaticIntWidth, B: ModuleBrand> protected_int::Operand<'point, W, B> {
    fn planned_constant<'context, F, S, R>(
        &self,
        builder: &IrBuilder<'_, 'context, B, F, At<'point, S>, R>,
    ) -> Option<PlannedIntConstant<'context, B>>
    where
        F: IrBuilderFolder<'context, B>,
        S: Positioning,
        R: ReturnMarker,
    {
        match self {
            Self::Available(value) => {
                let slot =
                    ValueId::slot_of_available(value.project(IntValueId::erase_shape), builder);
                available_constant(builder.mutable_ref(), slot).map(PlannedIntConstant::Existing)
            }
            Self::Literal(bits) => Some(PlannedIntConstant::Literal(*bits)),
        }
    }

    fn operand_slot<'context, F, S, R>(
        self,
        builder: &IrBuilder<'_, 'context, B, F, At<'point, S>, R>,
        ty: IntType<'context, W, B>,
    ) -> crate::value::ValueSlot
    where
        F: IrBuilderFolder<'context, B>,
        S: Positioning,
        R: ReturnMarker,
    {
        match self {
            Self::Available(value) => {
                ValueId::slot_of_available(value.project(IntValueId::erase_shape), builder)
            }
            Self::Literal(bits) => materialize_int_literal(ty, bits).slot_trusting_same_module(),
        }
    }
}

/// The temporary insertion state inside `IrBuilder::with_position`.
#[doc(hidden)]
pub struct At<'point, S>(Invariant<'point>, PhantomData<S>);

impl<S: Positioning> state_sealed::Sealed for At<'_, S> {
    type Publication = core::cell::Cell<u64>;
    const CAN_DEFINE_SCHEMAS: bool = S::CAN_DEFINE_SCHEMAS;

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

    fn output<K: Copy>(id: K, token: CrateOnly) -> Self::Output<K> {
        Available::new(id, token)
    }
}

mod operand {
    pub trait Sealed<'context, W, B, S> {}
}

mod available_id {
    use super::{CrateOnly, IrResult, ModuleBrand, ModuleRef, ReadOnly, Value, ViewIn};

    pub trait Sealed<'context, B: ModuleBrand>: ViewIn<'context, B> {
        fn read(
            self,
            owner: ModuleRef<'context, B, ReadOnly>,
            token: CrateOnly,
        ) -> IrResult<Value<'context, B, ReadOnly>>;
    }
}

/// A typed SSA value ID supported by a protected insertion position.
#[doc(hidden)]
pub trait AvailabilityValueId<'context, B: ModuleBrand>: available_id::Sealed<'context, B> {}

macro_rules! available_ids {
    ($($id:ident<$marker:ident: $bound:ident>),+ $(,)?) => {$(
        impl<'context, $marker: $bound, B: ModuleBrand> available_id::Sealed<'context, B>
            for $id<$marker, B>
        {
            fn read(
                self,
                owner: ModuleRef<'context, B, ReadOnly>,
                _: CrateOnly,
            ) -> IrResult<Value<'context, B, ReadOnly>> {
                self.resolve_checked(owner).map(|view| view.as_erased())
            }
        }

        impl<'context, $marker: $bound, B: ModuleBrand> AvailabilityValueId<'context, B>
            for $id<$marker, B> {}
    )+};
}

available_ids! {
    IntValueId<W: IntWidth>,
    FloatValueId<K: FloatKind>,
    PointerValueId<A: AddrSpace>,
}

impl<'context, T: IrField, B: ModuleBrand> available_id::Sealed<'context, B>
    for StaticAccessValueId<T, B>
{
    fn read(
        self,
        owner: ModuleRef<'context, B, ReadOnly>,
        _: CrateOnly,
    ) -> IrResult<Value<'context, B, ReadOnly>> {
        let value = self.resolve_checked(owner)?.as_erased();
        if value.is_swift_error() {
            return Err(BuilderError::SwiftErrorStoreValue.into());
        }
        Ok(value)
    }
}

impl<'context, T: IrField, B: ModuleBrand> AvailabilityValueId<'context, B>
    for StaticAccessValueId<T, B>
{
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

impl<'point, 'context, W, B, S> operand::Sealed<'context, W, B, At<'point, S>>
    for Available<'point, StaticAccessValueId<W, B>>
where
    W: StaticIntWidth + IrField<Layout = W>,
    B: ModuleBrand,
{
}

impl<'point, 'context, W, B, S> IntoPositionedIntValue<'context, W, B, At<'point, S>>
    for Available<'point, StaticAccessValueId<W, B>>
where
    W: StaticIntWidth + IrField<Layout = W>,
    B: ModuleBrand,
    S: Positioning,
{
    fn lift<F: IrBuilderFolder<'context, B>, R: ReturnMarker>(
        self,
        builder: &IrBuilder<'_, 'context, B, F, At<'point, S>, R>,
        _: CrateOnly,
    ) -> IrResult<IntValue<'context, W, B>> {
        Ok(IntValueId::resolve_available(
            self.project(IntValueId::from_access_id),
            builder,
        ))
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
            && block
                .stored_last_instruction()
                .is_some_and(|last| last.is_terminator())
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
            // An incomplete CFG can prevent a dominance decision. Ordinary
            // construction may defer that decision to the verifier.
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
            // Unlike dominance in an open CFG, a missing definition is
            // conclusive. A folder cannot supply it as a substitute.
            ValueKindData::Constant(_) if self.module.context().is_unresolved_constant(slot) => {
                Availability::Unavailable
            }
            ValueKindData::Constant(_)
            | ValueKindData::Function(_)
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
        let Some(function) = target.stored_parent_function() else {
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
            .stored_basic_blocks()
            .map(|block| block.slot_trusting_same_module())
            .collect();
        if !blocks.contains(&parent) || !blocks.contains(&target.slot_trusting_same_module()) {
            return Availability::Unavailable;
        }
        // An open block or a forward successor can still add a path. Avoid
        // treating a temporary dominance answer as evidence.
        if function.stored_basic_blocks().any(|block| {
            !block
                .stored_last_instruction()
                .is_some_and(|last| last.is_terminator())
                || crate::cfg::successor_ids(&block)
                    .iter()
                    .any(|slot| !blocks.contains(slot))
        }) {
            return Availability::Unknown;
        }
        if DominatorTree::from_admitted(function).dominates_instruction_block(&definition, target) {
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
    /// Register a schema and admit its stack allocation layout and default
    /// alignments at this position. Registration can change the type table
    /// before any allocation is published.
    pub fn admit_alloca<T: IrField>(&self) -> IrResult<StackSchema<'point, T, B>> {
        self.module.require_coherent()?;
        let address_space = self.alloca_addr_space();
        if address_space != crate::address_space::<5>() && self.module.is_amdgpu_target() {
            return Err(BuilderError::AmdgpuAllocaAddressSpace { got: address_space }.into());
        }
        let ty = self.schema_ir_type::<T>()?;
        let layout = ty.slot_trusting_same_module();
        let sized = self.sized(layout)?;
        if ty.contains_non_local_target_ext_type() {
            return Err(BuilderError::AllocaIllegalTargetExtType.into());
        }
        let pointer_type = self
            .mutable_ref()
            .ptr_type(address_space)
            .as_type()
            .slot_trusting_same_module();
        Ok(StackSchema {
            layout,
            pointer_type,
            address_space,
            preferred_align: self.default_pref_align(sized),
            abi_align: self.default_abi_align(sized),
            schema: PhantomData,
            point: PhantomData,
        })
    }

    /// Publish an unnamed allocation. Its result has the declared schema
    /// and is immediately available for memory access at this point.
    pub fn alloca<T: IrField>(
        &self,
        schema: StackSchema<'point, T, B>,
    ) -> Result<StackAddress<'point, T, SpaceDyn, B>, PublicationError> {
        let data = AllocaInstData::new_with_flags(
            schema.layout,
            None,
            schema.preferred_align,
            schema.address_space,
            AllocaFlags::none(),
        );
        let allocation =
            self.append_unnamed_value(schema.pointer_type, InstructionKindData::Alloca(data))?;
        let pointer = PointerValue::from_value_unchecked(allocation.to_erased());
        let address =
            TypedPointerValue::new_admitted(pointer, Type::new(schema.layout, self.mutable_ref()));
        Ok(StackAddress(AvailableAddress {
            address: At::<'point, S>::output(address.id(), CrateOnly(())),
            align: schema.abi_align,
        }))
    }

    /// Intern a primitive field literal in this owner. The constant carries
    /// its declared schema and is available immediately at this position.
    ///
    /// The literal creates no instruction or constant-user edges and uses
    /// no body revision. An interrupted writer cannot produce availability.
    pub fn literal<T: IrField<Layout: LiteralFieldLayout>>(
        &self,
        literal: FieldLiteral<T>,
    ) -> Result<Available<'point, StaticAccessValueId<T, B>>, MutationInterrupted> {
        self.module.require_uninterrupted()?;
        let value = literal.materialize(self.mutable_ref());
        Ok(At::<'point, S>::output(value.id(), CrateOnly(())))
    }

    /// Admit a typed SSA value ID at this position. Constants, globals,
    /// parameters of the current function, and preceding definitions in
    /// the block are supported. Static access values also qualify as stored
    /// operands for any like-schema address. This admission refuses the
    /// special `swifterror` address relationship.
    pub fn available_value<K>(&self, id: K) -> IrResult<Available<'point, K>>
    where
        K: AvailabilityValueId<'context, B>,
    {
        let value = id.read(self.mutable_ref().read_only(), CrateOnly(()))?;
        self.require_available(value)?;
        Ok(At::<'point, S>::output(id, CrateOnly(())))
    }

    /// Pair two available scalar integers of the same exact LLVM type.
    /// Their types and liveness are stable for this protected position.
    /// Only the equality of the two independently obtained types is checked.
    ///
    /// The relationship cannot be assembled from arbitrary separately
    /// available values without this admission.
    ///
    /// ```compile_fail,E0451
    /// use llvmkit_ir::{Available, IntDyn, IntValueId, ModuleBrand, SameOperands};
    /// fn forge<'point, B: ModuleBrand>(
    ///     left: Available<'point, IntValueId<IntDyn, B>>,
    ///     right: Available<'point, IntValueId<IntDyn, B>>,
    /// ) -> SameOperands<Available<'point, IntValueId<IntDyn, B>>> {
    ///     SameOperands { left, right }
    /// }
    /// ```
    pub fn admit_integer_pair(
        &self,
        lhs: Available<'point, IntValueId<IntDyn, B>>,
        rhs: Available<'point, IntValueId<IntDyn, B>>,
    ) -> Result<SameOperands<Available<'point, IntValueId<IntDyn, B>>>, IntegerPairTypeMismatch>
    {
        let context = self.module.context();
        let lhs_slot = ValueId::slot_of_available(lhs.project(IntValueId::erase_shape), self);
        let rhs_slot = ValueId::slot_of_available(rhs.project(IntValueId::erase_shape), self);
        if context.value_data(lhs_slot).ty != context.value_data(rhs_slot).ty {
            return Err(IntegerPairTypeMismatch);
        }
        Ok(SameOperands::from_admitted(lhs, rhs))
    }

    /// Admit a live scalar address and its load/store layout at this point.
    /// Owner, liveness, availability and default alignment are checked here.
    pub fn admit_memory_address<T: IrField, A: AddrSpace>(
        &self,
        id: TypedPointerValueId<T, A, B>,
    ) -> IrResult<AvailableAddress<'point, T, A, B>> {
        let address = id.resolve_checked(self.mutable_ref().read_only())?;
        self.require_available(address.as_erased())?;
        let layout = self.sized(address.access_type().slot_trusting_same_module())?;
        Ok(AvailableAddress {
            address: At::<'point, S>::output(id, CrateOnly(())),
            align: self.default_abi_align(layout),
        })
    }

    /// Publish an unnamed load from an admitted scalar address.
    /// The result is available immediately and retains the access schema.
    pub fn load<T: IrField, A: AddrSpace>(
        &self,
        address: impl ProtectedAddress<'point, T, A, B>,
    ) -> Result<Available<'point, StaticAccessValueId<T, B>>, PublicationError> {
        let address = address.address();
        let ty = TypedPointerValueId::access_slot_of_available(address.address, self);
        let ptr = ValueId::slot_of_available(
            address
                .address
                .project(|id| id.as_pointer_id().erase_shape()),
            self,
        );
        let data = LoadInstData::new(ty, ptr, address.align, false, None, SyncScope::System);
        let load = self.append_unnamed_value(ty, InstructionKindData::Load(data))?;
        let value = StaticAccessValue::new_admitted(load.to_erased());
        Ok(At::<'point, S>::output(value.id(), CrateOnly(())))
    }

    /// Publish a store from an available value or a trusted host literal
    /// of the address schema. Literal interning follows publication admission.
    pub fn store<T: IrField, A: AddrSpace>(
        &self,
        value: impl ProtectedStoreOperand<'point, T, B>,
        address: impl ProtectedAddress<'point, T, A, B>,
    ) -> Result<(), PublicationError> {
        let address = address.address();
        let ptr = ValueId::slot_of_available(
            address
                .address
                .project(|id| id.as_pointer_id().erase_shape()),
            self,
        );
        self.append_unnamed_value(
            self.module.context().void(),
            |_: &PendingSemanticEdit<'_>| {
                let value = value.materialize(self.mutable_ref(), CrateOnly(()));
                let value = ValueId::slot_of_available(value, self);
                InstructionKindData::Store(StoreInstData::new(
                    value,
                    ptr,
                    address.align,
                    false,
                    None,
                    SyncScope::System,
                ))
            },
        )?;
        Ok(())
    }
}

impl<'point, 'context, B, F, S, R>
    IrBuilder<'_, 'context, B, PositionFolder<'_, F>, At<'point, S>, R>
where
    B: ModuleBrand,
    F: TrustedFolder<'context, B>,
    S: Positioning,
    R: ReturnMarker,
{
    /// Add exact-width integer operands without requesting a result name.
    /// A fold can intern a constant expression without advancing the body
    /// revision. The returned value is immediately available at this point.
    pub fn int_add<W, Lhs, Rhs>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
    ) -> Result<Available<'point, IntValueId<W, B>>, PublicationError>
    where
        W: StaticIntWidth,
        Lhs: ProtectedIntOperand<'point, W, B>,
        Rhs: ProtectedIntOperand<'point, W, B>,
    {
        let lhs = lhs.prepare(CrateOnly(()));
        let rhs = rhs.prepare(CrateOnly(()));
        let owner = self.mutable_ref();
        let slot = if F::FOLD_SCALAR_INT_ADD
            && let Some(lhs) = lhs.planned_constant(self)
            && let Some(rhs) = rhs.planned_constant(self)
        {
            self.module.require_publishable()?;
            let publication = ConstantPublication::from_folder(self.fold_writer());
            let ty = W::ir_type(owner);
            crate::constant_fold::constant_add_admitted(
                publication,
                lhs.materialize(ty),
                rhs.materialize(ty),
            )
            .slot_trusting_same_module()
        } else {
            self.append_unnamed_value_with(|_| {
                let ty = W::ir_type(owner);
                let data =
                    BinaryOpData::new(lhs.operand_slot(self, ty), rhs.operand_slot(self, ty));
                (
                    ty.slot_trusting_same_module(),
                    InstructionKindData::Add(data),
                )
            })?
            .slot_trusting_same_module()
        };
        let id = IntValueId::from_raw(owner.id(), slot);
        Ok(At::<'point, S>::output(id, CrateOnly(())))
    }

    /// Add an admitted same-width pair without requesting a result name.
    /// The output pair consists of the original left operand and the sum,
    /// so they can be used together again without another width check.
    /// Both are immediately available at this point.
    pub fn int_add_pair(
        &self,
        pair: SameOperands<Available<'point, IntValueId<IntDyn, B>>>,
    ) -> Result<SameOperands<Available<'point, IntValueId<IntDyn, B>>>, PublicationError> {
        let lhs = pair.lhs();
        let left = ValueId::slot_of_available(lhs.project(IntValueId::erase_shape), self);
        let right = ValueId::slot_of_available(pair.rhs().project(IntValueId::erase_shape), self);
        let owner = self.mutable_ref();
        let slot = if F::FOLD_SCALAR_INT_ADD
            && let Some(left) = available_constant(owner, left)
            && let Some(right) = available_constant(owner, right)
        {
            self.module.require_publishable()?;
            let publication = ConstantPublication::from_folder(self.fold_writer());
            crate::constant_fold::constant_add_admitted(publication, left, right)
                .slot_trusting_same_module()
        } else {
            let ty = self.module.context().value_data(left).ty;
            let data = BinaryOpData::new(left, right);
            self.append_unnamed_value(ty, InstructionKindData::Add(data))?
                .slot_trusting_same_module()
        };
        let id = IntValueId::from_raw(owner.id(), slot);
        Ok(SameOperands::from_admitted(
            lhs,
            At::<'point, S>::output(id, CrateOnly(())),
        ))
    }

    /// Publish an unnamed field address from a stack address in this scope.
    /// The registered schema and selector establish the indexing path. The
    /// default folder declines a nonconstant base. The GEP uses no no-wrap
    /// flags and preserves the base's address space.
    pub fn field_gep<Schema, A, const I: u32>(
        &self,
        base: StackAddress<'point, Schema, A, B>,
        field: FieldSelector<Schema, I>,
    ) -> Result<StackAddress<'point, FieldOf<Schema, I>, A, B>, PublicationError>
    where
        Schema: StructSchema,
        A: AddrSpace,
        Schema::Fields: StructFieldAt<I>,
    {
        let source = TypedPointerValueId::access_slot_of_available(base.0.address, self);
        let source = Type::new(source, self.mutable_ref());
        let access = field.project(source);
        // The stack address has a sized layout. A registered static schema
        // contains no scalable vectors, and each field of its sized body is
        // sized. The field has its own ABI alignment.
        let align = self.default_abi_align(SizedType::from_admitted(access));
        let ptr = ValueId::slot_of_available(
            base.0
                .address
                .project(|id| id.as_pointer_id().erase_shape()),
            self,
        );
        let ty = self.module.context().value_data(ptr).ty;
        let instruction = self.append_unnamed_value(ty, |_: &PendingSemanticEdit<'_>| {
            let indices = field_gep_indices(source.module, field.index())
                .map(Value::slot_trusting_same_module);
            InstructionKindData::Gep(GepInstData::new(
                source.slot_trusting_same_module(),
                access.slot_trusting_same_module(),
                ptr,
                indices,
                GepNoWrapFlags::empty(),
            ))
        })?;
        let pointer = PointerValue::from_value_unchecked(instruction.to_erased());
        let address = TypedPointerValue::new_admitted(pointer, access);
        Ok(StackAddress(AvailableAddress {
            address: At::<'point, S>::output(address.id(), CrateOnly(())),
            align,
        }))
    }
}
