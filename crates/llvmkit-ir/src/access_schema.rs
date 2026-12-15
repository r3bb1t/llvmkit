//! Semantic values and store operands for admitted access schemas.

use core::any::TypeId;
use core::marker::PhantomData;

use crate::capability::{Capability, CapabilityOf, Mutable};
use crate::dynamic_pointer_value::{DynamicAccessValue, DynamicAccessValueId};
use crate::ir_builder::ProtectedStoreInput;
use crate::module::{Invariant, ModuleBrand, ModuleRef};
use crate::struct_schema::{FieldLayout, IrField};
use crate::{
    Available, Branded, ConstantFloatValue, ConstantIntValue, ConstantPointerNull, CrateOnly,
    FloatValue, FloatValueId, IntValue, IntValueId, IrResult, IsValue, PointerValue,
    PointerValueId, Ptr, Space, Type, Value, ValueId, ViewIn, Width,
};

mod sealed {
    use crate::{CrateOnly, IrResult, ModuleBrand, ModuleRef, Value};

    pub trait Schema {}
    pub trait Observation {}
    pub trait PrimitiveLiteral: Sized {
        fn intern<'ctx, B: ModuleBrand>(
            self,
            owner: ModuleRef<'ctx, B>,
            token: CrateOnly,
        ) -> Value<'ctx, B>;
    }
    pub trait Store<'ctx, S, B: ModuleBrand> {
        fn admit(self, owner: ModuleRef<'ctx, B>, token: CrateOnly) -> IrResult<Value<'ctx, B>>;
    }
}

/// A declared access schema with a crate-owned persistent value family.
/// A downstream declaration selects the layout through [`IrField`]. Only
/// llvmkit admits values and mints identities for that declaration.
pub trait AccessSchema: IrField + sealed::Schema {
    type Id<B: ModuleBrand>: for<'ctx> ViewIn<'ctx, B> + for<'ctx> StoreOperand<'ctx, Self, B>;
}

impl<T: IrField> sealed::Schema for T {}
impl<T: IrField> AccessSchema for T {
    type Id<B: ModuleBrand> = StaticAccessValueId<T, B>;
}

/// Projection of a schema's authoritative value ID at a read capability.
pub trait SchemaAt<'ctx, B: ModuleBrand, C: Capability>:
    AccessSchema<Id<B>: ViewIn<'ctx, B, View<C> = Self::Observation>>
{
    type Observation: AccessValue<'ctx, B, Schema = Self, Capability = C, Id = Self::Id<B>>;
}

impl<'ctx, T: IrField, B: ModuleBrand, C: Capability> SchemaAt<'ctx, B, C> for T {
    type Observation = StaticAccessValue<'ctx, T, B, C>;
}

/// A value carrying a statically established access schema.
pub trait AccessValue<'ctx, B: ModuleBrand>:
    Copy + CapabilityOf + StoreOperand<'ctx, Self::Schema, B> + sealed::Observation
{
    type Schema: AccessSchema<Id<B> = Self::Id>;
    type Id: ViewIn<'ctx, B, View<Self::Capability> = Self>;
    fn id(self) -> Self::Id;
}

/// An SSA value with the declared interpretation `T`.
/// It retains the observation capability and can be stored under the same
/// schema without checking its physical type again.
#[derive(Branded)]
#[branded(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StaticAccessValue<'ctx, T: IrField, B: ModuleBrand, C: Capability = Mutable> {
    value: Value<'ctx, B, C>,
    schema: Invariant<T>,
}

impl<'ctx, T: IrField, B: ModuleBrand, C: Capability> StaticAccessValue<'ctx, T, B, C> {
    #[inline]
    pub(crate) fn new_admitted(value: Value<'ctx, B, C>) -> Self {
        Self {
            value,
            schema: PhantomData,
        }
    }

    /// Retain the schema and value identity across observation scopes.
    #[inline]
    pub fn id(self) -> StaticAccessValueId<T, B> {
        StaticAccessValueId {
            value: self.value.id(),
            schema: PhantomData,
        }
    }

    /// Keep the typed layout value and discard this access interpretation.
    #[inline]
    pub fn erase_nominal(self) -> <T::Layout as FieldLayout>::PhysicalValue<'ctx, B, C> {
        T::Layout::physical_value_of(self.value, CrateOnly(()))
    }

    /// Discard the schema and widen the value's shape.
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, C> {
        self.value
    }

    /// Preserve the exact layout and nominal identity with a runtime marker.
    #[inline]
    pub fn widen_schema(self) -> DynamicAccessValue<'ctx, B, C> {
        DynamicAccessValue::new_admitted(self.value, Some(TypeId::of::<T>()))
    }

    /// The exact LLVM type of this value.
    #[inline]
    pub fn access_type(self) -> Type<'ctx, B, C> {
        self.value.ty()
    }
}

impl<T: IrField, B: ModuleBrand, C: Capability> CapabilityOf for StaticAccessValue<'_, T, B, C> {
    type Capability = C;
}

impl<T: IrField, B: ModuleBrand, C: Capability> sealed::Observation
    for StaticAccessValue<'_, T, B, C>
{
}

impl<'ctx, T: IrField, B: ModuleBrand, C: Capability> AccessValue<'ctx, B>
    for StaticAccessValue<'ctx, T, B, C>
{
    type Schema = T;
    type Id = StaticAccessValueId<T, B>;

    #[inline]
    fn id(self) -> Self::Id {
        self.id()
    }
}

/// A persistent SSA value identity and its declared access schema.
#[derive(Branded)]
#[branded(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StaticAccessValueId<T: IrField, B: ModuleBrand> {
    value: ValueId<B>,
    schema: Invariant<T>,
}

impl<T: IrField, B: ModuleBrand> StaticAccessValueId<T, B> {
    /// Preserve the value and nominal identity with a runtime schema marker.
    #[inline]
    pub fn widen_schema(self) -> DynamicAccessValueId<B> {
        DynamicAccessValueId::new_admitted(self.value, Some(TypeId::of::<T>()))
    }

    /// Discard the access schema and widen the value's shape.
    #[inline]
    pub fn as_erased(self) -> ValueId<B> {
        self.value
    }
}

impl<'ctx, T: IrField, B: ModuleBrand> ViewIn<'ctx, B> for StaticAccessValueId<T, B> {
    type View<C: Capability> = StaticAccessValue<'ctx, T, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        self.value
            .resolve_checked(module)
            .map(StaticAccessValue::new_admitted)
    }
}

/// A field layout accepting a same-type Rust primitive literal.
/// Implemented for `bool`, the signed integer layouts `i8` through `i128`,
/// and `f32` and `f64`. A field with an unsigned Rust kind uses its
/// declared signless layout.
pub trait LiteralFieldLayout: FieldLayout + sealed::PrimitiveLiteral {}

impl<L: FieldLayout + sealed::PrimitiveLiteral> LiteralFieldLayout for L {}

/// A host literal selecting a declared field schema. It holds the primitive
/// payload without an owner, an IR handle, or an availability proof.
pub struct FieldLiteral<T: IrField<Layout: LiteralFieldLayout>> {
    layout: T::Layout,
}

impl<T: IrField<Layout: LiteralFieldLayout>> FieldLiteral<T> {
    /// Select `T` for this value of its exact Rust layout.
    ///
    /// The caller chooses its nominal interpretation. The layout determines
    /// the LLVM constant, without a downstream conversion of an IR handle.
    #[inline]
    pub const fn from_layout(layout: T::Layout) -> Self {
        Self { layout }
    }

    /// Intern the owner-local literal and retain its selected schema.
    #[inline]
    pub(crate) fn materialize<'ctx, B: ModuleBrand>(
        self,
        owner: ModuleRef<'ctx, B>,
    ) -> StaticAccessValue<'ctx, T, B> {
        StaticAccessValue::new_admitted(sealed::PrimitiveLiteral::intern(
            self.layout,
            owner,
            CrateOnly(()),
        ))
    }
}

/// A typed store operand for `S`. Admitted schema values, their IDs and
/// [field literals](FieldLiteral) retain their interpretation.
/// Built-in scalar schemas also accept their typed raw values and primitive
/// literals. A custom schema requires its selected interpretation.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be stored under access schema `{S}`",
    label = "incompatible store operand"
)]
pub trait StoreOperand<'ctx, S: AccessSchema, B: ModuleBrand>:
    Sized + sealed::Store<'ctx, S, B>
{
    #[doc(hidden)]
    fn admit_store(self, owner: ModuleRef<'ctx, B>, token: CrateOnly) -> IrResult<Value<'ctx, B>> {
        self.admit(owner, token)
    }
}

impl<'ctx, S, B, V> StoreOperand<'ctx, S, B> for V
where
    S: AccessSchema,
    B: ModuleBrand,
    V: sealed::Store<'ctx, S, B>,
{
}

impl<'ctx, T: IrField, B: ModuleBrand, C: Capability> sealed::Store<'ctx, T, B>
    for StaticAccessValue<'ctx, T, B, C>
{
    #[inline]
    fn admit(self, owner: ModuleRef<'ctx, B>, _: CrateOnly) -> IrResult<Value<'ctx, B>> {
        self.value.admitted_at(owner)
    }
}

impl<'ctx, T: IrField, B: ModuleBrand> sealed::Store<'ctx, T, B> for StaticAccessValueId<T, B> {
    #[inline]
    fn admit(self, owner: ModuleRef<'ctx, B>, _: CrateOnly) -> IrResult<Value<'ctx, B>> {
        self.value.resolve_checked(owner)
    }
}

impl<'ctx, T: IrField<Layout: LiteralFieldLayout>, B: ModuleBrand> sealed::Store<'ctx, T, B>
    for FieldLiteral<T>
{
    #[inline]
    fn admit(self, owner: ModuleRef<'ctx, B>, _: CrateOnly) -> IrResult<Value<'ctx, B>> {
        Ok(self.materialize(owner).as_erased())
    }
}

impl<'point, T: IrField<Layout: LiteralFieldLayout>, B: ModuleBrand>
    ProtectedStoreInput<'point, T, B> for FieldLiteral<T>
{
    #[inline]
    fn materialize(
        self,
        owner: ModuleRef<'_, B>,
        token: CrateOnly,
    ) -> Available<'point, ValueId<B>> {
        Available::new(self.materialize(owner).as_erased().id(), token)
    }
}

// Admit only the concrete scalar handle families. General lifting traits
// have a brand parameter, which a downstream implementation can supply.
macro_rules! scalar_view_store {
    ($schema:ty, $marker:ty, $view:ident $(, const $n:ident: u32)?) => {
        impl<'ctx, B: ModuleBrand, C: Capability $(, const $n: u32)?> sealed::Store<'ctx, $schema, B>
            for $view<'ctx, $marker, B, C>
        {
            #[inline]
            fn admit(self, owner: ModuleRef<'ctx, B>, _: CrateOnly) -> IrResult<Value<'ctx, B>> {
                IsValue::as_erased(self).admitted_at(owner)
            }
        }
    };
}

macro_rules! scalar_store {
    ($schema:ty, $marker:ty, $view:ident, $const_view:ident, $id:ident $(, const $n:ident: u32)?) => {
        scalar_view_store!($schema, $marker, $view $(, const $n: u32)?);
        scalar_view_store!($schema, $marker, $const_view $(, const $n: u32)?);
        impl<'ctx, B: ModuleBrand $(, const $n: u32)?> sealed::Store<'ctx, $schema, B>
            for $id<$marker, B>
        {
            #[inline]
            fn admit(self, owner: ModuleRef<'ctx, B>, _: CrateOnly) -> IrResult<Value<'ctx, B>> {
                self.resolve_checked(owner).map(IsValue::as_erased)
            }
        }
    };
}

macro_rules! primitive_literals {
    ($($literal:ty => $type_method:ident, $constant:ident);+ $(;)?) => {$(
        impl sealed::PrimitiveLiteral for $literal {
            #[inline]
            fn intern<'ctx, B: ModuleBrand>(
                self,
                owner: ModuleRef<'ctx, B>,
                _: CrateOnly,
            ) -> Value<'ctx, B> {
                owner.$type_method().$constant(self).as_erased()
            }
        }
    )+};
}

primitive_literals! {
    bool => bool_type, const_int;
    i8 => i8_type, const_int;
    u8 => i8_type, const_int;
    i16 => i16_type, const_int;
    u16 => i16_type, const_int;
    i32 => i32_type, const_int;
    u32 => i32_type, const_int;
    i64 => i64_type, const_int;
    u64 => i64_type, const_int;
    i128 => i128_type, const_int;
    u128 => i128_type, const_int;
    f32 => f32_type, const_float;
    f64 => f64_type, const_double;
}

macro_rules! literal_store {
    ($schema:ty, $literal:ty) => {
        impl<'ctx, B: ModuleBrand> sealed::Store<'ctx, $schema, B> for $literal {
            #[inline]
            fn admit(
                self,
                owner: ModuleRef<'ctx, B>,
                token: CrateOnly,
            ) -> IrResult<Value<'ctx, B>> {
                Ok(sealed::PrimitiveLiteral::intern(self, owner, token))
            }
        }

        impl<'point, B: ModuleBrand> ProtectedStoreInput<'point, $schema, B> for $literal {
            #[inline]
            fn materialize(
                self,
                owner: ModuleRef<'_, B>,
                token: CrateOnly,
            ) -> Available<'point, ValueId<B>> {
                let id = sealed::PrimitiveLiteral::intern(self, owner, token).id();
                Available::new(id, token)
            }
        }
    };
}

macro_rules! integer_stores {
    ($($schema:ty => $width:ty, [$($literal:ty),+]),+ $(,)?) => {$(
        scalar_store!($schema, $width, IntValue, ConstantIntValue, IntValueId);
        $(literal_store!($schema, $literal);)+
    )+};
}

macro_rules! float_stores {
    ($($kind:ty),+ $(,)?) => {$(
        scalar_store!($kind, $kind, FloatValue, ConstantFloatValue, FloatValueId);
    )+};
}

integer_stores! {
    bool => bool, [bool],
    i8 => i8, [i8, u8],
    i16 => i16, [i16, u16],
    i32 => i32, [i32, u32],
    i64 => i64, [i64, u64],
    i128 => i128, [i128, u128],
    u8 => i8, [i8, u8],
    u16 => i16, [i16, u16],
    u32 => i32, [i32, u32],
    u64 => i64, [i64, u64],
    u128 => i128, [i128, u128],
}

float_stores!(
    f32,
    f64,
    crate::Half,
    crate::Bfloat,
    crate::X86Fp80,
    crate::Fp128,
    crate::PpcFp128
);

literal_store!(f32, f32);
literal_store!(f64, f64);

scalar_store!(Width<N>, Width<N>, IntValue, ConstantIntValue, IntValueId, const N: u32);
scalar_store!(Ptr<N>, Space<N>, PointerValue, ConstantPointerNull, PointerValueId, const N: u32);
