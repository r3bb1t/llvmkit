//! Per-kind constant refinement handles plus their constructors.
//! Mirrors a slice of `llvm/include/llvm/IR/Constants.h`.
//!
//! Covers `ConstantInt`, `ConstantFP`,
//! `ConstantPointerNull`, `ConstantArray`/`Struct`/`Vector` (under one
//! [`ConstantAggregate`] handle), [`UndefValue`], [`PoisonValue`].
//!
//! This module models the LLVM 22.1.4 parser-needed constant subset;
//! unsupported legacy `ConstantExpr` opcodes remain parser errors.
//!
//! Constructors live as **methods on the matching type-handle**, so
//! readers who already have an `IntType<'ctx>` write
//! `i32.const_int(42, false)?` instead of `Module::const_int(i32, 42,
//! ...)` — same shape inkwell uses.
//!
//! Every constant goes through the per-kind interning maps maintained
//! by the owning [`Module`](crate::Module)'s internal context, so structurally-equal
//! constants in the same module share a single value-id. That mirrors
//! LLVM's pointer-identity-after-uniquing semantics with no
//! pointer-based identity in our own code.

use super::DebugLoc;
use super::addr_space::{AddrSpace, SpaceDyn};
use super::array_len::ArrayLen;
use super::basic_block::BasicBlock;
use super::block_params::BlockParamsDyn;
use super::block_state::BlockTerminationState;
use super::capability::{CanMutate, Capability, CapabilityOf, Mutable, ReadOnly};
use super::constant::{
    CanonicalAggregate, Constant, ConstantData, ConstantExprData, ConstantExprFlags,
    ConstantExprOpcode, ConstantExprShape, ForwardRefValue, IntoConstantValue, IsConstant,
    Undefined, canonical_aggregate, splat_canonical,
};
use super::constant_fold::{
    constant_fold_binary_instruction_trusting_same_module,
    constant_fold_cast_instruction_trusting_same_module,
    constant_fold_extract_element_instruction_trusting_same_module,
    constant_fold_get_element_ptr_trusting_same_module,
    constant_fold_insert_element_instruction_trusting_same_module, constant_from_id,
};
use super::data_layout::DataLayout;
use super::derived_types::{
    AnyTypeEnum, ArrayType, FloatType, IntType, PointerType, StructType, TargetExtProperty,
    TargetExtType, VectorType,
};
use super::element::VecElem;
use super::error::{
    ConstantError, ConstantExprError, GepConstantError, IrError, IrResult, PtrAuthRequirement,
    TypeKindLabel, TypePosition,
};
use super::function::FunctionValue;
use super::instruction::{rewrite_debug_record_value, rewrite_operand_cells};
use super::instructions::cast_is_valid;
use super::layout_token::LayoutToken;
use super::marker::{Dyn, ReturnMarker};
use super::module::{
    DynBrand, ModuleBrand, ModuleCore, ModuleRef, PendingSemanticEdit, PublicationAuthority,
};
use crate::layout_token::ConstantPublication;
use crate::support::ap_float::{ApFloat, ApFloatSemantics, LosesInfo, RoundingMode};
use crate::support::ap_int::ApInt;
// `Type::getScalarType` / `isIntOrIntVectorTy` / `isPtrOrPtrVectorTy` are
// ported once, at the slot layer, in `type.rs`; these three names are imports,
// not local definitions.
use super::r#type::{
    ElementCount, Type, TypeData, TypeSlot, TypeSlotAccess, is_int_or_int_vector,
    is_ptr_or_ptr_vector, scalar_type_slot,
};
use super::type_components::require_component;
use super::value::{
    HasDebugLoc, HasName, IsValue, SetName, Typed, Value, ValueKindData, ValueSlot,
    ValueSlotAccess, ValueUse, sealed,
};
use super::vec_len::VecLen;
use crate::Branded;
use crate::support::type_size::ByteSize;
use core::convert::Infallible;
use core::fmt;
use core::marker::PhantomData;

use super::float_kind::{Bfloat, FloatDyn, FloatKind, Fp128, Half, PpcFp128, X86Fp80};
use super::int_width::IntoConstantInt;
use super::int_width::{IntDyn, IntWidth};
use super::struct_body_state::StructBodyState;

// --------------------------------------------------------------------------
// Per-kind handles
// --------------------------------------------------------------------------

/// Internal helper: build a per-kind constant refinement handle.
macro_rules! decl_constant_handle {
    (
        $(#[$attr:meta])*
        $name:ident,
        $type_label:ident,
        type_predicate $pred:expr
    ) => {
        $(#[$attr])*
        #[derive(Branded)]
        pub struct $name<'ctx, B: ModuleBrand, Cap: Capability = Mutable> {
            id: ValueSlot,
            pub(super) module: ModuleRef<'ctx, B, Cap>,
            ty: TypeSlot,
        }

        impl<B: ModuleBrand, Cap: Capability> CapabilityOf for $name<'_, B, Cap> {
            type Capability = Cap;
        }

        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> $name<'ctx, B, Cap> {
            #[inline]
            pub(super) fn from_parts(c: Constant<'ctx, B, Cap>) -> Self {
                Self {
                    id: c.slot_trusting_same_module(),
                    module: c.module,
                    ty: c.ty().slot_trusting_same_module(),
                }
            }

            /// Widen to the erased [`Constant`] handle, at the same capability.
            #[inline]
            pub fn as_constant(self) -> Constant<'ctx, B, Cap> {
                Constant::from_parts(Value::from_parts(self.id, self.module, self.ty))
            }

            /// Widen to the erased [`Value`] handle, at the same capability.
            #[inline]
            pub fn as_erased(self) -> Value<'ctx, B, Cap> {
                Value::from_parts(self.id, self.module, self.ty)
            }
        }

        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> core::fmt::Display for $name<'ctx, B, Cap> {
            /// Print the operand form `<type> <literal>` (e.g. `ptr null`,
            /// `i32 undef`), identical to what the erased [`Value`] handle
            /// from `as_erased` prints.
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                core::fmt::Display::fmt(&Self::as_erased(*self), f)
            }
        }

        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> sealed::Sealed for $name<'ctx, B, Cap> {}
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> IsValue<'ctx, B> for $name<'ctx, B, Cap> {
            #[inline]
            fn as_erased(self) -> Value<'ctx, B, Cap> { Self::as_erased(self) }
        }
        crate::value::impl_into_erased_value_for_handle!($name);
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> IsConstant<'ctx, B> for $name<'ctx, B, Cap> {
            #[inline]
            fn as_constant(self) -> Constant<'ctx, B, Cap> { Self::as_constant(self) }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> Typed<'ctx, B> for $name<'ctx, B, Cap> {
            #[inline]
            fn ty(self) -> Type<'ctx, B, Cap> {
                Type::new(self.ty, self.module)
            }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> HasName<'ctx, B> for $name<'ctx, B, Cap> {
            #[inline]
            fn name(self) -> Option<String> { self.as_erased().name() }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: CanMutate> SetName<'ctx, B> for $name<'ctx, B, Cap> {
            #[inline]
            fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()> where Name: Into<String> { self.as_erased().set_name(key, name) }
            #[inline]
            fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> { self.as_erased().clear_name(key) }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> HasDebugLoc for $name<'ctx, B, Cap> {
            #[inline]
            fn debug_loc(self) -> Option<DebugLoc> { self.as_erased().debug_loc() }
        }

        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> From<$name<'ctx, B, Cap>> for Constant<'ctx, B, Cap> {
            #[inline]
            fn from(c: $name<'ctx, B, Cap>) -> Self { c.as_constant() }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> From<$name<'ctx, B, Cap>> for Value<'ctx, B, Cap> {
            #[inline]
            fn from(c: $name<'ctx, B, Cap>) -> Self { c.as_erased() }
        }

        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> TryFrom<Constant<'ctx, B, Cap>> for $name<'ctx, B, Cap> {
            type Error = IrError;
            fn try_from(c: Constant<'ctx, B, Cap>) -> IrResult<Self> {
                c.as_erased().live_data()?;
                let pred: fn(&TypeData) -> bool = $pred;
                let ty = c.ty();
                if pred(ty.data()) {
                    Ok(Self::from_parts(c))
                } else {
                    Err(IrError::TypeMismatch {
                        expected: TypeKindLabel::$type_label,
                        got: ty.kind_label(),
                    })
                }
            }
        }
    };
}

// `ConstantIntValue<'ctx, W>` and `ConstantFloatValue<'ctx, K>` are
// hand-written below to carry their width/kind markers.
/// `null` constant for a pointer type. Carries the pointer type's
/// address-space marker `A` (see [`PointerValue`](crate::PointerValue)), so a
/// `null` of a `Space<0>` type is a `Space<0>` pointer operand. Hand-written
/// rather than `decl_constant_handle!` to carry the marker.
pub struct ConstantPointerNull<'ctx, A: AddrSpace, B: ModuleBrand, Cap: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, Cap>,
    ty: TypeSlot,
    _a: core::marker::PhantomData<A>,
}

impl<A: AddrSpace, B: ModuleBrand, Cap: Capability> CapabilityOf
    for ConstantPointerNull<'_, A, B, Cap>
{
    type Capability = Cap;
}

// Manual impls: a `derive` would bound `A`.
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> Clone
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> Copy
    for ConstantPointerNull<'ctx, A, B, Cap>
{
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> PartialEq
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> Eq
    for ConstantPointerNull<'ctx, A, B, Cap>
{
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> core::hash::Hash
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> core::fmt::Debug
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ConstantPointerNull")
            .field("id", &self.id)
            .field("ty", &self.ty)
            .field("space", &A::static_space())
            .finish()
    }
}

impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability>
    ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    pub(super) fn from_parts(c: Constant<'ctx, B, Cap>) -> Self {
        Self {
            id: c.slot_trusting_same_module(),
            module: c.module,
            ty: c.ty().slot_trusting_same_module(),
            _a: core::marker::PhantomData,
        }
    }

    /// Widen to the erased [`Constant`] handle, at the same capability.
    #[inline]
    pub fn as_constant(self) -> Constant<'ctx, B, Cap> {
        Constant::from_parts(Value::from_parts(self.id, self.module, self.ty))
    }

    /// Widen to the erased [`Value`] handle, at the same capability.
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, Cap> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// Forget the static address space. Never implicit.
    #[inline]
    pub fn as_dyn(self) -> ConstantPointerNull<'ctx, SpaceDyn, B, Cap> {
        ConstantPointerNull {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _a: core::marker::PhantomData,
        }
    }
}

impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> core::fmt::Display
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    /// Print the operand form `<type> null`, identical to what the erased
    /// [`Value`] handle from `as_erased` prints.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&Self::as_erased(*self), f)
    }
}

impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> sealed::Sealed
    for ConstantPointerNull<'ctx, A, B, Cap>
{
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> IsValue<'ctx, B>
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    fn as_erased(self) -> Value<'ctx, B, Cap> {
        Self::as_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(ConstantPointerNull [A: AddrSpace]);
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> IsConstant<'ctx, B>
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    fn as_constant(self) -> Constant<'ctx, B, Cap> {
        Self::as_constant(self)
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> Typed<'ctx, B>
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    fn ty(self) -> Type<'ctx, B, Cap> {
        Type::new(self.ty, self.module)
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> HasName<'ctx, B>
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    fn name(self) -> Option<String> {
        self.as_erased().name()
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: CanMutate> SetName<'ctx, B>
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        self.as_erased().set_name(key, name)
    }
    #[inline]
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        self.as_erased().clear_name(key)
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> HasDebugLoc
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    #[inline]
    fn debug_loc(self) -> Option<DebugLoc> {
        self.as_erased().debug_loc()
    }
}

impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability>
    From<ConstantPointerNull<'ctx, A, B, Cap>> for Constant<'ctx, B, Cap>
{
    #[inline]
    fn from(c: ConstantPointerNull<'ctx, A, B, Cap>) -> Self {
        c.as_constant()
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability>
    From<ConstantPointerNull<'ctx, A, B, Cap>> for Value<'ctx, B, Cap>
{
    #[inline]
    fn from(c: ConstantPointerNull<'ctx, A, B, Cap>) -> Self {
        c.as_erased()
    }
}

/// A `null` of any pointer type for [`SpaceDyn`]; for `Space<N>`, only one in
/// address space `N`.
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> TryFrom<Constant<'ctx, B, Cap>>
    for ConstantPointerNull<'ctx, A, B, Cap>
{
    type Error = IrError;
    fn try_from(c: Constant<'ctx, B, Cap>) -> IrResult<Self> {
        c.as_erased().live_data()?;
        // As the `decl_constant_handle!` form did: the pointer type is
        // checked (and, for `Space<N>`, its address space); the constant's
        // kind is not.
        PointerType::<A, B, Cap>::try_from(c.ty())?;
        Ok(Self::from_parts(c))
    }
}
decl_constant_handle!(
    /// `undef <type>` marker. Mirrors `UndefValue`.
    UndefValue, Integer,  // type-label is overridden in the constructor
    type_predicate |_| true
);
decl_constant_handle!(
    /// `poison <type>` marker. Mirrors `PoisonValue`.
    PoisonValue, Integer,  // type-label is overridden in the constructor
    type_predicate |_| true
);
decl_constant_handle!(
    /// Aggregate constant (`ConstantArray` / `ConstantStruct` /
    /// `ConstantVector`).
    ConstantAggregate, Array,
    type_predicate |d| matches!(
        d,
        TypeData::Array { .. } | TypeData::Struct(_)
            | TypeData::FixedVector { .. } | TypeData::ScalableVector { .. }
    )
);

// --------------------------------------------------------------------------
// ConstantIntValue<'ctx, W> -- width-typed integer constant
// --------------------------------------------------------------------------

/// Integer constant of width `W`.
#[derive(Branded)]
#[branded(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConstantIntValue<'ctx, W: IntWidth, B: ModuleBrand, Cap: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, Cap>,
    ty: TypeSlot,
    pub(super) _w: PhantomData<W>,
}

impl<W: IntWidth, B: ModuleBrand, Cap: Capability> CapabilityOf
    for ConstantIntValue<'_, W, B, Cap>
{
    type Capability = Cap;
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> fmt::Debug
    for ConstantIntValue<'ctx, W, B, Cap>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConstantIntValue")
            .field("id", &self.id)
            .field("width", &W::static_bits())
            .finish()
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> ConstantIntValue<'ctx, W, B, Cap> {
    #[inline]
    pub(super) fn from_parts_typed(c: Constant<'ctx, B, Cap>) -> Self {
        Self {
            id: c.slot_trusting_same_module(),
            module: c.module,
            ty: c.ty().slot_trusting_same_module(),
            _w: PhantomData,
        }
    }
    #[inline]
    pub fn as_constant(self) -> Constant<'ctx, B, Cap> {
        Constant::from_parts(Value::from_parts(self.id, self.module, self.ty))
    }
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, Cap> {
        Value::from_parts(self.id, self.module, self.ty)
    }
    /// Erase the width marker.
    #[inline]
    pub fn as_dyn(self) -> ConstantIntValue<'ctx, IntDyn, B, Cap> {
        ConstantIntValue {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _w: PhantomData,
        }
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> fmt::Display
    for ConstantIntValue<'ctx, W, B, Cap>
{
    /// Print the operand form `i<N> <literal>`, where the literal is the
    /// signed-decimal reading of the constant's bits. Identical to what the
    /// erased [`Value`] handle from [`ConstantIntValue::as_erased`] prints.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&Self::as_erased(*self), f)
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> sealed::Sealed
    for ConstantIntValue<'ctx, W, B, Cap>
{
}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> IsValue<'ctx, B>
    for ConstantIntValue<'ctx, W, B, Cap>
{
    #[inline]
    fn as_erased(self) -> Value<'ctx, B, Cap> {
        Self::as_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(ConstantIntValue[W: IntWidth]);
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> IsConstant<'ctx, B>
    for ConstantIntValue<'ctx, W, B, Cap>
{
    #[inline]
    fn as_constant(self) -> Constant<'ctx, B, Cap> {
        Self::as_constant(self)
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> Typed<'ctx, B>
    for ConstantIntValue<'ctx, W, B, Cap>
{
    #[inline]
    fn ty(self) -> Type<'ctx, B, Cap> {
        Type::new(self.ty, self.module)
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> HasName<'ctx, B>
    for ConstantIntValue<'ctx, W, B, Cap>
{
    fn name(self) -> Option<String> {
        self.as_erased().name()
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: CanMutate> SetName<'ctx, B>
    for ConstantIntValue<'ctx, W, B, Cap>
{
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        self.as_erased().set_name(key, name)
    }
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        self.as_erased().clear_name(key)
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> HasDebugLoc
    for ConstantIntValue<'ctx, W, B, Cap>
{
    fn debug_loc(self) -> Option<DebugLoc> {
        self.as_erased().debug_loc()
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability>
    From<ConstantIntValue<'ctx, W, B, Cap>> for Constant<'ctx, B, Cap>
{
    #[inline]
    fn from(c: ConstantIntValue<'ctx, W, B, Cap>) -> Self {
        c.as_constant()
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability>
    From<ConstantIntValue<'ctx, W, B, Cap>> for Value<'ctx, B, Cap>
{
    #[inline]
    fn from(c: ConstantIntValue<'ctx, W, B, Cap>) -> Self {
        c.as_erased()
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> TryFrom<Constant<'ctx, B, Cap>>
    for ConstantIntValue<'ctx, IntDyn, B, Cap>
{
    type Error = IrError;
    fn try_from(c: Constant<'ctx, B, Cap>) -> IrResult<Self> {
        Self::from_kind(c, &c.as_erased().live_data()?.kind)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> ConstantIntValue<'ctx, IntDyn, B, Cap> {
    /// Check only the payload once the caller has admitted the constant.
    #[inline]
    pub(crate) fn try_from_admitted(c: Constant<'ctx, B, Cap>) -> IrResult<Self> {
        Self::from_kind(c, &c.as_erased().data().kind)
    }

    #[inline]
    fn from_kind(c: Constant<'ctx, B, Cap>, kind: &ValueKindData) -> IrResult<Self> {
        let ty = c.ty();
        match (ty.data(), kind) {
            (TypeData::Integer { .. }, ValueKindData::Constant(ConstantData::Int(_))) => {
                Ok(Self::from_parts_typed(c))
            }
            (TypeData::Integer { .. }, _) => {
                Err(IrError::Constant(ConstantError::NotAnIntegerConstant))
            }
            _ => Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Integer,
                got: ty.kind_label(),
            }),
        }
    }
}

macro_rules! impl_constant_int_static_try_from {
    ($marker:ident, $bits:expr) => {
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> TryFrom<Constant<'ctx, B, Cap>>
            for ConstantIntValue<'ctx, $marker, B, Cap>
        {
            type Error = IrError;
            fn try_from(c: Constant<'ctx, B, Cap>) -> IrResult<Self> {
                let ty = c.ty();
                match (ty.data(), &c.as_erased().live_data()?.kind) {
                    (TypeData::Integer { bits }, ValueKindData::Constant(ConstantData::Int(_)))
                        if *bits == $bits =>
                    {
                        Ok(Self::from_parts_typed(c))
                    }
                    (TypeData::Integer { bits }, _) if *bits == $bits => {
                        Err(IrError::Constant(ConstantError::NotAnIntegerConstant))
                    }
                    (TypeData::Integer { bits }, _) => Err(IrError::OperandWidthMismatch {
                        lhs: $bits,
                        rhs: *bits,
                    }),
                    _ => Err(IrError::TypeMismatch {
                        expected: TypeKindLabel::Integer,
                        got: ty.kind_label(),
                    }),
                }
            }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability>
            From<ConstantIntValue<'ctx, $marker, B, Cap>>
            for ConstantIntValue<'ctx, IntDyn, B, Cap>
        {
            #[inline]
            fn from(c: ConstantIntValue<'ctx, $marker, B, Cap>) -> Self {
                c.as_dyn()
            }
        }
    };
}
impl_constant_int_static_try_from!(bool, 1);
impl_constant_int_static_try_from!(i8, 8);
impl_constant_int_static_try_from!(i16, 16);
impl_constant_int_static_try_from!(i32, 32);
impl_constant_int_static_try_from!(i64, 64);
impl_constant_int_static_try_from!(i128, 128);

// --------------------------------------------------------------------------
// ConstantFloatValue<'ctx, K> -- kind-typed floating-point constant
// --------------------------------------------------------------------------

/// Floating-point constant of kind `K`.
#[derive(Branded)]
#[branded(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConstantFloatValue<'ctx, K: FloatKind, B: ModuleBrand, Cap: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, Cap>,
    ty: TypeSlot,
    pub(super) _k: PhantomData<K>,
}

impl<K: FloatKind, B: ModuleBrand, Cap: Capability> CapabilityOf
    for ConstantFloatValue<'_, K, B, Cap>
{
    type Capability = Cap;
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> fmt::Debug
    for ConstantFloatValue<'ctx, K, B, Cap>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConstantFloatValue")
            .field("id", &self.id)
            .field("kind", &K::ieee_kind())
            .finish()
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability>
    ConstantFloatValue<'ctx, K, B, Cap>
{
    #[inline]
    pub(super) fn from_parts_typed(c: Constant<'ctx, B, Cap>) -> Self {
        Self {
            id: c.slot_trusting_same_module(),
            module: c.module,
            ty: c.ty().slot_trusting_same_module(),
            _k: PhantomData,
        }
    }
    #[inline]
    pub fn as_constant(self) -> Constant<'ctx, B, Cap> {
        Constant::from_parts(Value::from_parts(self.id, self.module, self.ty))
    }
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, Cap> {
        Value::from_parts(self.id, self.module, self.ty)
    }
    #[inline]
    pub fn as_dyn(self) -> ConstantFloatValue<'ctx, FloatDyn, B, Cap> {
        ConstantFloatValue {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _k: PhantomData,
        }
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> fmt::Display
    for ConstantFloatValue<'ctx, K, B, Cap>
{
    /// Print the operand form `<float-type> <literal>`, identical to what
    /// the erased [`Value`] handle from [`ConstantFloatValue::as_erased`]
    /// prints.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&Self::as_erased(*self), f)
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> sealed::Sealed
    for ConstantFloatValue<'ctx, K, B, Cap>
{
}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> IsValue<'ctx, B>
    for ConstantFloatValue<'ctx, K, B, Cap>
{
    #[inline]
    fn as_erased(self) -> Value<'ctx, B, Cap> {
        Self::as_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(ConstantFloatValue[K: FloatKind]);
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> IsConstant<'ctx, B>
    for ConstantFloatValue<'ctx, K, B, Cap>
{
    #[inline]
    fn as_constant(self) -> Constant<'ctx, B, Cap> {
        Self::as_constant(self)
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> Typed<'ctx, B>
    for ConstantFloatValue<'ctx, K, B, Cap>
{
    fn ty(self) -> Type<'ctx, B, Cap> {
        Type::new(self.ty, self.module)
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> HasName<'ctx, B>
    for ConstantFloatValue<'ctx, K, B, Cap>
{
    fn name(self) -> Option<String> {
        self.as_erased().name()
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: CanMutate> SetName<'ctx, B>
    for ConstantFloatValue<'ctx, K, B, Cap>
{
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        self.as_erased().set_name(key, name)
    }
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        self.as_erased().clear_name(key)
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> HasDebugLoc
    for ConstantFloatValue<'ctx, K, B, Cap>
{
    fn debug_loc(self) -> Option<DebugLoc> {
        self.as_erased().debug_loc()
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability>
    From<ConstantFloatValue<'ctx, K, B, Cap>> for Constant<'ctx, B, Cap>
{
    fn from(c: ConstantFloatValue<'ctx, K, B, Cap>) -> Self {
        c.as_constant()
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability>
    From<ConstantFloatValue<'ctx, K, B, Cap>> for Value<'ctx, B, Cap>
{
    fn from(c: ConstantFloatValue<'ctx, K, B, Cap>) -> Self {
        c.as_erased()
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> TryFrom<Constant<'ctx, B, Cap>>
    for ConstantFloatValue<'ctx, FloatDyn, B, Cap>
{
    type Error = IrError;
    fn try_from(c: Constant<'ctx, B, Cap>) -> IrResult<Self> {
        Self::from_kind(c, &c.as_erased().live_data()?.kind)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> ConstantFloatValue<'ctx, FloatDyn, B, Cap> {
    /// Check only the payload once the caller has admitted the constant.
    #[inline]
    pub(crate) fn try_from_admitted(c: Constant<'ctx, B, Cap>) -> IrResult<Self> {
        Self::from_kind(c, &c.as_erased().data().kind)
    }

    #[inline]
    fn from_kind(c: Constant<'ctx, B, Cap>, kind: &ValueKindData) -> IrResult<Self> {
        let ty = c.ty();
        match (ty.data(), kind) {
            (
                TypeData::Half
                | TypeData::Bfloat
                | TypeData::Float
                | TypeData::Double
                | TypeData::X86Fp80
                | TypeData::Fp128
                | TypeData::PpcFp128,
                ValueKindData::Constant(ConstantData::Float(_)),
            ) => Ok(Self::from_parts_typed(c)),
            (
                TypeData::Half
                | TypeData::Bfloat
                | TypeData::Float
                | TypeData::Double
                | TypeData::X86Fp80
                | TypeData::Fp128
                | TypeData::PpcFp128,
                _,
            ) => Err(IrError::Constant(ConstantError::NotAFloatingPointConstant)),
            _ => Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Float,
                got: ty.kind_label(),
            }),
        }
    }
}

macro_rules! impl_constant_float_static_try_from {
    ($marker:ident, $variant:ident, $label:ident) => {
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> TryFrom<Constant<'ctx, B, Cap>>
            for ConstantFloatValue<'ctx, $marker, B, Cap>
        {
            type Error = IrError;
            fn try_from(c: Constant<'ctx, B, Cap>) -> IrResult<Self> {
                let ty = c.ty();
                match (ty.data(), &c.as_erased().live_data()?.kind) {
                    (TypeData::$variant, ValueKindData::Constant(ConstantData::Float(_))) => {
                        Ok(Self::from_parts_typed(c))
                    }
                    (TypeData::$variant, _) => {
                        Err(IrError::Constant(ConstantError::NotAFloatingPointConstant))
                    }
                    _ => Err(IrError::TypeMismatch {
                        expected: TypeKindLabel::$label,
                        got: ty.kind_label(),
                    }),
                }
            }
        }
        impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability>
            From<ConstantFloatValue<'ctx, $marker, B, Cap>>
            for ConstantFloatValue<'ctx, FloatDyn, B, Cap>
        {
            #[inline]
            fn from(c: ConstantFloatValue<'ctx, $marker, B, Cap>) -> Self {
                c.as_dyn()
            }
        }
    };
}
impl_constant_float_static_try_from!(Half, Half, Half);
impl_constant_float_static_try_from!(Bfloat, Bfloat, Bfloat);
impl_constant_float_static_try_from!(f32, Float, Float);
impl_constant_float_static_try_from!(f64, Double, Double);
impl_constant_float_static_try_from!(Fp128, Fp128, Fp128);
impl_constant_float_static_try_from!(X86Fp80, X86Fp80, X86Fp80);
impl_constant_float_static_try_from!(PpcFp128, PpcFp128, PpcFp128);

// --------------------------------------------------------------------------
// IntType: integer-constant constructors
// --------------------------------------------------------------------------

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> IntType<'ctx, W, B, Cap> {
    /// Construct an integer constant from raw 64-bit input. Mirrors
    /// `ConstantInt::get` with an explicit `sign_extend` flag.
    ///
    /// The numeric `value` is interpreted as either zero-extended
    /// (`sign_extend = false`) or sign-extended (`sign_extend = true`)
    /// to the integer's bit-width, then truncated. Returns
    /// `Err(IrError::ImmediateOverflow)` if `value` does not fit
    /// losslessly under the chosen extension scheme.
    ///
    /// Most callers should prefer the type-driven [`Self::const_int`]
    /// helper, which derives the extension mode from the Rust input
    /// type's signedness.
    pub fn const_int_raw(
        self,
        value: u64,
        signedness: crate::Signedness,
    ) -> IrResult<ConstantIntValue<'ctx, W, B, Cap>> {
        let ap = ApInt::new(
            self.bit_width(),
            value,
            signedness,
            crate::ApIntTruncation::RejectOverflow,
        )?;
        self.const_ap_int(&ap)
    }

    /// Construct an integer constant. The Rust input type drives the
    /// extension choice (signed Rust ints sign-extend, unsigned ints
    /// zero-extend, `bool` becomes `i1` true/false).
    ///
    /// For widths the input type fits losslessly into, the call is
    /// infallible. For narrowing inputs (e.g. `i64 -> i32`), use
    /// [`Self::const_int_checked`] or call this on a wider target.
    pub fn const_int<V>(self, v: V) -> ConstantIntValue<'ctx, W, B, Cap>
    where
        V: IntoConstantInt<'ctx, W, B, Error = Infallible>,
    {
        match v.into_constant_int(self) {
            Ok(c) => c,
            Err(_e) => unreachable!("Infallible cannot be constructed"),
        }
    }

    /// Fallible variant for narrowing / dynamic-width targets.
    pub fn const_int_checked<V>(self, v: V) -> IrResult<ConstantIntValue<'ctx, W, B, Cap>>
    where
        V: IntoConstantInt<'ctx, W, B, Error = IrError>,
    {
        v.into_constant_int(self)
    }

    pub fn const_ap_int(self, value: &ApInt) -> IrResult<ConstantIntValue<'ctx, W, B, Cap>> {
        if value.bit_width() != self.bit_width() {
            return Err(IrError::OperandWidthMismatch {
                lhs: self.bit_width(),
                rhs: value.bit_width(),
            });
        }
        Ok(self.const_ap_int_admitted(value))
    }

    /// Intern an APInt whose width is established by its construction.
    pub(crate) fn const_ap_int_admitted(self, value: &ApInt) -> ConstantIntValue<'ctx, W, B, Cap> {
        intern_int_constant(self, value.words().into())
    }

    /// Construct an integer constant from a precomputed
    /// little-endian-words magnitude. Mirrors
    /// `ConstantInt::get(IntegerType*, ArrayRef<uint64_t>)`.
    pub fn const_int_arbitrary_precision(
        self,
        words: &[u64],
    ) -> IrResult<ConstantIntValue<'ctx, W, B, Cap>> {
        let bits = self.bit_width();
        let bits_used = bits_used_in_words(words);
        if bits_used > bits {
            return Err(IrError::ImmediateOverflow {
                value: u128::MAX,
                bits,
            });
        }
        self.const_ap_int(&ApInt::from_words(bits, words))
    }

    /// `iN 0`. Mirrors `Constant::getNullValue(IntegerType*)`.
    pub fn const_zero(self) -> ConstantIntValue<'ctx, W, B, Cap> {
        self.const_ap_int(&ApInt::zero(self.bit_width()))
            .unwrap_or_else(|_| unreachable!("zero ApInt has matching width"))
    }

    /// `iN -1` (all-ones). Mirrors `Constant::getAllOnesValue`.
    pub fn const_all_ones(self) -> ConstantIntValue<'ctx, W, B, Cap> {
        self.const_ap_int(&ApInt::all_ones(self.bit_width()))
            .unwrap_or_else(|_| unreachable!("all-ones ApInt has matching width"))
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability> ConstantIntValue<'ctx, W, B, Cap> {
    #[inline]
    pub fn ty(self) -> IntType<'ctx, W, B, Cap> {
        IntType::new(self.ty, self.module)
    }

    #[inline]
    pub fn bit_width(self) -> u32 {
        self.ty().bit_width()
    }

    pub fn words(self) -> &'ctx [u64] {
        match &self.as_erased().data().kind {
            ValueKindData::Constant(ConstantData::Int(words)) => words,
            _ => unreachable!("ConstantIntValue invariant: kind is Constant::Int"),
        }
    }

    pub fn ap_int(self) -> ApInt {
        ApInt::from_words(self.bit_width(), self.words())
    }

    pub fn value_zext_u128(self) -> Option<u128> {
        self.ap_int().try_zext_u128()
    }

    /// Sign-extend the constant to a 128-bit signed integer. Mirrors
    /// `ConstantInt::getSExtValue` (`lib/IR/Constants.h`). Returns
    /// `None` if the constant's bit width does not fit in 128 bits;
    /// every llvmkit-shipped width (`bool`, `i8`..`i128`, and the
    /// `Width<const N>` form for `N <= 128`) round-trips losslessly.
    ///
    /// Differs from [`Self::value_zext_u128`] only when the high bit
    /// of the type's width is set: this method propagates it across
    /// the upper bits, [`Self::value_zext_u128`] zero-fills.
    pub fn value_sext_i128(self) -> Option<i128> {
        self.ap_int().try_sext_i128()
    }
}

// --------------------------------------------------------------------------
// FloatType: float-constant constructors
// --------------------------------------------------------------------------

impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> FloatType<'ctx, f64, B, Cap> {
    /// Construct a `double` constant from an `f64`. Infallible.
    pub fn const_double(self, value: f64) -> ConstantFloatValue<'ctx, f64, B, Cap> {
        intern_float_constant(self, u128::from(value.to_bits()))
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> FloatType<'ctx, f32, B, Cap> {
    /// Construct a `float` constant from an `f32`. Infallible.
    pub fn const_float(self, value: f32) -> ConstantFloatValue<'ctx, f32, B, Cap> {
        intern_float_constant(self, u128::from(value.to_bits()))
    }
}

/// Can `value` be held by `ty` without loss? Port of
/// `ConstantFP::isValueValidForType` (`llvm/lib/IR/Constants.cpp`).
///
/// Non-floating-point types answer `false` — upstream's `default:` arm, whose
/// comment is "These can't be represented as floating point!". The three
/// narrow types ask by *converting*: a value already at their semantics is
/// trivially valid, anything else must survive `rmNearestTiesToEven` exactly.
/// The three wide ones are pure allow-lists, since every narrower semantics
/// they list is exactly representable in them.
pub fn float_value_is_valid_for_type<'ctx, B: ModuleBrand + 'ctx>(
    ty: Type<'ctx, B, impl Capability>,
    value: &ApFloat,
) -> bool {
    /// The semantics upstream treats as exactly representable everywhere
    /// wider: `IEEEhalf`, `BFloat`, `IEEEsingle`, `IEEEdouble`.
    fn is_narrow(semantics: ApFloatSemantics) -> bool {
        matches!(
            semantics,
            ApFloatSemantics::IeeeHalf
                | ApFloatSemantics::Bfloat
                | ApFloatSemantics::IeeeSingle
                | ApFloatSemantics::IeeeDouble
        )
    }
    fn converts_exactly(value: &ApFloat, to: ApFloatSemantics) -> bool {
        if value.semantics() == to {
            return true;
        }
        let (_, _, loses) = value.convert(to, RoundingMode::NearestTiesToEven);
        matches!(loses, LosesInfo::No)
    }

    let semantics = value.semantics();
    match ty.data() {
        TypeData::Half => converts_exactly(value, ApFloatSemantics::IeeeHalf),
        TypeData::Bfloat => converts_exactly(value, ApFloatSemantics::Bfloat),
        TypeData::Float => converts_exactly(value, ApFloatSemantics::IeeeSingle),
        TypeData::Double => {
            is_narrow(semantics) || converts_exactly(value, ApFloatSemantics::IeeeDouble)
        }
        TypeData::X86Fp80 => {
            is_narrow(semantics) || semantics == ApFloatSemantics::X87DoubleExtended
        }
        TypeData::Fp128 => is_narrow(semantics) || semantics == ApFloatSemantics::IeeeQuad,
        TypeData::PpcFp128 => {
            is_narrow(semantics) || semantics == ApFloatSemantics::PpcDoubleDouble
        }
        _ => false,
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability> FloatType<'ctx, K, B, Cap> {
    pub fn semantics(self) -> ApFloatSemantics {
        match self.as_type().data() {
            TypeData::Half => ApFloatSemantics::IeeeHalf,
            TypeData::Bfloat => ApFloatSemantics::Bfloat,
            TypeData::Float => ApFloatSemantics::IeeeSingle,
            TypeData::Double => ApFloatSemantics::IeeeDouble,
            TypeData::Fp128 => ApFloatSemantics::IeeeQuad,
            TypeData::X86Fp80 => ApFloatSemantics::X87DoubleExtended,
            TypeData::PpcFp128 => ApFloatSemantics::PpcDoubleDouble,
            _ => unreachable!("FloatType invariant: type data is floating-point"),
        }
    }

    pub fn const_ap_float(self, value: &ApFloat) -> IrResult<ConstantFloatValue<'ctx, K, B, Cap>> {
        if value.semantics() != self.semantics() {
            // `got` names the semantics the *value* carries. It used to be the
            // literal `TypeKindLabel::Double`, which made the diagnostic state
            // a fact about the argument that was not read from the argument:
            // an `IeeeQuad` handed to an `f32` rendered "expected float, got
            // double", and any wrong-semantics value handed to a `double`
            // rendered "expected double, got double". `From<ApFloatSemantics>`
            // is `Self::semantics`'s inverse, so with both sides routed
            // through it a rendered diagonal is unreachable here.
            return Err(IrError::TypeMismatch {
                expected: self.as_type().kind_label(),
                got: value.semantics().into(),
            });
        }
        let Some(bits) = value.to_bits().try_zext_u128() else {
            return Err(IrError::ImmediateOverflow {
                value: u128::MAX,
                bits: self.semantics().bit_width(),
            });
        };
        Ok(intern_float_constant(self, bits))
    }

    /// Construct a float constant directly from its bit pattern. Width
    /// of the pattern is implied by the kind.
    pub fn const_from_bits(self, bits: u128) -> ConstantFloatValue<'ctx, K, B, Cap> {
        let ap = ApFloat::from_bits(
            self.semantics(),
            &ApInt::from_words(self.semantics().bit_width(), &u128_to_words_for_float(bits)),
        )
        .unwrap_or_else(|_| unreachable!("const_from_bits constructs matching-width ApFloat"));
        self.const_ap_float(&ap)
            .unwrap_or_else(|_| unreachable!("const_from_bits preserves FloatType semantics"))
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability>
    ConstantFloatValue<'ctx, K, B, Cap>
{
    #[inline]
    pub fn ty(self) -> FloatType<'ctx, K, B, Cap> {
        FloatType::new(self.ty, self.module)
    }

    pub fn bit_pattern(self) -> u128 {
        match &self.as_erased().data().kind {
            ValueKindData::Constant(ConstantData::Float(b)) => *b,
            _ => unreachable!("ConstantFloatValue invariant: kind is Constant::Float"),
        }
    }

    pub fn ap_float(self) -> ApFloat {
        let bits = ApInt::from_words(
            self.ty().semantics().bit_width(),
            &u128_to_words_for_float(self.bit_pattern()),
        );
        ApFloat::from_bits(self.ty().semantics(), &bits)
            .unwrap_or_else(|_| unreachable!("ConstantFloatValue bit-pattern width matches type"))
    }
}

// --------------------------------------------------------------------------
// PointerType: null
// --------------------------------------------------------------------------

impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability> PointerType<'ctx, A, B, Cap> {
    /// `ptr null`. Mirrors `ConstantPointerNull::get`. The constant keeps the
    /// type's address-space marker.
    pub fn const_null(self) -> ConstantPointerNull<'ctx, A, B, Cap> {
        intern_pointer_null(self)
    }

    /// Same as [`Self::const_null`]; mirrors inkwell's `const_zero`.
    #[inline]
    pub fn const_zero(self) -> ConstantPointerNull<'ctx, A, B, Cap> {
        self.const_null()
    }
}

// --------------------------------------------------------------------------
// Aggregate constructors
// --------------------------------------------------------------------------

impl<'ctx, E: VecElem, L: ArrayLen, B: ModuleBrand + 'ctx, Cap: Capability>
    ArrayType<'ctx, E, L, B, Cap>
{
    /// `[N x T] [...]`. Each element must have type `T` exactly.
    /// Mirrors `ConstantArray::get`.
    pub fn const_array<C, I>(
        self,
        writer: crate::ConstantWriter<'_, 'ctx, B>,
        elements: I,
    ) -> IrResult<ConstantAggregate<'ctx, B, Cap>>
    where
        Cap: CanMutate,
        I: IntoIterator<Item = C>,
        C: IntoConstantValue<'ctx, B>,
    {
        let (owner, publication) = writer.admit_user()?;
        self.as_type().slot_in(owner.id())?;
        self.fold_array(publication, elements)
    }

    pub(crate) fn fold_array<C, I>(
        self,
        publication: ConstantPublication<'_>,
        elements: I,
    ) -> IrResult<ConstantAggregate<'ctx, B, Cap>>
    where
        I: IntoIterator<Item = C>,
        C: IntoConstantValue<'ctx, B>,
    {
        let elem_ty = self.element().slot_trusting_same_module();
        let expected_len = self.len();
        let mut ids = Vec::new();
        for elem in elements {
            let value = elem.into_constant(self.module)?.as_erased();
            if value.ty().slot_trusting_same_module() != elem_ty {
                return Err(IrError::TypeIdentityMismatch {
                    expected: self.element().rendered(),
                    got: value.ty().rendered(),
                });
            }
            ids.push(value.slot_trusting_same_module());
        }
        // The matching body writer can be used by the caller's iterator,
        // even when it returns None or drops at the end of the loop.
        self.module.module().require_publishable()?;
        if u64::try_from(ids.len()).unwrap_or_else(|_| unreachable!("element count fits in u64"))
            != expected_len
        {
            return Err(IrError::OperandWidthMismatch {
                lhs: u32::try_from(expected_len).unwrap_or(u32::MAX),
                rhs: u32::try_from(ids.len()).unwrap_or(u32::MAX),
            });
        }
        Ok(intern_aggregate(
            publication,
            self.as_type(),
            ids.into_boxed_slice(),
        ))
    }
}

impl<'ctx, Body: StructBodyState, B: ModuleBrand + 'ctx, Cap: Capability>
    StructType<'ctx, Body, B, Cap>
{
    /// `T { ... }`. Element types must match the struct's declared
    /// body. Mirrors `ConstantStruct::get`.
    pub fn const_struct<C, I>(
        self,
        writer: crate::ConstantWriter<'_, 'ctx, B>,
        elements: I,
    ) -> IrResult<ConstantAggregate<'ctx, B, Cap>>
    where
        Cap: CanMutate,
        I: IntoIterator<Item = C>,
        C: IntoConstantValue<'ctx, B>,
    {
        let (owner, publication) = writer.admit_user()?;
        self.as_type().slot_in(owner.id())?;
        self.fold_struct(publication, elements)
    }

    pub(crate) fn fold_struct<C, I>(
        self,
        publication: ConstantPublication<'_>,
        elements: I,
    ) -> IrResult<ConstantAggregate<'ctx, B, Cap>>
    where
        I: IntoIterator<Item = C>,
        C: IntoConstantValue<'ctx, B>,
    {
        // The struct must already have a body (literal structs always
        // do; identified structs need `set_struct_body` first).
        let count = self.field_count();
        let mut ids = Vec::new();
        for (i, elem) in elements.into_iter().enumerate() {
            let value = elem.into_constant(self.module)?.as_erased();
            let field = self.field_type(i).ok_or(IrError::OperandWidthMismatch {
                lhs: u32::try_from(count).unwrap_or(u32::MAX),
                rhs: u32::try_from(i + 1).unwrap_or(u32::MAX),
            })?;
            if value.ty().slot_trusting_same_module() != field.slot_trusting_same_module() {
                return Err(IrError::TypeIdentityMismatch {
                    expected: field.rendered(),
                    got: value.ty().rendered(),
                });
            }
            ids.push(value.slot_trusting_same_module());
        }
        // Recheck after the caller's iterator, as in fold_array.
        self.module.module().require_publishable()?;
        if ids.len() != count {
            return Err(IrError::OperandWidthMismatch {
                lhs: u32::try_from(count).unwrap_or(u32::MAX),
                rhs: u32::try_from(ids.len()).unwrap_or(u32::MAX),
            });
        }
        Ok(intern_aggregate(
            publication,
            self.as_type(),
            ids.into_boxed_slice(),
        ))
    }
}

impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand + 'ctx, Cap: Capability>
    VectorType<'ctx, E, L, B, Cap>
{
    /// `<N x T> < ... >`. Mirrors `ConstantVector::get`.
    ///
    /// **The scalable case has no `ConstantVector::get` to mirror.** Upstream's
    /// takes an `ArrayRef<Constant *>` and hands it to
    /// `FixedVectorType::get(V.front()->getType(), V.size())`, so an
    /// element-list constant is *always* fixed-width there and a scalable
    /// vector constant can only be born from
    /// `ConstantVector::getSplat(ElementCount, V)` — one value, replicated.
    /// Here a scalable list must have exactly `min_len` entries, every entry
    /// the same constant, so what this builds is `getSplat` under another
    /// spelling and nothing else ([`Self::const_splat`] is the direct one).
    /// Without that rule a non-uniform scalable constant is constructible and
    /// prints text neither LLVM nor llvmkit's own `.ll` parser will read back.
    ///
    /// A list whose lanes are all one constant is stored as that constant,
    /// as [`Self::const_splat`] stores it, so the two spellings are one
    /// constant.
    pub fn const_vector<C, I>(
        self,
        writer: crate::ConstantWriter<'_, 'ctx, B>,
        elements: I,
    ) -> IrResult<ConstantAggregate<'ctx, B, Cap>>
    where
        Cap: CanMutate,
        I: IntoIterator<Item = C>,
        C: IntoConstantValue<'ctx, B>,
    {
        let (owner, publication) = writer.admit_user()?;
        self.as_type().slot_in(owner.id())?;
        self.fold_vector(publication, elements)
    }

    pub(crate) fn fold_vector<C, I>(
        self,
        publication: ConstantPublication<'_>,
        elements: I,
    ) -> IrResult<ConstantAggregate<'ctx, B, Cap>>
    where
        I: IntoIterator<Item = C>,
        C: IntoConstantValue<'ctx, B>,
    {
        let elem_ty = self.element().slot_trusting_same_module();
        let mut ids = Vec::new();
        for elem in elements {
            let value = elem.into_constant(self.module)?.as_erased();
            if value.ty().slot_trusting_same_module() != elem_ty {
                return Err(IrError::TypeIdentityMismatch {
                    expected: self.element().rendered(),
                    got: value.ty().rendered(),
                });
            }
            ids.push(value.slot_trusting_same_module());
        }
        // Recheck after the caller's iterator, as in fold_array.
        self.module.module().require_publishable()?;
        let n = ids.len();
        let expected = usize::try_from(self.min_len().get())
            .unwrap_or_else(|_| unreachable!("vector lane count fits in usize"));
        if n != expected {
            return Err(IrError::OperandWidthMismatch {
                lhs: u32::try_from(expected).unwrap_or(u32::MAX),
                rhs: u32::try_from(n).unwrap_or(u32::MAX),
            });
        }
        if self.is_scalable()
            && let Some(first) = ids.first().copied()
            && ids.iter().any(|id| *id != first)
        {
            return Err(IrError::Constant(ConstantError::ScalableVectorNotSplat));
        }
        Ok(intern_aggregate(
            publication,
            self.as_type(),
            ids.into_boxed_slice(),
        ))
    }

    /// `<N x T> splat (T V)`. Mirrors `ConstantVector::getSplat(ElementCount,
    /// V)` at this type's element count: the zero, `undef` or `poison` its
    /// canonicalisation names, and otherwise the splat, which stores the one
    /// element whatever the lane count, so `<4294967295 x i32> splat (i32 1)`
    /// costs one constant. Upstream's fixed branch builds every lane (a
    /// `ConstantDataVector` or a `ConstantVector`) and its scalable branch a
    /// `shufflevector` expression; [`Constant::kind`] answers those classes.
    ///
    /// `element` must be of this type's element type, as
    /// `VectorType::get(V->getType(), EC)` makes it upstream.
    pub fn const_splat<C>(
        self,
        writer: crate::ConstantWriter<'_, 'ctx, B>,
        element: C,
    ) -> IrResult<ConstantAggregate<'ctx, B, Cap>>
    where
        Cap: CanMutate,
        C: IntoConstantValue<'ctx, B>,
    {
        let (owner, publication) = writer.admit_user()?;
        self.as_type().slot_in(owner.id())?;
        self.fold_splat(publication, element)
    }

    pub(crate) fn fold_splat<C>(
        self,
        publication: ConstantPublication<'_>,
        element: C,
    ) -> IrResult<ConstantAggregate<'ctx, B, Cap>>
    where
        C: IntoConstantValue<'ctx, B>,
    {
        let value = element.into_constant(self.module)?.as_erased();
        if value.ty().slot_trusting_same_module() != self.element().slot_trusting_same_module() {
            return Err(IrError::TypeIdentityMismatch {
                expected: self.element().rendered(),
                got: value.ty().rendered(),
            });
        }
        let ty = self.as_type();
        let module = ty.module;
        let slot = ty.slot_trusting_same_module();
        let id = intern_canonical_aggregate(
            publication,
            module.module(),
            slot,
            splat_canonical(module, value.slot_trusting_same_module()),
        );
        Ok(ConstantAggregate::from_parts(constant_handle(
            id, module, slot,
        )))
    }
}

// --------------------------------------------------------------------------
// Parser-needed ConstantExpr and special constants
// --------------------------------------------------------------------------

#[derive(Branded)]
#[branded(Debug, Clone)]
pub struct ConstantExprOptions<'ctx, B: ModuleBrand> {
    /// A record, so the type is kept `ReadOnly` whatever capability it was
    /// given at; the constructor admits it by slot.
    source_ty: Option<Type<'ctx, B, ReadOnly>>,
    flags: ConstantExprFlags,
}

impl<'ctx, B: ModuleBrand> Default for ConstantExprOptions<'ctx, B> {
    fn default() -> Self {
        Self {
            source_ty: None,
            flags: ConstantExprFlags::none(),
        }
    }
}

impl<'ctx, B: ModuleBrand> ConstantExprOptions<'ctx, B> {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn source_ty<C: Capability>(mut self, ty: Type<'ctx, B, C>) -> Self {
        self.source_ty = Some(ty.read_only());
        self
    }

    #[must_use]
    pub fn flags(mut self, flags: ConstantExprFlags) -> Self {
        self.flags = flags;
        self
    }

    #[inline]
    pub const fn source_type(&self) -> Option<Type<'ctx, B, ReadOnly>> {
        self.source_ty
    }

    #[inline]
    pub const fn constant_flags(&self) -> &ConstantExprFlags {
        &self.flags
    }
}

// The constant constructors retain the module reference's capability (R12).
// A fresh constant user adds reverse edges. Materializing folds therefore
// require a writer even when the operand's reference is read-only.
pub(crate) struct ConstantExpressions<'loan, 'ctx, B: ModuleBrand, C: Capability> {
    module: ModuleRef<'ctx, B, C>,
    publication: ConstantPublication<'loan>,
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> ConstantExpressions<'_, 'ctx, B, C> {
    /// Construct a parser-needed LLVM `ConstantExpr`.
    pub(crate) fn create<Operands, Indices, Mask>(
        self,
        result_ty: Type<'ctx, B, impl Capability>,
        opcode: ConstantExprOpcode,
        operands: Operands,
        indices: Indices,
        mask: Mask,
        flags: ConstantExprFlags,
    ) -> IrResult<Constant<'ctx, B, C>>
    where
        Operands: IntoIterator<Item = Value<'ctx, B, C>>,
        Indices: IntoIterator<Item = u32>,
        Mask: IntoIterator<Item = i32>,
    {
        self.create_with_options(
            result_ty,
            opcode,
            operands,
            indices,
            mask,
            ConstantExprOptions::new().flags(flags),
        )
    }

    /// Construct a parser-needed LLVM `ConstantExpr` with options such as an
    /// explicit `getelementptr` source element type.
    pub(crate) fn create_with_options<Operands, Indices, Mask>(
        self,
        result_ty: Type<'ctx, B, impl Capability>,
        opcode: ConstantExprOpcode,
        operands: Operands,
        indices: Indices,
        mask: Mask,
        options: ConstantExprOptions<'ctx, B>,
    ) -> IrResult<Constant<'ctx, B, C>>
    where
        Operands: IntoIterator<Item = Value<'ctx, B, C>>,
        Indices: IntoIterator<Item = u32>,
        Mask: IntoIterator<Item = i32>,
    {
        let Self {
            module,
            publication,
        } = self;
        // Every caller handle is admitted before anything is canonicalized,
        // folded or interned in this module.
        let owner = module.id();
        let result_ty = result_ty.admitted_at(module)?;
        // Internal: admitted on the line above.
        let result_ty_slot = result_ty.slot_trusting_same_module();
        let source_ty_id = options
            .source_type()
            .map(|ty| ty.slot_in(owner))
            .transpose()?;
        let mut ids = Vec::new();
        for operand in operands {
            let slot = operand.slot_in(owner)?;
            if !is_constant_value(module.module(), slot) {
                return Err(ConstantError::NonConstantOperand.into());
            }
            ids.push(slot);
        }
        let mut data = ConstantExprData {
            opcode,
            result_ty: result_ty_slot,
            source_ty: source_ty_id,
            operands: ids.into_boxed_slice(),
            indices: indices.into_iter().collect::<Vec<_>>().into_boxed_slice(),
            mask: mask.into_iter().collect::<Vec<_>>().into_boxed_slice(),
            flags: canonical_constant_expr_flags(options.constant_flags().clone()),
        };
        // The operand, index and mask iterators can all run client code.
        // Even a fold may publish a new constant user.
        module.module().require_publishable()?;
        canonicalize_constant_expr_data(publication, module.module(), &mut data)?;
        if let Some(folded) = fold_constant_expr_data(publication, module, result_ty, &data)? {
            return Ok(folded);
        }
        let id = intern_constant_expr_or_splat(publication, module.module(), data);
        Ok(constant_handle::<B, _, _>(id, module, result_ty_slot))
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> ModuleRef<'ctx, B, C> {
    /// Pair an admitted fold's module capability with its active writer.
    #[inline]
    pub(crate) fn expressions<'loan>(
        self,
        publication: ConstantPublication<'loan>,
    ) -> ConstantExpressions<'loan, 'ctx, B, C> {
        ConstantExpressions {
            module: self,
            publication,
        }
    }

    /// `blockaddress(@function, %block)`.
    pub(crate) fn block_address<R, S, FunctionCapability, BlockCapability>(
        self,
        publication: ConstantPublication<'_>,
        function: FunctionValue<'ctx, R, B, FunctionCapability>,
        block: &BasicBlock<'ctx, R, S, B, BlockParamsDyn, BlockCapability>,
    ) -> IrResult<Constant<'ctx, B, C>>
    where
        R: ReturnMarker,
        S: BlockTerminationState,
        FunctionCapability: Capability,
        BlockCapability: Capability,
    {
        // Both handles are admitted before the parent check reads the block's
        // parent through this module.
        let owner = self.id();
        let function_slot = function.slot_in(owner)?;
        let block_slot = block.to_erased().slot_in(owner)?;
        if block.parent_id() != Some(function_slot) {
            return Err(IrError::Constant(ConstantError::BlockAddressOfForeignBlock));
        }
        let ty = self
            .ptr_type(function.address_space())
            .as_type()
            .slot_trusting_same_module();
        let id = publication.intern_constant_block_address(ty, function_slot, block_slot);
        Ok(constant_handle::<B, _, _>(id, self, ty))
    }

    /// `dso_local_equivalent @function`. Mirrors
    /// `DSOLocalEquivalent::DSOLocalEquivalent`, typed `GV->getType()`.
    pub(crate) fn dso_local_equivalent<FunctionCapability: Capability>(
        self,
        publication: ConstantPublication<'_>,
        function: FunctionValue<'ctx, Dyn, B, FunctionCapability>,
    ) -> IrResult<Constant<'ctx, B, C>> {
        let function_slot = function.slot_in(self.id())?;
        let ty = self
            .ptr_type(function.address_space())
            .as_type()
            .slot_trusting_same_module();
        let id = publication.intern_constant_dso_local_equivalent(ty, function_slot);
        Ok(constant_handle::<B, _, _>(id, self, ty))
    }
    /// `dso_local_equivalent` over a function, alias-to-function, or ifunc.
    pub(crate) fn dso_local_equivalent_global(
        self,
        publication: ConstantPublication<'_>,
        global: Constant<'ctx, B, C>,
    ) -> IrResult<Constant<'ctx, B, C>> {
        // Admitted before this module's arena is read at its slot.
        let global_slot = global.slot_in(self.id())?;
        let value = match &self.context().value_data(global_slot).kind {
            ValueKindData::Constant(ConstantData::GlobalValueRef { value }) => {
                Value::from_parts(*value, self, self.context().value_data(*value).ty)
            }
            _ => global.as_erased(),
        };
        let value_slot = value.slot_trusting_same_module();
        let is_function_like = match &self.context().value_data(value_slot).kind {
            ValueKindData::Function(_) => true,
            ValueKindData::GlobalAlias(_) => crate::GlobalAlias::try_from(value)?
                .value_type()
                .is_function(),
            ValueKindData::GlobalIfunc(_) => crate::GlobalIfunc::try_from(value)?
                .value_type()
                .is_function(),
            _ => false,
        };
        if !is_function_like {
            return Err(IrError::Constant(ConstantError::DsoLocalEquivalentTarget));
        }
        let ty = global_value_type(value).slot_trusting_same_module();
        let id = publication.intern_constant_dso_local_equivalent(ty, value_slot);
        Ok(constant_handle::<B, _, _>(id, self, ty))
    }

    /// `no_cfi @function`. Mirrors `NoCFIValue::NoCFIValue`, typed
    /// `GV->getType()`.
    pub(crate) fn no_cfi<FunctionCapability: Capability>(
        self,
        publication: ConstantPublication<'_>,
        function: FunctionValue<'ctx, Dyn, B, FunctionCapability>,
    ) -> IrResult<Constant<'ctx, B, C>> {
        let function_slot = function.slot_in(self.id())?;
        let ty = self
            .ptr_type(function.address_space())
            .as_type()
            .slot_trusting_same_module();
        let id = publication.intern_constant_no_cfi(ty, function_slot);
        Ok(constant_handle::<B, _, _>(id, self, ty))
    }

    /// `no_cfi` over any global value reference.
    pub(crate) fn no_cfi_global(
        self,
        publication: ConstantPublication<'_>,
        global: Constant<'ctx, B, C>,
    ) -> IrResult<Constant<'ctx, B, C>> {
        // Admitted before this module's arena is read at its slot.
        let global_slot = global.slot_in(self.id())?;
        let value = match &self.context().value_data(global_slot).kind {
            ValueKindData::Constant(ConstantData::GlobalValueRef { value }) => {
                Value::from_parts(*value, self, self.context().value_data(*value).ty)
            }
            _ => global.as_erased(),
        };
        let value_slot = value.slot_trusting_same_module();
        match &self.context().value_data(value_slot).kind {
            ValueKindData::Function(_)
            | ValueKindData::GlobalVariable(_)
            | ValueKindData::GlobalAlias(_)
            | ValueKindData::GlobalIfunc(_) => {}
            _ => {
                return Err(IrError::Constant(ConstantError::NoCfiTarget));
            }
        }
        let ty = global_value_type(value).slot_trusting_same_module();
        let id = publication.intern_constant_no_cfi(ty, value_slot);
        Ok(constant_handle::<B, _, _>(id, self, ty))
    }

    /// `ptrauth (ptr <pointer>, i32 <key>, i64 <discriminator>, ptr <addr-discriminator>, ptr <deactivation-symbol>)`.
    pub(crate) fn ptr_auth<Pointer, Key, Discriminator, AddrDiscriminator, DeactivationSymbol>(
        self,
        publication: ConstantPublication<'_>,
        pointer: Pointer,
        key: Key,
        discriminator: Discriminator,
        addr_discriminator: AddrDiscriminator,
        deactivation_symbol: DeactivationSymbol,
    ) -> IrResult<Constant<'ctx, B, C>>
    where
        Pointer: IsConstant<'ctx, B>,
        Key: IsConstant<'ctx, B>,
        Discriminator: IsConstant<'ctx, B>,
        AddrDiscriminator: IsConstant<'ctx, B>,
        DeactivationSymbol: IsConstant<'ctx, B>,
    {
        let pointer = pointer.as_constant().as_erased();
        let key = key.as_constant().as_erased();
        let discriminator = discriminator.as_constant().as_erased();
        let addr_discriminator = addr_discriminator.as_constant().as_erased();
        let deactivation_symbol = deactivation_symbol.as_constant().as_erased();
        // All five are admitted before any of them is read through this module.
        let owner = self.id();
        let pointer_slot = pointer.slot_in(owner)?;
        let key_slot = key.slot_in(owner)?;
        let discriminator_slot = discriminator.slot_in(owner)?;
        let addr_discriminator_slot = addr_discriminator.slot_in(owner)?;
        let deactivation_symbol_slot = deactivation_symbol.slot_in(owner)?;
        self.ptr_auth_admitted(
            publication,
            pointer_slot,
            key_slot,
            discriminator_slot,
            addr_discriminator_slot,
            deactivation_symbol_slot,
        )
    }

    // Parser resolution already owns these slots. Re-entering public
    // admission mid-rewrite would mistake our guard for an interruption.
    fn ptr_auth_admitted(
        self,
        publication: ConstantPublication<'_>,
        pointer_slot: ValueSlot,
        key_slot: ValueSlot,
        discriminator_slot: ValueSlot,
        addr_discriminator_slot: ValueSlot,
        deactivation_symbol_slot: ValueSlot,
    ) -> IrResult<Constant<'ctx, B, C>> {
        let ty_of = |slot| Type::new(self.value_data(slot).ty, self);
        if !ty_of(pointer_slot).is_pointer() {
            return Err(PtrAuthRequirement::BasePointer.into());
        }
        if !is_int_constant_with_type(
            self.module(),
            key_slot,
            self.i32_type().as_type().slot_trusting_same_module(),
        ) {
            return Err(PtrAuthRequirement::Key.into());
        }
        if !is_int_constant_with_type(
            self.module(),
            discriminator_slot,
            self.i64_type().as_type().slot_trusting_same_module(),
        ) {
            return Err(PtrAuthRequirement::IntegerDiscriminator.into());
        }
        if !ty_of(addr_discriminator_slot).is_pointer() {
            return Err(PtrAuthRequirement::AddressDiscriminator.into());
        }
        if !ty_of(deactivation_symbol_slot).is_pointer() {
            return Err(PtrAuthRequirement::DeactivationSymbolType.into());
        }
        if !is_global_value_or_null_constant(self.module(), deactivation_symbol_slot) {
            return Err(PtrAuthRequirement::DeactivationSymbolValue.into());
        }
        let ty = self.value_data(pointer_slot).ty;
        let id = publication.intern_constant_ptrauth(
            ty,
            pointer_slot,
            key_slot,
            discriminator_slot,
            addr_discriminator_slot,
            deactivation_symbol_slot,
        );
        Ok(constant_handle::<B, _, _>(id, self, ty))
    }

    /// `token none`.
    pub(crate) fn token_none(self) -> Constant<'ctx, B, C> {
        let ty = self.token_type().as_type().slot_trusting_same_module();
        let id = self.context().intern_constant_token_none(ty);
        constant_handle::<B, _, _>(id, self, ty)
    }

    /// `target(...) none`.
    pub(crate) fn target_ext_none(
        self,
        ty: Type<'ctx, B, impl Capability>,
    ) -> IrResult<Constant<'ctx, B, C>> {
        let ty_slot = ty.slot_in(self.id())?;
        let target_ty = TargetExtType::try_from(ty).map_err(|_| IrError::TypeMismatch {
            expected: TypeKindLabel::TargetExt,
            got: ty.kind_label(),
        })?;
        if !target_ty.has_property(TargetExtProperty::HasZeroInit) {
            return Err(IrError::Constant(ConstantError::NullOfTypeWithoutZeroInit));
        }
        let id = self.context().intern_constant_target_ext_none(ty_slot);
        Ok(constant_handle::<B, _, _>(id, self, ty_slot))
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> ModuleRef<'ctx, B, Mutable> {
    /// Parser-only placeholder for a value referenced before it is defined.
    /// It must be RAUW'd to the real definition before the parsed module is
    /// observed. Only a writer for this module can publish the sentinel.
    ///
    /// Mirrors the sentinel side of `LLParser::getGlobalVal` /
    /// `PerFunctionState::getVal`: upstream mints an `Argument` (or, for a
    /// `@`-reference, an external-weak `GlobalVariable`) of the demanded type
    /// and remembers it until the definition arrives. The non-first-class
    /// rejection is upstream's `invalid use of a non-first-class type`, which
    /// the parser renders at the reference's own location.
    pub(crate) fn forward_ref_value_placeholder(
        self,
        authority: PublicationAuthority<'_, 'ctx>,
        ty: Type<'ctx, B, impl Capability>,
    ) -> IrResult<ForwardRefValue<'ctx, B>> {
        if self.id() != authority.core().id() {
            return Err(IrError::ForeignLayoutToken);
        }
        let ty_slot = ty.slot_in(self.id())?;
        if !ty.is_first_class() {
            return Err(IrError::Constant(
                ConstantError::ForwardReferenceNotFirstClass,
            ));
        }
        let edit = authority.begin_semantic_edit()?;
        let id = edit.push_constant_forward_ref_placeholder(ty_slot);
        edit.complete();
        Ok(ForwardRefValue::from_constant(constant_handle::<B, _, _>(
            id, self, ty_slot,
        )))
    }
}

fn fold_constant_expr_data<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    module: ModuleRef<'ctx, B, C>,
    result_ty: Type<'ctx, B, C>,
    data: &ConstantExprData,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some(operands) = constant_expr_operands(module, &data.operands) else {
        return Ok(None);
    };
    match data.opcode.shape() {
        ConstantExprShape::Binary(opcode) => {
            let [lhs, rhs] = operands.as_slice() else {
                return Ok(None);
            };
            constant_fold_binary_instruction_trusting_same_module(publication, opcode, *lhs, *rhs)
        }
        ConstantExprShape::Cast(opcode) => {
            let [operand] = operands.as_slice() else {
                return Ok(None);
            };
            constant_fold_cast_instruction_trusting_same_module(
                publication,
                opcode,
                *operand,
                result_ty,
            )
        }
        ConstantExprShape::GetElementPtr => {
            // An expression without a source type is not one
            // `ConstantFoldGetElementPtr` is handed.
            if data.source_ty.is_none() {
                return Ok(None);
            }
            let Some((base, indices)) = operands.split_first() else {
                return Ok(None);
            };
            let in_range = match &data.flags {
                ConstantExprFlags::Gep(flags) => flags.in_range(),
                _ => None,
            };
            constant_fold_get_element_ptr_trusting_same_module(
                publication,
                *base,
                indices,
                in_range,
            )
        }
        ConstantExprShape::ExtractElement => {
            let [vector, index] = operands.as_slice() else {
                return Ok(None);
            };
            constant_fold_extract_element_instruction_trusting_same_module(
                publication,
                *vector,
                *index,
            )
        }
        ConstantExprShape::InsertElement => {
            let [vector, element, index] = operands.as_slice() else {
                return Ok(None);
            };
            constant_fold_insert_element_instruction_trusting_same_module(
                publication,
                *vector,
                *element,
                *index,
            )
        }
        ConstantExprShape::ShuffleVector => {
            let [lhs, rhs, mask] = operands.as_slice() else {
                return Ok(None);
            };
            crate::constant_fold::constant_fold_shuffle_vector_with_mask_constant(
                publication,
                *lhs,
                *rhs,
                *mask,
            )
        }
    }
}

/// `ConstantExpr::getWithOperands` for an expression whose operands changed:
/// canonicalised and validated as a constructor would, folded where it folds,
/// and otherwise interned ([`intern_constant_expr_or_splat`]).
fn reinterned_expression(
    publication: ConstantPublication<'_>,
    module: &ModuleCore,
    mut expr: ConstantExprData,
) -> IrResult<ValueSlot> {
    canonicalize_constant_expr_data(publication, module, &mut expr)?;
    let module_ref = ModuleRef::<DynBrand, ReadOnly>::new(module);
    let result_ty = Type::new(expr.result_ty, module_ref);
    if let Some(folded) = fold_constant_expr_data(publication, module_ref, result_ty, &expr)? {
        return Ok(folded.slot_trusting_same_module());
    }
    Ok(intern_constant_expr_or_splat(publication, module, expr))
}

/// Intern the expression `data`, unless it is the expression
/// `ConstantVector::getSplat` builds for a scalable vector, which is stored as
/// that splat ([`ConstantData::Splat`]). Upstream's `getSplat` and the same
/// expression written out are one uniqued `ConstantExpr`, so the two must be
/// one constant here.
fn intern_constant_expr_or_splat(
    publication: ConstantPublication<'_>,
    module: &ModuleCore,
    data: ConstantExprData,
) -> ValueSlot {
    match scalable_get_splat_element(module, &data) {
        Some(element) => intern_canonical_aggregate(
            publication,
            module,
            data.result_ty,
            splat_canonical(ModuleRef::<DynBrand, ReadOnly>::new(module), element),
        ),
        None => publication.intern_constant_expr(data),
    }
}

/// The `V` of `shufflevector (insertelement (poison, V, i64 0), poison,
/// zeroinitializer)` at a scalable type: exactly the expression
/// `ConstantVector::getSplat`'s scalable branch builds (`Type *IdxTy =
/// Type::getInt64Ty(…)`, one `PoisonV` for both, a mask of zeros). Any other
/// spelling, an `i32` index say, is another constant upstream too.
fn scalable_get_splat_element(module: &ModuleCore, data: &ConstantExprData) -> Option<ValueSlot> {
    let context = module.context();
    let parts = crate::constant::SplatExpression::of(context, data)?;
    // The spelling `Context::get_splat_insert` and `Context::get_splat_shuffle`
    // build, recognised without interning (`Context::is_get_splat`).
    context
        .is_get_splat(data.result_ty, parts.insert, data)
        .then_some(parts.element)
}

fn constant_expr_operands<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    operands: &[ValueSlot],
) -> Option<Vec<Constant<'ctx, B, C>>> {
    operands
        .iter()
        .map(|id| constant_from_id(module, *id))
        .collect()
}

// --------------------------------------------------------------------------
// Undef / Poison
// --------------------------------------------------------------------------

impl<'ctx, B: ModuleBrand + 'ctx, Cap: Capability> Type<'ctx, B, Cap> {
    /// `undef <type>`. Mirrors `UndefValue::get`.
    pub fn undef(self) -> UndefValue<'ctx, B, Cap> {
        intern_undef(self)
    }

    /// `poison <type>`. Mirrors `PoisonValue::get`.
    pub fn poison(self) -> PoisonValue<'ctx, B, Cap> {
        intern_poison(self)
    }

    /// The all-ones value of this type. Ports `Constant::getAllOnesValue`:
    /// an integer's `APInt::getAllOnes`, a float's
    /// `APFloat::getAllOnesValue` (the all-ones bit pattern), and for a vector
    /// `ConstantVector::getSplat` of its element's. `None` for any other type,
    /// where upstream's closing `cast<VectorType>(Ty)` asserts.
    /// Building the vector splat may add a reverse use of its scalar element.
    pub fn all_ones_value(
        self,
        key: &mut LayoutToken<'ctx, B>,
    ) -> IrResult<Option<Constant<'ctx, B, Cap>>> {
        let publication = key.admit_fold(self.module.id())?;
        Ok(crate::constant_fold::all_ones_constant_for_type(
            publication,
            self,
        ))
    }

    /// The all-zero constant of this type, or `None` for a type that has
    /// none. Ports `Constant::getNullValue`, case by case.
    ///
    /// An array, a struct (an opaque one included: `ConstantAggregateZero::get`
    /// asserts only `Ty->isStructTy()`) or a vector answers its one
    /// `ConstantAggregateZero`, which keeps no elements, so a long array costs
    /// what a short one does.
    ///
    /// `None` stands for two of upstream's failures: the `default` arm's
    /// `llvm_unreachable("Cannot create a null constant of that type!")` —
    /// `void`, `label`, `metadata`, `x86_amx` and a function type — and the
    /// assert in `ConstantTargetNone::get` on a target type without
    /// `HasZeroInit`. `exnref` answers `None` too: it is llvmkit's own type,
    /// with no upstream `TypeID` to have a case (`docs/divergences.md` entry
    /// 103).
    pub fn null_value(self) -> Option<Constant<'ctx, B, Cap>> {
        let module = self.module;
        let slot = self.slot_trusting_same_module();
        match AnyTypeEnum::from(self) {
            // `case Type::IntegerTyID: return ConstantInt::get(Ty, 0);`
            AnyTypeEnum::Int(int_ty) => Some(int_ty.const_zero().as_constant()),
            // The seven floating-point cases: `ConstantFP::get(Ty->getContext(),
            // APFloat::getZero(Ty->getFltSemantics()))`. `+0.0` is the all-zero
            // bit pattern at every semantics, `ppc_fp128`'s pair of doubles
            // included.
            AnyTypeEnum::Float(float_ty) => Some(float_ty.const_from_bits(0).as_constant()),
            // `case Type::PointerTyID: return
            // ConstantPointerNull::get(cast<PointerType>(Ty));`
            AnyTypeEnum::Pointer(pointer_ty) => Some(pointer_ty.const_null().as_constant()),
            // `case Type::StructTyID: case Type::ArrayTyID: case
            // Type::FixedVectorTyID: case Type::ScalableVectorTyID: return
            // ConstantAggregateZero::get(Ty);`
            AnyTypeEnum::Struct(_) | AnyTypeEnum::Array(_) | AnyTypeEnum::Vector(_) => {
                let id = module
                    .module()
                    .context()
                    .intern_constant_aggregate_zero(slot);
                Some(constant_handle(id, module, slot))
            }
            // `case Type::TokenTyID: return
            // ConstantTokenNone::get(Ty->getContext());`
            AnyTypeEnum::Token(_) => Some(module.token_none()),
            // `case Type::TargetExtTyID: return
            // ConstantTargetNone::get(cast<TargetExtType>(Ty));`, which asserts
            // `Ty->hasProperty(TargetExtType::HasZeroInit)`.
            AnyTypeEnum::TargetExt(target_ty) => {
                if !target_ty.has_property(TargetExtProperty::HasZeroInit) {
                    return None;
                }
                let id = module
                    .module()
                    .context()
                    .intern_constant_target_ext_none(slot);
                Some(constant_handle(id, module, slot))
            }
            // `default: // Function, Label, or Opaque type?
            // llvm_unreachable("Cannot create a null constant of that type!");`
            AnyTypeEnum::Void(_)
            | AnyTypeEnum::Label(_)
            | AnyTypeEnum::Metadata(_)
            | AnyTypeEnum::X86Amx(_)
            | AnyTypeEnum::Function(_) => None,
            // llvmkit's own `exnref`, which no upstream `TypeID` names
            // (`docs/divergences.md` entry 103), has no null value either.
            AnyTypeEnum::WasmExnRef(_) => None,
        }
    }
}

fn is_int_constant_with_type(module: &ModuleCore, id: ValueSlot, ty: TypeSlot) -> bool {
    module.context().value_data(id).ty == ty
        && matches!(
            &module.context().value_data(id).kind,
            ValueKindData::Constant(ConstantData::Int(_))
        )
}

fn is_global_value_or_null_constant(module: &ModuleCore, id: ValueSlot) -> bool {
    matches!(
        &module.context().value_data(id).kind,
        ValueKindData::Constant(ConstantData::GlobalValueRef { .. } | ConstantData::PointerNull)
    )
}
fn canonical_constant_expr_flags(flags: ConstantExprFlags) -> ConstantExprFlags {
    match flags {
        ConstantExprFlags::Overflowing(flags) if flags.is_empty() => ConstantExprFlags::None,
        ConstantExprFlags::Gep(flags) => {
            let (no_wrap, in_range) = flags.into_parts();
            ConstantExprFlags::gep_raw(
                crate::GepNoWrapFlags::from_bits_canonical(no_wrap.bits()),
                in_range,
            )
        }
        flags => flags,
    }
}

/// Admit the constructor's canonical operands before publishing any splats.
/// A verifier instead validates the stored operands exactly as written.
fn canonicalize_constant_expr_data(
    publication: ConstantPublication<'_>,
    module: &ModuleCore,
    data: &mut ConstantExprData,
) -> IrResult<()> {
    if matches!(data.opcode, ConstantExprOpcode::GetElementPtr)
        && let Some(source_ty) = data.source_ty
        && let Some(count) = module.context().type_data(data.result_ty).element_count()
    {
        return canonicalize_gep_operands(publication, module, data, source_ty, count);
    }
    validate_constant_expr_data(module, data)
}

/// ConstantExpr::getGetElementPtr scalarizes vector struct indices and
/// splats scalar sequential indices. Record where to splat while walking
/// the path, since creating a splat can change an existing value's uses.
fn canonicalize_gep_operands(
    publication: ConstantPublication<'_>,
    module: &ModuleCore,
    data: &mut ConstantExprData,
    mut current: TypeSlot,
    result_count: ElementCount,
) -> IrResult<()> {
    let module_ref = ModuleRef::<DynBrand, ReadOnly>::new(module);
    let mut splats = Vec::new();
    let mut path = Ok(());
    for (position, index) in data.operands.iter_mut().enumerate().skip(1) {
        let is_struct_index =
            position > 1 && matches!(module.context().type_data(current), TypeData::Struct(_));
        let index_ty = Type::new(module.context().value_data(*index).ty, module_ref);
        let index_count = index_ty.data().element_count();
        if let Some(index_count) = index_count
            && index_count != result_count
        {
            return Err(GepConstantError::VectorWidthMismatch.into());
        }
        if !is_struct_index && index_count.is_none() {
            require_component(TypePosition::VectorElement, index_ty)?;
            splats.push(position);
        }

        if position == 1 {
            continue;
        }
        let Some(step) = type_at_gep_index(module, current, *index) else {
            // Report the path error after flag, operand type and lane errors.
            path = Err(GepConstantError::InvalidIndices);
            break;
        };
        current = step.indexed_type;
        *index = step.canonical_index;
    }

    validate_constant_expr_flags(data)?;
    let types = constant_expr_operand_types(module, data);
    validate_gep_constant_expr(
        module,
        data,
        Type::new(data.result_ty, module_ref),
        &types,
        (!splats.is_empty()).then_some(result_count),
    )?;
    path?;

    for position in splats {
        let scalar = data.operands[position];
        let vector_ty = module.context().vector_type_with_scalability(
            types[position].slot_trusting_same_module(),
            result_count.min,
            result_count.scalable,
        );
        data.operands[position] = intern_canonical_aggregate(
            publication,
            module,
            vector_ty,
            splat_canonical(module_ref, scalar),
        );
    }
    Ok(())
}

/// Ports the mask-value tail of `ShuffleVectorInst::isValidOperands(const
/// Value *V1, const Value *V2, const Value *Mask)` (`Instructions.cpp`),
/// beginning at its
/// `if (isa<UndefValue>(Mask) || isa<ConstantAggregateZero>(Mask)) return true;`
/// early return.
///
/// The head of that routine — the two type checks — is
/// `ShuffleVectorInst::is_valid_operands_with_constant_mask`,
/// which calls this. `lhs_lanes` is upstream's `V1Size`, and `lhs_scalable`
/// stands in for `isa<ScalableVectorType>(MaskTy)`, which the head has already
/// proved equal to `isa<ScalableVectorType>(V1->getType())`.
///
/// `dyn_cast<ConstantDataSequential>`'s arm is folded into the
/// `ConstantVector` one because llvmkit has a single `ConstantData::Aggregate`
/// representation for both and the element predicate is the same in each
/// (`< V1Size * 2`, or `isa<UndefValue>`). `dyn_cast<ConstantInt>(Mask)` — a
/// *scalar* mask — is dead upstream, since the head already required `MaskTy`
/// to be a `VectorType`, so it has no arm here.
pub(crate) fn valid_shufflevector_mask_constant(
    module: &ModuleCore,
    mask: ValueSlot,
    lhs_lanes: u32,
    lhs_scalable: bool,
) -> bool {
    // `if (isa<UndefValue>(Mask) || isa<ConstantAggregateZero>(Mask)) return true;`
    if matches!(
        &module.context().value_data(mask).kind,
        ValueKindData::Constant(
            ConstantData::Undef | ConstantData::Poison | ConstantData::AggregateZero
        )
    ) {
        return true;
    }

    // NOTE: Through vector ConstantInt we have the potential to support more
    // than just zero splat masks but that requires a LangRef change.
    //
    // `if (isa<ScalableVectorType>(MaskTy)) return false;` — reads V1's flag,
    // which the head has already proved equal to `MaskTy`'s.
    if lhs_scalable {
        return false;
    }

    // `unsigned V1Size = cast<FixedVectorType>(V1->getType())->getNumElements();`
    // and the `V1Size * 2` every arm below compares against. `unsigned`
    // arithmetic upstream; widened to `u64` so the product cannot wrap.
    let bound = u64::from(lhs_lanes) * 2;

    match &module.context().value_data(mask).kind {
        ValueKindData::Constant(ConstantData::Aggregate(elements)) => {
            elements.iter().all(|element| {
                if constant_id_is_undef_or_poison(module, *element) {
                    return true;
                }
                matches!(
                    &module.context().value_data(*element).kind,
                    ValueKindData::Constant(ConstantData::Int(_))
                ) && const_index_u64(module, *element).is_some_and(|value| value < bound)
            })
        }
        // The same per-lane test, every lane being the element. The element
        // is no `undef` or `poison` (those masks are the markers above).
        ValueKindData::Constant(ConstantData::Splat { element, .. }) => {
            matches!(
                &module.context().value_data(*element).kind,
                ValueKindData::Constant(ConstantData::Int(_))
            ) && const_index_u64(module, *element).is_some_and(|value| value < bound)
        }
        _ => false,
    }
}

fn constant_id_is_undef_or_poison(module: &ModuleCore, id: ValueSlot) -> bool {
    matches!(
        &module.context().value_data(id).kind,
        ValueKindData::Constant(ConstantData::Undef | ConstantData::Poison)
    )
}

/// Mirrors `Constant::isNullValue` — the crate's one port of it;
/// [`Constant::is_null_value`], the folders and the printer's
/// `zeroinitializer` arm ask through it.
///
/// Upstream's arms: a `ConstantInt` that is zero; a `ConstantFP` for which
/// `isExactlyValue(+0.0)` holds — a bitwise comparison with `+0.0` at the
/// constant's semantics, whose pattern is all zeros at every float kind; and
/// `isa<ConstantAggregateZero>(this) || isa<ConstantPointerNull>(this) ||
/// isa<ConstantTokenNone>(this) || isa<ConstantTargetNone>(this)`. An element
/// list is none of these: `intern_aggregate` stores a list of nulls as the
/// `ConstantAggregateZero` its constructor builds, and the one all-null list
/// that is stored, the `ConstantStruct` an in-place operand change leaves, is
/// not null upstream either.
pub(crate) fn constant_id_is_null_value(module: &ModuleCore, id: ValueSlot) -> bool {
    match &module.context().value_data(id).kind {
        // `ConstantInt::isZero`, over every word of the width.
        ValueKindData::Constant(ConstantData::Int(words)) => words.iter().all(|word| *word == 0),
        ValueKindData::Constant(ConstantData::Float(bits)) => *bits == 0,
        ValueKindData::Constant(
            ConstantData::AggregateZero
            | ConstantData::PointerNull
            | ConstantData::TokenNone
            | ConstantData::TargetExtNone,
        ) => true,
        _ => false,
    }
}

/// `Idx->getSplatValue()` for a vector-typed constant index: the one value
/// every lane holds, a `ConstantAggregateZero`'s element null included.
/// Delegates to [`Constant::splat_value`], the port of
/// `Constant::getSplatValue`, at its `AllowPoison = false` default.
fn vector_splat_value(module: &ModuleCore, vector: ValueSlot) -> Option<ValueSlot> {
    let module_ref = ModuleRef::<DynBrand, ReadOnly>::new(module);
    let vector = constant_handle(vector, module_ref, module.context().value_data(vector).ty);
    Some(vector.splat_value(false)?.slot_trusting_same_module())
}

/// Retire a forward-reference placeholder in favour of the value that turned
/// out to define it. Mirrors upstream's `Sentinel->replaceAllUsesWith(V)`,
/// which likewise accepts any `Value *` — the definition may be an
/// instruction result or an argument, not only a constant.
pub(super) fn replace_placeholder_uses_with<'ctx, B: ModuleBrand + 'ctx>(
    authority: PublicationAuthority<'_, 'ctx>,
    from: Constant<'ctx, B>,
    replacement: Value<'ctx, B>,
) -> IrResult<()> {
    // Admit both operands against the writer before comparing types or moving uses.
    let module = authority.core();
    let from_slot = from.slot_in(module.id())?;
    let replacement_slot = replacement.slot_in(module.id())?;
    if replacement.ty().slot_trusting_same_module() != from.ty().slot_trusting_same_module() {
        return Err(IrError::TypeIdentityMismatch {
            expected: from.ty().rendered(),
            got: replacement.ty().rendered(),
        });
    }
    if contains_reference(module, replacement_slot, from_slot) {
        return Err(ConstantError::RecursiveReplacement.into());
    }
    // Direct instruction users may precede a constant user. Check the
    // whole replacement domain before redirecting even the first edge.
    let uses = module.context().use_list_of(from_slot).borrow();
    if !is_constant_value(module, replacement_slot)
        && uses
            .iter()
            .any(|edge| matches!(edge, ValueUse::Constant(_) | ValueUse::GlobalField { .. }))
    {
        return Err(ConstantError::NonConstantReplacement.into());
    }
    drop(uses);
    let edit = authority.begin_semantic_edit()?;
    replace_value_uses_with(&edit, from_slot, replacement_slot)?;
    edit.retire_forward_constant(from_slot);
    edit.complete();
    Ok(())
}

/// Value::doRAUW rejects a constant containing the sentinel. Local
/// instructions may refer to themselves and terminate this walk, as do
/// globals. Already complete constants cannot contain the pending reference.
fn contains_reference(module: &ModuleCore, replacement: ValueSlot, reference: ValueSlot) -> bool {
    let context = module.context();
    if !context.is_unresolved_constant(replacement) {
        return false;
    }
    let mut pending = vec![replacement];
    let mut visited = std::collections::HashSet::new();
    while let Some(slot) = pending.pop() {
        if slot == reference {
            return true;
        }
        if visited.insert(slot)
            && let ValueKindData::Constant(data) = &context.value_data(slot).kind
        {
            data.for_each_operand(|operand| {
                if context.is_unresolved_constant(operand) {
                    pending.push(operand);
                }
            });
        }
    }
    false
}

/// `isa<Constant>(To)` — the question `Constant::handleOperandChange` asks
/// before re-uniquing a constant around a replaced operand.
///
/// Upstream's hierarchy puts `GlobalValue` under `Constant`, so a function,
/// global variable, alias or ifunc is a legal replacement for a value a
/// constant embeds — which is what makes
/// `@r = global ptr getelementptr (i32, ptr @a, i64 1)` above
/// `@a = alias i32, ptr @g` a forward reference `LLParser` can resolve.
/// llvmkit gives each `GlobalValue` kind its own [`ValueKindData`] variant, so
/// the question spans five variants rather than one. Answering it on
/// `Constant(_)` alone rejected an alias or ifunc replacement, because those
/// two hand back their own value id where `GlobalVariable` and `FunctionValue`
/// mint the interned `GlobalValueRef` wrapper of `docs/divergences.md` D3.
fn is_constant_value(module: &ModuleCore, id: ValueSlot) -> bool {
    matches!(
        module.context().value_data(id).kind,
        ValueKindData::Constant(_)
            | ValueKindData::Function(_)
            | ValueKindData::GlobalVariable(_)
            | ValueKindData::GlobalAlias(_)
            | ValueKindData::GlobalIfunc(_)
    )
}

/// Point every recorded use of `from_id` at `replacement_id`. Mirrors
/// `Value::doRAUW` (`lib/IR/Value.cpp`): a constant user goes through
/// `Constant::handleOperandChange`, every other `Use` is `set` to the
/// replacement, which puts it at the head of the replacement's list.
///
/// Category-agnostic: `replacement_id` may name any value. Uniqued constant
/// users are *re-interned* rather than mutated in place, so a rewritten
/// constant keeps its structural identity — which is why replacing a value a
/// constant embeds requires the replacement to be a constant too. See
/// [`replace_constant_operand`] for how a re-interned constant keeps the place
/// upstream's mutated one keeps.
fn replace_value_uses_with(
    edit: &PendingSemanticEdit<'_>,
    from_id: ValueSlot,
    replacement_id: ValueSlot,
) -> IrResult<()> {
    let module = edit.core();
    // Value::doRAUW re-reads use_begin() after every change. Rebuilding
    // one expression can replace another user of this very same operand.
    // A snapshot would then point at a retired constant and miss its
    // still-pending replacement. Direct uses move in LLVM's head-first order.
    while let Some(edge) = edit.pop_use(from_id) {
        match edge {
            ValueUse::Instruction(user_id) => {
                if let ValueKindData::Instruction(inst) = &module.context().value_data(user_id).kind
                {
                    rewrite_operand_cells(edit, inst, from_id, replacement_id);
                    edit.add_use(replacement_id, edge);
                }
            }
            ValueUse::Constant(user_id) => {
                replace_constant_operand(
                    edit,
                    user_id,
                    from_id,
                    replacement_id,
                    ReplacedOperand::Set,
                )?;
            }
            ValueUse::Metadata(id) => {
                edit.rewrite_metadata_value(id, from_id, replacement_id);
                edit.add_use(replacement_id, edge);
            }
            ValueUse::DebugRecord { inst, record } => {
                rewrite_debug_record_value(edit, inst, record, from_id, replacement_id);
                edit.add_use(replacement_id, edge);
            }
            ValueUse::GlobalField { owner, field } => {
                module.context().rewrite_global_field_cell(
                    edit,
                    owner,
                    field,
                    from_id,
                    replacement_id,
                );
                edit.add_use(replacement_id, edge);
            }
        }
    }
    Ok(())
}

/// How the operand a constant is rewritten for was replaced, which decides
/// where the rewritten constant's edge on the replacement belongs.
#[derive(Clone, Copy)]
enum ReplacedOperand {
    /// `Use::set(To)` on the way through `Value::doRAUW`: the edge moves to
    /// the head of the replacement's list, and the one on `From` goes with
    /// `From`'s list.
    Set,
    /// The operand was itself a constant updated in place, so its users, this
    /// constant among them, kept their places on its list, which
    /// [`move_users_in_place`] has already moved to the replacement.
    InPlace,
}

/// `Constant::handleOperandChange(From, To)` for the constant `user_id`.
///
/// Upstream's `handleOperandChangeImpl` answers one of two ways. A fold, or a
/// constant already uniqued under the new operands, comes back as the
/// replacement, and `handleOperandChange` runs `replaceAllUsesWith` and
/// `destroyConstant`, which drops the old constant's uses of its operands.
/// Otherwise `ConstantUniqueMap::replaceOperandsInPlace` updates the constant
/// where it stands: on each operand's list its `Use` keeps its place, and its
/// users keep theirs.
///
/// llvmkit does not mutate an interned constant, so the in-place case is a
/// freshly interned constant over the same operands with `From` replaced,
/// which takes the old one's place: [`take_constant_place`] puts it where the
/// old one's edges were, and [`move_users_in_place`] hands it the old one's
/// users in their order. Anything else is upstream's other answer.
fn replace_constant_operand(
    edit: &PendingSemanticEdit<'_>,
    user_id: ValueSlot,
    from_id: ValueSlot,
    replacement_id: ValueSlot,
    replaced: ReplacedOperand,
) -> IrResult<()> {
    let module = edit.core();
    // Several edges can point to the same immutable user. Its first
    // rewrite already replaced all occurrences and moved the reverse uses.
    if module.context().retired_constant(user_id) {
        return Ok(());
    }
    let fresh_from = module.context().value_count();
    let Some(rewritten_id) = constant_with_replaced_operand(
        ConstantPublication::during_edit(edit),
        module,
        user_id,
        from_id,
        replacement_id,
    )?
    else {
        return Ok(());
    };
    if rewritten_id == user_id {
        return Ok(());
    }
    edit.retire_forward_constant(user_id);
    let old_operands = constant_operands(module, user_id);
    let new_operands = constant_operands(module, rewritten_id);
    let in_place = rewritten_id.arena_index() >= fresh_from
        && old_operands.len() == new_operands.len()
        && old_operands
            .iter()
            .zip(&new_operands)
            .all(|(old, new)| old == new || (*old == from_id && *new == replacement_id));
    if in_place {
        take_constant_place(
            edit,
            user_id,
            rewritten_id,
            &old_operands,
            from_id,
            replacement_id,
            replaced,
        );
        return move_users_in_place(edit, user_id, rewritten_id);
    }
    // A `ConstantVector` whose lanes the change makes all one value is the
    // splat `ConstantData::Splat` stores as one operand, so the count test
    // above cannot see it. Upstream's `ConstantVector::getImpl` answers such a
    // list `nullptr` (no lane is a `ConstantDataSequential` element), and
    // `replaceOperandsInPlace` updates it where it stands unless an equal
    // vector exists, which a freshly interned splat says does not.
    if let [element] = new_operands.as_slice()
        && rewritten_id.arena_index() >= fresh_from
        && old_operands
            .iter()
            .all(|old| old == element || (*old == from_id && *element == replacement_id))
        && is_constant_vector_splat(module, user_id, rewritten_id)
    {
        // Every old operand was `element`, or was `From` and is now `element`,
        // so every edge the list kept is on `element`'s list (under
        // `ReplacedOperand::Set` the one on `From`'s list goes with it).
        // Upstream's updated `ConstantVector` keeps one `Use` per lane; the
        // splat keeps one (`docs/divergences.md` D39), at the place of the
        // list's first edge.
        take_edge_place(edit, *element, user_id, rewritten_id, OldEdges::DropLater);
        return move_users_in_place(edit, user_id, rewritten_id);
    }
    // `replaceAllUsesWith(Replacement); destroyConstant();`
    replace_value_uses_with(edit, user_id, rewritten_id)?;
    for operand in old_operands {
        // An operand updated in place left its list to its replacement.
        let holder = match replaced {
            ReplacedOperand::InPlace if operand == from_id => replacement_id,
            ReplacedOperand::InPlace | ReplacedOperand::Set => operand,
        };
        edit.remove_use(holder, ValueUse::Constant(user_id));
    }
    Ok(())
}

/// Whether `old_id` is an element list and `new_id` the splat it became, of
/// upstream's `ConstantVector` class: the only class whose `getImpl` answers
/// an all-equal list `nullptr` and so leaves it to `replaceOperandsInPlace`.
fn is_constant_vector_splat(module: &ModuleCore, old_id: ValueSlot, new_id: ValueSlot) -> bool {
    let context = module.context();
    if !matches!(
        context.value_data(old_id).kind,
        ValueKindData::Constant(ConstantData::Aggregate(_))
    ) {
        return false;
    }
    let module_ref = ModuleRef::<DynBrand, ReadOnly>::new(module);
    let splat = Constant::from_parts(Value::from_parts(
        new_id,
        module_ref,
        context.value_data(new_id).ty,
    ));
    matches!(
        splat.kind(),
        crate::constant::ConstantKind::Aggregate(crate::constant::ConstantAggregateKind::Vector)
    )
}

/// A constant's operands, in `User::operands` order.
fn constant_operands(module: &ModuleCore, constant: ValueSlot) -> Vec<ValueSlot> {
    let mut operands = Vec::new();
    if let ValueKindData::Constant(data) = &module.context().value_data(constant).kind {
        data.for_each_operand(|operand| operands.push(operand));
    }
    operands
}

/// Put `new_id`, interned a moment ago, where `old_id`'s edges were on its
/// operands' lists, and drop the edges interning added at their heads — the
/// place a `Use` updated by `replaceOperandsInPlace` keeps. An operand that
/// was `From` under [`ReplacedOperand::Set`] is the exception: `setOperand`
/// is a `Use::set`, so the new edge stays at the head of the replacement's
/// list.
fn take_constant_place(
    edit: &PendingSemanticEdit<'_>,
    old_id: ValueSlot,
    new_id: ValueSlot,
    old_operands: &[ValueSlot],
    from_id: ValueSlot,
    replacement_id: ValueSlot,
    replaced: ReplacedOperand,
) {
    for operand in old_operands.iter().copied() {
        let holder = match replaced {
            ReplacedOperand::Set if operand == from_id => continue,
            // `From`'s list, this constant's edge on it included, is now its
            // replacement's.
            ReplacedOperand::InPlace if operand == from_id => replacement_id,
            ReplacedOperand::Set | ReplacedOperand::InPlace => operand,
        };
        take_edge_place(edit, holder, old_id, new_id, OldEdges::KeepLater);
    }
}

/// Whether [`take_edge_place`] keeps `old_id`'s edges after the first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OldEdges {
    KeepLater,
    DropLater,
}

/// On `holder`'s list, drop the edge interning `new_id` added at the head and
/// put `new_id`'s edge in the place of `old_id`'s first one: the place an
/// operand's `Use` keeps through `replaceOperandsInPlace`. Under
/// [`OldEdges::DropLater`], `old_id`'s later edges on the list go too.
fn take_edge_place(
    edit: &PendingSemanticEdit<'_>,
    holder: ValueSlot,
    old_id: ValueSlot,
    new_id: ValueSlot,
    later: OldEdges,
) {
    let new_edge = ValueUse::Constant(new_id);
    let old_edge = ValueUse::Constant(old_id);
    edit.remove_use(holder, new_edge);
    if edit.replace_first_use(holder, old_edge, new_edge) && later == OldEdges::DropLater {
        edit.remove_all_uses(holder, old_edge);
    }
}

/// Hand `old_id`'s users to `new_id` in their order, rewriting each to name
/// `new_id`. The users of a constant upstream updated in place still hold the
/// same object, so their `Use`s never move; a constant user is itself
/// re-interned, under [`ReplacedOperand::InPlace`].
fn move_users_in_place(
    edit: &PendingSemanticEdit<'_>,
    old_id: ValueSlot,
    new_id: ValueSlot,
) -> IrResult<()> {
    let module = edit.core();
    let context = module.context();
    let mut moved = edit.transfer_constant_users(old_id, new_id);
    // Transfer preserves the observable use order. Only the private walk
    // needs dependency order. A constant is interned after its operands,
    // so visiting outer users first prevents an inner rewrite from retiring
    // an unvisited outer user. Instructions and globals stop the walk.
    let order = |edge: &ValueUse| match edge {
        ValueUse::Constant(user) => core::cmp::Reverse(user.arena_index()),
        _ => core::cmp::Reverse(0),
    };
    if !moved.is_sorted_by_key(order) {
        moved.sort_unstable_by_key(order);
    }
    for edge in moved {
        match edge {
            ValueUse::Instruction(user_id) => {
                if let ValueKindData::Instruction(inst) = &context.value_data(user_id).kind {
                    rewrite_operand_cells(edit, inst, old_id, new_id);
                }
            }
            ValueUse::Constant(user_id) => {
                replace_constant_operand(edit, user_id, old_id, new_id, ReplacedOperand::InPlace)?;
            }
            ValueUse::Metadata(id) => edit.rewrite_metadata_value(id, old_id, new_id),
            ValueUse::DebugRecord { inst, record } => {
                rewrite_debug_record_value(edit, inst, record, old_id, new_id);
            }
            ValueUse::GlobalField { owner, field } => {
                context.rewrite_global_field_cell(edit, owner, field, old_id, new_id);
            }
        }
    }
    Ok(())
}

fn constant_with_replaced_operand(
    publication: ConstantPublication<'_>,
    module: &ModuleCore,
    user_id: ValueSlot,
    from_id: ValueSlot,
    replacement_id: ValueSlot,
) -> IrResult<Option<ValueSlot>> {
    let user_data = module.context().value_data(user_id);
    let ty = user_data.ty;
    let ValueKindData::Constant(data) = &user_data.kind else {
        return Ok(None);
    };
    match data {
        ConstantData::Aggregate(elements) => {
            if !elements.contains(&from_id) {
                return Ok(None);
            }
            Ok(Some(aggregate_with_replaced_operand(
                publication,
                module,
                ty,
                elements,
                from_id,
                replacement_id,
            )))
        }
        // A fixed splat: `ConstantVector::handleOperandChangeImpl` replaces
        // every lane equal to `From`, which for a splat is every lane, and
        // asks `getImpl` of the result: the splat of `To`, through `getSplat`'s
        // canonicalisation. A newly interned splat is the in-place update, as
        // an aggregate's is.
        ConstantData::Splat {
            element,
            insert: None,
        } => {
            if *element != from_id {
                return Ok(None);
            }
            let module_ref = ModuleRef::<DynBrand, ReadOnly>::new(module);
            Ok(Some(intern_canonical_aggregate(
                publication,
                module,
                ty,
                splat_canonical(module_ref, replacement_id),
            )))
        }
        // A scalable splat is upstream's `shufflevector (insert, poison,
        // zeroinitializer)`, whose one changing operand is its
        // `insertelement`: `ConstantExpr::handleOperandChangeImpl` rebuilds
        // the expression on the new operand, through `getWithOperands`'s fold,
        // and the expression's own arm below does the same.
        ConstantData::Splat {
            insert: Some(insert),
            ..
        } => {
            if *insert != from_id {
                return Ok(None);
            }
            let Some(expr) = module.context().get_splat_shuffle(ty, replacement_id) else {
                return Ok(None);
            };
            reinterned_expression(publication, module, expr).map(Some)
        }
        ConstantData::Expr(expr) => {
            if !expr.operands.contains(&from_id) {
                return Ok(None);
            }
            let mut expr = expr.clone();
            for operand in expr.operands.iter_mut() {
                if *operand == from_id {
                    *operand = replacement_id;
                }
            }
            reinterned_expression(publication, module, expr).map(Some)
        }
        ConstantData::PtrAuth {
            pointer,
            key,
            discriminator,
            addr_discriminator,
            deactivation_symbol,
        } => {
            let mut pointer = *pointer;
            let mut key = *key;
            let mut discriminator = *discriminator;
            let mut addr_discriminator = *addr_discriminator;
            let mut deactivation_symbol = *deactivation_symbol;
            let mut changed = false;
            for operand in [
                &mut pointer,
                &mut key,
                &mut discriminator,
                &mut addr_discriminator,
                &mut deactivation_symbol,
            ] {
                if *operand == from_id {
                    *operand = replacement_id;
                    changed = true;
                }
            }
            if !changed {
                return Ok(None);
            }
            let module_ref = ModuleRef::<DynBrand, ReadOnly>::new(module);
            let rebuilt = module_ref.ptr_auth_admitted(
                publication,
                pointer,
                key,
                discriminator,
                addr_discriminator,
                deactivation_symbol,
            )?;
            Ok(Some(rebuilt.slot_trusting_same_module()))
        }
        ConstantData::Int(_)
        | ConstantData::Float(_)
        | ConstantData::GlobalValueRef { .. }
        | ConstantData::PointerNull
        | ConstantData::ForwardRefPlaceholder
        | ConstantData::AggregateZero
        | ConstantData::GepOffset { .. }
        | ConstantData::SymbolDelta { .. }
        | ConstantData::SymbolDeltaPlus { .. }
        | ConstantData::BlockAddress { .. }
        | ConstantData::DsoLocalEquivalent { .. }
        | ConstantData::NoCfi { .. }
        | ConstantData::TokenNone
        | ConstantData::TargetExtNone
        | ConstantData::Undef
        | ConstantData::Poison => Ok(None),
    }
}

/// The `handleOperandChangeImpl` of `ConstantArray`, `ConstantStruct` and
/// `ConstantVector`, for an element list of type `ty` that holds `from_id`:
/// the constant the new operand list is, before
/// [`replace_constant_operand`] decides whether it replaces the old one or
/// takes its place (`replaceOperandsInPlace`).
///
/// The array and struct routines first ask whether every new operand is the
/// replacement (`AllSame`), and answer a null one with
/// `ConstantAggregateZero::get(getType())` and an `undef` one — a `poison`
/// too, since `isa<UndefValue>` holds for it — with `UndefValue::get(getType())`.
/// The array and vector routines then ask `getImpl`; the struct routine does
/// not, so a struct of nulls that are not all the replacement is updated in
/// place and stays a `ConstantStruct`.
fn aggregate_with_replaced_operand(
    publication: ConstantPublication<'_>,
    module: &ModuleCore,
    ty: TypeSlot,
    elements: &[ValueSlot],
    from_id: ValueSlot,
    replacement_id: ValueSlot,
) -> ValueSlot {
    let context = module.context();
    // Fill values with the modified operands of the constant array. Also,
    // compute whether this turns into an all-zeros array.
    let values = elements
        .iter()
        .map(|id| if *id == from_id { replacement_id } else { *id })
        .collect::<Box<[_]>>();
    let type_data = context.type_data(ty);
    if matches!(type_data, TypeData::Array { .. } | TypeData::Struct(_)) {
        // Keep track of whether all the values in the array are "ToC".
        let all_same = values.iter().all(|value| *value == replacement_id);
        // `if (AllSame && ToC->isNullValue()) return
        // ConstantAggregateZero::get(getType());`
        if all_same && constant_id_is_null_value(module, replacement_id) {
            return context.intern_constant_aggregate_zero(ty);
        }
        // `if (AllSame && isa<UndefValue>(ToC)) return
        // UndefValue::get(getType());`
        if all_same && constant_id_is_undef_or_poison(module, replacement_id) {
            return context.intern_constant_undef(ty);
        }
    }
    if matches!(type_data, TypeData::Struct(_)) {
        // Update to the new value.
        return publication.intern_constant_aggregate(ty, values);
    }
    // Check for any other type of constant-folding: `if (Constant *C =
    // getImpl(getType(), Values)) return C;` — `ConstantVector`'s asks
    // `getImpl(Values)`. Then update to the new value.
    intern_element_list(publication, module, ty, values)
}

/// Walk a `getelementptr` index list against the source element type,
/// mirroring `GetElementPtrInst::getIndexedType`: the first index steps the
/// pointer, each subsequent index indexes into the current aggregate.
/// Returns the innermost indexed type, or `None` if any index is invalid —
/// which is upstream's null return, and the parser's
/// `invalid getelementptr indices`.
pub(crate) fn gep_indexed_type(
    module: &ModuleCore,
    source_ty: TypeSlot,
    indices: impl IntoIterator<Item = ValueSlot>,
) -> Option<TypeSlot> {
    let mut current = source_ty;
    for index in indices.into_iter().skip(1) {
        current = type_at_gep_index(module, current, index)?.indexed_type;
    }
    Some(current)
}

/// One position of a walk over a `getelementptr`'s indices. Mirrors
/// `generic_gep_type_iterator` (`GetElementPtrTypeIterator.h`), whose `CurTy`
/// holds one of the three things [`GepStepKind`] names.
///
/// The first index strides whole source types whatever the source is, so a
/// walk that matches on the kind of the type it stands on gets the first index
/// wrong: that is what this type is for.
#[derive(Branded)]
#[branded(Clone, Copy)]
pub(crate) struct GepTypeCursor<'ctx, B: ModuleBrand, C: Capability> {
    kind: GepStepKind,
    ty: Type<'ctx, B, C>,
}

/// What `CurTy` holds, and what [`GepTypeCursor`]'s `ty` is for each.
#[derive(Clone, Copy)]
enum GepStepKind {
    /// A plain `Type *`, which is the type indexed: the source type under the
    /// first index, or an array's element.
    Sequential,
    /// A `VectorType *`; `ty` is its element.
    Vector,
    /// A `StructType *`; `ty` is the struct.
    Struct,
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> GepTypeCursor<'ctx, B, C> {
    /// `gep_type_begin`.
    pub(crate) fn begin(source_ty: Type<'ctx, B, C>) -> Self {
        Self {
            kind: GepStepKind::Sequential,
            ty: source_ty,
        }
    }

    /// `getIndexedType`. A struct's is the field `index` names, and `None` when
    /// it names none.
    pub(crate) fn indexed_type(self, index: ValueSlot) -> Option<Type<'ctx, B, C>> {
        match self.kind {
            GepStepKind::Sequential | GepStepKind::Vector => Some(self.ty),
            GepStepKind::Struct => {
                let module = self.ty.module;
                let step =
                    type_at_gep_index(module.module(), self.ty.slot_trusting_same_module(), index)?;
                Some(Type::new(step.indexed_type, module))
            }
        }
    }

    /// `operator++`, from what [`Self::indexed_type`] answered. `None` is
    /// upstream's null `CurTy`: a type no further index can step into.
    pub(crate) fn after(indexed_ty: Type<'ctx, B, C>) -> Option<Self> {
        let module = indexed_ty.module;
        match indexed_ty.data() {
            TypeData::Array { elem, .. } => Some(Self {
                kind: GepStepKind::Sequential,
                ty: Type::new(*elem, module),
            }),
            TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => {
                Some(Self {
                    kind: GepStepKind::Vector,
                    ty: Type::new(*elem, module),
                })
            }
            TypeData::Struct(_) => Some(Self {
                kind: GepStepKind::Struct,
                ty: indexed_ty,
            }),
            _ => None,
        }
    }

    /// `getStructTypeOrNull`.
    pub(crate) fn struct_type(self) -> Option<Type<'ctx, B, C>> {
        matches!(self.kind, GepStepKind::Struct).then_some(self.ty)
    }

    /// The field a struct's `index` names, or `None` when this is no struct's
    /// step or `index` names no field.
    pub(crate) fn struct_field(self, index: ValueSlot) -> Option<usize> {
        let struct_ty = self.struct_type()?;
        type_at_gep_index(
            struct_ty.module.module(),
            struct_ty.slot_trusting_same_module(),
            index,
        )?
        .field
    }

    /// `getSequentialElementStride` of a sized element: `None` when the step
    /// is no sequential step (upstream's `assert(isSequential())`) or its
    /// element is unsized, otherwise the element's stride, which a sized type
    /// always has. Its `assert` that a vector's element is byte-addressable
    /// is not a release build's behaviour and is not ported.
    ///
    /// Upstream's own stride asks `getTypeAllocSize`, which answers some
    /// unsized types too (a struct with a layout that holds a scalable
    /// vector); its two callers here never ask that of one.
    /// `computeKnownBits` asks `if (!IndexedTy->isSized()) { ...; break; }`
    /// first, and this `None` is that guard; `accumulateConstantOffset`
    /// refuses a scalable indexed type first, and every unsized type with an
    /// alloc size holds a scalable vector.
    pub(crate) fn sequential_element_stride(self, data_layout: &DataLayout) -> Option<ByteSize> {
        match self.kind {
            GepStepKind::Struct => None,
            GepStepKind::Vector => crate::derived_types::erase_sized(self.ty)
                .map(|element| data_layout.type_store_size(element)),
            GepStepKind::Sequential => crate::derived_types::erase_sized(self.ty)
                .map(|element| data_layout.type_alloc_size(element)),
        }
    }
}

/// One checked aggregate step and the index used by constant expressions'
/// canonical representation. The same check supplies verifier observations,
/// runtime path projection and constant-expression canonicalization.
struct GepIndexStep {
    indexed_type: TypeSlot,
    canonical_index: ValueSlot,
    field: Option<usize>,
}

/// Mirrors `GetElementPtrInst::getTypeAtIndex(Type *, Value *)`.
fn type_at_gep_index(
    module: &ModuleCore,
    current: TypeSlot,
    index: ValueSlot,
) -> Option<GepIndexStep> {
    let index_ty = module.context().value_data(index).ty;
    match module.context().type_data(current) {
        TypeData::Struct(data) => {
            // StructType::indexValid accepts scalar i32 or a fixed vector
            // splat of i32. Check the original vector's shape before taking
            // its splat element, which is the canonical stored index.
            let (scalar_ty, is_vector) = match module.context().type_data(index_ty) {
                TypeData::ScalableVector { .. } => return None,
                TypeData::FixedVector { elem, .. } => (*elem, true),
                _ => (index_ty, false),
            };
            if !matches!(
                module.context().type_data(scalar_ty),
                TypeData::Integer { bits: 32 }
            ) {
                return None;
            }
            let canonical_index = if is_vector {
                vector_splat_value(module, index)?
            } else {
                index
            };
            let field = usize::try_from(const_index_u64(module, canonical_index)?).ok()?;
            let body = data.body.borrow();
            let indexed_type = *body.as_ref()?.elements.get(field)?;
            Some(GepIndexStep {
                indexed_type,
                canonical_index,
                field: Some(field),
            })
        }
        TypeData::Array { elem, .. }
        | TypeData::FixedVector { elem, .. }
        | TypeData::ScalableVector { elem, .. }
            if is_int_or_int_vector(module, index_ty) =>
        {
            Some(GepIndexStep {
                indexed_type: *elem,
                canonical_index: index,
                field: None,
            })
        }
        _ => None,
    }
}

fn validate_constant_expr_flags(data: &ConstantExprData) -> IrResult<()> {
    match (&data.opcode, &data.flags) {
        (
            ConstantExprOpcode::Add | ConstantExprOpcode::Sub,
            ConstantExprFlags::None | ConstantExprFlags::Overflowing(_),
        )
        | (ConstantExprOpcode::Xor, ConstantExprFlags::None)
        | (
            ConstantExprOpcode::GetElementPtr,
            ConstantExprFlags::None | ConstantExprFlags::Gep(_),
        )
        | (
            ConstantExprOpcode::Trunc
            | ConstantExprOpcode::PtrToAddr
            | ConstantExprOpcode::PtrToInt
            | ConstantExprOpcode::IntToPtr
            | ConstantExprOpcode::BitCast
            | ConstantExprOpcode::AddrSpaceCast
            | ConstantExprOpcode::ExtractElement
            | ConstantExprOpcode::InsertElement
            | ConstantExprOpcode::ShuffleVector,
            ConstantExprFlags::None,
        ) => {}
        _ => {
            return Err(ConstantExprError::FlagsForOpcode.into());
        }
    }

    if let ConstantExprFlags::Gep(flags) = &data.flags
        && let Some(in_range) = flags.in_range()
        && !in_range.is_non_empty()
    {
        return Err(ConstantExprError::EmptyInRange.into());
    }

    Ok(())
}

fn constant_expr_operand_types<'ctx>(
    module: &'ctx ModuleCore,
    data: &ConstantExprData,
) -> Vec<Type<'ctx, DynBrand, ReadOnly>> {
    data.operands
        .iter()
        .map(|id| Type::new(module.context().value_data(*id).ty, module))
        .collect()
}

pub(super) fn validate_constant_expr_data(
    module: &ModuleCore,
    data: &ConstantExprData,
) -> IrResult<()> {
    let result_ty = Type::new(data.result_ty, module);
    let operand_tys = constant_expr_operand_types(module, data);
    validate_constant_expr_flags(data)?;
    match data.opcode.shape() {
        ConstantExprShape::Cast(cast) => {
            // Each cast asks `CastInst::castIsValid`, as each
            // `ConstantExpr::get*` cast constructor asserts it.
            let [src_ty] = operand_tys.as_slice() else {
                return Err(ConstantExprError::OperandCount {
                    opcode: data.opcode,
                }
                .into());
            };
            if !cast_is_valid(cast, *src_ty, result_ty) {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: data.opcode,
                }
                .into());
            }
        }
        ConstantExprShape::GetElementPtr => {
            let source = validate_gep_constant_expr(module, data, result_ty, &operand_tys, None)?;
            validate_gep_indices(module, source, &data.operands[1..])?;
        }
        ConstantExprShape::ExtractElement => {
            let [vector_ty, index_ty] = operand_tys.as_slice() else {
                return Err(ConstantExprError::OperandCount {
                    opcode: ConstantExprOpcode::ExtractElement,
                }
                .into());
            };
            let Some((elem, _, _)) = module
                .context()
                .type_data(vector_ty.slot_trusting_same_module())
                .as_vector()
            else {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::ExtractElement,
                }
                .into());
            };
            if !index_ty.is_integer() || Type::new(elem, module) != result_ty {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::ExtractElement,
                }
                .into());
            }
        }
        ConstantExprShape::InsertElement => {
            let [vector_ty, value_ty, index_ty] = operand_tys.as_slice() else {
                return Err(ConstantExprError::OperandCount {
                    opcode: ConstantExprOpcode::InsertElement,
                }
                .into());
            };
            let Some((elem, _, _)) = module
                .context()
                .type_data(vector_ty.slot_trusting_same_module())
                .as_vector()
            else {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::InsertElement,
                }
                .into());
            };
            if !index_ty.is_integer()
                || *vector_ty != result_ty
                || Type::new(elem, module) != *value_ty
            {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::InsertElement,
                }
                .into());
            }
        }
        ConstantExprShape::ShuffleVector => {
            let [lhs_ty, rhs_ty, mask_ty] = operand_tys.as_slice() else {
                return Err(ConstantExprError::OperandCount {
                    opcode: ConstantExprOpcode::ShuffleVector,
                }
                .into());
            };
            let Some((lhs_elem, lhs_lanes, lhs_scalable)) = module
                .context()
                .type_data(lhs_ty.slot_trusting_same_module())
                .as_vector()
            else {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::ShuffleVector,
                }
                .into());
            };
            let Some((rhs_elem, rhs_lanes, rhs_scalable)) = module
                .context()
                .type_data(rhs_ty.slot_trusting_same_module())
                .as_vector()
            else {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::ShuffleVector,
                }
                .into());
            };
            let Some((mask_elem, mask_lanes, mask_scalable)) = module
                .context()
                .type_data(mask_ty.slot_trusting_same_module())
                .as_vector()
            else {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::ShuffleVector,
                }
                .into());
            };
            let Some((result_elem, result_lanes, result_scalable)) = module
                .context()
                .type_data(result_ty.slot_trusting_same_module())
                .as_vector()
            else {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::ShuffleVector,
                }
                .into());
            };
            let mask_id = data.operands[2];
            if !data.mask.is_empty()
                || lhs_elem != rhs_elem
                || lhs_lanes != rhs_lanes
                || lhs_scalable != rhs_scalable
                || mask_elem
                    != module
                        .i32_type::<DynBrand>()
                        .as_type()
                        .slot_trusting_same_module()
                || mask_scalable != lhs_scalable
                || !valid_shufflevector_mask_constant(
                    module,
                    mask_id,
                    lhs_lanes.get(),
                    lhs_scalable,
                )
                || result_elem != lhs_elem
                || result_lanes != mask_lanes
                || result_scalable != mask_scalable
            {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: ConstantExprOpcode::ShuffleVector,
                }
                .into());
            }
        }
        ConstantExprShape::Binary(_) => {
            let [lhs_ty, rhs_ty] = operand_tys.as_slice() else {
                return Err(ConstantExprError::OperandCount {
                    opcode: data.opcode,
                }
                .into());
            };
            if lhs_ty != rhs_ty
                || *lhs_ty != result_ty
                || !is_int_or_int_vector(module, lhs_ty.slot_trusting_same_module())
            {
                return Err(ConstantExprError::InvalidOperands {
                    opcode: data.opcode,
                }
                .into());
            }
        }
    }
    Ok(())
}

pub(super) fn verify_constant_expr_data(
    module: &ModuleCore,
    data: &ConstantExprData,
) -> IrResult<()> {
    validate_constant_expr_data(module, data)?;
    if matches!(data.opcode, ConstantExprOpcode::PtrToAddr) {
        let result_ty = Type::<DynBrand, ReadOnly>::new(data.result_ty, module);
        let [src] = data.operands.as_ref() else {
            unreachable!(
                "`validate_constant_expr_data` admitted this `ptrtoaddr` with exactly one \
                 operand (invariant)"
            );
        };
        let src_ty = Type::<DynBrand, ReadOnly>::new(module.context().value_data(*src).ty, module);
        let addr_bits = pointer_address_space(
            module,
            scalar_type_slot(module, src_ty.slot_trusting_same_module()),
        )
        .map(|as_id| module.data_layout().index_size_in_bits(as_id));
        if addr_bits != scalar_int_bits(module, result_ty.slot_trusting_same_module()) {
            return Err(ConstantExprError::PtrToAddrResultWidth.into());
        }
    }
    Ok(())
}

fn validate_gep_constant_expr(
    module: &ModuleCore,
    data: &ConstantExprData,
    result_ty: Type<'_, DynBrand, ReadOnly>,
    operand_tys: &[Type<'_, DynBrand, ReadOnly>],
    splat_count: Option<ElementCount>,
) -> IrResult<TypeSlot> {
    let Some(source_ty) = data
        .source_ty
        .map(|id| Type::<DynBrand, ReadOnly>::new(id, module))
    else {
        return Err(GepConstantError::MissingSourceType.into());
    };
    let Some((base_ty, index_tys)) = operand_tys.split_first() else {
        return Err(ConstantExprError::OperandCount {
            opcode: ConstantExprOpcode::GetElementPtr,
        }
        .into());
    };
    // `ConstantExpr::isSupportedGetElementPtr` — the source element type may
    // not be or contain a scalable vector.
    if source_ty.is_scalable() {
        return Err(GepConstantError::ScalableSourceElement.into());
    }
    if !is_ptr_or_ptr_vector(module, base_ty.slot_trusting_same_module())
        || !is_ptr_or_ptr_vector(module, result_ty.slot_trusting_same_module())
        || (!index_tys.is_empty() && !source_ty.is_sized())
        || index_tys
            .iter()
            .any(|ty| !is_int_or_int_vector(module, ty.slot_trusting_same_module()))
    {
        return Err(GepConstantError::OperandTypes.into());
    }
    let Some(base_addr_space) = pointer_address_space(
        module,
        scalar_type_slot(module, base_ty.slot_trusting_same_module()),
    ) else {
        unreachable!(
            "the base was checked `is_ptr_or_ptr_vector` above, so its scalar is a pointer \
             (invariant)"
        );
    };
    if pointer_address_space(
        module,
        scalar_type_slot(module, result_ty.slot_trusting_same_module()),
    ) != Some(base_addr_space)
    {
        return Err(GepConstantError::AddressSpaceMismatch.into());
    }
    if let ConstantExprFlags::Gep(flags) = &data.flags
        && let Some(in_range) = flags.in_range()
    {
        let index_bit_width = module.data_layout().index_size_in_bits(base_addr_space);
        if in_range.bit_width() != index_bit_width {
            return Err(GepConstantError::InRangeBitWidth.into());
        }
    }
    let element_count = |ty: TypeSlot| module.context().type_data(ty).element_count();
    // A pending splat preserves the scalar integer domain. Its one extra
    // fact for type checking is the lane count shared by all pending splats.
    let gep_width = gep_lane_count(
        element_count(base_ty.slot_trusting_same_module()),
        index_tys
            .iter()
            .map(|index_ty| element_count(index_ty.slot_trusting_same_module()))
            .chain([splat_count]),
    )?;
    if element_count(result_ty.slot_trusting_same_module()) != gep_width {
        return Err(GepConstantError::VectorWidthMismatch.into());
    }
    Ok(source_ty.slot_trusting_same_module())
}

/// The lane count the vector operands of a `getelementptr` agree on — the
/// base's, else the first vector index's — or `None` when every operand is a
/// scalar. Refused when two vector operands' lane counts differ, the
/// disagreement `ConstantExpr::getGetElementPtr`'s caller asserts against
/// (`"getelementptr index type missmatch"`, `Constants.cpp`).
///
/// The constant-expression validator and the constant folder's result type
/// both ask this, so the two cannot disagree on a GEP's shape.
pub(crate) fn gep_lane_count(
    base: Option<ElementCount>,
    indices: impl IntoIterator<Item = Option<ElementCount>>,
) -> Result<Option<ElementCount>, GepConstantError> {
    let mut lanes = base;
    for index in indices.into_iter().flatten() {
        match lanes {
            Some(current) if current != index => {
                return Err(GepConstantError::VectorWidthMismatch);
            }
            Some(_) => {}
            None => lanes = Some(index),
        }
    }
    Ok(lanes)
}

fn scalar_int_bits(module: &ModuleCore, id: TypeSlot) -> Option<u32> {
    match module.context().type_data(scalar_type_slot(module, id)) {
        TypeData::Integer { bits } => Some(*bits),
        _ => None,
    }
}

fn pointer_address_space(module: &ModuleCore, id: TypeSlot) -> Option<crate::AddressSpace> {
    match module.context().type_data(id) {
        TypeData::Pointer { addr_space } => Some(*addr_space),
        _ => None,
    }
}

fn validate_gep_indices(
    module: &ModuleCore,
    source_ty: TypeSlot,
    indices: &[ValueSlot],
) -> IrResult<()> {
    let mut current = source_ty;
    for &index in indices.iter().skip(1) {
        let step =
            type_at_gep_index(module, current, index).ok_or(GepConstantError::InvalidIndices)?;
        // A stored expression has already scalarized its struct fields.
        if step.canonical_index != index {
            return Err(GepConstantError::InvalidIndices.into());
        }
        current = step.indexed_type;
    }
    Ok(())
}

fn const_index_u64(module: &ModuleCore, id: ValueSlot) -> Option<u64> {
    match &module.context().value_data(id).kind {
        ValueKindData::Constant(ConstantData::Int(words)) if words.len() <= 1 => {
            Some(words.first().copied().unwrap_or(0))
        }
        _ => None,
    }
}

/// `true` when `id` is a constant integer equal to 1. Mirrors the check in
/// `AllocaInst::isArrayAllocation` (a size operand of constant 1 is NOT an
/// array allocation) and the matching AsmWriter size-print suppression.
pub(crate) fn is_constant_int_one(module: &ModuleCore, id: ValueSlot) -> bool {
    matches!(
        &module.context().value_data(id).kind,
        ValueKindData::Constant(ConstantData::Int(words)) if words.len() == 1 && words[0] == 1
    )
}

// Internal helpers
// --------------------------------------------------------------------------

fn normalise_words(words: &[u64]) -> Box<[u64]> {
    let mut end = words.len();
    while end > 0 && words[end - 1] == 0 {
        end -= 1;
    }
    words[..end].to_vec().into_boxed_slice()
}

fn bits_used_in_words(words: &[u64]) -> u32 {
    let normalised = normalise_words(words);
    if normalised.is_empty() {
        return 0;
    }
    let top = normalised[normalised.len() - 1];
    let top_bits = 64 - top.leading_zeros();
    let limb_idx = u32::try_from(normalised.len() - 1)
        .unwrap_or_else(|_| unreachable!("limb count fits in u32 for any realistic constant"));
    limb_idx
        .checked_mul(64)
        .and_then(|p| p.checked_add(top_bits))
        .unwrap_or(u32::MAX)
}

// The interning helpers mint at the capability of the type they are given:
// a constant read through a `ReadOnly` type is `ReadOnly` too.

fn intern_int_constant<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, Cap: Capability>(
    ty: IntType<'ctx, W, B, Cap>,
    words: Box<[u64]>,
) -> ConstantIntValue<'ctx, W, B, Cap> {
    let module = ty.module;
    // Internal: the constant is interned in `ty`'s own module.
    let ty_id = ty.slot_trusting_same_module();
    let id = module.module().context().intern_constant_int(ty_id, words);
    ConstantIntValue::from_parts_typed(constant_handle(id, module, ty_id))
}

fn u128_to_words_for_float(bits: u128) -> [u64; 2] {
    let lo = u64::try_from(bits & 0xffff_ffff_ffff_ffff)
        .unwrap_or_else(|_| unreachable!("low 64 bits fit in u64"));
    let hi = u64::try_from(bits >> 64).unwrap_or_else(|_| unreachable!("high 64 bits fit in u64"));
    [lo, hi]
}

fn intern_float_constant<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, Cap: Capability>(
    ty: FloatType<'ctx, K, B, Cap>,
    bits: u128,
) -> ConstantFloatValue<'ctx, K, B, Cap> {
    let module = ty.module;
    // Internal: the constant is interned in `ty`'s own module.
    let ty_id = ty.slot_trusting_same_module();
    let id = module.module().context().intern_constant_float(ty_id, bits);
    ConstantFloatValue::from_parts_typed(constant_handle(id, module, ty_id))
}

fn intern_pointer_null<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, Cap: Capability>(
    ty: PointerType<'ctx, A, B, Cap>,
) -> ConstantPointerNull<'ctx, A, B, Cap> {
    let module = ty.module;
    let slot = ty.slot_trusting_same_module();
    let id = module.module().context().intern_constant_null(slot);
    ConstantPointerNull::from_parts(constant_handle(id, module, slot))
}

fn intern_undef<'ctx, B: ModuleBrand + 'ctx, Cap: Capability>(
    ty: Type<'ctx, B, Cap>,
) -> UndefValue<'ctx, B, Cap> {
    let module = ty.module;
    let slot = ty.slot_trusting_same_module();
    let id = module.module().context().intern_constant_undef(slot);
    UndefValue::from_parts(constant_handle(id, module, slot))
}

fn intern_poison<'ctx, B: ModuleBrand + 'ctx, Cap: Capability>(
    ty: Type<'ctx, B, Cap>,
) -> PoisonValue<'ctx, B, Cap> {
    let module = ty.module;
    let slot = ty.slot_trusting_same_module();
    let id = module.module().context().intern_constant_poison(slot);
    PoisonValue::from_parts(constant_handle(id, module, slot))
}

/// The door every element list a constructor builds passes through:
/// `ConstantArray::get`, `ConstantStruct::get` and `ConstantVector::get`
/// (`const_array`, `const_struct`, `const_vector`).
pub(super) fn intern_aggregate<'ctx, B: ModuleBrand + 'ctx, Cap: Capability>(
    publication: ConstantPublication<'_>,
    ty: Type<'ctx, B, Cap>,
    ids: Box<[ValueSlot]>,
) -> ConstantAggregate<'ctx, B, Cap> {
    let module = ty.module;
    let slot = ty.slot_trusting_same_module();
    let id = intern_element_list(publication, module.module(), slot, ids);
    ConstantAggregate::from_parts(constant_handle(id, module, slot))
}

/// The element list `elements` of type `ty`, as upstream's constructor for
/// `ty` answers it: the uniqued zero, `undef` or `poison` its canonicalisation
/// names ([`canonical_aggregate`]), and otherwise the list, uniqued — the
/// `getOrCreate` that follows `getImpl`.
pub(crate) fn intern_element_list(
    publication: ConstantPublication<'_>,
    module: &ModuleCore,
    ty: TypeSlot,
    elements: Box<[ValueSlot]>,
) -> ValueSlot {
    let context = module.context();
    let module_ref = ModuleRef::<DynBrand, ReadOnly>::new(module);
    match canonical_aggregate(module_ref, context.type_data(ty), &elements) {
        Some(canonical) => intern_canonical_aggregate(publication, module, ty, canonical),
        None => publication.intern_constant_aggregate(ty, elements),
    }
}

/// The uniqued constant `canonical` names, at type `ty`.
pub(crate) fn intern_canonical_aggregate(
    publication: ConstantPublication<'_>,
    module: &ModuleCore,
    ty: TypeSlot,
    canonical: CanonicalAggregate,
) -> ValueSlot {
    let context = module.context();
    match canonical {
        CanonicalAggregate::Zero => context.intern_constant_aggregate_zero(ty),
        CanonicalAggregate::Undefined(Undefined::Undef) => context.intern_constant_undef(ty),
        CanonicalAggregate::Undefined(Undefined::Poison) => context.intern_constant_poison(ty),
        CanonicalAggregate::Splat(element) => publication.intern_constant_splat(ty, element),
    }
}

/// `GV->getType()`: a global value as a pointer, in its address space. Every
/// other global's own type is that pointer; a function's is its signature, so
/// the pointer is built here.
pub(crate) fn global_value_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    value: Value<'ctx, B, C>,
) -> Type<'ctx, B, C> {
    match &value.data().kind {
        ValueKindData::Function(function) => {
            value.module.ptr_type(function.address_space()).as_type()
        }
        _ => value.ty(),
    }
}

#[inline]
fn constant_handle<'ctx, B, Cap, M>(
    id: ValueSlot,
    module: M,
    ty: TypeSlot,
) -> Constant<'ctx, B, Cap>
where
    B: ModuleBrand + 'ctx,
    Cap: Capability,
    M: Into<ModuleRef<'ctx, B, Cap>>,
{
    Constant::from_parts(Value::from_parts(id, module, ty))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// llvmkit-specific refusal before publishing a sequential index splat.
    /// LLVM's ConstantExpr::getGetElementPtr (llvm/lib/IR/Constants.cpp)
    /// asserts on a mismatched width or bad field instead of returning an error.
    #[test]
    fn rejected_vector_gep_leaves_no_index_users() -> IrResult<()> {
        let mut module = crate::Module::dynamic("vector-gep")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ptr = ir.ptr_type_in::<0>();
        let source = ir.struct_type([ir.i8_type()])?;
        let index = ir.i64_type().const_int(1i64).as_erased();
        let field = ir.i32_type();
        let wrong_width = ir
            .vector_type(field, crate::lanes::<2>())?
            .as_type()
            .null_value()
            .expect("integer vector has a zero")
            .as_erased();
        for result in [
            ir.vector_type(ptr, crate::lanes::<4>())?,
            ir.scalable_vector_type(ptr, crate::lanes::<4>())?,
        ] {
            let base = result
                .as_type()
                .null_value()
                .expect("pointer vector has a zero");
            let mut gep = |member| {
                key.constants().constant_expr_with_options(
                    result.as_type(),
                    ConstantExprOpcode::GetElementPtr,
                    [base.as_erased(), index, member],
                    [],
                    [],
                    ConstantExprOptions::new().source_ty(source.as_type()),
                )
            };
            let uses = index.num_uses()?;
            let bad_field = field.const_int(1i32).as_erased();
            let before = ir.as_view().analysis_revision();
            let count = ir.core_ref().context().value_count();
            for (member, error) in [
                (wrong_width, GepConstantError::VectorWidthMismatch),
                (bad_field, GepConstantError::InvalidIndices),
            ] {
                assert_eq!(gep(member).unwrap_err(), IrError::from(error));
                assert_eq!(index.num_uses()?, uses);
                assert_eq!(ir.core_ref().context().value_count(), count);
                assert!(ir.as_view().matches_analysis_revision(before));
            }
            let valid = field.const_zero().as_erased();
            let expression = gep(valid)?;
            assert_eq!(index.num_uses()?, uses + 1);
            assert!(!ir.as_view().matches_analysis_revision(before));
            let after = ir.as_view().analysis_revision();
            assert_eq!(gep(valid)?, expression);
            assert_eq!(index.num_uses()?, uses + 1);
            assert!(ir.as_view().matches_analysis_revision(after));
            let vector_field = if result.is_scalable() {
                ir.scalable_vector_type(field, crate::lanes::<4>())?
            } else {
                ir.vector_type(field, crate::lanes::<4>())?
            }
            .as_type()
            .null_value()
            .expect("integer vector has a zero")
            .as_erased();
            if result.is_scalable() {
                assert_eq!(
                    gep(vector_field),
                    Err(IrError::from(GepConstantError::InvalidIndices))
                );
            } else {
                assert_eq!(gep(vector_field)?, expression);
            }
            assert_eq!(vector_field.num_uses()?, 0);
            assert!(ir.as_view().matches_analysis_revision(after));
        }
        Ok(())
    }

    /// llvmkit-specific proof that LLVM's `StructType::indexValid`
    /// (`llvm/lib/IR/Type.cpp`) applies before
    /// `ConstantExpr::getGetElementPtr` can fold a zero path to its base.
    #[test]
    fn constant_gep_rejects_i64_struct_indices_before_a_zero_fold() -> IrResult<()> {
        let mut module = crate::Module::dynamic("gep-field-width")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let pointer = ir.ptr_type_in::<0>();
        let source = ir.struct_type([ir.i8_type()])?.as_type();
        let zero = ir.i64_type().const_zero().as_erased();
        let zero_field = ir.i32_type().const_zero().as_erased();
        let lanes = crate::lanes::<2>();
        let zero_vector = |ty| {
            ir.vector_type(ty, lanes)
                .expect("integer vector type")
                .as_type()
                .null_value()
                .expect("integer vector zero")
                .as_erased()
        };
        let wrong_width_vector = zero_vector(ir.i64_type().as_type());
        let good_field_vector = zero_vector(ir.i32_type().as_type());
        for (result, bad_field, good_field) in [
            (pointer.as_type(), zero, zero_field),
            (
                ir.vector_type(pointer, lanes)?.as_type(),
                wrong_width_vector,
                good_field_vector,
            ),
        ] {
            let base = result.null_value().expect("pointer zero");
            let before = ir.as_view().analysis_revision();
            let count = ir.core_ref().context().value_count();
            let first_uses = zero.num_uses()?;
            let field_uses = bad_field.num_uses()?;
            let mut gep = |field| {
                key.constants().constant_expr_with_options(
                    result,
                    ConstantExprOpcode::GetElementPtr,
                    [base.as_erased(), zero, field],
                    [],
                    [],
                    ConstantExprOptions::new().source_ty(source),
                )
            };
            assert_eq!(
                gep(bad_field),
                Err(IrError::from(GepConstantError::InvalidIndices))
            );
            assert_eq!(zero.num_uses()?, first_uses);
            assert_eq!(bad_field.num_uses()?, field_uses);
            assert_eq!(ir.core_ref().context().value_count(), count);
            assert!(ir.as_view().matches_analysis_revision(before));
            assert_eq!(gep(good_field)?, base);
        }
        Ok(())
    }

    /// llvmkit-specific unresolved leaf below two ConstantExpr operands.
    /// LLVM Verifier::visitConstantExprsRecursively walks the same graph.
    #[test]
    fn unresolved_expression_is_not_an_available_constant() -> IrResult<()> {
        let mut module = crate::Module::dynamic("expression")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i64_type();
        let placeholder = key
            .constants()
            .forward_ref_value_placeholder(ty.as_type())?;
        let mut expr = placeholder.as_constant();
        for n in [1i64, 2i64] {
            expr = key.constants().constant_expr(
                ty.as_type(),
                ConstantExprOpcode::Add,
                [expr.as_erased(), ty.const_int(n).as_erased()],
                [],
                [],
                ConstantExprFlags::none(),
            )?;
        }
        let id = crate::IntValue::<i64, _>::try_from(expr.as_erased())?.id();
        let f = key
            .globals()
            .add_typed_function::<i64, (), _>("f", crate::Linkage::External)?;
        let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let mut builder = crate::IrBuilder::at_end(&mut key, entry)?;
        assert!(matches!(
            builder.with_position(|position| Ok(position.available_value(id)?.id())),
            Err(IrError::Builder(crate::BuilderError::OperandUnavailable))
        ));
        builder.ret(id)?;
        assert!(matches!(
            ir.verify_borrowed(),
            Err(IrError::UnresolvedForwardReference)
        ));
        placeholder.replace_all_uses_with(&mut key, ty.const_int(5i64).as_erased())?;
        module.verify()?;
        Ok(())
    }

    /// Port of `llvm/lib/IR/Constants.cpp::ConstantExpr::getWithOperands`:
    /// rewritten binary operands re-enter the canonical `ConstantExpr::get`
    /// path, so foldable expressions reduce before interning.
    #[test]
    fn rewritten_constant_expr_folds_before_reinterning() -> IrResult<()> {
        let mut module = crate::module_new!("constexpr-rewrite-fold")?;
        let mut key = module.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let i64_ty = m.i64_type();
        let global = key.globals().add_global("g", i32_ty.const_zero())?;
        let ptr_as_int = key.constants().constant_expr(
            i64_ty.as_type(),
            ConstantExprOpcode::PtrToInt,
            [m.resolve(global)?.as_global_constant_ptr().as_erased()],
            [],
            [],
            ConstantExprFlags::none(),
        )?;
        let expr = key.constants().constant_expr(
            i64_ty.as_type(),
            ConstantExprOpcode::Add,
            [ptr_as_int.as_erased(), i64_ty.const_int(1_i64).as_erased()],
            [],
            [],
            ConstantExprFlags::none(),
        )?;
        let replacement = i64_ty.const_zero().as_constant();
        let (_, publication) = key.constants().admit_user()?;
        let rewritten = constant_with_replaced_operand(
            publication,
            m.core_ref(),
            expr.slot_trusting_same_module(),
            ptr_as_int.slot_trusting_same_module(),
            replacement.slot_trusting_same_module(),
        )?;

        assert_eq!(
            rewritten,
            Some(i64_ty.const_int(1_i64).slot_trusting_same_module())
        );
        Ok(())
    }
}
