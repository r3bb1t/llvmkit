//! Semantic integer and floating-point binary instruction views.

use core::marker::PhantomData;

use crate::Branded;
use crate::capability::{Capability, CapabilityOf, Mutable};
use crate::element::VecElem;
use crate::float_kind::FloatDyn;
use crate::floating_shape::{FloatingShape, FloatingShapeAt};
use crate::fmf::FastMathFlags;
use crate::instr_types::{
    AddFlags, AshrFlags, BinaryOpData, LshrFlags, MulFlags, OrFlags, SdivFlags, ShlFlags, SubFlags,
    UdivFlags,
};
use crate::instruction::{ComputationInstruction, InstructionKindData, InstructionView};
use crate::int_width::{IntDyn, IntWidth};
use crate::ir_builder::{At, PositionFolder};
use crate::module::{ModuleBrand, ModuleId, ModuleRef};
use crate::operator::{
    ExactSeal, OverflowingBinaryOperator, OverflowingSeal, PossiblyExactOperator,
};
use crate::pass_manager::analysis_manager::FunctionAnalysisList;
use crate::r#type::{Type, TypeData, TypeSlot};
use crate::value::{
    IntValue, IsValue, SealedValueSlot, Value, ValueData, ValueKindData, ValueSlot, VectorValue,
};
use crate::value_id::{
    AddId, AndId, AshrId, FaddId, FdivId, FmulId, FremId, FsubId, IntValueId, LshrId, MulId, OrId,
    SdivId, ShlId, SremId, SubId, UdivId, UremId, VectorValueId, ViewIn, XorId,
};
use crate::vec_len::{LenDyn, VecLen};
use crate::{
    Available, BuilderError, ComputationTarget, ConstantFolder, CrateOnly, Dyn, FnPatch, InPass,
    IrBuilder, IrError, IrResult, PositionedBefore, VerifiedRead,
};

/// The element and count markers of a vector instruction's operands and result.
#[derive(Clone, Copy, Debug)]
pub struct VectorShape<E: VecElem, L: VecLen>(PhantomData<(E, L)>);

impl<E: VecElem, L: VecLen> VectorShape<E, L> {
    /// Match both dimensions of an LLVM ElementCount before the element.
    pub(super) fn matches_vector<'ctx, B: ModuleBrand, C: Capability>(
        ty: Type<'ctx, B, C>,
        element_matches: impl FnOnce(Type<'ctx, B, C>) -> bool,
    ) -> bool {
        let Some((element, minimum, scalable)) = ty.data().as_vector() else {
            return false;
        };
        L::static_count()
            .is_none_or(|count| count.known_min() == minimum && count.is_scalable() == scalable)
            && element_matches(Type::new(element, ty.module))
    }
}

/// A scalar or vector integer shape. Its ID provides the authoritative view
/// projection, including the observation capability.
pub trait IntegerShape: Copy + sealed::Shape {
    type Id<B: ModuleBrand>: for<'ctx> ViewIn<'ctx, B>;
}

/// An integer shape projected in one observation context.
pub trait IntegerShapeAt<'ctx, B: ModuleBrand, C: Capability>:
    IntegerShape<Id<B>: ViewIn<'ctx, B, View<C> = Self::Value>>
{
    type Value: IntegerValue<'ctx, B, Shape = Self, Id = Self::Id<B>, Capability = C>;
}

type ShapeValue<'ctx, S, B, C> = <<S as IntegerShape>::Id<B> as ViewIn<'ctx, B>>::View<C>;

impl<'ctx, B: ModuleBrand, C: Capability, S: IntegerShape> IntegerShapeAt<'ctx, B, C> for S
where
    ShapeValue<'ctx, S, B, C>: IntegerValue<'ctx, B, Shape = S, Id = S::Id<B>, Capability = C>,
{
    type Value = ShapeValue<'ctx, S, B, C>;
}

/// A value with integer shape and a capability-preserving persistent ID.
pub trait IntegerValue<'ctx, B: ModuleBrand>: IsValue<'ctx, B> + sealed::IntegerValue {
    type Shape: IntegerShape<Id<B> = Self::Id>;
    type Id: ViewIn<'ctx, B, View<Self::Capability> = Self>;
    fn id(self) -> Self::Id;
}

mod sealed {
    use super::*;

    pub trait Shape: Sized {
        fn result_id<B: ModuleBrand>(tag: ModuleId, slot: SealedValueSlot) -> Self::Id<B>
        where
            Self: IntegerShape;

        fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool;

        fn project<'ctx, B: ModuleBrand, C: Capability>(
            value: Value<'ctx, B, C>,
            evidence: crate::CrateOnly,
        ) -> ShapeValue<'ctx, Self, B, C>
        where
            Self: IntegerShape;
    }

    pub trait IntegerValue {}
    pub trait Instruction {}
    pub trait IntegerBinary {}
    pub trait FloatingBinary {}
}

pub(super) use sealed::{Instruction as InstructionSeal, Shape as IntegerShapeProjection};

impl<W: IntWidth> IntegerShape for W {
    type Id<B: ModuleBrand> = IntValueId<W, B>;
}

impl<W: IntWidth> sealed::Shape for W {
    #[inline]
    fn result_id<B: ModuleBrand>(
        tag: ModuleId,
        slot: SealedValueSlot,
    ) -> <Self as IntegerShape>::Id<B> {
        IntValueId::from_raw(tag, slot.0)
    }

    #[inline]
    fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
        matches!(ty.data(), TypeData::Integer { bits } if W::static_bits().is_none_or(|width| width == *bits))
    }

    #[inline]
    fn project<'ctx, B: ModuleBrand, C: Capability>(
        value: Value<'ctx, B, C>,
        _: crate::CrateOnly,
    ) -> ShapeValue<'ctx, Self, B, C> {
        IntValue::from_value_unchecked(value)
    }
}

impl<W: IntWidth, B: ModuleBrand, C: Capability> sealed::IntegerValue for IntValue<'_, W, B, C> {}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> IntegerValue<'ctx, B>
    for IntValue<'ctx, W, B, C>
{
    type Shape = W;
    type Id = IntValueId<W, B>;

    #[inline]
    fn id(self) -> Self::Id {
        self.id()
    }
}

impl<E: VecElem + IntWidth, L: VecLen> IntegerShape for VectorShape<E, L> {
    type Id<B: ModuleBrand> = VectorValueId<E, L, B>;
}

impl<E: VecElem + IntWidth, L: VecLen> sealed::Shape for VectorShape<E, L> {
    #[inline]
    fn result_id<B: ModuleBrand>(
        tag: ModuleId,
        slot: SealedValueSlot,
    ) -> <Self as IntegerShape>::Id<B> {
        VectorValueId::from_raw(tag, slot.0)
    }

    fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
        Self::matches_vector(ty, E::matches)
    }

    #[inline]
    fn project<'ctx, B: ModuleBrand, C: Capability>(
        value: Value<'ctx, B, C>,
        _: crate::CrateOnly,
    ) -> ShapeValue<'ctx, Self, B, C> {
        VectorValue::from_value_unchecked(value)
    }
}

impl<E: VecElem + IntWidth, L: VecLen, B: ModuleBrand, C: Capability> sealed::IntegerValue
    for VectorValue<'_, E, L, B, C>
{
}
impl<'ctx, E: VecElem + IntWidth, L: VecLen, B: ModuleBrand, C: Capability> IntegerValue<'ctx, B>
    for VectorValue<'ctx, E, L, B, C>
{
    type Shape = VectorShape<E, L>;
    type Id = VectorValueId<E, L, B>;

    #[inline]
    fn id(self) -> Self::Id {
        self.id()
    }
}

/// A pair with an established exact LLVM type relationship.
///
/// Both values have the same exact LLVM type, including with dynamic markers.
/// This does not grant insertion-point availability.
#[derive(Clone, Copy, Debug)]
pub struct SameOperands<V: Copy> {
    left: V,
    right: V,
}

impl<V: Copy> SameOperands<V> {
    /// The caller has established that both values have the same exact type.
    #[inline]
    pub(super) fn from_admitted(left: V, right: V) -> Self {
        Self { left, right }
    }

    #[inline]
    pub fn lhs(self) -> V {
        self.left
    }

    #[inline]
    pub fn rhs(self) -> V {
        self.right
    }

    /// Reverse this pair without changing its type relationship.
    #[inline]
    pub fn swapped(self) -> Self {
        Self {
            left: self.right,
            right: self.left,
        }
    }
}

/// A classified instruction with two operands of one exact type.
pub trait BinaryOperands: Copy + sealed::Instruction {
    type Operand: Copy;
    fn operands(self) -> SameOperands<Self::Operand>;
}

/// A classified instruction with an SSA result.
pub trait ProducesValue: Copy + sealed::Instruction {
    type ResultValue: Copy;
    fn result(self) -> Self::ResultValue;
}

/// A classified binary integer instruction whose result has its operands' type.
pub trait IntegerBinary:
    BinaryOperands + ProducesValue<ResultValue = Self::Operand> + sealed::IntegerBinary
{
}

/// A floating-point binary instruction whose result has its operands' type.
/// These five opcodes carry LLVM's fast-math flags. A floating comparison
/// also has flags and same-type inputs, but its result is a boolean mask.
///
/// ```compile_fail,E0277
/// use llvmkit_ir::{DynBrand, FcmpInst, FloatingBinary};
/// fn inspect<I: FloatingBinary>(_: I) {}
/// fn compare(cmp: FcmpInst<'_, f32, DynBrand>) {
///     inspect(cmp);
/// }
/// ```
pub trait FloatingBinary:
    BinaryOperands + ProducesValue<ResultValue = Self::Operand> + sealed::FloatingBinary
{
    fn fast_math_flags(self) -> FastMathFlags;
}

/// The scalar or vector shape of an admitted operation or value.
#[derive(Clone, Copy, Debug)]
pub enum ScalarOrVector<Scalar, Vector> {
    Scalar(Scalar),
    Vector(Vector),
}

impl<Scalar, Vector> ScalarOrVector<Scalar, Vector> {
    /// Erase the value's shape at the same observation capability.
    #[inline]
    pub fn as_erased<'ctx, B: ModuleBrand>(self) -> Value<'ctx, B, Scalar::Capability>
    where
        Scalar: IsValue<'ctx, B>,
        Vector: IsValue<'ctx, B, Capability = Scalar::Capability>,
    {
        match self {
            Self::Scalar(value) => value.as_erased(),
            Self::Vector(value) => value.as_erased(),
        }
    }
}

/// Whether an operation published an instruction or used a folded result.
#[derive(Clone, Copy, Debug)]
pub enum Emission<Instruction, Value> {
    Inserted(Instruction),
    Reused(Value),
}

#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
struct BinaryView<'ctx, B: ModuleBrand, C: Capability> {
    id: ValueSlot,
    module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    operands: &'ctx BinaryOpData,
}

impl<'ctx, B: ModuleBrand, C: Capability> BinaryView<'ctx, B, C> {
    #[inline]
    fn value(self, id: ValueSlot) -> Value<'ctx, B, C> {
        Value::from_parts(id, self.module, self.ty)
    }

    // Typed IDs already carry the opcode and shape. This only projects the
    // common payload from the live arena entry; it does not refine the opcode.
    #[inline]
    fn from_live_binary(
        id: ValueSlot,
        module: ModuleRef<'ctx, B, C>,
        data: &'ctx ValueData,
    ) -> Self {
        if let ValueKindData::Instruction(instruction) = &data.kind
            && let InstructionKindData::Add(operands)
            | InstructionKindData::Sub(operands)
            | InstructionKindData::Mul(operands)
            | InstructionKindData::Udiv(operands)
            | InstructionKindData::Sdiv(operands)
            | InstructionKindData::Urem(operands)
            | InstructionKindData::Srem(operands)
            | InstructionKindData::Shl(operands)
            | InstructionKindData::Lshr(operands)
            | InstructionKindData::Ashr(operands)
            | InstructionKindData::And(operands)
            | InstructionKindData::Or(operands)
            | InstructionKindData::Xor(operands)
            | InstructionKindData::Fadd(operands)
            | InstructionKindData::Fsub(operands)
            | InstructionKindData::Fmul(operands)
            | InstructionKindData::Fdiv(operands)
            | InstructionKindData::Frem(operands) = &instruction.kind
        {
            return Self {
                id,
                module,
                ty: data.ty,
                operands,
            };
        }
        unreachable!("an admitted live arithmetic ID retains its binary payload")
    }
}

/// An owned match for the input pair of one placed integer binary operation.
///
/// The shape survives the transition from inspection to editing. This owns
/// the computation match and its dependencies. Only the editor can lend the
/// current operands at the matched instruction's insertion point.
#[derive(Branded)]
#[branded(Debug, Clone)]
pub struct IntegerOperandsTarget<S: IntegerShape, B: ModuleBrand> {
    computation: ComputationTarget<B>,
    shape: PhantomData<S>,
}

impl<S: IntegerShape, B: ModuleBrand> IntegerOperandsTarget<S, B> {
    /// Require another computation and its dependencies to stay current.
    #[must_use]
    pub fn depending_on(mut self, other: ComputationTarget<B>) -> Self {
        self.computation = self.computation.depending_on(other);
        self
    }

    /// Retain the revision of the verified read that supplied an analysis premise.
    pub fn with_analysis(mut self, read: VerifiedRead<'_, B>) -> IrResult<Self> {
        self.computation = self.computation.with_analysis(read)?;
        Ok(self)
    }
}

impl<'m, 'r, 'ctx, B, R> FnPatch<'m, 'r, 'ctx, B, R>
where
    B: ModuleBrand + 'ctx,
    R: FunctionAnalysisList<'ctx, B>,
    'ctx: 'm,
    'ctx: 'r,
{
    /// Lend the matched operation's current operands immediately before it.
    ///
    /// The match must still name a live instruction in this function with its
    /// original computation, placement and dependencies. A verified pass read
    /// establishes availability for these ordinary data uses, including uses
    /// from a dominating block. After an edit discards verification, enter a
    /// fresh read phase before requesting another loan. Missing verification
    /// and edge-defined results return [`BuilderError::OperandUnavailable`].
    ///
    /// The handler shares [`IrBuilder::with_position`]'s insertion restrictions
    /// and publication semantics. A typed ID can leave the handler. Its
    /// availability proof expires with the position.
    ///
    /// ```compile_fail
    /// use llvmkit_ir::{Available, BodyEditor, DynBrand, IntegerOperandsTarget, IntValueId, IrResult};
    /// fn escape<'point>(
    ///     editor: &mut BodyEditor<'_, DynBrand>,
    ///     target: &IntegerOperandsTarget<i32, DynBrand>,
    /// ) -> IrResult<Available<'point, IntValueId<i32, DynBrand>>> {
    ///     editor.with_integer_operands(target, |_, pair| Ok(pair.lhs()))
    /// }
    /// ```
    pub fn with_integer_operands<S, T, Handler>(
        &mut self,
        target: &IntegerOperandsTarget<S, B>,
        handler: Handler,
    ) -> IrResult<T>
    where
        S: IntegerShape,
        Handler: for<'point, 'loan> FnOnce(
            &mut IrBuilder<
                'loan,
                'm,
                B,
                PositionFolder<'loan, ConstantFolder>,
                At<'point, InPass<PositionedBefore>>,
                Dyn,
            >,
            SameOperands<Available<'point, S::Id<B>>>,
        ) -> IrResult<T>,
    {
        let module = self.module_mut().module_ref();
        let (anchor, mut builder) = self.verified_builder_before_match(&target.computation)?;
        builder.with_position(|at| {
            // Only a classified integer binary can create this target. Its
            // live identity retains the opcode and shape. Read the actual
            // operand cells under the protected loan, never a saved pair.
            let current = BinaryView::from_live_binary(anchor, module, module.value_data(anchor));
            let ordinary = |operand| {
                match &module.live_value_data_in_coherent_module(operand)?.kind {
                    ValueKindData::Constant(_) | ValueKindData::Argument { .. } => {}
                    ValueKindData::Instruction(def)
                        if !def.kind.is_terminator() && !def.kind.opcode().is_eh_pad() => {}
                    _ => return Err(IrError::from(BuilderError::OperandUnavailable)),
                }
                // Verifier::verifyDominatesUse already proved both ordinary
                // uses at this instruction. Their type is the result type.
                let id = S::result_id::<B>(module.id(), SealedValueSlot(operand));
                Ok(Available::new(id, CrateOnly(())))
            };
            let pair = SameOperands::from_admitted(
                ordinary(current.operands.lhs.get())?,
                ordinary(current.operands.rhs.get())?,
            );
            handler(at, pair)
        })
    }
}

macro_rules! integer_binary_flags {
    ($name:ident, no_wrap $flags:ident) => {
        impl<S: IntegerShape, B: ModuleBrand, C: Capability> $name<'_, S, B, C> {
            /// The no-wrap flags carried by this instruction.
            #[inline]
            pub fn flags(self) -> $flags {
                $flags {
                    nuw: self.has_no_unsigned_wrap(),
                    nsw: self.has_no_signed_wrap(),
                }
            }

            #[inline]
            pub fn has_no_unsigned_wrap(self) -> bool {
                self.view.operands.no_unsigned_wrap
            }

            #[inline]
            pub fn has_no_signed_wrap(self) -> bool {
                self.view.operands.no_signed_wrap
            }
        }

        impl<S: IntegerShape, B: ModuleBrand, C: Capability> OverflowingSeal
            for $name<'_, S, B, C>
        {
        }

        impl<'ctx, S: IntegerShape, B: ModuleBrand, C: Capability> OverflowingBinaryOperator<'ctx>
            for $name<'ctx, S, B, C>
        {
            #[inline]
            fn has_no_unsigned_wrap(self) -> bool {
                self.has_no_unsigned_wrap()
            }

            #[inline]
            fn has_no_signed_wrap(self) -> bool {
                self.has_no_signed_wrap()
            }
        }
    };
    ($name:ident, exact $flags:ident) => {
        impl<S: IntegerShape, B: ModuleBrand, C: Capability> $name<'_, S, B, C> {
            /// The exactness flag carried by this instruction.
            #[inline]
            pub fn flags(self) -> $flags {
                $flags::from_parts(self.is_exact())
            }

            #[inline]
            pub fn is_exact(self) -> bool {
                self.view.operands.is_exact
            }
        }

        impl<S: IntegerShape, B: ModuleBrand, C: Capability> ExactSeal for $name<'_, S, B, C> {}

        impl<'ctx, S: IntegerShape, B: ModuleBrand, C: Capability> PossiblyExactOperator<'ctx>
            for $name<'ctx, S, B, C>
        {
            #[inline]
            fn is_exact(&self) -> bool {
                $name::is_exact(*self)
            }
        }
    };
    ($name:ident, disjoint) => {
        impl<S: IntegerShape, B: ModuleBrand, C: Capability> $name<'_, S, B, C> {
            /// The disjoint flag carried by this instruction.
            #[inline]
            pub fn flags(self) -> OrFlags {
                OrFlags {
                    disjoint: self.is_disjoint(),
                }
            }

            #[inline]
            pub fn is_disjoint(self) -> bool {
                self.view.operands.disjoint
            }
        }
    };
    ($name:ident, none) => {};
}

macro_rules! binary_handle {
    ($(#[$docs:meta])* $name:ident, $kind:ident, $id:ident, $shape:ident, $at:ident, $dynamic:ident) => {
        #[doc = concat!("The scalar or vector observation of [`", stringify!($name), "`].")]
        pub type $kind<'ctx, B, C = Mutable> = ScalarOrVector<
            $name<'ctx, $dynamic, B, C>,
            $name<'ctx, VectorShape<$dynamic, LenDyn>, B, C>,
        >;

        $(#[$docs])*
        #[derive(Branded)]
        #[branded(Debug, Clone, Copy)]
        pub struct $name<'ctx, S: $shape, B: ModuleBrand, C: Capability = Mutable> {
            view: BinaryView<'ctx, B, C>,
            shape: PhantomData<S>,
        }

        impl<S: $shape, B: ModuleBrand, C: Capability> CapabilityOf for $name<'_, S, B, C> {
            type Capability = C;
        }

        impl<'ctx, S: $shape, B: ModuleBrand, C: Capability> $name<'ctx, S, B, C> {
            #[inline]
            pub(super) fn from_live_id(id: ValueSlot, module: ModuleRef<'ctx, B, C>, data: &'ctx ValueData) -> Self {
                Self { view: BinaryView::from_live_binary(id, module, data), shape: PhantomData }
            }

            #[inline]
            pub fn as_view(self) -> InstructionView<'ctx, B, C> {
                InstructionView::from_parts(self.view.id, self.view.module)
            }

            #[inline]
            pub fn id(self) -> $id<S, B> {
                $id::from_raw(self.view.module.id(), self.view.id)
            }

            /// Refine the exact runtime shape. Operands and result share it,
            /// so the comparison uses just the result type.
            #[inline]
            pub fn try_shape<T: $shape>(self) -> Option<$name<'ctx, T, B, C>> {
                let ty = Type::new(self.view.ty, self.view.module);
                T::matches(ty).then_some($name { view: self.view, shape: PhantomData })
            }
        }

        impl<'ctx, S: $at<'ctx, B, C>, B: ModuleBrand, C: Capability> $name<'ctx, S, B, C> {
            #[inline]
            pub fn lhs(self) -> S::Value {
                S::project(self.view.value(self.view.operands.lhs.get()), crate::CrateOnly(()))
            }

            #[inline]
            pub fn rhs(self) -> S::Value {
                S::project(self.view.value(self.view.operands.rhs.get()), crate::CrateOnly(()))
            }

            #[inline]
            pub fn operands(self) -> SameOperands<S::Value> {
                SameOperands::from_admitted(self.lhs(), self.rhs())
            }

            #[inline]
            pub fn result(self) -> S::Value {
                S::project(self.view.value(self.view.id), crate::CrateOnly(()))
            }
        }

        impl<S: $shape, B: ModuleBrand, C: Capability> sealed::Instruction for $name<'_, S, B, C> {}
        impl<'ctx, S: $at<'ctx, B, C>, B: ModuleBrand, C: Capability> BinaryOperands for $name<'ctx, S, B, C> {
            type Operand = S::Value;
            #[inline]
            fn operands(self) -> SameOperands<Self::Operand> { self.operands() }
        }
        impl<'ctx, S: $at<'ctx, B, C>, B: ModuleBrand, C: Capability> ProducesValue for $name<'ctx, S, B, C> {
            type ResultValue = S::Value;
            #[inline]
            fn result(self) -> Self::ResultValue { self.result() }
        }

        impl<'ctx, B: ModuleBrand, C: Capability> $kind<'ctx, B, C> {
            pub(super) fn as_view(&self) -> InstructionView<'ctx, B, C> {
                match self {
                    Self::Scalar(instruction) => instruction.as_view(),
                    Self::Vector(instruction) => instruction.as_view(),
                }
            }

            // Arithmetic publication gives both inputs the result's exact
            // type. Type-preserving edits retain it, including parser fixups.
            #[inline]
            pub(super) fn classify(id: ValueSlot, module: ModuleRef<'ctx, B, C>, ty: TypeSlot, operands: &'ctx BinaryOpData) -> Self {
                let view = BinaryView { id, module, ty, operands };
                if module.type_data(ty).as_vector().is_some() {
                    Self::Vector($name { view, shape: PhantomData })
                } else {
                    Self::Scalar($name { view, shape: PhantomData })
                }
            }

            pub(super) fn erased_result(self) -> Value<'ctx, B, C> {
                let view = match self {
                    Self::Scalar(instruction) => instruction.view,
                    Self::Vector(instruction) => instruction.view,
                };
                view.value(view.id)
            }
        }
    };
}

macro_rules! integer_binary_handle {
    ($(#[$docs:meta])* $name:ident, $kind:ident, $id:ident, $flag_family:ident $($flags:ident)?) => {
        binary_handle!($(#[$docs])* $name, $kind, $id, IntegerShape, IntegerShapeAt, IntDyn);
        integer_binary_flags!($name, $flag_family $($flags)?);

        impl<S: IntegerShape, B: ModuleBrand, C: Capability> $name<'_, S, B, C> {
            /// Retain the computation and shape for [`FnPatch::with_integer_operands`].
            pub fn operands_target(self) -> IrResult<IntegerOperandsTarget<S, B>> {
                Ok(IntegerOperandsTarget {
                    computation: ComputationInstruction::capture_match(self.as_view())?,
                    shape: PhantomData,
                })
            }
        }

        impl<S: IntegerShape, B: ModuleBrand, C: Capability> sealed::IntegerBinary for $name<'_, S, B, C> {}
        impl<'ctx, S: IntegerShapeAt<'ctx, B, C>, B: ModuleBrand, C: Capability> IntegerBinary for $name<'ctx, S, B, C> {}
    };
}

macro_rules! floating_binary_handle {
    ($(#[$docs:meta])* $name:ident, $kind:ident, $id:ident) => {
        binary_handle!($(#[$docs])* $name, $kind, $id, FloatingShape, FloatingShapeAt, FloatDyn);

        impl<S: FloatingShape, B: ModuleBrand, C: Capability> $name<'_, S, B, C> {
            /// The fast-math flags stored on this instruction.
            #[inline]
            pub fn fast_math_flags(self) -> FastMathFlags {
                self.view.operands.fmf
            }
        }

        impl<S: FloatingShape, B: ModuleBrand, C: Capability> sealed::FloatingBinary for $name<'_, S, B, C> {}
        impl<'ctx, S: FloatingShapeAt<'ctx, B, C>, B: ModuleBrand, C: Capability> FloatingBinary for $name<'ctx, S, B, C> {
            #[inline]
            fn fast_math_flags(self) -> FastMathFlags {
                self.fast_math_flags()
            }
        }
    };
}

integer_binary_handle!(
    /// A classified integer `add` with an admitted operand and result shape.
    AddInst, AddKind, AddId, no_wrap AddFlags
);
integer_binary_handle!(
    /// A classified integer `sub` with an admitted operand and result shape.
    SubInst, SubKind, SubId, no_wrap SubFlags
);

integer_binary_handle!(
    /// A classified integer `mul` with an admitted operand and result shape.
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{AddInst, DynBrand, MulInst};
    ///
    /// fn inspect_product(_: MulInst<'_, i32, DynBrand>) {}
    ///
    /// fn inspect_sum(sum: AddInst<'_, i32, DynBrand>) {
    ///     inspect_product(sum);
    /// }
    /// ```
    MulInst, MulKind, MulId, no_wrap MulFlags
);

integer_binary_handle!(
    /// A classified unsigned division.
    UdivInst, UdivKind, UdivId, exact UdivFlags
);
integer_binary_handle!(
    /// A classified signed division.
    SdivInst, SdivKind, SdivId, exact SdivFlags
);
integer_binary_handle!(
    /// A classified unsigned remainder.
    ///
    /// ```compile_fail,E0599
    /// use llvmkit_ir::{DynBrand, UremInst};
    ///
    /// fn remainder(inst: UremInst<'_, i32, DynBrand>) {
    ///     inst.is_exact();
    /// }
    /// ```
    UremInst, UremKind, UremId, none
);
integer_binary_handle!(
    /// A classified signed remainder.
    SremInst, SremKind, SremId, none
);
integer_binary_handle!(
    /// A classified logical left shift.
    ShlInst, ShlKind, ShlId, no_wrap ShlFlags
);
integer_binary_handle!(
    /// A classified logical right shift.
    LshrInst, LshrKind, LshrId, exact LshrFlags
);
integer_binary_handle!(
    /// A classified arithmetic right shift.
    AshrInst, AshrKind, AshrId, exact AshrFlags
);
integer_binary_handle!(
    /// A classified bitwise and.
    AndInst, AndKind, AndId, none
);
integer_binary_handle!(
    /// A classified bitwise or.
    OrInst, OrKind, OrId, disjoint
);
integer_binary_handle!(
    /// A classified bitwise xor.
    XorInst, XorKind, XorId, none
);

floating_binary_handle!(
    /// A classified floating-point `fadd` with equal operand and result types.
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{DynBrand, FaddInst, FsubId};
    /// fn subtract(op: FaddInst<'_, f32, DynBrand>) -> FsubId<f32, DynBrand> {
    ///     op.id()
    /// }
    /// ```
    FaddInst, FaddKind, FaddId
);

floating_binary_handle!(
    /// A classified floating-point `fsub` with equal operand and result types.
    FsubInst, FsubKind, FsubId
);

floating_binary_handle!(
    /// A classified floating-point `fmul` with equal operand and result types.
    FmulInst, FmulKind, FmulId
);

floating_binary_handle!(
    /// A classified floating-point `fdiv` with equal operand and result types.
    ///
    /// ```compile_fail,E0599
    /// use llvmkit_ir::{DynBrand, FdivInst};
    /// fn divide(op: FdivInst<'_, f32, DynBrand>) {
    ///     op.is_exact();
    /// }
    /// ```
    FdivInst, FdivKind, FdivId
);

floating_binary_handle!(
    /// A classified floating-point `frem` with equal operand and result types.
    FremInst, FremKind, FremId
);
