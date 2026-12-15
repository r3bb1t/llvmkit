//! Exact physical access projections of admitted getelementptr paths.

use crate::capability::{Capability, CapabilityOf, Mutable};
use crate::r#type::{TypeSlot, TypeSlotAccess};
use crate::{
    Branded, DynamicPointerValue, DynamicPointerValueId, GepPointer, GepPointerId, IrResult,
    LenDyn, ModuleBrand, ModuleRef, PointerShape, ScalarOrVector, SpaceDyn, Type, VectorType,
    VectorValue, VectorValueId, ViewIn,
};

/// A scalar or vector address carrying an exact selected LLVM access type.
///
/// A vector result describes one address per lane, all with the same
/// selected access type. On return from the GEP builder, the selection
/// follows the admitted indexing path. The schema describes an access
/// interpretation independently of the allocation and memory safety.
/// The address ID retains that interpretation across edits. To inspect the
/// current indexing path of an instruction, use
/// [`GepInst::indexed_element_type`](crate::GepInst::indexed_element_type).
pub type GepAccess<'ctx, B, C = Mutable> = ScalarOrVector<
    DynamicPointerValue<'ctx, SpaceDyn, B, C>,
    DynamicVectorPointerValue<'ctx, B, C>,
>;

/// Persistent address retaining the selected access type and scalar or vector shape.
pub type GepAccessId<B> =
    ScalarOrVector<DynamicPointerValueId<SpaceDyn, B>, DynamicVectorPointerValueId<B>>;

impl<'ctx, B: ModuleBrand, C: Capability> GepAccess<'ctx, B, C> {
    /// The exact LLVM type retained by this address interpretation.
    pub fn access_type(self) -> Type<'ctx, B, C> {
        match self {
            Self::Scalar(address) => address.access_type(),
            Self::Vector(address) => address.access_type(),
        }
    }

    /// Retain the selected access type and address shape in a persistent ID.
    pub fn id(self) -> GepAccessId<B> {
        match self {
            Self::Scalar(address) => GepAccessId::Scalar(address.id()),
            Self::Vector(address) => GepAccessId::Vector(address.id()),
        }
    }

    /// Discard the access type while retaining the scalar or vector address.
    pub fn erase_schema(self) -> GepPointer<'ctx, B, C> {
        match self {
            Self::Scalar(address) => GepPointer::Scalar(address.erase_schema()),
            Self::Vector(address) => GepPointer::Vector(address.erase_schema()),
        }
    }
}

impl<B: ModuleBrand> GepAccessId<B> {
    /// Discard the access type while retaining the scalar or vector address ID.
    pub fn erase_schema(self) -> GepPointerId<B> {
        match self {
            Self::Scalar(address) => GepPointerId::Scalar(address.erase_schema()),
            Self::Vector(address) => GepPointerId::Vector(address.erase_schema()),
        }
    }
}

impl<'ctx, B: ModuleBrand> ViewIn<'ctx, B> for GepAccessId<B> {
    type View<C: Capability> = GepAccess<'ctx, B, C>;

    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        match self {
            Self::Scalar(address) => address.resolve_checked(module).map(GepAccess::Scalar),
            Self::Vector(address) => address.resolve_checked(module).map(GepAccess::Vector),
        }
    }
}

/// A vector of opaque pointers with one selected, exact LLVM access type.
///
/// Its pointer vector type retains the address space and exact fixed or
/// scalable element count. Ordinary load and store require scalar addresses.
///
/// ```compile_fail,E0308
/// use llvmkit_ir::{ConstantFolder, Dyn, DynBrand, DynamicAccessValue,
///     DynamicVectorPointerValue, IrBuilder, PositionedAtEnd};
///
/// fn load_lanes<'edit, 'ctx>(
///     builder: &IrBuilder<'edit, 'ctx, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
///     address: DynamicVectorPointerValue<'ctx, DynBrand>,
/// ) {
///     builder.load_dynamic_access(address, "");
/// }
///
/// fn store_lanes<'edit, 'ctx>(
///     builder: &IrBuilder<'edit, 'ctx, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
///     value: DynamicAccessValue<'ctx, DynBrand>,
///     address: DynamicVectorPointerValue<'ctx, DynBrand>,
/// ) {
///     builder.store_dynamic_access(value, address);
/// }
/// ```
#[derive(Branded)]
pub struct DynamicVectorPointerValue<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    pointers: VectorValue<'ctx, PointerShape<SpaceDyn>, LenDyn, B, C>,
    access_type: TypeSlot,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for DynamicVectorPointerValue<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> DynamicVectorPointerValue<'ctx, B, C> {
    /// The indexing path has selected this access type in the pointer
    /// vector's owner.
    pub(crate) fn new_admitted(
        pointers: VectorValue<'ctx, PointerShape<SpaceDyn>, LenDyn, B, C>,
        access_type: Type<'ctx, B, C>,
    ) -> Self {
        Self {
            pointers,
            access_type: access_type.slot_trusting_same_module(),
        }
    }

    /// The exact selected access type of each lane.
    #[inline]
    pub fn access_type(self) -> Type<'ctx, B, C> {
        Type::new(self.access_type, self.pointers.module)
    }

    /// The type of the pointer vector, including its address space and count.
    #[inline]
    pub fn ty(self) -> VectorType<'ctx, PointerShape<SpaceDyn>, LenDyn, B, C> {
        self.pointers.ty()
    }

    /// Retain the selected access type in a persistent vector address ID.
    #[inline]
    pub fn id(self) -> DynamicVectorPointerValueId<B> {
        DynamicVectorPointerValueId {
            pointers: self.pointers.id(),
            access_type: self.access_type,
        }
    }

    /// Discard the access type, retaining the vector of opaque pointers.
    #[inline]
    pub fn erase_schema(self) -> VectorValue<'ctx, PointerShape<SpaceDyn>, LenDyn, B, C> {
        self.pointers
    }
}

/// Persistent identity of a vector of pointers with an exact access type.
#[derive(Branded)]
pub struct DynamicVectorPointerValueId<B: ModuleBrand> {
    pointers: VectorValueId<PointerShape<SpaceDyn>, LenDyn, B>,
    access_type: TypeSlot,
}

impl<B: ModuleBrand> DynamicVectorPointerValueId<B> {
    /// Discard the access type, retaining the opaque pointer vector ID.
    #[inline]
    pub fn erase_schema(self) -> VectorValueId<PointerShape<SpaceDyn>, LenDyn, B> {
        self.pointers
    }
}

impl<'ctx, B: ModuleBrand> ViewIn<'ctx, B> for DynamicVectorPointerValueId<B> {
    type View<C: Capability> = DynamicVectorPointerValue<'ctx, B, C>;

    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        // The vector ID admits the owner and liveness. The schema slot was
        // admitted in this same owner and type slots are never reused.
        Ok(DynamicVectorPointerValue {
            pointers: self.pointers.resolve_checked(module)?,
            access_type: self.access_type,
        })
    }
}
