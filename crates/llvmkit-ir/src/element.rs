//! Sealed marker types for scalar vector / array element types.
//!
//! Mirrors the static-width split the integer side keeps between
//! [`IntWidth`](crate::IntWidth) (the bound a handle carries) and
//! [`StaticIntWidth`] (the projection subtrait that
//! can name a concrete [`IntType`](crate::IntType) from a module). Here the
//! same split describes the *element* of a typed vector or array.
//!
//! ## Rust scalars *are* the element markers
//!
//! A typed vector reads `VectorValue<i64, Len<4>>` and a typed array
//! `ArrayValue<f64, ArrLen<8>>` — the element type is spelled by the same
//! scalar marker the scalar handles use (`IntValue<i64>`,
//! `FloatValue<f64>`). Integer markers include arbitrary static [`Width<N>`]
//! and [`IntDyn`] for integer elements with a runtime width. Float markers
//! include `f32`, `f64`, [`Half`], [`Bfloat`], [`Fp128`], [`X86Fp80`], and
//! [`PpcFp128`]. [`ElemDyn`] leaves the element category open.
//!
//! [`PointerShape`] retains the address space of pointer elements. Nested
//! aggregate shapes use a separate projection.
//!
//! This module replaces two earlier, deleted scaffold modules
//! (`vector_element.rs` / `sized_element.rs`), whose element-type-as-*type-
//! handle* markers never got a const-generic consumer. They are unrelated to
//! today's [`VectorElement`](crate::VectorElement), the sealed bound on
//! [`VectorType::of`](crate::VectorType::of), which says which *type handles*
//! may be a vector's element; the markers here say which element a typed
//! vector or array *carries*.
//!
//! The base trait is **sealed** — the set of leaf element markers is closed,
//! not an extension point.

use core::marker::PhantomData;

use crate::addr_space::AddrSpace;
use crate::capability::Capability;
use crate::float_kind::{Bfloat, FloatDyn, Fp128, Half, PpcFp128, StaticFloatKind, X86Fp80};
use crate::int_width::{IntDyn, StaticIntWidth, Width};
use crate::module::{ModuleBrand, ModuleRef};
use crate::r#type::Type;
use crate::value::{FloatValue, IntValue, IntoErasedValue, IsValue, Value};

/// Base marker trait — the bound a typed vector/array handle's element
/// parameter carries. The element analog of [`IntWidth`](crate::IntWidth).
///
/// Implemented by the integer-width and float-kind markers, [`PointerShape`],
/// and [`ElemDyn`]. The set of element markers is sealed.
pub trait VecElem: sealed::Sealed + Copy + 'static + core::fmt::Debug {}

/// Element-erased marker. The handle still tracks its element type as
/// runtime data; this marker only signals "the type system does not know
/// the element." The default for a typed handle's element parameter, and
/// the element analog of [`IntDyn`].
///
/// Used by parsed IR and APIs that genuinely cannot be statically typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ElemDyn;
impl sealed::Sealed for ElemDyn {}
impl VecElem for ElemDyn {}

/// A pointer shape with a static or runtime address space. It carries no
/// pointee or memory-access schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PointerShape<A: AddrSpace>(PhantomData<A>);

impl<A: AddrSpace> sealed::Sealed for PointerShape<A> {}
impl<A: AddrSpace> VecElem for PointerShape<A> {}

/// Unforgeable in-crate witness gating [`StaticVecElem::wrap_value`] — the raw,
/// unchecked `Value` → typed scalar-handle wrap. The type is public so it can
/// name that public trait method's parameter, but it is constructible only
/// inside this crate (`WrapWitness::new` is `pub(crate)`), so external safe
/// code cannot invoke the wrap and forge a scalar handle whose element marker
/// contradicts its runtime type. The only in-crate callers (the typed
/// `extract` builders) already hold a `Value` whose element type provably
/// matches `E`; every other external `Value` → typed-handle path is the
/// *checked* `TryFrom`.
#[derive(Debug)]
pub struct WrapWitness(());

impl WrapWitness {
    #[inline]
    pub(crate) fn new() -> Self {
        Self(())
    }
}

/// Projection subtrait — element markers whose element type is known at
/// compile time AND whose IR type / value handle can be projected from a
/// [`Module`](crate::Module) without an extra runtime parameter. The element
/// analog of [`StaticIntWidth`] /
/// [`StaticFloatKind`].
///
/// Parameterised over `'ctx, B` so the associated value type can name them.
/// Not implemented for [`ElemDyn`] — there is no single static element type
/// for an erased handle.
pub trait StaticVecElem<'ctx, B: ModuleBrand>: VecElem + sealed::Static {
    /// The scalar value handle for this element: what `extractelement`
    /// returns and what `insertelement` / `splat` accept. `IntValue` for the
    /// int markers, `FloatValue` for the float markers.
    ///
    /// [`IntoErasedValue`] is bound alongside [`IsValue`] because the typed
    /// vector builders forward this handle into the erased element operand of
    /// `insert_element` / `vector_splat_dyn`, which is what that
    /// bound spells. Every [`IsValue`] handle satisfies it.
    type Value: IsValue<'ctx, B> + IntoErasedValue<'ctx, B> + Copy;

    /// Project the marker into the matching erased element [`Type`] from the
    /// caller's module, at that module reference's capability.
    fn element_ir_type<C: Capability>(module: ModuleRef<'ctx, B, C>) -> Type<'ctx, B, C>;

    /// Wrap a [`Value`] known-by-construction to have this element type into
    /// the typed scalar handle. Unchecked — the [`WrapWitness`] gates this to
    /// in-crate callers that hold that proof; external code uses the checked
    /// `TryFrom` narrowing instead.
    fn wrap_value(v: Value<'ctx, B>, witness: WrapWitness) -> Self::Value;
}

// Int scalar markers. Concrete per-marker impls (not a blanket
// `impl<W: StaticIntWidth> VecElem for W`) so the float blanket below cannot
// collide on coherence.
macro_rules! impl_vec_elem_int {
    ($($ty:ty),+ $(,)?) => { $(
        impl sealed::Sealed for $ty {}
        impl sealed::Static for $ty {}
        impl VecElem for $ty {}
        impl<'ctx, B: ModuleBrand + 'ctx> StaticVecElem<'ctx, B> for $ty {
            type Value = IntValue<'ctx, $ty, B>;
            #[inline]
            fn element_ir_type<C: Capability>(module: ModuleRef<'ctx, B, C>) -> Type<'ctx, B, C> {
                <$ty as StaticIntWidth>::ir_type(module).as_type()
            }
            #[inline]
            fn wrap_value(v: Value<'ctx, B>, _witness: WrapWitness) -> Self::Value {
                IntValue::<$ty, B>::from_value_unchecked(v)
            }
        }
    )+ };
}
impl_vec_elem_int!(bool, i8, i16, i32, i64, i128);

impl sealed::Sealed for IntDyn {}
impl VecElem for IntDyn {}

impl<const N: u32> sealed::Sealed for Width<N> {}
impl<const N: u32> sealed::Static for Width<N> {}
impl<const N: u32> VecElem for Width<N> {}
impl<'ctx, const N: u32, B: ModuleBrand> StaticVecElem<'ctx, B> for Width<N> {
    type Value = IntValue<'ctx, Self, B>;

    #[inline]
    fn element_ir_type<C: Capability>(module: ModuleRef<'ctx, B, C>) -> Type<'ctx, B, C> {
        Self::ir_type(module).as_type()
    }

    #[inline]
    fn wrap_value(value: Value<'ctx, B>, _witness: WrapWitness) -> Self::Value {
        IntValue::from_value_unchecked(value)
    }
}

// Float markers. Concrete per-marker impls for the same coherence reason.
macro_rules! impl_vec_elem_float {
    ($($ty:ty),+ $(,)?) => { $(
        impl sealed::Sealed for $ty {}
        impl sealed::Static for $ty {}
        impl VecElem for $ty {}
        impl<'ctx, B: ModuleBrand + 'ctx> StaticVecElem<'ctx, B> for $ty {
            type Value = FloatValue<'ctx, $ty, B>;
            #[inline]
            fn element_ir_type<C: Capability>(module: ModuleRef<'ctx, B, C>) -> Type<'ctx, B, C> {
                <$ty as StaticFloatKind>::ir_type(module).as_type()
            }
            #[inline]
            fn wrap_value(v: Value<'ctx, B>, _witness: WrapWitness) -> Self::Value {
                FloatValue::<$ty, B>::from_value_unchecked(v)
            }
        }
    )+ };
}
impl_vec_elem_float!(f32, f64, Half, Bfloat, Fp128, X86Fp80, PpcFp128);

impl sealed::Sealed for FloatDyn {}
impl VecElem for FloatDyn {}

mod sealed {
    pub trait Sealed {}
    pub trait Static {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_vec_elem_projects_scalar_element_types() {
        let m = crate::module_new!("element-marker").expect("fresh module");
        let module = m.capability_ref();
        assert_eq!(
            <i32 as StaticVecElem<'_, _>>::element_ir_type(module),
            m.i32_type().as_type(),
        );
        assert_eq!(
            <f32 as StaticVecElem<'_, _>>::element_ir_type(module),
            m.f32_type().as_type(),
        );
    }
}
