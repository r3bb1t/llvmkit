//! Admitted Rust access schemas over LLVM opaque pointers.

use core::any::TypeId;
use core::fmt;
use core::marker::PhantomData;

use crate::addr_space::{AddrSpace, SpaceDyn};
use crate::capability::{Capability, CapabilityOf, Mutable};
use crate::dynamic_pointer_value::{DynamicPointerValue, DynamicPointerValueId};
use crate::module::{Invariant, ModuleBrand, ModuleRef};
use crate::struct_schema::IrField;
use crate::r#type::{Type, TypeSlot, TypeSlotAccess};
use crate::value::{IntoPointerValue, PointerValue, Value, ValueSlotAccess};
use crate::value_id::{PointerValueId, ViewIn};
use crate::{Branded, CrateOnly, IrError, IrResult, StaticAccessValue};

/// A scalar opaque pointer with an admitted access schema. The LLVM pointer
/// type carries the address space and the schema carries the type of the
/// selected access. Admission does not prove dereferenceability, bounds,
/// lifetime, or memory safety.
#[derive(Branded)]
#[branded(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypedPointerValue<
    'ctx,
    T: IrField,
    A: AddrSpace,
    B: ModuleBrand,
    C: Capability = Mutable,
> {
    ptr: PointerValue<'ctx, A, B, C>,
    access: TypeSlot,
    schema: Invariant<T>,
}

impl<T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability> CapabilityOf
    for TypedPointerValue<'_, T, A, B, C>
{
    type Capability = C;
}

impl<'ctx, T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability>
    TypedPointerValue<'ctx, T, A, B, C>
{
    /// The caller has admitted the layout for T in the pointer's owner.
    #[inline]
    pub(crate) fn new_admitted(ptr: PointerValue<'ctx, A, B, C>, access: Type<'ctx, B, C>) -> Self {
        Self {
            ptr,
            access: access.slot_trusting_same_module(),
            schema: PhantomData,
        }
    }

    /// The exact LLVM type of the admitted access.
    #[inline]
    pub fn access_type(self) -> Type<'ctx, B, C> {
        Type::new(self.access, self.ptr.as_erased().module)
    }

    /// Retain the schema and pointer identity across observation scopes.
    #[inline]
    pub fn id(self) -> TypedPointerValueId<T, A, B> {
        TypedPointerValueId {
            ptr: self.ptr.id(),
            access: self.access,
            schema: PhantomData,
        }
    }

    /// Erase the access schema while retaining the scalar address space.
    #[inline]
    pub fn as_pointer_value(self) -> PointerValue<'ctx, A, B, C> {
        self.ptr
    }

    /// Erase the static address-space marker while retaining the access schema.
    #[inline]
    pub fn as_dyn(self) -> TypedPointerValue<'ctx, T, SpaceDyn, B, C> {
        TypedPointerValue::new_admitted(self.ptr.as_dyn(), self.access_type())
    }

    /// Widen the schema marker while retaining the exact type and declaration.
    #[inline]
    pub fn widen_schema(self) -> DynamicPointerValue<'ctx, A, B, C> {
        DynamicPointerValue::new_admitted(self.ptr, self.access_type(), Some(TypeId::of::<T>()))
    }

    /// Select this declared interpretation for an independently supplied SSA
    /// value. Admit liveness, owner and exact LLVM type while retaining the
    /// input value's capability. The declaration expresses the caller's
    /// interpretation of the value's domain meaning.
    pub fn interpret_value<VC: Capability>(
        self,
        value: Value<'ctx, B, VC>,
    ) -> IrResult<StaticAccessValue<'ctx, T, B, VC>> {
        let pointer = self.ptr.as_erased();
        pointer.live_data()?;
        value.slot_in(pointer.module.id())?;
        let value_type = value.ty();
        if self.access != value_type.slot_trusting_same_module() {
            return Err(IrError::TypeIdentityMismatch {
                expected: self.access_type().rendered(),
                got: value_type.rendered(),
            });
        }
        Ok(StaticAccessValue::new_admitted(value))
    }

    /// Erase the access schema and all static pointer markers.
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, C> {
        self.ptr.as_erased()
    }
}

impl<T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability> fmt::Display
    for TypedPointerValue<'_, T, A, B, C>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.ptr, f)
    }
}

/// A persistent scalar pointer identity with its admitted access type and
/// nominal schema. Resolving admits owner and liveness and acquires the
/// observing module's capability. It does not establish insertion-point
/// availability.
#[derive(Branded)]
#[branded(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypedPointerValueId<T: IrField, A: AddrSpace, B: ModuleBrand> {
    ptr: PointerValueId<A, B>,
    access: TypeSlot,
    schema: Invariant<T>,
}

impl<T: IrField, A: AddrSpace, B: ModuleBrand> TypedPointerValueId<T, A, B> {
    /// The caller holds this address's availability at the receiving point.
    #[inline]
    pub(crate) fn access_slot_of_available<'ctx, 'point, F, S, R>(
        proof: crate::Available<'point, Self>,
        _: &crate::IrBuilder<'_, 'ctx, B, F, crate::ir_builder::At<'point, S>, R>,
    ) -> TypeSlot
    where
        F: crate::IrBuilderFolder<'ctx, B>,
        S: crate::Positioning,
        R: crate::ReturnMarker,
    {
        proof.id().access
    }

    /// Widen the schema marker and record the declaration with the type.
    #[inline]
    pub fn widen_schema(self) -> DynamicPointerValueId<A, B> {
        DynamicPointerValueId::new_admitted(self.ptr, self.access, Some(TypeId::of::<T>()))
    }

    /// Discard the access schema, preserving the pointer's address space.
    #[inline]
    pub fn as_pointer_id(self) -> PointerValueId<A, B> {
        self.ptr
    }

    /// Erase the address-space marker, retaining the access schema.
    #[inline]
    pub fn as_dyn(self) -> TypedPointerValueId<T, SpaceDyn, B> {
        TypedPointerValueId {
            ptr: self.ptr.as_dyn(),
            access: self.access,
            schema: PhantomData,
        }
    }
}

impl<'ctx, T: IrField, A: AddrSpace, B: ModuleBrand> ViewIn<'ctx, B>
    for TypedPointerValueId<T, A, B>
{
    type View<C: Capability> = TypedPointerValue<'ctx, T, A, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        owner: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let ptr = self.ptr.resolve_checked(owner)?;
        Ok(TypedPointerValue::new_admitted(
            ptr,
            Type::new(self.access, owner),
        ))
    }
}

/// A caller-selected pointee interpretation. Consuming this as a typed
/// construction input must admit the schema in the receiving owner.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct PointeeAssertion<'ctx, T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability = Mutable>
{
    ptr: PointerValue<'ctx, A, B, C>,
    schema: Invariant<T>,
}

impl<'ctx, T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability>
    PointeeAssertion<'ctx, T, A, B, C>
{
    /// Discard the assertion and return the original pointer.
    #[inline]
    pub fn as_pointer_value(self) -> PointerValue<'ctx, A, B, C> {
        self.ptr
    }
}

impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> PointerValue<'ctx, A, B, C> {
    /// Select a schema for an opaque-pointer access. This records the caller's
    /// interpretation without checking the pointee or admitting the layout.
    #[inline]
    pub fn with_pointee<T: IrField>(self) -> PointeeAssertion<'ctx, T, A, B, C> {
        PointeeAssertion {
            ptr: self,
            schema: PhantomData,
        }
    }
}

mod sealed {
    pub trait AccessInput {}
}

/// An input to schema-sensitive builders. A schema-bearing address or ID
/// carries its exact admitted access type. An explicit pointee assertion
/// requests layout admission as part of the operation.
pub trait IntoAccessPointer<'ctx, T: IrField, B: ModuleBrand>: sealed::AccessInput {
    type Space: AddrSpace;

    #[doc(hidden)]
    fn admit_pointer(
        self,
        owner: ModuleRef<'ctx, B>,
        proof: CrateOnly,
    ) -> IrResult<AccessPointerInput<'ctx, Self::Space, B>>;
}

#[doc(hidden)]
pub struct AccessPointerInput<'ctx, A: AddrSpace, B: ModuleBrand> {
    pub(crate) ptr: PointerValue<'ctx, A, B>,
    pub(crate) access: Option<Type<'ctx, B>>,
}

impl<T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability> sealed::AccessInput
    for TypedPointerValue<'_, T, A, B, C>
{
}
impl<'ctx, T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability> IntoAccessPointer<'ctx, T, B>
    for TypedPointerValue<'ctx, T, A, B, C>
{
    type Space = A;

    #[inline]
    fn admit_pointer(
        self,
        owner: ModuleRef<'ctx, B>,
        _: CrateOnly,
    ) -> IrResult<AccessPointerInput<'ctx, A, B>> {
        Ok(AccessPointerInput {
            ptr: self.ptr.into_pointer_value(owner)?,
            access: Some(Type::new(self.access, owner)),
        })
    }
}

impl<T: IrField, A: AddrSpace, B: ModuleBrand> sealed::AccessInput
    for TypedPointerValueId<T, A, B>
{
}
impl<'ctx, T: IrField, A: AddrSpace, B: ModuleBrand> IntoAccessPointer<'ctx, T, B>
    for TypedPointerValueId<T, A, B>
{
    type Space = A;

    #[inline]
    fn admit_pointer(
        self,
        owner: ModuleRef<'ctx, B>,
        _: CrateOnly,
    ) -> IrResult<AccessPointerInput<'ctx, A, B>> {
        let address = self.resolve_checked(owner)?;
        Ok(AccessPointerInput {
            ptr: address.ptr,
            access: Some(address.access_type()),
        })
    }
}

impl<T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability> sealed::AccessInput
    for PointeeAssertion<'_, T, A, B, C>
{
}
impl<'ctx, T: IrField, A: AddrSpace, B: ModuleBrand, C: Capability> IntoAccessPointer<'ctx, T, B>
    for PointeeAssertion<'ctx, T, A, B, C>
{
    type Space = A;

    #[inline]
    fn admit_pointer(
        self,
        owner: ModuleRef<'ctx, B>,
        _: CrateOnly,
    ) -> IrResult<AccessPointerInput<'ctx, A, B>> {
        Ok(AccessPointerInput {
            ptr: self.ptr.into_pointer_value(owner)?,
            access: None,
        })
    }
}
