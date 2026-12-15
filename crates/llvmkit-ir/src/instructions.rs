//! Per-opcode instruction handles. Mirrors a slice of
//! `llvm/include/llvm/IR/Instructions.h`.
//!
//! Each handle is a thin view onto an attached instruction in some basic
//! block. Internally it stores the `(ValueSlot, ModuleRef, TypeSlot)` triple ---
//! the same shape `Value` uses --- so it does not depend on
//! [`Instruction`]'s `!Copy` lifecycle handle. Copyable handles expose
//! [`InstructionView`] for read-only rediscovery;
//! lifecycle mutation requires a builder-produced instruction or
//! [`BlockCursor`](crate::iter::BlockCursor).
//!
//! Markers on an admitted instruction carry the shape its operand and
//! result accessors project, including when a typed ID is resolved.

use crate::Branded;
use core::fmt;
use core::iter::FusedIterator;
use core::num::NonZeroU32;

use super::addr_space::AddrSpace;
use super::atomicrmw_binop::AtomicRmwBinOp;
use super::basic_block::{BasicBlockLabel, IntoBasicBlockLabel, require_no_block_parameters};
use super::calling_conv::CallingConv;
use super::capability::{CanMutate, Capability, CapabilityOf, Mutable};
use super::data_layout::DataLayout;
use super::derived_types::FunctionType;
use super::float_kind::FloatKind;
use super::floating_shape::{FloatingShape, FloatingShapeAt};
use super::{IrError, IrResult};
use crate::support::alignment::Align;
use crate::support::atomic_ordering::{
    AtomicLoadOrdering, AtomicRmwOrdering, AtomicStoreOrdering, CmpXchgFailureOrdering,
    CmpXchgSuccessOrdering, FenceOrdering,
};
// Only the crate-internal raw-phi authoring surface lifts through these, and
// that surface is `#[cfg(test)]` — block arguments are the public way to
// author a phi. See `docs/design/phi-type-guarantees-design.md`, slice 7.
use super::attributes::{AttrKind, AttributeStorage};
#[cfg(test)]
use super::float_kind::IntoFloatValue;
use super::float_kind::{Bfloat, FloatDyn, Fp128, Half, PpcFp128, X86Fp80};
use super::fmf::FastMathFlags;
use super::function::FunctionValue;
use super::function_signature::{FunctionReturn, token::ValidatedCallResult};
use super::gep_no_wrap_flags::GepNoWrapFlags;
use super::instr_types::ShuffleMaskElem;
use super::instr_types::TailCallKind;
use super::instr_types::{
    AllocaInstData, AtomicCmpXchgInstData, AtomicRmwInstData, CallBrInstData, CallInstData,
    CatchPadInstData, CatchReturnInstData, CatchSwitchInstData, CleanupPadInstData,
    CleanupReturnInstData, ExtractElementInstData, ExtractValueInstData, FenceInstData,
    FnegInstData, FreezeInstData, GepInstData, IndirectBrInstData, InsertElementInstData,
    InsertValueInstData, InvokeInstData, LandingPadInstData, LoadInstData, ResumeInstData,
    SelectInstData, ShuffleVectorInstData, StoreInstData, SwitchInstData, VaArgInstData,
};
use super::instr_types::{
    BinaryOpData, BinaryOpcode, BranchInstData, BranchKind, CastOpData, CastOpcode,
    LandingPadClauseKind, PhiData, ReturnOpData,
};
use super::instr_types::{
    CallAttributeData, CallSiteParts, OperandBundleDef, OperandBundleTag, OperandBundleUse,
    PreparedCall,
};
use super::instr_types::{call_site_has_function_attribute, called_function};
use super::instruction::state::Detached as InstructionDetached;
use super::instruction::{
    Instruction, InstructionKindData, InstructionView, create_detached_instruction,
};
use super::int_width::{IntDyn, IntWidth, IntoIntValue, StaticIntWidth};
use super::ir_builder::{
    CallSiteConfig, ErasedCallOperands, admit_erased_call_operands, store_operand_bundles,
};
use super::marker::{Dyn, Ptr, ReturnMarker};
use super::module::{ModuleBrand, ModuleRef, PublicationAuthority};
use super::publication_cell::PublicationCell;
use super::sync_scope::SyncScope;
use super::term_open_state::{Closed as TermClosed, Open as TermOpen, TermOpenState};
use super::r#type::{ElementCount, Type, TypeData, TypeSlot, TypeSlotAccess};
#[cfg(test)]
use super::value::IntoPointerValue;
use super::value::{
    FloatValue, IntValue, IntoErasedValue, IsValue, PointerValue, StructValue, Value, ValueData,
    ValueKindData, ValueSlot, ValueSlotAccess, ValueUse, VectorValue,
};
use super::value_id::{
    AllocaInstId, AtomicCmpXchgInstId, AtomicRmwInstId, BlockId, CallInstId, FnegId, FpPhiInstId,
    FreezeInstId, OtherPhiInstId, PhiInstId, PointerPhiInstId, PointerValueId, TypedCallInstId,
    VaArgInstId, VectorValueId,
};
use crate::analysis::value_tracking::pointer_analysis::gep_has_all_zero_indices;
use crate::integer_binary::{
    InstructionSeal, ProducesValue, SameOperands, ScalarOrVector, VectorShape,
};
use crate::{BuilderError, LenDyn, PointerShape, SpaceDyn};

pub use super::comparison::{Cmp, FcmpInst, IcmpInst};
pub use crate::integer_binary::{
    AddInst, AndInst, AshrInst, FaddInst, FdivInst, FmulInst, FremInst, FsubInst, LshrInst,
    MulInst, OrInst, SdivInst, ShlInst, SremInst, SubInst, UdivInst, UremInst, XorInst,
};

/// Grouped view over any binary operator (`add`..`frem`). Lets a pass read
/// the same-type operand pair and opcode without matching each opcode —
/// mirrors matching LLVM's `BinaryOperator` base then reading
/// `getOpcode()`. Obtain one via
/// [`InstructionKind::as_binary_op`](crate::InstructionKind::as_binary_op).
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct BinaryOp<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    pub(super) opcode: BinaryOpcode,
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> BinaryOp<'ctx, B, C> {
    pub(super) fn from_value(v: Value<'ctx, B, C>, opcode: BinaryOpcode) -> Self {
        Self {
            // Internal: a re-wrap that keeps `v`'s own module.
            id: v.slot_trusting_same_module(),
            module: v.module,
            ty: v.ty().slot_trusting_same_module(),
            opcode,
        }
    }

    fn payload(&self) -> &'ctx BinaryOpData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Add(b)
                | InstructionKindData::Sub(b)
                | InstructionKindData::Mul(b)
                | InstructionKindData::Udiv(b)
                | InstructionKindData::Sdiv(b)
                | InstructionKindData::Urem(b)
                | InstructionKindData::Srem(b)
                | InstructionKindData::Shl(b)
                | InstructionKindData::Lshr(b)
                | InstructionKindData::Ashr(b)
                | InstructionKindData::And(b)
                | InstructionKindData::Or(b)
                | InstructionKindData::Xor(b)
                | InstructionKindData::Fadd(b)
                | InstructionKindData::Fsub(b)
                | InstructionKindData::Fmul(b)
                | InstructionKindData::Fdiv(b)
                | InstructionKindData::Frem(b) => b,
                _ => unreachable!("BinaryOp invariant: kind is a binary operator"),
            },
            _ => unreachable!("BinaryOp invariant: kind is Instruction"),
        }
    }

    /// The binary opcode.
    #[inline]
    pub const fn opcode(self) -> BinaryOpcode {
        self.opcode
    }
    /// Explicitly erase the shape markers while retaining the operands'
    /// exact runtime type relationship.
    pub fn erased_operands(self) -> SameOperands<Value<'ctx, B, C>> {
        let payload = self.payload();
        SameOperands::from_admitted(
            Value::from_parts(payload.lhs.get(), self.module, self.ty),
            Value::from_parts(payload.rhs.get(), self.module, self.ty),
        )
    }
    /// Whether operands may be swapped without changing the result.
    #[inline]
    pub fn is_commutative(self) -> bool {
        self.opcode.is_commutative()
    }
    /// Read-only erased instruction view.
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }
    /// Widen to the erased [`Value`] handle (the result). The handle is
    /// `Copy`, so it stays usable afterwards.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }
}

/// Common scaffolding used by every non-macro handle.
macro_rules! decl_handle_scaffold {
    ($name:ident) => {
        impl<B: ModuleBrand, C: Capability> CapabilityOf for $name<'_, B, C> {
            type Capability = C;
        }

        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> $name<'ctx, B, C> {
            #[inline]
            pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot) -> Self
            where
                M: Into<ModuleRef<'ctx, B, C>>,
            {
                Self {
                    id,
                    module: module.into(),
                    ty,
                }
            }

            /// Read-only erased instruction view for this opcode handle.
            #[inline]
            pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
                InstructionView::from_parts(self.id, self.module)
            }

            /// Widen to the erased [`Value`] handle. The handle is `Copy`,
            /// so it stays usable afterwards.
            #[inline]
            pub fn to_erased(self) -> Value<'ctx, B, C> {
                Value::from_parts(self.id, self.module, self.ty)
            }
        }
    };
}

/// Give a marker-free opcode handle the two id accessors every handle in the
/// crate shares (0.0.4): `.id()` mints the storable, module-tagged
/// instruction id its builder hands back — so a handle recovered through
/// [`Module::resolve`](crate::Module::resolve) or an [`InstructionKind`] match can go
/// back into a side table — and `.slot()` is the bare arena index.
///
/// Only opcodes with a dedicated id type appear here; the rest reach an id
/// through `to_erased().id()`, which is the honest spelling for a handle whose
/// only storable identity is its result value.
macro_rules! decl_instruction_id_accessors {
    ($( $name:ident => $id:ident ),+ $(,)?) => { $(
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> $name<'ctx, B, C> {
            #[doc = concat!(
                "Storable, module-tagged [`", stringify!($id), "`](crate::",
                stringify!($id), ") for this instruction."
            )]
            #[inline]
            pub fn id(&self) -> $id<B> {
                $id::from_raw(self.module.id(), self.id)
            }
        }
    )+ };
}

decl_instruction_id_accessors!(
    AllocaInst => AllocaInstId,
    FreezeInst => FreezeInstId,
    VaArgInst => VaArgInstId,
    AtomicRmwInst => AtomicRmwInstId,
    AtomicCmpXchgInst => AtomicCmpXchgInstId,
);

// The capability of every handle declared outside the two scaffolding macros
// (each macro implements it for its own), readable at the type level (D8).
impl<B: ModuleBrand, C: Capability> CapabilityOf for BinaryOp<'_, B, C> {
    type Capability = C;
}
impl<B: ModuleBrand, C: Capability> CapabilityOf for Callee<'_, B, C> {
    type Capability = C;
}
impl<R: ReturnMarker, B: ModuleBrand, C: Capability> CapabilityOf for CallInst<'_, R, B, C> {
    type Capability = C;
}
impl<W: IntWidth, B: ModuleBrand, C: Capability> CapabilityOf for PhiInst<'_, W, B, C> {
    type Capability = C;
}
impl<K: FloatKind, B: ModuleBrand, C: Capability> CapabilityOf for FpPhiInst<'_, K, B, C> {
    type Capability = C;
}
impl<A: AddrSpace, B: ModuleBrand, C: Capability> CapabilityOf for PointerPhiInst<'_, A, B, C> {
    type Capability = C;
}
impl<P: TermOpenState, B: ModuleBrand, W: IntWidth, C: Capability> CapabilityOf
    for SwitchInst<'_, P, B, W, C>
{
    type Capability = C;
}
impl<P: TermOpenState, B: ModuleBrand, C: Capability> CapabilityOf for IndirectBrInst<'_, P, B, C> {
    type Capability = C;
}
impl<R: ReturnMarker, B: ModuleBrand, C: Capability> CapabilityOf for InvokeInst<'_, R, B, C> {
    type Capability = C;
}
impl<P: TermOpenState, B: ModuleBrand, C: Capability> CapabilityOf for LandingPadInst<'_, P, B, C> {
    type Capability = C;
}
impl<P: TermOpenState, B: ModuleBrand, C: Capability> CapabilityOf
    for CatchSwitchInst<'_, P, B, C>
{
    type Capability = C;
}

/// `alloca` stack-slot allocation. Mirrors `AllocaInst`
/// (`Instructions.h`).
#[derive(Branded)]
pub struct AllocaInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(AllocaInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> AllocaInst<'ctx, B, C> {
    fn payload(self) -> &'ctx AllocaInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Alloca(a) => a,
                _ => unreachable!("AllocaInst invariant: kind is Alloca"),
            },
            _ => unreachable!("AllocaInst invariant: kind is Instruction"),
        }
    }
    /// Allocated element type.
    pub fn allocated_type(self) -> Type<'ctx, B, C> {
        Type::new(self.payload().allocated_ty, self.module)
    }
    /// The explicitly supplied scalar element count. Its exact integer
    /// width is available through the operand's type. When the count is
    /// omitted the instruction allocates one element without storing a use.
    pub fn array_size(self) -> Option<IntValue<'ctx, IntDyn, B, C>> {
        let id = self.payload().num_elements.get()?;
        let data = self.module.value_data(id);
        Some(IntValue::from_value_unchecked(Value::from_parts(
            id,
            self.module,
            data.ty,
        )))
    }

    /// The scalar pointer produced by this instruction, including its exact
    /// runtime address space.
    #[inline]
    pub fn result(self) -> PointerValue<'ctx, SpaceDyn, B, C> {
        PointerValue::from_value_unchecked(self.to_erased())
    }

    /// Explicit alignment, if any.
    pub fn align(self) -> Option<Align> {
        self.payload().align.align()
    }
    /// Address space of the result pointer.
    pub fn addr_space(self) -> crate::AddressSpace {
        self.payload().addr_space
    }
    /// `true` when this allocation carries the `inalloca` marker. Mirrors
    /// `AllocaInst::isUsedWithInAlloca` in `Instructions.h`.
    pub fn is_inalloca(self) -> bool {
        self.payload().flags.is_inalloca()
    }
    /// `true` when this allocation carries the `swifterror` marker. Mirrors
    /// `AllocaInst::isSwiftError` in `Instructions.h`.
    pub fn is_swifterror(self) -> bool {
        self.payload().flags.is_swifterror()
    }
}

impl<B: ModuleBrand, C: Capability> InstructionSeal for AllocaInst<'_, B, C> {}

impl<'ctx, B: ModuleBrand, C: Capability> ProducesValue for AllocaInst<'ctx, B, C> {
    type ResultValue = PointerValue<'ctx, SpaceDyn, B, C>;

    #[inline]
    fn result(self) -> Self::ResultValue {
        self.result()
    }
}

/// `load` instruction. Mirrors `LoadInst` (`Instructions.h`).
#[derive(Branded)]
pub struct LoadInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(LoadInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> LoadInst<'ctx, B, C> {
    fn payload(self) -> &'ctx LoadInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Load(l) => l,
                _ => unreachable!("LoadInst invariant: kind is Load"),
            },
            _ => unreachable!("LoadInst invariant: kind is Instruction"),
        }
    }
    /// The loaded type (the instruction's result type).
    #[inline]
    pub fn loaded_ty(self) -> Type<'ctx, B, C> {
        Type::new(self.ty, self.module)
    }
    /// Pointer operand. Statically a pointer for this opcode, so returned
    /// as [`PointerValue`] rather than the erased [`Value`].
    pub fn pointer(self) -> PointerValue<'ctx, crate::SpaceDyn, B, C> {
        let id = self.payload().ptr.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        PointerValue::from_value_unchecked(Value::from_parts(id, self.module, data.ty))
    }
    pub fn align(self) -> Option<Align> {
        self.payload().align.align()
    }
    pub fn is_volatile(self) -> bool {
        self.payload().volatile
    }
    /// Atomic ordering on this load, or `None` if it is non-atomic.
    pub fn ordering(self) -> Option<AtomicLoadOrdering> {
        self.payload().ordering
    }
    /// Synchronization scope on this load. Mirrors
    /// `LoadInst::getSyncScopeID` in `Instructions.h`.
    pub fn sync_scope(self) -> SyncScope {
        self.payload().sync_scope.clone()
    }
    /// `true` when this load carries an atomic ordering. Mirrors
    /// `LoadInst::isAtomic` in `Instructions.h`.
    pub fn is_atomic(self) -> bool {
        self.payload().is_atomic()
    }
    /// `true` when this load has no memory-ordering side effects
    /// (non-volatile and non-atomic or `unordered`). Mirrors
    /// `LoadInst::isUnordered` in `Instructions.h`.
    pub fn is_unordered(self) -> bool {
        self.payload().is_unordered()
    }
}

/// `store` instruction. Mirrors `StoreInst` (`Instructions.h`).
#[derive(Branded)]
pub struct StoreInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(StoreInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> StoreInst<'ctx, B, C> {
    fn payload(self) -> &'ctx StoreInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Store(s) => s,
                _ => unreachable!("StoreInst invariant: kind is Store"),
            },
            _ => unreachable!("StoreInst invariant: kind is Instruction"),
        }
    }
    pub fn value_operand(self) -> Value<'ctx, B, C> {
        let id = self.payload().value.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    /// Pointer operand. Statically a pointer for this opcode, so returned
    /// as [`PointerValue`] rather than the erased [`Value`].
    pub fn pointer(self) -> PointerValue<'ctx, crate::SpaceDyn, B, C> {
        let id = self.payload().ptr.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        PointerValue::from_value_unchecked(Value::from_parts(id, self.module, data.ty))
    }
    pub fn align(self) -> Option<Align> {
        self.payload().align.align()
    }
    pub fn is_volatile(self) -> bool {
        self.payload().volatile
    }
    /// Atomic ordering on this store, or `None` if it is non-atomic.
    pub fn ordering(self) -> Option<AtomicStoreOrdering> {
        self.payload().ordering
    }
    /// Synchronization scope on this store. Mirrors
    /// `StoreInst::getSyncScopeID` in `Instructions.h`.
    pub fn sync_scope(self) -> SyncScope {
        self.payload().sync_scope.clone()
    }
    /// `true` when this store carries an atomic ordering. Mirrors
    /// `StoreInst::isAtomic` in `Instructions.h`.
    pub fn is_atomic(self) -> bool {
        self.payload().is_atomic()
    }
    /// Whether this store is non-volatile and either non-atomic or
    /// unordered. Mirrors `StoreInst::isUnordered` in `Instructions.h`.
    pub fn is_unordered(self) -> bool {
        self.payload().is_unordered()
    }
}

/// A GEP's scalar pointer or vector of pointers, with exact runtime shape.
pub type GepPointer<'ctx, B, C = Mutable> = ScalarOrVector<
    PointerValue<'ctx, SpaceDyn, B, C>,
    VectorValue<'ctx, PointerShape<SpaceDyn>, LenDyn, B, C>,
>;

/// Owned identity of a GEP's scalar pointer or vector of pointers.
pub type GepPointerId<B> =
    ScalarOrVector<PointerValueId<SpaceDyn, B>, VectorValueId<PointerShape<SpaceDyn>, LenDyn, B>>;

impl<'ctx, B: ModuleBrand, C: Capability> TryFrom<Value<'ctx, B, C>> for GepPointer<'ctx, B, C> {
    type Error = IrError;

    fn try_from(value: Value<'ctx, B, C>) -> IrResult<Self> {
        if !value.ty().is_ptr_or_ptr_vector() {
            return Err(BuilderError::GepNonPointerBase.into());
        }
        Ok(Self::from_admitted_pointer(value))
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> GepPointer<'ctx, B, C> {
    /// Keep the scalar or vector representation in an owned ID.
    pub fn id(self) -> GepPointerId<B> {
        match self {
            Self::Scalar(value) => ScalarOrVector::Scalar(value.id()),
            Self::Vector(value) => ScalarOrVector::Vector(value.id()),
        }
    }

    pub(crate) fn from_admitted_pointer(value: Value<'ctx, B, C>) -> Self {
        if value.ty().is_vector() {
            Self::Vector(VectorValue::from_value_unchecked(value))
        } else {
            Self::Scalar(PointerValue::from_value_unchecked(value))
        }
    }
}

/// A GEP index with its exact scalar or vector integer shape.
pub type GepIndex<'ctx, B, C = Mutable> =
    ScalarOrVector<IntValue<'ctx, IntDyn, B, C>, VectorValue<'ctx, IntDyn, LenDyn, B, C>>;

impl<'ctx, B: ModuleBrand, C: Capability> TryFrom<Value<'ctx, B, C>> for GepIndex<'ctx, B, C> {
    type Error = IrError;

    fn try_from(value: Value<'ctx, B, C>) -> IrResult<Self> {
        if !value.ty().is_int_or_int_vector() {
            return Err(BuilderError::GepNonIntegerIndex.into());
        }
        Ok(Self::from_admitted_index(value))
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> GepIndex<'ctx, B, C> {
    fn from_admitted_index(value: Value<'ctx, B, C>) -> Self {
        if value.ty().is_vector() {
            Self::Vector(VectorValue::from_value_unchecked(value))
        } else {
            Self::Scalar(IntValue::from_value_unchecked(value))
        }
    }
}

/// `getelementptr` instruction. Mirrors `GetElementPtrInst`
/// (`Instructions.h`).
#[derive(Branded)]
pub struct GepInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(GepInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> GepInst<'ctx, B, C> {
    fn payload(self) -> &'ctx GepInstData {
        Self::gep_payload(self.module.module().context().value_data(self.id))
    }

    fn gep_payload(data: &'ctx crate::value::ValueData) -> &'ctx GepInstData {
        match &data.kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Gep(g) => g,
                _ => unreachable!("GepInst invariant: kind is GEP"),
            },
            _ => unreachable!("GepInst invariant: kind is Instruction"),
        }
    }
    /// Source-element type (the second operand of `getelementptr`).
    pub fn source_element_type(self) -> Type<'ctx, B, C> {
        Type::new(self.payload().source_ty, self.module)
    }
    /// The exact LLVM element type selected by the current indexing path.
    ///
    /// The projection describes the structural path at the time of this
    /// call. Nominal schema, allocation bounds and memory-operation
    /// eligibility require independent evidence.
    ///
    /// # Errors
    ///
    /// A retired instruction, interrupted publication or currently invalid
    /// path is refused. Edits to the noninitial indices can change the
    /// projection while keeping the result pointer's type and identity.
    pub fn indexed_element_type(self) -> IrResult<Type<'ctx, B, C>> {
        let data = self.module.live_value_data(self.id)?;
        let indexed = Self::gep_payload(data)
            .indexed_element(self.module.module())
            .ok_or(IrError::GepInvalidIndices)?;
        Ok(Type::new(indexed, self.module))
    }

    /// The scalar pointer or pointer vector used as the base.
    pub fn pointer(self) -> GepPointer<'ctx, B, C> {
        let id = self.payload().ptr.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        GepPointer::from_admitted_pointer(Value::from_parts(id, self.module, data.ty))
    }

    /// The pointer result with its address space and exact scalar or vector shape.
    pub fn result(self) -> GepPointer<'ctx, B, C> {
        GepPointer::from_admitted_pointer(self.to_erased())
    }

    /// The indexing path in operand order, preserving each index's shape.
    pub fn indices(
        self,
    ) -> impl ExactSizeIterator<Item = GepIndex<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let module = self.module.module();
        let ids: Vec<ValueSlot> = self.payload().indices.iter().map(|c| c.get()).collect();
        ids.into_iter().map(move |id| {
            let data = module.context().value_data(id);
            GepIndex::from_admitted_index(Value::from_parts(id, self.module, data.ty))
        })
    }
    /// Whether each GEP index is a scalar integer constant equal to zero.
    /// Mirrors `GetElementPtrInst::hasAllZeroIndices` in `Instructions.cpp`.
    pub fn has_all_zero_indices(self) -> bool {
        gep_has_all_zero_indices(self.to_erased(), self.payload())
    }
    pub fn flags(self) -> GepNoWrapFlags {
        self.payload().flags
    }
}

impl<B: ModuleBrand, C: Capability> InstructionSeal for GepInst<'_, B, C> {}

impl<'ctx, B: ModuleBrand, C: Capability> ProducesValue for GepInst<'ctx, B, C> {
    type ResultValue = GepPointer<'ctx, B, C>;

    fn result(self) -> Self::ResultValue {
        self.result()
    }
}

/// The called operand classified against the call-site signature.
/// Returned by [`CallInst::classify_callee`], at the call's capability.
#[derive(Branded)]
pub enum Callee<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    /// A direct call to a known function global.
    Direct(FunctionValue<'ctx, Dyn, B, C>),
    /// The operand names a function with a different signature from the call.
    SignatureMismatch(FunctionValue<'ctx, Dyn, B, C>),
    /// An indirect call through a function pointer.
    Indirect(PointerValue<'ctx, crate::SpaceDyn, B, C>),
}

/// `call` instruction. Mirrors `CallInst` (`Instructions.h`).
///
/// The `R: ReturnMarker` parameter (default [`crate::Dyn`]) propagates
/// the callee's return shape, so a typed [`crate::IrBuilder::call_dyn`] for an `i32`
/// callee returns `CallInst<'ctx, i32>` and exposes a typed
/// `return_int_value()` accessor without a runtime
/// [`crate::IrError::TypeMismatch`].
#[derive(Branded)]
#[branded(Debug)]
pub struct CallInst<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    _r: core::marker::PhantomData<R>,
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Clone for CallInst<'ctx, R, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Copy for CallInst<'ctx, R, B, C> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> PartialEq for CallInst<'ctx, R, B, C> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Eq for CallInst<'ctx, R, B, C> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> core::hash::Hash
    for CallInst<'ctx, R, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> CallInst<'ctx, R, B, C> {
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            _r: core::marker::PhantomData,
        }
    }

    /// Read-only erased instruction view for this call.
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle. The handle is `Copy`, so it
    /// stays usable afterwards.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// The unchecked door for this handle: its arena slot, for a read that
    /// stays inside its own module. No public route hands out the bare slot;
    /// [`id`](Self::id) is the storable, module-tagged id.
    #[inline]
    pub(crate) fn slot_trusting_same_module(&self) -> ValueSlot {
        self.id
    }

    /// Storable, module-tagged [`CallInstId<R>`](crate::CallInstId) for this
    /// call — the id its builder handed back, re-mintable from a handle
    /// recovered through [`Module::resolve`](crate::Module::resolve) or an
    /// [`InstructionKind`](crate::InstructionKind) match, so a rediscovered call
    /// can go back into a
    /// side table.
    #[inline]
    pub fn id(&self) -> CallInstId<R, B> {
        CallInstId::from_raw(self.module.id(), self.id)
    }

    /// Re-tag the return marker. Crate-internal: only [`call_dyn`]
    /// flows the typed marker; [`as_dyn`] erases it.
    #[inline]
    pub(super) fn retag<R2: ReturnMarker>(self) -> CallInst<'ctx, R2, B, C> {
        CallInst {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _r: core::marker::PhantomData,
        }
    }

    /// Erase the return marker. Useful for storage / printing helpers
    /// that don't want to be generic in `R`.
    #[inline]
    pub fn as_dyn(self) -> CallInst<'ctx, Dyn, B, C> {
        self.retag::<Dyn>()
    }

    fn payload(self) -> &'ctx CallInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Call(c) => c,
                _ => unreachable!("CallInst invariant: kind is Call"),
            },
            _ => unreachable!("CallInst invariant: kind is Instruction"),
        }
    }
    /// The called operand, erased to [`Value`] (a function global for a
    /// direct call, a function pointer for an indirect one). Use
    /// [`Self::classify_callee`] to recover which.
    pub fn callee(self) -> Value<'ctx, B, C> {
        let id = self.payload().callee.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }

    /// Function-type of the call (`FunctionType<'ctx, B, C>`).
    pub fn function_type(self) -> FunctionType<'ctx, B, C> {
        FunctionType::new(self.payload().fn_ty, self.module)
    }
    pub fn args(
        self,
    ) -> impl ExactSizeIterator<Item = Value<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let module = self.module.module();
        let ids: Vec<ValueSlot> = self.payload().args.iter().map(|c| c.get()).collect();
        ids.into_iter().map(move |id| {
            let data = module.context().value_data(id);
            Value::from_parts(id, self.module, data.ty)
        })
    }
    pub fn calling_conv(self) -> CallingConv {
        self.payload().calling_conv
    }
    pub fn tail_call_kind(self) -> TailCallKind {
        self.payload().tail_kind.get()
    }
    /// Whether this call, or the function it calls, has the function
    /// attribute `kind`. Mirrors `CallBase::hasFnAttr(Attribute::AttrKind)`:
    /// the call's own attributes first — its `#N` groups included, which
    /// upstream's parser has already merged — then
    /// `CallBase::hasFnAttrOnCalledFunction`, the attributes of a callee that
    /// is a function.
    ///
    /// Upstream asserts `Kind != Attribute::NoBuiltin`, pointing a caller at
    /// `isNoBuiltin`. llvmkit does not port the crash: asked about `nobuiltin`
    /// it answers the same two lookups, which is what `isNoBuiltin`'s first
    /// half (`hasFnAttrImpl(Attribute::NoBuiltin)`) reads.
    pub fn has_fn_attr(self, kind: AttrKind) -> bool {
        let payload = self.payload();
        call_site_has_function_attribute(
            self.module,
            payload.callee.get(),
            self.module.call_attributes(payload.attrs.get()),
            kind,
        )
    }
    /// Whether the call site specifies a return or argument passing convention.
    /// Uses the same attribute kinds as [`FunctionValue::has_passing_attributes`].
    /// The callee declaration can carry additional attributes.
    pub fn has_passing_attributes(self) -> bool {
        let attributes = self.module.call_attributes(self.payload().attrs.get());
        attributes.return_attrs().has_passing_attributes()
            || attributes
                .arg_attrs()
                .iter()
                .any(AttributeStorage::has_passing_attributes)
    }

    /// The call's operand bundles, in order, at the call's capability.
    /// Mirrors reading `CallBase::getOperandBundleAt(0 .. getNumOperandBundles())`.
    pub fn operand_bundles(
        self,
    ) -> impl ExactSizeIterator<Item = OperandBundleUse<'ctx, B, C>> + 'ctx {
        OperandBundleUse::all(&self.payload().operand_bundles, self.module)
    }
    /// The call's bundle tagged `tag`, or `None`. Mirrors
    /// `CallBase::getOperandBundle`; a call carrying more than one bundle of
    /// the tag — upstream's asserted precondition — is refused with
    /// [`IrError::DuplicateOperandBundle`].
    pub fn operand_bundle(
        self,
        tag: &OperandBundleTag,
    ) -> IrResult<Option<OperandBundleUse<'ctx, B, C>>> {
        OperandBundleUse::find(&self.payload().operand_bundles, self.module, tag)
    }
    /// Return value, or `None` for a void-returning callee. Available
    /// on every `R`; the typed `return_int_value` /
    /// `return_float_value` / `return_pointer_value` accessors below
    /// are gated to the corresponding marker so a typed callee skips
    /// the runtime narrowing.
    pub fn return_value(self) -> Option<Value<'ctx, B, C>> {
        let module = self.module.module();
        let ret_ty_data = module.context().type_data(self.ty);
        if matches!(ret_ty_data, TypeData::Void) {
            None
        } else {
            Some(Value::from_parts(self.id, self.module, self.ty))
        }
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> CallInst<'ctx, R, B, C> {
    /// Resolve the called operand at this call's capability. [`Callee::Direct`]
    /// follows LLVM's `CallBase::getCalledFunction`. A named function with a
    /// different signature remains available for diagnostics.
    pub fn classify_callee(self) -> Callee<'ctx, B, C> {
        let payload = self.payload();
        match called_function(self.module, payload.callee.get(), payload.fn_ty) {
            Some(function) => Callee::Direct(function),
            None => {
                let operand = self.callee();
                match FunctionValue::try_from(operand.resolve_global_reference()) {
                    Ok(function) => Callee::SignatureMismatch(function),
                    Err(_) => Callee::Indirect(PointerValue::from_value_unchecked(operand)),
                }
            }
        }
    }
}

// The constructor that creates in no block hands back a linear instruction
// beside its view, and both are minted under the module token, so the view
// is `Mutable` (the `C` default).
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> CallInst<'ctx, R, B> {
    /// A `call` in no block. Port of `CallInst::Create(FunctionType *Ty,
    /// Value *Func, ArrayRef<Value *> Args, ArrayRef<OperandBundleDef>
    /// Bundles, const Twine &NameStr)` with no insert position
    /// (`IR/Instructions.h`) — the creation half of
    /// [`IrBuilder::call_erased`](crate::IrBuilder::call_erased), which runs
    /// the same checks and then inserts.
    ///
    /// `config` carries `Create`'s last two parameters, the name and the
    /// bundles, and may also carry a calling convention, attributes and a
    /// [`call_site_type`](CallSiteConfig::call_site_type) override that wins
    /// over `fn_ty` — the `setCallingConv` / `setAttributes` a caller would
    /// otherwise run straight after. Left at [`CallSiteConfig::new`]'s
    /// defaults it builds what `Create` does: the `C` convention, no
    /// attributes, no tail-call kind and no fast-math flags.
    /// [`set_tail_call_kind`](Self::set_tail_call_kind) and
    /// [`set_attributes`](Self::set_attributes) change those afterwards, as
    /// upstream's setters do.
    ///
    /// Returns the linear [`Instruction`] in the
    /// [`Detached`](crate::instruction::state::Detached) state — insert it
    /// with [`Instruction::insert_before`], [`Instruction::insert_after`] or
    /// [`Instruction::append_to`], or discard it with
    /// [`Instruction::drop_detached`] — beside the typed view of the same
    /// call.
    ///
    /// Every operand takes the checked door: a function type of another
    /// module is refused with [`IrError::ForeignType`], and a callee,
    /// argument or bundle input with [`IrError::ForeignValueId`]. An argument
    /// list that does not fit the call-site type is refused with
    /// [`IrError::CallArgumentCountMismatch`] or
    /// [`IrError::CallArgumentTypeMismatch`], where upstream asserts, and a
    /// marker `R` that does not describe the return type with
    /// [`IrError::ReturnTypeMismatch`]. A refusal creates nothing.
    pub fn create_detached<I, V>(
        layout: &mut crate::LayoutToken<'ctx, B>,
        fn_ty: FunctionType<'ctx, B, impl Capability>,
        callee: Value<'ctx, B>,
        args: I,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
    {
        let module_token = layout.module();
        let module = module_token.core_ref();
        let module_ref = module_token.capability_ref();
        let ErasedCallOperands {
            fn_ty,
            return_ty,
            callee,
            args,
        } = admit_erased_call_operands::<R, B, I, V>(module_ref, fn_ty, callee, args, &config)?;
        let (name, parts) = config.into_parts(module)?;
        let payload = PreparedCall::call(
            callee,
            fn_ty.slot_trusting_same_module(),
            args,
            TailCallKind::None,
            FastMathFlags::empty(),
            parts,
        )?;
        let instruction = create_detached_instruction(layout, return_ty, payload, &name, None)?;
        let call = Self::from_raw(
            instruction.slot_trusting_same_module(),
            module_ref,
            return_ty,
        );
        Ok((instruction, call))
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> CallInst<'ctx, R, B, C> {
    /// Replace the call's tail-call marker. Port of
    /// `CallInst::setTailCallKind` (`IR/Instructions.h`), which checks
    /// nothing; whether a `musttail` call is well formed is the verifier's
    /// question (`Verifier::verifyMustTailCall`), as it is upstream.
    ///
    /// The layout loan excludes competing edits. A retained handle can
    /// still name an erased call or a different dynamic module.
    pub fn set_tail_call_kind(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        kind: TailCallKind,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        self.as_view().publish_call_property(layout, |edit| {
            self.payload().tail_kind.set(edit, kind);
        })
    }

    /// Replace the call's attribute list. Port of `CallBase::setAttributes`
    /// (`IR/InstrTypes.h`). The list is interned in the module and the call
    /// names it, as upstream's call holds a handle to a list uniqued in the
    /// `LLVMContext`, so another call site with an equal list is untouched,
    /// and so are this call's operand bundles and fast-math flags, which are
    /// not part of the list.
    ///
    /// Takes the layout loan, as
    /// [`set_tail_call_kind`](Self::set_tail_call_kind) does.
    pub fn set_attributes(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        attrs: CallAttributeData,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        attrs.require_owner(layout.module().id())?;
        self.as_view().publish_call_property(layout, |edit| {
            let slot = edit.intern_call_attributes(attrs);
            self.payload().attrs.set(edit, slot);
        })
    }

    /// A copy of this call in no block, carrying `bundles` in place of its
    /// operand bundles. Port of `CallInst::Create(CallInst *CI,
    /// ArrayRef<OperandBundleDef> OpB, InsertPosition InsertPt)`
    /// (`lib/IR/Instructions.cpp`) with no insert position, statement for
    /// statement: a `call` of the same function type, callee and arguments
    /// under this call's name, then its tail-call kind, calling convention,
    /// fast-math flags (`SubclassOptionalData`), attribute list and debug
    /// location. Any other metadata attachment stays behind, as upstream's
    /// does.
    ///
    /// Returns the copy as [`create_detached`](Self::create_detached) does.
    /// Every bundle input takes the checked door: one of another module is
    /// refused with [`IrError::ForeignValueId`] before anything is created.
    /// [`CallBase::with_operand_bundles`] dispatches here.
    pub fn with_operand_bundles<Bundles>(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        bundles: Bundles,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
        C: CanMutate,
    {
        let module = layout.module();
        let operand_bundles = store_operand_bundles(bundles, module.id())?;
        self.as_view().slot_in(module.id())?;
        let original = self.payload();
        // `std::vector<Value *> Args(CI->arg_begin(), CI->arg_end());
        //  auto *NewCI = CallInst::Create(CI->getFunctionType(),
        //      CI->getCalledOperand(), Args, OpB, CI->getName(), InsertPt);`
        // and then, as llvmkit's payload takes them at creation:
        // `NewCI->setTailCallKind(CI->getTailCallKind());
        //  NewCI->setCallingConv(CI->getCallingConv());
        //  NewCI->SubclassOptionalData = CI->SubclassOptionalData;
        //  NewCI->setAttributes(CI->getAttributes());` — the last naming the
        // same interned list, as upstream's copy shares the `AttributeList`.
        let payload = PreparedCall::call(
            original.callee.get(),
            original.fn_ty,
            original.args.iter().map(PublicationCell::get),
            original.tail_kind.get(),
            original.fmf,
            CallSiteParts::replacing_bundles(
                original.calling_conv,
                original.attrs.get(),
                operand_bundles,
            ),
        )?;
        let name = self.as_view().name().unwrap_or_default();
        let instruction =
            create_detached_instruction(layout, self.ty, payload, &name, Some(self.id))?;
        let copy = Self::from_raw(
            instruction.slot_trusting_same_module(),
            self.module,
            self.ty,
        );
        Ok((instruction, copy))
    }
}

// Typed-return accessors. Each impl is gated on the concrete return
// marker so a `CallInst<'ctx, i32>` exposes `return_int_value` but not
// `return_float_value`, and a `CallInst<'ctx, ()>` exposes neither.
macro_rules! call_inst_int_return {
    ($($w:ty),+ $(,)?) => { $(
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> CallInst<'ctx, $w, B, C> {
            /// Typed result handle for an integer-returning call, at the
            /// call's capability.
            #[inline]
            pub fn return_int_value(self) -> IntValue<'ctx, $w, B, C> {
                let v = Value::from_parts(self.id, self.module, self.ty);
                IntValue::<$w, B, C>::from_value_unchecked(v)
            }
        }
    )+ };
}
call_inst_int_return!(bool, i8, i16, i32, i64, i128, IntDyn);

macro_rules! call_inst_float_return {
    ($($k:ty),+ $(,)?) => { $(
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> CallInst<'ctx, $k, B, C> {
            /// Typed result handle for a float-returning call, at the call's
            /// capability.
            #[inline]
            pub fn return_float_value(self) -> FloatValue<'ctx, $k, B, C> {
                let v = Value::from_parts(self.id, self.module, self.ty);
                FloatValue::<$k, B, C>::from_value_unchecked(v)
            }
        }
    )+ };
}
call_inst_float_return!(f32, f64, Half, Bfloat, Fp128, X86Fp80, PpcFp128, FloatDyn,);

impl<'ctx, const AS: u32, B: ModuleBrand + 'ctx, C: Capability> CallInst<'ctx, Ptr<AS>, B, C> {
    /// Typed result handle for a pointer-returning call, in the address space
    /// its `Ptr<AS>` marker names. The marker is the callee's — a typed
    /// declaration builds its return type from it, and a lookup or re-typing
    /// checks the exact address space — and a call-site type override is
    /// offered only on the `Dyn` builder, so the result is a
    /// `ptr addrspace(AS)`.
    #[inline]
    pub fn return_pointer_value(self) -> PointerValue<'ctx, crate::Space<AS>, B, C> {
        PointerValue::from_value_unchecked(Value::from_parts(self.id, self.module, self.ty))
    }
}

/// Call handle whose full return schema is carried at the type level.
/// The marker on the inner [`CallInst`] is `Ret::Marker` — derived from
/// the callee by [`crate::IrBuilder::call`], never caller-asserted.
pub struct TypedCallInst<'ctx, Ret, B: ModuleBrand, C: Capability = Mutable>
where
    Ret: FunctionReturn,
{
    inner: CallInst<'ctx, Ret::Marker, B, C>,
    _ret: core::marker::PhantomData<Ret>,
}

impl<'ctx, Ret: FunctionReturn, B: ModuleBrand, C: Capability> Clone
    for TypedCallInst<'ctx, Ret, B, C>
{
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, Ret: FunctionReturn, B: ModuleBrand, C: Capability> Copy
    for TypedCallInst<'ctx, Ret, B, C>
{
}
impl<'ctx, Ret: FunctionReturn, B: ModuleBrand, C: Capability> PartialEq
    for TypedCallInst<'ctx, Ret, B, C>
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}
impl<'ctx, Ret: FunctionReturn, B: ModuleBrand, C: Capability> Eq
    for TypedCallInst<'ctx, Ret, B, C>
{
}
impl<'ctx, Ret: FunctionReturn, B: ModuleBrand, C: Capability> core::hash::Hash
    for TypedCallInst<'ctx, Ret, B, C>
{
    #[inline]
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.inner.hash(state);
    }
}
impl<'ctx, Ret: FunctionReturn, B: ModuleBrand, C: Capability> fmt::Debug
    for TypedCallInst<'ctx, Ret, B, C>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TypedCallInst")
            .field("inner", &self.inner)
            .finish()
    }
}
impl<Ret: FunctionReturn, B: ModuleBrand, C: Capability> CapabilityOf
    for TypedCallInst<'_, Ret, B, C>
{
    type Capability = C;
}

impl<'ctx, Ret: FunctionReturn, B: ModuleBrand + 'ctx, C: Capability>
    TypedCallInst<'ctx, Ret, B, C>
{
    /// Typed result, at the call's capability. Infallible: the schema was
    /// validated when the typed callee facade was constructed. `()` for a
    /// void callee.
    #[inline]
    pub fn result(self) -> Ret::CallResult<'ctx, B, C> {
        let value = Value::from_parts(self.inner.id, self.inner.module, self.inner.ty);
        Ret::call_result_from_value(&ValidatedCallResult::new(value))
    }
}

impl<'ctx, Ret: FunctionReturn, B: ModuleBrand + 'ctx, C: Capability>
    TypedCallInst<'ctx, Ret, B, C>
{
    /// Crate-internal: wrap a raw [`CallInst`] already known to have
    /// been emitted against a validated [`crate::TypedFunctionValue`]
    /// callee. Only the typed `call` family constructs this —
    /// the schema-carrying guarantee comes from the callee facade's
    /// own construction-time validation, not from anything checked
    /// here.
    #[inline]
    pub(super) fn from_call(inner: CallInst<'ctx, Ret::Marker, B, C>) -> Self {
        Self {
            inner,
            _ret: core::marker::PhantomData,
        }
    }

    /// Marker-typed handle (keeps `Ret::Marker`, drops the schema).
    #[inline]
    pub fn as_call_inst(self) -> CallInst<'ctx, Ret::Marker, B, C> {
        self.inner
    }

    /// Storable, module-tagged [`TypedCallInstId<Ret>`](crate::TypedCallInstId)
    /// for this call — the schema rides on the id, so viewing it recovers the
    /// infallible [`result`](Self::result) without a re-narrowing step.
    #[inline]
    pub fn id(&self) -> TypedCallInstId<Ret, B> {
        TypedCallInstId::from_raw(self.inner.module.id(), self.inner.id)
    }

    /// Fully-erased handle (D3).
    #[inline]
    pub fn as_dyn(self) -> CallInst<'ctx, Dyn, B, C> {
        self.inner.as_dyn()
    }

    /// Whether this call, or the function it calls, has the function
    /// attribute `kind`. Mirrors `CallBase::hasFnAttr`; see
    /// [`CallInst::has_fn_attr`].
    #[inline]
    pub fn has_fn_attr(self, kind: AttrKind) -> bool {
        self.inner.has_fn_attr(kind)
    }

    /// Widen to the erased [`Value`] handle.
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, C> {
        self.inner.to_erased()
    }
}

/// `select` instruction. Mirrors `SelectInst` (`Instructions.h`).
#[derive(Branded)]
pub struct SelectInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(SelectInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> SelectInst<'ctx, B, C> {
    fn payload(self) -> &'ctx SelectInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Select(s) => s,
                _ => unreachable!("SelectInst invariant: kind is Select"),
            },
            _ => unreachable!("SelectInst invariant: kind is Instruction"),
        }
    }
    /// Fast-math flags. Mirrors `FPMathOperator::getFastMathFlags`, which a
    /// `select` answers when its arms are floating-point.
    pub fn fast_math_flags(self) -> FastMathFlags {
        self.payload().fmf
    }
    pub fn condition(self) -> Value<'ctx, B, C> {
        let id = self.payload().cond.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn true_value(self) -> Value<'ctx, B, C> {
        let id = self.payload().true_val.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn false_value(self) -> Value<'ctx, B, C> {
        let id = self.payload().false_val.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
}

/// `ret` terminator instruction. Mirrors `ReturnInst` in
/// `Instructions.h`.
#[derive(Branded)]
pub struct RetInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(RetInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> RetInst<'ctx, B, C> {
    fn payload(self) -> &'ctx ReturnOpData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Ret(r) => r,
                _ => unreachable!("RetInst invariant: kind is Ret"),
            },
            _ => unreachable!("RetInst invariant: kind is Instruction"),
        }
    }
    /// Returned value. `None` for `ret void`.
    pub fn return_value(self) -> Option<Value<'ctx, B, C>> {
        let id = self.payload().value.get()?;
        let module = self.module.module();
        let data = module.context().value_data(id);
        Some(Value::from_parts(id, self.module, data.ty))
    }
}

/// Cast instruction (`trunc`, `zext`, `sext`, `bitcast`, ...).
/// Per-opcode cast handles. Replaces the single erased `CastInst`: each of
/// LLVM's 14 cast opcodes gets its own handle so a `match` over
/// [`CastKind`](crate::CastKind) names the exact opcode (mirroring LLVM's
/// `TruncInst`/`ZExtInst`/... classes) instead of branching on a runtime
/// `CastOpcode`. Handles whose source operand is statically a pointer
/// (`ptrtoint`, `ptrtoaddr`, `addrspacecast`) return
/// [`PointerValue`] from `src()`; the rest return the erased [`Value`]
/// because their source category is not fixed by the IR grammar (e.g.
/// `bitcast`) or is not a pointer.
macro_rules! decl_cast_handle {
    (@struct $(#[$attr:meta])* $name:ident, $opcode:ident) => {
        $(#[$attr])*
        #[derive(Branded)]
        pub struct $name<'ctx, B: ModuleBrand, C: Capability = Mutable> {
            id: ValueSlot,
            pub(super) module: ModuleRef<'ctx, B, C>,
            ty: TypeSlot,
        }

        decl_handle_scaffold!($name);

        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> $name<'ctx, B, C> {
            fn payload(self) -> &'ctx CastOpData {
                let module = self.module.module();
                match &module.context().value_data(self.id).kind {
                    ValueKindData::Instruction(i) => match &i.kind {
                        InstructionKindData::Cast(c) => c,
                        _ => unreachable!(
                            concat!(stringify!($name), " invariant: kind is Cast")
                        ),
                    },
                    _ => unreachable!(
                        concat!(stringify!($name), " invariant: kind is Instruction")
                    ),
                }
            }

            /// The cast opcode this handle represents. Fixed by the type.
            #[inline]
            pub const fn opcode(self) -> CastOpcode {
                CastOpcode::$opcode
            }
        }
    };
    // Erased-source variant.
    ($(#[$attr:meta])* $name:ident, $opcode:ident) => {
        decl_cast_handle!(@struct $(#[$attr])* $name, $opcode);
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> $name<'ctx, B, C> {
            /// Source operand of the cast.
            pub fn src(self) -> Value<'ctx, B, C> {
                let id = self.payload().src.get();
                let module = self.module.module();
                let data = module.context().value_data(id);
                Value::from_parts(id, self.module, data.ty)
            }
        }
    };
    // Pointer-source variant (`src()` is statically a pointer).
    ($(#[$attr:meta])* $name:ident, $opcode:ident, ptr_src) => {
        decl_cast_handle!(@struct $(#[$attr])* $name, $opcode);
        impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> $name<'ctx, B, C> {
            /// Source operand of the cast. Statically a pointer for this
            /// opcode, so returned as [`PointerValue`] rather than the
            /// erased [`Value`]; its address space is run-time data, so
            /// [`SpaceDyn`](crate::SpaceDyn).
            pub fn src(self) -> PointerValue<'ctx, crate::SpaceDyn, B, C> {
                let id = self.payload().src.get();
                let module = self.module.module();
                let data = module.context().value_data(id);
                PointerValue::from_value_unchecked(Value::from_parts(id, self.module, data.ty))
            }
        }
    };
}

decl_cast_handle!(
    /// `trunc .. to ..` — narrow an integer.
    TruncInst, Trunc
);
decl_cast_handle!(
    /// `zext .. to ..` — zero-extend an integer.
    ZextInst, Zext
);
decl_cast_handle!(
    /// `sext .. to ..` — sign-extend an integer.
    SextInst, Sext
);
decl_cast_handle!(
    /// `fptrunc .. to ..` — narrow a float.
    FpTruncInst, FpTrunc
);
decl_cast_handle!(
    /// `fpext .. to ..` — widen a float.
    FpExtInst, FpExt
);
decl_cast_handle!(
    /// `fptoui .. to ..` — float to unsigned integer.
    FpToUiInst, FpToUi
);
decl_cast_handle!(
    /// `fptosi .. to ..` — float to signed integer.
    FpToSiInst, FpToSi
);
decl_cast_handle!(
    /// `uitofp .. to ..` — unsigned integer to float.
    UiToFpInst, UiToFp
);
decl_cast_handle!(
    /// `sitofp .. to ..` — signed integer to float.
    SiToFpInst, SiToFp
);
decl_cast_handle!(
    /// `ptrtoaddr .. to ..` — pointer to integer address bits.
    PtrToAddrInst, PtrToAddr, ptr_src
);
decl_cast_handle!(
    /// `ptrtoint .. to ..` — pointer to integer.
    PtrToIntInst, PtrToInt, ptr_src
);
decl_cast_handle!(
    /// `inttoptr .. to ..` — integer to pointer.
    IntToPtrInst, IntToPtr
);
decl_cast_handle!(
    /// `bitcast .. to ..` — same-size bit reinterpretation.
    BitCastInst, BitCast
);
decl_cast_handle!(
    /// `addrspacecast .. to ..` — address-space change on a pointer.
    AddrSpaceCastInst, AddrSpaceCast, ptr_src
);

// --------------------------------------------------------------------------
// Branch terminator
// --------------------------------------------------------------------------

/// `br` terminator. Mirrors `BranchInst` (`Instructions.h`).
#[derive(Branded)]
pub struct BranchInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(BranchInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> BranchInst<'ctx, B, C> {
    fn payload(self) -> &'ctx BranchInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Br(b) => b,
                _ => unreachable!("BranchInst invariant: kind is Br"),
            },
            _ => unreachable!("BranchInst invariant: kind is Instruction"),
        }
    }
    pub fn is_conditional(self) -> bool {
        matches!(
            &*self.payload().kind.borrow(),
            BranchKind::Conditional { .. }
        )
    }
    pub fn condition(self) -> Option<Value<'ctx, B, C>> {
        match &*self.payload().kind.borrow() {
            BranchKind::Conditional { cond, .. } => {
                let module = self.module.module();
                let cid = cond.get();
                let data = module.context().value_data(cid);
                Some(Value::from_parts(cid, self.module, data.ty))
            }
            BranchKind::Unconditional(_) => None,
        }
    }
    /// Iterator over successor block-ids.
    pub(super) fn successor_ids(self) -> Vec<ValueSlot> {
        match &*self.payload().kind.borrow() {
            BranchKind::Unconditional(t) => vec![*t],
            BranchKind::Conditional {
                then_bb, else_bb, ..
            } => vec![*then_bb, *else_bb],
        }
    }
    /// Successors as copyable block labels.
    pub fn successors(
        self,
    ) -> impl ExactSizeIterator<Item = BlockId<Dyn, B>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        self.successor_ids()
            .into_iter()
            .map(move |id| BlockId::<Dyn, B>::from_raw(self.module.id(), id))
    }
}

/// `unreachable` terminator. Mirrors `UnreachableInst`
/// (`Instructions.h`).
#[derive(Branded)]
pub struct UnreachableInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(UnreachableInst);

// --------------------------------------------------------------------------
// Phi
// --------------------------------------------------------------------------

/// Shared body of the four phi handles' `remove_incoming`, mirroring
/// `PHINode::removeIncomingValue(Idx, /*DeletePHIIfEmpty=*/false)`
/// (`lib/IR/Instructions.cpp`).
///
/// Upstream backfills the vacated slot from the **end** of the incoming list
/// rather than shifting, so incoming order is not preserved; that behaviour is
/// mirrored exactly so a rewriter that follows LLVM's algorithm prints the same
/// text. The removed value's reverse use-list loses exactly one
/// `Instruction(phi)` edge — one edge per incoming was registered by
/// `add_incoming` / `phi_add_incoming_from_value`, so a value that is incoming
/// on several edges keeps the rest.
///
/// The `DeletePHIIfEmpty` half of upstream's contract is deliberately **not**
/// mirrored: llvmkit erases through
/// [`Instruction::erase_from_parent`](crate::Instruction::erase_from_parent),
/// which consumes the linear lifecycle handle so that use-after-erase is a
/// compile error, and a `Copy` opcode handle cannot express that consumption —
/// self-erasure here would hand the caller a live handle to an erased
/// instruction. The auto-erase behaviour already ships where it *can* be
/// sound, inside the `ReshapeCfg` pass surface (`FnReshape`'s edge edits RAUW
/// an emptied phi with poison and erase it, LLVM `removePredecessor`). Emptying
/// a phi here is legal but leaves a node with no printable textual form; the
/// caller owns finishing the job, and
/// [`Module::verify`](crate::Module::verify) flags the leftover through the
/// existing incoming-count-vs-predecessor rule.
fn phi_remove_incoming<'ctx, B: ModuleBrand + 'ctx, C: CanMutate>(
    authority: PublicationAuthority<'_, 'ctx>,
    phi_id: ValueSlot,
    module: ModuleRef<'ctx, B, C>,
    payload: &PhiData,
    index: usize,
) -> IrResult<Value<'ctx, B, C>> {
    let incoming = payload.incoming.borrow();
    let removed = incoming.get(index).map(|(value, _)| value.get()).ok_or(
        IrError::ArgumentIndexOutOfRange {
            index,
            count: incoming.len(),
        },
    )?;
    drop(incoming);
    let ty = module.live_value_data(removed)?.ty;
    let edit = authority.begin_semantic_edit()?;
    edit.invalidate_instruction_match(phi_id);
    payload.incoming.write(&edit).swap_remove(index);
    edit.remove_use(removed, ValueUse::Instruction(phi_id));
    edit.complete();
    Ok(Value::from_parts(removed, module, ty))
}

/// `phi` node. Mirrors `PHINode` (`Instructions.h`). Mutable
/// `add_incoming` mirrors `PHINode::addIncoming`; the factorial
/// example needs it because the loop-edge incoming value is defined
/// later in the same block.
///
/// The handle is a copyable read/edit view, minted from the storable
/// [`PhiInstId<W>`](crate::PhiInstId) the phi builders hand back. Authoring
/// (`add_incoming`) is crate-internal — block arguments
/// ([`IrBuilder::append_block_with_params`](crate::IrBuilder::append_block_with_params))
/// are the public phi-authoring surface — while
/// [`remove_incoming`](Self::remove_incoming) is public for CFG rewriters and
/// requires the owning module's exclusive layout token.
#[derive(Branded)]
#[branded(Debug)]
pub struct PhiInst<'ctx, W: IntWidth, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    _w: core::marker::PhantomData<fn() -> W>,
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx, C: Capability> PhiInst<'ctx, W, B, C> {
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            _w: core::marker::PhantomData,
        }
    }

    fn payload(&self) -> &'ctx PhiData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Phi(p) => p,
                _ => unreachable!("PhiInst invariant: kind is Phi"),
            },
            _ => unreachable!("PhiInst invariant: kind is Instruction"),
        }
    }

    /// Fast-math flags. Mirrors `FPMathOperator::getFastMathFlags`, which a
    /// `phi` answers when its result type is floating-point.
    pub fn fast_math_flags(&self) -> FastMathFlags {
        self.payload().fmf.get()
    }

    /// Set the fast-math flags. Mirrors `Instruction::setFastMathFlags`,
    /// which `LLParser::parseInstruction` calls after `parsePHI` returns.
    ///
    /// A `phi` is an `FPMathOperator` only when its result type is
    /// floating-point, so non-empty flags on any other result type are
    /// refused — upstream reports that as
    /// `fast-math-flags specified for phi without floating-point scalar or
    /// vector return type`.
    pub fn set_fast_math_flags(
        &self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        fmf: FastMathFlags,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        layout.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        crate::operator::require_phi_fast_math(self.as_view().ty(), fmf)?;
        let payload = self.payload();
        if payload.fmf.get() != fmf {
            let edit = layout.publication_authority().begin_semantic_edit()?;
            edit.invalidate_instruction_match(self.id);
            payload.fmf.set(&edit, fmf);
            edit.complete();
        }
        Ok(())
    }

    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle. The handle is `Copy`, so it
    /// stays usable afterwards.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// Storable, module-tagged [`PhiInstId<W>`](crate::PhiInstId) for this phi
    /// — the id its builder handed back, re-mintable from a rediscovered
    /// handle.
    #[inline]
    pub fn id(&self) -> PhiInstId<W, B> {
        PhiInstId::from_raw(self.module.id(), self.id)
    }

    /// Result handle for the phi node, narrowed to the static width
    /// `W`.
    #[inline]
    pub fn as_int_value(&self) -> IntValue<'ctx, W, B, C> {
        let v = Value::from_parts(self.id, self.module, self.ty);
        IntValue::<W, B, C>::from_value_unchecked(v)
    }

    pub fn incoming_count(&self) -> usize {
        self.payload().incoming.borrow().len()
    }

    /// Read the `(value, block label)` pair at `index`.
    pub fn incoming(&self, index: usize) -> IrResult<(Value<'ctx, B, C>, BlockId<Dyn, B>)> {
        let module = self.module.module();
        let pair = self
            .payload()
            .incoming
            .borrow()
            .get(index)
            .map(|(v, b)| (v.get(), *b))
            .ok_or(crate::IrError::ArgumentIndexOutOfRange {
                index,
                count: self.incoming_count(),
            })?;
        let (vid, bid) = pair;
        let v_data = module.context().value_data(vid);
        let value = Value::from_parts(vid, self.module, v_data.ty);
        let block = BlockId::<Dyn, B>::from_raw(self.module.id(), bid);
        Ok((value, block))
    }

    /// Iterate the `(value, block label)` incoming pairs in declaration
    /// order — the same pairs [`Self::incoming`] yields by index. Mirrors
    /// walking `PHINode::blocks()`/`incoming_values()`. Snapshots the
    /// incoming list up front (like [`SwitchInst::cases`]), so callers may
    /// mutate the phi while iterating.
    pub fn incomings(
        &self,
    ) -> impl ExactSizeIterator<Item = (Value<'ctx, B, C>, BlockId<Dyn, B>)>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, W, B, C> {
        let module = self.module.module();
        let module_ref = self.module;
        let entries: Vec<(ValueSlot, ValueSlot)> = self
            .payload()
            .incoming
            .borrow()
            .iter()
            .map(|(v, b)| (v.get(), *b))
            .collect();
        entries.into_iter().map(move |(vid, bid)| {
            let v_data = module.context().value_data(vid);
            let value = Value::from_parts(vid, module_ref, v_data.ty);
            let block = BlockId::<Dyn, B>::from_raw(module_ref.id(), bid);
            (value, block)
        })
    }

    /// Remove the incoming `(value, block)` pair at `index` and return the
    /// removed value. Mirrors `PHINode::removeIncomingValue`, which real CFG
    /// rewriters call when a predecessor edge disappears.
    ///
    /// Like upstream, the vacated slot is backfilled from the **end** of the
    /// incoming list, so **incoming order is not preserved**. Errors with
    /// [`IrError::ArgumentIndexOutOfRange`] when `index` is past the end.
    ///
    /// Requires the owning layout token. Like
    /// [`AtomicRmwInst::set_value_operand`], this mutates the IR and must not be
    /// reachable without proof of mutation capability.
    ///
    /// Unlike upstream's default `DeletePHIIfEmpty = true`, removing the last
    /// incoming leaves the (now unprintable) phi in place — see
    /// the module-level note on this file's `phi_remove_incoming` helper for why
    /// self-erasure cannot be sound on a `Copy` handle, and use the `ReshapeCfg`
    /// edge edits when the whole predecessor edge is going away.
    pub fn remove_incoming(
        &self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        index: usize,
    ) -> IrResult<Value<'ctx, B, C>>
    where
        C: CanMutate,
    {
        layout.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        phi_remove_incoming(
            layout.publication_authority(),
            self.id,
            self.module,
            self.payload(),
            index,
        )
    }
}

// The typed phi *authoring* surface is crate-internal since slice 7 (block
// arguments are the public phi-authoring surface). It has no production caller
// today — the parser and SSA builder add incomings through the erased
// `phi_add_incoming_from_value` path — so `dead_code` is allowed in non-test
// builds; the in-crate raw-phi tests exercise it.
#[cfg(test)]
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx> PhiInst<'ctx, W, B> {
    /// Append `(value, block)` to the incoming list. Mirrors
    /// `PHINode::addIncoming`. Returns `Self` so calls chain.
    /// Errors if `value`'s type does not match the phi's result type.
    /// Rejects a second entry for the same block with a different value
    /// ([`IrError::AmbiguousPhiIncoming`](crate::IrError::AmbiguousPhiIncoming));
    /// same-value duplicates are legal (multi-edges from `switch`).
    /// The block's module provenance is carried by its branded handle in
    /// ordinary construction paths; CFG predecessor completeness is verified by
    /// [`Module::verify`](crate::Module::verify).
    pub(crate) fn add_incoming<V, R, Block>(self, value: V, block: Block) -> IrResult<Self>
    where
        V: IntoIntValue<'ctx, W, B>,
        R: ReturnMarker,
        Block: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module = self.module.module();
        self.module.require_live(self.id)?;
        let value = value.into_int_value(self.module)?;
        if value.as_erased().ty().slot_trusting_same_module() == self.ty {
            let value_id = value.slot_trusting_same_module();
            let block_id = block
                .into_basic_block_label(self.module)?
                .slot_trusting_same_module();
            if self
                .payload()
                .incoming
                .borrow()
                .iter()
                .any(|(v, b)| *b == block_id && v.get() != value_id)
            {
                return Err(crate::IrError::AmbiguousPhiIncoming {
                    block: crate::asm_writer::block_slot_label(self.module, block_id),
                });
            }
            crate::instr_types::HungOffOperands::Phi.require_room(self.incoming_count(), 1)?;
            let edit = module.begin_semantic_edit()?;
            edit.append_checked_phi_incoming(self.payload(), self.id, value_id, block_id);
            edit.complete();
            Ok(self)
        } else {
            Err(crate::IrError::TypeMismatch {
                expected: Type::new(self.ty, self.module).kind_label(),
                got: value.as_erased().ty().kind_label(),
            })
        }
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> Clone for PhiInst<'ctx, W, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> Copy for PhiInst<'ctx, W, B, C> {}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> PartialEq for PhiInst<'ctx, W, B, C> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> Eq for PhiInst<'ctx, W, B, C> {}
impl<'ctx, W: IntWidth, B: ModuleBrand, C: Capability> core::hash::Hash for PhiInst<'ctx, W, B, C> {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

// --------------------------------------------------------------------------
// FpPhiInst<'ctx, K, P> -- floating-point phi handle
// --------------------------------------------------------------------------

/// `phi` node whose result type is `FloatType<'ctx, K>`. Mirrors
/// upstream `PHINode` in `Instructions.h`; we keep one handle per
/// element-kind family (int / float / pointer) to mirror the existing
/// per-opcode handle pattern in this crate (the unified-trait alternative
/// would force every read accessor through dyn dispatch).
#[derive(Branded)]
#[branded(Debug)]
pub struct FpPhiInst<'ctx, K: FloatKind, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    _k: core::marker::PhantomData<fn() -> K>,
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx, C: Capability> FpPhiInst<'ctx, K, B, C> {
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            _k: core::marker::PhantomData,
        }
    }

    fn payload(&self) -> &'ctx PhiData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Phi(p) => p,
                _ => unreachable!("FpPhiInst invariant: kind is Phi"),
            },
            _ => unreachable!("FpPhiInst invariant: kind is Instruction"),
        }
    }

    /// Fast-math flags. Mirrors `FPMathOperator::getFastMathFlags`.
    pub fn fast_math_flags(&self) -> FastMathFlags {
        self.payload().fmf.get()
    }

    /// Set the fast-math flags. Mirrors `Instruction::setFastMathFlags`,
    /// which `LLParser::parseInstruction` calls after `parsePHI` returns.
    ///
    /// A `phi` is an `FPMathOperator` only when its result type is
    /// floating-point (scalar or vector), so non-empty flags on any other
    /// result type are refused; upstream reports that as `fast-math-flags
    /// specified for phi without floating-point scalar or vector return
    /// type`.
    pub fn set_fast_math_flags(
        &self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        fmf: FastMathFlags,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        layout.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        crate::operator::require_phi_fast_math(self.as_view().ty(), fmf)?;
        let payload = self.payload();
        if payload.fmf.get() != fmf {
            let edit = layout.publication_authority().begin_semantic_edit()?;
            edit.invalidate_instruction_match(self.id);
            payload.fmf.set(&edit, fmf);
            edit.complete();
        }
        Ok(())
    }

    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle. The handle is `Copy`, so it
    /// stays usable afterwards.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// Storable, module-tagged [`FpPhiInstId<K>`](crate::FpPhiInstId) for this
    /// phi.
    #[inline]
    pub fn id(&self) -> FpPhiInstId<K, B> {
        FpPhiInstId::from_raw(self.module.id(), self.id)
    }

    /// Result handle for the phi, narrowed to the static kind `K`.
    #[inline]
    pub fn as_float_value(&self) -> FloatValue<'ctx, K, B, C> {
        let v = Value::from_parts(self.id, self.module, self.ty);
        FloatValue::<K, B, C>::from_value_unchecked(v)
    }

    pub fn incoming_count(&self) -> usize {
        self.payload().incoming.borrow().len()
    }

    /// Read the `(value, block label)` pair at `index`.
    pub fn incoming(&self, index: usize) -> IrResult<(Value<'ctx, B, C>, BlockId<Dyn, B>)> {
        let module = self.module.module();
        let pair = self
            .payload()
            .incoming
            .borrow()
            .get(index)
            .map(|(v, b)| (v.get(), *b))
            .ok_or(crate::IrError::ArgumentIndexOutOfRange {
                index,
                count: self.incoming_count(),
            })?;
        let (vid, bid) = pair;
        let v_data = module.context().value_data(vid);
        let value = Value::from_parts(vid, self.module, v_data.ty);
        let block = BlockId::<Dyn, B>::from_raw(self.module.id(), bid);
        Ok((value, block))
    }

    /// Iterate the `(value, block label)` incoming pairs in declaration
    /// order — the same pairs [`Self::incoming`] yields by index. Mirrors
    /// walking `PHINode::blocks()`/`incoming_values()`. Snapshots the
    /// incoming list up front (like [`SwitchInst::cases`]), so callers may
    /// mutate the phi while iterating.
    pub fn incomings(
        &self,
    ) -> impl ExactSizeIterator<Item = (Value<'ctx, B, C>, BlockId<Dyn, B>)>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, K, B, C> {
        let module = self.module.module();
        let module_ref = self.module;
        let entries: Vec<(ValueSlot, ValueSlot)> = self
            .payload()
            .incoming
            .borrow()
            .iter()
            .map(|(v, b)| (v.get(), *b))
            .collect();
        entries.into_iter().map(move |(vid, bid)| {
            let v_data = module.context().value_data(vid);
            let value = Value::from_parts(vid, module_ref, v_data.ty);
            let block = BlockId::<Dyn, B>::from_raw(module_ref.id(), bid);
            (value, block)
        })
    }

    /// Remove the incoming `(value, block)` pair at `index` and return the
    /// removed value — the float-phi twin of
    /// [`PhiInst::remove_incoming`], with the same upstream-mirroring
    /// swap-with-last semantics and the same non-deleting empty-phi contract.
    pub fn remove_incoming(
        &self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        index: usize,
    ) -> IrResult<Value<'ctx, B, C>>
    where
        C: CanMutate,
    {
        layout.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        phi_remove_incoming(
            layout.publication_authority(),
            self.id,
            self.module,
            self.payload(),
            index,
        )
    }
}

#[cfg(test)]
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> FpPhiInst<'ctx, K, B> {
    /// Append `(value, block)` to the incoming list. Mirrors
    /// `PHINode::addIncoming`. Errors if `value`'s type does not match
    /// the phi's result type. Rejects a second entry for the same block with
    /// a different value
    /// ([`IrError::AmbiguousPhiIncoming`](crate::IrError::AmbiguousPhiIncoming));
    /// same-value duplicates are legal (multi-edges from `switch`).
    /// The block's module provenance is carried by its
    /// branded handle in ordinary construction paths; CFG predecessor
    /// completeness is verified by [`Module::verify`](crate::Module::verify).
    pub(crate) fn add_incoming<V, R, Block>(self, value: V, block: Block) -> IrResult<Self>
    where
        V: IntoFloatValue<'ctx, K, B>,
        R: ReturnMarker,
        Block: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module = self.module.module();
        self.module.require_live(self.id)?;
        let value = value.into_float_value(self.module)?;
        if value.as_erased().ty().slot_trusting_same_module() == self.ty {
            let value_id = value.slot_trusting_same_module();
            let block_id = block
                .into_basic_block_label(self.module)?
                .slot_trusting_same_module();
            if self
                .payload()
                .incoming
                .borrow()
                .iter()
                .any(|(v, b)| *b == block_id && v.get() != value_id)
            {
                return Err(crate::IrError::AmbiguousPhiIncoming {
                    block: crate::asm_writer::block_slot_label(self.module, block_id),
                });
            }
            crate::instr_types::HungOffOperands::Phi.require_room(self.incoming_count(), 1)?;
            let edit = module.begin_semantic_edit()?;
            edit.append_checked_phi_incoming(self.payload(), self.id, value_id, block_id);
            edit.complete();
            Ok(self)
        } else {
            Err(crate::IrError::TypeMismatch {
                expected: Type::new(self.ty, self.module).kind_label(),
                got: value.as_erased().ty().kind_label(),
            })
        }
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> Clone for FpPhiInst<'ctx, K, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> Copy for FpPhiInst<'ctx, K, B, C> {}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> PartialEq for FpPhiInst<'ctx, K, B, C> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> Eq for FpPhiInst<'ctx, K, B, C> {}
impl<'ctx, K: FloatKind, B: ModuleBrand, C: Capability> core::hash::Hash
    for FpPhiInst<'ctx, K, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

// --------------------------------------------------------------------------
// PointerPhiInst<'ctx, A> -- pointer phi handle
// --------------------------------------------------------------------------

/// `phi` node whose result type is a pointer. The address-space marker `A`
/// is the result's: `Space<N>` when the builder that made the phi fixed it,
/// [`SpaceDyn`](crate::SpaceDyn) when the phi was read back from the
/// instruction stream.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct PointerPhiInst<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    _a: core::marker::PhantomData<fn() -> A>,
}

impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx, C: Capability> PointerPhiInst<'ctx, A, B, C> {
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            _a: core::marker::PhantomData,
        }
    }

    fn payload(&self) -> &'ctx PhiData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Phi(p) => p,
                _ => unreachable!("PointerPhiInst invariant: kind is Phi"),
            },
            _ => unreachable!("PointerPhiInst invariant: kind is Instruction"),
        }
    }

    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle. The handle is `Copy`, so it
    /// stays usable afterwards.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// Storable, module-tagged [`PointerPhiInstId`] for this phi.
    #[inline]
    pub fn id(&self) -> PointerPhiInstId<A, B> {
        PointerPhiInstId::from_raw(self.module.id(), self.id)
    }

    /// Result handle for the phi, narrowed to a [`PointerValue`] in the phi's
    /// address space.
    #[inline]
    pub fn as_pointer_value(&self) -> PointerValue<'ctx, A, B, C> {
        let v = Value::from_parts(self.id, self.module, self.ty);
        PointerValue::from_value_unchecked(v)
    }

    pub fn incoming_count(&self) -> usize {
        self.payload().incoming.borrow().len()
    }

    /// Read the `(value, block label)` pair at `index`.
    pub fn incoming(&self, index: usize) -> IrResult<(Value<'ctx, B, C>, BlockId<Dyn, B>)> {
        let module = self.module.module();
        let pair = self
            .payload()
            .incoming
            .borrow()
            .get(index)
            .map(|(v, b)| (v.get(), *b))
            .ok_or(crate::IrError::ArgumentIndexOutOfRange {
                index,
                count: self.incoming_count(),
            })?;
        let (vid, bid) = pair;
        let v_data = module.context().value_data(vid);
        let value = Value::from_parts(vid, self.module, v_data.ty);
        let block = BlockId::<Dyn, B>::from_raw(self.module.id(), bid);
        Ok((value, block))
    }

    /// Iterate the `(value, block label)` incoming pairs in declaration
    /// order — the same pairs [`Self::incoming`] yields by index. Mirrors
    /// walking `PHINode::blocks()`/`incoming_values()`. Snapshots the
    /// incoming list up front (like [`SwitchInst::cases`]), so callers may
    /// mutate the phi while iterating.
    pub fn incomings(
        &self,
    ) -> impl ExactSizeIterator<Item = (Value<'ctx, B, C>, BlockId<Dyn, B>)>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, A, B, C> {
        let module = self.module.module();
        let module_ref = self.module;
        let entries: Vec<(ValueSlot, ValueSlot)> = self
            .payload()
            .incoming
            .borrow()
            .iter()
            .map(|(v, b)| (v.get(), *b))
            .collect();
        entries.into_iter().map(move |(vid, bid)| {
            let v_data = module.context().value_data(vid);
            let value = Value::from_parts(vid, module_ref, v_data.ty);
            let block = BlockId::<Dyn, B>::from_raw(module_ref.id(), bid);
            (value, block)
        })
    }

    /// Remove the incoming `(value, block)` pair at `index` and return the
    /// removed value — the pointer-phi twin of
    /// [`PhiInst::remove_incoming`], with the same upstream-mirroring
    /// swap-with-last semantics and the same non-deleting empty-phi contract.
    pub fn remove_incoming(
        &self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        index: usize,
    ) -> IrResult<Value<'ctx, B, C>>
    where
        C: CanMutate,
    {
        layout.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        phi_remove_incoming(
            layout.publication_authority(),
            self.id,
            self.module,
            self.payload(),
            index,
        )
    }
}

#[cfg(test)]
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx> PointerPhiInst<'ctx, A, B> {
    /// Append `(value, block)` to the incoming list. Rejects a second entry
    /// for the same block with a different value
    /// ([`IrError::AmbiguousPhiIncoming`](crate::IrError::AmbiguousPhiIncoming));
    /// same-value duplicates are legal (multi-edges from `switch`).
    pub(crate) fn add_incoming<V, R, Block>(self, value: V, block: Block) -> IrResult<Self>
    where
        V: IntoPointerValue<'ctx, B>,
        R: ReturnMarker,
        Block: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module = self.module.module();
        self.module.require_live(self.id)?;
        let value = value.into_pointer_value(self.module)?;
        if value.as_erased().ty().slot_trusting_same_module() == self.ty {
            let value_id = value.slot_trusting_same_module();
            let block_id = block
                .into_basic_block_label(self.module)?
                .slot_trusting_same_module();
            if self
                .payload()
                .incoming
                .borrow()
                .iter()
                .any(|(v, b)| *b == block_id && v.get() != value_id)
            {
                return Err(crate::IrError::AmbiguousPhiIncoming {
                    block: crate::asm_writer::block_slot_label(self.module, block_id),
                });
            }
            crate::instr_types::HungOffOperands::Phi.require_room(self.incoming_count(), 1)?;
            let edit = module.begin_semantic_edit()?;
            edit.append_checked_phi_incoming(self.payload(), self.id, value_id, block_id);
            edit.complete();
            Ok(self)
        } else {
            Err(crate::IrError::TypeMismatch {
                expected: Type::new(self.ty, self.module).kind_label(),
                got: IsValue::as_erased(value).ty().kind_label(),
            })
        }
    }
}

impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> PartialEq
    for PointerPhiInst<'ctx, A, B, C>
{
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> Eq for PointerPhiInst<'ctx, A, B, C> {}
impl<'ctx, A: AddrSpace, B: ModuleBrand, C: Capability> core::hash::Hash
    for PointerPhiInst<'ctx, A, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

// --------------------------------------------------------------------------
// OtherPhiInst<'ctx> -- vector/aggregate phi handle (fully erased)
// --------------------------------------------------------------------------

/// `phi` node whose result type is neither integer, float, nor pointer
/// (a vector, array, or struct). Rediscovery yields this handle so that
/// [`PhiKind::Other`](crate::PhiKind) exposes only the erased read surface
/// — there is no lying `as_int_value()` narrowing (the bug the split
/// [`PhiKind`](crate::PhiKind) exists to remove).
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct OtherPhiInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(OtherPhiInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> OtherPhiInst<'ctx, B, C> {
    fn payload(&self) -> &'ctx PhiData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Phi(p) => p,
                _ => unreachable!("OtherPhiInst invariant: kind is Phi"),
            },
            _ => unreachable!("OtherPhiInst invariant: kind is Instruction"),
        }
    }

    /// Fast-math flags. Mirrors `FPMathOperator::getFastMathFlags`.
    pub fn fast_math_flags(&self) -> FastMathFlags {
        self.payload().fmf.get()
    }

    /// Set the fast-math flags. Mirrors `Instruction::setFastMathFlags`,
    /// which `LLParser::parseInstruction` calls after `parsePHI` returns.
    ///
    /// A `phi` is an `FPMathOperator` only when its result type is
    /// floating-point (scalar or vector), so non-empty flags on any other
    /// result type are refused; upstream reports that as `fast-math-flags
    /// specified for phi without floating-point scalar or vector return
    /// type`.
    pub fn set_fast_math_flags(
        &self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        fmf: FastMathFlags,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        layout.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        crate::operator::require_phi_fast_math(self.as_view().ty(), fmf)?;
        let payload = self.payload();
        if payload.fmf.get() != fmf {
            let edit = layout.publication_authority().begin_semantic_edit()?;
            edit.invalidate_instruction_match(self.id);
            payload.fmf.set(&edit, fmf);
            edit.complete();
        }
        Ok(())
    }

    /// Storable, module-tagged [`OtherPhiInstId`] for this phi.
    #[inline]
    pub fn id(&self) -> OtherPhiInstId<B> {
        OtherPhiInstId::from_raw(self.module.id(), self.id)
    }

    /// Remove the incoming `(value, block)` pair at `index` and return the
    /// removed value — the erased-phi twin of [`PhiInst::remove_incoming`],
    /// with the same upstream-mirroring swap-with-last semantics and the same
    /// non-deleting empty-phi contract.
    pub fn remove_incoming(
        &self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        index: usize,
    ) -> IrResult<Value<'ctx, B, C>>
    where
        C: CanMutate,
    {
        layout.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        phi_remove_incoming(
            layout.publication_authority(),
            self.id,
            self.module,
            self.payload(),
            index,
        )
    }

    /// Number of incoming `(value, block)` edges.
    pub fn incoming_count(&self) -> usize {
        self.payload().incoming.borrow().len()
    }

    /// Read the `(value, block label)` pair at `index`.
    pub fn incoming(&self, index: usize) -> IrResult<(Value<'ctx, B, C>, BlockId<Dyn, B>)> {
        let module = self.module.module();
        let pair = self
            .payload()
            .incoming
            .borrow()
            .get(index)
            .map(|(v, b)| (v.get(), *b))
            .ok_or(crate::IrError::ArgumentIndexOutOfRange {
                index,
                count: self.incoming_count(),
            })?;
        let (vid, bid) = pair;
        let v_data = module.context().value_data(vid);
        let value = Value::from_parts(vid, self.module, v_data.ty);
        let block = BlockId::<Dyn, B>::from_raw(self.module.id(), bid);
        Ok((value, block))
    }

    /// Iterate the `(value, block label)` incoming pairs in declaration
    /// order — the same pairs [`Self::incoming`] yields by index. Mirrors
    /// walking `PHINode::blocks()`/`incoming_values()`. Snapshots the
    /// incoming list up front (like [`SwitchInst::cases`]), so callers may
    /// mutate the phi while iterating.
    pub fn incomings(
        &self,
    ) -> impl ExactSizeIterator<Item = (Value<'ctx, B, C>, BlockId<Dyn, B>)>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, B, C> {
        let module = self.module.module();
        let module_ref = self.module;
        let entries: Vec<(ValueSlot, ValueSlot)> = self
            .payload()
            .incoming
            .borrow()
            .iter()
            .map(|(v, b)| (v.get(), *b))
            .collect();
        entries.into_iter().map(move |(vid, bid)| {
            let v_data = module.context().value_data(vid);
            let value = Value::from_parts(vid, module_ref, v_data.ty);
            let block = BlockId::<Dyn, B>::from_raw(module_ref.id(), bid);
            (value, block)
        })
    }
}

// --------------------------------------------------------------------------
// Unary ops: fneg / freeze / va_arg
// --------------------------------------------------------------------------

/// A scalar or vector observation of [`FnegInst`].
pub type FnegKind<'ctx, B, C = Mutable> = ScalarOrVector<
    FnegInst<'ctx, FloatDyn, B, C>,
    FnegInst<'ctx, VectorShape<FloatDyn, LenDyn>, B, C>,
>;

/// Floating-point negation. LLVM's `UnaryOperator::AssertOK` and
/// `Verifier::visitUnaryOperator` require one operand with the result's type.
/// Negation carries [`FastMathFlags`] but has no binary operand pair.
///
/// ```compile_fail,E0277
/// use llvmkit_ir::{BinaryOperands, DynBrand, FnegInst};
/// fn binary<I: BinaryOperands>(_: I) {}
/// fn negate(op: FnegInst<'_, f32, DynBrand>) {
///     binary(op);
/// }
/// ```
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct FnegInst<'ctx, S: FloatingShape, B: ModuleBrand, C: Capability = Mutable> {
    result: Value<'ctx, B, C>,
    payload: &'ctx FnegInstData,
    shape: core::marker::PhantomData<S>,
}

impl<'ctx, B: ModuleBrand, C: Capability> FnegKind<'ctx, B, C> {
    pub(super) fn classify(
        id: ValueSlot,
        module: ModuleRef<'ctx, B, C>,
        ty: TypeSlot,
        payload: &'ctx FnegInstData,
    ) -> Self {
        let result = Value::from_parts(id, module, ty);
        if module.type_data(ty).as_vector().is_some() {
            Self::Vector(FnegInst::new(result, payload))
        } else {
            Self::Scalar(FnegInst::new(result, payload))
        }
    }

    pub(super) fn as_view(&self) -> InstructionView<'ctx, B, C> {
        match self {
            Self::Scalar(inst) => inst.as_view(),
            Self::Vector(inst) => inst.as_view(),
        }
    }
}

impl<S: FloatingShape, B: ModuleBrand, C: Capability> CapabilityOf for FnegInst<'_, S, B, C> {
    type Capability = C;
}

impl<'ctx, S: FloatingShape, B: ModuleBrand, C: Capability> FnegInst<'ctx, S, B, C> {
    fn new(result: Value<'ctx, B, C>, payload: &'ctx FnegInstData) -> Self {
        Self {
            result,
            payload,
            shape: core::marker::PhantomData,
        }
    }

    pub(super) fn from_live_id(
        id: ValueSlot,
        module: ModuleRef<'ctx, B, C>,
        data: &'ctx ValueData,
    ) -> Self {
        if let ValueKindData::Instruction(inst) = &data.kind
            && let InstructionKindData::Fneg(payload) = &inst.kind
        {
            return Self::new(Value::from_parts(id, module, data.ty), payload);
        }
        unreachable!("FnegId names a floating-point negation")
    }

    /// Erase the floating-point shape and opcode.
    pub fn as_view(self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.result.slot_trusting_same_module(), self.result.module)
    }

    /// The erased result at the same observation capability.
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        self.result
    }

    pub fn id(self) -> FnegId<S, B> {
        FnegId::from_raw(
            self.result.module.id(),
            self.result.slot_trusting_same_module(),
        )
    }

    /// Refine the operand and result together, including exact vector length.
    pub fn try_shape<T: FloatingShape>(self) -> Option<FnegInst<'ctx, T, B, C>> {
        T::matches(self.result.ty()).then_some(FnegInst::new(self.result, self.payload))
    }

    /// Fast-math flags. Mirrors `FPMathOperator::getFastMathFlags`.
    pub fn fast_math_flags(self) -> FastMathFlags {
        self.payload.fmf
    }
}

impl<'ctx, S: FloatingShapeAt<'ctx, B, C>, B: ModuleBrand, C: Capability> FnegInst<'ctx, S, B, C> {
    /// Source operand. Mirrors `UnaryOperator::getOperand(0)`.
    pub fn operand(self) -> S::Value {
        // Rewrites preserve the type. Read the current source, including
        // parser fixups, without another arena lookup or shape check.
        let source = Value::from_parts(
            self.payload.src.get(),
            self.result.module,
            self.result.ty().slot_trusting_same_module(),
        );
        S::project(source, crate::CrateOnly(()))
    }

    pub fn result(self) -> S::Value {
        S::project(self.result, crate::CrateOnly(()))
    }
}

impl<S: FloatingShape, B: ModuleBrand, C: Capability> InstructionSeal for FnegInst<'_, S, B, C> {}

impl<'ctx, S: FloatingShapeAt<'ctx, B, C>, B: ModuleBrand, C: Capability> ProducesValue
    for FnegInst<'ctx, S, B, C>
{
    type ResultValue = S::Value;
    fn result(self) -> Self::ResultValue {
        self.result()
    }
}

/// `freeze` poison/undef-removing operator. Mirrors `FreezeInst`
/// (`Instructions.h`). The result type matches the operand type.
#[derive(Branded)]
pub struct FreezeInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(FreezeInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> FreezeInst<'ctx, B, C> {
    fn payload(self) -> &'ctx FreezeInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Freeze(u) => u,
                _ => unreachable!("FreezeInst invariant: kind is Freeze"),
            },
            _ => unreachable!("FreezeInst invariant: kind is Instruction"),
        }
    }
    /// Source operand. Mirrors `FreezeInst::getOperand(0)`.
    pub fn operand(self) -> Value<'ctx, B, C> {
        let id = self.payload().src.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
}

/// `va_arg` instruction. Mirrors `VaArgInst` (`Instructions.h`).
/// Loads the next argument from a `va_list` pointer; the destination
/// type lives on [`Self::result_type`].
#[derive(Branded)]
pub struct VaArgInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(VaArgInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> VaArgInst<'ctx, B, C> {
    fn payload(self) -> &'ctx VaArgInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::VaArg(u) => u,
                _ => unreachable!("VaArgInst invariant: kind is VaArg"),
            },
            _ => unreachable!("VaArgInst invariant: kind is Instruction"),
        }
    }
    /// `va_list` pointer operand.
    /// Pointer operand (the `va_list`). Statically a pointer, so returned
    /// as [`PointerValue`] rather than the erased [`Value`].
    pub fn pointer(self) -> PointerValue<'ctx, crate::SpaceDyn, B, C> {
        let id = self.payload().src.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        PointerValue::from_value_unchecked(Value::from_parts(id, self.module, data.ty))
    }
    /// Destination type (the second `, T` in `va_arg ptr %vl, T`).
    pub fn result_type(self) -> Type<'ctx, B, C> {
        Type::new(self.ty, self.module)
    }
}

// --------------------------------------------------------------------------
// Aggregate ops: extractvalue / insertvalue
// --------------------------------------------------------------------------

/// `extractvalue` reads a single sub-element of an aggregate by
/// constant indices. Mirrors `ExtractValueInst` (`Instructions.h`).
#[derive(Branded)]
pub struct ExtractValueInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(ExtractValueInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> ExtractValueInst<'ctx, B, C> {
    fn payload(self) -> &'ctx ExtractValueInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::ExtractValue(d) => d,
                _ => unreachable!("ExtractValueInst invariant: kind is ExtractValue"),
            },
            _ => unreachable!("ExtractValueInst invariant: kind is Instruction"),
        }
    }
    /// Aggregate operand. Mirrors `getAggregateOperand`.
    pub fn aggregate(self) -> Value<'ctx, B, C> {
        let id = self.payload().aggregate.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    /// Compile-time index path. Mirrors `ExtractValueInst::indices`.
    pub fn indices(self) -> &'ctx [u32] {
        &self.payload().indices
    }
}

/// `insertvalue` writes a sub-element back into an aggregate by
/// constant indices. Mirrors `InsertValueInst` (`Instructions.h`).
#[derive(Branded)]
pub struct InsertValueInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(InsertValueInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> InsertValueInst<'ctx, B, C> {
    fn payload(self) -> &'ctx InsertValueInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::InsertValue(d) => d,
                _ => unreachable!("InsertValueInst invariant: kind is InsertValue"),
            },
            _ => unreachable!("InsertValueInst invariant: kind is Instruction"),
        }
    }
    pub fn aggregate(self) -> Value<'ctx, B, C> {
        let id = self.payload().aggregate.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn inserted_value(self) -> Value<'ctx, B, C> {
        let id = self.payload().value.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn indices(self) -> &'ctx [u32] {
        &self.payload().indices
    }
}

// --------------------------------------------------------------------------
// Vector ops: extractelement / insertelement / shufflevector
// --------------------------------------------------------------------------

/// `extractelement` reads a single element from a vector. Mirrors
/// `ExtractElementInst` (`Instructions.h`).
#[derive(Branded)]
pub struct ExtractElementInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(ExtractElementInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> ExtractElementInst<'ctx, B, C> {
    fn payload(self) -> &'ctx ExtractElementInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::ExtractElement(d) => d,
                _ => unreachable!("ExtractElementInst invariant: kind is ExtractElement"),
            },
            _ => unreachable!("ExtractElementInst invariant: kind is Instruction"),
        }
    }
    pub fn vector(self) -> Value<'ctx, B, C> {
        let id = self.payload().vector.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn index(self) -> Value<'ctx, B, C> {
        let id = self.payload().index.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
}

/// `insertelement` writes a single element back into a vector.
/// Mirrors `InsertElementInst` (`Instructions.h`).
#[derive(Branded)]
pub struct InsertElementInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(InsertElementInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> InsertElementInst<'ctx, B, C> {
    fn payload(self) -> &'ctx InsertElementInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::InsertElement(d) => d,
                _ => unreachable!("InsertElementInst invariant: kind is InsertElement"),
            },
            _ => unreachable!("InsertElementInst invariant: kind is Instruction"),
        }
    }
    pub fn vector(self) -> Value<'ctx, B, C> {
        let id = self.payload().vector.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn inserted_value(self) -> Value<'ctx, B, C> {
        let id = self.payload().value.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn index(self) -> Value<'ctx, B, C> {
        let id = self.payload().index.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
}

/// `shufflevector` builds a new vector by selecting elements from two
/// input vectors per a constant integer mask. Mirrors
/// `ShuffleVectorInst` (`Instructions.h`).
#[derive(Branded)]
pub struct ShuffleVectorInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(ShuffleVectorInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> ShuffleVectorInst<'ctx, B, C> {
    fn payload(self) -> &'ctx ShuffleVectorInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::ShuffleVector(d) => d,
                _ => unreachable!("ShuffleVectorInst invariant: kind is ShuffleVector"),
            },
            _ => unreachable!("ShuffleVectorInst invariant: kind is Instruction"),
        }
    }
    pub fn lhs(self) -> Value<'ctx, B, C> {
        let id = self.payload().lhs.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn rhs(self) -> Value<'ctx, B, C> {
        let id = self.payload().rhs.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    /// Shuffle mask. Mirrors `ShuffleVectorInst::getShuffleMask`.
    ///
    /// Upstream's `-1` poison entries are [`ShuffleMaskElem::Poison`] here, so
    /// a consumer names the case rather than testing a sign.
    pub fn mask(self) -> &'ctx [ShuffleMaskElem] {
        &self.payload().mask
    }
}

// The two operand predicates take no handle, so the impl's own capability
// means nothing to them: each operand carries its own, and they sit on the
// `Mutable` (default) impl so that `ShuffleVectorInst::is_valid_operands(..)`
// infers its `Self` without a turbofish.
impl<'ctx, B: ModuleBrand + 'ctx> ShuffleVectorInst<'ctx, B> {
    /// Mirrors `ShuffleVectorInst::isValidOperands(const Value *V1, const
    /// Value *V2, ArrayRef<int> Mask)` (`Instructions.cpp`) — the
    /// **decoded-mask** overload. It is what the
    /// `ShuffleVectorInst(Value *, Value *, ArrayRef<int>, ...)` constructor
    /// asserts on, what `ConstantExpr::getShuffleVector` asserts on, and what
    /// `Verifier::visitShuffleVectorInst` calls.
    ///
    /// It is **not** the same predicate as
    /// [`Self::is_valid_operands_with_constant_mask`]: only that one has the
    /// `undef` / `zeroinitializer` early `return true` that precedes every
    /// scalable test.
    ///
    /// Two spellings change because Rust forces them; neither changes the
    /// logic.
    ///
    /// * `Elem != PoisonMaskElem` is [`ShuffleMaskElem::Lane`], and
    ///   `Mask[0] != 0 && Mask[0] != PoisonMaskElem` is the pair of variant
    ///   tests below. [`ShuffleMaskElem`] has exactly two cases, so the
    ///   translation is exact — there is no second negative sentinel in the IR
    ///   alphabet (`SM_SentinelZero` belongs to code generation, which is out
    ///   of scope; `docs/divergences.md` entry 69).
    /// * `Mask[0]` on an empty mask is `ArrayRef::operator[]`'s bounds
    ///   assertion. A crate that forbids runtime panics cannot abort, so the
    ///   empty scalable mask answers `false` — the verdict LLVM reaches one
    ///   step later anyway, since the constructor then calls
    ///   `VectorType::get(EltTy, 0, /*Scalable=*/true)`, whose own assertion
    ///   rejects a zero minimum element count.
    ///
    /// The operands are read only, so each may be of any capability.
    pub fn is_valid_operands<C1: Capability, C2: Capability>(
        v1: Value<'ctx, B, C1>,
        v2: Value<'ctx, B, C2>,
        mask: &[ShuffleMaskElem],
    ) -> bool {
        // Read at one capability, so the operand types compare.
        let (v1, v2) = (v1.read_only(), v2.read_only());
        // V1 and V2 must be vectors of the same type.
        //
        // The same read also yields upstream's
        // `cast<VectorType>(V1->getType())->getElementCount().getKnownMinValue()`,
        // which `TypeData::as_vector` already returns for both vector kinds.
        let Some((_, v1_size, v1_scalable)) = v1.ty().data().as_vector() else {
            return false;
        };
        if v1.ty() != v2.ty() {
            return false;
        }

        // Make sure the mask elements make sense.
        //
        // `V1Size * 2` is `int` arithmetic upstream; widening to `u64` keeps
        // the comparison exact for every `u32` lane count instead of wrapping.
        let bound = u64::from(v1_size.get()) * 2;
        for element in mask {
            if let ShuffleMaskElem::Lane(lane) = *element
                && u64::from(lane) >= bound
            {
                return false;
            }
        }

        if v1_scalable {
            let Some(&first) = mask.first() else {
                return false;
            };
            if (first != ShuffleMaskElem::Lane(0) && first != ShuffleMaskElem::Poison)
                || !mask.iter().all(|element| *element == first)
            {
                return false;
            }
        }

        true
    }

    /// Mirrors `ShuffleVectorInst::isValidOperands(const Value *V1, const
    /// Value *V2, const Value *Mask)` (`Instructions.cpp`) — the
    /// **constant-mask** overload, the one `LLParser::parseShuffleVector`
    /// calls before the mask is decoded.
    ///
    /// The difference from [`Self::is_valid_operands`] is load-bearing: the
    /// `undef` / `zeroinitializer` early `return true` in the tail (the
    /// crate-internal `valid_shufflevector_mask_constant`)
    /// precedes every scalable test, which is precisely why a scalable
    /// `zeroinitializer` mask is accepted while
    /// `if (isa<ScalableVectorType>(MaskTy)) return false;` two lines below it
    /// refuses every other scalable mask.
    ///
    /// `mask` is a `Value`, not a `Constant`, because upstream's is: a
    /// non-constant mask reaches the routine's closing `return false` rather
    /// than being refused earlier.
    ///
    /// The operands are read only, so each may be of any capability.
    pub fn is_valid_operands_with_constant_mask<C1: Capability, C2: Capability, C3: Capability>(
        v1: Value<'ctx, B, C1>,
        v2: Value<'ctx, B, C2>,
        mask: Value<'ctx, B, C3>,
    ) -> bool {
        // Read at one capability, so the operand types compare.
        let (v1, v2, mask) = (v1.read_only(), v2.read_only(), mask.read_only());
        // V1 and V2 must be vectors of the same type.
        let Some((_, v1_size, v1_scalable)) = v1.ty().data().as_vector() else {
            return false;
        };
        if v1.ty() != v2.ty() {
            return false;
        }

        // Mask must be vector of i32, and must be the same kind of vector as
        // the input vectors.
        let Some((mask_elem, _, mask_scalable)) = mask.ty().data().as_vector() else {
            return false;
        };
        if Type::new(mask_elem, mask.ty().module()).data().as_integer() != Some(32)
            || mask_scalable != v1_scalable
        {
            return false;
        }

        // Check to see if Mask is valid.
        //
        // No upstream counterpart: upstream's three operands are `Value *`s in
        // one `LLVMContext`, while a shared brand ([`DynBrand`], or a re-issued
        // named brand) lets a handle from another module reach here with a slot
        // that means something else in this arena. The two operand types are
        // already covered — `Type`'s equality compares the `ModuleId` as well as
        // the slot — but the mask's slot is read against V1's module below, so
        // it needs the tag test the crate spells `IrError::ForeignValueId`
        // elsewhere. A predicate has no error channel, and a mask belonging to a
        // different module is not a valid operand of this shuffle, so it joins
        // the routine's other rejections — through the checked door, whose
        // refusal is that tag test.
        let Ok(mask_slot) = mask.slot_in(v1.module.id()) else {
            return false;
        };
        crate::constants::valid_shufflevector_mask_constant(
            v1.ty().module().core_ref(),
            mask_slot,
            v1_size.get(),
            v1_scalable,
        )
    }
}

// --------------------------------------------------------------------------
// Atomic ops: fence / cmpxchg / atomicrmw
// --------------------------------------------------------------------------

/// `fence` instruction. Mirrors `FenceInst` (`Instructions.h`).
/// No SSA operands; carries memory ordering and synchronization scope.
#[derive(Branded)]
pub struct FenceInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(FenceInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> FenceInst<'ctx, B, C> {
    fn payload(self) -> &'ctx FenceInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Fence(d) => d,
                _ => unreachable!("FenceInst invariant: kind is Fence"),
            },
            _ => unreachable!("FenceInst invariant: kind is Instruction"),
        }
    }
    /// Memory ordering. Mirrors `FenceInst::getOrdering`.
    pub fn ordering(self) -> FenceOrdering {
        self.payload().ordering
    }
    /// Synchronization scope. Mirrors `FenceInst::getSyncScopeID`.
    pub fn sync_scope(self) -> SyncScope {
        self.payload().sync_scope.clone()
    }
}

/// A compare-exchange's comparison and replacement values. Both have the
/// same exact LLVM type, including when their shape markers are dynamic.
///
/// ```compile_fail,E0451
/// use llvmkit_ir::{CmpXchgOperandPair, IntDyn, IntValue, ModuleBrand};
/// fn forge<'ctx, B: ModuleBrand>(
///     compare: IntValue<'ctx, IntDyn, B>,
///     replacement: IntValue<'ctx, IntDyn, B>,
/// ) -> CmpXchgOperandPair<IntValue<'ctx, IntDyn, B>> {
///     CmpXchgOperandPair { compare, replacement }
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct CmpXchgOperandPair<V: Copy> {
    compare: V,
    replacement: V,
}

impl<V: Copy> CmpXchgOperandPair<V> {
    /// Value to compare with the one read from memory.
    #[inline]
    pub fn compare(self) -> V {
        self.compare
    }

    /// Value to install when the comparison succeeds.
    #[inline]
    pub fn replacement(self) -> V {
        self.replacement
    }

    /// Project both operands through the category already established for
    /// their common type.
    #[inline]
    fn project<W: Copy>(self, project: impl Fn(V) -> W) -> CmpXchgOperandPair<W> {
        CmpXchgOperandPair {
            compare: project(self.compare),
            replacement: project(self.replacement),
        }
    }
}

/// The operand pair of a classified compare-exchange.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub enum CmpXchgOperands<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    /// Two scalar integers of the same exact width.
    Integer(CmpXchgOperandPair<IntValue<'ctx, IntDyn, B, C>>),
    /// Two scalar pointers in the same exact address space.
    Pointer(CmpXchgOperandPair<PointerValue<'ctx, SpaceDyn, B, C>>),
    /// A shared type outside LLVM's permitted scalar integer and pointer
    /// domain. This can occur in unverified IR.
    Ineligible(CmpXchgOperandPair<Value<'ctx, B, C>>),
}

/// `cmpxchg` atomic compare-and-swap. Mirrors `AtomicCmpXchgInst`
/// (`Instructions.h`). Result type is the literal struct
/// `{ <access type>, i1 }`.
#[derive(Branded)]
pub struct AtomicCmpXchgInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(AtomicCmpXchgInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> AtomicCmpXchgInst<'ctx, B, C> {
    fn payload(self) -> &'ctx AtomicCmpXchgInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::AtomicCmpXchg(d) => d,
                _ => unreachable!("AtomicCmpXchgInst invariant: kind is AtomicCmpXchg"),
            },
            _ => unreachable!("AtomicCmpXchgInst invariant: kind is Instruction"),
        }
    }
    /// Pointer operand. Statically a pointer for this opcode, so returned
    /// as [`PointerValue`] rather than the erased [`Value`].
    pub fn pointer(self) -> PointerValue<'ctx, crate::SpaceDyn, B, C> {
        let id = self.payload().ptr.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        PointerValue::from_value_unchecked(Value::from_parts(id, self.module, data.ty))
    }
    /// The common type of the comparison, replacement, and old-value result
    /// field. The access type is independent of the address's pointer type.
    #[inline]
    pub fn access_type(self) -> Type<'ctx, B, C> {
        Type::new(
            self.module.value_data(self.payload().cmp.get()).ty,
            self.module,
        )
    }

    /// Project the comparison and replacement at their shared exact type.
    /// Construction establishes equality, and operand replacement preserves
    /// it. The category alone does not establish atomic size eligibility.
    pub fn operands(self) -> CmpXchgOperands<'ctx, B, C> {
        let payload = self.payload();
        let compare = payload.cmp.get();
        let ty = self.module.value_data(compare).ty;
        let pair = CmpXchgOperandPair {
            compare: Value::from_parts(compare, self.module, ty),
            replacement: Value::from_parts(payload.new_val.get(), self.module, ty),
        };
        match self.module.type_data(ty) {
            TypeData::Integer { .. } => {
                CmpXchgOperands::Integer(pair.project(IntValue::from_value_unchecked))
            }
            TypeData::Pointer { .. } => {
                CmpXchgOperands::Pointer(pair.project(PointerValue::from_value_unchecked))
            }
            _ => CmpXchgOperands::Ineligible(pair),
        }
    }

    /// The aggregate SSA result `{ old, i1 }`. Reading either SSA component
    /// separately requires extraction.
    #[inline]
    pub fn result(self) -> StructValue<'ctx, B, C> {
        StructValue::from_value_unchecked(self.to_erased())
    }
    pub fn align(self) -> Option<Align> {
        self.payload().align.align()
    }
    pub fn success_ordering(self) -> CmpXchgSuccessOrdering {
        self.payload().success_ordering
    }
    pub fn failure_ordering(self) -> CmpXchgFailureOrdering {
        self.payload().failure_ordering
    }
    pub fn sync_scope(self) -> SyncScope {
        self.payload().sync_scope.clone()
    }
    pub fn is_weak(self) -> bool {
        self.payload().weak
    }
    pub fn is_volatile(self) -> bool {
        self.payload().volatile
    }
}

impl<B: ModuleBrand, C: Capability> InstructionSeal for AtomicCmpXchgInst<'_, B, C> {}

impl<'ctx, B: ModuleBrand, C: Capability> ProducesValue for AtomicCmpXchgInst<'ctx, B, C> {
    type ResultValue = StructValue<'ctx, B, C>;

    #[inline]
    fn result(self) -> Self::ResultValue {
        self.result()
    }
}

/// The value operand and old-value result of the same atomic update.
/// Both have the same exact LLVM type, including under dynamic markers.
///
/// ```compile_fail,E0451
/// use llvmkit_ir::{AtomicRmwValuePair, IntDyn, IntValue, ModuleBrand};
/// fn forge<'ctx, B: ModuleBrand>(
///     operand: IntValue<'ctx, IntDyn, B>,
///     result: IntValue<'ctx, IntDyn, B>,
/// ) -> AtomicRmwValuePair<IntValue<'ctx, IntDyn, B>> {
///     AtomicRmwValuePair { operand, result }
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct AtomicRmwValuePair<V: Copy> {
    operand: V,
    result: V,
}

impl<V: Copy> AtomicRmwValuePair<V> {
    /// The value supplied to the selected operation.
    #[inline]
    pub fn value_operand(self) -> V {
        self.operand
    }

    /// The value read from memory before applying the update.
    #[inline]
    pub fn result(self) -> V {
        self.result
    }

    #[inline]
    fn project<W: Copy>(self, project: impl Fn(V) -> W) -> AtomicRmwValuePair<W> {
        AtomicRmwValuePair {
            operand: project(self.operand),
            result: project(self.result),
        }
    }
}

impl<B: ModuleBrand, C: Capability> AtomicRmwValuePair<VectorValue<'_, FloatDyn, LenDyn, B, C>> {
    /// The exact count of the fixed-vector operand and result.
    pub fn lane_count(self) -> core::num::NonZeroU32 {
        self.result.ty().min_len()
    }
}

/// The value operand and old-value result of a classified `atomicrmw`.
///
/// Each typed branch establishes the operation's permitted LLVM type
/// category and preserves the exact operand/result relationship. Atomic
/// access size and alignment have separate verification requirements.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub enum AtomicRmwValues<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    /// A scalar integer operand and result, with the same exact width.
    ScalarInteger(AtomicRmwValuePair<IntValue<'ctx, IntDyn, B, C>>),
    /// A scalar pointer exchange, with one exact value address space.
    ScalarPointer(AtomicRmwValuePair<PointerValue<'ctx, SpaceDyn, B, C>>),
    /// A scalar floating-point operand and result, with the same format.
    ScalarFloat(AtomicRmwValuePair<FloatValue<'ctx, FloatDyn, B, C>>),
    /// A fixed FP vector, with the same element format and exact lane count.
    FixedFloatVector(AtomicRmwValuePair<VectorValue<'ctx, FloatDyn, LenDyn, B, C>>),
    /// The value category is incompatible with the selected operation in
    /// unverified IR. The operand and result still have the same type.
    Ineligible(AtomicRmwValuePair<Value<'ctx, B, C>>),
}

/// `atomicrmw` read-modify-write. Mirrors `AtomicRMWInst`
/// (`Instructions.h`).
#[derive(Branded)]
pub struct AtomicRmwInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(AtomicRmwInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> AtomicRmwInst<'ctx, B, C> {
    fn payload(self) -> &'ctx AtomicRmwInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::AtomicRmw(d) => d,
                _ => unreachable!("AtomicRmwInst invariant: kind is AtomicRmw"),
            },
            _ => unreachable!("AtomicRmwInst invariant: kind is Instruction"),
        }
    }
    pub fn operation(self) -> AtomicRmwBinOp {
        self.payload().op
    }
    /// Pointer operand. Statically a pointer for this opcode, so returned
    /// as [`PointerValue`] rather than the erased [`Value`].
    pub fn pointer(self) -> PointerValue<'ctx, crate::SpaceDyn, B, C> {
        let id = self.payload().ptr.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        PointerValue::from_value_unchecked(Value::from_parts(id, self.module, data.ty))
    }
    /// The exact type shared by the value operand and old-value result.
    /// It is independent of the address pointer's type.
    #[inline]
    pub fn access_type(self) -> Type<'ctx, B, C> {
        Type::new(self.ty, self.module)
    }

    /// Project the operand and old-value result by the operation's word
    /// category. Construction fixes their shared type, and checked
    /// replacements preserve it.
    pub fn values(self) -> AtomicRmwValues<'ctx, B, C> {
        use crate::atomicrmw_binop::AtomicRmwValueKind;

        let payload = self.payload();
        let pair = AtomicRmwValuePair {
            operand: Value::from_parts(payload.value.get(), self.module, self.ty),
            result: self.to_erased(),
        };
        match payload.op.value_kind(self.access_type()) {
            Some(AtomicRmwValueKind::ScalarInteger) => {
                AtomicRmwValues::ScalarInteger(pair.project(IntValue::from_value_unchecked))
            }
            Some(AtomicRmwValueKind::ScalarPointer) => {
                AtomicRmwValues::ScalarPointer(pair.project(PointerValue::from_value_unchecked))
            }
            Some(AtomicRmwValueKind::ScalarFloat) => {
                AtomicRmwValues::ScalarFloat(pair.project(FloatValue::from_value_unchecked))
            }
            Some(AtomicRmwValueKind::FixedFloatVector) => {
                AtomicRmwValues::FixedFloatVector(pair.project(VectorValue::from_value_unchecked))
            }
            None => AtomicRmwValues::Ineligible(pair),
        }
    }

    /// Replace the value and both use edges under exclusive layout authority.
    /// Owner, liveness and type checks precede publication. For an
    /// instruction in a function, local operands must belong to it.
    pub fn set_value_operand<C2: Capability>(
        self,
        key: &mut crate::LayoutToken<'ctx, B>,
        value: Value<'ctx, B, C2>,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        key.admit(self.module.id())?;
        self.module.require_live(self.id)?;
        // Boundary: the caller's value, of any capability, admitted before
        // its type or slot is read and re-minted at this handle's capability.
        let value = value.admitted_at(self.module)?;
        // Internal: admitted just above.
        let value_id = value.slot_trusting_same_module();
        let expected = Type::new(self.ty, self.module);
        let got = value.ty();
        if got != expected {
            return Err(crate::IrError::TypeIdentityMismatch {
                expected: expected.rendered(),
                got: got.rendered(),
            });
        }
        let payload = self.payload();
        let old_id = payload.value.get();
        if old_id == value_id {
            return Ok(());
        }
        if let Some(owner) = self.to_erased().local_parent_function_id() {
            value.require_operand_owner(owner)?;
        }
        let edit = key.publication_authority().begin_semantic_edit()?;
        // AtomicRMWInst::getValOperand is operand 1. In an exchange the
        // pointer may name the same value and must retain its own use.
        edit.invalidate_instruction_match(self.id);
        payload.value.set(&edit, value_id);
        edit.remove_use(old_id, ValueUse::Instruction(self.id));
        edit.add_use(value_id, ValueUse::Instruction(self.id));
        edit.complete();
        Ok(())
    }
    pub fn align(self) -> Option<Align> {
        self.payload().align.align()
    }
    pub fn ordering(self) -> AtomicRmwOrdering {
        self.payload().ordering
    }
    pub fn sync_scope(self) -> SyncScope {
        self.payload().sync_scope.clone()
    }
    pub fn is_volatile(self) -> bool {
        self.payload().volatile
    }
}

// --------------------------------------------------------------------------
// Variable-arity terminators: switch / indirectbr
// --------------------------------------------------------------------------

/// `switch` terminator. Mirrors `SwitchInst` (`Instructions.h`).
///
/// The `P: TermOpenState` parameter (default
/// [`Open`](TermOpen)) tracks whether this handle view can edit the case list.
/// `add_case` is gated to `P = Open`; `finish` moves the open handle and
/// returns a `Closed` view. Rediscovery through opcode discriminators is closed.
///
/// The `W: IntWidth` parameter (default [`IntDyn`]) threads the condition's
/// integer width. On a statically-typed switch (`W = i32`, …), every case
/// added through [`add_case`](SwitchInst::add_case) must have the SAME width
/// `W` — a wrong-width case is a *compile* error (there is no
/// `IntoIntValue<'ctx, W, B>` impl for the mismatched value). The erased
/// `W = IntDyn` flavour (produced by the parser / SSA builder via the
/// width-erased [`switch_dyn`](crate::IrBuilder::switch_dyn)) keeps the
/// runtime [`crate::IrError::TypeMismatch`] check instead. `W` is the LAST parameter
/// and defaults to `IntDyn`, so width-agnostic `SwitchInst<'ctx, P, B>`
/// annotations keep resolving to the erased flavour unchanged. The capability
/// `C` (default [`Mutable`]) follows `W`, so the same annotations keep
/// resolving to a `Mutable` handle.
#[derive(Branded)]
#[branded(Debug)]
pub struct SwitchInst<
    'ctx,
    P: TermOpenState,
    B: ModuleBrand,
    W: IntWidth = IntDyn,
    C: Capability = Mutable,
> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    state: P,
    _w: core::marker::PhantomData<W>,
}

impl<'ctx, P: TermOpenState, B: ModuleBrand, W: IntWidth, C: Capability> PartialEq
    for SwitchInst<'ctx, P, B, W, C>
{
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, P: TermOpenState, B: ModuleBrand, W: IntWidth, C: Capability> Eq
    for SwitchInst<'ctx, P, B, W, C>
{
}
impl<'ctx, P: TermOpenState, B: ModuleBrand, W: IntWidth, C: Capability> core::hash::Hash
    for SwitchInst<'ctx, P, B, W, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

impl<'ctx, P: TermOpenState, B: ModuleBrand + 'ctx, W: IntWidth, C: Capability>
    SwitchInst<'ctx, P, B, W, C>
{
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot, state: P) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            state,
            _w: core::marker::PhantomData,
        }
    }
    #[inline]
    fn into_closed(self) -> SwitchInst<'ctx, TermClosed, B, W, C> {
        SwitchInst {
            id: self.id,
            module: self.module,
            ty: self.ty,
            state: TermClosed(()),
            _w: core::marker::PhantomData,
        }
    }
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle.
    ///
    /// Borrows rather than consumes.
    #[inline]
    pub fn to_erased(&self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }
    fn payload(&self) -> &'ctx SwitchInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Switch(d) => d,
                _ => unreachable!("SwitchInst invariant: kind is Switch"),
            },
            _ => unreachable!("SwitchInst invariant: kind is Instruction"),
        }
    }
    pub fn condition(&self) -> Value<'ctx, B, C> {
        let id = self.payload().cond.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn default_destination(&self) -> BlockId<Dyn, B> {
        BlockId::<Dyn, B>::from_raw(self.module.id(), self.payload().default_bb.get())
    }
    pub fn case_count(&self) -> usize {
        self.payload().cases.borrow().len()
    }
    /// Iterate the `(case_value, target_block)` entries in declaration
    /// order. Mirrors walking `SwitchInst::cases()`.
    pub fn cases(
        &self,
    ) -> impl ExactSizeIterator<Item = (Value<'ctx, B, C>, BlockId<Dyn, B>)>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, P, B, W, C> {
        let module = self.module.module();
        let module_ref = self.module;
        let entries: Vec<(ValueSlot, ValueSlot)> = self
            .payload()
            .cases
            .borrow()
            .iter()
            .map(|(v, b)| (v.get(), *b))
            .collect();
        entries.into_iter().map(move |(vid, bid)| {
            let v_data = module.context().value_data(vid);
            let value = Value::from_parts(vid, module_ref, v_data.ty);
            let block = BlockId::<Dyn, B>::from_raw(module_ref.id(), bid);
            (value, block)
        })
    }
}

// The open-switch surface exists only on a `Mutable` handle (the `C`
// default): an open switch is minted by the builder alone, and every method
// here edits the case list.
impl<'ctx, B: ModuleBrand + 'ctx, W: IntWidth> SwitchInst<'ctx, TermOpen<'_>, B, W> {
    /// Consume the open switch and return its [`TermClosed`] view, preserving
    /// the condition width `W`. Mirrors the implicit "switch is finalised"
    /// convention upstream where the verifier subsequently runs
    /// `Verifier::visitSwitchInst`.
    #[inline]
    pub fn finish(self) -> SwitchInst<'ctx, TermClosed, B, W> {
        self.into_closed()
    }

    /// Shared case-append body for the *public* `add_case` flavours: validate,
    /// reject a parameterised target, then record. Both flavours funnel
    /// through here once their width discipline (compile-time for static `W`,
    /// runtime for [`IntDyn`]) has been discharged.
    ///
    /// A case edge added this way carries no block arguments, so its target
    /// must not be a **parameterised** block — the same guard the plain
    /// terminator builders apply, reported as
    /// [`crate::IrError::PhiArgArityMismatch`]. The argument-carrying route is
    /// [`IrBuilder::switch_with_args`](crate::IrBuilder::switch_with_args)
    /// (and its erased twin), which spells every case at the call and hands
    /// back an already-[`TermClosed`] switch — so a `switch` reaching a
    /// parameterised block either carries that block's arguments or does not
    /// build.
    fn push_case_checked<R, Target>(self, v: Value<'ctx, B>, target: Target) -> IrResult<Self>
    where
        R: ReturnMarker,
        Target: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let target = self.validate_case(v, target)?;
        // Internal: `validate_case` admitted the target against this module.
        require_no_block_parameters(self.module, target.slot_trusting_same_module())?;
        self.record_case(v, target)
    }

    /// Check a case value against the switch condition and resolve its target
    /// label. Runs before anything is recorded, so a rejected case leaves the
    /// case list untouched.
    ///
    /// Defence in depth: the case value's runtime type must still equal the
    /// condition's. For a typed switch this is guaranteed by the
    /// `IntoIntValue<'ctx, W, B>` bound; for the erased switch it is the
    /// primary check (mirrors `Verifier::visitSwitchInst`).
    fn validate_case<R, Target>(
        &self,
        v: Value<'ctx, B>,
        target: Target,
    ) -> IrResult<BasicBlockLabel<'ctx, R, B>>
    where
        R: ReturnMarker,
        Target: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module = self.module.module();
        self.module.require_live(self.id)?;
        let cond_ty = self.payload().cond.get();
        let cond_ty = module.context().value_data(cond_ty).ty;
        // Both the typed and erased `add_case` admitted `v` against this module.
        if v.ty().slot_trusting_same_module() != cond_ty {
            return Err(crate::IrError::TypeMismatch {
                expected: Type::new(cond_ty, self.module).kind_label(),
                got: v.ty().kind_label(),
            });
        }
        target.into_basic_block_label(self.module)
    }

    /// Push `(case_value_id, target)` onto the case list and register the
    /// switch as a user of both operands under one pending edit.
    fn record_case<R: ReturnMarker>(
        self,
        v: Value<'ctx, B>,
        target: BasicBlockLabel<'ctx, R, B>,
    ) -> IrResult<Self> {
        // Both independently supplied operands have already been admitted.
        let v_id = v.slot_trusting_same_module();
        let target_id = target.slot_trusting_same_module();
        crate::instr_types::HungOffOperands::Switch.require_room(self.case_count(), 1)?;
        let edit = self.state.publication_authority().begin_semantic_edit()?;
        edit.invalidate_instruction_match(self.id);
        self.payload().cases.write(&edit).push((
            crate::publication_cell::PublicationCell::new(v_id),
            target_id,
        ));
        edit.add_use(v_id, ValueUse::Instruction(self.id));
        // LLVM 22 stores the case constant in its extra-values array and
        // the destination as an operand. llvmkit registers both references.
        edit.add_use(target_id, ValueUse::Instruction(self.id));
        edit.complete();
        Ok(self)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> SwitchInst<'ctx, TermOpen<'_>, B, IntDyn> {
    /// Append a `(case_value, target)` entry to a width-erased switch.
    /// Mirrors `SwitchInst::addCase`. Returns `Self` so calls chain.
    ///
    /// This is the erased flavour used by the parser and SSA builder: the
    /// case value is accepted as any [`IsValue`] and its width is checked
    /// against the condition at RUNTIME (the same
    /// [`crate::IrError::TypeMismatch`] LLVM's verifier would raise). The typed
    /// flavour on a `SwitchInst<'ctx, TermOpen<'_>, B, W>` for a static `W`
    /// makes a wrong-width case a compile error instead.
    ///
    /// Errors with [`crate::IrError::ForeignValueId`] if `case_value` belongs
    /// to another module.
    pub fn add_case<V, R, Target>(self, case_value: V, target: Target) -> IrResult<Self>
    where
        V: IsValue<'ctx, B>,
        R: ReturnMarker,
        Target: IntoBasicBlockLabel<'ctx, R, B>,
    {
        // Boundary: the caller's case value, of any capability, admitted
        // against this switch's module before it is validated.
        let v = case_value.as_erased().admitted_at(self.module)?;
        self.push_case_checked(v, target)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, W: StaticIntWidth> SwitchInst<'ctx, TermOpen<'_>, B, W> {
    /// Append a `(case_value, target)` entry to a statically-typed switch.
    /// Mirrors `SwitchInst::addCase`. Returns `Self` so calls chain.
    ///
    /// The case value must have the SAME width `W` as the condition:
    /// `V: IntoIntValue<'ctx, W, B>`. An `IntValue<'ctx, i64, B>` (or a
    /// bare `i64` literal) on a `W = i32` switch has no such impl, so the
    /// mismatch is a *compile* error rather than the runtime
    /// [`crate::IrError::TypeMismatch`] the erased flavour reports. A runtime
    /// type-equality backstop still runs as defence in depth.
    pub fn add_case<V, R, Target>(self, case_value: V, target: Target) -> IrResult<Self>
    where
        V: IntoIntValue<'ctx, W, B>,
        R: ReturnMarker,
        Target: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.module;
        let v = IsValue::as_erased(case_value.into_int_value(module_ref)?);
        self.push_case_checked(v, target)
    }
}

/// `indirectbr` terminator. Mirrors `IndirectBrInst`
/// (`Instructions.h`). The address operand selects one of the
/// declared destination blocks at runtime.
#[derive(Branded)]
#[branded(Debug)]
pub struct IndirectBrInst<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    state: P,
}

impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> PartialEq
    for IndirectBrInst<'ctx, P, B, C>
{
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> Eq for IndirectBrInst<'ctx, P, B, C> {}
impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> core::hash::Hash
    for IndirectBrInst<'ctx, P, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

impl<'ctx, P: TermOpenState, B: ModuleBrand + 'ctx, C: Capability> IndirectBrInst<'ctx, P, B, C> {
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot, state: P) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            state,
        }
    }
    #[inline]
    fn into_closed(self) -> IndirectBrInst<'ctx, TermClosed, B, C> {
        IndirectBrInst {
            id: self.id,
            module: self.module,
            ty: self.ty,
            state: TermClosed(()),
        }
    }
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle.
    ///
    /// Borrows rather than consumes.
    #[inline]
    pub fn to_erased(&self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }
    fn payload(&self) -> &'ctx IndirectBrInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::IndirectBr(d) => d,
                _ => unreachable!("IndirectBrInst invariant: kind is IndirectBr"),
            },
            _ => unreachable!("IndirectBrInst invariant: kind is Instruction"),
        }
    }
    pub fn address(&self) -> Value<'ctx, B, C> {
        let id = self.payload().addr.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn destination_count(&self) -> usize {
        self.payload().destinations.borrow().len()
    }
    /// Iterate the destination blocks in declaration order. Mirrors
    /// walking `IndirectBrInst::successors()`.
    pub fn destinations(
        &self,
    ) -> impl ExactSizeIterator<Item = BlockId<Dyn, B>>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, P, B, C> {
        let module_ref = self.module;
        let ids: Vec<ValueSlot> = self.payload().destinations.borrow().clone();
        ids.into_iter()
            .map(move |bid| BlockId::<Dyn, B>::from_raw(module_ref.id(), bid))
    }
}

// The open surface exists only on a `Mutable` handle (the `C` default): an
// open `indirectbr` is minted by the builder alone.
impl<'ctx, B: ModuleBrand + 'ctx> IndirectBrInst<'ctx, TermOpen<'_>, B> {
    /// Append a destination block. Mirrors `IndirectBrInst::addDestination`.
    ///
    /// An `indirectbr` edge carries no block arguments and has no
    /// argument-carrying form — the address picks the destination at run time,
    /// so there is nothing to attach a per-edge argument list to. A
    /// **parameterised** destination (one from
    /// [`IrBuilder::append_block_with_params`](crate::IrBuilder::append_block_with_params)
    /// or its siblings) is therefore rejected outright with
    /// [`crate::IrError::PhiArgArityMismatch`], the documented restriction the
    /// block-argument design called for. A block that merely *contains* phis is
    /// unaffected, so the classic phi-with-`indirectbr` shape still parses and
    /// round-trips from `.ll`.
    pub fn add_destination<R, Target>(self, target: Target) -> IrResult<Self>
    where
        R: ReturnMarker,
        Target: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let target = target.into_basic_block_label(self.module)?;
        // Internal: admitted by `into_basic_block_label` just above.
        let target_id = target.slot_trusting_same_module();
        require_no_block_parameters(self.module, target_id)?;
        self.module.require_live(self.id)?;
        crate::instr_types::HungOffOperands::IndirectBr
            .require_room(self.destination_count(), 1)?;
        let edit = self.state.publication_authority().begin_semantic_edit()?;
        self.payload().destinations.write(&edit).push(target_id);
        // `IndirectBrInst::addDestination` appends a real operand.
        edit.add_use(target_id, ValueUse::Instruction(self.id));
        edit.complete();
        Ok(self)
    }
    /// Consume the open `indirectbr` and return its [`TermClosed`] view.
    #[inline]
    pub fn finish(self) -> IndirectBrInst<'ctx, TermClosed, B> {
        self.into_closed()
    }
}

// --------------------------------------------------------------------------
// EH-call terminators: invoke / callbr
// --------------------------------------------------------------------------

/// `invoke` terminator. Mirrors `InvokeInst` (`Instructions.h`).
/// Like [`CallInst`] but transfers control to one of two label
/// successors (`normal` / `unwind`). The `R` parameter mirrors
/// [`CallInst`]'s typed-return marker.
#[derive(Branded)]
#[branded(Debug)]
pub struct InvokeInst<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    _r: core::marker::PhantomData<R>,
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Clone for InvokeInst<'ctx, R, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Copy for InvokeInst<'ctx, R, B, C> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> PartialEq for InvokeInst<'ctx, R, B, C> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Eq for InvokeInst<'ctx, R, B, C> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> core::hash::Hash
    for InvokeInst<'ctx, R, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> InvokeInst<'ctx, R, B, C> {
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            _r: core::marker::PhantomData,
        }
    }
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle. The handle is `Copy`, so it
    /// stays usable afterwards.
    #[inline]
    pub fn to_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }
    /// Re-tag the return marker. Crate-internal: both
    /// [`crate::IrBuilder::invoke_dyn`] (caller-asserted `R2`) and
    /// the typed [`crate::IrBuilder::invoke`] (marker derived
    /// from the callee's `Ret::Marker`) flow through this.
    #[inline]
    pub(super) fn retag<R2: ReturnMarker>(self) -> InvokeInst<'ctx, R2, B, C> {
        InvokeInst {
            id: self.id,
            module: self.module,
            ty: self.ty,
            _r: core::marker::PhantomData,
        }
    }
    /// Erase the return marker.
    #[inline]
    pub fn as_dyn(self) -> InvokeInst<'ctx, Dyn, B, C> {
        self.retag::<Dyn>()
    }
    fn payload(self) -> &'ctx InvokeInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Invoke(d) => d,
                _ => unreachable!("InvokeInst invariant: kind is Invoke"),
            },
            _ => unreachable!("InvokeInst invariant: kind is Instruction"),
        }
    }
    pub fn callee(self) -> Value<'ctx, B, C> {
        let id = self.payload().callee.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn function_type(self) -> FunctionType<'ctx, B, C> {
        FunctionType::new(self.payload().fn_ty, self.module)
    }
    pub fn args(
        self,
    ) -> impl ExactSizeIterator<Item = Value<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let module = self.module.module();
        let ids: Vec<ValueSlot> = self.payload().args.iter().map(|c| c.get()).collect();
        ids.into_iter().map(move |id| {
            let data = module.context().value_data(id);
            Value::from_parts(id, self.module, data.ty)
        })
    }
    pub fn calling_conv(self) -> CallingConv {
        self.payload().calling_conv
    }
    /// The invoke's operand bundles, in order. Mirrors reading
    /// `CallBase::getOperandBundleAt(0 .. getNumOperandBundles())`.
    pub fn operand_bundles(
        self,
    ) -> impl ExactSizeIterator<Item = OperandBundleUse<'ctx, B, C>> + 'ctx {
        OperandBundleUse::all(&self.payload().operand_bundles, self.module)
    }
    /// The invoke's bundle tagged `tag`, or `None`. Mirrors
    /// `CallBase::getOperandBundle`; more than one bundle of the tag is
    /// refused with [`IrError::DuplicateOperandBundle`], as on
    /// [`CallInst::operand_bundle`].
    pub fn operand_bundle(
        self,
        tag: &OperandBundleTag,
    ) -> IrResult<Option<OperandBundleUse<'ctx, B, C>>> {
        OperandBundleUse::find(&self.payload().operand_bundles, self.module, tag)
    }
    /// Whether this invoke, or the function it calls, has the function
    /// attribute `kind`. Mirrors `CallBase::hasFnAttr`, as
    /// [`CallInst::has_fn_attr`] does.
    pub fn has_fn_attr(self, kind: AttrKind) -> bool {
        let payload = self.payload();
        call_site_has_function_attribute(
            self.module,
            payload.callee.get(),
            self.module.call_attributes(payload.attrs.get()),
            kind,
        )
    }
    pub fn normal_destination(self) -> BlockId<Dyn, B> {
        BlockId::<Dyn, B>::from_raw(self.module.id(), self.payload().normal_dest.get())
    }
    pub fn unwind_destination(self) -> BlockId<Dyn, B> {
        BlockId::<Dyn, B>::from_raw(self.module.id(), self.payload().unwind_dest.get())
    }
}

// The constructor that creates in no block hands back a linear instruction
// beside its view, both minted under the module token, so the view is
// `Mutable` (the `C` default), as on `CallInst::create_detached`.
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> InvokeInst<'ctx, R, B> {
    /// An `invoke` in no block. Port of `InvokeInst::Create(FunctionType *Ty,
    /// Value *Func, BasicBlock *IfNormal, BasicBlock *IfException,
    /// ArrayRef<Value *> Args, ArrayRef<OperandBundleDef> Bundles, const
    /// Twine &NameStr)` with no insert position (`IR/Instructions.h`).
    ///
    /// Everything [`CallInst::create_detached`] says of `config`, the checks
    /// and the result holds here. The destinations may be any blocks of this
    /// module, including blocks in no function
    /// ([`BasicBlock::create_orphan`](crate::BasicBlock::create_orphan)), as
    /// upstream's may; one of another module is refused with
    /// [`IrError::ForeignValueId`], and a parameterised one with
    /// [`IrError::PhiArgArityMismatch`], since neither edge of an `invoke`
    /// carries block arguments — the guard
    /// [`IrBuilder::invoke_with_config`](crate::IrBuilder::invoke_with_config)
    /// applies.
    pub fn create_detached<I, V, Normal, Unwind, RN, RU>(
        layout: &mut crate::LayoutToken<'ctx, B>,
        fn_ty: FunctionType<'ctx, B, impl Capability>,
        callee: Value<'ctx, B>,
        normal_dest: Normal,
        unwind_dest: Unwind,
        args: I,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        RN: ReturnMarker,
        RU: ReturnMarker,
        Normal: IntoBasicBlockLabel<'ctx, RN, B>,
        Unwind: IntoBasicBlockLabel<'ctx, RU, B>,
    {
        let module_token = layout.module();
        let module = module_token.core_ref();
        let module_ref = module_token.capability_ref();
        let ErasedCallOperands {
            fn_ty,
            return_ty,
            callee,
            args,
        } = admit_erased_call_operands::<R, B, I, V>(module_ref, fn_ty, callee, args, &config)?;
        let normal_dest = normal_dest
            .into_basic_block_label(module_ref)?
            .slot_trusting_same_module();
        require_no_block_parameters(module_ref, normal_dest)?;
        let unwind_dest = unwind_dest
            .into_basic_block_label(module_ref)?
            .slot_trusting_same_module();
        require_no_block_parameters(module_ref, unwind_dest)?;
        let (name, parts) = config.into_parts(module)?;
        let payload = PreparedCall::invoke(
            callee,
            fn_ty.slot_trusting_same_module(),
            args,
            normal_dest,
            unwind_dest,
            parts,
        )?;
        let instruction = create_detached_instruction(layout, return_ty, payload, &name, None)?;
        let invoke = Self::from_raw(
            instruction.slot_trusting_same_module(),
            module_ref,
            return_ty,
        );
        Ok((instruction, invoke))
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> InvokeInst<'ctx, R, B, C> {
    /// Replace the invoke's attribute list. Port of `CallBase::setAttributes`,
    /// as [`CallInst::set_attributes`] is.
    pub fn set_attributes(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        attrs: CallAttributeData,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        attrs.require_owner(layout.module().id())?;
        self.as_view().publish_call_property(layout, |edit| {
            let slot = edit.intern_call_attributes(attrs);
            self.payload().attrs.set(edit, slot);
        })
    }

    /// A copy of this invoke in no block, carrying `bundles` in place of its
    /// operand bundles. Port of `InvokeInst::Create(InvokeInst *II,
    /// ArrayRef<OperandBundleDef> OpB, InsertPosition InsertPt)`
    /// (`lib/IR/Instructions.cpp`) with no insert position, statement for
    /// statement: an `invoke` of the same function type, callee, normal and
    /// unwind destinations and arguments under this invoke's name, then its
    /// calling convention, attribute list and debug location. An `invoke` is
    /// never an `FPMathOperator`, so the `SubclassOptionalData` upstream copies
    /// holds nothing llvmkit stores.
    ///
    /// Refuses a bundle input of another module as
    /// [`CallInst::with_operand_bundles`] does.
    pub fn with_operand_bundles<Bundles>(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        bundles: Bundles,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
        C: CanMutate,
    {
        let module = layout.module();
        let operand_bundles = store_operand_bundles(bundles, module.id())?;
        self.as_view().slot_in(module.id())?;
        let original = self.payload();
        // `std::vector<Value *> Args(II->arg_begin(), II->arg_end());
        //  auto *NewII = InvokeInst::Create(II->getFunctionType(),
        //      II->getCalledOperand(), II->getNormalDest(), II->getUnwindDest(),
        //      Args, OpB, II->getName(), InsertPt);
        //  NewII->setCallingConv(II->getCallingConv());
        //  NewII->SubclassOptionalData = II->SubclassOptionalData;
        //  NewII->setAttributes(II->getAttributes());`
        let payload = PreparedCall::invoke(
            original.callee.get(),
            original.fn_ty,
            original.args.iter().map(PublicationCell::get),
            original.normal_dest.get(),
            original.unwind_dest.get(),
            CallSiteParts::replacing_bundles(
                original.calling_conv,
                original.attrs.get(),
                operand_bundles,
            ),
        )?;
        let name = self.as_view().name().unwrap_or_default();
        let instruction =
            create_detached_instruction(layout, self.ty, payload, &name, Some(self.id))?;
        let copy = Self::from_raw(
            instruction.slot_trusting_same_module(),
            self.module,
            self.ty,
        );
        Ok((instruction, copy))
    }
}

/// `callbr` terminator. Mirrors `CallBrInst` (`Instructions.h`).
/// A call-like terminator with one fallthrough destination plus zero
/// or more indirect destination labels.
#[derive(Branded)]
pub struct CallBrInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(CallBrInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> CallBrInst<'ctx, B, C> {
    fn payload(self) -> &'ctx CallBrInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::CallBr(d) => d,
                _ => unreachable!("CallBrInst invariant: kind is CallBr"),
            },
            _ => unreachable!("CallBrInst invariant: kind is Instruction"),
        }
    }
    pub fn callee(self) -> Value<'ctx, B, C> {
        let id = self.payload().callee.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn function_type(self) -> FunctionType<'ctx, B, C> {
        FunctionType::new(self.payload().fn_ty, self.module)
    }
    pub fn args(
        self,
    ) -> impl ExactSizeIterator<Item = Value<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let module = self.module.module();
        let ids: Vec<ValueSlot> = self.payload().args.iter().map(|c| c.get()).collect();
        ids.into_iter().map(move |id| {
            let data = module.context().value_data(id);
            Value::from_parts(id, self.module, data.ty)
        })
    }
    pub fn calling_conv(self) -> CallingConv {
        self.payload().calling_conv
    }
    /// The callbr's operand bundles, in order. Mirrors reading
    /// `CallBase::getOperandBundleAt(0 .. getNumOperandBundles())`.
    pub fn operand_bundles(
        self,
    ) -> impl ExactSizeIterator<Item = OperandBundleUse<'ctx, B, C>> + 'ctx {
        OperandBundleUse::all(&self.payload().operand_bundles, self.module)
    }
    /// The callbr's bundle tagged `tag`, or `None`. Mirrors
    /// `CallBase::getOperandBundle`; more than one bundle of the tag is
    /// refused with [`IrError::DuplicateOperandBundle`], as on
    /// [`CallInst::operand_bundle`].
    pub fn operand_bundle(
        self,
        tag: &OperandBundleTag,
    ) -> IrResult<Option<OperandBundleUse<'ctx, B, C>>> {
        OperandBundleUse::find(&self.payload().operand_bundles, self.module, tag)
    }
    /// Whether this callbr, or the function it calls, has the function
    /// attribute `kind`. Mirrors `CallBase::hasFnAttr`, as
    /// [`CallInst::has_fn_attr`] does.
    pub fn has_fn_attr(self, kind: AttrKind) -> bool {
        let payload = self.payload();
        call_site_has_function_attribute(
            self.module,
            payload.callee.get(),
            self.module.call_attributes(payload.attrs.get()),
            kind,
        )
    }
    pub fn default_destination(self) -> BlockId<Dyn, B> {
        BlockId::<Dyn, B>::from_raw(self.module.id(), self.payload().default_dest.get())
    }
    pub fn indirect_destinations(
        self,
    ) -> impl ExactSizeIterator<Item = BlockId<Dyn, B>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let ids: Vec<ValueSlot> = self
            .payload()
            .indirect_dests
            .iter()
            .map(|c| c.get())
            .collect();
        ids.into_iter()
            .map(move |id| BlockId::<Dyn, B>::from_raw(self.module.id(), id))
    }

    /// Replace the callbr's attribute list. Port of `CallBase::setAttributes`,
    /// as [`CallInst::set_attributes`] is.
    pub fn set_attributes(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        attrs: CallAttributeData,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        attrs.require_owner(layout.module().id())?;
        self.as_view().publish_call_property(layout, |edit| {
            let slot = edit.intern_call_attributes(attrs);
            self.payload().attrs.set(edit, slot);
        })
    }

    /// A copy of this callbr in no block, carrying `bundles` in place of its
    /// operand bundles. Port of `CallBrInst::Create(CallBrInst *CBI,
    /// ArrayRef<OperandBundleDef> OpB, InsertPosition InsertPt)`
    /// (`lib/IR/Instructions.cpp`) with no insert position, statement for
    /// statement: a `callbr` of the same function type, callee, default and
    /// indirect destinations and arguments under this callbr's name, then its
    /// calling convention, attribute list and debug location. Upstream's last
    /// statement, `NewCBI->NumIndirectDests = CBI->NumIndirectDests`, is the
    /// indirect-destination count, which llvmkit's payload carries as the
    /// destinations themselves; a `callbr` is never an `FPMathOperator`, so
    /// the `SubclassOptionalData` upstream copies holds nothing llvmkit
    /// stores.
    ///
    /// Refuses a bundle input of another module as
    /// [`CallInst::with_operand_bundles`] does.
    pub fn with_operand_bundles<Bundles>(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        bundles: Bundles,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
        C: CanMutate,
    {
        let module = layout.module();
        let operand_bundles = store_operand_bundles(bundles, module.id())?;
        self.as_view().slot_in(module.id())?;
        let original = self.payload();
        // `std::vector<Value *> Args(CBI->arg_begin(), CBI->arg_end());
        //  auto *NewCBI = CallBrInst::Create(CBI->getFunctionType(),
        //      CBI->getCalledOperand(), CBI->getDefaultDest(),
        //      CBI->getIndirectDests(), Args, OpB, CBI->getName(), InsertPt);
        //  NewCBI->setCallingConv(CBI->getCallingConv());
        //  NewCBI->SubclassOptionalData = CBI->SubclassOptionalData;
        //  NewCBI->setAttributes(CBI->getAttributes());`
        let payload = PreparedCall::call_br(
            original.callee.get(),
            original.fn_ty,
            original.args.iter().map(PublicationCell::get),
            original.default_dest.get(),
            original.indirect_dests.iter().map(PublicationCell::get),
            CallSiteParts::replacing_bundles(
                original.calling_conv,
                original.attrs.get(),
                operand_bundles,
            ),
        )?;
        let name = self.as_view().name().unwrap_or_default();
        let instruction =
            create_detached_instruction(layout, self.ty, payload, &name, Some(self.id))?;
        let copy = Self::from_raw(
            instruction.slot_trusting_same_module(),
            self.module,
            self.ty,
        );
        Ok((instruction, copy))
    }
}

// --------------------------------------------------------------------------
// Call sites as one interface: `CallBase`
// --------------------------------------------------------------------------

/// A call site created in no block: the linear [`Instruction`] in the
/// [`Detached`](crate::instruction::state::Detached) state, which must be
/// inserted ([`Instruction::insert_before`], [`Instruction::insert_after`],
/// [`Instruction::append_to`]) or discarded ([`Instruction::drop_detached`]),
/// beside `C`, the typed view of the same instruction. Returned by the
/// detached constructors ([`CallInst::create_detached`],
/// [`InvokeInst::create_detached`]) and by every
/// [`CallBase::with_operand_bundles`].
pub type DetachedCallSite<'ctx, C, B> = (Instruction<'ctx, InstructionDetached, B>, C);

mod call_base_sealed {
    pub trait Sealed {}
}

/// The three call-site instructions — `call`, `invoke` and `callbr` — behind
/// one interface, for the operations upstream defines once on `CallBase`
/// (`IR/InstrTypes.h`) and dispatches on the opcode.
///
/// Sealed: [`CallInst`], [`InvokeInst`] and [`CallBrInst`] are its only
/// implementors, so upstream's `llvm_unreachable("Unknown CallBase
/// sub-class!")` default arm has no counterpart — a value that is not a call
/// site cannot reach these methods (D1).
///
/// Both operations mutate, so the trait is implemented only for call-site
/// handles that [`CanMutate`] (D8): a read-only call site is not a `CallBase`.
pub trait CallBase<'ctx, B: ModuleBrand + 'ctx>: Copy + call_base_sealed::Sealed {
    /// A copy of this call site in no block, carrying `bundles` in place of
    /// its operand bundles. Port of `CallBase::Create(CallBase *CB,
    /// ArrayRef<OperandBundleDef> Bundles, InsertPosition InsertPt)`
    /// (`lib/IR/Instructions.cpp`), which switches on the opcode to
    /// [`CallInst::with_operand_bundles`],
    /// [`InvokeInst::with_operand_bundles`] and
    /// [`CallBrInst::with_operand_bundles`]; the trait is that switch.
    fn with_operand_bundles<Bundles>(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        bundles: Bundles,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>;

    /// Replace the call site's attribute list. Port of
    /// `CallBase::setAttributes`.
    fn set_attributes(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        attrs: CallAttributeData,
    ) -> IrResult<()>;
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> call_base_sealed::Sealed
    for CallInst<'ctx, R, B, C>
{
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> call_base_sealed::Sealed
    for InvokeInst<'ctx, R, B, C>
{
}
impl<'ctx, B: ModuleBrand, C: Capability> call_base_sealed::Sealed for CallBrInst<'ctx, B, C> {}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: CanMutate> CallBase<'ctx, B>
    for CallInst<'ctx, R, B, C>
{
    #[inline]
    fn with_operand_bundles<Bundles>(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        bundles: Bundles,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
    {
        CallInst::with_operand_bundles(self, layout, bundles)
    }

    #[inline]
    fn set_attributes(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        attrs: CallAttributeData,
    ) -> IrResult<()> {
        CallInst::set_attributes(self, layout, attrs)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: CanMutate> CallBase<'ctx, B>
    for InvokeInst<'ctx, R, B, C>
{
    #[inline]
    fn with_operand_bundles<Bundles>(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        bundles: Bundles,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
    {
        InvokeInst::with_operand_bundles(self, layout, bundles)
    }

    #[inline]
    fn set_attributes(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        attrs: CallAttributeData,
    ) -> IrResult<()> {
        InvokeInst::set_attributes(self, layout, attrs)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: CanMutate> CallBase<'ctx, B> for CallBrInst<'ctx, B, C> {
    #[inline]
    fn with_operand_bundles<Bundles>(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        bundles: Bundles,
    ) -> IrResult<DetachedCallSite<'ctx, Self, B>>
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
    {
        CallBrInst::with_operand_bundles(self, layout, bundles)
    }

    #[inline]
    fn set_attributes(
        self,
        layout: &mut crate::LayoutToken<'ctx, B>,
        attrs: CallAttributeData,
    ) -> IrResult<()> {
        CallBrInst::set_attributes(self, layout, attrs)
    }
}

// --------------------------------------------------------------------------
// EH-data: landingpad / resume
// --------------------------------------------------------------------------

/// `landingpad` instruction. Mirrors `LandingPadInst` (`Instructions.h`).
///
/// The `P: TermOpenState` parameter (default
/// [`Open`](TermOpen)) tracks whether the clause list is still editable.
/// Open mutators are gated to `P = Open`; `finish` moves the open handle.
#[derive(Branded)]
#[branded(Debug)]
pub struct LandingPadInst<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    state: P,
}

impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> PartialEq
    for LandingPadInst<'ctx, P, B, C>
{
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> Eq for LandingPadInst<'ctx, P, B, C> {}
impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> core::hash::Hash
    for LandingPadInst<'ctx, P, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

impl<'ctx, P: TermOpenState, B: ModuleBrand + 'ctx, C: Capability> LandingPadInst<'ctx, P, B, C> {
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot, state: P) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            state,
        }
    }
    #[inline]
    fn into_closed(self) -> LandingPadInst<'ctx, TermClosed, B, C> {
        LandingPadInst {
            id: self.id,
            module: self.module,
            ty: self.ty,
            state: TermClosed(()),
        }
    }
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle.
    ///
    /// Borrows rather than consumes.
    #[inline]
    pub fn to_erased(&self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }
    fn payload(&self) -> &'ctx LandingPadInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::LandingPad(d) => d,
                _ => unreachable!("LandingPadInst invariant: kind is LandingPad"),
            },
            _ => unreachable!("LandingPadInst invariant: kind is Instruction"),
        }
    }
    pub fn is_cleanup(&self) -> bool {
        self.payload().cleanup.get()
    }
    pub fn clause_count(&self) -> usize {
        self.payload().clauses.borrow().len()
    }
    /// Iterate the `(kind, type_info)` clauses in declaration order, where
    /// `kind` distinguishes `catch` from `filter`. Mirrors walking
    /// `LandingPadInst::clauses()` + `isCatch`/`isFilter`.
    pub fn clauses(
        &self,
    ) -> impl ExactSizeIterator<Item = (LandingPadClauseKind, Value<'ctx, B, C>)>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, P, B, C> {
        let module = self.module.module();
        let module_ref = self.module;
        let entries: Vec<(LandingPadClauseKind, ValueSlot)> = self
            .payload()
            .clauses
            .borrow()
            .iter()
            .map(|(k, v)| (*k, v.get()))
            .collect();
        entries.into_iter().map(move |(kind, vid)| {
            let v_data = module.context().value_data(vid);
            (kind, Value::from_parts(vid, module_ref, v_data.ty))
        })
    }
}

// The open surface exists only on a `Mutable` handle (the `C` default): an
// open `landingpad` is minted by the builder alone.
impl<'ctx, B: ModuleBrand + 'ctx> LandingPadInst<'ctx, TermOpen<'_>, B> {
    /// Mark this landingpad as a cleanup. Mirrors `LandingPadInst::setCleanup(true)`.
    pub fn set_cleanup(self) -> Result<Self, crate::PublicationError> {
        let module = self.module.module();
        module.require_publishable()?;
        // The open handle retains the layout loan, excluding erasure.
        if !self.payload().cleanup.get() {
            let edit = self.state.publication_authority().begin_publication(None)?;
            self.payload().cleanup.set(&edit, true);
            edit.complete();
        }
        Ok(self)
    }
    /// Append a `catch <ty> <val>` clause. Mirrors `LandingPadInst::addClause`
    /// for `Catch`.
    ///
    /// Errors with [`IrError::ForeignValueId`] if `type_info` belongs to
    /// another module.
    pub fn add_catch_clause<V: IsValue<'ctx, B>>(self, type_info: V) -> IrResult<Self> {
        // Boundary: the caller's type-info value, admitted before it is stored.
        let v_id = type_info.slot_in(self.module.id())?;
        self.module.require_live(self.id)?;
        crate::instr_types::HungOffOperands::LandingPad.require_room(self.clause_count(), 1)?;
        let edit = self.state.publication_authority().begin_semantic_edit()?;
        self.payload().clauses.write(&edit).push((
            LandingPadClauseKind::Catch,
            crate::publication_cell::PublicationCell::new(v_id),
        ));
        edit.add_use(v_id, ValueUse::Instruction(self.id));
        edit.complete();
        Ok(self)
    }
    /// Append a `filter <ty> <val>` clause.
    ///
    /// Errors with [`IrError::ForeignValueId`] if `filter_array` belongs to
    /// another module.
    pub fn add_filter_clause<V: IsValue<'ctx, B>>(self, filter_array: V) -> IrResult<Self> {
        // Boundary: the caller's filter array, admitted before it is stored.
        let v_id = filter_array.slot_in(self.module.id())?;
        self.module.require_live(self.id)?;
        crate::instr_types::HungOffOperands::LandingPad.require_room(self.clause_count(), 1)?;
        let edit = self.state.publication_authority().begin_semantic_edit()?;
        self.payload().clauses.write(&edit).push((
            LandingPadClauseKind::Filter,
            crate::publication_cell::PublicationCell::new(v_id),
        ));
        edit.add_use(v_id, ValueUse::Instruction(self.id));
        edit.complete();
        Ok(self)
    }
    /// Consume the open landingpad and return its [`TermClosed`] view.
    #[inline]
    pub fn finish(self) -> LandingPadInst<'ctx, TermClosed, B> {
        self.into_closed()
    }
}

/// `resume` terminator. Mirrors `ResumeInst` (`Instructions.h`).
/// Single value operand (typically a `landingpad` result).
#[derive(Branded)]
pub struct ResumeInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(ResumeInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> ResumeInst<'ctx, B, C> {
    fn payload(self) -> &'ctx ResumeInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::Resume(d) => d,
                _ => unreachable!("ResumeInst invariant: kind is Resume"),
            },
            _ => unreachable!("ResumeInst invariant: kind is Instruction"),
        }
    }
    pub fn value(self) -> Value<'ctx, B, C> {
        let id = self.payload().value.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
}

// --------------------------------------------------------------------------
// Funclet ops: cleanuppad / cleanupret / catchpad / catchret / catchswitch
// --------------------------------------------------------------------------

/// `cleanuppad` instruction. Mirrors `CleanupPadInst` (`Instructions.h`).
/// Result is a `token`-typed value used as a funclet pad.
#[derive(Branded)]
pub struct CleanupPadInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(CleanupPadInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> CleanupPadInst<'ctx, B, C> {
    fn payload(self) -> &'ctx CleanupPadInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::CleanupPad(d) => d,
                _ => unreachable!("CleanupPadInst invariant: kind is CleanupPad"),
            },
            _ => unreachable!("CleanupPadInst invariant: kind is Instruction"),
        }
    }
    /// `None` represents `within none`. Mirrors
    /// `FuncletPadInst::getParentPad`.
    pub fn parent_pad(self) -> Option<Value<'ctx, B, C>> {
        let id = self.payload().parent_pad.get()?;
        let module = self.module.module();
        let data = module.context().value_data(id);
        Some(Value::from_parts(id, self.module, data.ty))
    }
    pub fn args(
        self,
    ) -> impl ExactSizeIterator<Item = Value<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let module = self.module.module();
        let ids: Vec<ValueSlot> = self.payload().args.iter().map(|c| c.get()).collect();
        ids.into_iter().map(move |id| {
            let data = module.context().value_data(id);
            Value::from_parts(id, self.module, data.ty)
        })
    }
}

/// `catchpad` instruction. Mirrors `CatchPadInst` (`Instructions.h`).
/// Result is a `token`-typed value used as a funclet pad. Parent must
/// be a `catchswitch` (verifier rule).
#[derive(Branded)]
pub struct CatchPadInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(CatchPadInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> CatchPadInst<'ctx, B, C> {
    fn payload(self) -> &'ctx CatchPadInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::CatchPad(d) => d,
                _ => unreachable!("CatchPadInst invariant: kind is CatchPad"),
            },
            _ => unreachable!("CatchPadInst invariant: kind is Instruction"),
        }
    }
    pub fn parent_pad(self) -> Option<Value<'ctx, B, C>> {
        let id = self.payload().parent_pad.get()?;
        let module = self.module.module();
        let data = module.context().value_data(id);
        Some(Value::from_parts(id, self.module, data.ty))
    }
    pub fn args(
        self,
    ) -> impl ExactSizeIterator<Item = Value<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let module = self.module.module();
        let ids: Vec<ValueSlot> = self.payload().args.iter().map(|c| c.get()).collect();
        ids.into_iter().map(move |id| {
            let data = module.context().value_data(id);
            Value::from_parts(id, self.module, data.ty)
        })
    }
}

/// `catchret` terminator. Mirrors `CatchReturnInst` (`Instructions.h`).
#[derive(Branded)]
pub struct CatchReturnInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(CatchReturnInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> CatchReturnInst<'ctx, B, C> {
    fn payload(self) -> &'ctx CatchReturnInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::CatchReturn(d) => d,
                _ => unreachable!("CatchReturnInst invariant: kind is CatchReturn"),
            },
            _ => unreachable!("CatchReturnInst invariant: kind is Instruction"),
        }
    }
    pub fn catch_pad(self) -> Value<'ctx, B, C> {
        let id = self.payload().catch_pad.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    pub fn target(self) -> BlockId<Dyn, B> {
        BlockId::<Dyn, B>::from_raw(self.module.id(), self.payload().target_bb.get())
    }
}

/// `cleanupret` terminator. Mirrors `CleanupReturnInst` (`Instructions.h`).
#[derive(Branded)]
pub struct CleanupReturnInst<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

decl_handle_scaffold!(CleanupReturnInst);

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> CleanupReturnInst<'ctx, B, C> {
    fn payload(self) -> &'ctx CleanupReturnInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::CleanupReturn(d) => d,
                _ => unreachable!("CleanupReturnInst invariant: kind is CleanupReturn"),
            },
            _ => unreachable!("CleanupReturnInst invariant: kind is Instruction"),
        }
    }
    pub fn cleanup_pad(self) -> Value<'ctx, B, C> {
        let id = self.payload().cleanup_pad.get();
        let module = self.module.module();
        let data = module.context().value_data(id);
        Value::from_parts(id, self.module, data.ty)
    }
    /// `None` represents `unwind to caller`.
    pub fn unwind_dest(self) -> Option<BlockId<Dyn, B>> {
        let id = self.payload().unwind_dest.get()?;
        Some(BlockId::<Dyn, B>::from_raw(self.module.id(), id))
    }
}

/// `catchswitch` terminator. Mirrors `CatchSwitchInst` (`Instructions.h`).
/// Variable-arity handler list with optional unwind destination.
#[derive(Branded)]
#[branded(Debug)]
pub struct CatchSwitchInst<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
    state: P,
}

impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> PartialEq
    for CatchSwitchInst<'ctx, P, B, C>
{
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.ty == other.ty
    }
}
impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> Eq for CatchSwitchInst<'ctx, P, B, C> {}
impl<'ctx, P: TermOpenState, B: ModuleBrand, C: Capability> core::hash::Hash
    for CatchSwitchInst<'ctx, P, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.ty.hash(h);
    }
}

impl<'ctx, P: TermOpenState, B: ModuleBrand + 'ctx, C: Capability> CatchSwitchInst<'ctx, P, B, C> {
    #[inline]
    pub(super) fn from_raw<M>(id: ValueSlot, module: M, ty: TypeSlot, state: P) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
            state,
        }
    }
    #[inline]
    fn into_closed(self) -> CatchSwitchInst<'ctx, TermClosed, B, C> {
        CatchSwitchInst {
            id: self.id,
            module: self.module,
            ty: self.ty,
            state: TermClosed(()),
        }
    }
    #[inline]
    pub fn as_view(&self) -> InstructionView<'ctx, B, C> {
        InstructionView::from_parts(self.id, self.module)
    }

    /// Widen to the erased [`Value`] handle.
    ///
    /// Borrows rather than consumes.
    #[inline]
    pub fn to_erased(&self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }
    fn payload(&self) -> &'ctx CatchSwitchInstData {
        let module = self.module.module();
        match &module.context().value_data(self.id).kind {
            ValueKindData::Instruction(i) => match &i.kind {
                InstructionKindData::CatchSwitch(d) => d,
                _ => unreachable!("CatchSwitchInst invariant: kind is CatchSwitch"),
            },
            _ => unreachable!("CatchSwitchInst invariant: kind is Instruction"),
        }
    }
    pub fn parent_pad(&self) -> Option<Value<'ctx, B, C>> {
        let id = self.payload().parent_pad.get()?;
        let module = self.module.module();
        let data = module.context().value_data(id);
        Some(Value::from_parts(id, self.module, data.ty))
    }
    /// `None` = `unwind to caller`.
    pub fn unwind_dest(&self) -> Option<BlockId<Dyn, B>> {
        let id = self.payload().unwind_dest.get()?;
        Some(BlockId::<Dyn, B>::from_raw(self.module.id(), id))
    }
    pub fn handler_count(&self) -> usize {
        self.payload().handlers.borrow().len()
    }
    /// Iterate the handler blocks in declaration order. Mirrors walking
    /// `CatchSwitchInst::handlers()`.
    pub fn handlers(
        &self,
    ) -> impl ExactSizeIterator<Item = BlockId<Dyn, B>>
    + DoubleEndedIterator
    + FusedIterator
    + use<'ctx, P, B, C> {
        let module_ref = self.module;
        let ids: Vec<ValueSlot> = self.payload().handlers.borrow().clone();
        ids.into_iter()
            .map(move |bid| BlockId::<Dyn, B>::from_raw(module_ref.id(), bid))
    }
}

// The open surface exists only on a `Mutable` handle (the `C` default): an
// open `catchswitch` is minted by the builder alone.
impl<'ctx, B: ModuleBrand + 'ctx> CatchSwitchInst<'ctx, TermOpen<'_>, B> {
    pub fn add_handler<R, Handler>(self, handler: Handler) -> IrResult<Self>
    where
        R: ReturnMarker,
        Handler: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let handler = handler.into_basic_block_label(self.module)?;
        // Internal: admitted by `into_basic_block_label` just above.
        let handler_id = handler.slot_trusting_same_module();
        self.module.require_live(self.id)?;
        require_no_block_parameters(self.module, handler_id)?;
        crate::instr_types::HungOffOperands::CatchSwitch {
            unwind: self.payload().unwind_dest.get().is_some(),
        }
        .require_room(self.handler_count(), 1)?;
        let edit = self.state.publication_authority().begin_semantic_edit()?;
        self.payload().handlers.write(&edit).push(handler_id);
        // `CatchSwitchInst::addHandler` appends a real operand.
        edit.add_use(handler_id, ValueUse::Instruction(self.id));
        edit.complete();
        Ok(self)
    }
    #[inline]
    pub fn finish(self) -> CatchSwitchInst<'ctx, TermClosed, B> {
        self.into_closed()
    }
}

/// Is `op` a legal cast from `src` to `dst`? Port of
/// `CastInst::castIsValid` (`llvm/lib/IR/Instructions.cpp`).
///
/// Pure and infallible — a predicate, not a builder check (design law 7).
/// The parser, the constant-expression path and the verifier all ask the
/// same question, so there is one table.
///
/// Element counts do the scalar/vector agreement work: upstream gives a
/// scalar `ElementCount::getFixed(0)`, so comparing counts also rejects
/// scalar-to-vector and vector-to-scalar without a separate arm. The
/// comparison includes scalability, so `<4 x i32>` and `<vscale x 4 x i32>`
/// disagree.
pub fn cast_is_valid<'ctx, B: ModuleBrand + 'ctx>(
    op: CastOpcode,
    src: Type<'ctx, B, impl Capability>,
    dst: Type<'ctx, B, impl Capability>,
) -> bool {
    if !src.is_first_class() || !dst.is_first_class() || src.is_aggregate() || dst.is_aggregate() {
        return false;
    }

    let src_is_vector = src.is_vector();
    let dst_is_vector = dst.is_vector();
    let src_scalar_bits = src.scalar_size_in_bits();
    let dst_scalar_bits = dst.scalar_size_in_bits();
    // `SrcEC` / `DstEC`: `cast<VectorType>(..)->getElementCount()` for a
    // vector, `ElementCount::getFixed(0)` for a scalar. llvmkit's
    // `ElementCount` cannot be zero, so a scalar is `None` here. That is the
    // same comparison only because no vector has zero lanes: upstream's
    // `getFixed(0)` equals no vector's count, and neither does `None`.
    let src_elements = src.data().element_count();
    let dst_elements = dst.data().element_count();
    let counts_agree = src_elements == dst_elements;
    // `ElementCount::getFixed(1)` — fixed: a `<vscale x 1 x ptr>` is not it.
    let one_fixed_lane = Some(ElementCount {
        min: NonZeroU32::MIN,
        scalable: false,
    });

    match op {
        CastOpcode::Trunc => {
            src.is_int_or_int_vector()
                && dst.is_int_or_int_vector()
                && counts_agree
                && src_scalar_bits > dst_scalar_bits
        }
        CastOpcode::Zext | CastOpcode::Sext => {
            src.is_int_or_int_vector()
                && dst.is_int_or_int_vector()
                && counts_agree
                && src_scalar_bits < dst_scalar_bits
        }
        CastOpcode::FpTrunc => {
            src.is_float_or_float_vector()
                && dst.is_float_or_float_vector()
                && counts_agree
                && src_scalar_bits > dst_scalar_bits
        }
        CastOpcode::FpExt => {
            src.is_float_or_float_vector()
                && dst.is_float_or_float_vector()
                && counts_agree
                && src_scalar_bits < dst_scalar_bits
        }
        CastOpcode::UiToFp | CastOpcode::SiToFp => {
            src.is_int_or_int_vector() && dst.is_float_or_float_vector() && counts_agree
        }
        CastOpcode::FpToUi | CastOpcode::FpToSi => {
            src.is_float_or_float_vector() && dst.is_int_or_int_vector() && counts_agree
        }
        CastOpcode::PtrToAddr | CastOpcode::PtrToInt => {
            counts_agree && src.is_ptr_or_ptr_vector() && dst.is_int_or_int_vector()
        }
        CastOpcode::IntToPtr => {
            counts_agree && src.is_int_or_int_vector() && dst.is_ptr_or_ptr_vector()
        }
        CastOpcode::BitCast => {
            let src_ptr = src.scalar_type().pointer_address_space();
            let dst_ptr = dst.scalar_type().pointer_address_space();
            // A pointer may only bitcast to a pointer, and vice versa.
            if src_ptr.is_some() != dst_ptr.is_some() {
                return false;
            }
            let Some(src_space) = src_ptr else {
                // Non-pointer: a no-op cast of type only, so the bit widths
                // must match exactly, scalability included.
                return src.primitive_size_in_bits() == dst.primitive_size_in_bits();
            };
            if Some(src_space) != dst_ptr {
                return false;
            }
            // `if (SrcIsVec && DstIsVec) return SrcEC == DstEC;
            //  if (SrcIsVec) return SrcEC == ElementCount::getFixed(1);
            //  if (DstIsVec) return DstEC == ElementCount::getFixed(1);
            //  return true;`
            match (src_is_vector, dst_is_vector) {
                (true, true) => counts_agree,
                (true, false) => src_elements == one_fixed_lane,
                (false, true) => dst_elements == one_fixed_lane,
                (false, false) => true,
            }
        }
        CastOpcode::AddrSpaceCast => {
            let (Some(src_space), Some(dst_space)) = (
                src.scalar_type().pointer_address_space(),
                dst.scalar_type().pointer_address_space(),
            ) else {
                return false;
            };
            if src_space == dst_space {
                return false;
            }
            counts_agree
        }
    }
}

/// One cell of [`CAST_RESULTS`], named for the `case` of upstream's `switch` it
/// selects. The set is closed, so that `switch`'s `default:` has no input.
#[derive(Clone, Copy)]
enum CastPairCase {
    C0,
    C1,
    C2,
    C3,
    C4,
    C5,
    C7,
    C8,
    C9,
    C11,
    C12,
    C13,
    C14,
    C15,
    C16,
    C17,
    C99,
}

/// `CastResults` in `CastInst::isEliminableCastPair`. The rows are `firstOp` and
/// the columns `secondOp`, each in [`cast_results_index`]'s order.
const CAST_RESULTS: [[CastPairCase; 14]; 14] = {
    use CastPairCase::{
        C0, C1, C2, C3, C4, C5, C7, C8, C9, C11, C12, C13, C14, C15, C16, C17, C99,
    };
    [
        [C1, C0, C0, C99, C99, C0, C0, C99, C99, C99, C99, C0, C3, C0], // Trunc
        [
            C8, C1, C9, C99, C99, C2, C17, C99, C99, C99, C99, C2, C3, C0,
        ], // ZExt
        [C8, C0, C1, C99, C99, C0, C2, C99, C99, C99, C99, C0, C3, C0], // SExt
        [C0, C0, C0, C99, C99, C0, C0, C99, C99, C99, C99, C0, C3, C0], // FPToUI
        [C0, C0, C0, C99, C99, C0, C0, C99, C99, C99, C99, C0, C3, C0], // FPToSI
        [
            C99, C99, C99, C0, C0, C99, C99, C0, C0, C99, C99, C99, C4, C0,
        ], // UIToFP
        [
            C99, C99, C99, C0, C0, C99, C99, C0, C0, C99, C99, C99, C4, C0,
        ], // SIToFP
        [
            C99, C99, C99, C0, C0, C99, C99, C0, C0, C99, C99, C99, C4, C0,
        ], // FPTrunc
        [
            C99, C99, C99, C2, C2, C99, C99, C8, C2, C99, C99, C99, C4, C0,
        ], // FPExt
        [C1, C0, C0, C99, C99, C0, C0, C99, C99, C99, C99, C7, C3, C0], // PtrToInt
        [C0, C0, C0, C99, C99, C0, C0, C99, C99, C99, C99, C0, C3, C0], // PtrToAddr
        [
            C99, C99, C99, C99, C99, C99, C99, C99, C99, C11, C11, C99, C15, C0,
        ], // IntToPtr
        [C5, C5, C5, C0, C0, C5, C5, C0, C0, C16, C16, C5, C1, C14],    // BitCast
        [C0, C0, C0, C0, C0, C0, C0, C0, C0, C0, C0, C0, C13, C12],     // AddrSpaceCast
    ]
};

/// `firstOp-Instruction::CastOpsBegin`: an opcode's place in `Instruction.def`.
const fn cast_results_index(opcode: CastOpcode) -> usize {
    match opcode {
        CastOpcode::Trunc => 0,
        CastOpcode::Zext => 1,
        CastOpcode::Sext => 2,
        CastOpcode::FpToUi => 3,
        CastOpcode::FpToSi => 4,
        CastOpcode::UiToFp => 5,
        CastOpcode::SiToFp => 6,
        CastOpcode::FpTrunc => 7,
        CastOpcode::FpExt => 8,
        CastOpcode::PtrToInt => 9,
        CastOpcode::PtrToAddr => 10,
        CastOpcode::IntToPtr => 11,
        CastOpcode::BitCast => 12,
        CastOpcode::AddrSpaceCast => 13,
    }
}

/// `Type::getPointerAddressSpace`: a pointer's or a vector of pointers' space.
fn scalar_pointer_address_space<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> Option<crate::AddressSpace> {
    ty.scalar_type().pointer_address_space()
}

/// Whether `firstOp SrcTy to MidTy` then `secondOp MidTy to DstTy` can be replaced
/// by one cast, and that cast's opcode. Ports `CastInst::isEliminableCastPair`,
/// where `None` is upstream's `0`.
///
/// Three places differ, each where upstream cannot be reached with a valid pair,
/// and a public folder can be handed anything. Upstream's `case 99`
/// `llvm_unreachable` and the `assert`s of `case 13`, `15` and `16` answer `None`.
/// `DisableI2pP2iOpt` is an `opt` flag that defaults off, and llvmkit has no option
/// surface, so `case 7` reads as it does off.
pub fn is_eliminable_cast_pair<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    first_op: CastOpcode,
    second_op: CastOpcode,
    src_ty: Type<'ctx, B, C>,
    mid_ty: Type<'ctx, B, C>,
    dst_ty: Type<'ctx, B, C>,
    data_layout: Option<&DataLayout>,
) -> Option<CastOpcode> {
    // If either of the casts are a bitcast from scalar to vector, disallow the
    // merging. However, any pair of bitcasts are allowed.
    let is_first_bitcast = first_op == CastOpcode::BitCast;
    let is_second_bitcast = second_op == CastOpcode::BitCast;
    let are_both_bitcasts = is_first_bitcast && is_second_bitcast;

    // Check if any of the casts convert scalars <-> vectors.
    if ((is_first_bitcast && src_ty.is_vector() != mid_ty.is_vector())
        || (is_second_bitcast && mid_ty.is_vector() != dst_ty.is_vector()))
        && !are_both_bitcasts
    {
        return None;
    }

    match CAST_RESULTS[cast_results_index(first_op)][cast_results_index(second_op)] {
        // Categorically disallowed.
        CastPairCase::C0 => None,
        // Allowed, use first cast's opcode.
        CastPairCase::C1 => Some(first_op),
        // Allowed, use second cast's opcode.
        CastPairCase::C2 => Some(second_op),
        // No-op cast in second op implies firstOp as long as the DestTy is
        // integer and we are not converting between a vector and a non-vector
        // type.
        CastPairCase::C3 => (!src_ty.is_vector() && dst_ty.is_integer()).then_some(first_op),
        // No-op cast in second op implies firstOp as long as the DestTy matches
        // MidTy.
        CastPairCase::C4 => (dst_ty == mid_ty).then_some(first_op),
        // No-op cast in first op implies secondOp as long as the SrcTy is an
        // integer.
        CastPairCase::C5 => src_ty.is_integer().then_some(second_op),
        CastPairCase::C7 => {
            // Cannot simplify if address spaces are different!
            if src_ty != dst_ty {
                return None;
            }
            // Cannot simplify if the intermediate integer size is smaller than
            // the pointer size.
            let mid_size = mid_ty.scalar_size_in_bits();
            let pointer_size =
                data_layout?.pointer_size_in_bits(scalar_pointer_address_space(src_ty)?);
            (mid_size >= pointer_size).then_some(CastOpcode::BitCast)
        }
        CastPairCase::C8 => {
            // ext, trunc -> bitcast,    if the SrcTy and DstTy are the same
            // ext, trunc -> ext,        if sizeof(SrcTy) < sizeof(DstTy)
            // ext, trunc -> trunc,      if sizeof(SrcTy) > sizeof(DstTy)
            let src_size = src_ty.scalar_size_in_bits();
            let dst_size = dst_ty.scalar_size_in_bits();
            if src_ty == dst_ty {
                return Some(CastOpcode::BitCast);
            }
            if src_size < dst_size {
                return Some(first_op);
            }
            if src_size > dst_size {
                return Some(second_op);
            }
            None
        }
        // zext, sext -> zext, because sext can't sign extend after zext
        CastPairCase::C9 => Some(CastOpcode::Zext),
        CastPairCase::C11 => {
            // inttoptr, ptrtoint/ptrtoaddr -> integer cast
            let data_layout = data_layout?;
            let mid_space = scalar_pointer_address_space(mid_ty)?;
            let mid_size = if second_op == CastOpcode::PtrToAddr {
                data_layout.index_size_in_bits(mid_space)
            } else {
                data_layout.pointer_size_in_bits(mid_space)
            };
            let src_size = src_ty.scalar_size_in_bits();
            let dst_size = dst_ty.scalar_size_in_bits();
            // If the middle size is smaller than both source and destination,
            // an additional masking operation would be required.
            if mid_size < src_size && mid_size < dst_size {
                return None;
            }
            if dst_size < src_size {
                return Some(CastOpcode::Trunc);
            }
            if dst_size > src_size {
                return Some(CastOpcode::Zext);
            }
            Some(CastOpcode::BitCast)
        }
        // addrspacecast, addrspacecast -> bitcast,       if SrcAS == DstAS
        // addrspacecast, addrspacecast -> addrspacecast, if SrcAS != DstAS
        CastPairCase::C12 => {
            if scalar_pointer_address_space(src_ty) != scalar_pointer_address_space(dst_ty) {
                return Some(CastOpcode::AddrSpaceCast);
            }
            Some(CastOpcode::BitCast)
        }
        // Allowed, use first cast's opcode.
        CastPairCase::C13 => (src_ty.is_ptr_or_ptr_vector()
            && mid_ty.is_ptr_or_ptr_vector()
            && dst_ty.is_ptr_or_ptr_vector()
            && scalar_pointer_address_space(src_ty) != scalar_pointer_address_space(mid_ty)
            && scalar_pointer_address_space(mid_ty) == scalar_pointer_address_space(dst_ty))
        .then_some(first_op),
        // bitcast, addrspacecast -> addrspacecast
        CastPairCase::C14 => Some(CastOpcode::AddrSpaceCast),
        // Allowed, use first cast's opcode.
        CastPairCase::C15 => (src_ty.is_int_or_int_vector()
            && mid_ty.is_ptr_or_ptr_vector()
            && dst_ty.is_ptr_or_ptr_vector()
            && scalar_pointer_address_space(mid_ty) == scalar_pointer_address_space(dst_ty))
        .then_some(first_op),
        // Allowed, use second cast's opcode.
        CastPairCase::C16 => (src_ty.is_ptr_or_ptr_vector()
            && mid_ty.is_ptr_or_ptr_vector()
            && dst_ty.is_int_or_int_vector()
            && scalar_pointer_address_space(src_ty) == scalar_pointer_address_space(mid_ty))
        .then_some(second_op),
        // (sitofp (zext x)) -> (uitofp x)
        CastPairCase::C17 => Some(CastOpcode::UiToFp),
        // Cast combination can't happen (error in input). This is for all cases
        // where the MidTy is not the same for the two cast instructions.
        CastPairCase::C99 => None,
    }
}

/// The type a `getelementptr` index list arrives at, or `None` when the list
/// does not index into `source_ty`. Port of
/// `GetElementPtrInst::getIndexedType` (`llvm/lib/IR/Instructions.cpp`).
///
/// `indices` is the index list *without* the base pointer, exactly as upstream
/// passes it. The first index steps the pointer and is never applied to
/// `source_ty`, so an empty list arrives at `source_ty` itself — which is why
/// upstream's null check doubles as "these indices are valid".
/// Every index must be live and belong to the source type's module.
pub fn indexed_gep_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    source_ty: Type<'ctx, B, C>,
    indices: &[Value<'ctx, B, impl Capability>],
) -> Option<Type<'ctx, B, C>> {
    let module = source_ty.module;
    for index in indices {
        index.slot_in(module.id()).ok()?;
    }
    let slots = indices
        .iter()
        .map(|index| index.slot_trusting_same_module());
    crate::constants::gep_indexed_type(
        module.module(),
        source_ty.slot_trusting_same_module(),
        slots,
    )
    .map(|indexed| Type::new(indexed, module))
}

/// The type an `extractvalue` / `insertvalue` index list arrives at, or
/// `None` when the list does not index into `agg_ty`. Port of
/// `ExtractValueInst::getIndexedType` (`llvm/lib/IR/Instructions.cpp`), which
/// **rejects** rather than clamps an index at or past the element count.
///
/// Unlike [`indexed_gep_type`] every index applies to the aggregate itself —
/// there is no leading pointer step — so an empty list arrives at `agg_ty`.
///
/// Two private near-copies of this walk exist, in `ir_builder.rs` and
/// `verifier.rs`; consolidating them onto this one is recorded in
/// `docs/future-work.md`.
pub fn indexed_aggregate_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    agg_ty: Type<'ctx, B, C>,
    indices: &[u32],
) -> Option<Type<'ctx, B, C>> {
    use crate::AnyTypeEnum;
    let mut current = agg_ty;
    for &index in indices {
        current = match AnyTypeEnum::from(current) {
            AnyTypeEnum::Array(array) => {
                if u64::from(index) >= array.len() {
                    return None;
                }
                array.element()
            }
            AnyTypeEnum::Struct(structure) => structure.field_type(usize::try_from(index).ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{IrError, Linkage};

    /// Locks `TypedCallInst::result` as the `CallResult` GAT's narrowing
    /// path: wrapping a raw `CallInst<'ctx, i32, B>` and reading
    /// `result()` back must yield an `IntValue<'ctx, i32, B>` that names
    /// the exact same underlying value (same `ValueSlot`) as the call
    /// instruction itself -- i.e. `result()` narrows the derived
    /// `CallResult` GAT without losing or renaming the value.
    ///
    /// Field-literal construction stands in for the crate-internal
    /// `TypedCallInst::from_call` minting constructor here: `from_call`
    /// gets its typed-callee-builder caller in a later revision, per the
    /// same defer-until-first-caller discipline `OverflowFlags::from_parts`
    /// follows (`from_call` has no caller yet, and
    /// clippy's dead-code lint fires on a `pub(super)` item even when
    /// its only caller is `#[cfg(test)]`-gated, since the non-test
    /// `(lib)` artifact `-D warnings` gates never sees `#[cfg(test)]`
    /// code at all).
    #[test]
    fn typed_call_inst_result_narrows_to_callresult() -> Result<(), IrError> {
        let mut module = crate::module_new!("typed-call-inst-result")?;
        let mut key = module.layout_token();
        let m = key.module();
        let callee = key
            .globals()
            .add_typed_function::<i32, (), _>("callee", Linkage::External)?
            .as_function();
        let caller_ty = m.function_type_no_parameters(m.i32_type())?;
        let caller = key
            .globals()
            .add_function_dyn("caller", caller_ty, Linkage::External)?;
        let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
        let b = crate::IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

        let call: CallInst<'_, i32, _> =
            b.resolve(b.call_dyn(callee, Vec::<Value<'_, _>>::new(), "call")?)?;
        let call_id = call.to_erased().slot_trusting_same_module();

        let typed = TypedCallInst::<i32, _> {
            inner: call,
            _ret: core::marker::PhantomData,
        };
        let result = typed.result();

        assert_eq!(result.slot_trusting_same_module(), call_id);
        Ok(())
    }
}
