//! Per-kind typed type handles + refinement enums. Mirrors
//! `llvm/include/llvm/IR/DerivedTypes.h`.
//!
//! Each handle (`IntType<'ctx>`, `FloatType<'ctx>`, ...) is a
//! `(TypeSlot, ModuleRef<'ctx>)` record. Both fields are themselves `Hash`
//! and `Eq`, so every handle derives the full
//! `Copy + Clone + PartialEq + Eq + Hash + Debug` surface without any
//! hand-written impls.
//!
//! Per-kind accessors call into the internal `TypeData::as_*` projection helpers
//! and `expect("<kind> invariant")` on the result. The by-construction
//! type-state invariant is named in exactly one place per accessor; no
//! `_ => unreachable!()` arms anywhere.
//!
//! Refinement enums mentioned in the IR foundation plan (Pivot 4):
//!
//! - [`SizedType`] - types you can `alloca` / `load` / `store`. Built via
//!   `TryFrom<Type>`; rejects function / label / metadata / token / void
//!   / opaque-struct / unsized-vector.
//! - [`BasicTypeEnum`] - first-class types that may hold SSA values
//!   (every `TypeID` except function, label, metadata, token, void, and
//!   opaque struct, per LangRef).
//! - [`AggregateType`] - array or struct (vectors deliberately
//!   excluded, matching `Type.h` + LangRef).
//! - [`BasicMetadataTypeEnum`] - basic + metadata, used for variadic
//!   intrinsic argument typing.

use crate::Branded;
use core::fmt;
use core::iter::FusedIterator;
use core::num::NonZeroU32;

use super::capability::{Capability, CapabilityOf, Mutable};
use super::error::{IrError, IrResult, TypeKindLabel};
use super::intrinsics::{
    double_elements_vector_type, extend_integer_type, one_nth_vector_type, subdivide_vector_type,
    trunc_argument_type, vector_of_bitcasts_to_int,
};
use super::module::{ModuleBrand, ModuleRef};
use super::r#type::{ElementCount, Type, TypeData, TypeKind, TypeSlot, TypeSlotAccess};
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

use super::addr_space::{AddrSpace, AddressSpace, Space, SpaceDyn};
use super::array_len::{ArrLenDyn, ArrayLen};
use super::element::{ElemDyn, VecElem};
use super::float_kind::{Bfloat, FloatDyn, FloatKind, Fp128, Half, PpcFp128, X86Fp80};
use super::int_width::{IntDyn, IntWidth};
use super::struct_body_state::{StructBodyDyn, StructBodyState};
use super::r#type::{IrType, sealed};
use super::vec_len::{LenDyn, VecLen};

// --------------------------------------------------------------------------
// Per-kind handles
// --------------------------------------------------------------------------

macro_rules! decl_type_handle {
    (
        $(#[$attr:meta])*
        $name:ident, $label:ident, predicate $pred:expr
    ) => {
        $(#[$attr])*
        #[derive(Branded)]
        pub struct $name<'ctx, B: ModuleBrand, C: Capability = Mutable> {
            id: TypeSlot,
            pub(super) module: ModuleRef<'ctx, B, C>,
        }

        impl<B: ModuleBrand, C: Capability> CapabilityOf for $name<'_, B, C> {
            type Capability = C;
        }

        impl<'ctx, B: ModuleBrand, C: Capability> $name<'ctx, B, C> {
            #[inline]
            pub(super) fn new<M>(id: TypeSlot, module: M) -> Self
            where
                M: Into<ModuleRef<'ctx, B, C>>,
            {
                Self { id, module: module.into() }
            }

            /// Widen to the erased [`Type`] handle.
            #[inline]
            pub fn as_type(self) -> Type<'ctx, B, C> {
                Type::new(self.id, self.module)
            }

            /// Drop to [`ReadOnly`](crate::ReadOnly). Always sound: reading
            /// is a subset of mutating.
            #[inline]
            pub fn read_only(self) -> $name<'ctx, B, crate::ReadOnly> {
                $name { id: self.id, module: self.module.read_only() }
            }
        }

        impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for $name<'ctx, B, C> {}
        impl<'ctx, B: ModuleBrand, C: Capability> IrType<'ctx, B> for $name<'ctx, B, C> {
            #[inline]
            fn as_type(self) -> Type<'ctx, B, C> { self.as_type() }
        }
        impl<'ctx, B: ModuleBrand, C: Capability> fmt::Display for $name<'ctx, B, C> {
            #[inline]
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                <Type<'ctx, B, C> as fmt::Display>::fmt(&self.as_type(), f)
            }
        }

        impl<'ctx, B: ModuleBrand, C: Capability> From<$name<'ctx, B, C>> for Type<'ctx, B, C> {
            #[inline]
            fn from(t: $name<'ctx, B, C>) -> Self { t.as_type() }
        }

        impl<'ctx, B: ModuleBrand, C: Capability> TryFrom<Type<'ctx, B, C>> for $name<'ctx, B, C> {
            type Error = IrError;
            #[inline]
            fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
                let pred: fn(&TypeData) -> bool = $pred;
                if pred(t.data()) {
                    Ok(Self { id: t.slot_trusting_same_module(), module: t.module })
                } else {
                    Err(IrError::TypeMismatch {
                        expected: TypeKindLabel::$label,
                        got: t.kind_label(),
                    })
                }
            }
        }
    };
}

decl_type_handle!(
    /// `void`. Mirrors `Type::getVoidTy`.
    VoidType, Void,
    predicate |d| matches!(d, TypeData::Void)
);
// `IntType<'ctx, W>` is hand-written below to carry the width marker;
// `FloatType<'ctx, K>` similarly carries the IEEE-kind marker.
/// Opaque pointer (`ptr`, `ptr addrspace(N)`). Mirrors `PointerType`
/// (`DerivedTypes.h`).
///
/// The `A: AddrSpace` marker carries the address space at the type level:
/// `PointerType<'ctx, Space<0>>` is `ptr`, `PointerType<'ctx, Space<3>>` is
/// `ptr addrspace(3)`, and `PointerType<'ctx, SpaceDyn>` is a pointer type whose
/// address space only run-time data knows (one made from a run-time number, or
/// parsed). Hand-written rather than `decl_type_handle!`, as [`IntType`] is, to
/// carry the marker.
pub struct PointerType<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability = Mutable> {
    id: TypeSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    _a: PhantomData<A>,
}

// Manual impls, as for `IntType`: a `derive` would bound `A`.
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> Clone for PointerType<'ctx, A, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> Copy for PointerType<'ctx, A, B, C> {}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> PartialEq for PointerType<'ctx, A, B, C> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> Eq for PointerType<'ctx, A, B, C> {}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> Hash for PointerType<'ctx, A, B, C> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> fmt::Debug for PointerType<'ctx, A, B, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PointerType")
            .field("id", &self.id)
            .field("space", &A::static_space())
            .finish()
    }
}
impl<A: AddrSpace, B: ModuleBrand, C: Capability> CapabilityOf for PointerType<'_, A, B, C> {
    type Capability = C;
}

impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> PointerType<'ctx, A, B, C> {
    #[inline]
    pub(super) fn new<M>(id: TypeSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            _a: PhantomData,
        }
    }

    /// Widen to the erased [`Type`] handle.
    #[inline]
    pub fn as_type(self) -> Type<'ctx, B, C> {
        Type::new(self.id, self.module)
    }

    /// Drop to [`ReadOnly`](crate::ReadOnly). Always sound: reading is a
    /// subset of mutating.
    #[inline]
    pub fn read_only(self) -> PointerType<'ctx, A, B, crate::ReadOnly> {
        PointerType::new(self.id, self.module.read_only())
    }

    /// Forget the static address space: the same pointer type, marked
    /// [`SpaceDyn`]. Never implicit (the no-silent-erasure rule).
    #[inline]
    pub fn as_dyn(self) -> PointerType<'ctx, SpaceDyn, B, C> {
        PointerType::new(self.id, self.module)
    }

    /// Crate-internal: this pointer type admitted at `module` and re-minted
    /// at its capability. See `Type::admitted_at`.
    #[inline]
    pub(crate) fn admitted_at<C2: Capability>(
        self,
        module: ModuleRef<'ctx, B, C2>,
    ) -> IrResult<PointerType<'ctx, A, B, C2>> {
        Ok(PointerType::new(self.slot_in(module.id())?, module))
    }
}

impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> sealed::Sealed
    for PointerType<'ctx, A, B, C>
{
}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> IrType<'ctx, B>
    for PointerType<'ctx, A, B, C>
{
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> fmt::Display
    for PointerType<'ctx, A, B, C>
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        <Type<'ctx, B, C> as fmt::Display>::fmt(&self.as_type(), f)
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> From<PointerType<'ctx, A, B, C>>
    for Type<'ctx, B, C>
{
    #[inline]
    fn from(t: PointerType<'ctx, A, B, C>) -> Self {
        t.as_type()
    }
}

/// A pointer type of any address space for [`SpaceDyn`]; for `Space<N>`, only
/// one in address space `N` (`IrError::AddressSpaceMismatch` otherwise).
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> TryFrom<Type<'ctx, B, C>>
    for PointerType<'ctx, A, B, C>
{
    type Error = IrError;
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        let Some(got) = t.data().as_pointer() else {
            return Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Pointer,
                got: t.kind_label(),
            });
        };
        if let Some(expected) = A::static_space()
            && expected != got
        {
            return Err(IrError::AddressSpaceMismatch { expected, got });
        }
        Ok(Self::new(t.slot_trusting_same_module(), t.module))
    }
}

/// Narrow a run-time-space pointer type to `Space<N>`, checking its address
/// space.
impl<'ctx, const N: u32, B: ModuleBrand, C: Capability> TryFrom<PointerType<'ctx, SpaceDyn, B, C>>
    for PointerType<'ctx, Space<N>, B, C>
{
    type Error = IrError;
    #[inline]
    fn try_from(t: PointerType<'ctx, SpaceDyn, B, C>) -> IrResult<Self> {
        Self::try_from(t.as_type())
    }
}
// `ArrayType<'ctx, E, L>` is hand-written below: the `E: VecElem` /
// `L: ArrayLen` markers pin the element type and element count at the type
// level, mirroring `VectorType<'ctx, E, L>` (arrays differ in the length —
// a `usize` static one, a `u64` run-time one — and the `ArrLen`/`ArrLenDyn`
// marker family). Existing
// `ArrayType<'ctx>` references resolve to `ArrayType<'ctx, ElemDyn,
// ArrLenDyn>` via the defaults.
/// `[N x T]` array. Mirrors `ArrayType` (`DerivedTypes.h`).
///
/// The `E: VecElem` marker (default [`ElemDyn`]) pins the element type and
/// `L: ArrayLen` marker (default [`ArrLenDyn`]) pins the element count at
/// the type level. `ArrayType<'ctx>` (both markers erased) is the dynamic
/// handle parsed IR lands in; `ArrayType<'ctx, i32, ArrLen<4>>` is a
/// statically typed `[4 x i32]`, and builder call sites can reject a shape
/// mismatch at compile time. Runtime-checked defaults keep existing call
/// sites working. Array lengths are `u64` (mirroring
/// `ArrayType::getNumElements`).
pub struct ArrayType<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability = Mutable> {
    id: TypeSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    pub(super) _e: PhantomData<E>,
    pub(super) _l: PhantomData<L>,
}

// Manual derives — a `derive` would require `E: Trait` / `L: Trait` on the
// impls; the manual versions avoid leaking those bounds to consumers
// (`PhantomData<E>` / `PhantomData<L>` are trivially `Copy`/`Eq`/`Hash`).
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability> Clone
    for ArrayType<'ctx, E, L, B, C>
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability> Copy
    for ArrayType<'ctx, E, L, B, C>
{
}
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability> PartialEq
    for ArrayType<'ctx, E, L, B, C>
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module
    }
}
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability> Eq
    for ArrayType<'ctx, E, L, B, C>
{
}
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability> Hash
    for ArrayType<'ctx, E, L, B, C>
{
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
    }
}
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability> fmt::Debug
    for ArrayType<'ctx, E, L, B, C>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArrayType").field("id", &self.id).finish()
    }
}
impl<E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability> CapabilityOf
    for ArrayType<'_, E, L, B, C>
{
    type Capability = C;
}

impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand + 'ctx, C: Capability>
    ArrayType<'ctx, E, L, B, C>
{
    #[inline]
    pub(super) fn new<M>(id: TypeSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            _e: PhantomData,
            _l: PhantomData,
        }
    }

    /// Widen to the erased [`Type`] handle.
    #[inline]
    pub fn as_type(self) -> Type<'ctx, B, C> {
        Type::new(self.id, self.module)
    }

    /// Erase both markers, producing the fully dynamic handle. Preserves the
    /// runtime element type / element count but loses the static guarantees.
    #[inline]
    pub fn as_dyn(self) -> ArrayType<'ctx, ElemDyn, ArrLenDyn, B, C> {
        ArrayType {
            id: self.id,
            module: self.module,
            _e: PhantomData,
            _l: PhantomData,
        }
    }
}

impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand, C: Capability> sealed::Sealed
    for ArrayType<'ctx, E, L, B, C>
{
}
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand + 'ctx, C: Capability> IrType<'ctx, B>
    for ArrayType<'ctx, E, L, B, C>
{
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand + 'ctx, C: Capability> fmt::Display
    for ArrayType<'ctx, E, L, B, C>
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        <Type<'ctx, B, C> as fmt::Display>::fmt(&self.as_type(), f)
    }
}
impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand + 'ctx, C: Capability>
    From<ArrayType<'ctx, E, L, B, C>> for Type<'ctx, B, C>
{
    #[inline]
    fn from(t: ArrayType<'ctx, E, L, B, C>) -> Self {
        t.as_type()
    }
}
// Only the fully-erased form has a `TryFrom<Type>` (mirrors
// `IntType<IntDyn>`): a typed handle would need to check the runtime shape,
// which the length narrowing on `ArrayValue` handles instead.
impl<'ctx, B: ModuleBrand, C: Capability> TryFrom<Type<'ctx, B, C>>
    for ArrayType<'ctx, ElemDyn, ArrLenDyn, B, C>
{
    type Error = IrError;
    #[inline]
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        if matches!(t.data(), TypeData::Array { .. }) {
            Ok(Self {
                id: t.slot_trusting_same_module(),
                module: t.module,
                _e: PhantomData,
                _l: PhantomData,
            })
        } else {
            Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Array,
                got: t.kind_label(),
            })
        }
    }
}
// `StructType<'ctx, B = StructBodyDyn>` is hand-written below: the
// `B: StructBodyState` parameter expresses the body-set typestate
// (Doctrine D1 -- see `struct_body_state.rs`). Existing
// `StructType<'ctx>` references resolve to `StructType<'ctx,
// StructBodyDyn>` via the default.
/// Literal or identified struct. Mirrors `StructType` in
/// `llvm/include/llvm/IR/DerivedTypes.h`.
///
/// The `Body` parameter (default [`crate::StructBodyDyn`]) records the
/// body information carried by this view. [`crate::TypeWriter::opaque_struct`] yields a
/// `StructType<'ctx, Opaque>` when the body is absent.
/// [`crate::TypeWriter::set_struct_body`] admits the current body again
/// and produces a `StructType<'ctx, BodySet>` on success. Other copies of
/// the declaration may survive it. The runtime-checked default keeps parsed-IR /
/// literal-struct call sites working without churn.
pub struct StructType<'ctx, Body: StructBodyState, B: ModuleBrand, C: Capability = Mutable> {
    id: TypeSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    pub(super) _b: core::marker::PhantomData<Body>,
}

impl<'ctx, Body: StructBodyState, B: ModuleBrand, C: Capability> Clone
    for StructType<'ctx, Body, B, C>
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, Body: StructBodyState, B: ModuleBrand, C: Capability> Copy
    for StructType<'ctx, Body, B, C>
{
}
impl<'ctx, Body: StructBodyState, B: ModuleBrand, C: Capability> PartialEq
    for StructType<'ctx, Body, B, C>
{
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module
    }
}
impl<'ctx, Body: StructBodyState, B: ModuleBrand, C: Capability> Eq
    for StructType<'ctx, Body, B, C>
{
}
impl<'ctx, Body: StructBodyState, B: ModuleBrand, C: Capability> core::hash::Hash
    for StructType<'ctx, Body, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
    }
}
impl<'ctx, Body: StructBodyState, B: ModuleBrand, C: Capability> core::fmt::Debug
    for StructType<'ctx, Body, B, C>
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StructType").field("id", &self.id).finish()
    }
}
impl<Body: StructBodyState, B: ModuleBrand, C: Capability> CapabilityOf
    for StructType<'_, Body, B, C>
{
    type Capability = C;
}

impl<'ctx, Body: StructBodyState, B: ModuleBrand + 'ctx, C: Capability>
    StructType<'ctx, Body, B, C>
{
    #[inline]
    pub(super) fn new<M>(id: TypeSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            _b: core::marker::PhantomData,
        }
    }

    /// Crate-internal: this struct type admitted at `module` and re-minted at
    /// its capability. See `Type::admitted_at`.
    #[inline]
    pub(crate) fn admitted_at<C2: Capability>(
        self,
        module: ModuleRef<'ctx, B, C2>,
    ) -> IrResult<StructType<'ctx, Body, B, C2>> {
        Ok(StructType::new(self.slot_in(module.id())?, module))
    }

    /// Re-tag the body-state marker. Crate-internal: only
    /// [`crate::TypeWriter::set_struct_body`] flips the public marker.
    #[inline]
    pub(super) fn retag<Body2: StructBodyState>(self) -> StructType<'ctx, Body2, B, C> {
        StructType {
            id: self.id,
            module: self.module,
            _b: core::marker::PhantomData,
        }
    }

    /// Erase the body-state marker.
    #[inline]
    pub fn as_dyn(self) -> StructType<'ctx, StructBodyDyn, B, C> {
        self.retag::<StructBodyDyn>()
    }

    /// Widen to the erased [`Type`] handle.
    #[inline]
    pub fn as_type(self) -> Type<'ctx, B, C> {
        Type::new(self.id, self.module)
    }
}

impl<'ctx, Body: StructBodyState, B: ModuleBrand, C: Capability> sealed::Sealed
    for StructType<'ctx, Body, B, C>
{
}
impl<'ctx, Body: StructBodyState, B: ModuleBrand + 'ctx, C: Capability> IrType<'ctx, B>
    for StructType<'ctx, Body, B, C>
{
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}
impl<'ctx, Body: StructBodyState, B: ModuleBrand + 'ctx, C: Capability> fmt::Display
    for StructType<'ctx, Body, B, C>
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        <Type<'ctx, B, C> as fmt::Display>::fmt(&self.as_type(), f)
    }
}
impl<'ctx, Body: StructBodyState, B: ModuleBrand + 'ctx, C: Capability>
    From<StructType<'ctx, Body, B, C>> for Type<'ctx, B, C>
{
    #[inline]
    fn from(t: StructType<'ctx, Body, B, C>) -> Self {
        t.as_type()
    }
}
impl<'ctx, B: ModuleBrand, C: Capability> TryFrom<Type<'ctx, B, C>>
    for StructType<'ctx, StructBodyDyn, B, C>
{
    type Error = IrError;
    #[inline]
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        if matches!(t.data(), TypeData::Struct(_)) {
            Ok(Self {
                id: t.slot_trusting_same_module(),
                module: t.module,
                _b: core::marker::PhantomData,
            })
        } else {
            Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Struct,
                got: t.kind_label(),
            })
        }
    }
}
// `VectorType<'ctx, E, L>` is hand-written below: the `E: VecElem` /
// `L: VecLen` markers pin the element type and lane count at the type
// level, mirroring `IntType<'ctx, W>`'s width marker (and the defaulted
// marker-before-`B` shape of `StructType`). Existing `VectorType<'ctx>`
// references resolve to `VectorType<'ctx, ElemDyn, LenDyn>` via the
// defaults.
/// Fixed or scalable vector. Mirrors `VectorType` (`DerivedTypes.h`).
///
/// The `E: VecElem` marker (default [`ElemDyn`]) pins the element type and
/// `L: VecLen` marker (default [`LenDyn`]) pins the lane count at the type
/// level. `VectorType<'ctx>` (both markers erased) is the dynamic handle
/// parsed IR lands in; `VectorType<'ctx, i32, Len<4>>` is a statically
/// typed `<4 x i32>`, and builder call sites can reject a shape mismatch at
/// compile time. Runtime-checked defaults keep existing call sites working.
pub struct VectorType<'ctx, E: VecElem, L: VecLen, B: ModuleBrand, C: Capability = Mutable> {
    id: TypeSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    pub(super) _e: PhantomData<E>,
    pub(super) _l: PhantomData<L>,
}

// Manual derives — a `derive` would require `E: Trait` / `L: Trait` on the
// impls; the manual versions avoid leaking those bounds to consumers
// (`PhantomData<E>` / `PhantomData<L>` are trivially `Copy`/`Eq`/`Hash`).
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand, C: Capability> Clone
    for VectorType<'ctx, E, L, B, C>
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand, C: Capability> Copy
    for VectorType<'ctx, E, L, B, C>
{
}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand, C: Capability> PartialEq
    for VectorType<'ctx, E, L, B, C>
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module
    }
}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand, C: Capability> Eq
    for VectorType<'ctx, E, L, B, C>
{
}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand, C: Capability> Hash
    for VectorType<'ctx, E, L, B, C>
{
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
    }
}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand, C: Capability> fmt::Debug
    for VectorType<'ctx, E, L, B, C>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VectorType").field("id", &self.id).finish()
    }
}
impl<E: VecElem, L: VecLen, B: ModuleBrand, C: Capability> CapabilityOf
    for VectorType<'_, E, L, B, C>
{
    type Capability = C;
}

impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand + 'ctx, C: Capability>
    VectorType<'ctx, E, L, B, C>
{
    #[inline]
    pub(super) fn new<M>(id: TypeSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            _e: PhantomData,
            _l: PhantomData,
        }
    }

    /// Widen to the erased [`Type`] handle.
    #[inline]
    pub fn as_type(self) -> Type<'ctx, B, C> {
        Type::new(self.id, self.module)
    }

    /// Erase both markers, producing the fully dynamic handle. Preserves the
    /// runtime element type / lane count but loses the static guarantees.
    #[inline]
    pub fn as_dyn(self) -> VectorType<'ctx, ElemDyn, LenDyn, B, C> {
        VectorType {
            id: self.id,
            module: self.module,
            _e: PhantomData,
            _l: PhantomData,
        }
    }
}

impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand, C: Capability> sealed::Sealed
    for VectorType<'ctx, E, L, B, C>
{
}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand + 'ctx, C: Capability> IrType<'ctx, B>
    for VectorType<'ctx, E, L, B, C>
{
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand + 'ctx, C: Capability> fmt::Display
    for VectorType<'ctx, E, L, B, C>
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        <Type<'ctx, B, C> as fmt::Display>::fmt(&self.as_type(), f)
    }
}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand + 'ctx, C: Capability>
    From<VectorType<'ctx, E, L, B, C>> for Type<'ctx, B, C>
{
    #[inline]
    fn from(t: VectorType<'ctx, E, L, B, C>) -> Self {
        t.as_type()
    }
}
// Only the fully-erased form has a `TryFrom<Type>` (mirrors
// `IntType<IntDyn>`): a typed handle would need to check the runtime shape,
// which the length narrowing on `VectorValue` handles instead.
impl<'ctx, B: ModuleBrand, C: Capability> TryFrom<Type<'ctx, B, C>>
    for VectorType<'ctx, ElemDyn, LenDyn, B, C>
{
    type Error = IrError;
    #[inline]
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        if matches!(
            t.data(),
            TypeData::FixedVector { .. } | TypeData::ScalableVector { .. }
        ) {
            Ok(Self {
                id: t.slot_trusting_same_module(),
                module: t.module,
                _e: PhantomData,
                _l: PhantomData,
            })
        } else {
            Err(IrError::TypeMismatch {
                expected: TypeKindLabel::FixedVector,
                got: t.kind_label(),
            })
        }
    }
}
decl_type_handle!(
    /// Function signature. Mirrors `FunctionType` (`DerivedTypes.h`).
    FunctionType, Function,
    predicate |d| matches!(d, TypeData::Function { .. })
);

impl<'ctx, B: ModuleBrand, C: Capability> FunctionType<'ctx, B, C> {
    /// Crate-internal: this signature admitted at `module` and re-minted at
    /// its capability. See `Type::admitted_at`.
    #[inline]
    pub(crate) fn admitted_at<C2: Capability>(
        self,
        module: ModuleRef<'ctx, B, C2>,
    ) -> IrResult<FunctionType<'ctx, B, C2>> {
        Ok(FunctionType::new(self.slot_in(module.id())?, module))
    }
}

decl_type_handle!(
    /// `label`. Mirrors `Type::getLabelTy`.
    LabelType, Label,
    predicate |d| matches!(d, TypeData::Label)
);
decl_type_handle!(
    /// `metadata`. Mirrors `Type::getMetadataTy`.
    MetadataType, Metadata,
    predicate |d| matches!(d, TypeData::Metadata)
);
decl_type_handle!(
    /// `token`. Mirrors `Type::getTokenTy`.
    TokenType, Token,
    predicate |d| matches!(d, TypeData::Token)
);
decl_type_handle!(
    /// Target extension type. Mirrors `TargetExtType` (`DerivedTypes.h`).
    TargetExtType, TargetExt,
    predicate |d| matches!(d, TypeData::TargetExt(_))
);

// --------------------------------------------------------------------------
// IntType — bit-width accessors
// --------------------------------------------------------------------------
// --------------------------------------------------------------------------
// IntType<'ctx, W> "" width-typed integer handle
// --------------------------------------------------------------------------

/// `iN` integer type. Mirrors `IntegerType` (`DerivedTypes.h`).
///
/// The `W: IntWidth` marker encodes the bit-width at the type level:
/// `IntType<'ctx, i32>` is a different type from `IntType<'ctx, i64>`,
/// and the IrBuilder's binary-op methods use this distinction to
/// reject mismatched widths at compile time.
///
/// Use [`IntType<'ctx, IntDyn>`](IntDyn) when the width
/// is only known at runtime (parsed `.ll`).
pub struct IntType<'ctx, W: IntWidth, B: ModuleBrand, C: Capability = Mutable> {
    id: TypeSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    pub(super) _w: PhantomData<W>,
}

// Manual derives "" `derive` would require `W: Trait` on the impls; manual
// versions avoid leaking that bound to consumers (`PhantomData<W>` is
// trivially `Copy`/`Eq`/`Hash` regardless).
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> Clone for IntType<'ctx, W, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> Copy for IntType<'ctx, W, B, C> {}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> PartialEq for IntType<'ctx, W, B, C> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> Eq for IntType<'ctx, W, B, C> {}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> Hash for IntType<'ctx, W, B, C> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> fmt::Debug for IntType<'ctx, W, B, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IntType")
            .field("id", &self.id)
            .field("width", &W::static_bits())
            .finish()
    }
}
impl<W: IntWidth, B: ModuleBrand, C: Capability> CapabilityOf for IntType<'_, W, B, C> {
    type Capability = C;
}

impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> IntType<'ctx, W, B, C> {
    #[inline]
    pub(super) fn new<M>(id: TypeSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            _w: PhantomData,
        }
    }

    /// Widen to the erased [`Type`] handle.
    #[inline]
    pub fn as_type(self) -> Type<'ctx, B, C> {
        Type::new(self.id, self.module)
    }

    /// Crate-internal: this type admitted at `module` and re-minted at its
    /// capability. See `Type::admitted_at`.
    #[inline]
    pub(crate) fn admitted_at<C2: Capability>(
        self,
        module: ModuleRef<'ctx, B, C2>,
    ) -> IrResult<IntType<'ctx, W, B, C2>> {
        Ok(IntType::new(self.slot_in(module.id())?, module))
    }

    /// Bit width of this integer type. For static widths this is
    /// equivalent to `W::static_bits().unwrap()`; for [`IntDyn`] it
    /// reads from the type-arena payload.
    #[inline]
    pub fn bit_width(self) -> u32 {
        self.module
            .type_data(self.id)
            .as_integer()
            .expect("IntType invariant: wraps Integer")
    }

    /// Erase the width marker, producing an [`IntDyn`]-tagged handle that
    /// preserves the runtime width but loses the static guarantee.
    #[inline]
    pub fn as_dyn(self) -> IntType<'ctx, IntDyn, B, C> {
        IntType {
            id: self.id,
            module: self.module,
            _w: PhantomData,
        }
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> sealed::Sealed for IntType<'ctx, W, B, C> {}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> IrType<'ctx, B> for IntType<'ctx, W, B, C> {
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> fmt::Display for IntType<'ctx, W, B, C> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        <Type<'ctx, B, C> as fmt::Display>::fmt(&self.as_type(), f)
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> From<IntType<'ctx, W, B, C>>
    for Type<'ctx, B, C>
{
    #[inline]
    fn from(t: IntType<'ctx, W, B, C>) -> Self {
        t.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Type<'ctx, B, C>>
    for IntType<'ctx, IntDyn, B, C>
{
    type Error = IrError;
    #[inline]
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        if matches!(t.data(), TypeData::Integer { .. }) {
            Ok(Self::new(t.slot_trusting_same_module(), t.module))
        } else {
            Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Integer,
                got: t.kind_label(),
            })
        }
    }
}

/// Static narrowing: succeeds only if the runtime width matches
/// `W::static_bits()`.
macro_rules! impl_int_type_static_try_from {
    ($marker:ident, $bits:expr) => {
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Type<'ctx, B, C>>
            for IntType<'ctx, $marker, B, C>
        {
            type Error = IrError;
            fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
                match t.data() {
                    TypeData::Integer { bits } if *bits == $bits => {
                        Ok(Self::new(t.slot_trusting_same_module(), t.module))
                    }
                    TypeData::Integer { bits } => Err(IrError::OperandWidthMismatch {
                        lhs: $bits,
                        rhs: *bits,
                    }),
                    _ => Err(IrError::TypeMismatch {
                        expected: TypeKindLabel::Integer,
                        got: t.kind_label(),
                    }),
                }
            }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<IntType<'ctx, IntDyn, B, C>>
            for IntType<'ctx, $marker, B, C>
        {
            type Error = IrError;
            fn try_from(t: IntType<'ctx, IntDyn, B, C>) -> IrResult<Self> {
                let bits = t.bit_width();
                if bits == $bits {
                    Ok(Self::new(t.id, t.module))
                } else {
                    Err(IrError::OperandWidthMismatch {
                        lhs: $bits,
                        rhs: bits,
                    })
                }
            }
        }
    };
}
impl_int_type_static_try_from!(bool, 1);
impl_int_type_static_try_from!(i8, 8);
impl_int_type_static_try_from!(i16, 16);
impl_int_type_static_try_from!(i32, 32);
impl_int_type_static_try_from!(i64, 64);
impl_int_type_static_try_from!(i128, 128);

/// Static -> `Dyn` widening (always succeeds).
macro_rules! impl_int_type_static_to_dyn {
    ($marker:ident) => {
        impl<'ctx, B: ModuleBrand, C: Capability> From<IntType<'ctx, $marker, B, C>>
            for IntType<'ctx, IntDyn, B, C>
        {
            #[inline]
            fn from(t: IntType<'ctx, $marker, B, C>) -> Self {
                t.as_dyn()
            }
        }
    };
}
impl_int_type_static_to_dyn!(bool);
impl_int_type_static_to_dyn!(i8);
impl_int_type_static_to_dyn!(i16);
impl_int_type_static_to_dyn!(i32);
impl_int_type_static_to_dyn!(i64);
impl_int_type_static_to_dyn!(i128);

// --------------------------------------------------------------------------
// FloatType<'ctx, K> "" kind-typed floating-point handle
// --------------------------------------------------------------------------

/// IEEE / non-IEEE floating-point type. Mirrors the union of the
/// `Type::isFloatingPointTy` arms.
///
/// The `K: FloatKind` marker encodes which kind at the type level.
/// Use [`FloatDyn`] when the kind is only known
/// at runtime.
pub struct FloatType<'ctx, K: FloatKind, B: ModuleBrand, C: Capability = Mutable> {
    id: TypeSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    pub(super) _k: PhantomData<K>,
}

impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> Clone for FloatType<'ctx, K, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> Copy for FloatType<'ctx, K, B, C> {}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> PartialEq for FloatType<'ctx, K, B, C> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> Eq for FloatType<'ctx, K, B, C> {}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> Hash for FloatType<'ctx, K, B, C> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> fmt::Debug for FloatType<'ctx, K, B, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FloatType")
            .field("id", &self.id)
            .field("kind", &K::ieee_kind())
            .finish()
    }
}
impl<K: FloatKind, B: ModuleBrand, C: Capability> CapabilityOf for FloatType<'_, K, B, C> {
    type Capability = C;
}

impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> FloatType<'ctx, K, B, C> {
    #[inline]
    pub(super) fn new<M>(id: TypeSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            _k: PhantomData,
        }
    }

    /// Widen to the erased [`Type`] handle.
    #[inline]
    pub fn as_type(self) -> Type<'ctx, B, C> {
        Type::new(self.id, self.module)
    }

    /// Crate-internal: this type admitted at `module` and re-minted at its
    /// capability. See `Type::admitted_at`.
    #[inline]
    pub(crate) fn admitted_at<C2: Capability>(
        self,
        module: ModuleRef<'ctx, B, C2>,
    ) -> IrResult<FloatType<'ctx, K, B, C2>> {
        Ok(FloatType::new(self.slot_in(module.id())?, module))
    }

    /// Erase the kind marker, producing a [`FloatDyn`]-tagged handle.
    #[inline]
    pub fn as_dyn(self) -> FloatType<'ctx, FloatDyn, B, C> {
        FloatType {
            id: self.id,
            module: self.module,
            _k: PhantomData,
        }
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> sealed::Sealed
    for FloatType<'ctx, K, B, C>
{
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> IrType<'ctx, B>
    for FloatType<'ctx, K, B, C>
{
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> fmt::Display for FloatType<'ctx, K, B, C> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        <Type<'ctx, B, C> as fmt::Display>::fmt(&self.as_type(), f)
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> From<FloatType<'ctx, K, B, C>>
    for Type<'ctx, B, C>
{
    #[inline]
    fn from(t: FloatType<'ctx, K, B, C>) -> Self {
        t.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Type<'ctx, B, C>>
    for FloatType<'ctx, FloatDyn, B, C>
{
    type Error = IrError;
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        if matches!(
            t.data(),
            TypeData::Half
                | TypeData::Bfloat
                | TypeData::Float
                | TypeData::Double
                | TypeData::X86Fp80
                | TypeData::Fp128
                | TypeData::PpcFp128
        ) {
            Ok(Self::new(t.slot_trusting_same_module(), t.module))
        } else {
            Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Float,
                got: t.kind_label(),
            })
        }
    }
}

/// Static narrowing for FloatType.
macro_rules! impl_float_type_static_try_from {
    ($marker:ident, $variant:ident, $label:ident) => {
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Type<'ctx, B, C>>
            for FloatType<'ctx, $marker, B, C>
        {
            type Error = IrError;
            fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
                match t.data() {
                    TypeData::$variant => Ok(Self::new(t.slot_trusting_same_module(), t.module)),
                    _ => Err(IrError::TypeMismatch {
                        expected: TypeKindLabel::$label,
                        got: t.kind_label(),
                    }),
                }
            }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<FloatType<'ctx, FloatDyn, B, C>>
            for FloatType<'ctx, $marker, B, C>
        {
            type Error = IrError;
            fn try_from(t: FloatType<'ctx, FloatDyn, B, C>) -> IrResult<Self> {
                <Self as TryFrom<Type<'ctx, B, C>>>::try_from(t.as_type())
            }
        }
    };
}
impl_float_type_static_try_from!(Half, Half, Half);
impl_float_type_static_try_from!(Bfloat, Bfloat, Bfloat);
impl_float_type_static_try_from!(f32, Float, Float);
impl_float_type_static_try_from!(f64, Double, Double);
impl_float_type_static_try_from!(Fp128, Fp128, Fp128);
impl_float_type_static_try_from!(X86Fp80, X86Fp80, X86Fp80);
impl_float_type_static_try_from!(PpcFp128, PpcFp128, PpcFp128);

macro_rules! impl_float_type_static_to_dyn {
    ($marker:ident) => {
        impl<'ctx, B: ModuleBrand, C: Capability> From<FloatType<'ctx, $marker, B, C>>
            for FloatType<'ctx, FloatDyn, B, C>
        {
            #[inline]
            fn from(t: FloatType<'ctx, $marker, B, C>) -> Self {
                t.as_dyn()
            }
        }
    };
}
impl_float_type_static_to_dyn!(Half);
impl_float_type_static_to_dyn!(Bfloat);
impl_float_type_static_to_dyn!(f32);
impl_float_type_static_to_dyn!(f64);
impl_float_type_static_to_dyn!(Fp128);
impl_float_type_static_to_dyn!(X86Fp80);
impl_float_type_static_to_dyn!(PpcFp128);

// --------------------------------------------------------------------------
// PointerType — address-space accessor
// --------------------------------------------------------------------------

impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> PointerType<'ctx, A, B, C> {
    /// Address space; `0` is the default flat space. Answers the run-time
    /// address space for both markers.
    #[inline]
    pub fn address_space(self) -> AddressSpace {
        self.module
            .type_data(self.id)
            .as_pointer()
            .expect("PointerType invariant: wraps Pointer")
    }
}

// --------------------------------------------------------------------------
// ArrayType — element + length accessors
// --------------------------------------------------------------------------

impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand + 'ctx, C: Capability>
    ArrayType<'ctx, E, L, B, C>
{
    #[inline]
    pub fn element(self) -> Type<'ctx, B, C> {
        let (elem, _) = self
            .module
            .type_data(self.id)
            .as_array()
            .expect("ArrayType invariant: wraps Array");
        Type::new(elem, self.module)
    }
    #[inline]
    pub fn len(self) -> u64 {
        let (_, n) = self
            .module
            .type_data(self.id)
            .as_array()
            .expect("ArrayType invariant: wraps Array");
        n
    }
    /// `true` for `[0 x T]` (LLVM allows zero-element arrays).
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
    /// Statically known element count, if the length marker `L` pins one.
    /// `Some(N)` for `L = ArrLen<N>`, `None` for the erased [`ArrLenDyn`].
    /// This is the type-level view; [`len`](Self::len) reads the runtime
    /// element count from the arena regardless of `L`.
    #[inline]
    pub fn static_len(self) -> Option<u64> {
        L::static_len()
    }
}

// --------------------------------------------------------------------------
// VectorType — element + length / scalability accessors
// --------------------------------------------------------------------------

impl<'ctx, A: AddrSpace, L: VecLen, B: ModuleBrand, C: Capability>
    VectorType<'ctx, crate::PointerShape<A>, L, B, C>
{
    /// The scalar element type, with the vector's pointer address space.
    #[inline]
    pub fn pointer_element(self) -> PointerType<'ctx, A, B, C> {
        PointerType::new(self.element().slot_trusting_same_module(), self.module)
    }
}

impl<'ctx, W: IntWidth + VecElem, L: VecLen, B: ModuleBrand, C: Capability>
    VectorType<'ctx, W, L, B, C>
{
    /// The scalar element's exact integer type, including a runtime width.
    #[inline]
    pub fn integer_element(self) -> IntType<'ctx, W, B, C> {
        IntType::new(self.element().slot_trusting_same_module(), self.module)
    }
}

impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand + 'ctx, C: Capability>
    VectorType<'ctx, E, L, B, C>
{
    #[inline]
    pub fn element(self) -> Type<'ctx, B, C> {
        let (elem, _, _) = self
            .module
            .type_data(self.id)
            .as_vector()
            .expect("VectorType invariant: wraps a Vector");
        Type::new(elem, self.module)
    }
    /// Full lane count, including whether it scales with `vscale`.
    #[inline]
    pub fn element_count(self) -> ElementCount {
        match self.module.type_data(self.id).element_count() {
            Some(count) => count,
            None => unreachable!("VectorType always holds a vector type"),
        }
    }

    /// Length: for fixed vectors, the exact lane count. For scalable
    /// vectors, the *minimum* lane count (the runtime value is a positive
    /// multiple of this). Never zero — a vector has at least one lane
    /// (`FixedVectorType::get` and `ScalableVectorType::get` assert it).
    #[inline]
    pub fn min_len(self) -> NonZeroU32 {
        self.element_count().known_min()
    }
    #[inline]
    pub fn is_scalable(self) -> bool {
        self.element_count().is_scalable()
    }
    /// Exact fixed lane count, if the length marker `L` supplies one.
    /// [`VecLen::static_count`] also reports a known scalable minimum.
    /// [`Self::element_count`] reads the complete runtime count.
    #[inline]
    pub fn static_len(self) -> Option<NonZeroU32> {
        L::static_len()
    }
    /// A vector of `element` with this vector's element count. Mirrors
    /// `VectorType::get(ElementType, Other)`.
    ///
    /// # Errors
    ///
    /// As [`ModuleView::vector_type`](crate::ModuleView::vector_type): an
    /// invalid element ([`IrError::InvalidTypeComponent`]) or an element of
    /// another module ([`IrError::ForeignType`]).
    pub fn with_element<T>(self, element: T) -> IrResult<VectorType<'ctx, ElemDyn, LenDyn, B, C>>
    where
        T: IrType<'ctx, B>,
    {
        let count = self.element_count();
        if count.is_scalable() {
            self.module.scalable_vector_type(element, count.known_min())
        } else {
            self.module.vector_type(element, count.known_min())
        }
    }
    /// The vector of integers with this vector's element count and element
    /// width. Mirrors `VectorType::getInteger`; `None` where it asserts, on an
    /// element with no primitive size.
    pub fn integer(self) -> Option<VectorType<'ctx, ElemDyn, LenDyn, B, C>> {
        self.derived(vector_of_bitcasts_to_int(self.module, self.as_type()))
    }
    /// This vector with integer elements twice as wide. Mirrors
    /// `VectorType::getExtendedElementVectorType`; `None` where it asserts, on
    /// an element that is no integer, or one past `IntegerType::MAX_INT_BITS`
    /// once doubled.
    pub fn extended_element(self) -> Option<VectorType<'ctx, ElemDyn, LenDyn, B, C>> {
        self.derived(extend_integer_type(self.module, self.as_type()))
    }
    /// This vector with elements half as wide. Mirrors
    /// `VectorType::getTruncatedElementVectorType`; `None` where it asserts, on
    /// a float with no narrower type, an odd width, or an element with no
    /// primitive size.
    pub fn truncated_element(self) -> Option<VectorType<'ctx, ElemDyn, LenDyn, B, C>> {
        self.derived(trunc_argument_type(self.module, self.as_type()))
    }
    /// This vector with half as many elements. Mirrors
    /// `VectorType::getHalfElementsVectorType`; `None` where it asserts, on an
    /// odd element count.
    pub fn half_elements(self) -> Option<VectorType<'ctx, ElemDyn, LenDyn, B, C>> {
        self.derived(one_nth_vector_type(self.module, self.as_type(), 2))
    }
    /// This vector with twice as many elements. Mirrors
    /// `VectorType::getDoubleElementsVectorType`; `None` where it asserts, on a
    /// count past `UINT_MAX`.
    pub fn double_elements(self) -> Option<VectorType<'ctx, ElemDyn, LenDyn, B, C>> {
        self.derived(double_elements_vector_type(self.module, self.as_type()))
    }
    /// This vector subdivided `subdivisions` times, each doubling the element
    /// count and halving the element width: `<4 x i64>` twice is `<16 x i16>`.
    /// Mirrors `VectorType::getSubdividedVectorType`; `None` where
    /// [`double_elements`](Self::double_elements) or
    /// [`truncated_element`](Self::truncated_element) answers it.
    pub fn subdivided(self, subdivisions: u32) -> Option<VectorType<'ctx, ElemDyn, LenDyn, B, C>> {
        self.derived(subdivide_vector_type(
            self.module,
            self.as_type(),
            subdivisions,
        ))
    }
    /// The vector `routine` derived from this one, or `None` where it refused:
    /// the refusal is upstream's assert, and the routines are the ones the
    /// intrinsic signature matcher already ports.
    fn derived(
        self,
        routine: IrResult<Type<'ctx, B, C>>,
    ) -> Option<VectorType<'ctx, ElemDyn, LenDyn, B, C>> {
        routine
            .ok()
            .map(|ty| VectorType::new(ty.slot_trusting_same_module(), self.module))
    }
}

// --------------------------------------------------------------------------
// FunctionType — return / params / varargs
// --------------------------------------------------------------------------

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> FunctionType<'ctx, B, C> {
    #[inline]
    pub fn return_type(self) -> Type<'ctx, B, C> {
        let (ret, _, _) = self
            .module
            .type_data(self.id)
            .as_function()
            .expect("FunctionType invariant: wraps Function");
        Type::new(ret, self.module)
    }
    /// Iterator over parameter types in declaration order.
    pub fn params(
        self,
    ) -> impl ExactSizeIterator<Item = Type<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let (_, params, _) = self
            .module
            .type_data(self.id)
            .as_function()
            .expect("FunctionType invariant: wraps Function");
        let module = self.module;
        params.iter().map(move |id| Type::new(*id, module))
    }
    #[inline]
    pub fn is_var_arg(self) -> bool {
        let (_, _, va) = self
            .module
            .type_data(self.id)
            .as_function()
            .expect("FunctionType invariant: wraps Function");
        va
    }
}

// --------------------------------------------------------------------------
// StructType — name / packed / opacity / fields
// --------------------------------------------------------------------------

impl<'ctx, Body: StructBodyState, B: ModuleBrand + 'ctx, C: Capability>
    StructType<'ctx, Body, B, C>
{
    /// Name of an identified (named) struct, or `None` for literal
    /// structs.
    pub fn name(self) -> Option<&'ctx str> {
        self.module
            .type_data(self.id)
            .as_struct()
            .expect("StructType invariant: wraps Struct")
            .identity
            .name(self.module.context())
    }
    /// `true` for a literal struct — `{ i32, float }`, the anonymous
    /// structurally-uniqued form. Mirrors `StructType::isLiteral`.
    pub fn is_literal(self) -> bool {
        self.module
            .type_data(self.id)
            .as_struct()
            .expect("StructType invariant: wraps Struct")
            .identity
            .is_literal()
    }
    /// `true` for an *opaque* identified struct (body unset). Always
    /// `false` for literal structs.
    pub fn is_opaque(self) -> bool {
        self.module
            .type_data(self.id)
            .as_struct()
            .expect("StructType invariant: wraps Struct")
            .body
            .borrow()
            .is_none()
    }
    /// `true` for `<{ ... }>` packed structs. Returns `false` for opaque
    /// named structs (no body to inspect).
    pub fn is_packed(self) -> bool {
        self.module
            .type_data(self.id)
            .as_struct()
            .expect("StructType invariant: wraps Struct")
            .body
            .borrow()
            .as_ref()
            .is_some_and(|b| b.packed)
    }
    /// Number of element fields, or `0` for opaque structs.
    pub fn field_count(self) -> usize {
        self.module
            .type_data(self.id)
            .as_struct()
            .expect("StructType invariant: wraps Struct")
            .body
            .borrow()
            .as_ref()
            .map(|b| b.elements.len())
            .unwrap_or(0)
    }
    /// `true` for a non-empty body whose fields are all the same type.
    /// Mirrors `StructType::containsHomogeneousTypes`; `false` for an opaque
    /// struct, which has no body and so no non-empty element list.
    pub fn contains_homogeneous_types(self) -> bool {
        let s = self
            .module
            .type_data(self.id)
            .as_struct()
            .expect("StructType invariant: wraps Struct");
        let borrowed = s.body.borrow();
        borrowed
            .as_ref()
            .is_some_and(|body| crate::r#type::contains_homogeneous_types(&body.elements))
    }
    /// Field type at `index`, or `None` if out of bounds (or opaque).
    pub fn field_type(self, index: usize) -> Option<Type<'ctx, B, C>> {
        let s = self
            .module
            .type_data(self.id)
            .as_struct()
            .expect("StructType invariant: wraps Struct");
        s.body
            .borrow()
            .as_ref()
            .and_then(|b| b.elements.get(index).copied())
            .map(|id| Type::new(id, self.module))
    }
    /// The field types in order, none while opaque. Mirrors
    /// `StructType::elements`, as a snapshot: an opaque struct's body can be
    /// set while this iterator is held, so it cannot borrow the body.
    pub fn fields(
        self,
    ) -> impl ExactSizeIterator<Item = Type<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let s = self
            .module
            .type_data(self.id)
            .as_struct()
            .expect("StructType invariant: wraps Struct");
        let elements = s
            .body
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |body| body.elements.to_vec());
        let module = self.module;
        elements.into_iter().map(move |id| Type::new(id, module))
    }
    /// `true` if `other` has this struct's layout: the same struct, or the
    /// same packed flag and the same field types. Mirrors
    /// `StructType::isLayoutIdentical`.
    pub fn is_layout_identical<Other: StructBodyState>(
        self,
        other: StructType<'ctx, Other, B, C>,
    ) -> bool {
        if self.as_type() == other.as_type() {
            return true;
        }

        if self.is_packed() != other.is_packed() {
            return false;
        }

        self.fields().eq(other.fields())
    }
}

// --------------------------------------------------------------------------
// TargetExtType — accessors
// --------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetExtProperty {
    HasZeroInit,
    CanBeGlobal,
    CanBeLocal,
    CanBeVectorElement,
    IsTokenLike,
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TargetExtType<'ctx, B, C> {
    pub fn name(self) -> &'ctx str {
        self.module
            .type_data(self.id)
            .as_target_ext()
            .expect("TargetExtType invariant: wraps TargetExt")
            .name
            .as_str()
    }
    pub fn type_params(
        self,
    ) -> impl ExactSizeIterator<Item = Type<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let t = self
            .module
            .type_data(self.id)
            .as_target_ext()
            .expect("TargetExtType invariant: wraps TargetExt");
        let module = self.module;
        t.type_params.iter().map(move |id| Type::new(*id, module))
    }
    pub fn int_params(
        self,
    ) -> impl ExactSizeIterator<Item = u32> + DoubleEndedIterator + FusedIterator + 'ctx {
        let t = self
            .module
            .type_data(self.id)
            .as_target_ext()
            .expect("TargetExtType invariant: wraps TargetExt");
        t.int_params.iter().copied()
    }
    /// Mirrors `TargetExtType::hasProperty`. Upstream reads the properties off
    /// `getTargetTypeInfo`, which also builds the layout type, so a type it
    /// can only assert on has none here (`docs/divergences.md` D22).
    pub fn has_property(self, property: TargetExtProperty) -> bool {
        if crate::data_layout::target_ext_layout_type(self.module.module(), self.id).is_none() {
            return false;
        }
        let name = self.name();
        match name {
            "spirv.Image" | "spirv.SignedImage" | "spirv.Type" => {
                matches!(
                    property,
                    TargetExtProperty::CanBeGlobal | TargetExtProperty::CanBeLocal
                )
            }
            "spirv.IntegralConstant" | "spirv.Literal" => false,
            "spirv.Padding" => matches!(property, TargetExtProperty::CanBeGlobal),
            "aarch64.svcount" | "riscv.vector.tuple" => {
                matches!(
                    property,
                    TargetExtProperty::HasZeroInit | TargetExtProperty::CanBeLocal
                )
            }
            "dx.Padding" | "amdgcn.named.barrier" => {
                matches!(property, TargetExtProperty::CanBeGlobal)
            }
            "llvm.test.vectorelement" => {
                matches!(
                    property,
                    TargetExtProperty::CanBeLocal | TargetExtProperty::CanBeVectorElement
                )
            }
            _ if name.starts_with("spirv.") => {
                matches!(
                    property,
                    TargetExtProperty::HasZeroInit
                        | TargetExtProperty::CanBeGlobal
                        | TargetExtProperty::CanBeLocal
                )
            }
            _ if name.starts_with("dx.") => {
                matches!(
                    property,
                    TargetExtProperty::CanBeGlobal
                        | TargetExtProperty::CanBeLocal
                        | TargetExtProperty::IsTokenLike
                )
            }
            _ => false,
        }
    }
}

// --------------------------------------------------------------------------
// AnyTypeEnum — exhaustive widening
// --------------------------------------------------------------------------

/// Exhaustive enum over every type kind.
#[derive(Branded)]
pub enum AnyTypeEnum<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Void(VoidType<'ctx, B, C>),
    Int(IntType<'ctx, IntDyn, B, C>),
    Float(FloatType<'ctx, FloatDyn, B, C>),
    Pointer(PointerType<'ctx, SpaceDyn, B, C>),
    Array(ArrayType<'ctx, ElemDyn, ArrLenDyn, B, C>),
    Struct(StructType<'ctx, StructBodyDyn, B, C>),
    Vector(VectorType<'ctx, ElemDyn, LenDyn, B, C>),
    Function(FunctionType<'ctx, B, C>),
    Label(LabelType<'ctx, B, C>),
    Metadata(MetadataType<'ctx, B, C>),
    Token(TokenType<'ctx, B, C>),
    X86Amx(Type<'ctx, B, C>),
    WasmExnRef(Type<'ctx, B, C>),
    TargetExt(TargetExtType<'ctx, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for AnyTypeEnum<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for AnyTypeEnum<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IrType<'ctx, B> for AnyTypeEnum<'ctx, B, C> {
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> AnyTypeEnum<'ctx, B, C> {
    pub fn as_type(self) -> Type<'ctx, B, C> {
        match self {
            Self::Void(t) => t.as_type(),
            Self::Int(t) => t.as_type(),
            Self::Float(t) => t.as_type(),
            Self::Pointer(t) => t.as_type(),
            Self::Array(t) => t.as_type(),
            Self::Struct(t) => t.as_type(),
            Self::Vector(t) => t.as_type(),
            Self::Function(t) => t.as_type(),
            Self::Label(t) => t.as_type(),
            Self::Metadata(t) => t.as_type(),
            Self::Token(t) => t.as_type(),
            Self::X86Amx(t) | Self::WasmExnRef(t) => t,
            Self::TargetExt(t) => t.as_type(),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<Type<'ctx, B, C>>
    for AnyTypeEnum<'ctx, B, C>
{
    fn from(t: Type<'ctx, B, C>) -> Self {
        let m = t.module;
        match t.kind() {
            TypeKind::Void => Self::Void(VoidType::new(t.slot_trusting_same_module(), m)),
            TypeKind::Integer { .. } => Self::Int(IntType::new(t.slot_trusting_same_module(), m)),
            TypeKind::Half
            | TypeKind::Bfloat
            | TypeKind::Float
            | TypeKind::Double
            | TypeKind::X86Fp80
            | TypeKind::Fp128
            | TypeKind::PpcFp128 => Self::Float(FloatType::new(t.slot_trusting_same_module(), m)),
            TypeKind::Pointer { .. } => {
                Self::Pointer(PointerType::new(t.slot_trusting_same_module(), m))
            }
            TypeKind::Array => Self::Array(ArrayType::new(t.slot_trusting_same_module(), m)),
            TypeKind::Struct => Self::Struct(StructType::new(t.slot_trusting_same_module(), m)),
            TypeKind::FixedVector | TypeKind::ScalableVector => {
                Self::Vector(VectorType::new(t.slot_trusting_same_module(), m))
            }
            TypeKind::Function => {
                Self::Function(FunctionType::new(t.slot_trusting_same_module(), m))
            }
            TypeKind::Label => Self::Label(LabelType::new(t.slot_trusting_same_module(), m)),
            TypeKind::Metadata => {
                Self::Metadata(MetadataType::new(t.slot_trusting_same_module(), m))
            }
            TypeKind::Token => Self::Token(TokenType::new(t.slot_trusting_same_module(), m)),
            TypeKind::X86Amx => Self::X86Amx(t),
            TypeKind::WasmExnRef => Self::WasmExnRef(t),
            TypeKind::TargetExt => {
                Self::TargetExt(TargetExtType::new(t.slot_trusting_same_module(), m))
            }
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> fmt::Display for AnyTypeEnum<'ctx, B, C> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_type().fmt(f)
    }
}

// --------------------------------------------------------------------------
// Refinements
// --------------------------------------------------------------------------

/// Types you can `alloca` / `load` / `store` / GEP through, and ask the size
/// of. Mirrors the `Type::isSized` predicate, with the invariant encoded in
/// the type system: any `SizedType` you hold is provably sized, so methods
/// that require sizedness take it and need no runtime check.
///
/// Upstream's `DataLayout` size and alignment queries assert
/// `Ty->isSized()`; llvmkit's take a `SizedType` instead, so an unsized type
/// (`void`, a label, a function type, an opaque struct, a struct holding
/// one, a struct mixing a scalable vector with other fields, a target
/// extension type with no layout) cannot be asked, and no number stands in
/// for a size it does not have.
///
/// The field is private: a `SizedType` comes only from
/// [`TryFrom<Type>`](#impl-TryFrom%3CType%3C'ctx,+B,+C%3E%3E-for-SizedType%3C'ctx,+B,+C%3E),
/// which asks `isSized`, or from an integer, float or pointer type, sized
/// by construction. A proof stays true, since the only type whose
/// sizedness changes is an opaque struct gaining a body, and that makes
/// nothing unsized. And it holds inside: every type a sized type reaches
/// through an element, a field or a layout type is sized too
/// (`Type::isSizedDerivedType`, `StructType::isSized`), which is what lets
/// the `DataLayout` walks under one treat every unsized arm as unreachable.
#[derive(Branded)]
pub struct SizedType<'ctx, B: ModuleBrand, C: Capability = Mutable>(Type<'ctx, B, C>);

/// An integer type is sized (`Type::isSized`'s first arm).
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> From<IntType<'ctx, W, B, C>>
    for SizedType<'ctx, B, C>
{
    #[inline]
    fn from(ty: IntType<'ctx, W, B, C>) -> Self {
        Self(ty.as_type())
    }
}

/// A floating-point type is sized (`Type::isSized`'s first arm).
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> From<FloatType<'ctx, K, B, C>>
    for SizedType<'ctx, B, C>
{
    #[inline]
    fn from(ty: FloatType<'ctx, K, B, C>) -> Self {
        Self(ty.as_type())
    }
}

/// A pointer type is sized (`Type::isSized`'s first arm).
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> From<PointerType<'ctx, A, B, C>>
    for SizedType<'ctx, B, C>
{
    #[inline]
    fn from(ty: PointerType<'ctx, A, B, C>) -> Self {
        Self(ty.as_type())
    }
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for SizedType<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> SizedType<'ctx, B, C> {
    /// Reattach sizedness when an enclosing operation has established it.
    pub(crate) fn from_admitted(ty: Type<'ctx, B, C>) -> Self {
        Self(ty)
    }

    /// The type, without the proof.
    #[inline]
    pub fn as_type(self) -> Type<'ctx, B, C> {
        self.0
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for SizedType<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand, C: Capability> IrType<'ctx, B> for SizedType<'ctx, B, C> {
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.0
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> From<SizedType<'ctx, B, C>> for Type<'ctx, B, C> {
    #[inline]
    fn from(s: SizedType<'ctx, B, C>) -> Self {
        s.0
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> TryFrom<Type<'ctx, B, C>> for SizedType<'ctx, B, C> {
    type Error = IrError;
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        if t.is_sized() {
            Ok(Self(t))
        } else {
            Err(IrError::UnsizedType {
                kind: t.kind_label(),
            })
        }
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> fmt::Display for SizedType<'ctx, B, C> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// `ty`, brand-erased as [`crate::r#type::erase_type`] erases it, with the
/// proof that it is sized; `None` when it is not. For the crate's folds and
/// analyses, which ask `DataLayout` sizes of brand-erased types and decline
/// where upstream's size query would assert `isSized`.
pub(crate) fn erase_sized<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> Option<SizedType<'ctx, crate::DynBrand, crate::ReadOnly>> {
    SizedType::try_from(crate::r#type::erase_type(ty)).ok()
}

/// First-class types that may carry an SSA value: integer / float /
/// pointer / array / struct / vector. Mirrors LLVM's "basic" type group.
#[derive(Branded)]
pub enum BasicTypeEnum<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Int(IntType<'ctx, IntDyn, B, C>),
    Float(FloatType<'ctx, FloatDyn, B, C>),
    Pointer(PointerType<'ctx, SpaceDyn, B, C>),
    Array(ArrayType<'ctx, ElemDyn, ArrLenDyn, B, C>),
    Struct(StructType<'ctx, StructBodyDyn, B, C>),
    Vector(VectorType<'ctx, ElemDyn, LenDyn, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for BasicTypeEnum<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for BasicTypeEnum<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IrType<'ctx, B> for BasicTypeEnum<'ctx, B, C> {
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> BasicTypeEnum<'ctx, B, C> {
    pub fn as_type(self) -> Type<'ctx, B, C> {
        match self {
            Self::Int(t) => t.as_type(),
            Self::Float(t) => t.as_type(),
            Self::Pointer(t) => t.as_type(),
            Self::Array(t) => t.as_type(),
            Self::Struct(t) => t.as_type(),
            Self::Vector(t) => t.as_type(),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<BasicTypeEnum<'ctx, B, C>>
    for Type<'ctx, B, C>
{
    #[inline]
    fn from(b: BasicTypeEnum<'ctx, B, C>) -> Self {
        b.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Type<'ctx, B, C>>
    for BasicTypeEnum<'ctx, B, C>
{
    type Error = IrError;
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        let m = t.module;
        Ok(match t.kind() {
            TypeKind::Integer { .. } => Self::Int(IntType::new(t.slot_trusting_same_module(), m)),
            TypeKind::Half
            | TypeKind::Bfloat
            | TypeKind::Float
            | TypeKind::Double
            | TypeKind::X86Fp80
            | TypeKind::Fp128
            | TypeKind::PpcFp128 => Self::Float(FloatType::new(t.slot_trusting_same_module(), m)),
            TypeKind::Pointer { .. } => {
                Self::Pointer(PointerType::new(t.slot_trusting_same_module(), m))
            }
            TypeKind::Array => Self::Array(ArrayType::new(t.slot_trusting_same_module(), m)),
            TypeKind::Struct => Self::Struct(StructType::new(t.slot_trusting_same_module(), m)),
            TypeKind::FixedVector | TypeKind::ScalableVector => {
                Self::Vector(VectorType::new(t.slot_trusting_same_module(), m))
            }
            _ => {
                return Err(IrError::TypeMismatch {
                    expected: TypeKindLabel::Integer,
                    got: t.kind_label(),
                });
            }
        })
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> fmt::Display for BasicTypeEnum<'ctx, B, C> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_type().fmt(f)
    }
}

/// Basic + metadata. Used for the typing of variadic intrinsics whose
/// arguments may include `metadata` slots (e.g. `@llvm.dbg.value`).
#[derive(Branded)]
pub enum BasicMetadataTypeEnum<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Int(IntType<'ctx, IntDyn, B, C>),
    Float(FloatType<'ctx, FloatDyn, B, C>),
    Pointer(PointerType<'ctx, SpaceDyn, B, C>),
    Array(ArrayType<'ctx, ElemDyn, ArrLenDyn, B, C>),
    Struct(StructType<'ctx, StructBodyDyn, B, C>),
    Vector(VectorType<'ctx, ElemDyn, LenDyn, B, C>),
    Metadata(MetadataType<'ctx, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for BasicMetadataTypeEnum<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for BasicMetadataTypeEnum<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IrType<'ctx, B>
    for BasicMetadataTypeEnum<'ctx, B, C>
{
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> BasicMetadataTypeEnum<'ctx, B, C> {
    pub fn as_type(self) -> Type<'ctx, B, C> {
        match self {
            Self::Int(t) => t.as_type(),
            Self::Float(t) => t.as_type(),
            Self::Pointer(t) => t.as_type(),
            Self::Array(t) => t.as_type(),
            Self::Struct(t) => t.as_type(),
            Self::Vector(t) => t.as_type(),
            Self::Metadata(t) => t.as_type(),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<BasicTypeEnum<'ctx, B, C>>
    for BasicMetadataTypeEnum<'ctx, B, C>
{
    fn from(b: BasicTypeEnum<'ctx, B, C>) -> Self {
        match b {
            BasicTypeEnum::Int(t) => Self::Int(t),
            BasicTypeEnum::Float(t) => Self::Float(t),
            BasicTypeEnum::Pointer(t) => Self::Pointer(t),
            BasicTypeEnum::Array(t) => Self::Array(t),
            BasicTypeEnum::Struct(t) => Self::Struct(t),
            BasicTypeEnum::Vector(t) => Self::Vector(t),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Type<'ctx, B, C>>
    for BasicMetadataTypeEnum<'ctx, B, C>
{
    type Error = IrError;
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        if t.is_metadata() {
            return Ok(Self::Metadata(MetadataType::new(
                t.slot_trusting_same_module(),
                t.module,
            )));
        }
        BasicTypeEnum::try_from(t).map(Self::from)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<BasicMetadataTypeEnum<'ctx, B, C>>
    for Type<'ctx, B, C>
{
    #[inline]
    fn from(b: BasicMetadataTypeEnum<'ctx, B, C>) -> Self {
        b.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> fmt::Display
    for BasicMetadataTypeEnum<'ctx, B, C>
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_type().fmt(f)
    }
}

/// Aggregate marker - array or struct. Vectors are deliberately excluded
/// so `extractvalue` / `insertvalue` cannot accept a vector source
/// (matches `Type.h` + LangRef).
#[derive(Branded)]
pub enum AggregateType<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    Array(ArrayType<'ctx, ElemDyn, ArrLenDyn, B, C>),
    Struct(StructType<'ctx, StructBodyDyn, B, C>),
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for AggregateType<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for AggregateType<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IrType<'ctx, B> for AggregateType<'ctx, B, C> {
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> AggregateType<'ctx, B, C> {
    pub fn as_type(self) -> Type<'ctx, B, C> {
        match self {
            Self::Array(t) => t.as_type(),
            Self::Struct(t) => t.as_type(),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<AggregateType<'ctx, B, C>>
    for Type<'ctx, B, C>
{
    #[inline]
    fn from(a: AggregateType<'ctx, B, C>) -> Self {
        a.as_type()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Type<'ctx, B, C>>
    for AggregateType<'ctx, B, C>
{
    type Error = IrError;
    fn try_from(t: Type<'ctx, B, C>) -> IrResult<Self> {
        let m = t.module;
        match t.kind() {
            TypeKind::Array => Ok(Self::Array(ArrayType::new(
                t.slot_trusting_same_module(),
                m,
            ))),
            TypeKind::Struct => Ok(Self::Struct(StructType::new(
                t.slot_trusting_same_module(),
                m,
            ))),
            _ => Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Array,
                got: t.kind_label(),
            }),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> fmt::Display for AggregateType<'ctx, B, C> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_type().fmt(f)
    }
}
