//! Memory access extents from LLVM's `Analysis/MemoryLocation.h`.

use core::marker::PhantomData;

use crate::error::BlockError;
use crate::instruction::Classified::{Inst, Term};
use crate::instruction::InstructionKind::{AtomicCmpXchg, AtomicRmw, Call, Load, Store, VaArg};
use crate::instruction::TerminatorKind::{CallBr, Invoke};
use crate::module::AnalysisRevision;
use crate::value::ValueSlotAccess;
use crate::{
    AddrSpace, Branded, ByteSize, Dyn, DynamicPointerValue, FunctionId, InstructionView, IrError,
    IrResult, LoadInst, MemoryEffects, MetadataAttachmentKind, MetadataAttachmentSet, MetadataId,
    ModRefInfo, Module, ModuleBrand, ModuleView, PointerValue, PointerValueId, ReadOnly, SizedType,
    SpaceDyn, StoreInst, Unterminated, Verified,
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

pub(super) struct SizedAccess<'read, B: ModuleBrand> {
    pointer: PointerValue<'read, SpaceDyn, B, ReadOnly>,
    ty: SizedType<'read, B, ReadOnly>,
}

impl<'read, B: ModuleBrand> SizedAccess<'read, B> {
    pub(super) fn pointer(&self) -> PointerValue<'read, SpaceDyn, B, ReadOnly> {
        self.pointer
    }

    pub(super) fn ty(&self) -> SizedType<'read, B, ReadOnly> {
        self.ty
    }
}

pub(super) enum MemoryOperation<'read, B: ModuleBrand> {
    Load(SizedAccess<'read, B>),
    Store(SizedAccess<'read, B>),
    Atomic(SizedAccess<'read, B>),
    VaArg(PointerValue<'read, SpaceDyn, B, ReadOnly>),
    Call,
    Other,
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
    /// Also refuses a retired instruction or parent, an interrupted owner,
    /// or a block outside a function with [`BlockError::BlockNotInFunction`].
    pub fn memory_instruction(
        &self,
        inst: InstructionView<'read, B, ReadOnly>,
    ) -> IrResult<MemoryInstruction<'read, B>> {
        MemoryInstruction::admit_in_verified_module(self.module, inst)
    }

    /// Project the physical access schema of this classified load's address.
    /// The schema describes this access and retains its exact LLVM type and
    /// address space. The IR supplies no nominal field interpretation.
    ///
    /// Returns the same admission errors as [`Self::memory_instruction`].
    pub fn load_address(
        &self,
        load: LoadInst<'read, B, ReadOnly>,
    ) -> IrResult<DynamicPointerValue<'read, SpaceDyn, B, ReadOnly>> {
        self.memory_instruction(load.as_view())?;
        Ok(DynamicPointerValue::new_admitted(
            load.pointer(),
            load.loaded_ty(),
            None,
        ))
    }

    /// Project the physical access schema of this classified store's address.
    /// Successful admission retains the exact stored type and address space.
    ///
    /// Returns the same admission errors as [`Self::memory_instruction`].
    pub fn store_address(
        &self,
        store: StoreInst<'read, B, ReadOnly>,
    ) -> IrResult<DynamicPointerValue<'read, SpaceDyn, B, ReadOnly>> {
        self.memory_instruction(store.as_view())?;
        Ok(DynamicPointerValue::new_admitted(
            store.pointer(),
            store.value_operand().ty(),
            None,
        ))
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
    pub(super) fn admit_in_verified_module(
        module: ModuleView<'read, B>,
        inst: InstructionView<'read, B, ReadOnly>,
    ) -> IrResult<Self> {
        let slot = inst.slot_in(module.id())?;
        let parent = inst
            .stored_parent()
            .ok_or(IrError::InstructionHasNoParent)?;
        let block = module.resolve(parent)?.to_block::<Unterminated>();
        if !block.holds_instruction(slot) {
            return Err(IrError::InstructionHasNoParent);
        }
        let function = block
            .stored_parent_function()
            .ok_or(BlockError::BlockNotInFunction)?;
        if !function
            .data()
            .basic_blocks
            .borrow()
            .contains(block.slot_trusting_same_module())
        {
            return Err(BlockError::BlockNotInFunction.into());
        }
        Ok(Self::in_verified_function(function.id(), inst))
    }

    /// The caller obtained this instruction from the verified function's body.
    pub(super) fn in_verified_function(
        function: FunctionId<Dyn, B>,
        inst: InstructionView<'read, B, ReadOnly>,
    ) -> Self {
        Self { function, inst }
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
        match self.operation() {
            MemoryOperation::Load(access)
            | MemoryOperation::Store(access)
            | MemoryOperation::Atomic(access) => Some(self.sized_access_size(access.ty)),
            MemoryOperation::VaArg(_) => Some(LocationSize::after_pointer()),
            MemoryOperation::Call | MemoryOperation::Other => None,
        }
    }

    /// Project an access for the five cases in LLVM's `MemoryLocation::getOrNone`.
    ///
    /// A missing location places no bound on the instruction's memory effects.
    pub fn single_access_location(&self) -> Option<MemoryLocation<'read, SpaceDyn, B>> {
        match self.operation() {
            MemoryOperation::Load(access)
            | MemoryOperation::Store(access)
            | MemoryOperation::Atomic(access) => Some(self.location_for_sized_access(access)),
            MemoryOperation::VaArg(pointer) => {
                Some(self.location(pointer, LocationSize::after_pointer()))
            }
            MemoryOperation::Call | MemoryOperation::Other => None,
        }
    }

    pub(super) fn operation(&self) -> MemoryOperation<'read, B> {
        // Verification checks sizedness of these exact access types. The
        // admitted instruction is still attached to that verified body.
        let sized_access = |pointer, ty| SizedAccess {
            pointer,
            ty: SizedType::from_admitted(ty),
        };
        match self.inst.classify() {
            Inst(Load(load)) => {
                MemoryOperation::Load(sized_access(load.pointer(), load.loaded_ty()))
            }
            Inst(Store(store)) => {
                MemoryOperation::Store(sized_access(store.pointer(), store.value_operand().ty()))
            }
            Inst(AtomicCmpXchg(exchange)) => {
                MemoryOperation::Atomic(sized_access(exchange.pointer(), exchange.access_type()))
            }
            Inst(AtomicRmw(rmw)) => {
                MemoryOperation::Atomic(sized_access(rmw.pointer(), rmw.value_operand().ty()))
            }
            Inst(VaArg(va_arg)) => MemoryOperation::VaArg(va_arg.pointer()),
            Inst(Call(_)) | Term(Invoke(_) | CallBr(_)) => MemoryOperation::Call,
            _ => MemoryOperation::Other,
        }
    }

    fn sized_access_size(&self, ty: SizedType<'read, B, ReadOnly>) -> LocationSize {
        LocationSize::precise(self.inst.module().data_layout().type_store_size(ty))
    }

    pub(super) fn location_for_sized_access(
        &self,
        access: SizedAccess<'read, B>,
    ) -> MemoryLocation<'read, SpaceDyn, B> {
        self.location(access.pointer, self.sized_access_size(access.ty))
    }

    fn location(
        &self,
        pointer: PointerValue<'read, SpaceDyn, B, ReadOnly>,
        size: LocationSize,
    ) -> MemoryLocation<'read, SpaceDyn, B> {
        MemoryLocation {
            function: self.function,
            pointer: pointer.id(),
            size,
            alias_metadata: AliasMetadata::from_attachments(&MetadataAttachmentSet::from_stored(
                &self.inst.metadata_stored(),
            )),
            read: PhantomData,
        }
    }
}
