//! Memory access extents from LLVM's `Analysis/MemoryLocation.h`.

use core::marker::PhantomData;

use crate::error::BlockError;
use crate::module::AnalysisRevision;
use crate::{
    AddrSpace, Branded, ByteSize, Dyn, FunctionId, InstructionKind, InstructionView, IrError,
    IrResult, MemoryEffects, MetadataAttachmentKind, MetadataAttachmentSet, MetadataId, ModRefInfo,
    Module, ModuleBrand, ModuleView, PointerValue, PointerValueId, ReadOnly, SizedType, SpaceDyn,
    Type, Verified,
};

/// An access extent in bytes. The unbounded cases stay within the underlying object.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LocationExtent {
    /// Exact byte count, possibly scaled by the target's runtime vector scale.
    Exact(ByteSize),
    /// Upper bound on a fixed byte count.
    UpperBound(u64),
    /// Unknown extent starting at the pointer.
    AfterPointer,
    /// Unknown extent that may include bytes before or after the pointer.
    BeforeOrAfterPointer,
}

/// Canonical extent of a memory access.
///
/// Mirrors LLVM's `LocationSize` without its hash-table sentinels.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LocationSize(LocationExtent);

impl LocationSize {
    /// Largest magnitude that LLVM 22.1.4 represents without widening.
    const MAX_VALUE: u64 = (1_u64 << 62) - 5;

    /// Exact byte count, or an unknown forward extent when it exceeds LLVM's limit.
    pub const fn precise(bytes: ByteSize) -> Self {
        if bytes.known_min_value() > Self::MAX_VALUE {
            Self::after_pointer()
        } else {
            Self(LocationExtent::Exact(bytes))
        }
    }

    /// Fixed upper bound. Zero is exact, and scalable or oversized bounds widen.
    pub const fn upper_bound(bytes: ByteSize) -> Self {
        match bytes.fixed_value() {
            Some(0) => Self::precise(bytes),
            Some(bytes) if bytes <= Self::MAX_VALUE => Self(LocationExtent::UpperBound(bytes)),
            _ => Self::after_pointer(),
        }
    }

    /// Unknown extent from the pointer to the end of its underlying object.
    pub const fn after_pointer() -> Self {
        Self(LocationExtent::AfterPointer)
    }

    /// Unknown extent anywhere within the pointer's underlying object.
    pub const fn before_or_after_pointer() -> Self {
        Self(LocationExtent::BeforeOrAfterPointer)
    }

    /// The canonical extent.
    pub const fn extent(self) -> LocationExtent {
        self.0
    }

    /// Whether this extent is known to have zero bytes.
    /// Mirrors `LocationSize::isZero` in `Analysis/MemoryLocation.h`.
    pub const fn is_zero(self) -> bool {
        match self.0 {
            LocationExtent::Exact(bytes) => bytes.known_min_value() == 0,
            LocationExtent::UpperBound(bytes) => bytes == 0,
            LocationExtent::AfterPointer | LocationExtent::BeforeOrAfterPointer => false,
        }
    }

    /// An extent that encloses either of two possible accesses at the same pointer.
    pub fn union_with(self, other: Self) -> Self {
        use LocationExtent::{AfterPointer, BeforeOrAfterPointer, Exact, UpperBound};

        if self == other {
            return self;
        }
        let fixed_bound = |extent| match extent {
            Exact(size) => size.fixed_value(),
            UpperBound(bytes) => Some(bytes),
            AfterPointer | BeforeOrAfterPointer => None,
        };
        match (self.0, other.0) {
            (BeforeOrAfterPointer, _) | (_, BeforeOrAfterPointer) => {
                Self::before_or_after_pointer()
            }
            (left, right) => match (fixed_bound(left), fixed_bound(right)) {
                (Some(left), Some(right)) => Self::upper_bound(ByteSize::fixed(left.max(right))),
                _ => Self::after_pointer(),
            },
        }
    }
}

/// The five metadata roles in LLVM's `AAMDNodes`.
///
/// IDs name the original attachments. Their presence alone is no alias proof.
#[derive(Branded)]
pub struct AliasMetadata<B: ModuleBrand> {
    tbaa: Option<MetadataId<B>>,
    tbaa_struct: Option<MetadataId<B>>,
    alias_scope: Option<MetadataId<B>>,
    no_alias: Option<MetadataId<B>>,
    no_alias_addr_space: Option<MetadataId<B>>,
}

impl<B: ModuleBrand> AliasMetadata<B> {
    fn empty() -> Self {
        Self {
            tbaa: None,
            tbaa_struct: None,
            alias_scope: None,
            no_alias: None,
            no_alias_addr_space: None,
        }
    }

    fn from_attachments(attachments: &MetadataAttachmentSet<B>) -> Self {
        use MetadataAttachmentKind::{AliasScope, NoAlias, NoAliasAddrspace, Tbaa, TbaaStruct};

        Self {
            tbaa: attachments.get(&Tbaa),
            tbaa_struct: attachments.get(&TbaaStruct),
            alias_scope: attachments.get(&AliasScope),
            no_alias: attachments.get(&NoAlias),
            no_alias_addr_space: attachments.get(&NoAliasAddrspace),
        }
    }

    /// The `!tbaa` attachment.
    pub fn tbaa(&self) -> Option<MetadataId<B>> {
        self.tbaa
    }

    /// The `!tbaa.struct` attachment.
    pub fn tbaa_struct(&self) -> Option<MetadataId<B>> {
        self.tbaa_struct
    }

    /// The `!alias.scope` attachment.
    pub fn alias_scope(&self) -> Option<MetadataId<B>> {
        self.alias_scope
    }

    /// The `!noalias` attachment.
    pub fn no_alias(&self) -> Option<MetadataId<B>> {
        self.no_alias
    }

    /// The `!noalias.addrspace` attachment.
    pub fn no_alias_addr_space(&self) -> Option<MetadataId<B>> {
        self.no_alias_addr_space
    }
}

/// A single access observed in a verified module.
///
/// The borrow keeps the observation within the verified read. Independently
/// retained IDs and sizes describe what the query observed at that time.
#[derive(Branded)]
pub struct MemoryLocation<'read, A: AddrSpace, B: ModuleBrand> {
    function: FunctionId<Dyn, B>,
    pointer: PointerValueId<A, B>,
    size: LocationSize,
    alias_metadata: AliasMetadata<B>,
    read: PhantomData<&'read ()>,
}

impl<A: AddrSpace, B: ModuleBrand> MemoryLocation<'_, A, B> {
    pub(crate) fn without_alias_metadata(mut self) -> Self {
        self.alias_metadata = AliasMetadata::empty();
        self
    }

    pub(crate) fn function(&self) -> FunctionId<Dyn, B> {
        self.function
    }

    /// Pointer operand of the observed access.
    pub fn pointer(&self) -> PointerValueId<A, B> {
        self.pointer
    }

    /// Extent of the observed access.
    pub fn size(&self) -> LocationSize {
        self.size
    }

    /// Metadata attached to the observed instruction.
    pub fn alias_metadata(&self) -> &AliasMetadata<B> {
        &self.alias_metadata
    }
}

/// Read-only memory queries for an attached instruction in a verified module.
#[derive(Branded)]
pub struct MemoryInstruction<'read, B: ModuleBrand> {
    function: FunctionId<Dyn, B>,
    inst: InstructionView<'read, B, ReadOnly>,
}

struct SingleAccess<'read, B: ModuleBrand> {
    pointer: PointerValue<'read, SpaceDyn, B, ReadOnly>,
    access_type: Option<Type<'read, B, ReadOnly>>,
}

/// A read-only view admitted by verification for the duration of a read.
#[derive(Branded)]
pub struct VerifiedRead<'read, B: ModuleBrand> {
    module: ModuleView<'read, B>,
    revision: AnalysisRevision,
}

impl<'read, B: ModuleBrand> VerifiedRead<'read, B> {
    pub(crate) fn for_pass(module: ModuleView<'read, B>) -> IrResult<Self> {
        module.verify_for_pass()?;
        Ok(Self::new(module))
    }

    fn new(module: ModuleView<'read, B>) -> Self {
        // Fence the read when its evidence is lent. Attaching the premise
        // later must never stamp old observations with a newer IR key.
        Self {
            module,
            revision: module.analysis_revision(),
        }
    }

    pub(crate) fn revision(self) -> AnalysisRevision {
        self.revision
    }

    /// The module observed during this read.
    pub fn module(&self) -> ModuleView<'read, B> {
        self.module
    }

    /// Admit an attached instruction to this verified read.
    ///
    /// # Errors
    ///
    /// Returns [`IrError::ForeignValueId`] for a different owning module or
    /// [`IrError::InstructionHasNoParent`] for a detached instruction.
    /// A block outside a function is refused with [`BlockError::BlockNotInFunction`].
    pub fn memory_instruction(
        &self,
        inst: InstructionView<'read, B, ReadOnly>,
    ) -> IrResult<MemoryInstruction<'read, B>> {
        MemoryInstruction::admit(self.module, inst)
    }
}

impl<B: ModuleBrand> Module<B, Verified> {
    /// Lend the verified read of this module.
    pub fn verified_read(&self) -> VerifiedRead<'_, B> {
        VerifiedRead::new(self.as_view())
    }

    /// Admit an attached instruction from this verified module.
    ///
    /// Returns the same errors as [`VerifiedRead::memory_instruction`].
    pub fn memory_instruction<'read>(
        &'read self,
        inst: InstructionView<'read, B, ReadOnly>,
    ) -> IrResult<MemoryInstruction<'read, B>> {
        self.verified_read().memory_instruction(inst)
    }
}

impl<'read, B: ModuleBrand> MemoryInstruction<'read, B> {
    pub(crate) fn admit(
        module: ModuleView<'read, B>,
        inst: InstructionView<'read, B, ReadOnly>,
    ) -> IrResult<Self> {
        if module.id() != inst.module().id() {
            return Err(IrError::ForeignValueId);
        }
        if inst.parent_slot().is_none() {
            return Err(IrError::InstructionHasNoParent);
        }
        let function = inst
            .to_erased()
            .local_parent_function_id()
            .ok_or(BlockError::BlockNotInFunction)?;
        Ok(Self {
            function: FunctionId::from_raw(module.id(), function),
            inst,
        })
    }

    pub(crate) fn function(&self) -> FunctionId<Dyn, B> {
        self.function
    }

    pub(crate) fn instruction(&self) -> InstructionView<'read, B, ReadOnly> {
        self.inst
    }

    /// Whether the instruction may read or write memory anywhere.
    ///
    /// Includes LLVM's conservative answers for ordering and synchronization.
    /// Queries about a particular location require alias analysis.
    pub fn effects(&self) -> ModRefInfo {
        self.inst.memory_mod_ref()
    }

    /// Per-class effect bound for a call, invoke or callbr.
    ///
    /// A call with no applicable bound returns `Some(MemoryEffects::unknown())`.
    pub fn call_effects(&self) -> Option<MemoryEffects> {
        self.inst.call_memory_effects()
    }

    /// Byte extent of a single access, using the instruction's actual access
    /// type and the module's layout. A `va_arg` has an unknown forward extent.
    /// Returns `None` if this instruction has no single-access projection.
    pub fn single_access_size(&self) -> Option<LocationSize> {
        let access = self.single_access_operands()?;
        Some(self.access_size(access.access_type))
    }

    /// Project an access for the five cases in LLVM's `MemoryLocation::getOrNone`.
    ///
    /// A missing location places no bound on the instruction's memory effects.
    pub fn single_access_location(&self) -> Option<MemoryLocation<'read, SpaceDyn, B>> {
        let access = self.single_access_operands()?;
        Some(self.location_for_access(access.pointer, access.access_type))
    }

    fn single_access_operands(&self) -> Option<SingleAccess<'read, B>> {
        let (pointer, access_type) = match self.inst.kind()? {
            InstructionKind::Load(load) => (load.pointer(), Some(load.loaded_ty())),
            InstructionKind::Store(store) => (store.pointer(), Some(store.value_operand().ty())),
            InstructionKind::AtomicCmpXchg(cmpxchg) => {
                (cmpxchg.pointer(), Some(cmpxchg.compare_value().ty()))
            }
            InstructionKind::AtomicRmw(rmw) => (rmw.pointer(), Some(rmw.value_operand().ty())),
            InstructionKind::VaArg(va_arg) => (va_arg.pointer(), None),
            _ => return None,
        };
        Some(SingleAccess {
            pointer,
            access_type,
        })
    }

    fn access_size(&self, access_type: Option<Type<'read, B, ReadOnly>>) -> LocationSize {
        access_type
            .and_then(|ty| SizedType::try_from(ty).ok())
            .map_or_else(LocationSize::after_pointer, |ty| {
                LocationSize::precise(self.inst.module().data_layout().type_store_size(ty))
            })
    }

    pub(crate) fn location_for_access(
        &self,
        pointer: PointerValue<'read, SpaceDyn, B, ReadOnly>,
        access_type: Option<Type<'read, B, ReadOnly>>,
    ) -> MemoryLocation<'read, SpaceDyn, B> {
        MemoryLocation {
            function: self.function,
            pointer: pointer.id(),
            size: self.access_size(access_type),
            alias_metadata: AliasMetadata::from_attachments(&MetadataAttachmentSet::from_stored(
                &self.inst.metadata_stored(),
            )),
            read: PhantomData,
        }
    }
}
