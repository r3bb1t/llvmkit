//! Semantic comparison views over the admitted operand type and its mask.

use core::marker::PhantomData;

use super::addr_space::{AddrSpace, SpaceDyn};
use super::capability::{Capability, CapabilityOf, Mutable};
use super::cmp_predicate::{CmpPredicate, FloatPredicate, IntPredicate};
use super::element::{PointerShape, VecElem};
use super::float_kind::{Bfloat, FloatDyn, FloatKind, Fp128, Half, PpcFp128, X86Fp80};
use super::fmf::FastMathFlags;
use super::instr_types::{CmpInstData, FcmpInstData, IcmpFlags};
use super::instruction::{InstructionKindData, InstructionView};
use super::int_width::{IntDyn, IntWidth};
use super::integer_binary::{
    BinaryOperands, InstructionSeal, IntegerShape, IntegerShapeAt, IntegerShapeProjection,
    ProducesValue, SameOperands, ScalarOrVector, VectorShape,
};
use super::module::{ModuleBrand, ModuleRef};
use super::r#type::{Type, TypeData, TypeSlot};
use super::value::{
    FloatValue, IsValue, PointerValue, Value, ValueData, ValueKindData, ValueSlot, VectorValue,
};
use super::value_id::{FcmpId, FloatValueId, IcmpId, PointerValueId, VectorValueId, ViewIn};
use super::vec_len::{LenDyn, VecLen};
use crate::{Branded, CrateOnly};

/// The shape of a comparison's operands and the corresponding result mask.
/// The result has one `i1` per operand lane, including the same scalability.
pub trait ComparisonShape: Copy + sealed::Shape {
    type OperandId<B: ModuleBrand>: for<'ctx> ViewIn<'ctx, B>;
    type Mask: IntegerShape;
}

/// A shape accepted by `icmp`, including pointers and vectors of pointers.
pub trait IntegerComparisonShape: ComparisonShape + sealed::Integer {}

/// A scalar or vector floating-point shape accepted by `fcmp`.
pub trait FloatingComparisonShape: ComparisonShape + sealed::Floating {}

/// The value projections for a comparison in one observation context.
pub trait ComparisonShapeAt<'ctx, B: ModuleBrand, C: Capability>:
    ComparisonShape<
        OperandId<B>: ViewIn<'ctx, B, View<C> = Self::Operand>,
        Mask: IntegerShapeAt<'ctx, B, C>,
    >
{
    type Operand: IsValue<'ctx, B, Capability = C>;
}

type ShapeOperand<'ctx, S, B, C> =
    <<S as ComparisonShape>::OperandId<B> as ViewIn<'ctx, B>>::View<C>;
type ShapeMask<'ctx, S, B, C> = <<S as ComparisonShape>::Mask as IntegerShapeAt<'ctx, B, C>>::Value;

impl<'ctx, S: ComparisonShape, B: ModuleBrand, C: Capability> ComparisonShapeAt<'ctx, B, C> for S
where
    ShapeOperand<'ctx, S, B, C>: IsValue<'ctx, B, Capability = C>,
    S::Mask: IntegerShapeAt<'ctx, B, C>,
{
    type Operand = ShapeOperand<'ctx, S, B, C>;
}

mod sealed {
    use super::*;

    pub trait Shape: Sized {
        fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool;

        fn project<'ctx, B: ModuleBrand, C: Capability>(
            value: Value<'ctx, B, C>,
            evidence: CrateOnly,
        ) -> ShapeOperand<'ctx, Self, B, C>
        where
            Self: ComparisonShape;
    }

    pub trait Integer {}
    pub trait Floating {}
}

impl<W: IntWidth> ComparisonShape for W {
    type OperandId<B: ModuleBrand> = <W as IntegerShape>::Id<B>;
    type Mask = bool;
}
impl<W: IntWidth> sealed::Shape for W {
    #[inline]
    fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
        <W as IntegerShapeProjection>::matches(ty)
    }

    #[inline]
    fn project<'ctx, B: ModuleBrand, C: Capability>(
        value: Value<'ctx, B, C>,
        evidence: CrateOnly,
    ) -> ShapeOperand<'ctx, Self, B, C> {
        <W as IntegerShapeProjection>::project(value, evidence)
    }
}
impl<W: IntWidth> sealed::Integer for W {}
impl<W: IntWidth> IntegerComparisonShape for W {}

impl<A: AddrSpace> ComparisonShape for PointerShape<A> {
    type OperandId<B: ModuleBrand> = PointerValueId<A, B>;
    type Mask = bool;
}
impl<A: AddrSpace> sealed::Shape for PointerShape<A> {
    #[inline]
    fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
        ty.data()
            .as_pointer()
            .is_some_and(|space| A::static_space().is_none_or(|expected| expected == space))
    }

    #[inline]
    fn project<'ctx, B: ModuleBrand, C: Capability>(
        value: Value<'ctx, B, C>,
        _: CrateOnly,
    ) -> ShapeOperand<'ctx, Self, B, C> {
        PointerValue::from_value_unchecked(value)
    }
}
impl<A: AddrSpace> sealed::Integer for PointerShape<A> {}
impl<A: AddrSpace> IntegerComparisonShape for PointerShape<A> {}

// Concrete float marker implementations keep the integer-width blanket
// implementation disjoint.
macro_rules! float_comparison_shape {
    ($($kind:ty),+ $(,)?) => {$(
        impl ComparisonShape for $kind {
            type OperandId<B: ModuleBrand> = FloatValueId<$kind, B>;
            type Mask = bool;
        }
        impl sealed::Shape for $kind {
            #[inline]
            fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
                match <$kind as FloatKind>::ieee_kind() {
                    Some(kind) => ty.kind_label() == kind,
                    None => ty.is_floating_point(),
                }
            }

            #[inline]
            fn project<'ctx, B: ModuleBrand, C: Capability>(
                value: Value<'ctx, B, C>,
                _: CrateOnly,
            ) -> ShapeOperand<'ctx, Self, B, C> {
                FloatValue::from_value_unchecked(value)
            }
        }
        impl sealed::Floating for $kind {}
        impl FloatingComparisonShape for $kind {}
    )+};
}
float_comparison_shape!(f32, f64, Half, Bfloat, Fp128, X86Fp80, PpcFp128, FloatDyn);

impl<E: ComparisonShape + VecElem, L: VecLen> ComparisonShape for VectorShape<E, L> {
    type OperandId<B: ModuleBrand> = VectorValueId<E, L, B>;
    type Mask = VectorShape<bool, L>;
}
impl<E: ComparisonShape + VecElem, L: VecLen> sealed::Shape for VectorShape<E, L> {
    fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
        let Some((element, minimum, scalable)) = ty.data().as_vector() else {
            return false;
        };
        L::static_count()
            .is_none_or(|count| count.known_min() == minimum && count.is_scalable() == scalable)
            && E::matches(Type::new(element, ty.module))
    }

    #[inline]
    fn project<'ctx, B: ModuleBrand, C: Capability>(
        value: Value<'ctx, B, C>,
        _: CrateOnly,
    ) -> ShapeOperand<'ctx, Self, B, C> {
        VectorValue::from_value_unchecked(value)
    }
}
impl<E: IntegerComparisonShape + VecElem, L: VecLen> sealed::Integer for VectorShape<E, L> {}
impl<E: IntegerComparisonShape + VecElem, L: VecLen> IntegerComparisonShape for VectorShape<E, L> {}
impl<E: FloatingComparisonShape + VecElem, L: VecLen> sealed::Floating for VectorShape<E, L> {}
impl<E: FloatingComparisonShape + VecElem, L: VecLen> FloatingComparisonShape
    for VectorShape<E, L>
{
}

#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
struct ComparisonView<'ctx, B: ModuleBrand, C: Capability> {
    id: ValueSlot,
    module: ModuleRef<'ctx, B, C>,
    operand_type: TypeSlot,
    result_type: TypeSlot,
}

impl<'ctx, B: ModuleBrand, C: Capability> ComparisonView<'ctx, B, C> {
    #[inline]
    fn new(
        id: ValueSlot,
        module: ModuleRef<'ctx, B, C>,
        result_type: TypeSlot,
        left: ValueSlot,
    ) -> Self {
        // The builder gives the operands one exact type and constructs the
        // mask from it. Type-preserving edits retain both facts.
        Self {
            id,
            module,
            operand_type: module.context().value_data(left).ty,
            result_type,
        }
    }

    #[inline]
    fn operand(self, id: ValueSlot) -> Value<'ctx, B, C> {
        Value::from_parts(id, self.module, self.operand_type)
    }

    #[inline]
    fn erased_result(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.result_type)
    }

    #[inline]
    fn as_view(self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }
}

macro_rules! comparison_handle {
    ($(#[$docs:meta])* $name:ident, $domain:ident, $id:ident, $payload:ident, $opcode:ident, $predicate:ident) => {
        $(#[$docs])*
        #[derive(Branded)]
        #[branded(Debug, Clone, Copy)]
        pub struct $name<'ctx, S: $domain, B: ModuleBrand, C: Capability = Mutable> {
            view: ComparisonView<'ctx, B, C>,
            payload: &'ctx $payload,
            shape: PhantomData<S>,
        }

        impl<S: $domain, B: ModuleBrand, C: Capability> CapabilityOf for $name<'_, S, B, C> {
            type Capability = C;
        }

        impl<'ctx, S: $domain, B: ModuleBrand, C: Capability> $name<'ctx, S, B, C> {
            #[inline]
            fn new(view: ComparisonView<'ctx, B, C>, payload: &'ctx $payload) -> Self {
                Self { view, payload, shape: PhantomData }
            }

            #[inline]
            pub(super) fn from_live_id(id: ValueSlot, module: ModuleRef<'ctx, B, C>, data: &'ctx ValueData) -> Self {
                if let ValueKindData::Instruction(instruction) = &data.kind
                    && let InstructionKindData::$opcode(payload) = &instruction.kind
                {
                    return Self::new(ComparisonView::new(id, module, data.ty, payload.lhs.get()), payload);
                }
                unreachable!("an admitted live comparison ID retains its opcode and shape")
            }

            #[inline]
            pub fn as_view(self) -> InstructionView<'ctx, B, C> {
                self.view.as_view()
            }

            /// The result with its type markers erased.
            #[inline]
            pub fn to_erased(self) -> Value<'ctx, B, C> {
                self.view.erased_result()
            }

            #[inline]
            pub fn id(self) -> $id<S, B> {
                $id::from_raw(self.view.module.id(), self.view.id)
            }

            /// Refine the operand type. The mask shape follows from it.
            #[inline]
            pub fn try_shape<T: $domain>(self) -> Option<$name<'ctx, T, B, C>> {
                let ty = Type::new(self.view.operand_type, self.view.module);
                T::matches(ty).then_some($name::new(self.view, self.payload))
            }

            #[inline]
            pub fn predicate(self) -> $predicate {
                self.payload.predicate
            }
        }

        impl<'ctx, S: $domain + ComparisonShapeAt<'ctx, B, C>, B: ModuleBrand, C: Capability> $name<'ctx, S, B, C> {
            #[inline]
            pub fn lhs(self) -> S::Operand {
                S::project(self.view.operand(self.payload.lhs.get()), CrateOnly(()))
            }

            #[inline]
            pub fn rhs(self) -> S::Operand {
                S::project(self.view.operand(self.payload.rhs.get()), CrateOnly(()))
            }

            #[inline]
            pub fn operands(self) -> SameOperands<S::Operand> {
                SameOperands::from_admitted(self.lhs(), self.rhs())
            }

            #[inline]
            pub fn result(self) -> ShapeMask<'ctx, S, B, C> {
                <S::Mask as IntegerShapeProjection>::project(self.to_erased(), CrateOnly(()))
            }
        }

        impl<S: $domain, B: ModuleBrand, C: Capability> InstructionSeal for $name<'_, S, B, C> {}
        impl<'ctx, S: $domain + ComparisonShapeAt<'ctx, B, C>, B: ModuleBrand, C: Capability> BinaryOperands for $name<'ctx, S, B, C> {
            type Operand = S::Operand;

            #[inline]
            fn operands(self) -> SameOperands<Self::Operand> { self.operands() }
        }
        impl<'ctx, S: $domain + ComparisonShapeAt<'ctx, B, C>, B: ModuleBrand, C: Capability> ProducesValue for $name<'ctx, S, B, C> {
            type ResultValue = ShapeMask<'ctx, S, B, C>;

            #[inline]
            fn result(self) -> Self::ResultValue { self.result() }
        }
    };
}

comparison_handle!(
    /// A classified `icmp` with admitted integer or pointer operands.
    IcmpInst, IntegerComparisonShape, IcmpId, CmpInstData, Icmp, IntPredicate
);
comparison_handle!(
    /// A classified `fcmp` with admitted floating-point operands.
    FcmpInst, FloatingComparisonShape, FcmpId, FcmpInstData, Fcmp, FloatPredicate
);

impl<S: IntegerComparisonShape, B: ModuleBrand, C: Capability> IcmpInst<'_, S, B, C> {
    #[inline]
    pub fn flags(self) -> IcmpFlags {
        IcmpFlags {
            samesign: self.has_same_sign(),
        }
    }

    #[inline]
    pub fn has_same_sign(self) -> bool {
        self.payload.samesign
    }
}

impl<S: FloatingComparisonShape, B: ModuleBrand, C: Capability> FcmpInst<'_, S, B, C> {
    #[inline]
    pub fn fast_math_flags(self) -> FastMathFlags {
        self.payload.fmf
    }
}

/// The operand shapes of an `icmp` discovered at runtime.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub enum IcmpKind<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    ScalarInteger(IcmpInst<'ctx, IntDyn, B, C>),
    VectorInteger(IcmpInst<'ctx, VectorShape<IntDyn, LenDyn>, B, C>),
    ScalarPointer(IcmpInst<'ctx, PointerShape<SpaceDyn>, B, C>),
    VectorPointer(IcmpInst<'ctx, VectorShape<PointerShape<SpaceDyn>, LenDyn>, B, C>),
}

impl<'ctx, B: ModuleBrand, C: Capability> IcmpKind<'ctx, B, C> {
    pub(super) fn classify(
        id: ValueSlot,
        module: ModuleRef<'ctx, B, C>,
        result_type: TypeSlot,
        payload: &'ctx CmpInstData,
    ) -> Self {
        let view = ComparisonView::new(id, module, result_type, payload.lhs.get());
        match module.type_data(view.operand_type) {
            TypeData::Integer { .. } => Self::ScalarInteger(IcmpInst::new(view, payload)),
            TypeData::Pointer { .. } => Self::ScalarPointer(IcmpInst::new(view, payload)),
            TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => {
                match module.type_data(*elem) {
                    TypeData::Integer { .. } => Self::VectorInteger(IcmpInst::new(view, payload)),
                    TypeData::Pointer { .. } => Self::VectorPointer(IcmpInst::new(view, payload)),
                    _ => unreachable!("published icmp has integer or pointer vector elements"),
                }
            }
            _ => unreachable!("published icmp has integer or pointer operands"),
        }
    }

    #[inline]
    fn parts(self) -> (ComparisonView<'ctx, B, C>, &'ctx CmpInstData) {
        match self {
            Self::ScalarInteger(instruction) => (instruction.view, instruction.payload),
            Self::VectorInteger(instruction) => (instruction.view, instruction.payload),
            Self::ScalarPointer(instruction) => (instruction.view, instruction.payload),
            Self::VectorPointer(instruction) => (instruction.view, instruction.payload),
        }
    }

    #[inline]
    pub fn as_view(self) -> InstructionView<'ctx, B, C> {
        self.parts().0.as_view()
    }

    #[inline]
    pub fn predicate(self) -> IntPredicate {
        self.parts().1.predicate
    }
}

/// The scalar or vector floating operand shape of a discovered `fcmp`.
pub type FcmpKind<'ctx, B, C = Mutable> = ScalarOrVector<
    FcmpInst<'ctx, FloatDyn, B, C>,
    FcmpInst<'ctx, VectorShape<FloatDyn, LenDyn>, B, C>,
>;

impl<'ctx, B: ModuleBrand, C: Capability> FcmpKind<'ctx, B, C> {
    pub(super) fn classify(
        id: ValueSlot,
        module: ModuleRef<'ctx, B, C>,
        result_type: TypeSlot,
        payload: &'ctx FcmpInstData,
    ) -> Self {
        let view = ComparisonView::new(id, module, result_type, payload.lhs.get());
        if module.type_data(view.operand_type).as_vector().is_some() {
            Self::Vector(FcmpInst::new(view, payload))
        } else {
            Self::Scalar(FcmpInst::new(view, payload))
        }
    }

    #[inline]
    fn parts(self) -> (ComparisonView<'ctx, B, C>, &'ctx FcmpInstData) {
        match self {
            Self::Scalar(instruction) => (instruction.view, instruction.payload),
            Self::Vector(instruction) => (instruction.view, instruction.payload),
        }
    }

    #[inline]
    pub fn as_view(self) -> InstructionView<'ctx, B, C> {
        self.parts().0.as_view()
    }

    #[inline]
    pub fn predicate(self) -> FloatPredicate {
        self.parts().1.predicate
    }
}

/// A comparison grouped for inspecting its predicate. Each arm retains the
/// classified operand shape.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub enum Cmp<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Integer(IcmpKind<'ctx, B, C>),
    Floating(FcmpKind<'ctx, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for Cmp<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> Cmp<'ctx, B, C> {
    #[inline]
    pub fn predicate(self) -> CmpPredicate {
        match self {
            Self::Integer(instruction) => CmpPredicate::Int(instruction.predicate()),
            Self::Floating(instruction) => CmpPredicate::Float(instruction.predicate()),
        }
    }

    /// Whether the opcode is `icmp`, including comparisons of pointers.
    #[inline]
    pub fn is_integer(self) -> bool {
        matches!(self, Self::Integer(_))
    }

    #[inline]
    pub fn as_view(self) -> InstructionView<'ctx, B, C> {
        match self {
            Self::Integer(instruction) => instruction.as_view(),
            Self::Floating(instruction) => instruction.as_view(),
        }
    }

    /// The scalar `i1` or vector mask with its type markers erased.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        match self {
            Self::Integer(instruction) => instruction.parts().0.erased_result(),
            Self::Floating(instruction) => instruction.parts().0.erased_result(),
        }
    }
}
