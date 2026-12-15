//! Exact floating-point values shared by arithmetic and comparison inputs.

use super::capability::Capability;
use super::element::VecElem;
use super::float_kind::FloatKind;
use super::integer_binary::VectorShape;
use super::module::{ModuleBrand, ModuleId};
use super::r#type::Type;
use super::value::{FloatValue, IsValue, SealedValueSlot, Value, VectorValue};
use super::value_id::{FloatValueId, VectorValueId, ViewIn};
use super::vec_len::VecLen;

/// A scalar or vector floating-point shape. Its ID provides the authoritative view
/// projection, including the observation capability.
///
/// ```compile_fail,E0277
/// use llvmkit_ir::{DynBrand, FmulInst, FloatDyn, Len, VectorShape};
/// fn integer_lanes(op: FmulInst<'_, FloatDyn, DynBrand>) {
///     op.try_shape::<VectorShape<i32, Len<4>>>();
/// }
/// ```
pub trait FloatingShape: Copy + sealed::Shape {
    type Id<B: ModuleBrand>: for<'ctx> ViewIn<'ctx, B>;
}

/// A floating-point shape projected in one observation context.
pub trait FloatingShapeAt<'ctx, B: ModuleBrand, C: Capability>:
    FloatingShape<Id<B>: ViewIn<'ctx, B, View<C> = Self::Value>>
{
    type Value: FloatingValue<'ctx, B, Shape = Self, Id = Self::Id<B>, Capability = C>;
}

type ShapeValue<'ctx, S, B, C> = <<S as FloatingShape>::Id<B> as ViewIn<'ctx, B>>::View<C>;

impl<'ctx, B: ModuleBrand, C: Capability, S: FloatingShape> FloatingShapeAt<'ctx, B, C> for S
where
    ShapeValue<'ctx, S, B, C>: FloatingValue<'ctx, B, Shape = S, Id = S::Id<B>, Capability = C>,
{
    type Value = ShapeValue<'ctx, S, B, C>;
}

/// A value with floating-point shape and a capability-preserving persistent ID.
pub trait FloatingValue<'ctx, B: ModuleBrand>: IsValue<'ctx, B> + sealed::FloatingValue {
    type Shape: FloatingShape<Id<B> = Self::Id>;
    type Id: ViewIn<'ctx, B, View<Self::Capability> = Self>;
    fn id(self) -> Self::Id;
}

mod sealed {
    use super::*;

    pub trait Shape: Sized {
        fn result_id<B: ModuleBrand>(tag: ModuleId, slot: SealedValueSlot) -> Self::Id<B>
        where
            Self: FloatingShape;

        fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool;

        fn project<'ctx, B: ModuleBrand, C: Capability>(
            value: Value<'ctx, B, C>,
            evidence: crate::CrateOnly,
        ) -> ShapeValue<'ctx, Self, B, C>
        where
            Self: FloatingShape;
    }

    pub trait FloatingValue {}
}

pub(super) use sealed::Shape as FloatingShapeProjection;

impl<K: FloatKind> FloatingShape for K {
    type Id<B: ModuleBrand> = FloatValueId<K, B>;
}

impl<K: FloatKind> sealed::Shape for K {
    #[inline]
    fn result_id<B: ModuleBrand>(
        tag: ModuleId,
        slot: SealedValueSlot,
    ) -> <Self as FloatingShape>::Id<B> {
        FloatValueId::from_raw(tag, slot.0)
    }

    #[inline]
    fn matches<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
        match K::ieee_kind() {
            Some(kind) => ty.kind_label() == kind,
            None => ty.is_floating_point(),
        }
    }

    #[inline]
    fn project<'ctx, B: ModuleBrand, C: Capability>(
        value: Value<'ctx, B, C>,
        _: crate::CrateOnly,
    ) -> ShapeValue<'ctx, Self, B, C> {
        FloatValue::from_value_unchecked(value)
    }
}

impl<K: FloatKind, B: ModuleBrand, C: Capability> sealed::FloatingValue
    for FloatValue<'_, K, B, C>
{
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> FloatingValue<'ctx, B>
    for FloatValue<'ctx, K, B, C>
{
    type Shape = K;
    type Id = FloatValueId<K, B>;

    #[inline]
    fn id(self) -> Self::Id {
        self.id()
    }
}

impl<E: VecElem + FloatKind, L: VecLen> FloatingShape for VectorShape<E, L> {
    type Id<B: ModuleBrand> = VectorValueId<E, L, B>;
}

impl<E: VecElem + FloatKind, L: VecLen> sealed::Shape for VectorShape<E, L> {
    #[inline]
    fn result_id<B: ModuleBrand>(
        tag: ModuleId,
        slot: SealedValueSlot,
    ) -> <Self as FloatingShape>::Id<B> {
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

impl<E: VecElem + FloatKind, L: VecLen, B: ModuleBrand, C: Capability> sealed::FloatingValue
    for VectorValue<'_, E, L, B, C>
{
}
impl<'ctx, E: VecElem + FloatKind, L: VecLen, B: ModuleBrand, C: Capability> FloatingValue<'ctx, B>
    for VectorValue<'ctx, E, L, B, C>
{
    type Shape = VectorShape<E, L>;
    type Id = VectorValueId<E, L, B>;

    #[inline]
    fn id(self) -> Self::Id {
        self.id()
    }
}
