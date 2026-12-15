//! Access-schema views over scalar LLVM opaque pointers.

use core::any::TypeId;

use crate::Branded;
use crate::addr_space::{AddrSpace, SpaceDyn};
use crate::capability::{Capability, CapabilityOf, Mutable};
use crate::error::{IrResult, TypePosition};
use crate::module::{ModuleBrand, ModuleRef};
use crate::struct_schema::IrField;
use crate::r#type::{Type, TypeSlot, TypeSlotAccess};
use crate::type_components::require_component;
use crate::typed_pointer_value::TypedPointerValue;
use crate::value::{PointerValue, Value, ValueSlotAccess};
use crate::value_id::{PointerValueId, ValueId, ViewIn};

/// A scalar opaque pointer with a selected, exact LLVM access type.
///
/// Widening a statically typed address also preserves its declared nominal
/// schema. The access type applies to the selected interpretation of this
/// address. It makes no claim about the allocation or whether a particular
/// memory operation is legal or safe.
#[derive(Branded)]
pub struct DynamicPointerValue<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability = Mutable> {
    pointer: PointerValue<'ctx, A, B, C>,
    access_type: TypeSlot,
    nominal_schema: Option<TypeId>,
}

impl<A: AddrSpace, B: ModuleBrand, C: Capability> CapabilityOf
    for DynamicPointerValue<'_, A, B, C>
{
    type Capability = C;
}

impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> DynamicPointerValue<'ctx, A, B, C> {
    /// Select the physical access type for this scalar opaque pointer.
    ///
    /// Checks the type's owner and the address's liveness. The type must
    /// describe an ordinary SSA value. A memory operation must still admit
    /// its own type eligibility and any required point availability. The
    /// selected type does not establish a nominal schema.
    ///
    /// # Errors
    ///
    /// A foreign type, erased address, interrupted publication, or type
    /// outside the access-schema domain is refused.
    pub fn for_access<AccessCapability: Capability>(
        pointer: PointerValue<'ctx, A, B, C>,
        access_type: Type<'ctx, B, AccessCapability>,
    ) -> IrResult<Self> {
        let access_type = access_type.admitted_at(pointer.module)?;
        pointer
            .module
            .require_live(pointer.slot_trusting_same_module())?;
        require_component(TypePosition::AccessSchema, access_type)?;
        Ok(Self::new_admitted(pointer, access_type, None))
    }

    /// The caller has established the address, access type, and any nominal
    /// declaration in the same owner.
    #[inline]
    pub(crate) fn new_admitted(
        pointer: PointerValue<'ctx, A, B, C>,
        access_type: Type<'ctx, B, C>,
        nominal_schema: Option<TypeId>,
    ) -> Self {
        Self {
            pointer,
            access_type: access_type.slot_trusting_same_module(),
            nominal_schema,
        }
    }

    /// The exact selected access type, at this address's capability.
    #[inline]
    pub fn access_type(self) -> Type<'ctx, B, C> {
        Type::new(self.access_type, self.pointer.module)
    }

    #[inline]
    pub(crate) fn nominal_schema(self) -> Option<TypeId> {
        self.nominal_schema
    }

    /// Preserve the address, exact access type, and any nominal schema in a
    /// persistent identity.
    #[inline]
    pub fn id(self) -> DynamicPointerValueId<A, B> {
        DynamicPointerValueId::new_admitted(
            self.pointer.id(),
            self.access_type,
            self.nominal_schema,
        )
    }

    /// Recover the static address type if this address carries the declared
    /// schema `T`. Equal LLVM types alone cannot establish that declaration.
    #[inline]
    pub fn try_schema<T: IrField>(self) -> Option<TypedPointerValue<'ctx, T, A, B, C>> {
        if self.nominal_schema == Some(TypeId::of::<T>()) {
            Some(TypedPointerValue::new_admitted(
                self.pointer,
                self.access_type(),
            ))
        } else {
            None
        }
    }

    /// Discard the nominal declaration, retaining the exact physical type.
    #[inline]
    pub fn erase_nominal(self) -> Self {
        Self {
            nominal_schema: None,
            ..self
        }
    }

    /// Forget the static address-space marker. The exact address space and
    /// selected access schema remain available.
    #[inline]
    pub fn erase_address_space(self) -> DynamicPointerValue<'ctx, SpaceDyn, B, C> {
        DynamicPointerValue {
            pointer: self.pointer.as_dyn(),
            access_type: self.access_type,
            nominal_schema: self.nominal_schema,
        }
    }

    /// Discard both the physical access type and nominal declaration, keeping
    /// the pointer's address-space marker.
    #[inline]
    pub fn erase_schema(self) -> PointerValue<'ctx, A, B, C> {
        self.pointer
    }
}

/// Persistent identity of a [`DynamicPointerValue`], including its selected
/// access type and any admitted nominal declaration.
#[derive(Branded)]
pub struct DynamicPointerValueId<A: AddrSpace, B: ModuleBrand> {
    pointer: PointerValueId<A, B>,
    access_type: TypeSlot,
    nominal_schema: Option<TypeId>,
}

impl<A: AddrSpace, B: ModuleBrand> DynamicPointerValueId<A, B> {
    /// Mint an ID whose exact type belongs to the pointer's owner and carries
    /// any already admitted nominal declaration.
    #[inline]
    pub(crate) fn new_admitted(
        pointer: PointerValueId<A, B>,
        access_type: TypeSlot,
        nominal_schema: Option<TypeId>,
    ) -> Self {
        Self {
            pointer,
            access_type,
            nominal_schema,
        }
    }

    /// Discard the nominal declaration, retaining the exact physical type.
    #[inline]
    pub fn erase_nominal(self) -> Self {
        Self {
            nominal_schema: None,
            ..self
        }
    }

    /// Forget the static address-space marker while keeping the selected
    /// access schema.
    #[inline]
    pub fn erase_address_space(self) -> DynamicPointerValueId<SpaceDyn, B> {
        DynamicPointerValueId {
            pointer: self.pointer.as_dyn(),
            access_type: self.access_type,
            nominal_schema: self.nominal_schema,
        }
    }

    /// Discard the access schema while keeping the pointer's address-space
    /// marker.
    #[inline]
    pub fn erase_schema(self) -> PointerValueId<A, B> {
        self.pointer
    }
}

impl<'ctx, A: AddrSpace, B: ModuleBrand> ViewIn<'ctx, B> for DynamicPointerValueId<A, B> {
    type View<C: Capability> = DynamicPointerValue<'ctx, A, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        // The pointer admits the owner and liveness. This ID can only carry
        // a type slot from that same owner and type slots are never reused.
        Ok(DynamicPointerValue {
            pointer: self.pointer.resolve_checked(module)?,
            access_type: self.access_type,
            nominal_schema: self.nominal_schema,
        })
    }
}

/// A value with its exact LLVM type and any admitted nominal access schema.
///
/// Dynamic loads carry the selected interpretation of the access onto their
/// result. When that result is a pointer, its own access schema is still
/// unknown. An independent value can be admitted with a physical type alone.
#[derive(Branded)]
pub struct DynamicAccessValue<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    value: Value<'ctx, B, C>,
    nominal_schema: Option<TypeId>,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for DynamicAccessValue<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> DynamicAccessValue<'ctx, B, C> {
    /// Admit a live SSA value by its exact physical type. The admission does
    /// not create a nominal declaration or prove availability at a position.
    ///
    /// # Errors
    ///
    /// An erased value, interrupted publication, or type outside the
    /// access-schema domain is refused.
    pub fn for_value(value: Value<'ctx, B, C>) -> IrResult<Self> {
        value.live_data()?;
        require_component(TypePosition::AccessSchema, value.ty())?;
        Ok(Self::new_admitted(value, None))
    }

    /// The caller has established the value's physical type and any nominal
    /// declaration.
    #[inline]
    pub(crate) fn new_admitted(value: Value<'ctx, B, C>, nominal_schema: Option<TypeId>) -> Self {
        Self {
            value,
            nominal_schema,
        }
    }

    /// The value's exact LLVM type, at this observation's capability.
    #[inline]
    pub fn access_type(self) -> Type<'ctx, B, C> {
        self.value.ty()
    }

    #[inline]
    pub(crate) fn nominal_schema(self) -> Option<TypeId> {
        self.nominal_schema
    }

    /// Preserve the value and any nominal declaration in a persistent ID.
    #[inline]
    pub fn id(self) -> DynamicAccessValueId<B> {
        DynamicAccessValueId::new_admitted(self.value.id(), self.nominal_schema)
    }

    /// Recover a previously retained declaration by exact nominal identity.
    #[inline]
    pub fn try_schema<T: IrField>(self) -> Option<crate::StaticAccessValue<'ctx, T, B, C>> {
        (self.nominal_schema == Some(TypeId::of::<T>()))
            .then(|| crate::StaticAccessValue::new_admitted(self.value))
    }

    /// Discard the access-schema interpretation and recover the ordinary
    /// value, keeping its observation capability.
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, C> {
        self.value
    }

    /// Discard the nominal declaration, retaining the exact physical type
    /// and its access-schema admission.
    #[inline]
    pub fn erase_nominal(self) -> Self {
        Self {
            nominal_schema: None,
            ..self
        }
    }
}

/// Persistent identity of a [`DynamicAccessValue`], with any admitted
/// nominal declaration. The value carries its immutable physical type.
#[derive(Branded)]
pub struct DynamicAccessValueId<B: ModuleBrand> {
    value: ValueId<B>,
    nominal_schema: Option<TypeId>,
}

impl<B: ModuleBrand> DynamicAccessValueId<B> {
    #[inline]
    pub(crate) fn new_admitted(value: ValueId<B>, nominal_schema: Option<TypeId>) -> Self {
        Self {
            value,
            nominal_schema,
        }
    }

    /// Recover the ordinary value ID, discarding the access schema.
    #[inline]
    pub fn as_erased(self) -> ValueId<B> {
        self.value
    }

    /// Discard the nominal declaration while keeping physical admission.
    #[inline]
    pub fn erase_nominal(self) -> Self {
        Self {
            nominal_schema: None,
            ..self
        }
    }
}

impl<'ctx, B: ModuleBrand> ViewIn<'ctx, B> for DynamicAccessValueId<B> {
    type View<C: Capability> = DynamicAccessValue<'ctx, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let value = self.value.resolve_checked(module)?;
        Ok(DynamicAccessValue::new_admitted(value, self.nominal_schema))
    }
}
