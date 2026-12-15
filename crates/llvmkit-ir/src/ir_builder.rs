//! IR builder. Mirrors `llvm/include/llvm/IR/IRBuilder.h` and
//! `llvm/lib/IR/IRBuilder.cpp`.
//!
//! ## Type-state
//!
//! The builder carries two state-marker generics:
//!
//! - `S` ([`Unpositioned`] / [`PositionedAtEnd`] / [`PositionedBefore`]) —
//!   whether the builder has an insertion point, and if so, where. The
//!   emitter methods are available on both positioned states (the
//!   [`Positioning`] bound). Publication may still fail in either state.
//!   The builder holds the module's
//!   [`LayoutToken`] `&mut` for its life, so no edit can move a
//!   [`PositionedBefore`] builder's anchor out of its block meanwhile. Only
//!   restoring a saved [`InsertPoint`], which outlives its builder,
//!   re-checks the anchor.
//! - `R: ReturnMarker` — the parent function's return shape. The
//!   typed `ret` methods are dispatched on `R` so calling
//!   `ret(int_value)` against a `void`-returning builder is a
//!   compile-time error rather than a runtime
//!   [`IrError::ReturnTypeMismatch`].
//!
//! Mirrors the inkwell `Builder<'ctx>` shape but with the additional
//! invariants that an unpositioned builder has no emitter API at
//! all and a `void`-returning builder cannot accidentally emit a
//! value-bearing return.
//!
//! ## What's shipped
//!
//! The builder routes side-effect-free arithmetic, cast, compare, GEP,
//! select, vector, and aggregate construction through
//! [`folder::IrBuilderFolder`] before materialising an instruction.
//! [`constant_folder::ConstantFolder`] is the default strategy, with
//! [`no_folder::NoFolder`] available for callers that want instructions
//! unconditionally.
//!
//! Other emitter methods land as their consumers do; the trait /
//! method names are stable.

pub mod constant_folder;
pub mod folder;
pub mod no_folder;

use crate::Branded;
use crate::layout_token::ConstantPublication;
use crate::slot_hash::SlotSet;
use crate::{
    CrateOnly, Emission, GepIndex, GepPointer, GepPointerId, IntoIrResult, StaticAccessValue,
    StoreOperand,
};
use core::marker::PhantomData;
use core::num::NonZeroU32;

use super::array_len::ArrayLen;
use super::atomicrmw_binop::AtomicRmwBinOp;
use super::basic_block::{
    AdmittedBlockCall, BasicBlock, BasicBlockLabel, BlockCall, IntoBasicBlockLabel, ParameterState,
    block_parameter_phis, require_no_block_parameters,
};
use super::block_params::{BlockParams, BlockParamsDyn};
use super::block_state::{Terminated, Unterminated};
use super::calling_conv::CallingConv;
use super::capability::{Capability, Mutable, ReadOnly};
use super::cmp_predicate::CmpPredicate;
use super::cmp_predicate::{FloatPredicate, IntPredicate};
use super::constant::{Constant, ConstantData, ConstantExprFlags, ConstantExprOpcode};
use super::constant_fold;
use super::constants::{ConstantExprOptions, ConstantIntValue};
use super::derived_types::{FloatType, FunctionType, IntType, PointerType, StructType};
use super::element::{ElemDyn, StaticVecElem, VecElem, WrapWitness};
use super::error::{
    AggregateInstruction, ArithmeticFamily, BlockError, BuilderError, ConstantError, IrError,
    IrResult, OperandCheck, PhiInsertionError, TypeKindLabel,
};
use super::float_kind::{Bfloat, Fp128, Half, PpcFp128, StaticFloatKind, X86Fp80};
use super::float_kind::{FloatDyn, FloatKind, FloatWiderThan, IntoFloatValue};
use super::fmf::FastMathFlags;
use super::function::{BlockPlacement, FunctionValue, IntoCallee};
use super::function_signature::token::ValidatedFunctionParams;
use super::function_signature::{
    CallArgs, FunctionParamList, FunctionReturn, FunctionSignature, IntoTypedCallee,
    IntoVarArgsCallee, SignatureTarget, TypedFunctionValue, plan_signature_mint,
};
use super::gep_no_wrap_flags::GepNoWrapFlags;
use super::inline_asm::InlineAsm;
use super::instr_types::FnegInstData;
use super::instr_types::{
    AddFlags, AllocaFlags, AllocaInstData, AshrFlags, AtomicCmpXchgConfig, AtomicCmpXchgInstData,
    AtomicRmwConfig, AtomicRmwInstData, BranchInstData, BranchKind, CastOperation,
    CatchPadInstData, CatchReturnInstData, CatchSwitchInstData, CleanupPadInstData,
    CleanupReturnInstData, CmpInstData, ExtractElementInstData, ExtractValueInstData, FcmpInstData,
    FenceInstData, FreezeInstData, GepInstData, IcmpFlags, IndirectBrInstData,
    InsertElementInstData, InsertValueInstData, IntBinOpFlags, IntoInstructionKind,
    LandingPadInstData, LshrFlags, MulFlags, OrFlags, PhiData, PreparedCall, ResumeInstData,
    SdivFlags, SelectInstData, ShlFlags, ShuffleVectorInstData, SubFlags, SwitchInstData,
    TailCallKind, TruncFlags, UdivFlags, UiToFpFlags, UnreachableInstData, VaArgInstData,
    WriteBinopFlags, ZextFlags,
};
use super::instr_types::{
    BinaryOpData, BinaryOpcode, CallAttributeData, CallSiteParts, CastOpData, CastOpcode,
    ExactFlags, LoadInstData, OperandBundleData, OperandBundleDef, OverflowFlags, ReturnOpData,
    ShuffleMaskElem, StoreInstData, UnaryOpcode,
};
use super::instruction::{
    Instruction, InstructionKind, InstructionKindData, InstructionView, PlacedInstruction,
    push_instruction, state::Attached,
};
use super::instructions::FenceInst;
use super::instructions::{
    AtomicCmpXchgInst, CallBrInst, CallInst, CatchPadInst, CatchSwitchInst, CleanupPadInst,
    IndirectBrInst, InvokeInst, LandingPadInst, ShuffleVectorInst, StoreInst, SwitchInst,
};
use super::int_width::WiderThan;
use super::int_width::{IntDyn, IntWidth, IntoConstantInt, IntoIntValue, StaticIntWidth};
use super::intrinsic_inst::IntrinsicInst;
use super::intrinsics::{BinaryIntrinsic, IntrinsicDescriptor, IntrinsicId};
use super::ir_builder::constant_folder::ConstantFolder;
use super::ir_builder::folder::{IrBuilderFolder, TrustedFolder};
use super::layout_token::LayoutToken;
use super::marker::ExpectedRetKind;
use super::marker::{Dyn, Ptr, ReturnMarker};
use super::module::{
    DynBrand, Invariant, Module, ModuleBrand, ModuleCore, ModuleId, ModuleRef, ModuleView,
    Unverified,
};
use super::pass_context::Globals;
use super::phi_check::valid_phi_result_type;
use super::struct_body_state::StructBodyDyn;
use super::struct_schema::{
    FieldArg, FieldLayout, FieldOf, FieldSelector, IntoIrField, IrField, SchemaValue,
    StructFieldAt, StructOf, StructSchema,
};
use super::sync_scope::SyncScope;
use super::term_open_state::Closed;
use super::r#type::TypeSlotAccess;
use super::r#type::{ElementCount, IrType, MAX_INT_BITS, MIN_INT_BITS, Type, TypeData, TypeSlot};
use super::typed_pointer_value::{IntoAccessPointer, TypedPointerValue};
use super::value::{
    ArrayValue, FloatValue, IntValue, IntoErasedValue, IntoPointerValue, IsValue, PointerValue,
    StructValue, Value, ValueKindData, ValueSlot, ValueSlotAccess, ValueUse, VectorValue,
};
use super::value_id::{
    AddId, AndId, AshrId, AtomicCmpXchgInstId, AtomicRmwInstId, BlockId, CallInstId, FaddId,
    FdivId, FloatValueId, FmulId, FnegId, FpPhiInstId, FreezeInstId, FremId, FsubId, IntValueId,
    IntrinsicInstId, LshrId, MulId, OrId, OtherPhiInstId, PhiInstId, PointerPhiInstId,
    PointerValueId, SdivId, ShlId, SremId, SubId, TypedCallInstId, UdivId, UremId, VaArgInstId,
    ValueId, ViewIn, XorId,
};
use super::value_symbol_table::PreparedLocalName;
use super::vec_len::{LenDyn, StaticVecLen, VecLen};
use super::{DynamicAccessValue, DynamicPointerValue};
use crate::support::alignment::{Align, MaybeAlign};
use crate::support::atomic_ordering::{AtomicLoadOrdering, AtomicStoreOrdering, FenceOrdering};

type IntegerEmission<'ctx, W, B> = Emission<IntValue<'ctx, W, B>, IntValue<'ctx, W, B>>;
type FloatingEmission<'ctx, K, B> = Emission<FloatValue<'ctx, K, B>, FloatValue<'ctx, K, B>>;

impl<V> Emission<V, V> {
    #[inline]
    fn value(self) -> V {
        match self {
            Self::Inserted(value) | Self::Reused(value) => value,
        }
    }
}

macro_rules! fp_binary_outcome {
    ($(#[$docs:meta])* $method:ident, $opcode:ident, $id:ident) => {
        $(#[$docs])*
        /// Use the builder's fast-math flags and normal folder. Only an
        /// inserted instruction carries this opcode's identity.
        pub fn $method<K, Lhs, Rhs>(
            &self,
            lhs: Lhs,
            rhs: Rhs,
        ) -> IrResult<Emission<$id<K, B>, FloatValueId<K, B>>>
        where
            K: FloatKind,
            Lhs: IntoFloatValue<'ctx, K, B>,
            Rhs: IntoFloatValue<'ctx, K, B>,
        {
            let outcome = self.fp_binop_with_fmf(
                BinaryOpcode::$opcode,
                lhs,
                rhs,
                self.fmf,
                "",
                InstructionKindData::$opcode,
            )?;
            Ok(match outcome {
                Emission::Inserted(value) => Emission::Inserted($id::from_raw(
                    self.module.id(),
                    value.slot_trusting_same_module(),
                )),
                Emission::Reused(value) => Emission::Reused(value.id()),
            })
        }
    };
}

macro_rules! int_binary_outcome {
    ($(#[$docs:meta])* $method:ident, $opcode:ident, $id:ident, $flags:expr) => {
        $(#[$docs])*
        /// The default folder may return an existing value or a constant.
        pub fn $method<W, Lhs, Rhs>(
            &self,
            lhs: Lhs,
            rhs: Rhs,
        ) -> IrResult<Emission<$id<W, B>, IntValueId<W, B>>>
        where
            W: IntWidth,
            Lhs: IntoIntValue<'ctx, W, B>,
            Rhs: IntoIntValue<'ctx, W, B>,
        {
            let outcome = self.int_binop_flagged_outcome(
                BinaryOpcode::$opcode,
                lhs,
                rhs,
                "",
                $flags,
                InstructionKindData::$opcode,
            )?;
            Ok(match outcome {
                Emission::Inserted(value) => Emission::Inserted($id::from_raw(
                    self.module.id(),
                    value.slot_trusting_same_module(),
                )),
                Emission::Reused(value) => Emission::Reused(value.id()),
            })
        }
    };
}

/// A known insertion converts its name before planning the source schema.
/// A potential fold defers the caller's conversion until actual insertion.
enum GepResultName<'name, Name> {
    Converted(&'name str),
    Deferred(&'name Name),
}

impl<Name: AsRef<str>> AsRef<str> for GepResultName<'_, Name> {
    fn as_ref(&self) -> &str {
        match self {
            Self::Converted(name) => name,
            Self::Deferred(name) => name.as_ref(),
        }
    }
}

/// An indexing path through an already admitted source type and operands.
/// Retains the result until publication or folding consumes the path.
struct AdmittedGep<'ctx, B: ModuleBrand, Base = Value<'ctx, B>> {
    source: Type<'ctx, B>,
    indexed_type: Type<'ctx, B>,
    base: Base,
    indices: Vec<Value<'ctx, B>>,
    flags: GepNoWrapFlags,
}

type AdmittedScalarGep<'ctx, A, B> = AdmittedGep<'ctx, B, PointerValue<'ctx, A, B>>;

fn field_gep_indices<'ctx, B: ModuleBrand>(
    module: ModuleRef<'ctx, B>,
    field: u32,
) -> [Value<'ctx, B>; 2] {
    let i32_ty = module.i32_type();
    [
        i32_ty.const_zero().as_erased(),
        i32_ty.const_int(field.cast_signed()).as_erased(),
    ]
}

/// What a `ptrtoaddr` source type says about the result: the address space
/// whose index width the result takes, and the lane count when the source is
/// a vector of pointers.
struct PtrToAddrSource {
    addr_space: crate::AddressSpace,
    lanes: Option<ElementCount>,
}

/// Pair returned by terminator builders: the terminated insertion block and
/// the emitted terminator instruction.
pub type TerminatedBlockInst<'ctx, R, B> = (
    BasicBlock<'ctx, R, Terminated, B>,
    Instruction<'ctx, Attached, B>,
);

/// Pair returned by [`IrBuilder::append_block_with_params`]: the freshly
/// appended, still-[`Unterminated`] block and one head-phi result [`Value`]
/// per declared block parameter, in declaration order.
pub type BlockWithParams<'ctx, R, B> = (BasicBlock<'ctx, R, Unterminated, B>, Vec<Value<'ctx, B>>);

/// Pair returned by [`IrBuilder::append_block_typed`]: the freshly appended,
/// still-[`Unterminated`] block stamped with its typed parameter schema
/// `Params`, and that schema's typed parameter-handle tuple
/// ([`Params::Values`](FunctionParamList::Values)) sourced from the block's
/// head-phis. Typed sibling of [`BlockWithParams`].
pub type TypedBlockWithParams<'ctx, R, Params, B> = (
    BasicBlock<'ctx, R, Unterminated, B, Params>,
    <Params as FunctionParamList>::Values<'ctx, B, Mutable>,
);

/// A variable-arity instruction retains its builder's layout loan until
/// the caller finishes it. Only this module can issue a fresh open proof.
pub struct Open<'loan>(&'loan ModuleCore);

impl<'loan> Open<'loan> {
    pub(super) fn publication_owner(&self) -> &'loan ModuleCore {
        self.0
    }
}

impl core::fmt::Debug for Open<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Open").field(&self.0.id()).finish()
    }
}

/// Pair returned by the width-erased [`IrBuilder::switch_dyn`] before
/// the case list is closed. Erased sibling of
/// [`TerminatedBlockSwitchTyped`], the way [`TerminatedBlockInvoke`] is of
/// [`TerminatedBlockTypedInvoke`].
pub type TerminatedBlockSwitch<'m, 'ctx, R, B> = (
    BasicBlock<'ctx, R, Terminated, B>,
    SwitchInst<'ctx, Open<'m>, B>,
);

/// Pair returned by the TYPED [`IrBuilder::switch`] before the
/// case list is closed: the terminated parent block plus an [`Open`],
/// width-`W` [`SwitchInst`]. Every case added through the returned handle
/// must share the condition's width `W` — a wrong-width case is a compile
/// error. Typed sibling of [`TerminatedBlockSwitch`].
pub type TerminatedBlockSwitchTyped<'m, 'ctx, R, W, B> = (
    BasicBlock<'ctx, R, Terminated, B>,
    SwitchInst<'ctx, Open<'m>, B, W>,
);

/// Pair returned by the width-erased block-argument switch builder
/// [`IrBuilder::switch_dyn_with_args`]. The case list arrives complete —
/// every case is spelled at the call, with its own block arguments — so the
/// switch comes back already [`Closed`]: there is no `add_case` on it, and
/// therefore no way to bolt on a later case whose target's block parameters
/// nothing seeds. Erased sibling of [`TerminatedBlockSwitchTypedClosed`].
pub type TerminatedBlockSwitchClosed<'ctx, R, B> = (
    BasicBlock<'ctx, R, Terminated, B>,
    SwitchInst<'ctx, Closed, B>,
);

/// Pair returned by the TYPED block-argument switch builder
/// [`IrBuilder::switch_with_args`]: the terminated parent block plus a
/// [`Closed`], width-`W` [`SwitchInst`]. Typed sibling of
/// [`TerminatedBlockSwitchClosed`]; see it for why the case list is closed.
pub type TerminatedBlockSwitchTypedClosed<'ctx, R, W, B> = (
    BasicBlock<'ctx, R, Terminated, B>,
    SwitchInst<'ctx, Closed, B, W>,
);

/// One `switch` case edge after the block-argument switch builders have
/// lowered it: the admitted integer constant slot, its resolved target label,
/// and the block arguments carried into the target's parameters. Crate-internal —
/// the shared seeding tail's working shape, named so the signature stays
/// readable.
type LoweredSwitchCase<'ctx, 'args, R, B> = (
    ValueSlot,
    BasicBlockLabel<'ctx, R, B>,
    &'args [Value<'ctx, B>],
);

/// A pending terminator edge with an admitted target. A plain edge has
/// passed its no-parameter check. An argument edge still needs to seed
/// its PHIs when the terminator publishes.
enum TerminatorEdge<'ctx, 'args, R: ReturnMarker, B: ModuleBrand> {
    Plain(BasicBlockLabel<'ctx, R, B>),
    Arguments {
        target: BasicBlockLabel<'ctx, R, B>,
        values: &'args [Value<'ctx, B>],
        parameters: ParameterMatch,
    },
}

#[derive(PartialEq, Eq)]
enum ParameterMatch {
    Unchecked,
    Arity,
    Exact,
}

impl<'ctx, 'args, R: ReturnMarker, B: ModuleBrand> TerminatorEdge<'ctx, 'args, R, B> {
    fn with_arguments(
        target: BasicBlockLabel<'ctx, R, B>,
        values: &'args [Value<'ctx, B>],
    ) -> Self {
        Self::Arguments {
            target,
            values,
            parameters: ParameterMatch::Unchecked,
        }
    }

    fn for_call(call: &'args AdmittedBlockCall<'ctx, R, B>) -> Self {
        Self::Arguments {
            target: call.target,
            values: &call.args,
            parameters: if call.check_types {
                ParameterMatch::Arity
            } else {
                ParameterMatch::Exact
            },
        }
    }

    fn target(&self) -> BasicBlockLabel<'ctx, R, B> {
        match self {
            Self::Plain(target) | Self::Arguments { target, .. } => *target,
        }
    }
}

/// The leading PHIs and their admitted operands stay together until this
/// terminator publishes. No user callback runs between admission and seeding.
struct AdmittedEdge<'ctx, 'args, B: ModuleBrand> {
    parameters: Vec<crate::basic_block::ParameterPhi<'ctx>>,
    arguments: &'args [Value<'ctx, B>],
}

/// Pair returned by `indirectbr` builders before destination insertion closes.
pub type TerminatedBlockIndirectBr<'m, 'ctx, R, B> = (
    BasicBlock<'ctx, R, Terminated, B>,
    IndirectBrInst<'ctx, Open<'m>, B>,
);

/// Pair returned by `invoke` builders.
pub type TerminatedBlockInvoke<'ctx, R, Ret, B> =
    (BasicBlock<'ctx, R, Terminated, B>, InvokeInst<'ctx, Ret, B>);

/// Pair returned by the TYPED `invoke` builders
/// ([`IrBuilder::invoke`] / [`IrBuilder::invoke_with_config`]).
/// `R` is the parent function's return marker (drives the terminated
/// block's typestate); `Ret` is the invoke instruction's own schema —
/// the inner [`InvokeInst`] is tagged with `Ret::Marker`, derived from
/// the callee, matching [`TerminatedBlockInvoke`]'s shape one level up.
pub type TerminatedBlockTypedInvoke<'ctx, R, Ret, B> = (
    BasicBlock<'ctx, R, Terminated, B>,
    InvokeInst<'ctx, <Ret as FunctionReturn>::Marker, B>,
);

/// Pair returned by `catchswitch` builders before handler insertion closes.
pub type TerminatedBlockCatchSwitch<'m, 'ctx, R, B> = (
    BasicBlock<'ctx, R, Terminated, B>,
    CatchSwitchInst<'ctx, Open<'m>, B>,
);

/// Pair returned by `ret void` when the builder's return marker is statically
/// void.
pub type VoidReturnInst<'ctx, B> = TerminatedBlockInst<'ctx, (), B>;

/// Type-state marker: the builder has no insertion point. None of the
/// emitter methods are reachable in this state.
#[derive(Debug, Clone, Copy)]
pub struct Unpositioned;

/// Type-state marker: the builder inserts at the end of its block.
///
/// The builds that have nothing else to refuse (`ret void`, `unreachable`,
/// `fence`, the schema field reads and writes) return their result directly,
/// as they do in [`PositionedBefore`]. An [`InsertPoint`] saved in this state
/// restores only to a block that has not been terminated since. Mirrors
/// `IRBuilder::SetInsertPoint(BasicBlock*)`.
#[derive(Debug, Clone, Copy)]
pub struct PositionedAtEnd;

/// Type-state marker: the builder inserts before an instruction of its block
/// (or, from [`IrBuilder::position_past_allocas`], at a point chosen at run
/// time).
///
/// The builder holds the module's [`LayoutToken`] `&mut` for as long as it
/// lives, and every edit that moves an instruction out of its block (erase,
/// detach, move, split, splice) needs that token, so the anchor cannot leave
/// the block while the builder exists. The builds that have nothing else to
/// refuse are therefore infallible here too. Upstream's `IRBuilder` keeps a
/// raw iterator and is undefined once its instruction leaves; that state is
/// unreachable here. An [`InsertPoint`] saved in this state outlives its
/// builder, so [`IrBuilder::restore_insert_point`] still checks that the
/// anchor is in the block. Mirrors `IRBuilder::SetInsertPoint(Instruction*)`.
#[derive(Debug, Clone, Copy)]
pub struct PositionedBefore;

/// Where [`IrBuilder::position_past_allocas`] positioned the builder: before
/// the entry block's first instruction that is no `alloca`, or at its end when
/// every instruction is one.
pub enum PastAllocas<'m, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    R: ReturnMarker,
{
    /// Before the first instruction that is no `alloca`.
    Before(IrBuilder<'m, 'ctx, B, F, PositionedBefore, R>),
    /// At the end of the entry block, which holds only `alloca`s.
    AtEnd(IrBuilder<'m, 'ctx, B, F, PositionedAtEnd, R>),
}

/// Type-state marker: a positioned builder a function pass's context lent,
/// inserting at `P` ([`PositionedAtEnd`] or [`PositionedBefore`]).
///
/// The context checked that the builder's block is in the pass's own
/// function, and a lent builder keeps it there and builds only the body: it
/// is not [`Repositionable`], so it has no `position_*`,
/// `restore_insert_point`, `unposition`, `into_insert_block` or
/// `append_block_*`; and it is not [`Terminating`], so it emits no
/// terminator. Typed memory operations and call signatures can use existing
/// identified types. A missing or opaque schema must be defined through
/// the module's type writer before the pass runs. At `PatchBody` a terminator would change the CFG the rung
/// reports preserved; at `ReshapeCfg` the rung's CFG edits go through the
/// context (`split_block`, `edit_terminator`, the `redirect_*` family),
/// which log each edge change for the analyses the driver repairs, where a
/// lent builder's terminator would land mid-block and log nothing. Never
/// constructed: it exists only as the builder's state parameter. Mint one
/// with [`FnPatch::builder_before`](crate::FnPatch::builder_before) /
/// [`builder_at`](crate::FnPatch::builder_at) or their
/// [`FnReshape`](crate::FnReshape) twins.
pub struct InPass<P> {
    _marker: PhantomData<fn() -> P>,
}

/// Sealed marker for the type-state generic so external crates cannot
/// invent new states.
mod state_sealed {
    pub trait Sealed {
        // Only a protected loan may coalesce analysis invalidation.
        // Ordinary builders carry no additional storage.
        type Publication: Default;
        const CAN_DEFINE_SCHEMAS: bool;

        fn writer_revision(_: &Self::Publication) -> Option<&core::cell::Cell<u64>> {
            None
        }
    }

    impl Sealed for super::Unpositioned {
        type Publication = ();
        const CAN_DEFINE_SCHEMAS: bool = true;
    }
    impl Sealed for super::PositionedAtEnd {
        type Publication = ();
        const CAN_DEFINE_SCHEMAS: bool = true;
    }
    impl Sealed for super::PositionedBefore {
        type Publication = ();
        const CAN_DEFINE_SCHEMAS: bool = true;
    }
    impl<P: super::InsertionPlace> Sealed for super::InPass<P> {
        type Publication = ();
        const CAN_DEFINE_SCHEMAS: bool = false;
    }
}

/// Sealed marker trait for the [`IrBuilder`] positioning typestate.
/// The implementors are [`Unpositioned`], [`PositionedAtEnd`],
/// [`PositionedBefore`] and a pass's lent [`InPass`] builder; external crates
/// cannot invent new states. Public so
/// a caller writing its own state-generic wrapper over an `IrBuilder` field
/// can name the bound. (The in-crate Braun-SSA
/// [`SsaBuilder`](crate::SsaBuilder) used to be such a caller; since 0.0.4
/// cycle D it is one type whose cursor is data, and always stores a
/// `PositionedAtEnd` inner builder.)
pub trait BuilderPositionState: state_sealed::Sealed {
    /// Where the builder inserts, without a pass's lending: the state an
    /// [`InsertPoint`] saved from it restores to. A lent [`InPass<P>`]
    /// builder's is `P`; every other state's is itself.
    type Place: BuilderPositionState;

    /// Capability of values observed through this builder.
    type ViewCapability: Capability;

    #[doc(hidden)]
    fn view_ref<B: ModuleBrand>(
        module: ModuleRef<'_, B>,
        evidence: CrateOnly,
    ) -> ModuleRef<'_, B, Self::ViewCapability>;
}

macro_rules! mutable_builder_views {
    () => {
        type ViewCapability = Mutable;

        fn view_ref<B: ModuleBrand>(module: ModuleRef<'_, B>, _: CrateOnly) -> ModuleRef<'_, B> {
            module
        }
    };
}

impl BuilderPositionState for Unpositioned {
    type Place = Unpositioned;
    mutable_builder_views!();
}
impl BuilderPositionState for PositionedAtEnd {
    type Place = PositionedAtEnd;
    mutable_builder_views!();
}
impl BuilderPositionState for PositionedBefore {
    type Place = PositionedBefore;
    mutable_builder_views!();
}
impl<P: InsertionPlace> BuilderPositionState for InPass<P> {
    type Place = P;
    mutable_builder_views!();
}

/// Sealed bound shared by ordinary builders and the protected position
/// inside [`IrBuilder::with_position`]. Operations that require the general
/// construction surface use [`OrdinaryPosition`].
pub trait Positioning: BuilderPositionState {
    /// Persistent ID by default, or a scoped availability proof within a
    /// protected position.
    type Output<K: Copy>: Copy;

    #[doc(hidden)]
    fn output<K: Copy>(id: K, evidence: CrateOnly) -> Self::Output<K>;

    #[doc(hidden)]
    const CHECK_AVAILABILITY: bool;
}

macro_rules! persistent_position {
    () => {
        type Output<K: Copy> = K;
        const CHECK_AVAILABILITY: bool = false;

        fn output<K: Copy>(id: K, _: CrateOnly) -> K {
            id
        }
    };
}

impl Positioning for PositionedAtEnd {
    persistent_position!();
}

impl Positioning for PositionedBefore {
    persistent_position!();
}

impl<P: InsertionPlace> Positioning for InPass<P> {
    persistent_position!();
}

#[cfg(test)]
mod emission_fault_tests;
mod position;
pub use folder::PositionFolder;
pub(crate) use position::protected_store::Sealed as ProtectedStoreInput;
pub use position::{
    At, AvailabilityValueId, Available, AvailableAddress, IntoPositionedIntValue, ProtectedAddress,
    ProtectedIntOperand, ProtectedStoreOperand, StackAddress, StackSchema,
};

/// The bound for downstream helpers that use the general instruction
/// construction surface, including derived aggregate fields.
///
/// Implemented at block end, before an instruction, and in a pass's lent
/// builder. Use [`Positioning`] when a helper only needs operations shared
/// with the protected builder lent by [`IrBuilder::with_position`].
pub trait OrdinaryPosition: Positioning + BuilderPositionState<ViewCapability = Mutable> {}

impl OrdinaryPosition for PositionedAtEnd {}
impl OrdinaryPosition for PositionedBefore {}
impl<P: InsertionPlace> OrdinaryPosition for InPass<P> {}

/// The states a builder can be moved from: [`Unpositioned`],
/// [`PositionedAtEnd`] and [`PositionedBefore`], every state but a pass's
/// lent [`InPass`] builder. The bound of `position_*`,
/// `restore_insert_point`, `unposition`, `into_insert_block` and the
/// `append_block_*` family. Sealed.
#[diagnostic::on_unimplemented(
    message = "a builder a pass's context lent cannot be repositioned",
    note = "a function pass builds only into its own function: ask the context for \
            another builder with `builder_before` or `builder_at`"
)]
pub trait Repositionable: BuilderPositionState {}

impl Repositionable for Unpositioned {}
impl Repositionable for PositionedAtEnd {}
impl Repositionable for PositionedBefore {}

/// The two places a builder inserts at, [`PositionedAtEnd`] and
/// [`PositionedBefore`], free of a pass's scope. Sealed.
pub trait InsertionPlace: OrdinaryPosition + Repositionable {}

impl InsertionPlace for PositionedAtEnd {}
impl InsertionPlace for PositionedBefore {}

/// The positioned states that may emit a terminator: [`PositionedAtEnd`] and
/// [`PositionedBefore`], every positioned state but a pass's lent [`InPass`]
/// builder ([`InPass`] says why). The bound of the impls that hold every
/// terminator build, so a lent builder's call to one is `E0599` naming the
/// unmet `InPass<_>: Terminating`; the message below shows where code names
/// the bound itself (`fn close<S: Terminating>(..)`). Sealed.
#[diagnostic::on_unimplemented(
    message = "a builder in the `{Self}` state cannot emit a terminator",
    note = "terminators are built by a free positioned builder (`PositionedAtEnd` or \
            `PositionedBefore`): position an `Unpositioned` one first; a pass's lent \
            `InPass` builder builds only the function's body, and a `ReshapeCfg` pass \
            changes the CFG through its context's `split_block`, `edit_terminator` and \
            `redirect_*`"
)]
pub trait Terminating: OrdinaryPosition {}

impl Terminating for PositionedAtEnd {}
impl Terminating for PositionedBefore {}

/// Snapshot of a positioned [`IrBuilder`]'s insertion location. Mirrors
/// `IRBuilderBase::InsertPoint` in `IRBuilder.h`.
///
/// `S` is where the builder inserted, free of a pass's lending (its
/// [`BuilderPositionState::Place`]), and
/// [`IrBuilder::restore_insert_point`] restores a free builder in it: an
/// at-end snapshot restores an at-end builder, and one saved from a lent
/// [`InPass`] builder restores, through a pass context's `builder_at`, a lent
/// one again. A snapshot outlives the builder it was saved
/// from, and so its hold on the [`LayoutToken`], which is why restoring one
/// re-checks it against the live module. Only a
/// positioned builder saves one, so a snapshot always names a block (upstream's
/// empty `InsertPoint` has no counterpart).
#[derive(Branded)]
#[branded(Debug)]
pub struct InsertPoint<'ctx, R: ReturnMarker, B: ModuleBrand, S: InsertionPlace> {
    /// The insertion block's storable id. Its module tag is what
    /// [`IrBuilder::restore_insert_point`] checks, so a snapshot taken from
    /// another module's builder is refused rather than reopening whatever
    /// block sits at the same slot here.
    pub(super) block: BlockId<R, B>,
    /// The instruction the builder inserted before: `None` exactly when `S` is
    /// [`PositionedAtEnd`], as the builder it was saved from held. Captured
    /// from the same builder as `block`, so the block's tag vouches for it.
    pub(super) before: Option<ValueSlot>,
    pub(super) _state: PhantomData<S>,
    /// Variance matches every other handle in the crate (see [`FunctionValue`]):
    /// covariant in `'ctx` and `R`, **invariant** in the brand `B` (next field).
    /// The snapshot stores an id and a slot only, so shortening the `'ctx` tag is
    /// always sound — and a pass that stashes an insert point across a
    /// higher-ranked `FunctionPass::run` needs exactly that covariance.
    /// [`IrBuilder::save_insert_point`] therefore mints the tag at `'static`:
    /// the snapshot is id-shaped, not a borrow of the module token.
    pub(super) _marker: PhantomData<(&'ctx (), R)>,
    pub(super) _brand: Invariant<B>,
}

/// Per-call-site settings for the `_with_config` call, `invoke` and `callbr`
/// builders and [`IrBuilder::call_erased`].
///
/// Brand-generic because [`call_site_type`](Self::call_site_type) keeps the
/// caller's [`FunctionType`] handle rather than its slot: the builder that
/// consumes the config admits it through the checked door, so a type from
/// another module sharing the brand is refused with [`IrError::ForeignType`]
/// instead of being stored at its slot.
#[derive(Branded)]
#[branded(Debug, Clone)]
pub struct CallSiteConfig<'ctx, B: ModuleBrand> {
    name: String,
    calling_conv: CallingConv,
    attrs: CallAttributeData,
    operand_bundles: Vec<OperandBundleDef<'ctx, B>>,
    /// A record, so the override is kept `ReadOnly` whatever capability it
    /// was given at; the builder that consumes the config admits it.
    call_site_fn_ty: Option<FunctionType<'ctx, B, ReadOnly>>,
}

impl<'ctx, B: ModuleBrand + 'ctx> CallSiteConfig<'ctx, B> {
    pub fn new<Name>(name: Name) -> Self
    where
        Name: Into<String>,
    {
        Self {
            name: name.into(),
            calling_conv: CallingConv::C,
            attrs: CallAttributeData::default(),
            operand_bundles: Vec::new(),
            call_site_fn_ty: None,
        }
    }

    #[must_use]
    pub fn calling_conv(mut self, calling_conv: CallingConv) -> Self {
        self.calling_conv = calling_conv;
        self
    }

    /// Set the inline call attributes. The consuming builder checks their
    /// type identities before interning the list, returning
    /// [`IrError::ForeignType`] for a type from another module.
    #[must_use]
    pub fn attrs(mut self, attrs: CallAttributeData) -> Self {
        self.attrs = attrs;
        self
    }

    /// Override the call site's function type so it no longer derives from
    /// the callee's declaration. Mirrors LLVM's `CallBase`, which carries
    /// its own `FunctionType` independent of the callee operand: an
    /// `invoke`/`callbr` may be spelled through a function type that differs
    /// from the declared callee (opaque-pointer IR, checked by the verifier
    /// against the call's own type, not the declaration). Left unset, the
    /// call site keeps deriving its type from the callee. A type from another
    /// module is refused by the builder that consumes this config, with
    /// [`IrError::ForeignType`]. A typed call or invoke retains its declared
    /// signature and refuses a different override. A dynamic invoke retains
    /// its callee's return marker. Use [`FunctionValue::as_dyn`] to permit
    /// another return type.
    pub fn call_site_type(mut self, fn_ty: FunctionType<'ctx, B, impl Capability>) -> Self {
        self.call_site_fn_ty = Some(fn_ty.read_only());
        self
    }

    pub(super) fn call_site_fn_ty(&self) -> Option<FunctionType<'ctx, B, ReadOnly>> {
        self.call_site_fn_ty
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn calling_conv_value(&self) -> CallingConv {
        self.calling_conv
    }

    pub fn attrs_value(&self) -> &CallAttributeData {
        &self.attrs
    }

    /// The call site's operand bundles, replacing any set before. Mirrors the
    /// `ArrayRef<OperandBundleDef> OpBundles` parameter of
    /// `IRBuilderBase::CreateCall` / `CreateInvoke` / `CreateCallBr`, which
    /// upstream takes beside the arguments rather than in the
    /// `AttributeList`. The consuming builder admits every input through the
    /// checked door before anything is created: an input of another module is
    /// refused with [`IrError::ForeignValueId`].
    #[must_use]
    pub fn operand_bundles<Bundles>(mut self, bundles: Bundles) -> Self
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
    {
        self.operand_bundles = bundles.into_iter().collect();
        self
    }

    /// The operand bundles set so far.
    pub fn operand_bundles_value(&self) -> &[OperandBundleDef<'ctx, B>] {
        &self.operand_bundles
    }

    /// Consume the config into its name and the call site's stored parts,
    /// admitting every operand-bundle input against `module` — the module of
    /// the call site being built — through the checked door. Each consumer
    /// calls it before the call site is created, so a refused input leaves the
    /// module unchanged: the bundles are admitted before the attribute list is
    /// interned.
    pub(super) fn into_parts(self, module: &ModuleCore) -> IrResult<(String, CallSiteParts)> {
        self.attrs.require_owner(module.id())?;
        let operand_bundles = store_operand_bundles(self.operand_bundles, module.id())?;
        Ok((
            self.name,
            CallSiteParts::new(self.calling_conv, self.attrs, operand_bundles),
        ))
    }
}

/// Crate-internal: the `CallInst::init` / `CallBrInst::init` assertion
/// ("Calling a function with a bad signature!", `lib/IR/Instructions.cpp`) and
/// `Verifier::visitCallBase`'s arity/type check, at creation: the argument
/// count must equal the parameter count exactly (or be at least the parameter
/// count for a vararg callee), and each fixed argument's type must equal the
/// parameter type at that position exactly. `fn_ty` and every argument must
/// already be admitted into `module`.
pub(crate) fn validate_call_site_args<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    module: &'ctx ModuleCore,
    fn_ty: FunctionType<'ctx, B, C>,
    args: &[ValueSlot],
) -> IrResult<()> {
    let params = fn_ty.params();
    let expected = params.len();
    let got = args.len();
    let count_ok = if fn_ty.is_var_arg() {
        got >= expected
    } else {
        got == expected
    };
    if !count_ok {
        return Err(IrError::CallArgumentCountMismatch { expected, got });
    }
    for (i, (&arg, param_ty)) in args.iter().zip(params).enumerate() {
        let arg_ty_id = module.context().value_data(arg).ty;
        // Internal: every caller admits `fn_ty` before validating.
        if arg_ty_id != param_ty.slot_trusting_same_module() {
            let arg_ty = Type::new(arg_ty_id, ModuleRef::<B, ReadOnly>::new(module));
            return Err(IrError::CallArgumentTypeMismatch {
                index: i,
                expected: param_ty.to_string(),
                got: arg_ty.to_string(),
            });
        }
    }
    Ok(())
}

/// Crate-internal: the operands of a call site with an erased callee, each
/// admitted into its module and checked against the resolved call-site type.
/// Built only by [`admit_erased_call_operands`].
pub(crate) struct ErasedCallOperands<'ctx, B: ModuleBrand> {
    /// The call site's own function type (`CallBase::getFunctionType`).
    pub(crate) fn_ty: FunctionType<'ctx, B>,
    /// `fn_ty`'s return type: the instruction's type.
    pub(crate) return_ty: TypeSlot,
    /// The called operand (`CallBase::getCalledOperand`).
    pub(crate) callee: ValueSlot,
    /// The arguments, in order.
    pub(crate) args: Vec<ValueSlot>,
}

/// Crate-internal: everything a call site with an erased callee checks before
/// it exists, shared by [`IrBuilder::call_erased`] and the detached call-site
/// constructors so the two cannot disagree. In order: `fn_ty` and `callee`
/// are admitted into `module`; the call-site type is resolved against
/// `config` ([`resolve_erased_call_site_type`]); the caller's return marker
/// `R` must describe its return type ([`IrError::ReturnTypeMismatch`]); every
/// argument is admitted, then all of them checked against the type
/// ([`validate_call_site_args`] — `CallInst::init`'s "Calling a function with
/// a bad signature!" assertion). Nothing is created.
pub(crate) fn admit_erased_call_operands<'ctx, R, B, I, V>(
    module_ref: ModuleRef<'ctx, B, Mutable>,
    fn_ty: FunctionType<'ctx, B, impl Capability>,
    callee: Value<'ctx, B>,
    args: I,
    config: &CallSiteConfig<'ctx, B>,
) -> IrResult<ErasedCallOperands<'ctx, B>>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    I: IntoIterator<Item = V>,
    V: IntoErasedValue<'ctx, B>,
{
    let module = module_ref.module();
    // Boundary: the caller's spelled function type and callee, admitted
    // before either is read.
    let fn_ty = fn_ty.admitted_at(module_ref)?;
    let callee = callee.slot_in(module.id())?;
    let (fn_ty, return_ty) = resolve_erased_call_site_type(module_ref, fn_ty, config)?;
    crate::function::require_return_marker::<R, _>(fn_ty.return_type())?;
    let mut arg_ids: Vec<ValueSlot> = Vec::new();
    for arg in args {
        let v = arg.into_erased_value(module_ref)?;
        arg_ids.push(v.slot_trusting_same_module());
    }
    validate_call_site_args(module, fn_ty, &arg_ids)?;
    Ok(ErasedCallOperands {
        fn_ty,
        return_ty,
        callee,
        args: arg_ids,
    })
}

/// Crate-internal: the `(function_type, return_type)` a call site with an
/// erased callee carries. `spelled_fn_ty` is the caller's explicit type — the
/// `FunctionType *` half of `IRBuilder::CreateCall(FunctionType*, Value*, …)`,
/// which is the only source available when the callee is a bare [`Value`]
/// with no declaration to read — and the caller has already admitted it. A
/// [`CallSiteConfig::call_site_type`] override still wins, admitted into
/// `module` here, so the field is never silently ignored; that is the same
/// precedence `IrBuilder::resolve_call_site_type` applies for a declared
/// callee.
pub(crate) fn resolve_erased_call_site_type<'ctx, B: ModuleBrand + 'ctx>(
    module_ref: ModuleRef<'ctx, B, Mutable>,
    spelled_fn_ty: FunctionType<'ctx, B>,
    config: &CallSiteConfig<'ctx, B>,
) -> IrResult<(FunctionType<'ctx, B>, TypeSlot)> {
    let fn_ty = match config.call_site_fn_ty() {
        // Boundary: the caller's `call_site_type` override, admitted and
        // re-minted at the authority's reference.
        Some(fn_ty) => fn_ty.admitted_at(module_ref)?,
        // Internal: the caller admitted the spelled type at its entry.
        None => spelled_fn_ty,
    };
    Ok((fn_ty, fn_ty.return_type().slot_trusting_same_module()))
}

/// Crate-internal: admit every input of `bundles` into `owner` through the
/// checked door ([`OperandBundleDef::into_stored`]), in order, refusing the
/// first input of another module with [`IrError::ForeignValueId`]. The one
/// route from a caller's bundles to a call site's stored ones.
pub(crate) fn store_operand_bundles<'ctx, B, Bundles>(
    bundles: Bundles,
    owner: ModuleId,
) -> IrResult<Box<[OperandBundleData]>>
where
    B: ModuleBrand + 'ctx,
    Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
{
    bundles
        .into_iter()
        .map(|bundle| bundle.into_stored(owner))
        .collect()
}

enum PhiPlacement {
    AfterPhis,
    BlockStart,
}

/// Builder for a chain of [`Instruction`]s appended to a
/// [`BasicBlock`].
///
/// Type parameters:
/// - `F` — folder strategy (defaults to [`ConstantFolder`]).
/// - `S` — insertion-point type-state ([`Unpositioned`] /
///   [`PositionedAtEnd`] / [`PositionedBefore`], or a pass's lent
///   [`InPass`] builder).
/// - `R` — parent function's [`ReturnMarker`].
pub struct IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: BuilderPositionState,
    R: ReturnMarker,
{
    module: &'ctx ModuleCore,
    /// The borrow of the module's [`LayoutToken`]: every public constructor
    /// takes the token as `&'m mut`, so the token stays mutably borrowed for
    /// as long as the builder exists. No other builder and no
    /// position-moving edit can run on the module meanwhile, so the insertion
    /// point cannot go stale. The token itself carries no data the builder
    /// needs, so only its borrow is kept.
    _key: PhantomData<(&'m mut (), &'m &'ctx ModuleCore)>,
    publication: S::Publication,
    insert_block: Option<BasicBlock<'ctx, R, Unterminated, B>>,
    /// Optional insertion anchor: when `Some(id)`, new instructions are
    /// inserted *before* the instruction with this id (mirrors upstream
    /// `IRBuilder::SetInsertPoint(Instruction*)`). When `None`, new
    /// instructions append to the end of `insert_block`.
    ///
    /// Invariant: `None` whenever `S` is [`Unpositioned`] or
    /// [`PositionedAtEnd`]; the field is private and every constructor of those
    /// states writes `None`. When `Some`, the anchor is in `insert_block` for
    /// the builder's whole life: the builder holds the [`LayoutToken`] that
    /// every position-moving edit needs (see `_key`).
    insert_before: Option<ValueSlot>,
    folder: F,
    fmf: super::fmf::FastMathFlags,
    _state: PhantomData<S>,
}

/// Hand-written rather than derived: a `derive` would bound the folder
/// parameter `F: Debug`, and a folder is a strategy type with no obligation
/// to be printable. The folder is reported by type name instead.
impl<'m, 'ctx, B, F, S, R> core::fmt::Debug for IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: BuilderPositionState,
    R: ReturnMarker,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("IrBuilder")
            .field("module", &self.module.id())
            .field("insert_block", &self.insert_block)
            .field("insert_before", &self.insert_before)
            .field("fast_math_flags", &self.fmf)
            .field("folder", &core::any::type_name::<F>())
            .finish()
    }
}

// --------------------------------------------------------------------------
// Constructors
// --------------------------------------------------------------------------

impl<'m, 'ctx, B> IrBuilder<'m, 'ctx, B, ConstantFolder, Unpositioned, Dyn>
where
    B: ModuleBrand + 'ctx,
{
    /// Construct an unpositioned builder using the default
    /// [`ConstantFolder`]. The runtime-checked [`Dyn`] return marker
    /// matches the runtime-equality `ret` path; use
    /// [`IrBuilder::new_for`] when the caller already knows the return
    /// shape statically.
    ///
    /// The builder holds `key` `&mut` for as long as it lives
    /// ([`LayoutToken`]): one builder per module at a time.
    pub fn new(key: &'m mut LayoutToken<'ctx, B>) -> Self {
        IrBuilder::with_folder(key, ConstantFolder)
    }

    /// Construct an unpositioned, typed-return builder. Use this
    /// when the caller already knows the parent function's return
    /// shape; the resulting builder's `ret` is statically
    /// typed.
    ///
    /// ```ignore
    /// let mut key = module.layout_token();
    /// let b = IrBuilder::new_for::<i32>(&mut key);
    /// ```
    pub fn new_for<R>(
        key: &'m mut LayoutToken<'ctx, B>,
    ) -> IrBuilder<'m, 'ctx, B, ConstantFolder, Unpositioned, R>
    where
        R: ReturnMarker,
    {
        IrBuilder::with_folder(key, ConstantFolder)
    }

    /// Construct an unpositioned builder from a Rust function-pointer
    /// signature's return schema.
    pub fn new_for_return<Sig>(
        key: &'m mut LayoutToken<'ctx, B>,
    ) -> IrBuilder<'m, 'ctx, B, ConstantFolder, Unpositioned, <Sig::Ret as FunctionReturn>::Marker>
    where
        Sig: FunctionSignature,
    {
        IrBuilder::with_folder(key, ConstantFolder)
    }
}

impl<'m, 'ctx, B, R> IrBuilder<'m, 'ctx, B, ConstantFolder, PositionedAtEnd, R>
where
    B: ModuleBrand + 'ctx,
    R: ReturnMarker,
{
    /// Create a builder already positioned at the end of `bb`, inferring the
    /// return marker `R` from the block — the block already pins it, so no
    /// turbofish is needed. Equivalent to
    /// `new_for::<R>(key).try_position_at_end(bb)` but with `R` derived, and
    /// for any brand. Installs
    /// the default [`ConstantFolder`], matching [`new_for`](Self::new_for).
    /// [`new_for`](Self::new_for) remains for the unpositioned case (build a
    /// block first).
    ///
    /// Accepts a block carrying any parameter schema `Params` — mirroring
    /// [`position_at_end`](Self::position_at_end), which erases the parameter
    /// marker at the insertion point.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignValueId`] if `bb` belongs to another module than
    /// `key`'s, as every positioning entry refuses a block of another module.
    /// Two modules of a shared brand (every `Module::dynamic` is `DynBrand`)
    /// have blocks of one type, so only the module tag tells them apart, and
    /// a builder over the token's module must not write into another
    /// module's block.
    pub fn at_end<Params>(
        key: &'m mut LayoutToken<'ctx, B>,
        bb: BasicBlock<'ctx, R, Unterminated, B, Params>,
    ) -> IrResult<IrBuilder<'m, 'ctx, B, ConstantFolder, PositionedAtEnd, R>>
    where
        Params: BlockParams,
    {
        IrBuilder::new_for::<R>(key).try_position_at_end(bb)
    }
}

impl<'m, 'ctx, B, F, R> IrBuilder<'m, 'ctx, B, F, Unpositioned, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    R: ReturnMarker,
{
    /// Construct an unpositioned builder using a caller-supplied folder,
    /// holding `key` `&mut` for as long as it lives ([`LayoutToken`]).
    pub fn with_folder(key: &'m mut LayoutToken<'ctx, B>, folder: F) -> Self {
        Self {
            module: key.module().core_ref(),
            _key: PhantomData,
            publication: Default::default(),
            insert_block: None,
            insert_before: None,
            folder,
            fmf: super::fmf::FastMathFlags::empty(),
            _state: PhantomData,
        }
    }
}

/// The SSA session owns its insertion point across switches. Only a
/// reference to the positioned builder can leave this cursor. The layout
/// loan stays here through every reposition, clear and PHI insertion.
pub(super) struct SsaCursor<'session, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    R: ReturnMarker,
{
    layout: &'session mut LayoutToken<'ctx, B>,
    positioned: Option<IrBuilder<'ctx, 'ctx, B, F, PositionedAtEnd, R>>,
}

impl<'session, 'ctx, B, F, R> SsaCursor<'session, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    R: ReturnMarker,
{
    pub(super) fn new(layout: &'session mut LayoutToken<'ctx, B>) -> Self {
        Self {
            layout,
            positioned: None,
        }
    }

    pub(super) fn module(&self) -> &'ctx Module<B, Unverified> {
        self.layout.module()
    }

    pub(super) fn current(&self) -> Option<&IrBuilder<'ctx, 'ctx, B, F, PositionedAtEnd, R>> {
        self.positioned.as_ref()
    }

    pub(super) fn position(&mut self, block: BlockId<R, B>, folder: F) -> IrResult<()> {
        let next = IrBuilder::with_folder(self.layout, folder).position_at_end_dyn(block)?;
        // Keep the admitted point inside the owner of the layout loan.
        // Its handles borrow the module and its use borrows this cursor.
        self.positioned = Some(IrBuilder {
            module: next.module,
            _key: PhantomData,
            publication: next.publication,
            insert_block: next.insert_block,
            insert_before: next.insert_before,
            folder: next.folder,
            fmf: next.fmf,
            _state: PhantomData,
        });
        Ok(())
    }

    /// A custom folder's destructor can run user code. A terminator
    /// releases it only after the publication has completed.
    pub(super) fn clear(&mut self) -> Option<F> {
        self.positioned.take().map(|builder| builder.folder)
    }

    pub(super) fn make_phi(
        &mut self,
        edit: &crate::module::PendingSemanticEdit<'_>,
        block: ValueSlot,
        ty: TypeSlot,
    ) -> ValueSlot {
        IrBuilder::new(self.layout)
            .make_phi_in_block(edit, block, ty)
            .slot_trusting_same_module()
    }
}

impl crate::module::PendingSemanticEdit<'_> {
    /// Publish the PHI operand and its reverse edge under one guard.
    pub(super) fn append_checked_phi_incoming(
        &self,
        phi: &PhiData,
        result: ValueSlot,
        incoming: ValueSlot,
        predecessor: ValueSlot,
    ) {
        self.invalidate_instruction_match(result);
        phi.incoming.write(self).push((
            crate::publication_cell::PublicationCell::new(incoming),
            predecessor,
        ));
        self.add_use(incoming, ValueUse::Instruction(result));
    }
}

// --------------------------------------------------------------------------
// The reads every state has (`view`, `try_view`), the snapshot every
// positioned state has (`save_insert_point`), and the positioning methods
// every `Repositionable` state has — every state but a
// pass's lent `InPass` builder: to `PositionedAtEnd` (`position_at_end*`), to
// `PositionedBefore` (`position_before`), to whichever `position_past_allocas`
// lands in, or to the state an `InsertPoint` was saved in
// (`restore_insert_point`).
// --------------------------------------------------------------------------

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: BuilderPositionState,
    R: ReturnMarker,
{
    /// Resolve a storable value id minted in this builder's module back into
    /// its borrowing handle — the builder-side twin of
    /// [`Module::resolve`](crate::Module::resolve).
    ///
    /// Builder methods hand back ids (the storable currency); a handle is the
    /// ephemeral *view* you take when you need to read from a value
    /// (`b.resolve(sum)?.ty()`). At a build site the owning [`Module`] token is
    /// frequently not in scope while the builder always is, so this is the
    /// canonical read path inside a function body.
    ///
    /// The module-tag check happens exactly as in
    /// [`Module::resolve`](crate::Module::resolve): the id's tag is compared against
    /// this builder's module *before* the arena is touched, so an id minted in
    /// a different module can never mis-resolve against an in-range slot here.
    ///
    /// An owner mismatch, erased slot or interrupted write is an error. Success
    /// establishes a live identity in this owner. An instruction may still
    /// be detached or unavailable at a particular insertion point.
    #[inline]
    pub fn resolve<I>(&self, id: I) -> IrResult<I::View<S::ViewCapability>>
    where
        I: ViewIn<'ctx, B>,
    {
        id.resolve_checked(S::view_ref(self.mutable_ref(), CrateOnly(())))
    }

    /// A presence-only lookup. Use [`resolve`](Self::resolve) for admission errors.
    #[inline]
    pub fn try_view<I>(&self, id: I) -> Option<I::View<S::ViewCapability>>
    where
        I: ViewIn<'ctx, B>,
    {
        self.resolve(id).ok()
    }

    /// Attach a record during ordinary construction. Register its uses
    /// before later parser fixups can replace a forward reference.
    pub fn push_instruction_debug_record(
        &mut self,
        target: ValueId<B>,
        record: crate::metadata::DebugRecord<B>,
    ) -> IrResult<()>
    where
        S: InsertionPlace,
    {
        crate::instruction::push_instruction_debug_record(
            self.publication_authority(),
            target,
            record,
        )
    }

    /// The builder's [`ModuleView`], which is how it reaches the
    /// user-implementable typed-signature traits ([`FunctionReturn::ir_type`],
    /// `FunctionParam::ir_type`, …).
    ///
    /// Those traits used to be declared against `&Module<Unverified>`, and the
    /// builder — which stores only `&'ctx ModuleCore` beside the borrow of its
    /// [`LayoutToken`] — had to fabricate an ephemeral borrowed `Module` to
    /// call them, then re-anchor every answer from that local region back to
    /// `'ctx` through its id. Declaring the schema traits against the view
    /// deletes both the fabricated token and the re-anchoring: a view is
    /// already `'ctx`-anchored, so the type it hands back is directly usable.
    #[inline]
    fn schema_view(&self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.module)
    }

    /// The builder's module at [`Mutable`]: the reference every handle the
    /// builder mints, and every operand it admits, is re-minted at.
    #[inline]
    pub(crate) fn mutable_ref(&self) -> ModuleRef<'ctx, B, Mutable> {
        // capability (proof): every constructor borrows a LayoutToken
        // exclusively or moves an existing builder's module. SsaCursor
        // retains its layout loan and lends the stored builder by reference.
        ModuleRef::from(self.schema_view()).mutable_at_marked_boundary()
    }

    /// A type handle of any capability, admitted against this builder's
    /// module through the checked door and re-minted at the builder's own
    /// reference — the type twin of how every value operand is lifted.
    ///
    /// A view mints [`ReadOnly`](crate::ReadOnly) types, and a schema trait
    /// is caller code that may hand back a type of another module, so this
    /// is the one route from either into a type the builder builds with.
    #[inline]
    fn admit_type<T>(&self, ty: T) -> IrResult<Type<'ctx, B>>
    where
        T: IrType<'ctx, B>,
    {
        let slot = ty.as_type().slot_in(self.module.id())?;
        Ok(Type::new(slot, self.mutable_ref()))
    }

    /// Position the builder at the end of the block named by a storable
    /// [`BlockId`] — the **checked** escape hatch for dynamic or recovered
    /// control-flow graphs, where the linear
    /// [`BasicBlock`] token was consumed long ago (a pass walking
    /// `function.basic_blocks()`, a parser resuming a forward-referenced label,
    /// an analysis re-entering a block it recorded).
    ///
    /// The ID establishes neither the state of the block nor its owner.
    /// Resolve it first, then refuse a current terminator with
    /// [`BuilderError::PositionAfterTerminator`].
    ///
    /// The `Params` marker is erased at the insertion point, exactly as in
    /// [`position_at_end`](Self::position_at_end): block parameters constrain
    /// branch edges, not insertion.
    pub fn position_at_end_dyn<Params>(
        self,
        block: BlockId<R, B, Params>,
    ) -> IrResult<IrBuilder<'m, 'ctx, B, F, PositionedAtEnd, R>>
    where
        Params: BlockParams,
        S: Repositionable,
    {
        let module_ref = self.mutable_ref();
        let label = block.resolve_checked(module_ref)?;
        let insert_block: BasicBlock<'ctx, R, Unterminated, B> = label.to_block();
        self.position_at_live_end(insert_block)
    }

    /// Position the builder at the end of `bb`, from any state. Mirrors
    /// `IRBuilder::SetInsertPoint(BasicBlock*)`. The block's
    /// [`ReturnMarker`] must match the builder's.
    ///
    /// Accepts a block carrying any parameter schema `Params` — including a
    /// typed block from
    /// [`append_block_typed`](Self::append_block_typed) — so a typed
    /// [`BlockCall`] target can be given a body. The parameter marker is
    /// irrelevant to insertion (it constrains only branch edges), so it is
    /// erased at the insertion point.
    ///
    /// The [`UniqueBrand`](crate::UniqueBrand) establishes ownership. The
    /// marker describes the block at creation. Its ID may since have been
    /// used to terminate or remove it. Check the current state when acquiring
    /// the insertion point. Use [`try_position_at_end`](Self::try_position_at_end)
    /// for a shared brand, which also needs an owner check.
    pub fn position_at_end<Params>(
        self,
        bb: BasicBlock<'ctx, R, Unterminated, B, Params>,
    ) -> IrResult<IrBuilder<'m, 'ctx, B, F, PositionedAtEnd, R>>
    where
        Params: BlockParams,
        B: crate::UniqueBrand,
        S: Repositionable,
    {
        // A unique brand ties both live loans to this owner.
        self.mutable_ref()
            .require_live(bb.slot_trusting_same_module())?;
        self.position_at_live_end(bb)
    }

    /// The checked form of [`position_at_end`](Self::position_at_end), for any
    /// brand — the one a `Module::dynamic` builder uses.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignValueId`] if `bb` belongs to another module than
    /// the builder's, as [`position_at_end_dyn`](Self::position_at_end_dyn)
    /// and [`restore_insert_point`](Self::restore_insert_point) refuse one.
    /// Two modules of one shared brand have blocks of one type, so only the
    /// module tag tells them apart.
    pub fn try_position_at_end<Params>(
        self,
        bb: BasicBlock<'ctx, R, Unterminated, B, Params>,
    ) -> IrResult<IrBuilder<'m, 'ctx, B, F, PositionedAtEnd, R>>
    where
        Params: BlockParams,
        S: Repositionable,
    {
        bb.id().slot_in(self.mutable_ref())?;
        self.position_at_live_end(bb)
    }

    fn position_at_live_end<Params: BlockParams>(
        self,
        bb: BasicBlock<'ctx, R, Unterminated, B, Params>,
    ) -> IrResult<IrBuilder<'m, 'ctx, B, F, PositionedAtEnd, R>>
    where
        S: Repositionable,
    {
        if bb
            .stored_last_instruction()
            .is_some_and(|last| last.is_terminator())
        {
            return Err(BuilderError::PositionAfterTerminator.into());
        }
        // Same-module block: callers admitted ownership and liveness before reading the end.
        Ok(self.position_at_end_trusting_same_module(bb))
    }

    /// [`position_at_end`](Self::position_at_end) without the brand bound or
    /// the module comparison, for crate code whose `bb` is provably of the
    /// builder's module: a block it just created, or one read from the
    /// builder's own function. Each caller says why under a
    /// `// Same-module block:` comment, which `tests/position_door_drift.rs`
    /// requires.
    pub(crate) fn position_at_end_trusting_same_module<Params>(
        self,
        bb: BasicBlock<'ctx, R, Unterminated, B, Params>,
    ) -> IrBuilder<'m, 'ctx, B, F, PositionedAtEnd, R>
    where
        Params: BlockParams,
        S: Repositionable,
    {
        IrBuilder {
            module: self.module,
            _key: PhantomData,
            publication: Default::default(),
            insert_block: Some(bb.retag_params::<BlockParamsDyn>()),
            insert_before: None,
            folder: self.folder,
            fmf: self.fmf,
            _state: PhantomData,
        }
    }

    /// Re-anchor the builder *before* the given attached instruction.
    /// New instructions land between the prior instruction and `anchor`.
    /// Mirrors `IRBuilder::SetInsertPoint(Instruction *I)` in `IRBuilder.h`,
    /// which sets `BB = I->getParent(); InsertPt = I->getIterator();`.
    ///
    /// Takes a [`PlacedInstruction`], so an instruction that was never in a
    /// block cannot reach this call at all (D1); mint one with
    /// [`InstructionView::placed`] or [`Instruction::placed`].
    ///
    /// Errors with [`IrError::ForeignValueId`] if `anchor` belongs to another
    /// module, and with [`IrError::InstructionHasNoParent`] if the anchor was
    /// detached after the witness was made. Moving the anchor to a different
    /// block yields [`crate::BlockError::AnchorNotInBlock`].
    ///
    /// A constrained return marker requires a parent function
    /// ([`BlockError::BlockNotInFunction`]) whose return type matches
    /// ([`IrError::ReturnTypeMismatch`]). [`Dyn`] also accepts orphan blocks.
    ///
    /// The witness may be of any capability — naming an anchor is not
    /// mutating it; the builder's own module carries the authority.
    pub fn position_before<C2: Capability>(
        self,
        anchor: PlacedInstruction<'ctx, B, C2>,
    ) -> IrResult<IrBuilder<'m, 'ctx, B, F, PositionedBefore, R>>
    where
        S: Repositionable,
    {
        let (anchor_id, parent_block_id) = anchor.admit(self.mutable_ref())?;
        let positioned = self.position_before_admitted(anchor_id, parent_block_id);
        // An erased anchor does not prove R. The caller can recover a
        // BlockId<R> from this position and reopen it in a later builder.
        if !matches!(R::expected_kind(), ExpectedRetKind::Dyn) {
            let function = positioned
                .positioned_block()
                .stored_parent_function()
                .ok_or(BlockError::BlockNotInFunction)?;
            crate::function::require_return_marker::<R, _>(function.return_type())?;
        }
        Ok(positioned)
    }

    // The caller holds the layout and already admitted the anchor in this
    // block. A constrained return marker also needs its own admission.
    pub(super) fn position_before_admitted(
        self,
        anchor_id: ValueSlot,
        parent_block_id: ValueSlot,
    ) -> IrBuilder<'m, 'ctx, B, F, PositionedBefore, R>
    where
        S: Repositionable,
    {
        let label_ty = self
            .module
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let bb = BasicBlock::<R, Unterminated, B>::from_parts(
            parent_block_id,
            self.mutable_ref(),
            label_ty,
        );
        IrBuilder {
            module: self.module,
            _key: PhantomData,
            publication: Default::default(),
            insert_block: Some(bb),
            insert_before: Some(anchor_id),
            folder: self.folder,
            fmf: self.fmf,
            _state: PhantomData,
        }
    }

    /// Position at the entry block, past any leading `alloca`s. Mirrors
    /// `IRBuilder::SetInsertPointPastAllocas(Function*)` in `IRBuilder.h`,
    /// which sets `BB = &F->getEntryBlock(); InsertPt = BB->getFirstNonPHIOrDbgOrAlloca();`.
    ///
    /// Where that lands is known only at run time — before the first
    /// instruction that is no `alloca`, or the block's end when every
    /// instruction is one — so the answer is a [`PastAllocas`] naming which.
    ///
    /// # Errors
    ///
    /// [`BuilderError::FunctionWithoutBlocks`] for a declaration: it has no
    /// entry block, where upstream's `getEntryBlock` is undefined.
    pub fn position_past_allocas<C: Capability>(
        self,
        f: FunctionValue<'ctx, R, B, C>,
    ) -> IrResult<PastAllocas<'m, 'ctx, B, F, R>>
    where
        S: Repositionable,
    {
        let module = self.mutable_ref();
        // Boundary: the caller's function, admitted against this builder's
        // module before any of its blocks or instructions is read.
        f.slot_in(module.id())?;
        let entry = f
            .stored_entry_block()
            .ok_or(BuilderError::FunctionWithoutBlocks)?;
        // Find the first non-alloca instruction id, mirroring
        // `BasicBlock::getFirstNonPHIOrDbgOrAlloca`. We don't ship phi/dbg
        // filters yet, so the practical filter here is alloca-only.
        let mut anchor: Option<ValueSlot> = None;
        for inst in entry.stored_instructions() {
            match inst.kind() {
                Some(InstructionKind::Alloca(_)) => continue,
                _ => {
                    // Internal: an instruction of `f`, admitted above.
                    anchor = Some(inst.to_erased().slot_trusting_same_module());
                    break;
                }
            }
        }
        // The entry block, re-minted at the builder's own reference: that is
        // what lets a function of either capability position the builder.
        let label_ty = module.label_type().as_type().slot_trusting_same_module();
        // Internal: the entry block of `f`, admitted above.
        let entry_slot = entry.to_erased().slot_trusting_same_module();
        let insert_block =
            BasicBlock::<R, Unterminated, B>::from_parts(entry_slot, module, label_ty);
        Ok(match anchor {
            Some(anchor) => PastAllocas::Before(IrBuilder {
                module: self.module,
                _key: PhantomData,
                publication: Default::default(),
                insert_block: Some(insert_block),
                insert_before: Some(anchor),
                folder: self.folder,
                fmf: self.fmf,
                _state: PhantomData,
            }),
            None => PastAllocas::AtEnd(IrBuilder {
                module: self.module,
                _key: PhantomData,
                publication: Default::default(),
                insert_block: Some(insert_block),
                insert_before: None,
                folder: self.folder,
                fmf: self.fmf,
                _state: PhantomData,
            }),
        })
    }

    /// Snapshot the current insertion location. Mirrors
    /// `IrBuilder::saveIP` (returns `InsertPoint(BB, InsertPt)`).
    ///
    /// The snapshot **borrows nothing** — it is a block id and an arena slot
    /// plus the brand — so it is minted at `'static` and shrinks to whatever region the
    /// consumer names. That matters now that a [`Module`] owns its storage: a
    /// pass that stashes an insert point and is then handed to a driver which
    /// *moves* the module token (every typestate transition is a move) would
    /// otherwise be holding a borrow of a token that no longer exists. The
    /// brand `B` guards against a module of another brand, and
    /// [`restore_insert_point`](Self::restore_insert_point) compares the block
    /// id's module tag, which guards two modules sharing one brand, before it
    /// re-validates the block against the live module.
    ///
    /// Only a positioned builder has a location to save. The snapshot keeps
    /// where the builder inserts, [`BuilderPositionState::Place`]: a free
    /// builder's own state, and for a pass's lent [`InPass<P>`] builder its
    /// `P`. So [`restore_insert_point`](Self::restore_insert_point) gives
    /// back a free builder of that state, and a pass context's `builder_at` a
    /// lent one.
    pub fn save_insert_point(&self) -> InsertPoint<'static, R, B, S::Place>
    where
        S: OrdinaryPosition,
        S::Place: InsertionPlace,
    {
        InsertPoint {
            block: self.insert_block().id(),
            before: self.insert_before,
            _state: PhantomData,
            _marker: PhantomData,
            _brand: PhantomData,
        }
    }

    /// Restore a previously-saved insertion point, in the state it was saved
    /// in. Mirrors `IrBuilder::restoreIP(InsertPoint)`.
    ///
    /// # Errors
    ///
    /// - [`IrError::ForeignValueId`] for a snapshot taken from another
    ///   module's builder;
    /// - [`BuilderError::RestoreAfterTerminator`] for an at-end snapshot of a
    ///   block that has since grown a terminator;
    /// - [`BlockError::AnchorNotInBlock`] for a snapshot positioned before an
    ///   instruction that has since left the block, refused here rather than
    ///   at the first build.
    pub fn restore_insert_point<Saved: InsertionPlace>(
        self,
        ip: InsertPoint<'ctx, R, B, Saved>,
    ) -> IrResult<IrBuilder<'m, 'ctx, B, F, Saved, R>>
    where
        S: Repositionable,
    {
        let module_ref = self.mutable_ref();
        // Boundary: a snapshot from another module's builder carries that
        // module's tag, compared here before the arena is read.
        let label = ip.block.into_basic_block_label(module_ref)?;
        let insert_block: BasicBlock<'ctx, R, Unterminated, B> = label.to_block();
        match ip.before {
            None if insert_block
                .stored_last_instruction()
                .is_some_and(|inst| inst.is_terminator()) =>
            {
                return Err(BuilderError::RestoreAfterTerminator.into());
            }
            Some(anchor) if !insert_block.holds_instruction(anchor) => {
                return Err(BlockError::AnchorNotInBlock.into());
            }
            None | Some(_) => {}
        }
        Ok(IrBuilder {
            module: self.module,
            _key: PhantomData,
            publication: Default::default(),
            insert_block: Some(insert_block),
            insert_before: ip.before,
            folder: self.folder,
            fmf: self.fmf,
            _state: PhantomData,
        })
    }

    /// Add an incoming `(value, block)` pair to a phi instruction identified
    /// by its erased [`Value`] handle. This is the dynamic
    /// counterpart to [`PhiInst::add_incoming`] for
    /// use by a parser with a full layout loan. A pass's insertion
    /// point cannot authorize a write to an arbitrary PHI.
    ///
    /// Errors if `phi_val` does not refer to a phi instruction, if `val`'s
    /// type does not match the phi's result type
    /// ([`IrError::TypeMismatch`]), or if the phi already has an entry for
    /// `block` with a *different* value
    /// ([`IrError::AmbiguousPhiIncoming`]) — the same result-type and
    /// differing-duplicate rules the typed [`PhiInst::add_incoming`]
    /// enforces, applied here so the parser / ssa_builder callers reject at
    /// the call site instead of deferring to
    /// [`Module::verify`](crate::Module::verify). A same-block *same-value*
    /// duplicate stays legal (multi-edges from `switch`). `val` and `block`
    /// already carry the builder brand `B`; remaining predecessor-set
    /// coherence is verified by [`Module::verify`](crate::Module::verify).
    ///
    /// Every parameter speaks the storable-id currency (0.0.4): `phi_val`
    /// and `val` take anything that lifts to an erased value — including the
    /// phi ids the phi builders hand back and any value id — and `block` takes
    /// any [`IntoBasicBlockLabel`], so a [`BlockId`] recovered from a
    /// predecessor walk goes straight in without a view.
    ///
    /// [`PhiInst::add_incoming`]: crate::PhiInst::add_incoming
    /// Internal contract shared with the in-tree `.ll` parser and the SSA
    /// builder (hence `#[doc(hidden)]`); block arguments are the public
    /// phi-authoring surface, so this is not part of the supported API and may
    /// change without notice.
    #[doc(hidden)]
    pub fn phi_add_incoming_from_value<RBb, Phi, Val, Block>(
        &self,
        phi_val: Phi,
        val: Val,
        block: Block,
    ) -> IrResult<()>
    where
        S: Repositionable<ViewCapability = Mutable>,
        RBb: ReturnMarker,
        Phi: IntoErasedValue<'ctx, B>,
        Val: IntoErasedValue<'ctx, B>,
        Block: IntoBasicBlockLabel<'ctx, RBb, B>,
    {
        let phi_val = phi_val.into_erased_value(self.mutable_ref())?;
        let val = val.into_erased_value(self.mutable_ref())?;
        let block = block.into_basic_block_label(self.mutable_ref())?;
        // Internal: the phi, the value and the block were each admitted
        // against this module by the lifts just above.
        let phi_id = phi_val.slot_trusting_same_module();
        let val_id = val.slot_trusting_same_module();
        let val_ty = val.ty().slot_trusting_same_module();
        // Access the phi payload via the module's instruction data.
        let inst_data = self.module.context().value_data(phi_id);
        let inst_kind_data = match &inst_data.kind {
            ValueKindData::Instruction(i) => &i.kind,
            _ => {
                return Err(BuilderError::PhiTargetNotAnInstruction.into());
            }
        };
        let phi_payload = match inst_kind_data {
            InstructionKindData::Phi(p) => p,
            _ => {
                return Err(BuilderError::PhiTargetNotAPhi.into());
            }
        };
        // Result-type check: the same rule the typed `PhiInst::add_incoming`
        // enforces, applied here so the parser / ssa_builder paths reject a
        // mismatched incoming at the call site rather than deferring to
        // `Module::verify`.
        let phi_ty = inst_data.ty;
        if val_ty != phi_ty {
            return Err(IrError::TypeIdentityMismatch {
                expected: Type::new(phi_ty, self.mutable_ref()).rendered(),
                got: Type::new(val_ty, self.mutable_ref()).rendered(),
            });
        }
        crate::instr_types::HungOffOperands::Phi
            .require_room(phi_payload.incoming.borrow().len(), 1)?;
        self.add_admitted_phi_input(
            None,
            phi_payload,
            phi_id,
            val_id,
            block.slot_trusting_same_module(),
        )
    }

    // The owner, liveness and exact incoming type have been admitted.
    // Predecessor conflicts are checked per occurrence, so earlier
    // successful incoming edges retain their documented publication.
    fn add_admitted_phi_input(
        &self,
        revision: Option<&core::cell::Cell<u64>>,
        phi_payload: &PhiData,
        phi_id: ValueSlot,
        val_id: ValueSlot,
        block_id: ValueSlot,
    ) -> IrResult<()> {
        // Differing-duplicate check: a second entry for the same predecessor
        // block with a different value is meaningless in any CFG (the
        // InstCombine #196954 bug class). A same-block same-value duplicate
        // stays legal (multi-edges from `switch`).
        if phi_payload
            .incoming
            .borrow()
            .iter()
            .any(|(v, b)| *b == block_id && v.get() != val_id)
        {
            return Err(IrError::AmbiguousPhiIncoming {
                block: crate::asm_writer::block_slot_label(self.mutable_ref(), block_id),
            });
        }
        let edit = self.publication_authority().begin_publication(revision)?;
        edit.append_checked_phi_incoming(phi_payload, phi_id, val_id, block_id);
        edit.complete();
        Ok(())
    }

    /// Build a fresh, operandless phi at the phi head of the block with id
    /// `block_id` and return its result [`Value`]. Independent of the
    /// builder's insertion cursor: the phi always lands at `block_id`'s phi
    /// head (via [`BasicBlock::insert_instruction_at_phi_head`]) regardless
    /// of where -- or whether -- the builder is positioned, so callers can
    /// seed head-phis in a block they are not currently editing. The phi
    /// starts with zero incoming edges.
    ///
    /// Low-level counterpart of [`Self::append_phi_instruction`], which
    /// targets the *insertion* block; this one targets an arbitrary block by
    /// id and hands back the erased [`Value`] rather than a typed phi handle.
    pub(crate) fn make_phi_in_block(
        &self,
        edit: &crate::module::PendingSemanticEdit<'_>,
        block_id: ValueSlot,
        ty: TypeSlot,
    ) -> Value<'ctx, B> {
        self.make_phi_in_block_at(edit, block_id, ty, None, PhiPlacement::AfterPhis)
    }

    pub(super) fn prepend_phi_in_block(
        &self,
        edit: &crate::module::PendingSemanticEdit<'_>,
        block: ValueSlot,
        ty: TypeSlot,
        name: PreparedLocalName<'_>,
    ) -> Value<'ctx, B> {
        self.make_phi_in_block_at(edit, block, ty, Some(name), PhiPlacement::BlockStart)
    }

    fn make_phi_in_block_at(
        &self,
        edit: &crate::module::PendingSemanticEdit<'_>,
        block_id: ValueSlot,
        ty: TypeSlot,
        name: Option<PreparedLocalName<'_>>,
        placement: PhiPlacement,
    ) -> Value<'ctx, B> {
        let id = push_instruction(
            edit,
            ty,
            Some(block_id),
            InstructionKindData::Phi(PhiData::new()),
            None,
        );
        let label_ty = self
            .module
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let bb =
            BasicBlock::<Dyn, Unterminated, B>::from_parts(block_id, self.mutable_ref(), label_ty);
        match placement {
            PhiPlacement::AfterPhis => bb.insert_instruction_at_phi_head(edit, id),
            PhiPlacement::BlockStart => bb.prepend_phi(edit, id),
        }
        if let Some(name) = name {
            name.publish(edit, id);
        }
        Value::from_parts(id, self.mutable_ref(), ty)
    }

    fn admit_parameter_type<C: Capability>(&self, ty: Type<'ctx, B, C>) -> IrResult<TypeSlot> {
        let slot = ty.slot_in(self.module.id())?;
        if !valid_phi_result_type(ty) {
            return Err(PhiInsertionError::InvalidResultType {
                result_type: ty.rendered(),
            }
            .into());
        }
        Ok(slot)
    }

    /// Append a fresh basic block to `function` whose parameters are
    /// operandless head-phis, in the style of Swift SIL / MLIR block
    /// arguments. One phi is materialised at the new block's head per entry
    /// in `param_types`, in order; the returned `Vec<Value>` holds those phi
    /// results, so `params[i]` is the `Value` for `param_types[i]` and
    /// carries that type.
    ///
    /// Each parameter is a [`Value`] backed by a phi with zero incoming
    /// edges. Supply the incomings later by branching to this block with the
    /// block-argument branch builders, which carry one argument value per
    /// parameter into the matching head-phi.
    ///
    /// The block is returned still [`Unterminated`] and is *not* made the
    /// builder's insertion point, so the caller positions the builder at it
    /// (or elsewhere) and fills its body. Creation is independent of the
    /// builder's current cursor -- the builder need not be positioned.
    ///
    /// Parameter types are passed as a slice of types of one capability —
    /// either, so a pass builds with the `ReadOnly` types its view mints —
    /// and each parameter phi takes its type from the corresponding entry.
    /// A block with no parameters is [`FunctionValue::append_basic_block`];
    /// an empty slice names no capability, so `&[]` does not infer one.
    pub fn append_block_with_params<Name, C: Capability, TypeCapability: Capability>(
        &self,
        function: FunctionValue<'ctx, R, B, C>,
        param_types: &[Type<'ctx, B, TypeCapability>],
        name: Name,
    ) -> IrResult<BlockWithParams<'ctx, R, B>>
    where
        Name: Into<String>,
        S: Repositionable,
    {
        self.append_block_with_parameter_state(function, param_types, name, None)
    }

    fn append_block_with_parameter_state<Name, C: Capability, TypeCapability: Capability>(
        &self,
        function: FunctionValue<'ctx, R, B, C>,
        param_types: &[Type<'ctx, B, TypeCapability>],
        name: Name,
        typed_arity: Option<u8>,
    ) -> IrResult<BlockWithParams<'ctx, R, B>>
    where
        Name: Into<String>,
        S: Repositionable,
    {
        // Boundary: the caller's function and parameter types, admitted
        // before the block is appended; the function is re-minted at the
        // builder's reference, so one of either capability names it.
        let function = function.admitted_at(self.mutable_ref())?;
        let param_slots = param_types
            .iter()
            .map(|ty| self.admit_parameter_type(*ty))
            .collect::<IrResult<Vec<TypeSlot>>>()?;
        let name = function
            .data()
            .symbol_table
            .prepare_local_name(&name.into())?;
        let edit = self.publication_authority().begin_semantic_edit()?;
        let bb = function.insert_basic_block_unchecked(&edit, BlockPlacement::End, name);
        // Internal: the block was minted in this module just above.
        let bb_id = bb.slot_trusting_same_module();
        let mut params = Vec::with_capacity(param_slots.len());
        for ty in param_slots {
            params.push(self.make_phi_in_block(&edit, bb_id, ty));
        }
        bb.set_parameters(
            &edit,
            typed_arity.map_or_else(
                || ParameterState::for_erased_count(params.len()),
                ParameterState::Typed,
            ),
        );
        edit.complete();
        Ok((bb, params))
    }

    /// Like [`Self::append_block_with_params`], but names each parameter phi.
    ///
    /// Each entry is a `(type, name)` pair; the head-phi for that parameter is
    /// emitted with the given name, so the printed IR reads `%name = phi ...`
    /// instead of an anonymous numbered slot. An empty name falls back to the
    /// anonymous form for that parameter. This is the block-argument
    /// counterpart of naming a raw phi — it lets block-argument authoring
    /// reproduce named-phi output byte-for-byte (e.g. the hand-written and
    /// auto-SSA factorial examples print identical IR).
    ///
    /// Ordering and return shape match [`Self::append_block_with_params`]:
    /// `params[i]` is the `Value` for `params[i].0`, in order, and the block is
    /// returned still [`Unterminated`] without becoming the builder's insertion
    /// point.
    pub fn append_block_with_named_params<
        Params,
        ParamName,
        Name,
        C: Capability,
        TypeCapability: Capability,
    >(
        &self,
        function: FunctionValue<'ctx, R, B, C>,
        params: Params,
        name: Name,
    ) -> IrResult<BlockWithParams<'ctx, R, B>>
    where
        Params: IntoIterator<Item = (Type<'ctx, B, TypeCapability>, ParamName)>,
        ParamName: Into<String>,
        Name: Into<String>,
        S: Repositionable,
    {
        // Boundary: the caller's function and parameter types, admitted
        // before the block is appended; the function is re-minted at the
        // builder's reference, so one of either capability names it.
        let function = function.admitted_at(self.mutable_ref())?;
        let params = params
            .into_iter()
            .map(|(ty, param_name)| Ok((self.admit_parameter_type(ty)?, param_name.into())))
            .collect::<IrResult<Vec<(TypeSlot, String)>>>()?;
        // Finish caller-controlled iteration and conversion before planning
        // the block and its head PHIs in the shared function namespace.
        let name = name.into();
        let mut plan = function.data().symbol_table.local_name_plan();
        let name = plan.prepare(&name)?;
        let params = params
            .into_iter()
            .map(|(ty, name)| Ok((ty, plan.prepare(&name)?)))
            .collect::<IrResult<Vec<_>>>()?;
        let edit = self.publication_authority().begin_semantic_edit()?;
        let bb = function.insert_basic_block_unchecked(&edit, BlockPlacement::End, name);
        // Internal: the block was minted in this module just above.
        let bb_id = bb.slot_trusting_same_module();
        let mut out = Vec::with_capacity(params.len());
        for (ty, param_name) in params {
            out.push(self.make_phi_in_block_at(
                &edit,
                bb_id,
                ty,
                Some(param_name),
                PhiPlacement::AfterPhis,
            ));
        }
        bb.set_parameters(&edit, ParameterState::for_erased_count(out.len()));
        edit.complete();
        Ok((bb, out))
    }

    /// Typed sibling of [`Self::append_block_with_params`]: append a fresh
    /// block to `function` whose parameter shape is fixed at the type level by
    /// the schema tuple `Params`, and hand back that block stamped with
    /// `Params` plus a *typed* tuple of its parameter handles.
    ///
    /// One operandless head-phi is materialised per entry in
    /// [`Params::ir_types`](FunctionParamList::ir_types), in declaration
    /// order — the same head-phi path the erased sibling
    /// [`Self::append_block_with_params`] uses — so `Params::Values` position
    /// `i` is the branded handle for the
    /// head-phi of parameter `i` and carries that parameter's IR type. Supply
    /// the incomings later by branching to the block; the returned block is
    /// still [`Unterminated`] and is *not* made the builder's insertion point,
    /// exactly like the erased sibling.
    ///
    /// The reused `Params` schema is the one that also drives typed function
    /// signatures ([`FunctionParamList`]); a block marked `(i32, Ptr)` yields
    /// `(IntValue<'_, i32, B>, PointerValue<'_, Space<0>, B>)`. The parameter types are
    /// built before the block is appended, so a construction failure leaves no
    /// half-built block behind.
    ///
    /// Typed tuples hold up to sixteen parameters, matching
    /// [`FunctionParamList`]. Use [`Self::append_block_with_params`] for
    /// a parameter list discovered at runtime.
    pub fn append_block_typed<Params, Name, C: Capability>(
        &self,
        function: FunctionValue<'ctx, R, B, C>,
        name: Name,
    ) -> IrResult<TypedBlockWithParams<'ctx, R, Params, B>>
    where
        Params: FunctionParamList + BlockParams,
        Name: Into<String>,
        S: Repositionable,
    {
        // Boundary: the caller's function, admitted before the block is
        // appended and re-minted at the builder's reference, so one of either
        // capability names it.
        let function = function.admitted_at(self.mutable_ref())?;
        // Build the parameter IR types first, so a failure here appends no
        // block (the erased sibling admits its `&[Type]` up front for the
        // same reason).
        let name = name.into();
        if plan_signature_mint::<(), Params, B>(
            self.mutable_ref().read_only(),
            self.publication_authority(),
            SignatureTarget::PublishValue,
        )? {
            // Refuse an unavailable spelling before registering any type.
            // A schema callback can reenter this builder. Select the actual
            // binding against the live table after the callback returns.
            function.data().symbol_table.prepare_local_name(&name)?;
        }
        let mut types =
            crate::SignatureTypes::new(self.mutable_ref(), self.publication_authority())?;
        let param_types = Params::ir_types(&mut types)?;
        let (bb, phi_values) = self.append_block_with_parameter_state(
            function,
            &param_types,
            name,
            crate::block_params::typed_arity::<Params>(),
        )?;
        // One head-phi per `ir_types` entry was built in order, so the
        // per-position `values_from_phi_values` wraps cannot mistype; the
        // capability token is minted here exactly as `TypedFunctionValue`
        // does before reading a function's typed parameters.
        let validated = ValidatedFunctionParams::new(phi_values.as_slice());
        let values = Params::values_from_phi_values(&validated);
        Ok((bb.retag_params::<Params>(), values))
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Drop the insertion point. Mirrors
    /// `IRBuilder::ClearInsertionPoint`.
    pub fn unposition(self) -> IrBuilder<'m, 'ctx, B, F, Unpositioned, R>
    where
        S: Repositionable,
    {
        IrBuilder {
            module: self.module,
            _key: PhantomData,
            publication: Default::default(),
            insert_block: None,
            insert_before: None,
            folder: self.folder,
            fmf: self.fmf,
            _state: PhantomData,
        }
    }

    /// Check a result name before publishing a schema. Select the actual
    /// binding against the live table when the instruction is inserted.
    fn preflight_schema_result_name(&self, name: &str) -> IrResult<()> {
        if !name.is_empty()
            && let Some(parent) = self.positioned_block().parent_id()
        {
            let function =
                FunctionValue::<Dyn, B>::from_parts_unchecked(parent, self.mutable_ref());
            function.data().symbol_table.prepare_local_name(name)?;
        }
        Ok(())
    }

    /// Alloca and load always insert. Check their name and the separate
    /// instruction revision before registering or holding a schema. GEP
    /// may fold without claiming either resource.
    fn memory_instruction_type<T: IrField>(&self, name: &str) -> IrResult<Type<'ctx, B>> {
        self.mutable_ref().mint_layout_after::<T::Layout>(
            self.publication_authority(),
            |registrations| {
                self.preflight_schema_result_name(name)?;
                self.module
                    .check_signature_capacity(registrations, SignatureTarget::PublishValue)
            },
        )
    }

    /// IRBuilderBase::CreateGEP asks its folder before inserting. When
    /// emission is certain, even a reentrant name conversion must finish
    /// before the source type and instruction share a preflight. Otherwise
    /// source registration is a separate completed edit. A possible fold
    /// defers name conversion until the folder requests an instruction.
    fn gep_source_type<'name, T: IrField, Name: AsRef<str>>(
        &self,
        admitted: Option<Type<'ctx, B>>,
        operands: &[Value<'ctx, B>],
        name: &'name Name,
    ) -> IrResult<(Type<'ctx, B>, GepResultName<'name, Name>)> {
        if let Some(ty) = admitted {
            return Ok((ty, GepResultName::Deferred(name)));
        }
        if F::requires_gep_instruction(operands, CrateOnly(()))
            || !self.fold_operands_resolved(operands.iter().copied())
        {
            let name = name.as_ref();
            let ty = self.memory_instruction_type::<T>(name)?;
            Ok((ty, GepResultName::Converted(name)))
        } else {
            Ok((self.schema_ir_type::<T>()?, GepResultName::Deferred(name)))
        }
    }

    /// The current insertion block of an ordinary builder.
    #[inline]
    pub fn insert_block(&self) -> &BasicBlock<'ctx, R, Unterminated, B> {
        self.positioned_block()
    }

    /// Consume this positioned builder without emitting a terminator,
    /// returning its unterminated insertion block for cursor-driven mutation
    /// or later repositioning.
    #[inline]
    pub fn into_insert_block(self) -> BasicBlock<'ctx, R, Unterminated, B>
    where
        S: Repositionable,
    {
        self.take_insert_block()
    }

    /// The insertion block a terminator build closes: the one route by which
    /// a terminator build takes the block from its builder, so every
    /// terminator carries the `S: Terminating` bound it needs.
    #[inline]
    fn into_block_to_terminate(self) -> BasicBlock<'ctx, R, Unterminated, B>
    where
        S: Terminating,
    {
        self.take_insert_block()
    }

    /// The insertion block, for the two bounded doors above only.
    #[inline]
    fn take_insert_block(self) -> BasicBlock<'ctx, R, Unterminated, B> {
        match self.insert_block {
            Some(bb) => bb,
            None => unreachable!("a positioned builder always has an insertion block (invariant)"),
        }
    }

    /// This builder, lent to a function pass: the same position, in the
    /// [`InPass`] state that neither repositions nor terminates. The pass
    /// context checks the block is in its function before calling this.
    #[inline]
    pub(crate) fn lent_to_pass(self) -> IrBuilder<'m, 'ctx, B, F, InPass<S>, R>
    where
        S: InsertionPlace,
    {
        IrBuilder {
            module: self.module,
            _key: PhantomData,
            publication: Default::default(),
            insert_block: self.insert_block,
            insert_before: self.insert_before,
            folder: self.folder,
            fmf: self.fmf,
            _state: PhantomData,
        }
    }

    // ---- Fast-math flags (builder-context) ----

    /// Get the builder's current default FMF set. Mirrors
    /// `IRBuilderBase::getFastMathFlags() const` in `IRBuilder.h`.
    #[inline]
    pub fn fast_math_flags(&self) -> FastMathFlags {
        self.fmf
    }

    /// Set the builder's default FMF. Subsequent FP-math instructions
    /// (fadd / fsub / fmul / fdiv / frem / fneg / fcmp) carry these flags.
    /// Mirrors `IRBuilderBase::setFastMathFlags(FastMathFlags)`.
    #[must_use]
    pub fn with_fast_math_flags(self, fmf: FastMathFlags) -> Self {
        Self { fmf, ..self }
    }

    /// Reset the builder's default FMF to empty. Mirrors
    /// `IRBuilderBase::clearFastMathFlags()`.
    #[must_use]
    pub fn clear_fast_math_flags(self) -> Self {
        Self {
            fmf: super::fmf::FastMathFlags::empty(),
            ..self
        }
    }

    // ---- Integer arithmetic ----
    //
    // Every builder in this family hands back a *storable id*
    // (`IntValueId<W, B>`), not a borrowing handle. Ids are the currency you
    // keep; a handle is the ephemeral view you take to read from a value.
    // Chaining costs nothing -- an id satisfies `IntoIntValue` and
    // `IntoCallArg`, so it drops straight into the next builder's operand
    // slot -- while a *read* (`.ty()`, `.as_erased()`, `{}`) goes through
    // `IrBuilder::resolve` / `Module::resolve`.
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Produce `add lhs, rhs`. Mirrors `IRBuilder::CreateAdd`.
    ///
    /// Operands share width `W` -- enforced at compile time by the
    /// type system. Either side accepts any [`crate::IntoIntValue<'ctx, W, B>`]:
    /// already-typed [`IntValue`]s, [`crate::ConstantIntValue`]s, and
    /// Rust scalar literals (`5_i32`, `true`, ...) all work.
    ///
    /// Returns the storable [`IntValueId<W, B>`](crate::IntValueId) naming the
    /// result -- like every builder in this family. Pass it directly into the
    /// next builder call; take [`resolve`](Self::resolve) when you need to *read*
    /// from it:
    ///
    /// ```ignore
    /// let sum = b.int_add::<i32, _, _, _>(x, 1_i32, "sum")?;
    /// let wide = b.int_mul::<i32, _, _, _>(sum, 2_i32, "wide")?; // operand: no view
    /// let ty = b.resolve(sum)?.ty();                                        // read: view
    /// ```
    pub fn int_add<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<W, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_add_with_flags::<W, Lhs, Rhs, Name>(lhs, rhs, AddFlags::new(), name)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Produce `sub lhs, rhs`. Mirrors `IRBuilder::CreateSub`.
    pub fn int_sub<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Sub,
            lhs,
            rhs,
            name,
            SubFlags::new(),
            InstructionKindData::Sub,
        )
        .map(|v| v.id())
    }

    int_binary_outcome!(
        /// Build an unnamed scalar `add`, retaining its classified ID on emission.
        int_add_outcome, Add, AddId, AddFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `sub`, retaining its classified ID on emission.
        int_sub_outcome, Sub, SubId, SubFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `mul`, retaining its classified ID on emission.
        int_mul_outcome, Mul, MulId, MulFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `udiv`, retaining its classified ID on emission.
        int_udiv_outcome, Udiv, UdivId, UdivFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `sdiv`, retaining its classified ID on emission.
        int_sdiv_outcome, Sdiv, SdivId, SdivFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `urem`, retaining its classified ID on emission.
        int_urem_outcome, Urem, UremId, IntBinOpFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `srem`, retaining its classified ID on emission.
        int_srem_outcome, Srem, SremId, IntBinOpFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `shl`, retaining its classified ID on emission.
        int_shl_outcome, Shl, ShlId, ShlFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `lshr`, retaining its classified ID on emission.
        int_lshr_outcome, Lshr, LshrId, LshrFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `ashr`, retaining its classified ID on emission.
        int_ashr_outcome, Ashr, AshrId, AshrFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `and`, retaining its classified ID on emission.
        int_and_outcome, And, AndId, IntBinOpFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `or`, retaining its classified ID on emission.
        int_or_outcome, Or, OrId, OrFlags::new()
    );

    int_binary_outcome!(
        /// Build an unnamed scalar `xor`, retaining its classified ID on emission.
        int_xor_outcome, Xor, XorId, IntBinOpFlags::new()
    );

    /// Produce `mul lhs, rhs`. Mirrors `IRBuilder::CreateMul`.
    pub fn int_mul<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Mul,
            lhs,
            rhs,
            name,
            MulFlags::new(),
            InstructionKindData::Mul,
        )
        .map(|v| v.id())
    }

    /// Produce `udiv lhs, rhs`. Mirrors `IRBuilder::CreateUDiv`.
    pub fn int_udiv<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Udiv,
            lhs,
            rhs,
            name,
            UdivFlags::new(),
            InstructionKindData::Udiv,
        )
        .map(|v| v.id())
    }

    /// Produce `sdiv lhs, rhs`. Mirrors `IRBuilder::CreateSDiv`.
    pub fn int_sdiv<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Sdiv,
            lhs,
            rhs,
            name,
            SdivFlags::new(),
            InstructionKindData::Sdiv,
        )
        .map(|v| v.id())
    }

    /// Produce `urem lhs, rhs`. Mirrors `IRBuilder::CreateURem`.
    pub fn int_urem<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop(
            BinaryOpcode::Urem,
            lhs,
            rhs,
            name,
            InstructionKindData::Urem,
        )
        .map(|v| v.id())
    }

    /// Produce `srem lhs, rhs`. Mirrors `IRBuilder::CreateSRem`.
    pub fn int_srem<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop(
            BinaryOpcode::Srem,
            lhs,
            rhs,
            name,
            InstructionKindData::Srem,
        )
        .map(|v| v.id())
    }

    /// Produce `shl lhs, rhs`. Mirrors `IRBuilder::CreateShl`.
    pub fn int_shl<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Shl,
            lhs,
            rhs,
            name,
            ShlFlags::new(),
            InstructionKindData::Shl,
        )
        .map(|v| v.id())
    }

    /// Produce `lshr lhs, rhs`. Mirrors `IRBuilder::CreateLShr`.
    pub fn int_lshr<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Lshr,
            lhs,
            rhs,
            name,
            LshrFlags::new(),
            InstructionKindData::Lshr,
        )
        .map(|v| v.id())
    }

    /// Produce `ashr lhs, rhs`. Mirrors `IRBuilder::CreateAShr`.
    pub fn int_ashr<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Ashr,
            lhs,
            rhs,
            name,
            AshrFlags::new(),
            InstructionKindData::Ashr,
        )
        .map(|v| v.id())
    }

    /// Produce `and lhs, rhs`. Mirrors `IRBuilder::CreateAnd`.
    pub fn int_and<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop(BinaryOpcode::And, lhs, rhs, name, InstructionKindData::And)
            .map(|v| v.id())
    }

    /// Produce `or lhs, rhs`. Mirrors `IRBuilder::CreateOr`.
    pub fn int_or<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop(BinaryOpcode::Or, lhs, rhs, name, InstructionKindData::Or)
            .map(|v| v.id())
    }

    /// Produce `or disjoint lhs, rhs` with explicit [`crate::OrFlags`].
    /// The `disjoint` flag asserts the operands have no bits in common.
    /// Mirrors `IRBuilder::CreateOr` with `IsDisjoint` set.
    pub fn int_or_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: OrFlags,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Or,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Or,
        )
        .map(|v| v.id())
    }

    /// Produce `xor lhs, rhs`. Mirrors `IRBuilder::CreateXor`.
    pub fn int_xor<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop(BinaryOpcode::Xor, lhs, rhs, name, InstructionKindData::Xor)
            .map(|v| v.id())
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Positioning,
    R: ReturnMarker,
{
    /// Produce `add lhs, rhs` with explicit [`crate::AddFlags`]. Mirrors
    /// `IRBuilder::CreateAdd` plus the `nuw`/`nsw` knobs. The flag
    /// set type only exposes flags LLVM accepts on `add`, so
    /// invalid combinations are a compile error.
    pub fn int_add_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: AddFlags,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<W, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.module.require_coherent()?;
        let lhs = lhs.lift(self, CrateOnly(()))?;
        let rhs = rhs.lift(self, CrateOnly(()))?;
        self.int_binop_values(
            BinaryOpcode::Add,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Add,
        )
        .map(|value| S::output(value.id(), CrateOnly(())))
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Produce `sub lhs, rhs` with explicit [`crate::SubFlags`].
    pub fn int_sub_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: SubFlags,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Sub,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Sub,
        )
        .map(|v| v.id())
    }

    /// Produce `mul lhs, rhs` with explicit [`crate::MulFlags`].
    pub fn int_mul_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: MulFlags,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Mul,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Mul,
        )
        .map(|v| v.id())
    }

    /// Produce `shl lhs, rhs` with explicit [`crate::ShlFlags`].
    pub fn int_shl_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: ShlFlags,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Shl,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Shl,
        )
        .map(|v| v.id())
    }

    /// Produce `udiv lhs, rhs` with explicit [`crate::UdivFlags`].
    pub fn int_udiv_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: UdivFlags,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Udiv,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Udiv,
        )
        .map(|v| v.id())
    }

    /// Produce `sdiv lhs, rhs` with explicit [`crate::SdivFlags`].
    pub fn int_sdiv_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: SdivFlags,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Sdiv,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Sdiv,
        )
        .map(|v| v.id())
    }

    /// Produce `lshr lhs, rhs` with explicit [`crate::LshrFlags`].
    pub fn int_lshr_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: LshrFlags,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Lshr,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Lshr,
        )
        .map(|v| v.id())
    }

    /// Produce `ashr lhs, rhs` with explicit [`crate::AshrFlags`].
    pub fn int_ashr_with_flags<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        flags: AshrFlags,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
    {
        self.int_binop_flagged(
            BinaryOpcode::Ashr,
            lhs,
            rhs,
            name,
            flags,
            InstructionKindData::Ashr,
        )
        .map(|v| v.id())
    }

    /// Integer negation: `sub 0, V`. Mirrors `IRBuilder::CreateNeg(V, Name)`,
    /// which expands to `CreateSub(Constant::getNullValue(V->getType()), V, Name)`.
    pub fn int_neg<W, V, Name>(&self, value: V, name: Name) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: super::int_width::StaticIntWidth,
        V: IntoIntValue<'ctx, W, B>,
    {
        let v = value.into_int_value(self.mutable_ref())?;
        let zero = W::ir_type(self.mutable_ref()).const_zero();
        self.int_sub(zero, v, name)
    }

    /// Integer NSW negation. Mirrors `IRBuilder::CreateNSWNeg(V, Name)` ->
    /// `CreateNeg(V, Name, /*HasNSW=*/true)` -> `CreateSub` with `nsw`.
    pub fn int_neg_nsw<W, V, Name>(&self, value: V, name: Name) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: super::int_width::StaticIntWidth,
        V: IntoIntValue<'ctx, W, B>,
    {
        let v = value.into_int_value(self.mutable_ref())?;
        let zero = W::ir_type(self.mutable_ref()).const_zero();
        self.int_sub_with_flags(zero, v, super::instr_types::SubFlags::new().nsw(), name)
    }

    /// Bitwise complement: `xor V, -1`. Mirrors `IRBuilder::CreateNot(V, Name)`,
    /// which expands to `CreateXor(V, Constant::getAllOnesValue(V->getType()))`.
    pub fn int_not<W, V, Name>(&self, value: V, name: Name) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: super::int_width::StaticIntWidth,
        V: IntoIntValue<'ctx, W, B>,
    {
        let v = value.into_int_value(self.mutable_ref())?;
        let all_ones = W::ir_type(self.mutable_ref()).const_all_ones();
        self.int_xor(v, all_ones, name)
    }

    /// Crate-internal helper: emit a flagged binary op. The flag
    /// type's `WriteBinopFlags` impl writes its bits onto the
    /// payload; the kind constructor lifts the payload into the
    /// matching `InstructionKindData` variant.
    fn int_binop_flagged<W, Lhs, Rhs, Flags, Kind, N>(
        &self,
        opcode: BinaryOpcode,
        lhs: Lhs,
        rhs: Rhs,
        name: N,
        flags: Flags,
        kind_ctor: Kind,
    ) -> IrResult<IntValue<'ctx, W, B>>
    where
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
        Flags: WriteBinopFlags,
        Kind: FnOnce(BinaryOpData) -> InstructionKindData,
        N: AsRef<str>,
    {
        self.int_binop_flagged_outcome(opcode, lhs, rhs, name, flags, kind_ctor)
            .map(Emission::value)
    }

    fn int_binop_flagged_outcome<W, Lhs, Rhs, Flags, Kind, N>(
        &self,
        opcode: BinaryOpcode,
        lhs: Lhs,
        rhs: Rhs,
        name: N,
        flags: Flags,
        kind_ctor: Kind,
    ) -> IrResult<IntegerEmission<'ctx, W, B>>
    where
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
        Flags: WriteBinopFlags,
        Kind: FnOnce(BinaryOpData) -> InstructionKindData,
        N: AsRef<str>,
    {
        self.module.require_coherent()?;
        let lhs = lhs.into_int_value(self.mutable_ref())?;
        let rhs = rhs.into_int_value(self.mutable_ref())?;
        self.int_binop_outcome(opcode, lhs, rhs, name, flags, kind_ctor)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Positioning,
    R: ReturnMarker,
{
    // A folder may discard an input entirely, or turn a local placeholder
    // into a constant user that cannot later be rewritten to an argument.
    // Keep an instruction use until resolution. A protected position has
    // already proved this for each lifted input.
    #[inline]
    fn fold_operands_resolved<V: IsValue<'ctx, B>>(
        &self,
        inputs: impl IntoIterator<Item = V>,
    ) -> bool {
        S::CHECK_AVAILABILITY
            || !inputs.into_iter().any(|operand| {
                self.module
                    .context()
                    .is_unresolved_constant(operand.slot_trusting_same_module())
            })
    }

    fn int_binop_values<W, Flags, Kind, Name>(
        &self,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        name: Name,
        flags: Flags,
        kind_ctor: Kind,
    ) -> IrResult<IntValue<'ctx, W, B>>
    where
        W: IntWidth,
        Flags: WriteBinopFlags,
        Kind: FnOnce(BinaryOpData) -> InstructionKindData,
        Name: AsRef<str>,
    {
        self.int_binop_outcome(opcode, lhs, rhs, name, flags, kind_ctor)
            .map(Emission::value)
    }

    fn int_binop_outcome<W, Flags, Kind, Name>(
        &self,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        name: Name,
        flags: Flags,
        kind_ctor: Kind,
    ) -> IrResult<IntegerEmission<'ctx, W, B>>
    where
        W: IntWidth,
        Flags: WriteBinopFlags,
        Kind: FnOnce(BinaryOpData) -> InstructionKindData,
        Name: AsRef<str>,
    {
        if W::static_bits().is_none() && lhs.ty() != rhs.ty() {
            return Err(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::IntegerBinaryOperator,
            }
            .into());
        }
        let mut payload = BinaryOpData::new(
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        flags.apply(&mut payload);
        // Upstream picks the hook by *opcode*, not by whether a flag happens
        // to be set: `IRBuilder::CreateAdd`/`CreateSub`/`CreateMul`/`CreateShl`
        // always call `FoldNoWrapBinOp`, `CreateUDiv`/`CreateSDiv`/
        // `CreateLShr`/`CreateAShr` always call `FoldExactBinOp`, and
        // `CreateURem`/`CreateSRem`/`CreateAnd`/`CreateOr`/`CreateXor` call
        // plain `FoldBinOp` -- each passing the flag values it was handed,
        // including all-false.
        let folded = match opcode {
            _ if !self.fold_operands_resolved([lhs, rhs]) => None,
            BinaryOpcode::Add | BinaryOpcode::Sub | BinaryOpcode::Mul | BinaryOpcode::Shl => {
                let flags =
                    OverflowFlags::from_parts(payload.no_unsigned_wrap, payload.no_signed_wrap);
                self.folder
                    .fold_int_bin_op_no_wrap(self.fold_writer(), opcode, lhs, rhs, flags)?
            }
            BinaryOpcode::Udiv | BinaryOpcode::Sdiv | BinaryOpcode::Lshr | BinaryOpcode::Ashr => {
                self.folder.fold_int_bin_op_exact(
                    self.fold_writer(),
                    opcode,
                    lhs,
                    rhs,
                    ExactFlags::from_parts(payload.is_exact),
                )?
            }
            _ => self
                .folder
                .fold_int_bin_op(self.fold_writer(), opcode, lhs, rhs)?,
        };
        if let Some(folded) = folded {
            let folded = self.accept_folded_int(folded, lhs)?;
            return Ok(Emission::Reused(folded));
        }
        self.append_checked_integer(lhs.ty(), kind_ctor(payload), name.as_ref())
            .map(Emission::Inserted)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Crate-internal helper: emit a binary op given a callback that
    /// wraps the payload into an [`InstructionKindData`] variant.
    /// All integer binary opcodes route through the folder before materialising
    /// an instruction.
    fn int_binop<W, Lhs, Rhs, F2, N>(
        &self,
        opcode: BinaryOpcode,
        lhs: Lhs,
        rhs: Rhs,
        name: N,
        kind_ctor: F2,
    ) -> IrResult<IntValue<'ctx, W, B>>
    where
        W: IntWidth,
        Lhs: IntoIntValue<'ctx, W, B>,
        Rhs: IntoIntValue<'ctx, W, B>,
        F2: FnOnce(BinaryOpData) -> InstructionKindData,
        N: AsRef<str>,
    {
        self.int_binop_flagged(opcode, lhs, rhs, name, IntBinOpFlags::new(), kind_ctor)
    }

    // ---- Type-erased integer binops (scalar OR integer-vector operands) ----
    //
    // The typed `int_*` family routes both operands through
    // `IntoIntValue<W>`, whose `TryFrom<Value>` impls accept only scalar
    // `iN` types and reject integer *vectors* (`<N x iM>`). Element-wise
    // vector arithmetic (`xor <2 x i64> ...`) is legal IR the verifier
    // already accepts (`is_int_or_int_vector`), but there was no builder
    // path to emit it. These `_dyn` wrappers take erased [`Value`] operands
    // and skip the scalar-only `IntoIntValue` conversion, mirroring the
    // untyped cast builder [`bitcast_dyn`]. Admission checks that both
    // operands have the same exact integer or integer-vector type. The
    // result has that type.
    //
    // Because the result may be a *vector*, these return the erased
    // `ValueId<B>` rather than the typed `IntValueId<W, B>` the scalar family
    // mints -- the id analogue of the erased `Value` they used to return.
    // Their operands stay concrete `Value`s, so chaining one `_dyn` result
    // into the next takes a `view`.

    /// Crate-internal: emit an integer binop on erased [`Value`] operands
    /// (scalar `iN` or integer vector `<N x iM>`), the result taking the LHS
    /// operand's type. Skips the scalar-only `IntoIntValue` conversion the
    /// typed `int_*` family performs, so it accepts vector operands.
    fn int_binop_dyn<F2, N>(
        &self,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        name: N,
        kind_ctor: F2,
    ) -> IrResult<Value<'ctx, B>>
    where
        F2: FnOnce(BinaryOpData) -> InstructionKindData,
        N: AsRef<str>,
    {
        self.int_binop_dyn_with_flags(opcode, lhs, rhs, IntBinOpFlags::new(), name, kind_ctor)
    }

    /// As `int_binop_dyn`, with the flags the opcode accepts.
    ///
    /// Operand types are checked here rather than left to the verifier: a
    /// caller reaching the erased path has a runtime type in hand and no
    /// `IntoIntValue` conversion to bounce off, so without this an `and` on
    /// two floats would build silently and fail only at `verify()`.
    fn int_binop_dyn_with_flags<F2, N>(
        &self,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        flags: IntBinOpFlags,
        name: N,
        kind_ctor: F2,
    ) -> IrResult<Value<'ctx, B>>
    where
        F2: FnOnce(BinaryOpData) -> InstructionKindData,
        N: AsRef<str>,
    {
        self.module.require_coherent()?;
        if lhs.ty() != rhs.ty() {
            return Err(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::IntegerBinaryOperator,
            }
            .into());
        }
        if !lhs.ty().is_int_or_int_vector() {
            return Err(BuilderError::OperandType {
                operation: OperandCheck::IntegerBinaryOperator,
            }
            .into());
        }
        self.int_binop_same_type(opcode, lhs, rhs, flags, name, kind_ctor)
    }

    // Both operands have been admitted in this owner and their integer
    // shapes and exact type are established by the caller.
    fn int_binop_same_type<Kind, Name>(
        &self,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        flags: IntBinOpFlags,
        name: Name,
        kind_ctor: Kind,
    ) -> IrResult<Value<'ctx, B>>
    where
        Kind: FnOnce(BinaryOpData) -> InstructionKindData,
        Name: AsRef<str>,
    {
        // Same opcode-keyed hook choice the typed `int_binop_flagged` path
        // makes, and for the same upstream reason: `IRBuilder::CreateAdd` and
        // friends pick `FoldNoWrapBinOp` / `FoldExactBinOp` / `FoldBinOp` by
        // opcode and pass whatever flag values they were handed. Before this
        // was keyed, the erased path -- the `.ll` parser's entry point, and
        // every `int_*_dyn` wrapper -- called `fold_bin_op_dyn`
        // unconditionally, so `nuw`/`nsw`/`exact` never reached a folder here
        // even when they were set.
        let accepted = opcode.accepted_flags(flags);
        let folded = match opcode {
            _ if !self.fold_operands_resolved([lhs, rhs]) => None,
            BinaryOpcode::Add | BinaryOpcode::Sub | BinaryOpcode::Mul | BinaryOpcode::Shl => {
                let overflow =
                    OverflowFlags::from_parts(accepted.no_unsigned_wrap, accepted.no_signed_wrap);
                self.folder.fold_no_wrap_bin_op_dyn(
                    self.fold_writer(),
                    opcode,
                    lhs,
                    rhs,
                    overflow,
                )?
            }
            BinaryOpcode::Udiv | BinaryOpcode::Sdiv | BinaryOpcode::Lshr | BinaryOpcode::Ashr => {
                self.folder.fold_exact_bin_op_dyn(
                    self.fold_writer(),
                    opcode,
                    lhs,
                    rhs,
                    ExactFlags::from_parts(accepted.is_exact),
                )?
            }
            _ => self
                .folder
                .fold_bin_op_dyn(self.fold_writer(), opcode, lhs, rhs)?,
        };
        if let Some(folded) = folded {
            let folded = self.checked_folded_value(folded, lhs.ty().slot_trusting_same_module())?;
            return Ok(folded);
        }
        // Internal: both operands were admitted by their lifts.
        let mut payload = BinaryOpData::new(
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        accepted.apply(&mut payload);
        let inst = self.append_checked_value(
            lhs.ty().slot_trusting_same_module(),
            kind_ctor(payload),
            name.as_ref(),
        )?;
        Ok(inst.to_erased())
    }

    /// `<N x i1>` when `operand_ty` is a vector, `i1` when it is a scalar —
    /// the result type of a comparison over `operand_ty`.
    fn cmp_result_type(&self, operand_ty: Type<'ctx, B>) -> Type<'ctx, B> {
        let i1 = self.mutable_ref().bool_type().as_type();
        let id = match operand_ty.data() {
            TypeData::FixedVector { n, .. } => self
                .module
                .context()
                .fixed_vector_type(i1.slot_trusting_same_module(), *n),
            TypeData::ScalableVector { min, .. } => self
                .module
                .context()
                .scalable_vector_type(i1.slot_trusting_same_module(), *min),
            _ => return i1,
        };
        Type::new(id, self.mutable_ref())
    }

    /// `opcode lhs, rhs` on erased operands (scalar `iN` or integer vector),
    /// with the flags `opcode` accepts.
    ///
    /// The entry point for callers holding a *runtime* opcode — the `.ll`
    /// parser above all. Callers with a statically-known opcode should prefer
    /// the typed `int_*` family, which pins the operand width in the
    /// type system, or the per-opcode `int_*_dyn` wrappers when the
    /// operands are vectors.
    ///
    /// Returns the erased [`ValueId`] rather than a typed id because the
    /// result may be a vector, which no `IntWidth` marker describes.
    pub fn int_binop_erased<Lhs, Rhs, Name>(
        &self,
        opcode: BinaryOpcode,
        lhs: Lhs,
        rhs: Rhs,
        flags: IntBinOpFlags,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        let kind_ctor = int_binop_kind_ctor(opcode).ok_or(BuilderError::NotABinaryOpcode {
            family: ArithmeticFamily::Integer,
        })?;
        self.int_binop_dyn_with_flags(opcode, lhs, rhs, flags, name, kind_ctor)
            .map(|v| v.id())
    }

    /// The number of bits in `ty`'s scalar type — `ty` itself when it is a
    /// scalar, its element when it is a vector.
    ///
    /// Mirrors `Type::getScalarSizeInBits`, which is what
    /// `CastInst::castIsValid` compares for the integer casts.
    fn integer_scalar_bit_width(&self, ty: Type<'ctx, B>) -> Option<u32> {
        let scalar = match ty.data() {
            TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => {
                self.module.context().type_data(*elem)
            }
            other => other,
        };
        match scalar {
            TypeData::Integer { bits } => Some(*bits),
            _ => None,
        }
    }

    /// Any cast, on an erased operand (a scalar or a vector) producing
    /// `dst_ty`: `CastInst::Create(Opc, V, DestTy)` followed by the flag
    /// setters `LLParser::parseInstruction` calls, which [`CastOperation`]
    /// carries.
    ///
    /// The erased counterpart of the typed cast family (`trunc_dyn`,
    /// `fp_to_si`, `ptr_to_int`, …), whose operands are scalar-only handles:
    /// an `IntValue<IntDyn>` or an `IntType` describes no `<N x iM>`. This is
    /// the split [`Self::int_binop_erased`] and [`Self::int_cmp_erased`]
    /// already make; upstream needs none, because `LLParser::parseCast` hands
    /// the operand straight to `CastInst::Create`.
    ///
    /// Refused with [`IrError::InvalidCast`] when `CastInst::castIsValid`
    /// refuses the pair ([`cast_is_valid`](crate::cast_is_valid)): each
    /// subclass constructor `CastInst::Create` reaches asserts it. Unlike
    /// `IRBuilderBase::CreateCast` there is no same-type short-circuit — a
    /// valid `bitcast i32 %x to i32` is built — because `parseCast` calls
    /// `CastInst::Create`, which has none; the builder's folder still runs,
    /// and the parser's is a `NoFolder`.
    ///
    /// Returns the erased [`ValueId`] rather than a typed id because the
    /// result may be a vector, which no scalar marker describes.
    pub fn cast_erased<Src, Name>(
        &self,
        operation: CastOperation,
        src: Src,
        dst_ty: Type<'ctx, B, impl Capability>,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Src: IntoErasedValue<'ctx, B>,
    {
        let src = src.into_erased_value(self.mutable_ref())?;
        // Boundary: the caller's destination type, admitted before the folder
        // or this module reads it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let opcode = operation.opcode();
        if !crate::instructions::cast_is_valid(opcode, src.ty(), dst_ty) {
            return Err(IrError::InvalidCast {
                opcode,
                src: src.ty().kind_label(),
                dst: dst_ty.kind_label(),
            });
        }
        if let Some(folded) = self.fold_cast_dyn(opcode, src, dst_ty)? {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(folded.id());
        }
        let payload = operation.payload(src.slot_trusting_same_module());
        let inst = self.publish_instruction(dst_slot, InstructionKindData::Cast(payload), name)?;
        Ok(inst.to_erased().id())
    }

    /// `icmp pred lhs, rhs` on erased operands (scalar `iN` / `ptr`, or a
    /// vector of either), yielding `i1` or `<N x i1>` to match.
    ///
    /// The erased counterpart of [`Self::int_cmp_with_flags_dyn`], whose
    /// `_dyn` means *dynamic width* (`IntDyn`) rather than *erased value*: it
    /// routes operands through the scalar-only `IntoIntValue` and mints an
    /// `IntValueId<bool, B>`, neither of which a vector compare can use.
    pub fn int_cmp_erased<Lhs, Rhs, Name>(
        &self,
        pred: IntPredicate,
        lhs: Lhs,
        rhs: Rhs,
        flags: IcmpFlags,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        if lhs.ty() != rhs.ty() {
            return Err(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::IntegerCompare,
            }
            .into());
        }
        if !lhs.ty().is_int_or_int_vector() && !lhs.ty().is_ptr_or_ptr_vector() {
            return Err(BuilderError::OperandType {
                operation: OperandCheck::IntegerCompare,
            }
            .into());
        }
        let result_ty = self.cmp_result_type(lhs.ty());
        // Internal: both operands were admitted by their lifts.
        let mut payload = CmpInstData::new(
            pred,
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        payload.samesign = flags.samesign;
        let inst = self.publish_instruction(
            result_ty.slot_trusting_same_module(),
            InstructionKindData::Icmp(payload),
            name,
        )?;
        Ok(inst.to_erased().id())
    }

    /// `select cond, true_arm, false_arm` on erased operands, where `cond` may
    /// be a scalar `i1` *or* a `<N x i1>` selecting lane-wise.
    ///
    /// The erased counterpart of [`Self::select`], which pins the
    /// condition to a scalar through `IntoIntValue<'ctx, bool, B>` and narrows
    /// the result back to the arm's own handle type via `SelectArm`. A
    /// `<N x i1>` is not an `IntValue<bool>` and `<N x iM>` is no `IntWidth`,
    /// so a vector select can use neither half — the same split
    /// [`Self::int_binop_erased`] and [`Self::int_cmp_erased`]
    /// already make. Upstream needs no split because `LLParser::parseSelect`
    /// hands all three operands straight to `SelectInst::Create`.
    ///
    /// Validated against `SelectInst::areInvalidOperands`, arm order included:
    /// the two arms must agree in type and must not be tokens, and only then
    /// is the condition examined — a vector one demanding `i1` elements,
    /// vector arms, and a matching element count.
    ///
    /// Returns the erased [`ValueId`] rather than a typed id because the
    /// result may be a vector.
    pub fn select_erased<Cond, TrueArm, FalseArm, Name>(
        &self,
        cond: Cond,
        true_arm: TrueArm,
        false_arm: FalseArm,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Cond: IntoErasedValue<'ctx, B>,
        TrueArm: IntoErasedValue<'ctx, B>,
        FalseArm: IntoErasedValue<'ctx, B>,
    {
        self.select_erased_with_fmf(cond, true_arm, false_arm, FastMathFlags::empty(), name)
    }

    /// `select cond, true_arm, false_arm` carrying fast-math flags.
    ///
    /// A `select` is an `FPMathOperator` only when its arms are
    /// floating-point (scalar or vector), which is why `LLParser` rejects
    /// flags on any other result type rather than dropping them. Non-empty
    /// flags on a non-FP select are refused here for the same reason.
    ///
    /// Flags are lost if the select folds to a constant — as upstream, where
    /// the folded result is a `Constant` and carries none.
    pub fn select_erased_with_fmf<Cond, TrueArm, FalseArm, Name>(
        &self,
        cond: Cond,
        true_arm: TrueArm,
        false_arm: FalseArm,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Cond: IntoErasedValue<'ctx, B>,
        TrueArm: IntoErasedValue<'ctx, B>,
        FalseArm: IntoErasedValue<'ctx, B>,
    {
        let cond = cond.into_erased_value(self.mutable_ref())?;
        let true_v = true_arm.into_erased_value(self.mutable_ref())?;
        let false_v = false_arm.into_erased_value(self.mutable_ref())?;

        // "both values to select must have same type"
        if true_v.ty() != false_v.ty() {
            return Err(IrError::TypeIdentityMismatch {
                expected: true_v.ty().rendered(),
                got: false_v.ty().rendered(),
            });
        }
        // "select values cannot have token type"
        if matches!(true_v.ty().data(), TypeData::Token) {
            return Err(BuilderError::SelectOfToken.into());
        }

        match cond.ty().data().element_count() {
            // Vector select.
            Some(condition_shape) => {
                if self.integer_scalar_bit_width(cond.ty()) != Some(1) {
                    return Err(BuilderError::VectorSelectConditionNotI1.into());
                }
                // "selected values for vector select must be vectors", and
                // then the element counts must agree.
                if true_v.ty().data().element_count() != Some(condition_shape) {
                    return Err(BuilderError::VectorSelectLengthMismatch.into());
                }
            }
            None => {
                if !matches!(cond.ty().data(), TypeData::Integer { bits: 1 }) {
                    return Err(BuilderError::SelectConditionNotI1.into());
                }
            }
        }

        // `isa<FPMathOperator>(SelectInst)` is
        // `FPMathOperator::isSupportedFloatingPointType(getType())`, not
        // `isFPOrFPVectorTy` — a homogeneous floating-point aggregate arm is
        // an `FPMathOperator` too. The narrower predicate below stays where
        // upstream really asks `isFPOrFPVectorTy`: the `fadd`-family, `fcmp`
        // and `fneg` operand checks.
        if !fmf.is_empty() && !crate::operator::is_supported_floating_point_type(true_v.ty()) {
            return Err(BuilderError::SelectFastMathNotFloatingPoint.into());
        }

        let result_ty = true_v.ty().slot_trusting_same_module();
        if self.fold_operands_resolved([cond, true_v, false_v])
            && let Some(folded) =
                self.folder
                    .fold_select_dyn(self.fold_writer(), cond, true_v, false_v)?
        {
            return Ok(self.checked_folded_value(folded, result_ty)?.id());
        }
        // Internal: the condition and both arms were admitted by their lifts.
        let mut payload = SelectInstData::new(
            cond.slot_trusting_same_module(),
            true_v.slot_trusting_same_module(),
            false_v.slot_trusting_same_module(),
        );
        payload.fmf = fmf;
        let inst =
            self.publish_instruction(result_ty, InstructionKindData::Select(payload), name)?;
        Ok(inst.to_erased().id())
    }

    /// `opcode lhs, rhs` on erased floating-point operands — a scalar float or
    /// a float vector — carrying `fmf`.
    ///
    /// The erased counterpart of the `fp_*` / `fp_*_fmf` families,
    /// and the floating-point sibling of [`Self::int_binop_erased`]. Both
    /// exist for the same reason: llvmkit's typed float handles carry a
    /// *scalar* `FloatKind`, so `<N x double>` has no typed handle to route
    /// through `IntoFloatValue`. Upstream needs no such split —
    /// `LLParser::parseArithmetic` hands the operands to
    /// `BinaryOperator::Create`.
    ///
    /// The entry point for a caller holding a *runtime* opcode, the `.ll`
    /// parser above all. Callers with a statically-known opcode and scalar
    /// operands should prefer the typed family, which pins the float kind in
    /// the type system.
    ///
    /// Validated against `BinaryOperator::Create`'s assertion that both
    /// operands share a type, plus the verifier's `FloatOpNonFloatOperand`
    /// rule. Returns the erased [`ValueId`] rather than a typed id because the
    /// result may be a vector, which no `FloatKind` marker describes.
    pub fn fp_binop_erased<Lhs, Rhs, Name>(
        &self,
        opcode: BinaryOpcode,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        let kind_ctor = fp_binop_kind_ctor(opcode).ok_or(BuilderError::NotABinaryOpcode {
            family: ArithmeticFamily::FloatingPoint,
        })?;
        if lhs.ty() != rhs.ty() {
            return Err(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::FloatingPointBinaryOperator,
            }
            .into());
        }
        if !lhs.ty().is_float_or_float_vector() {
            return Err(BuilderError::OperandType {
                operation: OperandCheck::FloatingPointBinaryOperator,
            }
            .into());
        }
        if self.fold_operands_resolved([lhs, rhs])
            && let Some(folded) =
                self.folder
                    .fold_bin_op_fmf_dyn(self.fold_writer(), opcode, lhs, rhs, fmf)?
        {
            return Ok(self
                .checked_folded_value(folded, lhs.ty().slot_trusting_same_module())?
                .id());
        }
        // Internal: both operands were admitted by their lifts.
        let mut payload = BinaryOpData::new(
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        payload.fmf = fmf;
        let inst = self.publish_instruction(
            lhs.ty().slot_trusting_same_module(),
            kind_ctor(payload),
            name,
        )?;
        Ok(inst.to_erased().id())
    }

    /// `fcmp pred lhs, rhs` on erased floating-point operands, yielding `i1` or
    /// `<N x i1>` to match.
    ///
    /// The erased counterpart of [`Self::fp_cmp`] and its `_fmf` sibling,
    /// which route operands through the scalar-only `IntoFloatValue` and mint a
    /// typed `bool` id — neither of which a vector compare can use. `fcmp` is an
    /// `FPMathOperator` upstream, so it carries fast-math flags like the
    /// arithmetic operators do.
    pub fn fp_cmp_erased<Lhs, Rhs, Name>(
        &self,
        predicate: FloatPredicate,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        if lhs.ty() != rhs.ty() {
            return Err(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::FloatingPointCompare,
            }
            .into());
        }
        if !lhs.ty().is_float_or_float_vector() {
            return Err(BuilderError::OperandType {
                operation: OperandCheck::FloatingPointCompare,
            }
            .into());
        }
        let result_ty = self.cmp_result_type(lhs.ty());
        // Internal: both operands were admitted by their lifts.
        let mut payload = FcmpInstData::new(
            predicate,
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        payload.fmf = fmf;
        let inst = self.publish_instruction(
            result_ty.slot_trusting_same_module(),
            InstructionKindData::Fcmp(payload),
            name,
        )?;
        Ok(inst.to_erased().id())
    }

    /// `fneg value` on an erased floating-point operand, carrying `fmf`.
    ///
    /// The erased counterpart of [`Self::fp_neg_fmf`] also accepts vectors.
    pub fn fp_neg_erased<Src, Name>(
        &self,
        value: Src,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Src: IntoErasedValue<'ctx, B>,
    {
        let value = value.into_erased_value(self.mutable_ref())?;
        if !value.ty().is_float_or_float_vector() {
            return Err(BuilderError::FnegOperandType.into());
        }
        if self.fold_operands_resolved([value])
            && let Some(folded) =
                self.folder
                    .fold_un_op_fmf_dyn(self.fold_writer(), UnaryOpcode::Fneg, value, fmf)?
        {
            return Ok(self
                .checked_folded_value(folded, value.ty().slot_trusting_same_module())?
                .id());
        }
        let payload = FnegInstData::new(value.slot_trusting_same_module(), fmf);
        let inst = self.publish_instruction(
            value.ty().slot_trusting_same_module(),
            InstructionKindData::Fneg(payload),
            name,
        )?;
        Ok(inst.to_erased().id())
    }

    /// `add lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_add_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(BinaryOpcode::Add, lhs, rhs, name, InstructionKindData::Add)
            .map(|v| v.id())
    }

    /// `sub lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_sub_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(BinaryOpcode::Sub, lhs, rhs, name, InstructionKindData::Sub)
            .map(|v| v.id())
    }

    /// `mul lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_mul_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(BinaryOpcode::Mul, lhs, rhs, name, InstructionKindData::Mul)
            .map(|v| v.id())
    }

    /// `xor lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_xor_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(BinaryOpcode::Xor, lhs, rhs, name, InstructionKindData::Xor)
            .map(|v| v.id())
    }

    /// `and lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_and_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(BinaryOpcode::And, lhs, rhs, name, InstructionKindData::And)
            .map(|v| v.id())
    }

    /// `or lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_or_dyn<Lhs, Rhs, Name>(&self, lhs: Lhs, rhs: Rhs, name: Name) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(BinaryOpcode::Or, lhs, rhs, name, InstructionKindData::Or)
            .map(|v| v.id())
    }

    /// `shl lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_shl_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(BinaryOpcode::Shl, lhs, rhs, name, InstructionKindData::Shl)
            .map(|v| v.id())
    }

    /// `lshr lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_lshr_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(
            BinaryOpcode::Lshr,
            lhs,
            rhs,
            name,
            InstructionKindData::Lshr,
        )
        .map(|v| v.id())
    }

    /// `ashr lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_ashr_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(
            BinaryOpcode::Ashr,
            lhs,
            rhs,
            name,
            InstructionKindData::Ashr,
        )
        .map(|v| v.id())
    }

    /// `udiv lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_udiv_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(
            BinaryOpcode::Udiv,
            lhs,
            rhs,
            name,
            InstructionKindData::Udiv,
        )
        .map(|v| v.id())
    }

    /// `sdiv lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_sdiv_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(
            BinaryOpcode::Sdiv,
            lhs,
            rhs,
            name,
            InstructionKindData::Sdiv,
        )
        .map(|v| v.id())
    }

    /// `urem lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_urem_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(
            BinaryOpcode::Urem,
            lhs,
            rhs,
            name,
            InstructionKindData::Urem,
        )
        .map(|v| v.id())
    }

    /// `srem lhs, rhs` on erased operands (scalar or integer vector).
    /// Uses the shared erased integer-binop validation path.
    pub fn int_srem_dyn<Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        Lhs: IntoErasedValue<'ctx, B>,
        Rhs: IntoErasedValue<'ctx, B>,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        self.int_binop_dyn(
            BinaryOpcode::Srem,
            lhs,
            rhs,
            name,
            InstructionKindData::Srem,
        )
        .map(|v| v.id())
    }

    // ---- Floating-point arithmetic ----
    //
    // Like the integer-arithmetic family above, every builder here hands back
    // a *storable id* (`FloatValueId<K, B>`), not a borrowing handle. Feeding
    // the result into the next builder costs nothing -- an id satisfies
    // `IntoFloatValue` / `IntoCallArg` -- while a *read* (`.ty()`,
    // `.as_erased()`, `{}`) goes through `IrBuilder::resolve` / `Module::resolve`.
    // The floating-point *comparisons* below return `IntValueId<bool, B>`,
    // because `fcmp` yields `i1`.

    fp_binary_outcome!(
        /// Build an unnamed scalar `fadd`, retaining its classified ID on emission.
        fp_add_outcome, Fadd, FaddId
    );

    fp_binary_outcome!(
        /// Build an unnamed scalar `fsub`, retaining its classified ID on emission.
        fp_sub_outcome, Fsub, FsubId
    );

    fp_binary_outcome!(
        /// Build an unnamed scalar `fmul`, retaining its classified ID on emission.
        fp_mul_outcome, Fmul, FmulId
    );

    fp_binary_outcome!(
        /// Build an unnamed scalar `fdiv`, retaining its classified ID on emission.
        fp_div_outcome, Fdiv, FdivId
    );

    fp_binary_outcome!(
        /// Build an unnamed scalar `frem`, retaining its classified ID on emission.
        fp_rem_outcome, Frem, FremId
    );

    /// Produce `fadd lhs, rhs`. Mirrors `IRBuilder::CreateFAdd`.
    ///
    /// Returns the storable [`FloatValueId<K, B>`](crate::FloatValueId) naming
    /// the result -- like every builder in this family. Pass it straight into
    /// the next builder call; take [`resolve`](Self::resolve) when you need to *read*
    /// from it:
    ///
    /// ```ignore
    /// let s = b.fp_add::<f32, _, _, _>(x, y, "s")?;
    /// let p = b.fp_mul::<f32, _, _, _>(s, y, "p")?; // operand: no view
    /// let ty = b.resolve(s)?.ty();                             // read: view
    /// ```
    pub fn fp_add<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop(
            BinaryOpcode::Fadd,
            lhs,
            rhs,
            name,
            InstructionKindData::Fadd,
        )
        .map(|v| v.id())
    }

    /// Produce `fsub lhs, rhs`. Mirrors `IRBuilder::CreateFSub`.
    pub fn fp_sub<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop(
            BinaryOpcode::Fsub,
            lhs,
            rhs,
            name,
            InstructionKindData::Fsub,
        )
        .map(|v| v.id())
    }

    /// Produce `fmul lhs, rhs`. Mirrors `IRBuilder::CreateFMul`.
    pub fn fp_mul<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop(
            BinaryOpcode::Fmul,
            lhs,
            rhs,
            name,
            InstructionKindData::Fmul,
        )
        .map(|v| v.id())
    }

    /// Produce `fdiv lhs, rhs`. Mirrors `IRBuilder::CreateFDiv`.
    pub fn fp_div<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop(
            BinaryOpcode::Fdiv,
            lhs,
            rhs,
            name,
            InstructionKindData::Fdiv,
        )
        .map(|v| v.id())
    }

    /// Produce `frem lhs, rhs`. Mirrors `IRBuilder::CreateFRem`.
    pub fn fp_rem<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop(
            BinaryOpcode::Frem,
            lhs,
            rhs,
            name,
            InstructionKindData::Frem,
        )
        .map(|v| v.id())
    }

    /// Crate-internal helper for float binops. Same shape as
    /// `int_binop` but parameterised by `K: FloatKind`.
    fn fp_binop<K, Lhs, Rhs, F2, N>(
        &self,
        opcode: BinaryOpcode,
        lhs: Lhs,
        rhs: Rhs,
        name: N,
        kind_ctor: F2,
    ) -> IrResult<FloatValue<'ctx, K, B>>
    where
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
        F2: FnOnce(BinaryOpData) -> InstructionKindData,
        N: AsRef<str>,
    {
        self.fp_binop_with_fmf(opcode, lhs, rhs, self.fmf, name, kind_ctor)
            .map(Emission::value)
    }

    /// Crate-internal helper for float binops with an explicit
    /// [`crate::fmf::FastMathFlags`] parameter rather than the builder-context
    /// FMF. Used by the `fp_*_fmf` family.
    fn fp_binop_with_fmf<K, Lhs, Rhs, F2, N>(
        &self,
        opcode: BinaryOpcode,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: N,
        kind_ctor: F2,
    ) -> IrResult<FloatingEmission<'ctx, K, B>>
    where
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
        F2: FnOnce(BinaryOpData) -> InstructionKindData,
        N: AsRef<str>,
    {
        let lhs = lhs.into_float_value(self.mutable_ref())?;
        let rhs = rhs.into_float_value(self.mutable_ref())?;
        if K::ieee_kind().is_none() && lhs.ty() != rhs.ty() {
            return Err(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::FloatingPointBinaryOperator,
            }
            .into());
        }
        if self.fold_operands_resolved([lhs, rhs])
            && let Some(folded) =
                self.folder
                    .fold_fp_bin_op(self.fold_writer(), opcode, lhs, rhs, fmf)?
        {
            return self.accept_folded_fp(folded, lhs).map(Emission::Reused);
        }
        let mut payload = BinaryOpData::new(
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        payload.fmf = fmf;
        self.append_fp_like(lhs, kind_ctor(payload), name)
            .map(Emission::Inserted)
    }

    /// `fadd` with an explicit [`crate::fmf::FastMathFlags`] parameter.
    /// Bypasses the builder-context FMF; caller supplies the exact flags.
    pub fn fp_add_fmf<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop_with_fmf(
            BinaryOpcode::Fadd,
            lhs,
            rhs,
            fmf,
            name,
            InstructionKindData::Fadd,
        )
        .map(|emission| emission.value().id())
    }

    /// `fsub` with an explicit [`crate::fmf::FastMathFlags`] parameter.
    pub fn fp_sub_fmf<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop_with_fmf(
            BinaryOpcode::Fsub,
            lhs,
            rhs,
            fmf,
            name,
            InstructionKindData::Fsub,
        )
        .map(|emission| emission.value().id())
    }

    /// `fmul` with an explicit [`crate::fmf::FastMathFlags`] parameter.
    pub fn fp_mul_fmf<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop_with_fmf(
            BinaryOpcode::Fmul,
            lhs,
            rhs,
            fmf,
            name,
            InstructionKindData::Fmul,
        )
        .map(|emission| emission.value().id())
    }

    /// `fdiv` with an explicit [`crate::fmf::FastMathFlags`] parameter.
    pub fn fp_div_fmf<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop_with_fmf(
            BinaryOpcode::Fdiv,
            lhs,
            rhs,
            fmf,
            name,
            InstructionKindData::Fdiv,
        )
        .map(|emission| emission.value().id())
    }

    /// `frem` with an explicit [`crate::fmf::FastMathFlags`] parameter.
    pub fn fp_rem_fmf<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_binop_with_fmf(
            BinaryOpcode::Frem,
            lhs,
            rhs,
            fmf,
            name,
            InstructionKindData::Frem,
        )
        .map(|emission| emission.value().id())
    }

    /// `fcmp` with an explicit [`crate::fmf::FastMathFlags`] parameter.
    /// Bypasses the builder-context FMF. Result is `i1`.
    pub fn fp_cmp_fmf<K, Lhs, Rhs, Name>(
        &self,
        pred: FloatPredicate,
        lhs: Lhs,
        rhs: Rhs,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        let lhs = lhs.into_float_value(self.mutable_ref())?;
        let rhs = rhs.into_float_value(self.mutable_ref())?;
        if K::ieee_kind().is_none() && lhs.ty() != rhs.ty() {
            return Err(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::FloatingPointCompare,
            }
            .into());
        }
        let i1 = self.mutable_ref().bool_type();
        if self.fold_operands_resolved([lhs, rhs])
            && let Some(folded) = self
                .folder
                .fold_fp_cmp(self.fold_writer(), pred, lhs, rhs)?
        {
            return self.accept_folded_compare(folded).map(|folded| folded.id());
        }
        let mut payload = FcmpInstData::new(
            pred,
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        payload.fmf = fmf;
        Ok(self
            .append_int_at(i1, InstructionKindData::Fcmp(payload), name)?
            .id())
    }

    /// Produce `fcmp <pred> lhs, rhs`. Mirrors
    /// `IRBuilder::CreateFCmp`. Result is `i1`.
    pub fn fp_cmp<K, Lhs, Rhs, Name>(
        &self,
        pred: FloatPredicate,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp_fmf(pred, lhs, rhs, self.fmf, name)
    }

    // ---- Per-predicate fcmp wrappers ----
    //
    // Each method mirrors the matching `IRBuilder::CreateFCmpO<Pred>` /
    // `CreateFCmpU<Pred>` in `IRBuilder.h`. All delegate to `fp_cmp` with the
    // appropriate `FloatPredicate`.

    /// Mirrors `IRBuilder::CreateFCmpOEQ`.
    pub fn fcmp_oeq<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Oeq, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpOGT`.
    pub fn fcmp_ogt<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Ogt, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpOGE`.
    pub fn fcmp_oge<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Oge, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpOLT`.
    pub fn fcmp_olt<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Olt, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpOLE`.
    pub fn fcmp_ole<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Ole, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpONE`.
    pub fn fcmp_one<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::One, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpORD`.
    pub fn fcmp_ord<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Ord, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpUNO`.
    pub fn fcmp_uno<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Uno, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpUEQ`.
    pub fn fcmp_ueq<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Ueq, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpUGT`.
    pub fn fcmp_ugt<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Ugt, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpUGE`.
    pub fn fcmp_uge<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Uge, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpULT`.
    pub fn fcmp_ult<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Ult, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpULE`.
    pub fn fcmp_ule<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Ule, lhs, rhs, name)
    }

    /// Mirrors `IRBuilder::CreateFCmpUNE`.
    pub fn fcmp_une<K, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::FloatKind,
        Lhs: IntoFloatValue<'ctx, K, B>,
        Rhs: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_cmp::<K, Lhs, Rhs, _>(super::cmp_predicate::FloatPredicate::Une, lhs, rhs, name)
    }

    // ---- Unary ops: fneg / freeze / va_arg ----

    /// Produce `fneg <value>`. Mirrors `IRBuilder::CreateFNeg` in
    /// `IRBuilder.h`. The result handle has the same float kind as the
    /// operand (Doctrine D4).
    pub fn fp_neg<K, V, Name>(&self, value: V, name: Name) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        V: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_neg_fmf::<K, V, _>(value, self.fmf, name)
    }

    /// Negate with the builder's fast-math flags and normal folder.
    /// Only insertion produces an [`FnegId`].
    pub fn fp_neg_outcome<K, V>(
        &self,
        value: V,
    ) -> IrResult<Emission<FnegId<K, B>, FloatValueId<K, B>>>
    where
        K: FloatKind,
        V: IntoFloatValue<'ctx, K, B>,
    {
        Ok(match self.fp_neg_with_fmf(value, self.fmf, "")? {
            Emission::Inserted(value) => Emission::Inserted(FnegId::from_raw(
                self.module.id(),
                value.slot_trusting_same_module(),
            )),
            Emission::Reused(value) => Emission::Reused(value.id()),
        })
    }

    /// Produce `fneg <fmf> <value>`. Mirrors `IRBuilder::CreateFNegFMF`.
    /// The flags are written verbatim onto the instruction (see
    /// `FPMathOperator::setFastMathFlags`).
    pub fn fp_neg_fmf<K, V, Name>(
        &self,
        value: V,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        V: IntoFloatValue<'ctx, K, B>,
    {
        self.fp_neg_with_fmf(value, fmf, name)
            .map(|emission| emission.value().id())
    }

    fn fp_neg_with_fmf<K, V, Name>(
        &self,
        value: V,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatingEmission<'ctx, K, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        V: IntoFloatValue<'ctx, K, B>,
    {
        let v = value.into_float_value(self.mutable_ref())?;
        if self.fold_operands_resolved([v])
            && let Some(folded) =
                self.folder
                    .fold_fp_un_op(self.fold_writer(), UnaryOpcode::Fneg, v, fmf)?
        {
            return self.accept_folded_fp(folded, v).map(Emission::Reused);
        }
        let payload = FnegInstData::new(v.slot_trusting_same_module(), fmf);
        self.append_fp_like(v, InstructionKindData::Fneg(payload), name)
            .map(Emission::Inserted)
    }

    /// Produce `freeze <value>`. Mirrors `IRBuilder::CreateFreeze`.
    /// Accepts any [`IntoErasedValue`] operand — every value handle plus the
    /// storable ids; the result type matches the operand type. Named by the
    /// storable [`FreezeInstId<B>`](crate::FreezeInstId).
    pub fn freeze<V, Name>(&self, value: V, name: Name) -> IrResult<FreezeInstId<B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
    {
        let v = value.into_erased_value(self.mutable_ref())?;
        // Internal: the operand was admitted by its lift.
        let payload = FreezeInstData::new(v.slot_trusting_same_module());
        let inst = self.publish_instruction(
            v.ty().slot_trusting_same_module(),
            InstructionKindData::Freeze(payload),
            name,
        )?;
        Ok(FreezeInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Produce `va_arg <list>, <ty>`. Mirrors `IRBuilder::CreateVAArg`.
    /// The destination type can be any first-class type; the source
    /// must be a `va_list` pointer. Named by the storable
    /// [`VaArgInstId<B>`](crate::VaArgInstId).
    pub fn va_arg<P, Name>(
        &self,
        list_ptr: P,
        result_ty: Type<'ctx, B, impl Capability>,
        name: Name,
    ) -> IrResult<VaArgInstId<B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        let list_ptr = list_ptr.into_pointer_value(self.mutable_ref())?;
        // Boundary: the caller's result type, admitted before the append.
        let result_slot = result_ty.slot_in(self.module.id())?;
        let payload = VaArgInstData::new(list_ptr.slot_trusting_same_module());
        let inst =
            self.publish_instruction(result_slot, InstructionKindData::VaArg(payload), name)?;
        Ok(VaArgInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    // ---- Aggregate ops: extractvalue / insertvalue ----

    /// Produce `extractvalue <agg-ty> <agg>, idx0, idx1, ...`.
    /// Mirrors `IRBuilder::CreateExtractValue`.
    ///
    /// The index list is a fixed-size array whose length is checked at
    /// compile time (Doctrine D3): `ExtractValueInst::init`
    /// (`lib/IR/Instructions.cpp`) asserts a non-empty index list, and
    /// `N > 0` pulls that assertion forward to monomorphisation instead of
    /// a runtime error. Use [`Self::extract_value_dyn`] for a
    /// slice/`Vec`-driven index list that keeps the runtime check.
    pub fn extract_value<V, const N: usize, Name>(
        &self,
        aggregate: V,
        indices: [u32; N],
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
    {
        const {
            assert!(N > 0, "extractvalue requires at least one index");
        }
        self.extract_value_dyn(aggregate, &indices, name)
    }

    /// Produce `extractvalue <agg-ty> <agg>, idx0, idx1, ...` from a
    /// dynamically-sized index slice. Mirrors `IRBuilder::CreateExtractValue`.
    ///
    /// Ports the empty-index-list rejection in
    /// `ExtractValueInst::init` (`lib/IR/Instructions.cpp`); see
    /// `test/Assembler/extractvalue-no-idx.ll` for the upstream assembler
    /// diagnostic this pulls forward. Prefer
    /// [`Self::extract_value`] when the index count is known at
    /// compile time, which upgrades this runtime check to a compile error.
    pub fn extract_value_dyn<V, Name>(
        &self,
        aggregate: V,
        indices: &[u32],
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
    {
        let agg = aggregate.into_erased_value(self.mutable_ref())?;
        if indices.is_empty() {
            return Err(BuilderError::EmptyAggregateIndices {
                instruction: AggregateInstruction::ExtractValue,
            }
            .into());
        }
        // Internal: the aggregate was admitted by its lift.
        let leaf_ty =
            walk_aggregate_for_builder(self.module, agg.ty().slot_trusting_same_module(), indices)?;
        self.extract_admitted_value(agg, leaf_ty, indices, name)
            .map(|value| value.id())
    }

    fn extract_admitted_value(
        &self,
        agg: Value<'ctx, B>,
        leaf_ty: TypeSlot,
        indices: &[u32],
        name: impl AsRef<str>,
    ) -> IrResult<Value<'ctx, B>> {
        if self.fold_operands_resolved([agg])
            && let Some(folded) = self.folder.fold_extract_value_dyn(agg, indices)?
        {
            return self.checked_folded_value(folded, leaf_ty);
        }
        let payload = ExtractValueInstData::new(agg.slot_trusting_same_module(), indices.to_vec());
        let inst =
            self.publish_instruction(leaf_ty, InstructionKindData::ExtractValue(payload), name)?;
        Ok(inst.to_erased())
    }

    /// Produce `insertvalue <agg-ty> <agg>, <elt-ty> <elt>, idx0, ...`.
    /// Mirrors `IRBuilder::CreateInsertValue`.
    ///
    /// The index list is a fixed-size array whose length is checked at
    /// compile time (Doctrine D3): `InsertValueInst::init`
    /// (`lib/IR/Instructions.cpp`) asserts a non-empty index list, and
    /// `N > 0` pulls that assertion forward to monomorphisation instead of
    /// a runtime error. Use [`Self::insert_value_dyn`] for a
    /// slice/`Vec`-driven index list that keeps the runtime check.
    pub fn insert_value<A, V, const N: usize, Name>(
        &self,
        aggregate: A,
        value: V,
        indices: [u32; N],
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        A: IntoErasedValue<'ctx, B>,
        V: IntoErasedValue<'ctx, B>,
    {
        const {
            assert!(N > 0, "insertvalue requires at least one index");
        }
        self.insert_value_dyn(aggregate, value, &indices, name)
    }

    /// Produce `insertvalue <agg-ty> <agg>, <elt-ty> <elt>, idx0, ...` from
    /// a dynamically-sized index slice. Mirrors
    /// `IRBuilder::CreateInsertValue`.
    ///
    /// Ports the empty-index-list rejection in `InsertValueInst::init`
    /// (`lib/IR/Instructions.cpp`); see
    /// `test/Assembler/extractvalue-no-idx.ll` for the upstream assembler
    /// diagnostic this pulls forward (the parser shares one "expected
    /// index" path for both opcodes). Prefer [`Self::insert_value`]
    /// when the index count is known at compile time, which upgrades this
    /// runtime check to a compile error.
    pub fn insert_value_dyn<A, V, Name>(
        &self,
        aggregate: A,
        value: V,
        indices: &[u32],
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        A: IntoErasedValue<'ctx, B>,
        V: IntoErasedValue<'ctx, B>,
    {
        let agg = aggregate.into_erased_value(self.mutable_ref())?;
        let val = value.into_erased_value(self.mutable_ref())?;
        if indices.is_empty() {
            return Err(BuilderError::EmptyAggregateIndices {
                instruction: AggregateInstruction::InsertValue,
            }
            .into());
        }
        // Internal: the aggregate and the value were admitted by their lifts.
        self.insert_admitted_value(agg, val, indices, name)
            .map(|value| value.id())
    }

    fn insert_admitted_value(
        &self,
        agg: Value<'ctx, B>,
        val: Value<'ctx, B>,
        indices: &[u32],
        name: impl AsRef<str>,
    ) -> IrResult<Value<'ctx, B>> {
        let agg_ty = agg.ty().slot_trusting_same_module();
        let leaf_ty = walk_aggregate_for_builder(self.module, agg_ty, indices)?;
        if val.ty().slot_trusting_same_module() != leaf_ty {
            return Err(IrError::TypeIdentityMismatch {
                expected: Type::<B, ReadOnly>::new(leaf_ty, self.module).rendered(),
                got: val.ty().rendered(),
            });
        }
        if self.fold_operands_resolved([agg, val])
            && let Some(folded) =
                self.folder
                    .fold_insert_value_dyn(self.fold_writer(), agg, val, indices)?
        {
            return self.checked_folded_value(folded, agg_ty);
        }
        let payload = InsertValueInstData::new(
            agg.slot_trusting_same_module(),
            val.slot_trusting_same_module(),
            indices.to_vec(),
        );
        let inst =
            self.publish_instruction(agg_ty, InstructionKindData::InsertValue(payload), name)?;
        Ok(inst.to_erased())
    }

    /// Extract a named-struct schema field and return the field's typed wrapper.
    /// An open conversion can supply a value unrelated to this module
    /// or layout. Establish both facts before using its type slot.
    fn admit_field_operand<L: FieldLayout>(
        &self,
        value: Value<'ctx, B>,
    ) -> IrResult<Value<'ctx, B>> {
        let value = value.admitted_at(self.mutable_ref())?;
        if !L::matches_type(value.ty(), CrateOnly(())) {
            return Err(IrError::TypeIdentityMismatch {
                expected: L::rendered(self.mutable_ref(), CrateOnly(())),
                got: value.ty().rendered(),
            });
        }
        Ok(value)
    }

    /// Check the supplied aggregate and requested field against the schema.
    pub fn extract_field<Schema, Field, Aggregate, Name>(
        &self,
        aggregate: Aggregate,
        index: u32,
        name: Name,
    ) -> IrResult<Field::Value<'ctx, B, Mutable>>
    where
        Schema: StructSchema,
        Field: IrField,
        Aggregate: IntoIrField<'ctx, Schema, B>,
        Name: AsRef<str>,
    {
        let module = self.mutable_ref();
        let aggregate = self.admit_field_operand::<Schema>(aggregate.into_ir_field(module)?)?;
        // Internal: the aggregate was admitted by its lift.
        let leaf_ty = walk_aggregate_for_builder(
            self.module,
            aggregate.ty().slot_trusting_same_module(),
            &[index],
        )?;
        let leaf = Type::<B, ReadOnly>::new(leaf_ty, self.module);
        if !<Field::Layout as FieldLayout>::matches_type(leaf, CrateOnly(())) {
            // The layout match is finer than the kind for every layout that
            // has structure — an integer layout compares the width, a struct
            // schema compares the name — so a rejection whose kind agrees is
            // reachable, and `expected_kind_label` alone rendered "expected
            // integer, got integer". The layout's own type is what the check
            // actually compares against.
            return Err(IrError::TypeIdentityMismatch {
                expected: <Field::Layout as FieldLayout>::rendered(leaf.module, CrateOnly(())),
                got: leaf.rendered(),
            });
        }
        let raw = self.extract_admitted_value(aggregate, leaf_ty, &[index], name)?;
        // Only a successful extraction can issue a witness that depends
        // on the field's name. A rejected fold or insertion leaves it free.
        <Field::Layout as FieldLayout>::hold_type(leaf, CrateOnly(()));
        // The read has the leaf's type — `extract_value` refuses a fold of
        // any other — and the leaf is the layout's type.
        Ok(Field::wrap(<Field::Layout as FieldLayout>::value_of(
            raw,
            CrateOnly(()),
        )))
    }

    /// Emit or fold an `extractvalue` for the statically selected field.
    /// The schema and index establish the field layout. The unique brand
    /// establishes the owner, and the trusted folder preserves the layout.
    /// A retained aggregate can have been erased. Only emission needs a
    /// fresh binding and revision. See IRBuilderBase::CreateExtractValue.
    pub fn read_field<Schema, const I: u32, Name>(
        &self,
        aggregate: SchemaValue<'ctx, Schema, B, impl Capability>,
        name: Name,
    ) -> Result<<FieldOf<Schema, I> as IrField>::Value<'ctx, B, Mutable>, crate::FieldEmissionError>
    where
        Schema: StructSchema,
        Schema::Fields: StructFieldAt<I>,
        B: crate::UniqueBrand,
        F: TrustedFolder<'ctx, B>,
        Name: AsRef<str>,
    {
        self.module
            .require_publishable()
            .map_err(crate::NamedPublicationError::from)?;
        // The `UniqueBrand` argument above: `aggregate` is a value of this
        // builder's module, so it is re-minted here with no module check.
        let aggregate = aggregate
            .as_erased()
            .reminted_trusting_same_module(self.mutable_ref());
        if self
            .mutable_ref()
            .retired(aggregate.slot_trusting_same_module())
        {
            return Err(crate::FieldEmissionError::ErasedOperand);
        }
        let read = match self.folder.fold_field(aggregate, I, CrateOnly(())) {
            Some(folded) => folded,
            None => {
                // Internal: `aggregate` is this module's (the argument above).
                let leaf_ty = walk_aggregate_for_builder(
                    self.module,
                    aggregate.ty().slot_trusting_same_module(),
                    &[I],
                )
                .unwrap_or_else(|_| {
                    unreachable!("a SchemaValue<S> has S's body, which has field I")
                });
                let payload =
                    ExtractValueInstData::new(aggregate.slot_trusting_same_module(), vec![I]);
                self.append_admitted_value(
                    leaf_ty,
                    InstructionKindData::ExtractValue(payload),
                    name.as_ref(),
                )?
                .to_erased()
            }
        };
        // The read has field `I`'s type — the element of `Schema`'s body, or a
        // trusted fold of it — and that is `FieldOf<Schema, I>`'s layout type.
        Ok(<FieldOf<Schema, I> as IrField>::wrap(
            <<FieldOf<Schema, I> as IrField>::Layout as FieldLayout>::value_of(read, CrateOnly(())),
        ))
    }

    /// `poison` of schema `S`'s struct type — the aggregate a derived build
    /// starts from — with no `Result`. The type needs no admission: the
    /// registry keeps one live module per [`UniqueBrand`](crate::UniqueBrand)
    /// brand, and both this builder and `of` borrow a live module of brand
    /// `B`. Any brand goes through [`try_struct_poison`](Self::try_struct_poison).
    pub fn struct_poison<Schema>(
        &self,
        of: StructOf<'ctx, Schema, B, impl Capability>,
    ) -> SchemaValue<'ctx, Schema, B, Mutable>
    where
        Schema: StructSchema,
        B: crate::UniqueBrand,
    {
        // The `UniqueBrand` argument above: `of` is a type of this builder's
        // module, so it is re-minted here with no module check.
        let ty =
            Type::<B, Mutable>::new(of.as_type().slot_trusting_same_module(), self.mutable_ref());
        Self::schema_poison(ty)
    }

    /// `poison` of schema `S`'s struct type, `of` admitted at this builder's
    /// module first.
    ///
    /// # Errors
    ///
    /// [`IrError::ForeignType`] when another module minted `of`.
    pub fn try_struct_poison<Schema>(
        &self,
        of: StructOf<'ctx, Schema, B, impl Capability>,
    ) -> IrResult<SchemaValue<'ctx, Schema, B, Mutable>>
    where
        Schema: StructSchema,
    {
        // Boundary: the caller's struct type, admitted against this module.
        let slot = of.as_type().slot_in(self.module.id())?;
        Ok(Self::schema_poison(Type::<B, Mutable>::new(
            slot,
            self.mutable_ref(),
        )))
    }

    /// `poison` of `ty`, which is `%S` with `S`'s body — the one proof
    /// `struct_poison` and `try_struct_poison` share.
    fn schema_poison<Schema: StructSchema>(
        ty: Type<'ctx, B, Mutable>,
    ) -> SchemaValue<'ctx, Schema, B, Mutable> {
        SchemaValue::new_unchecked(StructValue::from_value_unchecked(ty.poison().as_erased()))
    }

    /// Emit or fold an `insertvalue` at a statically selected field.
    /// The unique brand fixes the owner and the lowered field fixes its
    /// layout. Like [`read_field`](Self::read_field), this can refuse a
    /// retired operand, an interrupted owner or a failed publication.
    /// See IRBuilderBase::CreateInsertValue.
    pub fn write_field<Schema, const I: u32, Arg, Name>(
        &self,
        aggregate: SchemaValue<'ctx, Schema, B, impl Capability>,
        value: Arg,
        name: Name,
    ) -> Result<SchemaValue<'ctx, Schema, B, Mutable>, crate::FieldEmissionError>
    where
        Schema: StructSchema,
        Schema::Fields: StructFieldAt<I>,
        B: crate::UniqueBrand,
        F: TrustedFolder<'ctx, B>,
        Arg: FieldArg<'ctx, <FieldOf<Schema, I> as IrField>::Layout, B>,
        Name: AsRef<str>,
    {
        let module = self.mutable_ref();
        self.module
            .require_publishable()
            .map_err(crate::NamedPublicationError::from)?;
        // The `UniqueBrand` argument above: `aggregate` is a value of this
        // builder's module, so it is re-minted here with no module check.
        let aggregate = aggregate.as_erased().reminted_trusting_same_module(module);
        let value = value.lower(module).value();
        // FieldArg is open. Its conversion can catch an interrupted edit
        // through this same builder before the trusted fold runs.
        self.module
            .require_publishable()
            .map_err(crate::NamedPublicationError::from)?;
        if module.retired(aggregate.slot_trusting_same_module())
            || module.retired(value.slot_trusting_same_module())
        {
            return Err(crate::FieldEmissionError::ErasedOperand);
        }
        let written = match self.folder.fold_field_insert(
            self.fold_writer(),
            aggregate,
            value,
            I,
            CrateOnly(()),
        ) {
            Some(folded) => folded,
            None => {
                // Internal: `aggregate` and `value` are this module's (the
                // argument above).
                let payload = InsertValueInstData::new(
                    aggregate.slot_trusting_same_module(),
                    value.slot_trusting_same_module(),
                    vec![I],
                );
                self.append_admitted_value(
                    aggregate.ty().slot_trusting_same_module(),
                    InstructionKindData::InsertValue(payload),
                    name.as_ref(),
                )?
                .to_erased()
            }
        };
        // The write has `aggregate`'s type — the instruction's result type,
        // or a trusted fold that rebuilds it — and that is `Schema`'s.
        Ok(SchemaValue::new_unchecked(
            StructValue::from_value_unchecked(written),
        ))
    }

    /// Insert a typed field value into a named-struct schema aggregate.
    pub fn insert_field<Schema, Field, Aggregate, FieldValue, Name>(
        &self,
        aggregate: Aggregate,
        value: FieldValue,
        index: u32,
        name: Name,
    ) -> IrResult<Schema::Value<'ctx, B, Mutable>>
    where
        Schema: StructSchema,
        Field: IrField,
        Aggregate: IntoIrField<'ctx, Schema, B>,
        FieldValue: IntoIrField<'ctx, Field, B>,
        Name: AsRef<str>,
    {
        let module = self.mutable_ref();
        let aggregate = aggregate.into_ir_field(module)?;
        let value = value.into_ir_field(module)?;
        // Both external conversions have finished. Neither can change
        // the other operand after admission.
        let aggregate = self.admit_field_operand::<Schema>(aggregate)?;
        let value = self.admit_field_operand::<Field::Layout>(value)?;
        let raw = self.insert_admitted_value(aggregate, value, &[index], name)?;
        // Both publication and a checked fold retain the aggregate type.
        <Schema as FieldLayout>::hold_type(raw.ty(), CrateOnly(()));
        Ok(<Schema as FieldLayout>::value_of(raw, CrateOnly(())))
    }

    // ---- Vector ops: extractelement / insertelement / shufflevector ----

    /// Produce `extractelement <vec-ty> <vec>, <idx-ty> <idx>`.
    /// Mirrors `IRBuilder::CreateExtractElement`.
    pub fn extract_element<V, W, I, Name>(
        &self,
        vector: V,
        index: I,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
        W: IntWidth,
        I: IntoIntValue<'ctx, W, B>,
    {
        let vec = vector.into_erased_value(self.mutable_ref())?;
        let idx_v = index.into_int_value(self.mutable_ref())?;
        let idx = IsValue::as_erased(idx_v);
        // Internal: the vector and the index were admitted by their lifts.
        let elem_ty = match vec.ty().data().as_vector() {
            Some((e, _, _)) => e,
            None => {
                return Err(IrError::TypeMismatch {
                    expected: TypeKindLabel::FixedVector,
                    got: vec.ty().kind_label(),
                });
            }
        };
        if self.fold_operands_resolved([vec, idx])
            && let Some(folded) =
                self.folder
                    .fold_extract_element_dyn(self.fold_writer(), vec, idx)?
        {
            return self.checked_folded_value(folded, elem_ty).map(|v| v.id());
        }
        let payload = ExtractElementInstData::new(
            vec.slot_trusting_same_module(),
            idx.slot_trusting_same_module(),
        );
        let inst =
            self.publish_instruction(elem_ty, InstructionKindData::ExtractElement(payload), name)?;
        Ok(inst.to_erased().id())
    }

    /// Produce `insertelement <vec-ty> <vec>, <elt-ty> <elt>, <idx-ty> <idx>`.
    /// Mirrors `IRBuilder::CreateInsertElement`.
    pub fn insert_element<V, E, W, I, Name>(
        &self,
        vector: V,
        elt: E,
        index: I,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
        E: IntoErasedValue<'ctx, B>,
        W: IntWidth,
        I: IntoIntValue<'ctx, W, B>,
    {
        let vec = vector.into_erased_value(self.mutable_ref())?;
        let val = elt.into_erased_value(self.mutable_ref())?;
        let idx_v = index.into_int_value(self.mutable_ref())?;
        let idx = IsValue::as_erased(idx_v);
        // Internal: the vector, element and index were admitted by their lifts.
        let vec_ty = vec.ty().slot_trusting_same_module();
        if self.fold_operands_resolved([vec, val, idx])
            && let Some(folded) =
                self.folder
                    .fold_insert_element_dyn(self.fold_writer(), vec, val, idx)?
        {
            return self.checked_folded_value(folded, vec_ty).map(|v| v.id());
        }
        let payload = InsertElementInstData::new(
            vec.slot_trusting_same_module(),
            val.slot_trusting_same_module(),
            idx.slot_trusting_same_module(),
        );
        let inst =
            self.publish_instruction(vec_ty, InstructionKindData::InsertElement(payload), name)?;
        Ok(inst.to_erased().id())
    }

    /// Produce `shufflevector <ty> <v1>, <ty> <v2>, <mask>`. Mirrors
    /// `IRBuilder::CreateShuffleVector`. Each mask element is a
    /// [`ShuffleMaskElem`]: `Lane(n)` selects lane `n` of the two operands
    /// taken as one concatenated vector, and `Poison` is upstream's `-1`.
    ///
    /// The validity rule is `ShuffleVectorInst::isValidOperands`'s
    /// `ArrayRef<int>` overload — including its scalable branch, under which a
    /// scalable operand admits an all-`Lane(0)` or all-`Poison` mask and
    /// nothing else.
    pub fn shuffle_vector<L, Rhs2, Name>(
        &self,
        lhs: L,
        rhs: Rhs2,
        mask: &[ShuffleMaskElem],
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        L: IntoErasedValue<'ctx, B>,
        Rhs2: IntoErasedValue<'ctx, B>,
    {
        let l = lhs.into_erased_value(self.mutable_ref())?;
        let r = rhs.into_erased_value(self.mutable_ref())?;
        // `VectorType::get(cast<VectorType>(V1->getType())->getElementType(),
        //  Mask.size(), isa<ScalableVectorType>(V1->getType()))` — the
        // `ShuffleVectorInst(Value *, Value *, ArrayRef<int>, ...)`
        // constructor's own result type, computed in its initializer list.
        // That runs *before* the body's `assert(isValidOperands(...))`, so it
        // is written first here too: scalability comes from V1, the lane count
        // from the mask length.
        //
        // `cast<VectorType>` is unchecked upstream; a crate with no runtime
        // panics has to answer a non-vector first operand instead of aborting.
        // Internal: both operands were admitted by their lifts.
        let Some((elem, _, scalable)) = l.ty().data().as_vector() else {
            return Err(IrError::TypeMismatch {
                expected: TypeKindLabel::FixedVector,
                got: l.ty().kind_label(),
            });
        };
        // `VectorType::get` asserts the lane count is not zero, and llvmkit has
        // no zero-lane result type to build, so an empty mask is refused here,
        // where upstream's initializer would assert.
        let mask_len = constant_folder::shuffle_mask_lanes(mask)?;
        let result_ty_id = self
            .module
            .context()
            .vector_type_with_scalability(elem, mask_len, scalable);
        // `assert(isValidOperands(V1, V2, Mask) && "Invalid shuffle vector
        // instruction operands!")`. `IRBuilderBase::CreateShuffleVector` runs
        // `Folder.FoldShuffleVector` first, but that path asserts the same
        // predicate one call down, in `ConstantExpr::getShuffleVector`, so the
        // single check here is on both of upstream's branches. The text is
        // `LLParser::parseShuffleVector`'s, which is what a user of the same
        // rejection reads; upstream's assert string is not a diagnostic. The
        // parser never surfaces this one, because — exactly as upstream — it
        // runs its own `isValidOperands` before constructing.
        if !ShuffleVectorInst::is_valid_operands(l, r, mask) {
            return Err(BuilderError::InvalidShuffleVectorOperands.into());
        }
        if self.fold_operands_resolved([l, r])
            && let Some(folded) =
                self.folder
                    .fold_shuffle_vector_dyn(self.fold_writer(), l, r, mask)?
        {
            return self
                .checked_folded_value(folded, result_ty_id)
                .map(|v| v.id());
        }
        let payload = ShuffleVectorInstData::new(
            l.slot_trusting_same_module(),
            r.slot_trusting_same_module(),
            mask.iter().copied(),
        );
        let inst = self.publish_instruction(
            result_ty_id,
            InstructionKindData::ShuffleVector(payload),
            name,
        )?;
        Ok(inst.to_erased().id())
    }

    // ---- Typed vector ops: element/length-checked siblings ----
    //
    // Both operands have the same exact type when `E` and `L` are static.
    // Dynamic binops check the domain and exact type at admission. Both
    // paths share folding and publication after admitting their operands.

    /// Crate-internal: shared body for the nine typed integer-vector binops.
    /// Both operands share the SAME `E` (integer element width) and `L`
    /// (static lane count), so element- and length-mismatches are compile
    /// errors. Admit both handles before folding against the shared type.
    fn vector_int_binop<E, L, Name, F2>(
        &self,
        opcode: BinaryOpcode,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
        kind_ctor: F2,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
        F2: FnOnce(BinaryOpData) -> InstructionKindData,
    {
        let lhs = lhs.into_erased_value(self.mutable_ref())?;
        let rhs = rhs.into_erased_value(self.mutable_ref())?;
        let result =
            self.int_binop_same_type(opcode, lhs, rhs, IntBinOpFlags::new(), name, kind_ctor)?;
        Ok(VectorValue::from_value_unchecked(result))
    }

    /// Typed element-wise `add` on two identically-typed integer vectors.
    /// The element width (`E`) and lane count (`L`) must match at compile
    /// time. Sibling of the erased [`Self::int_add_dyn`].
    pub fn vector_int_add<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(BinaryOpcode::Add, lhs, rhs, name, InstructionKindData::Add)
    }

    /// Typed element-wise `sub`. See [`Self::vector_int_add`].
    pub fn vector_int_sub<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(BinaryOpcode::Sub, lhs, rhs, name, InstructionKindData::Sub)
    }

    /// Typed element-wise `mul`. See [`Self::vector_int_add`].
    pub fn vector_int_mul<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(BinaryOpcode::Mul, lhs, rhs, name, InstructionKindData::Mul)
    }

    /// Typed element-wise `xor`. See [`Self::vector_int_add`].
    pub fn vector_int_xor<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(BinaryOpcode::Xor, lhs, rhs, name, InstructionKindData::Xor)
    }

    /// Typed element-wise `and`. See [`Self::vector_int_add`].
    pub fn vector_int_and<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(BinaryOpcode::And, lhs, rhs, name, InstructionKindData::And)
    }

    /// Typed element-wise `or`. See [`Self::vector_int_add`].
    pub fn vector_int_or<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(BinaryOpcode::Or, lhs, rhs, name, InstructionKindData::Or)
    }

    /// Typed element-wise `shl`. Both operands are the same `<L x E>` vector
    /// type (LLVM vector shifts take a same-typed shift-amount vector). See
    /// [`Self::vector_int_add`].
    pub fn vector_int_shl<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(BinaryOpcode::Shl, lhs, rhs, name, InstructionKindData::Shl)
    }

    /// Typed element-wise `lshr`. See [`Self::vector_int_shl`].
    pub fn vector_int_lshr<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(
            BinaryOpcode::Lshr,
            lhs,
            rhs,
            name,
            InstructionKindData::Lshr,
        )
    }

    /// Typed element-wise `ashr`. See [`Self::vector_int_shl`].
    pub fn vector_int_ashr<E, L, Name>(
        &self,
        lhs: VectorValue<'ctx, E, L, B>,
        rhs: VectorValue<'ctx, E, L, B>,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: VecElem + StaticIntWidth,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        self.vector_int_binop(
            BinaryOpcode::Ashr,
            lhs,
            rhs,
            name,
            InstructionKindData::Ashr,
        )
    }

    /// Typed `extractelement`: read lane `index` out of `vec`, returning the
    /// element as its statically-typed scalar handle (`E::Value` —
    /// `IntValue<iN>` / `FloatValue<fN>`), inferred from `vec`'s element
    /// marker so no annotation is needed. Any lane count is allowed (extract
    /// does not need a static length). Sibling of the erased
    /// [`Self::extract_element`].
    pub fn vector_extract<E, L, W, I, Name>(
        &self,
        vec: VectorValue<'ctx, E, L, B>,
        index: I,
        name: Name,
    ) -> IrResult<E::Value>
    where
        E: StaticVecElem<'ctx, B>,
        L: VecLen,
        W: IntWidth,
        I: IntoIntValue<'ctx, W, B>,
        Name: AsRef<str>,
    {
        let raw = self.resolve(self.extract_element::<_, W, _, _>(vec, index, name)?)?;
        Ok(E::wrap_value(raw, WrapWitness::new()))
    }

    /// Typed `insertelement`: write `element` into lane `index` of `vec`,
    /// returning a vector with the same element/length markers. The
    /// `element: E::Value` parameter makes inserting a wrong-typed scalar
    /// (e.g. a `FloatValue<f32>` into a `<4 x i32>`) a compile error.
    /// Sibling of the erased [`Self::insert_element`].
    pub fn vector_insert<E, L, W, I, Name>(
        &self,
        vec: VectorValue<'ctx, E, L, B>,
        element: E::Value,
        index: I,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: StaticVecElem<'ctx, B>,
        L: VecLen,
        W: IntWidth,
        I: IntoIntValue<'ctx, W, B>,
        Name: AsRef<str>,
    {
        let raw = self.resolve(self.insert_element::<_, _, W, _, _>(vec, element, index, name)?)?;
        Ok(VectorValue::from_value_unchecked(raw))
    }

    /// Typed vector splat: broadcast `scalar` across a fixed-length vector.
    /// The scalar must be the element's typed handle (`scalar: E::Value`), so
    /// a wrong-typed scalar is a compile error. `E` and `L` are pinned by the
    /// result: annotate it — `let v: VectorValue<i32, Len<4>> =
    /// b.vector_splat(x, "v")?` — or spell the element out with a turbofish
    /// (`vector_splat::<i32, Len<4>, _>(x, "v")`). `E` cannot be left as a
    /// `_` placeholder: Rust does not invert the `E::Value` projection, so it
    /// cannot deduce `E` from the scalar's type alone. Sibling of the erased
    /// [`Self::vector_splat_dyn`], lowering into it with
    /// `count = L::STATIC_LEN`.
    pub fn vector_splat<E, L, Name>(
        &self,
        scalar: E::Value,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, E, L, B>>
    where
        E: StaticVecElem<'ctx, B>,
        L: StaticVecLen,
        Name: AsRef<str>,
    {
        let erased = self.vector_splat_dyn(L::STATIC_LEN, scalar, name)?;
        Ok(VectorValue::from_value_unchecked(erased.as_erased()))
    }

    // ---- Typed array ops: extractvalue / insertvalue ----

    /// Typed single-index `extractvalue` on a statically-typed array: read
    /// element `index` out of `array`, returning it as its statically-typed
    /// scalar handle (`E::Value` — `IntValue<iN>` / `FloatValue<fN>`),
    /// inferred from `array`'s element marker so no annotation is needed.
    /// Sibling of the erased [`Self::extract_value`], lowering into it
    /// with the single-element index list `[index]` (arrays index by a `u32`,
    /// matching the erased aggregate op).
    ///
    /// **Index-in-bounds is NOT checked at compile time.** An out-of-bounds
    /// `index` stays poison per LLVM, exactly as the erased path — the nightly
    /// `generic_const_exprs` `I < N` bound is out of scope here; the win is
    /// element-typing only.
    pub fn array_extract<E, L, Name>(
        &self,
        array: ArrayValue<'ctx, E, L, B>,
        index: u32,
        name: Name,
    ) -> IrResult<E::Value>
    where
        E: StaticVecElem<'ctx, B>,
        L: ArrayLen,
        Name: AsRef<str>,
    {
        let raw = self.resolve(self.extract_value(array, [index], name)?)?;
        Ok(E::wrap_value(raw, WrapWitness::new()))
    }

    /// Typed single-index `insertvalue` on a statically-typed array: write
    /// `element` into slot `index` of `array`, returning an array with the
    /// same element/length markers. The `element: E::Value` parameter makes
    /// inserting a wrong-typed element (e.g. a `FloatValue<f32>` into a
    /// `[4 x i32]`) a compile error. Sibling of the erased
    /// [`Self::insert_value`], lowering into it with the single-element
    /// index list `[index]`.
    ///
    /// **Index-in-bounds is NOT checked at compile time** — same
    /// poison-on-out-of-bounds semantics as [`Self::array_extract`].
    pub fn array_insert<E, L, Name>(
        &self,
        array: ArrayValue<'ctx, E, L, B>,
        element: E::Value,
        index: u32,
        name: Name,
    ) -> IrResult<ArrayValue<'ctx, E, L, B>>
    where
        E: StaticVecElem<'ctx, B>,
        L: ArrayLen,
        Name: AsRef<str>,
    {
        let raw = self.resolve(self.insert_value(array, element, [index], name)?)?;
        Ok(ArrayValue::from_value_unchecked(raw))
    }

    // ---- Atomic ops: fence / cmpxchg / atomicrmw ----

    /// Produce `fence <ordering>` (or `fence syncscope("...") <ordering>`).
    /// Mirrors `IRBuilder::CreateFence`. The ordering is established by its
    /// type. Publication can still fail.
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{
    ///     AtomicOrdering, IrBuilder, IrBuilderFolder, ModuleBrand, OrdinaryPosition,
    ///     ReturnMarker, SyncScope,
    /// };
    /// fn fence<'ctx, B, F, S, R>(builder: &IrBuilder<'_, 'ctx, B, F, S, R>)
    /// where
    ///     B: ModuleBrand,
    ///     F: IrBuilderFolder<'ctx, B>,
    ///     S: OrdinaryPosition,
    ///     R: ReturnMarker,
    /// {
    ///     let _ = builder.fence(AtomicOrdering::Monotonic, SyncScope::System, "");
    /// }
    /// ```
    pub fn fence<Name: AsRef<str>>(
        &self,
        ordering: FenceOrdering,
        sync_scope: SyncScope,
        _name: Name,
    ) -> Result<FenceInst<'ctx, B>, crate::PublicationError> {
        let payload = FenceInstData::new(ordering, sync_scope);
        let inst = self.publish_void(InstructionKindData::Fence(payload))?;
        Ok(FenceInst::from_raw(
            inst.to_erased().slot_trusting_same_module(),
            self.mutable_ref(),
            self.module.context().void(),
        ))
    }

    /// Produce `cmpxchg [weak] [volatile] <ptr-ty> <ptr>, <cmp-ty> <cmp>,
    /// <new-ty> <new> [syncscope("...")] <success> <failure>, align N`.
    /// Mirrors `IRBuilder::CreateAtomicCmpXchg`.
    ///
    /// Result type is the literal struct `{ <access type>, i1 }`. Named by the
    /// storable [`AtomicCmpXchgInstId<B>`](crate::AtomicCmpXchgInstId).
    ///
    /// The address is a scalar pointer. A vector of pointers cannot occupy
    /// this operand, even when its element type is a scalar pointer.
    ///
    /// ```compile_fail,E0277
    /// use llvmkit_ir::{
    ///     AtomicCmpXchgConfig, CmpXchgFailureOrdering, CmpXchgSuccessOrdering,
    ///     IntValue, IrBuilder, IrBuilderFolder, Len, ModuleBrand, OrdinaryPosition,
    ///     PointerShape, ReturnMarker, Space, SyncScope, VectorValue,
    /// };
    ///
    /// fn exchange<'ctx, B, F, S, R>(
    ///     builder: &IrBuilder<'_, 'ctx, B, F, S, R>,
    ///     address: VectorValue<'ctx, PointerShape<Space<0>>, Len<2>, B>,
    ///     word: IntValue<'ctx, i32, B>,
    /// )
    /// where
    ///     B: ModuleBrand,
    ///     F: IrBuilderFolder<'ctx, B>,
    ///     S: OrdinaryPosition,
    ///     R: ReturnMarker,
    /// {
    ///     let config = AtomicCmpXchgConfig::new(
    ///         CmpXchgSuccessOrdering::Monotonic, CmpXchgFailureOrdering::Monotonic, SyncScope::System,
    ///     );
    ///     let _ = builder.atomic_cmpxchg(address, word, word, config, "old");
    /// }
    /// ```
    pub fn atomic_cmpxchg<P, C, N, Name>(
        &self,
        ptr: P,
        cmp: C,
        new_val: N,
        config: AtomicCmpXchgConfig,
        name: Name,
    ) -> IrResult<AtomicCmpXchgInstId<B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
        C: IntoErasedValue<'ctx, B>,
        N: IntoErasedValue<'ctx, B>,
    {
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let c = cmp.into_erased_value(self.mutable_ref())?;
        let n = new_val.into_erased_value(self.mutable_ref())?;
        // Internal: all three operands were admitted by their lifts, so the
        // two types compare within one module.
        if c.ty() != n.ty() {
            return Err(IrError::TypeIdentityMismatch {
                expected: c.ty().rendered(),
                got: n.ty().rendered(),
            });
        }
        config.align_value().for_memory_instruction()?;
        let module = self.mutable_ref();
        // `AtomicCmpXchgInst`'s constructor builds `StructType::get(Cmp->getType(),
        // i1)`; a compared value whose type is no struct element (a block's
        // `label`) is refused here rather than built into `{ label, i1 }`.
        let result_ty =
            module.literal_struct_type([c.ty(), module.bool_type().as_type()], false)?;
        let payload = AtomicCmpXchgInstData::new(
            p.slot_trusting_same_module(),
            c.slot_trusting_same_module(),
            n.slot_trusting_same_module(),
            config,
        );
        let result_id = result_ty.as_type().slot_trusting_same_module();
        let inst =
            self.publish_instruction(result_id, InstructionKindData::AtomicCmpXchg(payload), name)?;
        Ok(AtomicCmpXchgInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Extract the `i1` success field of a compare-exchange result without a name.
    ///
    /// The classified instruction fixes the field's index and type.
    /// This uses ordinary `extractvalue` folding and immediately publishes
    /// an instruction when folding declines. Owner and liveness admission,
    /// the configured folder, and publication can fail.
    pub fn extract_cmpxchg_success(
        &self,
        exchange: AtomicCmpXchgInst<'ctx, B, impl Capability>,
    ) -> IrResult<IntValueId<bool, B>> {
        let module = self.mutable_ref();
        let aggregate = exchange.to_erased().admitted_at(module)?;
        let success_type = module.bool_type().slot_trusting_same_module();
        let success = self.extract_admitted_value(aggregate, success_type, &[1], "")?;
        Ok(IntValue::from_value_unchecked(success).id())
    }

    /// Extract the old value of a compare-exchange at its exact access type.
    /// A pointer-valued result carries its own address space. The extraction
    /// establishes no schema for future accesses through that pointer.
    ///
    /// Owner and liveness admission, the configured folder, and publication
    /// can fail. The classified exchange already fixes the field and type.
    pub fn extract_cmpxchg_old(
        &self,
        exchange: AtomicCmpXchgInst<'ctx, B, impl Capability>,
    ) -> IrResult<crate::DynamicAccessValueId<B>> {
        let aggregate = exchange.to_erased().admitted_at(self.mutable_ref())?;
        let ty = exchange.access_type().slot_trusting_same_module();
        let old = self.extract_admitted_value(aggregate, ty, &[0], "")?;
        // A compare-exchange result field is a struct element. Its physical
        // type therefore also belongs to the access-schema domain.
        Ok(DynamicAccessValue::new_admitted(old, None).id())
    }

    /// Produce `atomicrmw [volatile] <op> <ptr-ty> <ptr>, <val-ty> <val>
    /// [syncscope("...")] <ordering>, align N`. Mirrors
    /// `IRBuilder::CreateAtomicRMW`.
    ///
    /// Result type matches the value-operand type (the "old" value). Named by
    /// the storable [`AtomicRmwInstId<B>`](crate::AtomicRmwInstId).
    ///
    /// The address is a scalar pointer, distinct from an integer value.
    ///
    /// ```compile_fail,E0277
    /// use llvmkit_ir::{
    ///     AtomicRmwBinOp, AtomicRmwConfig, AtomicRmwOrdering, IntValue, IrBuilder,
    ///     IrBuilderFolder, ModuleBrand, OrdinaryPosition, ReturnMarker, SyncScope,
    /// };
    ///
    /// fn update<'ctx, B, F, S, R>(
    ///     builder: &IrBuilder<'_, 'ctx, B, F, S, R>,
    ///     word: IntValue<'ctx, i32, B>,
    /// )
    /// where
    ///     B: ModuleBrand,
    ///     F: IrBuilderFolder<'ctx, B>,
    ///     S: OrdinaryPosition,
    ///     R: ReturnMarker,
    /// {
    ///     let config = AtomicRmwConfig::new(AtomicRmwOrdering::Monotonic, SyncScope::System);
    ///     let _ = builder.atomicrmw(AtomicRmwBinOp::Xchg, word, word, config, "old");
    /// }
    /// ```
    pub fn atomicrmw<P, V, Name>(
        &self,
        op: AtomicRmwBinOp,
        ptr: P,
        value: V,
        config: AtomicRmwConfig,
        name: Name,
    ) -> IrResult<AtomicRmwInstId<B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
        V: IntoErasedValue<'ctx, B>,
    {
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let v = value.into_erased_value(self.mutable_ref())?;
        config.align_value().for_memory_instruction()?;
        // Internal: both operands were admitted by their lifts.
        let payload = AtomicRmwInstData::new(
            op,
            p.slot_trusting_same_module(),
            v.slot_trusting_same_module(),
            config,
        );
        let inst = self.publish_instruction(
            v.ty().slot_trusting_same_module(),
            InstructionKindData::AtomicRmw(payload),
            name,
        )?;
        Ok(AtomicRmwInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    // ---- Casts: trunc / zext / sext ----
    //
    // Every cast builder in this file (integer casts here, the float casts and
    // pointer casts further down) returns a *storable id* rather than a
    // borrowing handle: `IntValueId<W, B>` / `FloatValueId<K, B>` /
    // `PointerValueId<A, B>` per the result kind, and `ValueId<B>` for the two
    // fully-erased forms (`bitcast_dyn`, `ptr_to_addr_dyn`) whose
    // result may be a vector. The source operand is taken by an `Into*Value`
    // bound, so a returned id feeds straight into the next cast without being
    // rehydrated: `b.sext(t, i64_ty, "e")`.

    /// Produce `trunc <value> to <dst_ty>`. Mirrors
    /// `IRBuilder::CreateTrunc`.
    ///
    /// The `Src: WiderThan<Dst>` bound enforces at compile time that
    /// the destination is strictly narrower than the source. Cross-
    /// width attempts (e.g. `trunc::<i32, i64>`) fail to
    /// compile rather than returning a runtime
    /// [`IrError::OperandWidthMismatch`]. Use
    /// [`Self::trunc_dyn`] when both widths are erased.
    ///
    pub fn trunc<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, Dst, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: WiderThan<Dst>,
        Dst: IntWidth,
        V: IntoIntValue<'ctx, Src, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        if let Some(folded) = self.fold_cast_to_int(CastOpcode::Trunc, value.as_erased(), dst_ty)? {
            return self.accept_folded_cast_int(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOpData::new(CastOpcode::Trunc, value.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// `trunc nuw/nsw` with explicit [`crate::TruncFlags`]. Mirrors
    /// `IRBuilder::CreateTrunc` plus `Instruction::setHasNoUnsignedWrap` /
    /// `setHasNoSignedWrap`.
    ///
    /// The `Src: WiderThan<Dst>` bound is the same one [`Self::trunc`]
    /// uses, enforced at compile time. Upstream `IRBuilder::CreateTrunc`
    /// (`IRBuilder.cpp`) returns `V` unchanged -- silently dropping any
    /// requested `nuw`/`nsw` -- when `SrcTy == DestTy`. Because `WiderThan`
    /// requires `Src` strictly wider than `Dst`, that same-type case is
    /// unspellable through this method: the flag-dropping branch cannot
    /// arise here (D10 -- no silent bad-codegen). Use
    /// [`Self::trunc_with_flags_dyn`] when both widths are erased.
    pub fn trunc_with_flags<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, Dst, B, impl Capability>,
        flags: TruncFlags,
        name: Name,
    ) -> IrResult<IntValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: WiderThan<Dst>,
        Dst: IntWidth,
        V: IntoIntValue<'ctx, Src, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        if let Some(folded) = self.fold_cast_to_int(CastOpcode::Trunc, value.as_erased(), dst_ty)? {
            return self.accept_folded_cast_int(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOperation::Trunc(flags).payload(value.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Produce `zext <value> to <dst_ty>`. Mirrors
    /// `IRBuilder::CreateZExt`.
    ///
    /// The `Dst: WiderThan<Src>` bound enforces at compile time that
    /// the destination is strictly wider than the source. Use
    /// [`Self::zext_dyn`] when both widths are erased.
    pub fn zext<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, Dst, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: IntWidth,
        Dst: WiderThan<Src>,
        V: IntoIntValue<'ctx, Src, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        if let Some(folded) = self.fold_cast_to_int(CastOpcode::Zext, value.as_erased(), dst_ty)? {
            return self.accept_folded_cast_int(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOpData::new(CastOpcode::Zext, value.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// `zext nneg` with explicit [`crate::ZextFlags`]. Mirrors
    /// `IRBuilder::CreateZExt` plus `Instruction::setNonNeg`.
    ///
    /// The `Dst: WiderThan<Src>` bound is the same one [`Self::zext`]
    /// uses, enforced at compile time. Use [`Self::zext_with_flags_dyn`]
    /// when both widths are erased.
    pub fn zext_with_flags<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, Dst, B, impl Capability>,
        flags: ZextFlags,
        name: Name,
    ) -> IrResult<IntValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: IntWidth,
        Dst: WiderThan<Src>,
        V: IntoIntValue<'ctx, Src, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        if let Some(folded) = self.fold_cast_to_int(CastOpcode::Zext, value.as_erased(), dst_ty)? {
            return self.accept_folded_cast_int(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOperation::Zext(flags).payload(value.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Produce `sext <value> to <dst_ty>`. Mirrors
    /// `IRBuilder::CreateSExt`.
    ///
    /// The `Dst: WiderThan<Src>` bound enforces at compile time that
    /// the destination is strictly wider than the source. Use
    /// [`Self::sext_dyn`] when both widths are erased.
    pub fn sext<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, Dst, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: IntWidth,
        Dst: WiderThan<Src>,
        V: IntoIntValue<'ctx, Src, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        if let Some(folded) = self.fold_cast_to_int(CastOpcode::Sext, value.as_erased(), dst_ty)? {
            return self.accept_folded_cast_int(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOpData::new(CastOpcode::Sext, value.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    // ---- Dyn fallbacks (runtime-checked) ----

    /// Runtime-checked `trunc` for `IntValue<Dyn>` operands.
    /// Errors with [`IrError::OperandWidthMismatch`] if `dst_ty` is
    /// not strictly narrower than `value`'s runtime width.
    pub fn trunc_dyn<V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, IntDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<IntDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before anything reads it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let src_w = value.ty().bit_width();
        let dst_w = dst_ty.bit_width();
        if dst_w >= src_w {
            return Err(IrError::OperandWidthMismatch {
                lhs: src_w,
                rhs: dst_w,
            });
        }
        if let Some(folded) =
            self.fold_cast_dyn(CastOpcode::Trunc, value.as_erased(), dst_ty.as_type())?
        {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(IntValue::<IntDyn, B>::from_value_unchecked(folded).id());
        }
        let payload = CastOpData::new(CastOpcode::Trunc, value.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// `trunc nuw/nsw` with explicit [`crate::TruncFlags`]. Runtime-checked
    /// like [`Self::trunc_dyn`]; additionally sets `nuw`/`nsw` on the
    /// cast payload.
    pub fn trunc_with_flags_dyn<V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, IntDyn, B, impl Capability>,
        flags: TruncFlags,
        name: Name,
    ) -> IrResult<IntValueId<IntDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before anything reads it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let src_w = value.ty().bit_width();
        let dst_w = dst_ty.bit_width();
        if dst_w >= src_w {
            return Err(IrError::OperandWidthMismatch {
                lhs: src_w,
                rhs: dst_w,
            });
        }
        if let Some(folded) =
            self.fold_cast_dyn(CastOpcode::Trunc, value.as_erased(), dst_ty.as_type())?
        {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(IntValue::<IntDyn, B>::from_value_unchecked(folded).id());
        }
        let payload = CastOperation::Trunc(flags).payload(value.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Runtime-checked `zext` for `IntValue<Dyn>` operands.
    /// Errors with [`IrError::OperandWidthMismatch`] if `dst_ty` is
    /// not strictly wider than `value`'s runtime width.
    pub fn zext_dyn<V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, IntDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<IntDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        self.int_extend_dyn(value, dst_ty, name, CastOpcode::Zext)
            .map(|v| v.id())
    }

    /// `zext nneg` with explicit [`crate::ZextFlags`]. Runtime-checked
    /// like [`Self::zext_dyn`]; additionally sets `nneg` on the cast
    /// payload.
    pub fn zext_with_flags_dyn<V, Name>(
        &self,
        src: V,
        dst: IntType<'ctx, IntDyn, B, impl Capability>,
        flags: ZextFlags,
        name: Name,
    ) -> IrResult<IntValueId<IntDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        let src = src.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before anything reads it.
        let dst = dst.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst.slot_trusting_same_module();
        let src_w = src.ty().bit_width();
        let dst_w = dst.bit_width();
        if dst_w <= src_w {
            return Err(IrError::OperandWidthMismatch {
                lhs: src_w,
                rhs: dst_w,
            });
        }
        if let Some(folded) =
            self.fold_cast_dyn(CastOpcode::Zext, src.as_erased(), dst.as_type())?
        {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(IntValue::<IntDyn, B>::from_value_unchecked(folded).id());
        }
        let payload = CastOperation::Zext(flags).payload(src.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Runtime-checked `sext` for `IntValue<Dyn>` operands.
    /// Errors with [`IrError::OperandWidthMismatch`] if `dst_ty` is
    /// not strictly wider than `value`'s runtime width.
    pub fn sext_dyn<V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, IntDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<IntDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        self.int_extend_dyn(value, dst_ty, name, CastOpcode::Sext)
            .map(|v| v.id())
    }

    /// Crate-internal helper for `zext_dyn` / `sext_dyn`.
    fn int_extend_dyn<N>(
        &self,
        value: IntValue<'ctx, IntDyn, B>,
        dst_ty: IntType<'ctx, IntDyn, B, impl Capability>,
        name: N,
        opcode: CastOpcode,
    ) -> IrResult<IntValue<'ctx, IntDyn, B>>
    where
        N: AsRef<str>,
    {
        // Boundary: admit the caller's destination type before anything reads it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let src_w = value.ty().bit_width();
        let dst_w = dst_ty.bit_width();
        if dst_w <= src_w {
            return Err(IrError::OperandWidthMismatch {
                lhs: src_w,
                rhs: dst_w,
            });
        }
        if let Some(folded) = self.fold_cast_dyn(opcode, value.as_erased(), dst_ty.as_type())? {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(IntValue::<IntDyn, B>::from_value_unchecked(folded));
        }
        let payload = CastOpData::new(opcode, value.slot_trusting_same_module());
        self.append_int_at(dst_ty, InstructionKindData::Cast(payload), name)
    }

    // ---- Memory: alloca / load / store ----

    /// Produce `alloca <ty>` in address space `N`, marked
    /// [`Space<N>`](crate::Space). Mirrors `IRBuilder::CreateAlloca`'s
    /// explicit-address-space form. The verifier still refuses an alloca
    /// outside the DataLayout's alloca address space
    /// (`Verifier::visitAllocaInst`), so `N` should be that space — `0` for
    /// the default DataLayout.
    pub fn alloca_in<const N: u32, T, Name>(
        &self,
        ty: T,
        name: Name,
    ) -> IrResult<PointerValueId<crate::Space<N>, B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
    {
        self.alloca_inner(
            // Boundary: the caller's allocated type.
            ty.slot_in(self.module.id())?,
            None,
            MaybeAlign::NONE,
            self.mutable_ref().ptr_type_in::<N>(),
            AllocaFlags::none(),
            name,
        )
        .map(PointerValue::id)
    }

    /// Produce `alloca <ty>`. Mirrors `IRBuilder::CreateAlloca`.
    /// The result is a `ptr` in the DataLayout's alloca address space, with
    /// the type's preferred alignment materialised, named by the storable
    /// [`PointerValueId<SpaceDyn, B>`](crate::PointerValueId). That address space is
    /// run-time data, so the id is [`SpaceDyn`](crate::SpaceDyn);
    /// [`Self::alloca_in`] names a static one.
    pub fn alloca<T, Name>(&self, ty: T, name: Name) -> IrResult<PointerValueId<crate::SpaceDyn, B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
    {
        self.alloca_inner(
            // Boundary: the caller's allocated type.
            ty.slot_in(self.module.id())?,
            None,
            MaybeAlign::NONE,
            self.mutable_ref().ptr_type(self.alloca_addr_space()),
            AllocaFlags::none(),
            name,
        )
        .map(PointerValue::id)
    }

    /// Produce `alloca <ty>, <size-ty> <num_elements>`. Mirrors
    /// `IRBuilder::CreateAlloca` with an array-size operand.
    pub fn array_alloca<T, N, Name>(
        &self,
        ty: T,
        num_elements: N,
        name: Name,
    ) -> IrResult<PointerValueId<crate::SpaceDyn, B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
        N: IntoIntValue<'ctx, IntDyn, B>,
    {
        let n = num_elements.into_int_value(self.mutable_ref())?;
        self.alloca_inner(
            // Boundary: the caller's allocated type.
            ty.slot_in(self.module.id())?,
            Some(n.slot_trusting_same_module()),
            MaybeAlign::NONE,
            self.mutable_ref().ptr_type(self.alloca_addr_space()),
            AllocaFlags::none(),
            name,
        )
        .map(PointerValue::id)
    }

    /// Produce `alloca <ty>, <size-ty> <num_elements>, align <N>`. The
    /// array-size form of `IRBuilder::CreateAlloca` with an explicit `Align`.
    pub fn array_alloca_with_align<T, N, Name>(
        &self,
        ty: T,
        num_elements: N,
        align: Align,
        name: Name,
    ) -> IrResult<PointerValueId<crate::SpaceDyn, B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
        N: IntoIntValue<'ctx, IntDyn, B>,
    {
        let n = num_elements.into_int_value(self.mutable_ref())?;
        self.alloca_inner(
            // Boundary: the caller's allocated type.
            ty.slot_in(self.module.id())?,
            Some(n.slot_trusting_same_module()),
            MaybeAlign::new(align),
            self.mutable_ref().ptr_type(self.alloca_addr_space()),
            AllocaFlags::none(),
            name,
        )
        .map(PointerValue::id)
    }

    /// Produce `alloca <ty>, align <N>`. Mirrors
    /// `IRBuilder::CreateAlignedAlloca`.
    pub fn alloca_with_align<T, Name>(
        &self,
        ty: T,
        align: Align,
        name: Name,
    ) -> IrResult<PointerValueId<crate::SpaceDyn, B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
    {
        self.alloca_inner(
            // Boundary: the caller's allocated type.
            ty.slot_in(self.module.id())?,
            None,
            MaybeAlign::new(align),
            self.mutable_ref().ptr_type(self.alloca_addr_space()),
            AllocaFlags::none(),
            name,
        )
        .map(PointerValue::id)
    }

    /// The alloca's result pointer type `ptr_ty` names its address space; the
    /// payload's address space is read back from it, so the result's marker
    /// and the instruction cannot disagree.
    fn alloca_inner<A: crate::AddrSpace, N>(
        &self,
        allocated_ty: TypeSlot,
        num_elements: Option<ValueSlot>,
        align: MaybeAlign,
        ptr_ty: PointerType<'ctx, A, B>,
        flags: AllocaFlags,
        name: N,
    ) -> IrResult<PointerValue<'ctx, A, B>>
    where
        N: AsRef<str>,
    {
        let addr_space = ptr_ty.address_space();
        // Materialise the DataLayout preferred alignment when omitted, like
        // upstream — every alloca funnels through here
        // (`computeAllocaDefaultAlign`).
        let align = if align.align().is_none() {
            self.default_pref_align(self.sized(allocated_ty)?)
        } else {
            align.for_memory_instruction()?
        };
        let payload =
            AllocaInstData::new_with_flags(allocated_ty, num_elements, align, addr_space, flags);
        self.append_ptr(ptr_ty, InstructionKindData::Alloca(payload), name)
    }

    /// Builder-pattern `alloca` construction: array size, alignment,
    /// address space, and the `inalloca` / `swifterror` markers are
    /// orthogonal optional knobs, each spelled by its own chainable
    /// setter, emitted by [`AllocaBuilder::build`]. Mirrors
    /// `IRBuilder::CreateAlloca` with every optional slot of
    /// `AllocaInst` reachable; the DataLayout's alloca address space and
    /// preferred alignment are filled in unless overridden, exactly as the
    /// flat [`Self::alloca`] family does. Used by the parser, which
    /// reconstructs any spelled combination.
    ///
    /// ```
    /// use llvmkit_ir::{Align, Dyn, IrBuilder, IrError, Linkage, module_new};
    ///
    /// let mut module = module_new!("allocas")?;
    /// let mut key = module.layout_token();
    /// let m = key.module();
    /// let i32_ty = m.i32_type();
    /// let fn_ty = m.function_type(m.void_type(), [i32_ty.as_type()])?;
    /// let f = key.globals().add_function_dyn("f", fn_ty, Linkage::External)?;
    /// let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    /// let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    /// let n: llvmkit_ir::IntValue<'_, llvmkit_ir::IntDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    ///
    /// let buf = b
    ///     .alloca_builder(i32_ty)
    ///     .array(n)
    ///     .align(Align::new(16)?)
    ///     .name("buf")
    ///     .build()?;
    /// b.ret_void()?;
    ///
    /// assert!(format!("{m}").contains("%buf = alloca i32, i32 %0, align 16\n"));
    /// # let _ = buf;
    /// # Ok::<(), IrError>(())
    /// ```
    pub fn alloca_builder<T>(&self, ty: T) -> AllocaBuilder<'_, 'm, 'ctx, B, F, S, R>
    where
        T: IrType<'ctx, B>,
    {
        AllocaBuilder {
            parent: self,
            // Boundary: parked like an operand error, replayed by `build`.
            allocated_ty: ty.slot_in(self.module.id()),
            num_elements: Ok(None),
            align: MaybeAlign::NONE,
            addr_space: self.alloca_addr_space(),
            flags: AllocaFlags::none(),
            name: String::new(),
        }
    }

    /// `alloca` for schema `T`, preserving the admitted access type. The
    /// emitted IR is identical to [`Self::alloca`] with the layout of `T`.
    /// Mirrors `IRBuilder::CreateAlloca` + the Rust-side
    /// [`TypedPointerValue`] overlay. The pointer is [`SpaceDyn`](crate::SpaceDyn),
    /// as [`Self::alloca`]'s is: the DataLayout's alloca address space is
    /// run-time data.
    pub fn typed_alloca<T, Name>(
        &self,
        name: Name,
    ) -> IrResult<TypedPointerValue<'ctx, T, crate::SpaceDyn, B>>
    where
        T: IrField,
        Name: AsRef<str>,
    {
        let name = name.as_ref();
        let ty = self.memory_instruction_type::<T>(name)?;
        let ptr = self.alloca_inner(
            ty.slot_trusting_same_module(),
            None,
            MaybeAlign::NONE,
            self.mutable_ref().ptr_type(self.alloca_addr_space()),
            AllocaFlags::none(),
            name,
        )?;
        Ok(TypedPointerValue::new_admitted(ptr, ty))
    }

    /// Erased load: `load <ty>, ptr <ptr>`. Result type is whatever
    /// `ty` decodes to at runtime; named by the erased storable
    /// [`ValueId<B>`](crate::ValueId), which the caller narrows by viewing
    /// it (`try_view` / `view` + `try_into()`). Mirrors
    /// `IRBuilder::CreateLoad`.
    pub fn load<T, P, Name>(&self, ty: T, ptr: P, name: Name) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
    {
        // Boundary: the caller's load type, admitted before the pointer lift.
        let ty_id = ty.slot_in(self.module.id())?;
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let payload = LoadInstData::new(
            ty_id,
            p.slot_trusting_same_module(),
            MaybeAlign::NONE,
            false,
            None,
            SyncScope::System,
        );
        let inst = self.load_inner(payload, name)?;
        Ok(inst.to_erased().id())
    }

    /// `load <ty>, ptr <ptr>, align N`. Non-volatile non-atomic load with explicit
    /// alignment. Mirrors `IRBuilder::CreateLoad` with an explicit `Align` slot.
    pub fn load_with_align<T, P, Name>(
        &self,
        ty: T,
        ptr: P,
        align: Align,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
    {
        // Boundary: the caller's load type, admitted before the pointer lift.
        let ty_id = ty.slot_in(self.module.id())?;
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let payload = LoadInstData::new(
            ty_id,
            p.slot_trusting_same_module(),
            MaybeAlign::new(align).for_memory_instruction()?,
            false,
            None,
            SyncScope::System,
        );
        let inst = self.load_inner(payload, name)?;
        Ok(inst.to_erased().id())
    }

    /// Typed integer load: `load iN, ptr <ptr>`. Marker-only form:
    /// the result type comes from `W` via [`crate::StaticIntWidth`].
    /// Mirrors `IRBuilder::CreateLoad` with a fixed integer width.
    pub fn int_load<W, P, Name>(&self, ptr: P, name: Name) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: StaticIntWidth,
        P: IntoPointerValue<'ctx, B>,
    {
        let ty = W::ir_type(self.mutable_ref());
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let payload = LoadInstData::new(
            ty.as_type().slot_trusting_same_module(),
            p.slot_trusting_same_module(),
            MaybeAlign::NONE,
            false,
            None,
            SyncScope::System,
        );
        Ok(self.append_int_load(ty, payload, name)?.id())
    }

    /// Runtime-width integer load. Takes the type explicitly because
    /// the [`crate::IntDyn`] marker carries no static width.
    pub fn int_load_dyn<P, Name>(
        &self,
        ty: IntType<'ctx, IntDyn, B, impl Capability>,
        ptr: P,
        name: Name,
    ) -> IrResult<IntValueId<IntDyn, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        // Boundary: the caller's load type, admitted before the pointer lift.
        let ty = ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let pointee_ty = ty.slot_trusting_same_module();
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let payload = LoadInstData::new(
            pointee_ty,
            p.slot_trusting_same_module(),
            MaybeAlign::NONE,
            false,
            None,
            SyncScope::System,
        );
        Ok(self.append_int_load(ty, payload, name)?.id())
    }

    /// Typed float load: `load <fpty>, ptr <ptr>`. Marker-only.
    pub fn fp_load<K, P, Name>(&self, ptr: P, name: Name) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        K: StaticFloatKind,
        P: IntoPointerValue<'ctx, B>,
    {
        let ty = K::ir_type(self.mutable_ref());
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let payload = LoadInstData::new(
            ty.as_type().slot_trusting_same_module(),
            p.slot_trusting_same_module(),
            MaybeAlign::NONE,
            false,
            None,
            SyncScope::System,
        );
        Ok(self.append_fp_load(ty, payload, name)?.id())
    }

    /// Runtime-kind float load. Takes the type explicitly because
    /// [`crate::FloatDyn`] carries no static kind.
    pub fn fp_load_dyn<P, Name>(
        &self,
        ty: FloatType<'ctx, FloatDyn, B, impl Capability>,
        ptr: P,
        name: Name,
    ) -> IrResult<FloatValueId<FloatDyn, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        // Boundary: the caller's load type, admitted before the pointer lift.
        let ty = ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let pointee_ty = ty.slot_trusting_same_module();
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let payload = LoadInstData::new(
            pointee_ty,
            p.slot_trusting_same_module(),
            MaybeAlign::NONE,
            false,
            None,
            SyncScope::System,
        );
        Ok(self.append_fp_load(ty, payload, name)?.id())
    }

    /// Pointer-typed load: `load ptr, ptr <ptr>`. The loaded pointer is in
    /// the default address space, so its id is [`Space<0>`](crate::Space);
    /// [`Self::pointer_load_in`] loads one in another address space.
    pub fn pointer_load<P, Name>(
        &self,
        ptr: P,
        name: Name,
    ) -> IrResult<PointerValueId<crate::Space<0>, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        self.pointer_load_in::<0, P, Name>(ptr, name)
    }

    /// Pointer-typed load of a `ptr addrspace(N)`: `load ptr addrspace(N),
    /// ptr <ptr>`, marked [`Space<N>`](crate::Space).
    pub fn pointer_load_in<const N: u32, P, Name>(
        &self,
        ptr: P,
        name: Name,
    ) -> IrResult<PointerValueId<crate::Space<N>, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        let ty = self.mutable_ref().ptr_type_in::<N>();
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let payload = LoadInstData::new(
            ty.as_type().slot_trusting_same_module(),
            p.slot_trusting_same_module(),
            MaybeAlign::NONE,
            false,
            None,
            SyncScope::System,
        );
        Ok(self.append_ptr_load(ty, payload, name)?.id())
    }

    /// Same as [`Self::int_load`] plus an explicit alignment.
    pub fn int_load_with_align<W, P, Name>(
        &self,
        ptr: P,
        align: Align,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: StaticIntWidth,
        P: IntoPointerValue<'ctx, B>,
    {
        let ty = W::ir_type(self.mutable_ref());
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let payload = LoadInstData::new(
            ty.as_type().slot_trusting_same_module(),
            p.slot_trusting_same_module(),
            MaybeAlign::new(align).for_memory_instruction()?,
            false,
            None,
            SyncScope::System,
        );
        Ok(self.append_int_load(ty, payload, name)?.id())
    }

    /// Typed `load`: the result type is derived from the pointer's
    /// schema `T`. Mirrors `IRBuilder::CreateLoad` + the Rust-side
    /// [`TypedPointerValue`] overlay.
    pub fn typed_load<T, A, Name>(
        &self,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
        name: Name,
    ) -> IrResult<StaticAccessValue<'ctx, T, B>>
    where
        T: IrField,
        A: crate::AddrSpace,
        Name: AsRef<str>,
    {
        self.load_field(ptr, MaybeAlign::NONE, name)
    }

    /// Same as [`Self::typed_load`] plus an explicit alignment.
    pub fn typed_load_with_align<T, A, Name>(
        &self,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
        align: Align,
        name: Name,
    ) -> IrResult<StaticAccessValue<'ctx, T, B>>
    where
        T: IrField,
        A: crate::AddrSpace,
        Name: AsRef<str>,
    {
        self.load_field(ptr, MaybeAlign::new(align), name)
    }

    fn load_field<T: IrField, A: crate::AddrSpace>(
        &self,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
        align: MaybeAlign,
        name: impl AsRef<str>,
    ) -> IrResult<StaticAccessValue<'ctx, T, B>> {
        let address = ptr.admit_pointer(self.mutable_ref(), CrateOnly(()))?;
        let align = align.for_memory_instruction()?;
        let name = name.as_ref();
        let ty = match address.access {
            Some(ty) => ty,
            None => self.memory_instruction_type::<T>(name)?,
        };
        let raw = self
            .plain_load(
                ty.slot_trusting_same_module(),
                address.ptr.slot_trusting_same_module(),
                align,
                name,
            )?
            .to_erased();
        Ok(StaticAccessValue::new_admitted(raw))
    }

    /// Load from a scalar address with an admitted exact dynamic schema.
    /// The access type and any nominal interpretation survive on the result.
    pub fn load_dynamic_access<A: crate::AddrSpace>(
        &self,
        address: DynamicPointerValue<'ctx, A, B, impl Capability>,
        name: impl AsRef<str>,
    ) -> IrResult<DynamicAccessValue<'ctx, B>> {
        let ptr = address
            .erase_schema()
            .into_pointer_value(self.mutable_ref())?;
        let raw = self
            .plain_load(
                address.access_type().slot_trusting_same_module(),
                ptr.slot_trusting_same_module(),
                MaybeAlign::NONE,
                name,
            )?
            .to_erased();
        Ok(DynamicAccessValue::new_admitted(
            raw,
            address.nominal_schema(),
        ))
    }

    fn plain_load(
        &self,
        ty: TypeSlot,
        ptr: ValueSlot,
        align: MaybeAlign,
        name: impl AsRef<str>,
    ) -> IrResult<Instruction<'ctx, Attached, B>> {
        self.load_inner(
            LoadInstData::new(ty, ptr, align, false, None, SyncScope::System),
            name,
        )
    }

    /// Append a load of a type the caller has not proven sized. An omitted
    /// alignment needs the proof ([`Self::sized`], refusing an unsized type)
    /// and is filled by [`Self::load_sized`]; an explicit one is kept, and
    /// the verifier judges the load.
    fn load_inner<N>(
        &self,
        payload: LoadInstData,
        name: N,
    ) -> IrResult<Instruction<'ctx, Attached, B>>
    where
        N: AsRef<str>,
    {
        if payload.align.align().is_none() {
            let pointee = self.sized(payload.pointee_ty)?;
            return self.load_sized(payload, pointee, name);
        }
        self.append_load(payload, name)
    }

    /// Append a load of a type proven sized, materialising the DataLayout
    /// default alignment like upstream (`computeLoadStoreDefaultAlign`) when
    /// it is omitted. The one place a load's default is filled: the typed
    /// integer, float and pointer loads come here directly, with the proof
    /// their types give, and [`Self::load_inner`] after checking.
    fn load_sized<N>(
        &self,
        mut payload: LoadInstData,
        pointee: SizedType<'ctx, B>,
        name: N,
    ) -> IrResult<Instruction<'ctx, Attached, B>>
    where
        N: AsRef<str>,
    {
        payload.pointee_ty = pointee.as_type().slot_trusting_same_module();
        if payload.align.align().is_none() {
            payload.align = self.default_abi_align(pointee);
        }
        self.append_load(payload, name)
    }

    fn append_load<N>(
        &self,
        payload: LoadInstData,
        name: N,
    ) -> IrResult<Instruction<'ctx, Attached, B>>
    where
        N: AsRef<str>,
    {
        let pointee_ty = payload.pointee_ty;
        self.publish_instruction(pointee_ty, InstructionKindData::Load(payload), name)
    }

    /// Builder-pattern `load` construction: `volatile`, alignment, atomic
    /// ordering, and sync scope are orthogonal optional knobs, each
    /// spelled by its own chainable setter; a typed terminal
    /// ([`LoadBuilder::int`] / [`LoadBuilder::fp`] /
    /// [`LoadBuilder::pointer`] / [`LoadBuilder::typed`] /
    /// [`LoadBuilder::erased`]) picks the result shape and emits the
    /// instruction. Mirrors `IRBuilder::CreateAlignedLoad` and the 5-arg
    /// `LoadInst::LoadInst(Type*, Value*, const Twine&, bool isVolatile,
    /// Align, AtomicOrdering, SyncScope::ID)` constructor
    /// (`lib/IR/Instructions.cpp`) — the single spelling for a volatile
    /// and/or atomic load. The flat [`Self::load`] / [`Self::int_load`]
    /// family remains for the plain non-volatile non-atomic case.
    ///
    /// ```
    /// use llvmkit_ir::{Align, AtomicLoadOrdering, Dyn, IrBuilder, IrError, Linkage, module_new};
    ///
    /// let mut module = module_new!("loads")?;
    /// let mut key = module.layout_token();
    /// let m = key.module();
    /// let ptr_ty = m.ptr_type_in::<0>();
    /// let fn_ty = m.function_type(m.void_type(), [ptr_ty.as_type()])?;
    /// let f = key.globals().add_function_dyn("f", fn_ty, Linkage::External)?;
    /// let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    /// let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    /// let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
    ///     m.resolve(f)?.param(0)?.try_into()?;
    ///
    /// // Every terminal picks the result shape; the knobs are shared.
    /// let n = b
    ///     .load_from(p)
    ///     .volatile()
    ///     .atomic(AtomicLoadOrdering::Acquire)
    ///     .align(Align::new(4)?)
    ///     .int::<i32>("n")?;
    /// let x = b.load_from(p).fp::<f32>("x")?;
    /// let q = b.load_from(p).pointer("q")?;
    /// let s = b.load_from(p).typed::<i32>("s")?;
    /// let e = b.load_from(p).align(Align::new(8)?).erased(m.i64_type(), "e")?;
    /// b.ret_void()?;
    ///
    /// let text = format!("{m}");
    /// assert!(text.contains("%n = load atomic volatile i32, ptr %0 acquire, align 4\n"));
    /// assert!(text.contains("%x = load float, ptr %0, align 4\n"));
    /// assert!(text.contains("%q = load ptr, ptr %0, align 8\n"));
    /// assert!(text.contains("%s = load i32, ptr %0, align 4\n"));
    /// assert!(text.contains("%e = load i64, ptr %0, align 8\n"));
    /// # let _ = (n, x, q, s, e);
    /// # Ok::<(), IrError>(())
    /// ```
    pub fn load_from<P>(&self, ptr: P) -> LoadBuilder<'_, 'm, 'ctx, B, F, S, R>
    where
        P: IntoPointerValue<'ctx, B>,
    {
        LoadBuilder {
            parent: self,
            ptr: ptr
                .into_pointer_value(self.mutable_ref())
                .map(|p| p.slot_trusting_same_module()),
            align: MaybeAlign::NONE,
            volatile: false,
            ordering: None,
            sync_scope: SyncScope::System,
        }
    }

    /// Produce `store <value>, ptr <ptr>`. Mirrors
    /// `IRBuilder::CreateStore`.
    pub fn store<V, P>(&self, value: V, ptr: P) -> IrResult<StoreInst<'ctx, B>>
    where
        V: IntoErasedValue<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
    {
        let payload =
            self.store_payload(value, ptr, MaybeAlign::NONE, false, None, SyncScope::System)?;
        self.store_inner(payload)
    }

    /// Same as `store` plus an explicit alignment slot.
    pub fn store_with_align<V, P>(
        &self,
        value: V,
        ptr: P,
        align: Align,
    ) -> IrResult<StoreInst<'ctx, B>>
    where
        V: IntoErasedValue<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
    {
        let payload = self.store_payload(
            value,
            ptr,
            MaybeAlign::new(align),
            false,
            None,
            SyncScope::System,
        )?;
        self.store_inner(payload)
    }

    /// Typed `store`: a [`StoreOperand`] carries the schema of the address.
    /// Mirrors `IRBuilder::CreateStore` + the
    /// Rust-side [`TypedPointerValue`] overlay.
    pub fn typed_store<T, A, V>(
        &self,
        value: V,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
    ) -> IrResult<StoreInst<'ctx, B>>
    where
        T: IrField,
        A: crate::AddrSpace,
        V: StoreOperand<'ctx, T, B>,
    {
        self.store_field(value, ptr, MaybeAlign::NONE)
    }

    /// Same as [`Self::typed_store`] plus an explicit alignment slot.
    pub fn typed_store_with_align<T, A, V>(
        &self,
        value: V,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
        align: Align,
    ) -> IrResult<StoreInst<'ctx, B>>
    where
        T: IrField,
        A: crate::AddrSpace,
        V: StoreOperand<'ctx, T, B>,
    {
        self.store_field(value, ptr, MaybeAlign::new(align))
    }

    fn store_field<T: IrField, A: crate::AddrSpace>(
        &self,
        value: impl StoreOperand<'ctx, T, B>,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
        align: MaybeAlign,
    ) -> IrResult<StoreInst<'ctx, B>> {
        let address = ptr.admit_pointer(self.mutable_ref(), CrateOnly(()))?;
        let value = value.admit_store(self.mutable_ref(), CrateOnly(()))?;
        let payload = self.store_payload_lifted(
            value,
            address.ptr.slot_trusting_same_module(),
            align,
            false,
            None,
            SyncScope::System,
        )?;
        self.store_inner(payload)
    }

    fn admit_access_value(
        &self,
        value: Value<'ctx, B, impl Capability>,
        expected: Type<'ctx, B>,
    ) -> IrResult<Value<'ctx, B>> {
        let admitted = value.admitted_at(self.mutable_ref())?;
        let got = admitted.ty();
        if got != expected {
            return Err(IrError::TypeIdentityMismatch {
                expected: expected.rendered(),
                got: got.rendered(),
            });
        }
        Ok(admitted)
    }

    /// Store a dynamic value through an admitted scalar address. The exact
    /// LLVM type and preserved nominal interpretation must agree.
    pub fn store_dynamic_access<A: crate::AddrSpace>(
        &self,
        value: DynamicAccessValue<'ctx, B, impl Capability>,
        address: DynamicPointerValue<'ctx, A, B, impl Capability>,
    ) -> IrResult<StoreInst<'ctx, B>> {
        let owner = self.mutable_ref();
        let ptr = address.erase_schema().into_pointer_value(owner)?;
        let expected = Type::new(address.access_type().slot_trusting_same_module(), owner);
        let stored = self.admit_access_value(value.as_erased(), expected)?;
        if value.nominal_schema() != address.nominal_schema() {
            return Err(BuilderError::AccessSchemaMismatch.into());
        }
        let payload = self.store_payload_lifted(
            stored,
            ptr.slot_trusting_same_module(),
            MaybeAlign::NONE,
            false,
            None,
            SyncScope::System,
        )?;
        self.store_inner(payload)
    }

    /// Builder-pattern `store` construction: `volatile`, alignment,
    /// atomic ordering, and sync scope are orthogonal optional knobs,
    /// each spelled by its own chainable setter, emitted by
    /// [`StoreBuilder::build`]. Mirrors `IRBuilder::CreateAlignedStore`
    /// and the 6-arg `StoreInst::StoreInst(Value*, Value*, bool
    /// isVolatile, Align, AtomicOrdering, SyncScope::ID)` constructor
    /// (`lib/IR/Instructions.cpp`) — the single spelling for a volatile
    /// and/or atomic store. The flat [`Self::store`] /
    /// [`Self::store_with_align`] pair remains for the plain
    /// non-volatile non-atomic case.
    ///
    /// ```
    /// use llvmkit_ir::{
    ///     Align, AtomicStoreOrdering, Dyn, IrBuilder, IrError, Linkage, SyncScope, module_new,
    /// };
    ///
    /// let mut module = module_new!("stores")?;
    /// let mut key = module.layout_token();
    /// let m = key.module();
    /// let i32_ty = m.i32_type();
    /// let ptr_ty = m.ptr_type_in::<0>();
    /// let fn_ty = m.function_type(m.void_type(), [ptr_ty.as_type()])?;
    /// let f = key.globals().add_function_dyn("f", fn_ty, Linkage::External)?;
    /// let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    /// let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    /// let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
    ///     m.resolve(f)?.param(0)?.try_into()?;
    ///
    /// b.store_to(i32_ty.const_int(7_i32), p)
    ///     .volatile()
    ///     .atomic(AtomicStoreOrdering::Release)
    ///     .sync_scope(SyncScope::SingleThread)
    ///     .align(Align::new(4)?)
    ///     .build()?;
    /// b.ret_void()?;
    ///
    /// assert!(format!("{m}").contains(
    ///     "store atomic volatile i32 7, ptr %0 syncscope(\"singlethread\") release, align 4\n"
    /// ));
    /// # Ok::<(), IrError>(())
    /// ```
    pub fn store_to<V, P>(&self, value: V, ptr: P) -> StoreBuilder<'_, 'm, 'ctx, B, F, S, R>
    where
        V: IntoErasedValue<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
    {
        let module = self.mutable_ref();
        StoreBuilder {
            parent: self,
            operands: value.into_erased_value(module).and_then(|v| {
                ptr.into_pointer_value(module)
                    .map(|p| (v, p.slot_trusting_same_module()))
            }),
            align: MaybeAlign::NONE,
            volatile: false,
            ordering: None,
            sync_scope: SyncScope::System,
        }
    }

    /// Inner store: caller has already computed the payload and validated
    /// the pointer/value modules. Single-arg helper used by the four
    /// public store builders.
    fn store_inner(&self, payload: StoreInstData) -> IrResult<StoreInst<'ctx, B>> {
        let void_ty = self
            .module
            .void_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let inst = self.publish_instruction(void_ty, InstructionKindData::Store(payload), "")?;
        Ok(StoreInst::from_raw(
            inst.to_erased().slot_trusting_same_module(),
            self.mutable_ref(),
            inst.ty().slot_trusting_same_module(),
        ))
    }

    fn store_payload<V, P>(
        &self,
        value: V,
        ptr: P,
        align: MaybeAlign,
        volatile: bool,
        ordering: Option<AtomicStoreOrdering>,
        sync_scope: SyncScope,
    ) -> IrResult<StoreInstData>
    where
        V: IntoErasedValue<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
    {
        let v = value.into_erased_value(self.mutable_ref())?;
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        self.store_payload_lifted(
            v,
            p.slot_trusting_same_module(),
            align,
            volatile,
            ordering,
            sync_scope,
        )
    }

    /// Payload assembly for operands that are already lifted and
    /// module-checked (the [`StoreBuilder`] path, which lifts at
    /// [`Self::store_to`] so the chain can stay infallible).
    fn store_payload_lifted(
        &self,
        value: Value<'ctx, B>,
        ptr: ValueSlot,
        align: MaybeAlign,
        volatile: bool,
        ordering: Option<AtomicStoreOrdering>,
        sync_scope: SyncScope,
    ) -> IrResult<StoreInstData> {
        // Materialise the DataLayout default off the stored value's type,
        // like upstream (`computeLoadStoreDefaultAlign` /
        // `getABITypeAlign(Val->getType())`). Every store funnels through
        // here, so an omitted alignment is filled once.
        let align = if align.align().is_none() {
            self.default_abi_align(self.sized(value.ty().slot_trusting_same_module())?)
        } else {
            align.for_memory_instruction()?
        };
        // Internal: every caller lifted `value` against this module.
        Ok(StoreInstData::new(
            value.slot_trusting_same_module(),
            ptr,
            align,
            volatile,
            ordering,
            sync_scope,
        ))
    }

    /// Ports the `CallInst::init` / `CallBrInst::init` assertions
    /// ("Calling a function with a bad signature!",
    /// `lib/IR/Instructions.cpp`) and `Verifier::visitCallBase`'s
    /// authoritative arity/type check to build time: argument count
    /// must equal the parameter count exactly (or be at least the
    /// parameter count for a vararg callee), and each fixed argument's
    /// type must equal the parameter type at that position exactly.
    /// Shared by every dyn call/invoke/callbr/inline-asm builder path; the
    /// check itself is [`validate_call_site_args`], which the detached
    /// call-site constructors share too.
    fn validate_call_site_args<C: Capability>(
        &self,
        fn_ty: FunctionType<'ctx, B, C>,
        args: &[ValueSlot],
    ) -> IrResult<()> {
        validate_call_site_args(self.module, fn_ty, args)
    }

    // ---- Call ----

    /// TYPED flat call — the primary call-construction form. Wrong
    /// arity, wrong argument types, and wrong result use are all
    /// compile errors; the return marker is derived from the callee,
    /// never caller-asserted. Mirrors `IRBuilder::CreateCall(FunctionCallee,
    /// ArrayRef<Value*>, ...)` with the callee schema statically pinned.
    ///
    /// The callee facade has already checked the concrete schema. Ordinary
    /// typed arguments require no further type check. A custom projection
    /// returning [`crate::CheckedCallArg`] requests dynamic type checking.
    ///
    /// Returns the storable [`TypedCallInstId<Ret, B>`](crate::TypedCallInstId);
    /// view it to reach [`TypedCallInst::result`](crate::TypedCallInst::result).
    pub fn call<Ret, Params, A, Callee, Name>(
        &self,
        callee: Callee,
        args: A,
        name: Name,
    ) -> IrResult<TypedCallInstId<Ret, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        A: CallArgs<'ctx, Params, B>,
        Callee: IntoTypedCallee<'ctx, Ret, Params, B>,
        Name: AsRef<str>,
    {
        let f = callee.into_typed_callee(self.mutable_ref())?.as_function();
        let arg_ids = args
            .lower(self.mutable_ref(), CrateOnly(()))?
            .for_call(self.module, || f.signature())?;
        let payload = PreparedCall::plain_typed(
            f.slot_trusting_same_module(),
            f.signature().slot_trusting_same_module(),
            arg_ids,
            f.calling_conv(),
        );
        let inst =
            self.publish_instruction(f.return_type().slot_trusting_same_module(), payload, name)?;
        Ok(TypedCallInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Typed flat call with explicit call-site configuration
    /// (calling convention / attributes), otherwise identical to
    /// [`Self::call`].
    pub fn call_with_config<Ret, Params, A, Callee>(
        &self,
        callee: Callee,
        args: A,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<TypedCallInstId<Ret, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        A: CallArgs<'ctx, Params, B>,
        Callee: IntoTypedCallee<'ctx, Ret, Params, B>,
    {
        let f = callee.into_typed_callee(self.mutable_ref())?.as_function();
        if let Some(spelled) = config.call_site_fn_ty() {
            f.signature()
                .as_type()
                .read_only()
                .require_match(spelled.as_type())?;
        }
        let arg_ids = args
            .lower(self.mutable_ref(), CrateOnly(()))?
            .for_call(self.module, || f.signature())?;
        let (name, parts) = config.into_parts(self.module)?;
        let payload = PreparedCall::call(
            f.slot_trusting_same_module(),
            f.signature().slot_trusting_same_module(),
            arg_ids.into_slots(),
            TailCallKind::None,
            FastMathFlags::empty(),
            parts,
        )?;
        let inst =
            self.publish_instruction(f.return_type().slot_trusting_same_module(), payload, name)?;
        Ok(TypedCallInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Typed chainable call builder: same schema guarantees as
    /// [`Self::call`], with `tail()` / `must_tail()` / `no_tail()`
    /// / `calling_conv(cc)` / `call_attributes(attrs)` / `name(n)`
    /// accumulated before `.build()` emits the call.
    pub fn typed_call_builder<Ret, Params, A, Callee>(
        &self,
        callee: Callee,
        args: A,
    ) -> TypedCallBuilder<'_, 'm, 'ctx, B, F, S, R, Ret, Params, A>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        A: CallArgs<'ctx, Params, B>,
        Callee: IntoTypedCallee<'ctx, Ret, Params, B>,
    {
        TypedCallBuilder {
            parent: self,
            callee: callee.into_typed_callee(self.mutable_ref()),
            args,
            tail_kind: TailCallKind::None,
            calling_conv: None,
            attrs: CallAttributeData::default(),
            operand_bundles: Vec::new(),
            name: String::new(),
        }
    }

    /// TYPED varargs call: the fixed-prefix arguments are schema-typed
    /// through `Params` exactly like [`Self::call`]; the trailing
    /// `varargs` are erased [`IntoErasedValue`] operands, matching LLVM's own
    /// variadic-argument contract (the `...` tail carries no static
    /// type checking — only the fixed prefix does). Mirrors
    /// `IRBuilder::CreateCall` against a variadic `FunctionCallee`.
    pub fn varargs_call<Ret, Params, A, I, V, Callee, Name>(
        &self,
        callee: Callee,
        fixed_args: A,
        varargs: I,
        name: Name,
    ) -> IrResult<TypedCallInstId<Ret, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        A: CallArgs<'ctx, Params, B>,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Callee: IntoVarArgsCallee<'ctx, Ret, Params, B>,
        Name: AsRef<str>,
    {
        let f = callee
            .into_varargs_callee(self.mutable_ref())?
            .as_function();
        let mut arg_ids: Vec<ValueSlot> = fixed_args
            .lower(self.mutable_ref(), CrateOnly(()))?
            .for_call(self.module, || f.signature())?
            .into_slots()
            .into_vec();
        for v in varargs {
            arg_ids.push(
                v.into_erased_value(self.mutable_ref())?
                    .slot_trusting_same_module(),
            );
        }
        let payload = PreparedCall::call(
            f.slot_trusting_same_module(),
            f.signature().slot_trusting_same_module(),
            arg_ids,
            TailCallKind::None,
            FastMathFlags::empty(),
            CallSiteParts::plain(f.calling_conv()),
        )?;
        let inst =
            self.publish_instruction(f.return_type().slot_trusting_same_module(), payload, name)?;
        Ok(TypedCallInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Flat call form: pass a [`FunctionValue`] callee, an iterable of
    /// pre-widened arguments (each one already a [`Value<'ctx, B>`]), and
    /// a name. Mirrors the simple shape of `IRBuilder::CreateCall`.
    /// Use [`Self::call_builder`] for mixed-arg-type construction.
    ///
    /// Returns the storable [`CallInstId<R2, B>`](crate::CallInstId); view it
    /// to reach the marker-gated `return_int_value` / `return_float_value` /
    /// `return_pointer_value` accessors.
    pub fn call_dyn<R2, I, V, Callee, Name>(
        &self,
        callee: Callee,
        args: I,
        name: Name,
    ) -> IrResult<CallInstId<R2, B>>
    where
        Name: AsRef<str>,
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Callee: IntoCallee<'ctx, R2, B>,
    {
        let callee = callee.into_callee(self.mutable_ref())?;
        let mut builder = self.call_builder(callee).name(name.as_ref());
        for arg in args {
            builder = builder.arg(arg);
        }
        builder.build()
    }

    /// Resolve a descriptor during emission, using `address_space` for a fresh
    /// declaration. A matching existing declaration keeps its address space.
    /// A conflicting declaration of a different type is renamed according
    /// to [`Globals::get_or_insert_intrinsic_declaration`].
    pub fn declare_intrinsic_in<C: Capability>(
        &mut self,
        descriptor: &IntrinsicDescriptor<'ctx, B, C>,
        address_space: crate::AddressSpace,
    ) -> IrResult<crate::FunctionId<Dyn, B>>
    where
        S: InsertionPlace,
    {
        Globals::from_builder(self)
            .intrinsic_declaration_in(descriptor, address_space)
            .map(|function| function.id())
    }

    /// Flat descriptor-backed intrinsic-call form.
    ///
    /// As in `IRBuilderBase::CreateIntrinsic`, resolving the declaration
    /// precedes building the call. A later call error leaves the declaration.
    pub fn intrinsic_call<Name, C: Capability>(
        &mut self,
        descriptor: &IntrinsicDescriptor<'ctx, B, C>,
        args: &[Value<'ctx, B>],
        name: Name,
    ) -> IrResult<IntrinsicInstId<Dyn, B>>
    where
        S: InsertionPlace,
        Name: AsRef<str>,
    {
        let mut builder = self.intrinsic_call_builder(descriptor)?.name(name.as_ref());
        for arg in args.iter().copied() {
            builder = builder.arg(arg);
        }
        builder.build()
    }

    /// Builder-pattern descriptor-backed intrinsic-call construction.
    pub fn intrinsic_call_builder<C: Capability>(
        &mut self,
        descriptor: &IntrinsicDescriptor<'ctx, B, C>,
    ) -> IrResult<IntrinsicCallBuilder<'_, 'm, 'ctx, B, F, S, R>>
    where
        S: InsertionPlace,
    {
        let space = self
            .mutable_ref()
            .module()
            .data_layout()
            .program_addr_space();
        let callee = Globals::from_builder(self).intrinsic_declaration_in(descriptor, space)?;
        let mut inner = self.call_builder(callee);
        inner.intrinsic_descriptor = Some(descriptor.read_only());
        Ok(IntrinsicCallBuilder { inner })
    }

    /// Flat ID/name intrinsic-call form for typed convenience wrappers.
    pub fn intrinsic_call_by_id<I, V, IntrinsicName, ResultName>(
        &mut self,
        id: IntrinsicId,
        intrinsic_name: IntrinsicName,
        args: I,
        result_name: ResultName,
    ) -> IrResult<IntrinsicInstId<Dyn, B>>
    where
        S: InsertionPlace,
        IntrinsicName: AsRef<str>,
        ResultName: AsRef<str>,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
    {
        let mut builder = self
            .intrinsic_call_builder_by_id(id, intrinsic_name)?
            .name(result_name.as_ref());
        for arg in args {
            builder = builder.arg(arg);
        }
        builder.build()
    }

    /// Builder-pattern ID/name intrinsic-call construction for typed
    /// convenience wrappers.
    pub fn intrinsic_call_builder_by_id<Name>(
        &mut self,
        id: IntrinsicId,
        intrinsic_name: Name,
    ) -> IrResult<IntrinsicCallBuilder<'_, 'm, 'ctx, B, F, S, R>>
    where
        S: InsertionPlace,
        Name: AsRef<str>,
    {
        let callee = self.intrinsic_callee_by_id(id, intrinsic_name)?;
        let descriptor =
            callee
                .intrinsic_descriptor()
                .ok_or_else(|| IrError::IntrinsicSignatureMismatch {
                    name: callee.name().unwrap_or_default(),
                })?;
        self.intrinsic_call_builder(&descriptor)
    }

    /// A private, constant, NUL-terminated `[N x i8]` global holding `text`,
    /// in `address_space`. Mirrors `IRBuilderBase::CreateGlobalString`, whose
    /// `AddressSpace` defaults to 0 rather than to the data layout's: the
    /// global is `unnamed_addr` and aligned as the layout prefers `i8`.
    ///
    /// # Errors
    ///
    /// [`IrError::DuplicateGlobalName`] if the name is taken.
    pub fn global_string<Text, Name>(
        &mut self,
        text: Text,
        name: Name,
        address_space: crate::AddressSpace,
    ) -> IrResult<crate::GlobalId<B>>
    where
        Text: AsRef<[u8]>,
        Name: Into<String>,
        S: InsertionPlace,
    {
        let text = text.as_ref();
        let name = name.into();
        Globals::from_builder(self).check_before_materialization(&name)?;
        let module = self.mutable_ref();
        let i8_ty = module.i8_type();
        let bytes: Vec<_> = text
            .iter()
            .chain(core::iter::once(&0_u8))
            .map(|byte| i8_ty.const_int(*byte).as_constant())
            .collect();
        let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let constant = crate::ArrayType::of(i8_ty, len)
            .fold_array(ConstantPublication::from_folder(self.fold_writer()), bytes)?
            .as_constant();
        // `i8` is sized by construction: its preferred alignment, through the
        // witness every default alignment takes.
        let align = self.default_pref_align(SizedType::from(i8_ty));
        Globals::from_builder(self)
            .global_builder(name, constant.ty())
            .constant()
            .initializer(constant)
            .linkage(crate::Linkage::Private)
            .unnamed_addr(crate::UnnamedAddr::Global)
            .address_space(address_space)
            .align(align)
            .build()
    }

    /// A call to the intrinsic `id`, its overloads deduced from `return_type`
    /// and the types of `args`. Mirrors
    /// `IRBuilderBase::CreateIntrinsic(RetTy, ID, Args, FMFSource, Name)`.
    ///
    /// # Errors
    ///
    /// As [`Globals::get_or_insert_intrinsic_declaration_by_signature`], then as
    /// the call builder's `build`.
    pub fn intrinsic_call_by_signature<T, I, V, Name>(
        &mut self,
        return_type: T,
        id: IntrinsicId,
        args: I,
        name: Name,
    ) -> IrResult<IntrinsicInstId<Dyn, B>>
    where
        S: InsertionPlace,
        T: IrType<'ctx, B>,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Name: AsRef<str>,
    {
        let module = self.mutable_ref();
        let args = args
            .into_iter()
            .map(|arg| arg.into_erased_value(module))
            .collect::<IrResult<Vec<_>>>()?;
        let callee = Globals::from_builder(self).intrinsic_by_signature(
            id,
            return_type,
            args.iter().map(|arg| arg.ty()),
        )?;
        let descriptor =
            callee
                .intrinsic_descriptor()
                .ok_or_else(|| IrError::IntrinsicSignatureMismatch {
                    name: callee.name().unwrap_or_default(),
                })?;
        self.intrinsic_call(&descriptor, &args, name)
    }

    fn intrinsic_callee_by_id<Name>(
        &mut self,
        id: IntrinsicId,
        intrinsic_name: Name,
    ) -> IrResult<FunctionValue<'ctx, Dyn, B>>
    where
        S: InsertionPlace,
        Name: AsRef<str>,
    {
        let name = intrinsic_name.as_ref();
        if IntrinsicId::lookup(name) != Some(id) {
            return Err(IrError::IntrinsicSignatureMismatch {
                name: name.to_owned(),
            });
        }
        let module = self.mutable_ref();
        let descriptor = crate::intrinsics::descriptor_for_name(module, id, name)?;
        let space = module.module().data_layout().program_addr_space();
        Globals::from_builder(self).intrinsic_declaration_in(&descriptor, space)
    }

    /// Builder-pattern call construction. Returns a
    /// [`CallBuilder`] that accumulates per-arg / flag state via
    /// chainable methods, then emits the call on `.build()`. Each
    /// `.arg()` call is statically dispatched (no `dyn`); arg types
    /// can vary across calls.
    pub fn call_builder<R2: ReturnMarker, C: Capability>(
        &self,
        callee: FunctionValue<'ctx, R2, B, C>,
    ) -> CallBuilder<'_, 'm, 'ctx, B, F, S, R, R2> {
        let callee = callee.read_only();
        CallBuilder {
            parent: self,
            callee: callee.as_erased(),
            fn_ty: callee.signature(),
            return_ty: callee.return_type(),
            args: Vec::new(),
            calling_conv: callee.calling_conv(),
            tail_kind: TailCallKind::None,
            attrs: CallAttributeData::default(),
            operand_bundles: Vec::new(),
            name: String::new(),
            intrinsic_descriptor: None,
            arg_error: None,
            _rp: PhantomData,
            _rc: PhantomData,
        }
    }

    /// ERASED call — the primitive every other `call` form is a special case
    /// of. Mirrors `IRBuilder::CreateCall(FunctionType *FTy, Value *Callee,
    /// ArrayRef<Value *> Args, ArrayRef<OperandBundleDef> OpBundles, const
    /// Twine &Name)` and the `CallInst::Create(Ty, Callee, Args, BundleList)`
    /// it wraps: the callee is a bare [`Value`] and the call site carries its
    /// own [`FunctionType`], exactly as `CallBase` does.
    ///
    /// This is the third tier of the suffix vocabulary. The callee is already
    /// erased when it arrives — spell the widen at the call site with
    /// `as_erased()` — so a named function, an [`InlineAsm`] and a computed
    /// function pointer all reach the same construction, which is what
    /// `LLParser::parseCall` does after `convertValIDToValue` collapses its
    /// switch to one `Value *`.
    ///
    /// `tail_call_kind` is `CallInst::setTailCallKind`, which
    /// `LLParser::parseCall` calls unconditionally on the instruction it just
    /// built. It is a parameter rather than a [`CallSiteConfig`] field because
    /// `invoke` and `callbr` share that config and LLVM has no tail form for
    /// either, so a config field would be an option those builders accept and
    /// ignore. `fmf` is `CallInst::setFastMathFlags`, a parameter for the same
    /// reason — an `invoke` or `callbr` is never an `FPMathOperator` — and
    /// refused with [`BuilderError::CallFastMathNotFloatingPoint`] when non-empty on a call
    /// whose return type is not floating-point, where upstream asserts. The
    /// refusal carries `LLParser::parseCall`'s sentence for the same fault.
    ///
    /// `fn_ty` is the call site's function type; a
    /// [`CallSiteConfig::call_site_type`] override still wins over it, per
    /// `resolve_erased_call_site_type`, so the field is never
    /// silently ignored here. The caller picks the return marker `R2` to match
    /// the resolved return type; a mismatch fails with
    /// [`IrError::ReturnTypeMismatch`], the same gate
    /// [`indirect_call_dyn`](Self::indirect_call_dyn) applies.
    ///
    /// Arguments are checked against `fn_ty` by `validate_call_site_args`; the
    /// *callee pointer's* real pointee type is an indirect-call trust boundary
    /// LLVM does not statically check either.
    ///
    /// `CallBuilder`'s `validate_intrinsic_descriptor_args` has no counterpart
    /// here, and needs none: that check is a no-op unless the builder carries
    /// an intrinsic descriptor, and this entry point has no way to set one. A
    /// future caller that wants a descriptor on an erased call site must bring
    /// the check with it.
    pub fn call_erased<R2, I, V>(
        &self,
        fn_ty: FunctionType<'ctx, B, impl Capability>,
        callee: Value<'ctx, B>,
        args: I,
        tail_call_kind: TailCallKind,
        fmf: FastMathFlags,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<CallInstId<R2, B>>
    where
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
    {
        let ErasedCallOperands {
            fn_ty,
            return_ty,
            callee,
            args: arg_ids,
        } = admit_erased_call_operands::<R2, B, I, V>(
            self.mutable_ref(),
            fn_ty,
            callee,
            args,
            &config,
        )?;
        // `CallInst::setFastMathFlags` asserts `isa<FPMathOperator>(this)`,
        // whose `Call` arm is `isSupportedFloatingPointType(getType())`.
        // `LLParser::parseCall` asks the same question before it sets the
        // flags and refuses with the sentence below, which this refusal
        // carries verbatim so the parser and the builder cannot disagree.
        if !fmf.is_empty()
            && !crate::operator::is_supported_floating_point_type(fn_ty.return_type())
        {
            return Err(BuilderError::CallFastMathNotFloatingPoint.into());
        }
        // `CallInst::Create` then `setTailCallKind` / `setCallingConv` /
        // `setFastMathFlags` / `setAttributes`: llvmkit's payload constructor
        // takes all five at once, so the five upstream statements land as one.
        let (name, parts) = config.into_parts(self.module)?;
        let payload = PreparedCall::call(
            callee,
            fn_ty.slot_trusting_same_module(),
            arg_ids.into_boxed_slice(),
            tail_call_kind,
            fmf,
            parts,
        )?;
        let inst = self.publish_instruction(return_ty, payload, name)?;
        Ok(CallInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Indirect call through an opaque pointer. Build the function type from
    /// `Sig` and check its arity, return schema and concrete return marker before
    /// emitting the instruction. As in `IRBuilder::CreateCall(FunctionType*,
    /// Value* callee, args)`, the actual pointee type is the caller's contract.
    ///
    /// Spell as `b.indirect_call::<fn(i32) -> i32, _, _, _>(fp, (x,), "r")?`.
    pub fn indirect_call<Sig, A, Callee, Name>(
        &self,
        callee: Callee,
        args: A,
        name: Name,
    ) -> IrResult<TypedCallInstId<Sig::Ret, B>>
    where
        Sig: FunctionSignature,
        A: CallArgs<'ctx, Sig::Params, B>,
        Name: AsRef<str>,
        Callee: IntoPointerValue<'ctx, B>,
    {
        let callee = callee.into_pointer_value(self.mutable_ref())?;
        let module = self.mutable_ref();
        let plan = |arguments| {
            crate::function_signature::plan_signature_with_arguments::<Sig::Ret, Sig::Params, B>(
                module.read_only(),
                self.publication_authority(),
                SignatureTarget::PublishValue,
                arguments,
            )
        };
        let changes_schema = plan(None)?;
        // Lowered before the mint: a refused argument mints no part of `Sig`.
        let args = args.lower(module, CrateOnly(()))?;
        let name = name.as_ref();
        // Both argument lowering and name conversion can reenter this
        // builder. Check remaining capacity and the name before a mint.
        if changes_schema
            && plan(args.check_types.then_some(&args))?
            && !<Sig::Ret as FunctionReturn>::Marker::is_void()
        {
            self.preflight_schema_result_name(name)?;
        }
        let mut types = crate::SignatureTypes::new(module, self.publication_authority())?;
        let ret = <Sig::Ret as FunctionReturn>::ir_type(&mut types)?;
        let params = <Sig::Params as FunctionParamList>::ir_types(&mut types)?;
        let fn_ty = self.schema_view().function_type(ret, params)?;
        let arg_ids = args.for_call(self.module, || fn_ty)?;
        crate::function_signature::check_schema::<Sig::Ret, Sig::Params, _>(fn_ty)?;
        crate::function::require_return_marker::<<Sig::Ret as FunctionReturn>::Marker, _>(
            fn_ty.return_type(),
        )?;
        let callee_v = IsValue::as_erased(callee);
        let payload = PreparedCall::plain_typed(
            callee_v.slot_trusting_same_module(),
            fn_ty.slot_trusting_same_module(),
            arg_ids,
            crate::CallingConv::C,
        );
        let inst = self.publish_instruction(
            fn_ty.return_type().slot_trusting_same_module(),
            payload,
            name,
        )?;
        Ok(TypedCallInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Produce an indirect `call` through a function-pointer **value** (not a
    /// named `@function`), with the callee's function type given explicitly.
    /// Mirrors `IRBuilder::CreateCall(FunctionType*, Value* callee, args)` — the
    /// opaque-pointer form where the pointee type is supplied separately. Used
    /// to lower a computed code pointer (`call rax`, a vtable slot) to a real
    /// indirect call rather than routing through a named dispatcher.
    ///
    /// `fn_ty` is the callee's signature; `callee` is the function pointer; the
    /// caller picks the return marker `R2` to match `fn_ty`'s return type.
    ///
    /// Forwards to [`call_erased`](Self::call_erased) with a default
    /// [`CallSiteConfig`]: no calling convention, no tail-call kind, no
    /// fast-math flags, no attributes and no operand bundles. Reach for
    /// `call_erased` directly when the call site carries any of those.
    pub fn indirect_call_dyn<R2, I, V, Callee, Name>(
        &self,
        fn_ty: FunctionType<'ctx, B, impl Capability>,
        callee: Callee,
        args: I,
        name: Name,
    ) -> IrResult<CallInstId<R2, B>>
    where
        Name: AsRef<str>,
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Callee: IntoPointerValue<'ctx, B>,
    {
        let callee = callee.into_pointer_value(self.mutable_ref())?;
        self.call_erased(
            fn_ty,
            IsValue::as_erased(callee),
            args,
            TailCallKind::None,
            FastMathFlags::empty(),
            CallSiteConfig::new(name.as_ref()),
        )
    }

    /// Produce a `call` whose callee is an inline-assembly value. Mirrors
    /// `IRBuilder::CreateCall(InlineAsm*, args)` — the asm carries its own
    /// function type, so the call's return / argument shape comes from
    /// [`InlineAsm::function_type`](InlineAsm). The
    /// result prints as the `asm` form, e.g.
    /// `call i64 asm sideeffect "...", "=r,r,r"(i64 %a, i64 %b)`, instead
    /// of an `@name` operand.
    ///
    /// The caller picks the return marker `R2` to match the asm's wrapped
    /// return type; a mismatch fails with
    /// [`IrError::ReturnTypeMismatch`]. The calling convention is `C`,
    /// matching what LLVM emits for an inline-asm call.
    ///
    /// Forwards to [`call_erased`](Self::call_erased) with a default
    /// [`CallSiteConfig`]: no tail-call kind, no fast-math flags, no attributes
    /// and no operand bundles, and the `C` convention `CallSiteConfig::new`
    /// seeds. Reach for `call_erased` directly when the call site carries any
    /// of those.
    pub fn inline_asm_call<R2, I, V, Name>(
        &self,
        asm: InlineAsm<'ctx, B>,
        args: I,
        name: Name,
    ) -> IrResult<CallInstId<R2, B>>
    where
        Name: AsRef<str>,
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
    {
        let fn_ty = asm.function_type();
        self.call_erased(
            fn_ty,
            asm.as_erased(),
            args,
            TailCallKind::None,
            FastMathFlags::empty(),
            CallSiteConfig::new(name.as_ref()),
        )
    }

    // ---- GEP ----

    /// Produce `getelementptr <source-ty>, ptr <ptr>, <indices>`.
    /// Mirrors `IRBuilder::CreateGEP`.
    pub fn gep<T, P, I, V, Name>(
        &self,
        source_ty: T,
        ptr: P,
        indices: I,
        name: Name,
    ) -> IrResult<PointerValueId<P::Space, B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
        I: IntoIterator<Item = V>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        self.gep_inner(source_ty, ptr, indices, GepNoWrapFlags::empty(), name)
    }

    /// Produce `getelementptr inbounds <source-ty>, ptr <ptr>,
    /// <indices>`. Mirrors `IRBuilder::CreateInBoundsGEP`.
    pub fn inbounds_gep<T, P, I, V, Name>(
        &self,
        source_ty: T,
        ptr: P,
        indices: I,
        name: Name,
    ) -> IrResult<PointerValueId<P::Space, B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
        I: IntoIterator<Item = V>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        self.gep_inner(source_ty, ptr, indices, GepNoWrapFlags::inbounds(), name)
    }

    /// Produce `getelementptr inbounds nuw <struct-ty>, ptr <ptr>,
    /// i32 0, i32 <field-idx>`. Mirrors `IRBuilder::CreateStructGEP`
    /// (`IRBuilder.h`), which passes `GEPNoWrapFlags::inBounds() |
    /// GEPNoWrapFlags::noUnsignedWrap()` -- a struct-field offset can
    /// never wrap the pointer's index-width arithmetic, so upstream
    /// asserts `nuw` in addition to `inbounds`.
    pub fn struct_gep<P, Name>(
        &self,
        struct_ty: StructType<'ctx, StructBodyDyn, B, impl Capability>,
        ptr: P,
        idx: u32,
        name: Name,
    ) -> IrResult<PointerValueId<P::Space, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        let i32_ty = self.mutable_ref().i32_type();
        let zero = i32_ty.const_zero().as_dyn();
        let idx_val = i32_ty
            .const_int(
                i32::try_from(idx)
                    .map_err(|_| BuilderError::StructFieldIndexTooWide { index: idx })?,
            )
            .as_dyn();
        self.gep_inner(
            struct_ty,
            ptr,
            [zero, idx_val],
            GepNoWrapFlags::inbounds() | GepNoWrapFlags::NUW,
            name,
        )
    }

    /// Emit a GEP for a selected field. The selector establishes the
    /// ordinal and field schema. The emitted GEP has no no-wrap flags.
    /// Schema-preserving folds use llvmkit's sealed [`TrustedFolder`]
    /// contract. Use [`Self::gep_with_flags`] for a custom raw-pointer fold.
    pub fn field_gep<Schema, A, const I: u32, Name>(
        &self,
        ptr: impl IntoAccessPointer<'ctx, Schema, B, Space = A>,
        field: FieldSelector<Schema, I>,
        name: Name,
    ) -> IrResult<TypedPointerValue<'ctx, FieldOf<Schema, I>, A, B>>
    where
        Schema: StructSchema,
        A: crate::AddrSpace,
        Schema::Fields: StructFieldAt<I>,
        Name: AsRef<str>,
        F: TrustedFolder<'ctx, B>,
    {
        self.field_gep_with_flags(ptr, field, GepNoWrapFlags::empty(), name)
    }

    /// Emit a GEP for a selected field with the caller's no-wrap promises.
    pub fn field_gep_with_flags<Schema, A, const I: u32, Name>(
        &self,
        ptr: impl IntoAccessPointer<'ctx, Schema, B, Space = A>,
        field: FieldSelector<Schema, I>,
        flags: GepNoWrapFlags,
        name: Name,
    ) -> IrResult<TypedPointerValue<'ctx, FieldOf<Schema, I>, A, B>>
    where
        Schema: StructSchema,
        A: crate::AddrSpace,
        Schema::Fields: StructFieldAt<I>,
        Name: AsRef<str>,
        F: TrustedFolder<'ctx, B>,
    {
        let address = ptr.admit_pointer(self.mutable_ref(), CrateOnly(()))?;
        let (source, name) =
            self.gep_source_type::<Schema, _>(address.access, &[address.ptr.as_erased()], &name)?;
        let access = field.project(source);
        let indices = field_gep_indices(self.mutable_ref(), field.index());
        let ptr = self.emit_scalar_gep(source, access, address.ptr, &indices, flags, name)?;
        Ok(TypedPointerValue::new_admitted(ptr, access))
    }

    /// Emit a sequential GEP that preserves the access schema.
    pub fn element_gep<T, A, W, Idx, Name>(
        &self,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
        index: Idx,
        name: Name,
    ) -> IrResult<TypedPointerValue<'ctx, T, A, B>>
    where
        T: IrField,
        A: crate::AddrSpace,
        W: IntWidth,
        Idx: IntoIntValue<'ctx, W, B>,
        Name: AsRef<str>,
        F: TrustedFolder<'ctx, B>,
    {
        self.schema_element_gep(ptr, index, GepNoWrapFlags::empty(), name)
    }

    /// Emit an `inbounds` sequential GEP that preserves the access schema.
    pub fn inbounds_element_gep<T, A, W, Idx, Name>(
        &self,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
        index: Idx,
        name: Name,
    ) -> IrResult<TypedPointerValue<'ctx, T, A, B>>
    where
        T: IrField,
        A: crate::AddrSpace,
        W: IntWidth,
        Idx: IntoIntValue<'ctx, W, B>,
        Name: AsRef<str>,
        F: TrustedFolder<'ctx, B>,
    {
        self.schema_element_gep(ptr, index, GepNoWrapFlags::inbounds(), name)
    }

    fn schema_element_gep<T: IrField, A: crate::AddrSpace, W: IntWidth>(
        &self,
        ptr: impl IntoAccessPointer<'ctx, T, B, Space = A>,
        index: impl IntoIntValue<'ctx, W, B>,
        flags: GepNoWrapFlags,
        name: impl AsRef<str>,
    ) -> IrResult<TypedPointerValue<'ctx, T, A, B>>
    where
        F: TrustedFolder<'ctx, B>,
    {
        let address = ptr.admit_pointer(self.mutable_ref(), CrateOnly(()))?;
        let index = index.into_int_value(self.mutable_ref())?.as_erased();
        let (source, name) =
            self.gep_source_type::<T, _>(address.access, &[address.ptr.as_erased(), index], &name)?;
        let ptr = self.emit_scalar_gep(source, source, address.ptr, &[index], flags, name)?;
        Ok(TypedPointerValue::new_admitted(ptr, source))
    }

    /// Step by the address's exact selected access type. Preserve that type,
    /// any nominal declaration and the address space on the resulting address.
    ///
    /// Uses the built-in folding contract and emits a plain GEP when the
    /// folder declines. Custom folders can use [`Self::gep_with_flags`].
    pub fn element_gep_dynamic_access<A: crate::AddrSpace, W: IntWidth>(
        &self,
        address: DynamicPointerValue<'ctx, A, B, impl Capability>,
        index: impl IntoIntValue<'ctx, W, B>,
        name: impl AsRef<str>,
    ) -> IrResult<DynamicPointerValue<'ctx, A, B>>
    where
        F: TrustedFolder<'ctx, B>,
    {
        self.element_gep_dynamic_access_with_flags(address, index, GepNoWrapFlags::empty(), name)
    }

    /// Step by the selected access type with the caller's no-wrap promises.
    ///
    /// Checks owner and liveness for the address and index and checks that
    /// the selected source type is sized and eligible for GEP. Folding and
    /// publication can report their own errors.
    pub fn element_gep_dynamic_access_with_flags<A: crate::AddrSpace, W: IntWidth>(
        &self,
        address: DynamicPointerValue<'ctx, A, B, impl Capability>,
        index: impl IntoIntValue<'ctx, W, B>,
        flags: GepNoWrapFlags,
        name: impl AsRef<str>,
    ) -> IrResult<DynamicPointerValue<'ctx, A, B>>
    where
        F: TrustedFolder<'ctx, B>,
    {
        let owner = self.mutable_ref();
        let ptr = address.erase_schema().into_pointer_value(owner)?;
        // The address and its selected type were admitted together.
        let source = Type::new(address.access_type().slot_trusting_same_module(), owner);
        Self::require_gep_source(source)?;
        let index = index.into_int_value(owner)?.as_erased();
        // GetIndexedType skips the first index. It strides source elements,
        // so the scalar integer lift suffices and the indexed type is source.
        let result = self.emit_scalar_gep(source, source, ptr, &[index], flags, name)?;
        Ok(DynamicPointerValue::new_admitted(
            result,
            source,
            address.nominal_schema(),
        ))
    }

    /// Index an explicitly selected LLVM source type and retain the exact
    /// physical access type at the end of the path. The result preserves the
    /// base pointer's address space, including its static marker.
    ///
    /// Pass a scalar pointer. For a schema-bearing address, explicitly
    /// project its pointer with [`TypedPointerValue::as_pointer_value`] or
    /// [`DynamicPointerValue::erase_schema`]. The new address describes the
    /// selected physical indexing interpretation. A registered nominal
    /// field schema comes from a field selector, independently of its
    /// physical LLVM type.
    ///
    /// A valid source and index path are required before consulting the
    /// trusted folder. A fold can return an existing value, which carries
    /// the same projected access type as an emitted GEP.
    pub fn gep_dynamic_access<T, P, I, V>(
        &self,
        source_ty: T,
        ptr: P,
        indices: I,
        flags: GepNoWrapFlags,
        name: impl AsRef<str>,
    ) -> IrResult<crate::DynamicPointerValueId<P::Space, B>>
    where
        T: IrType<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
        I: IntoIterator<Item = V>,
        V: IntoIntValue<'ctx, IntDyn, B>,
        F: TrustedFolder<'ctx, B>,
    {
        let source = self.admit_type(source_ty)?;
        Self::require_gep_source(source)?;
        let path = self.admit_scalar_gep(source, ptr, indices, flags)?;
        let projected = path.indexed_type;
        crate::type_components::require_component(crate::TypePosition::AccessSchema, projected)?;
        let result = self.emit_indexed_scalar_gep(path, name)?;
        Ok(DynamicPointerValue::new_admitted(result, projected, None).id())
    }

    fn require_gep_source(source: Type<'ctx, B>) -> IrResult<()> {
        SizedType::try_from(source)?;
        if source.is_struct() && source.is_scalable() {
            return Err(BuilderError::GepScalableStructSource.into());
        }
        Ok(())
    }

    /// `getelementptr` with explicit [`crate::GepNoWrapFlags`]. Use this
    /// when the parser has decoded `inbounds`, `nuw`, or `nusw` flags directly.
    /// Mirrors `IRBuilder::CreateGEP` with the full flags bitfield.
    pub fn gep_with_flags<T, P, I, V, Name>(
        &self,
        source_ty: T,
        ptr: P,
        indices: I,
        flags: GepNoWrapFlags,
        name: Name,
    ) -> IrResult<PointerValueId<P::Space, B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
        I: IntoIterator<Item = V>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        self.gep_inner(source_ty, ptr, indices, flags, name)
    }

    /// The IR result type of a GEP, following `getGEPReturnType`.
    fn gep_return_type(
        &self,
        pointer_ty: Type<'ctx, B>,
        base_lanes: Option<ElementCount>,
        result_lanes: Option<ElementCount>,
    ) -> Type<'ctx, B> {
        if let (None, Some(lanes)) = (base_lanes, result_lanes) {
            let id = self.module.context().vector_type_with_scalability(
                pointer_ty.slot_trusting_same_module(),
                lanes.known_min(),
                lanes.is_scalable(),
            );
            return Type::new(id, self.mutable_ref());
        }
        pointer_ty
    }

    /// `getelementptr FLAGS <source-ty>, <base>, <indices>` on erased
    /// operands -- the base may be a `ptr` **or** a `<N x ptr>`, and any index
    /// may be a scalar `iN` or an `<N x iM>`.
    ///
    /// The erased counterpart of [`Self::gep_with_flags`], which pins the base
    /// through the scalar-only `IntoPointerValue` and each index through
    /// `IntoIntValue<'ctx, IntDyn, B>`: a `<N x ptr>` is no
    /// [`crate::PointerValue`] and a `<N x iM>` is no [`crate::IntValue`], so
    /// a vector `getelementptr` can use neither half -- the same split
    /// [`Self::int_binop_erased`] and [`Self::int_cmp_erased`] already make.
    /// Upstream needs no split because `LLParser::parseGetElementPtr` hands
    /// its operands straight to `GetElementPtrInst::Create`.
    ///
    /// The result type is `GetElementPtrInst::getGEPReturnType`
    /// (`IR/Instructions.h`), ported in `Self::gep_return_type`: a vector base
    /// gives the result the base's own type, otherwise the first vector index
    /// lends its element count to the scalar pointer type, otherwise the
    /// result is that scalar pointer type.
    ///
    /// Admit the pointer and integer operand categories and the indexing
    /// path. Successful construction establishes the operand categories
    /// used by [`crate::GepInst`]. The full source-type and vector lane
    /// rules still apply when verifying the instruction.
    ///
    /// Returns the erased [`ValueId`] rather than a [`crate::PointerValueId`]
    /// because the result may be a `<N x ptr>`, which is not a pointer type.
    pub fn gep_erased<T, P, I, V, Name>(
        &self,
        source_ty: T,
        ptr: P,
        indices: I,
        flags: GepNoWrapFlags,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        T: IrType<'ctx, B>,
        P: IntoErasedValue<'ctx, B>,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
    {
        let source_ty = self.admit_type(source_ty)?;
        let ptr_value = ptr.into_erased_value(self.mutable_ref())?;
        GepPointer::try_from(ptr_value)?;
        let index_values = indices
            .into_iter()
            .map(|index| {
                let value = index.into_erased_value(self.mutable_ref())?;
                GepIndex::try_from(value)?;
                Ok(value)
            })
            .collect::<IrResult<Vec<_>>>()?;
        let path = self.admit_gep_path(source_ty, ptr_value, index_values, flags)?;
        self.emit_raw_gep(path, name).map(Value::id)
    }

    /// Emit or fold a GEP whose operand categories are already established.
    /// Admit the source and operands against this owner and walk the
    /// indexing path. The result ID may name a vector of pointers.
    pub fn gep_with_indices(
        &self,
        source_ty: impl IrType<'ctx, B>,
        ptr: GepPointer<'ctx, B, impl Capability>,
        indices: impl IntoIterator<Item = GepIndex<'ctx, B, impl Capability>>,
        flags: GepNoWrapFlags,
        name: impl AsRef<str>,
    ) -> IrResult<GepPointerId<B>> {
        let source = self.admit_type(source_ty)?;
        let path = self.admit_classified_gep(source, ptr, indices, flags)?;
        let result = self.emit_raw_gep(path, name)?;
        Ok(GepPointer::from_admitted_pointer(result).id())
    }

    /// Emit or fold a GEP, retaining its exact physical access type.
    ///
    /// The selected source type must be eligible for GEP and the indices
    /// must select a valid access type. Vector base and index operands must
    /// agree on the exact element count, including scalability. The result
    /// retains that count and the base address space.
    ///
    /// A trusted folder may return an existing value with the same address
    /// type. The result still carries the selected access type; no nominal
    /// schema or object bounds are inferred from the physical indexing path.
    pub fn gep_access_with_indices(
        &self,
        source_ty: impl IrType<'ctx, B>,
        ptr: GepPointer<'ctx, B, impl Capability>,
        indices: impl IntoIterator<Item = GepIndex<'ctx, B, impl Capability>>,
        flags: GepNoWrapFlags,
        name: impl AsRef<str>,
    ) -> IrResult<crate::GepAccessId<B>>
    where
        F: TrustedFolder<'ctx, B>,
    {
        let source = self.admit_type(source_ty)?;
        Self::require_gep_source(source)?;
        let path = self.admit_classified_gep(source, ptr, indices, flags)?;
        let projected = path.indexed_type;
        crate::type_components::require_component(crate::TypePosition::AccessSchema, projected)?;
        let base_ty = path.base.ty();
        let base_lanes = base_ty.data().element_count();
        let lanes = crate::constants::gep_lane_count(
            base_lanes,
            path.indices
                .iter()
                .map(|index| index.ty().data().element_count()),
        )
        .map_err(|_| BuilderError::GepVectorWidthMismatch)?;
        let result_ty = self.gep_return_type(base_ty, base_lanes, lanes);
        let result = self.emit_admitted_gep(path, result_ty, name)?;
        Ok(match GepPointer::from_admitted_pointer(result) {
            GepPointer::Scalar(pointer) => crate::GepAccessId::Scalar(
                DynamicPointerValue::new_admitted(pointer, projected, None).id(),
            ),
            GepPointer::Vector(pointers) => crate::GepAccessId::Vector(
                crate::DynamicVectorPointerValue::new_admitted(pointers, projected).id(),
            ),
        })
    }

    fn admit_classified_gep(
        &self,
        source: Type<'ctx, B>,
        ptr: GepPointer<'ctx, B, impl Capability>,
        indices: impl IntoIterator<Item = GepIndex<'ctx, B, impl Capability>>,
        flags: GepNoWrapFlags,
    ) -> IrResult<AdmittedGep<'ctx, B>> {
        let owner = self.mutable_ref();
        let base = ptr.as_erased().admitted_at(owner)?;
        let indices = indices
            .into_iter()
            .map(|index| index.as_erased().admitted_at(owner))
            .collect::<IrResult<Vec<_>>>()?;
        self.admit_gep_path(source, base, indices, flags)
    }

    fn admit_gep_path<Base>(
        &self,
        source: Type<'ctx, B>,
        base: Base,
        indices: Vec<Value<'ctx, B>>,
        flags: GepNoWrapFlags,
    ) -> IrResult<AdmittedGep<'ctx, B, Base>> {
        let indexed_type = crate::constants::gep_indexed_type(
            self.module,
            source.slot_trusting_same_module(),
            indices
                .iter()
                .map(|value| value.slot_trusting_same_module()),
        )
        .ok_or(IrError::GepInvalidIndices)?;
        Ok(AdmittedGep {
            source,
            indexed_type: Type::new(indexed_type, self.mutable_ref()),
            base,
            indices,
            flags,
        })
    }

    fn emit_raw_gep(
        &self,
        path: AdmittedGep<'ctx, B>,
        name: impl AsRef<str>,
    ) -> IrResult<Value<'ctx, B>> {
        let base_ty = path.base.ty();
        // Preserve the verifier-staged entry point's precedence: the base
        // determines the result count if vector, otherwise the first
        // vector index. Verification checks agreement among all operands.
        let base_lanes = base_ty.data().element_count();
        let lanes = base_lanes.or_else(|| {
            path.indices
                .iter()
                .find_map(|index| index.ty().data().element_count())
        });
        let result_ty = self.gep_return_type(base_ty, base_lanes, lanes);
        self.emit_admitted_gep(path, result_ty, name)
    }

    fn emit_admitted_gep(
        &self,
        path: AdmittedGep<'ctx, B>,
        result_ty: Type<'ctx, B>,
        name: impl AsRef<str>,
    ) -> IrResult<Value<'ctx, B>> {
        let AdmittedGep {
            source,
            indexed_type,
            base,
            indices,
            flags,
        } = path;
        let result_slot = result_ty.slot_trusting_same_module();
        if self.fold_operands_resolved(core::iter::once(base).chain(indices.iter().copied()))
            && let Some(folded) =
                self.folder
                    .fold_gep_dyn(self.fold_writer(), source, base, &indices, flags)?
        {
            return self.checked_folded_value(folded, result_slot);
        }
        let payload = GepInstData::new(
            source.slot_trusting_same_module(),
            indexed_type.slot_trusting_same_module(),
            base.slot_trusting_same_module(),
            indices
                .iter()
                .map(|value| value.slot_trusting_same_module()),
            flags,
        );
        let inst =
            self.publish_instruction(result_slot, InstructionKindData::Gep(payload), name)?;
        Ok(inst.to_erased())
    }

    fn gep_inner<T, P, I, V, N>(
        &self,
        source_ty: T,
        ptr: P,
        indices: I,
        flags: GepNoWrapFlags,
        name: N,
    ) -> IrResult<PointerValueId<P::Space, B>>
    where
        T: IrType<'ctx, B>,
        P: IntoPointerValue<'ctx, B>,
        I: IntoIterator<Item = V>,
        V: IntoIntValue<'ctx, IntDyn, B>,
        N: AsRef<str>,
    {
        let source = self.admit_type(source_ty)?;
        let path = self.admit_scalar_gep(source, ptr, indices, flags)?;
        self.emit_indexed_scalar_gep(path, name)
            .map(PointerValue::id)
    }

    fn admit_scalar_gep<P, I, V>(
        &self,
        source: Type<'ctx, B>,
        ptr: P,
        indices: I,
        flags: GepNoWrapFlags,
    ) -> IrResult<AdmittedScalarGep<'ctx, P::Space, B>>
    where
        P: IntoPointerValue<'ctx, B>,
        I: IntoIterator<Item = V>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        let owner = self.mutable_ref();
        let base = ptr.into_pointer_value(owner)?;
        let indices = indices
            .into_iter()
            .map(|index| index.into_int_value(owner).map(IntValue::as_erased))
            .collect::<IrResult<Vec<_>>>()?;
        self.admit_gep_path(source, base, indices, flags)
    }

    fn emit_indexed_scalar_gep<A: crate::AddrSpace>(
        &self,
        path: AdmittedScalarGep<'ctx, A, B>,
        name: impl AsRef<str>,
    ) -> IrResult<PointerValue<'ctx, A, B>> {
        self.emit_scalar_gep(
            path.source,
            path.indexed_type,
            path.base,
            &path.indices,
            path.flags,
            name,
        )
    }

    /// Publish or fold a structurally admitted scalar indexing operation.
    fn emit_scalar_gep<A: crate::AddrSpace>(
        &self,
        source_ty: Type<'ctx, B>,
        indexed_type: Type<'ctx, B>,
        ptr: PointerValue<'ctx, A, B>,
        indices: &[Value<'ctx, B>],
        flags: GepNoWrapFlags,
        name: impl AsRef<str>,
    ) -> IrResult<PointerValue<'ctx, A, B>> {
        // `GetElementPtrInst::getGEPReturnType`'s scalar branch, `return Ty` --
        // the result type is exactly the base pointer's type, so it lives in
        // the SAME address space as `ptr`, not always address space 0. The
        // routine's other two branches are statically unreachable here:
        // `IntoPointerValue` admits no `<N x ptr>` base and
        // `IntoIntValue<IntDyn>` no `<N x iM>` index. All three branches are
        // ported in `Self::gep_return_type`, which `Self::gep_erased` uses.
        let ptr_value = ptr.as_erased();
        let result_ptr_ty = ptr.ty();
        let result_ty = result_ptr_ty.as_type().slot_trusting_same_module();
        if self.fold_operands_resolved(core::iter::once(ptr_value).chain(indices.iter().copied()))
            && let Some(folded) = self.folder.fold_gep_dyn(
                self.fold_writer(),
                source_ty,
                ptr_value,
                indices,
                flags,
            )?
        {
            let folded = self.checked_folded_value(folded, result_ty)?;
            return Ok(PointerValue::from_value_unchecked(folded));
        }
        let payload = GepInstData::new(
            source_ty.slot_trusting_same_module(),
            indexed_type.slot_trusting_same_module(),
            ptr_value.slot_trusting_same_module(),
            indices
                .iter()
                .map(|index| index.slot_trusting_same_module()),
            flags,
        );
        self.append_ptr(result_ptr_ty, InstructionKindData::Gep(payload), name)
    }

    // ---- Floating-point casts ----

    /// Produce `fpext <value> to <dst>`. Compile-time check:
    /// `Dst: FloatWiderThan<Src>`. Mirrors `IRBuilder::CreateFPExt`.
    pub fn fp_ext<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, Dst, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: FloatKind,
        Dst: FloatKind + FloatWiderThan<Src>,
        V: IntoFloatValue<'ctx, Src, B>,
    {
        let value = value.into_float_value(self.mutable_ref())?;
        self.fp_cast(value, dst_ty, name, CastOpcode::FpExt)
            .map(|v| v.id())
    }

    /// Produce `fptrunc <value> to <dst>`. Compile-time check:
    /// `Src: FloatWiderThan<Dst>`. Mirrors `IRBuilder::CreateFPTrunc`.
    pub fn fp_trunc<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, Dst, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: FloatKind + FloatWiderThan<Dst>,
        Dst: FloatKind,
        V: IntoFloatValue<'ctx, Src, B>,
    {
        let value = value.into_float_value(self.mutable_ref())?;
        self.fp_cast(value, dst_ty, name, CastOpcode::FpTrunc)
            .map(|v| v.id())
    }

    /// Runtime-kind `fptrunc`. Mirrors [`Self::fp_trunc`] but
    /// accepts dynamically-typed operands so the parser can call it
    /// without static `FloatWiderThan` bounds.
    ///
    /// No compile-time width ordering check is performed; the LLVM
    /// verifier will reject `fptrunc` where `src` is not strictly wider
    /// than `dst`.
    pub fn fp_trunc_dyn<V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, FloatDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatValueId<FloatDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoFloatValue<'ctx, FloatDyn, B>,
    {
        self.fp_trunc_dyn_with_fmf(value, dst_ty, FastMathFlags::empty(), name)
    }

    /// [`Self::fp_trunc_dyn`] carrying fast-math flags.
    ///
    /// `fptrunc` and `fpext` are the two cast opcodes that are
    /// `FPMathOperator`s, which is why `LLParser::parseInstruction` eats
    /// flags for exactly those two keywords before dispatching to
    /// `parseCast`. No result-type guard is needed here: the destination is
    /// a [`FloatType`] by construction.
    ///
    /// Flags are lost if the cast folds to a constant, as upstream.
    pub fn fp_trunc_dyn_with_fmf<V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, FloatDyn, B, impl Capability>,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatValueId<FloatDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoFloatValue<'ctx, FloatDyn, B>,
    {
        let value = value.into_float_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let v = IsValue::as_erased(value);
        if let Some(folded) = self.fold_cast_dyn(CastOpcode::FpTrunc, v, dst_ty.as_type())? {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(FloatValue::<FloatDyn, B>::from_value_unchecked(folded).id());
        }
        let payload = CastOperation::FpTrunc(fmf).payload(v.slot_trusting_same_module());
        Ok(self
            .append_fp_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Runtime-kind `fpext`. Mirrors [`Self::fp_ext`] but accepts
    /// dynamically-typed operands so the parser can call it without
    /// static `FloatWiderThan` bounds.
    ///
    /// No compile-time width ordering check is performed; the LLVM
    /// verifier will reject `fpext` where `dst` is not strictly wider
    /// than `src`.
    pub fn fp_ext_dyn<V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, FloatDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatValueId<FloatDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoFloatValue<'ctx, FloatDyn, B>,
    {
        self.fp_ext_dyn_with_fmf(value, dst_ty, FastMathFlags::empty(), name)
    }

    /// [`Self::fp_ext_dyn`] carrying fast-math flags.
    ///
    /// `fptrunc` and `fpext` are the two cast opcodes that are
    /// `FPMathOperator`s, which is why `LLParser::parseInstruction` eats
    /// flags for exactly those two keywords before dispatching to
    /// `parseCast`. No result-type guard is needed here: the destination is
    /// a [`FloatType`] by construction.
    ///
    /// Flags are lost if the cast folds to a constant, as upstream.
    pub fn fp_ext_dyn_with_fmf<V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, FloatDyn, B, impl Capability>,
        fmf: FastMathFlags,
        name: Name,
    ) -> IrResult<FloatValueId<FloatDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoFloatValue<'ctx, FloatDyn, B>,
    {
        let value = value.into_float_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let v = IsValue::as_erased(value);
        if let Some(folded) = self.fold_cast_dyn(CastOpcode::FpExt, v, dst_ty.as_type())? {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(FloatValue::<FloatDyn, B>::from_value_unchecked(folded).id());
        }
        let payload = CastOperation::FpExt(fmf).payload(v.slot_trusting_same_module());
        Ok(self
            .append_fp_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Crate-internal helper for `fp_ext` / `fp_trunc`.
    fn fp_cast<Src, Dst, N>(
        &self,
        value: FloatValue<'ctx, Src, B>,
        dst_ty: FloatType<'ctx, Dst, B, impl Capability>,
        name: N,
        opcode: CastOpcode,
    ) -> IrResult<FloatValue<'ctx, Dst, B>>
    where
        Src: FloatKind,
        Dst: FloatKind,
        N: AsRef<str>,
    {
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v = IsValue::as_erased(value);
        if let Some(folded) = self.fold_cast_to_fp(opcode, v, dst_ty)? {
            return self.accept_folded_cast_fp(folded, dst_ty);
        }
        let payload = CastOpData::new(opcode, v.slot_trusting_same_module());
        self.append_fp_at(dst_ty, InstructionKindData::Cast(payload), name)
    }

    /// Produce `fptoui <value> to <dst>`. Mirrors
    /// `IRBuilder::CreateFPToUI`.
    pub fn fp_to_ui<K, W, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, W, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        W: IntWidth,
        V: IntoFloatValue<'ctx, K, B>,
    {
        let value = value.into_float_value(self.mutable_ref())?;
        self.fp_to_int(value, dst_ty, name, CastOpcode::FpToUi)
            .map(|v| v.id())
    }

    /// Produce `fptosi <value> to <dst>`. Mirrors
    /// `IRBuilder::CreateFPToSI`.
    pub fn fp_to_si<K, W, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, W, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        K: FloatKind,
        W: IntWidth,
        V: IntoFloatValue<'ctx, K, B>,
    {
        let value = value.into_float_value(self.mutable_ref())?;
        self.fp_to_int(value, dst_ty, name, CastOpcode::FpToSi)
            .map(|v| v.id())
    }

    fn fp_to_int<K, W, N>(
        &self,
        value: FloatValue<'ctx, K, B>,
        dst_ty: IntType<'ctx, W, B, impl Capability>,
        name: N,
        opcode: CastOpcode,
    ) -> IrResult<IntValue<'ctx, W, B>>
    where
        K: FloatKind,
        W: IntWidth,
        N: AsRef<str>,
    {
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v = IsValue::as_erased(value);
        if let Some(folded) = self.fold_cast_to_int(opcode, v, dst_ty)? {
            return self.accept_folded_cast_int(folded, dst_ty);
        }
        let payload = CastOpData::new(opcode, v.slot_trusting_same_module());
        self.append_int_at(dst_ty, InstructionKindData::Cast(payload), name)
    }

    /// Produce `uitofp <value> to <dst>`. Mirrors
    /// `IRBuilder::CreateUIToFP`.
    pub fn ui_to_fp<W, K, V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, K, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        K: FloatKind,
        V: IntoIntValue<'ctx, W, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        self.int_to_fp(value, dst_ty, name, CastOpcode::UiToFp)
            .map(|v| v.id())
    }

    /// `uitofp nneg` with explicit [`crate::UiToFpFlags`]. Mirrors
    /// `IRBuilder::CreateUIToFP` plus `Instruction::setNonNeg`. The `nneg`
    /// flag asserts the source value is non-negative.
    pub fn ui_to_fp_with_flags<W, K, V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, K, B, impl Capability>,
        flags: UiToFpFlags,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        K: FloatKind,
        V: IntoIntValue<'ctx, W, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v = value.as_erased();
        if let Some(folded) = self.fold_cast_to_fp(CastOpcode::UiToFp, v, dst_ty)? {
            return self.accept_folded_cast_fp(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOperation::UiToFp(flags).payload(v.slot_trusting_same_module());
        Ok(self
            .append_fp_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Produce `sitofp <value> to <dst>`. Mirrors
    /// `IRBuilder::CreateSIToFP`.
    pub fn si_to_fp<W, K, V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, K, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        K: FloatKind,
        V: IntoIntValue<'ctx, W, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        self.int_to_fp(value, dst_ty, name, CastOpcode::SiToFp)
            .map(|v| v.id())
    }

    /// `uitofp nneg` with explicit [`crate::UiToFpFlags`]. The `nneg` flag
    /// asserts the source value is non-negative. Both source and destination
    /// types are erased (dyn variants).
    pub fn ui_to_fp_with_flags_dyn<V, Name>(
        &self,
        src: V,
        dst: FloatType<'ctx, FloatDyn, B, impl Capability>,
        flags: UiToFpFlags,
        name: Name,
    ) -> IrResult<FloatValueId<FloatDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoIntValue<'ctx, IntDyn, B>,
    {
        let src = src.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst = dst.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst.slot_trusting_same_module();
        if let Some(folded) =
            self.fold_cast_dyn(CastOpcode::UiToFp, src.as_erased(), dst.as_type())?
        {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(FloatValue::<FloatDyn, B>::from_value_unchecked(folded).id());
        }
        let payload = CastOperation::UiToFp(flags).payload(src.slot_trusting_same_module());
        Ok(self
            .append_fp_at(dst, InstructionKindData::Cast(payload), name)?
            .id())
    }

    fn int_to_fp<W, K, N>(
        &self,
        value: IntValue<'ctx, W, B>,
        dst_ty: FloatType<'ctx, K, B, impl Capability>,
        name: N,
        opcode: CastOpcode,
    ) -> IrResult<FloatValue<'ctx, K, B>>
    where
        W: IntWidth,
        K: FloatKind,
        N: AsRef<str>,
    {
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v = value.as_erased();
        if let Some(folded) = self.fold_cast_to_fp(opcode, v, dst_ty)? {
            return self.accept_folded_cast_fp(folded, dst_ty);
        }
        let payload = CastOpData::new(opcode, v.slot_trusting_same_module());
        self.append_fp_at(dst_ty, InstructionKindData::Cast(payload), name)
    }

    // ---- Pointer casts ----

    /// Produce `ptrtoaddr <value> to <address type>`. Mirrors
    /// `IRBuilder::CreatePtrToAddr`, using the module
    /// [`DataLayout`](crate::DataLayout) address type for the pointer
    /// operand's address space.
    pub fn ptr_to_addr<P, Name>(&self, value: P, name: Name) -> IrResult<IntValueId<IntDyn, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        let ptr = value.into_pointer_value(self.mutable_ref())?;
        let value = ptr.as_erased();
        let dst_ty = self.ptr_to_addr_result_type(value.ty())?;
        let result = self.ptr_to_addr_dyn(value, dst_ty, name)?;
        Ok(IntValue::<IntDyn, B>::from_value_unchecked(self.resolve(result)?).id())
    }

    /// Runtime-typed `ptrtoaddr`. Accepts either a scalar pointer or a
    /// pointer vector and requires `dst_ty` to be the DataLayout address type
    /// for the source address space (index width, preserving vector shape).
    /// Mirrors `DataLayout::getAddressType(V->getType())`.
    pub fn ptr_to_addr_dyn<V, Name>(
        &self,
        value: V,
        dst_ty: Type<'ctx, B, impl Capability>,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
    {
        let value = value.into_erased_value(self.mutable_ref())?;
        // Boundary: the caller's destination type, admitted before it is
        // compared with a type of this module or reaches the folder.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let expected_ty = self.ptr_to_addr_result_type(value.ty())?;
        if expected_ty.slot_trusting_same_module() != dst_slot {
            return Err(BuilderError::PtrToAddrResultWidth.into());
        }
        if let Some(folded) = self.fold_cast_dyn(CastOpcode::PtrToAddr, value, dst_ty)? {
            return self.checked_folded_value(folded, dst_slot).map(|v| v.id());
        }
        let payload = CastOpData::new(CastOpcode::PtrToAddr, value.slot_trusting_same_module());
        let inst = self.publish_instruction(dst_slot, InstructionKindData::Cast(payload), name)?;
        Ok(inst.to_erased().id())
    }

    /// Produce `ptrtoint <value> to <dst>`. Mirrors
    /// `IRBuilder::CreatePtrToInt`.
    pub fn ptr_to_int<W, P, Name>(
        &self,
        value: P,
        dst_ty: IntType<'ctx, W, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        P: IntoPointerValue<'ctx, B>,
    {
        let value = value.into_pointer_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v = IsValue::as_erased(value);
        if let Some(folded) = self.fold_cast_to_int(CastOpcode::PtrToInt, v, dst_ty)? {
            return self.accept_folded_cast_int(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOpData::new(CastOpcode::PtrToInt, v.slot_trusting_same_module());
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Produce `inttoptr <value> to <dst>`. Mirrors
    /// `IRBuilder::CreateIntToPtr`.
    pub fn int_to_ptr<W, V, D, Name>(
        &self,
        value: V,
        dst_ty: PointerType<'ctx, D, B, impl Capability>,
        name: Name,
    ) -> IrResult<PointerValueId<D, B>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        V: IntoIntValue<'ctx, W, B>,
        D: crate::AddrSpace,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let v = value.as_erased();
        if let Some(folded) = self.fold_cast_dyn(CastOpcode::IntToPtr, v, dst_ty.as_type())? {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(PointerValue::from_value_unchecked(folded).id());
        }
        let payload = CastOpData::new(CastOpcode::IntToPtr, v.slot_trusting_same_module());
        Ok(self
            .append_ptr(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Generic bitcast on values of equal bit width. Mirrors
    /// `IRBuilder::CreateBitCast` (`IRBuilder.h`), which is itself
    /// `CreateCast(Instruction::BitCast, V, DestTy)`. The width
    /// equality is enforced statically through
    /// [`super::int_width::StaticIntWidth::STATIC_BITS`] /
    /// [`super::float_kind::StaticFloatKind::STATIC_BITS`]
    /// `const { assert!(...) }` blocks at monomorphisation; under-spec'd
    /// instantiations are *compile* errors.
    pub fn bitcast_int_to_int<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, Dst, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: super::int_width::StaticIntWidth,
        Dst: super::int_width::StaticIntWidth,
        V: IntoIntValue<'ctx, Src, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        const {
            assert!(
                <Src as super::int_width::StaticIntWidth>::STATIC_BITS
                    == <Dst as super::int_width::StaticIntWidth>::STATIC_BITS,
                "bitcast int->int requires Src::STATIC_BITS == Dst::STATIC_BITS",
            );
        }
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v_value = value.as_erased();
        if let Some(folded) =
            self.fold_cast_to_int(super::instr_types::CastOpcode::BitCast, v_value, dst_ty)?
        {
            return self.accept_folded_cast_int(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOpData::new(
            super::instr_types::CastOpcode::BitCast,
            v_value.slot_trusting_same_module(),
        );
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Bitcast an integer value to a same-bit-width float. Mirrors the
    /// `Instruction::BitCast` arm of `CastInst::Create` in
    /// `lib/IR/Instructions.cpp` for the `int -> fp` shape. Width
    /// equality is enforced statically.
    pub fn bitcast_int_to_fp<W, K, V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, K, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatValueId<K, B>>
    where
        Name: AsRef<str>,
        W: super::int_width::StaticIntWidth,
        K: super::float_kind::StaticFloatKind,
        V: IntoIntValue<'ctx, W, B>,
    {
        let value = value.into_int_value(self.mutable_ref())?;
        const {
            assert!(
                <W as super::int_width::StaticIntWidth>::STATIC_BITS
                    == <K as super::float_kind::StaticFloatKind>::STATIC_BITS,
                "bitcast int->fp requires W::STATIC_BITS == K::STATIC_BITS",
            );
        }
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v_value = value.as_erased();
        if let Some(folded) =
            self.fold_cast_to_fp(super::instr_types::CastOpcode::BitCast, v_value, dst_ty)?
        {
            return self.accept_folded_cast_fp(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOpData::new(
            super::instr_types::CastOpcode::BitCast,
            v_value.slot_trusting_same_module(),
        );
        Ok(self
            .append_fp_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Bitcast a float to a same-bit-width integer. Mirrors the
    /// `Instruction::BitCast` arm of `CastInst::Create` in
    /// `lib/IR/Instructions.cpp` for the `fp -> int` shape. Width
    /// equality is enforced statically.
    pub fn bitcast_fp_to_int<K, W, V, Name>(
        &self,
        value: V,
        dst_ty: IntType<'ctx, W, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntValueId<W, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::StaticFloatKind,
        W: super::int_width::StaticIntWidth,
        V: IntoFloatValue<'ctx, K, B>,
    {
        let value = value.into_float_value(self.mutable_ref())?;
        const {
            assert!(
                <K as super::float_kind::StaticFloatKind>::STATIC_BITS
                    == <W as super::int_width::StaticIntWidth>::STATIC_BITS,
                "bitcast fp->int requires K::STATIC_BITS == W::STATIC_BITS",
            );
        }
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v_value = value.as_erased();
        if let Some(folded) =
            self.fold_cast_to_int(super::instr_types::CastOpcode::BitCast, v_value, dst_ty)?
        {
            return self.accept_folded_cast_int(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOpData::new(
            super::instr_types::CastOpcode::BitCast,
            v_value.slot_trusting_same_module(),
        );
        Ok(self
            .append_int_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Bitcast a float to a same-bit-width float. Used for
    /// `bfloat <-> half` (both 16 bits) and `fp128 <-> ppc_fp128` (both
    /// 128 bits). Mirrors `Instruction::BitCast` in
    /// `lib/IR/Instructions.cpp`.
    pub fn bitcast_fp_to_fp<Src, Dst, V, Name>(
        &self,
        value: V,
        dst_ty: FloatType<'ctx, Dst, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatValueId<Dst, B>>
    where
        Name: AsRef<str>,
        Src: super::float_kind::StaticFloatKind,
        Dst: super::float_kind::StaticFloatKind,
        V: IntoFloatValue<'ctx, Src, B>,
    {
        let value = value.into_float_value(self.mutable_ref())?;
        const {
            assert!(
                <Src as super::float_kind::StaticFloatKind>::STATIC_BITS
                    == <Dst as super::float_kind::StaticFloatKind>::STATIC_BITS,
                "bitcast fp->fp requires Src::STATIC_BITS == Dst::STATIC_BITS",
            );
        }
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        let v_value = value.as_erased();
        if let Some(folded) =
            self.fold_cast_to_fp(super::instr_types::CastOpcode::BitCast, v_value, dst_ty)?
        {
            return self.accept_folded_cast_fp(folded, dst_ty).map(|v| v.id());
        }
        let payload = CastOpData::new(
            super::instr_types::CastOpcode::BitCast,
            v_value.slot_trusting_same_module(),
        );
        Ok(self
            .append_fp_at(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Runtime-typed bitcast: produce `bitcast <src> to <dst>` with both
    /// types erased to [`Type`]. The caller is responsible for
    /// ensuring `src` and `dst` have the same bit width; the LLVM verifier
    /// will reject ill-formed bitcasts.
    ///
    /// Used by the parser where compile-time static markers are unavailable.
    pub fn bitcast_dyn<V, Name>(
        &self,
        value: V,
        dst_ty: Type<'ctx, B, impl Capability>,
        name: Name,
    ) -> IrResult<ValueId<B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
    {
        let value = value.into_erased_value(self.mutable_ref())?;
        // Boundary: the caller's destination type, admitted before the folder
        // or this module reads it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        if let Some(folded) =
            self.fold_cast_dyn(super::instr_types::CastOpcode::BitCast, value, dst_ty)?
        {
            return self.checked_folded_value(folded, dst_slot).map(|v| v.id());
        }
        let payload = CastOpData::new(
            super::instr_types::CastOpcode::BitCast,
            value.slot_trusting_same_module(),
        );
        let inst = self.publish_instruction(dst_slot, InstructionKindData::Cast(payload), name)?;
        Ok(inst.to_erased().id())
    }

    /// Produce `addrspacecast <value> to <dst>`. Mirrors
    /// `IRBuilder::CreateAddrSpaceCast`.
    pub fn addrspace_cast<P, D, Name>(
        &self,
        value: P,
        dst_ty: PointerType<'ctx, D, B, impl Capability>,
        name: Name,
    ) -> IrResult<PointerValueId<D, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
        D: crate::AddrSpace,
    {
        let value = value.into_pointer_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before the folder sees it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let v = IsValue::as_erased(value);
        if let Some(folded) = self.fold_cast_dyn(CastOpcode::AddrSpaceCast, v, dst_ty.as_type())? {
            let folded = self.checked_folded_value(folded, dst_slot)?;
            return Ok(PointerValue::from_value_unchecked(folded).id());
        }
        let payload = CastOpData::new(CastOpcode::AddrSpaceCast, v.slot_trusting_same_module());
        Ok(self
            .append_ptr(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// Pointer cast: pick `bitcast` for same-addrspace pointer-to-pointer
    /// (a no-op in opaque-pointer LLVM, but a structurally-distinct `Cast`
    /// instruction) and `addrspacecast` when address spaces differ.
    /// Mirrors `IRBuilder::CreatePointerBitCastOrAddrSpaceCast`
    /// (`IRBuilder.h`), which dispatches the same way.
    pub fn pointer_cast<P, D, Name>(
        &self,
        value: P,
        dst_ty: PointerType<'ctx, D, B, impl Capability>,
        name: Name,
    ) -> IrResult<PointerValueId<D, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
        D: crate::AddrSpace,
    {
        let value = value.into_pointer_value(self.mutable_ref())?;
        // Boundary: admit the caller's destination type before anything reads it.
        let dst_ty = dst_ty.admitted_at(self.mutable_ref())?;
        // Internal: admitted on the line above.
        let dst_slot = dst_ty.slot_trusting_same_module();
        let v = IsValue::as_erased(value);
        let opcode = if value.ty().address_space() == dst_ty.address_space() {
            super::instr_types::CastOpcode::BitCast
        } else {
            super::instr_types::CastOpcode::AddrSpaceCast
        };
        if self.fold_operands_resolved([v]) {
            if let Ok(constant) = Constant::try_from_admitted(v)
                && let Some(folded) = self.folder.create_pointer_bitcast_or_addrspace_cast(
                    self.fold_writer(),
                    constant,
                    dst_ty.as_type(),
                )?
            {
                let folded = self.checked_folded_value(folded, dst_slot)?;
                return Ok(PointerValue::from_value_unchecked(folded).id());
            }
            if let Some(folded) =
                self.folder
                    .fold_cast_dyn(self.fold_writer(), opcode, v, dst_ty.as_type())?
            {
                let folded = self.checked_folded_value(folded, dst_slot)?;
                return Ok(PointerValue::from_value_unchecked(folded).id());
            }
        }
        let payload = CastOpData::new(opcode, v.slot_trusting_same_module());
        Ok(self
            .append_ptr(dst_ty, InstructionKindData::Cast(payload), name)?
            .id())
    }

    /// `icmp eq <ptr>, null` -- pointer-null test. Mirrors
    /// `IRBuilder::CreateIsNull(Arg)` ->
    /// `CreateICmpEQ(Arg, Constant::getNullValue(Arg->getType()))`.
    pub fn is_null<P, Name>(&self, ptr: P, name: Name) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        let ptr = ptr.into_pointer_value(self.mutable_ref())?;
        self.pointer_cmp(
            super::cmp_predicate::IntPredicate::Eq,
            ptr,
            ptr.ty().const_null(),
            name,
        )
    }

    /// `icmp ne <ptr>, null` -- pointer-non-null test. Mirrors
    /// `IRBuilder::CreateIsNotNull(Arg)` ->
    /// `CreateICmpNE(Arg, Constant::getNullValue(Arg->getType()))`.
    pub fn is_not_null<P, Name>(&self, ptr: P, name: Name) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
    {
        let ptr = ptr.into_pointer_value(self.mutable_ref())?;
        self.pointer_cmp(
            super::cmp_predicate::IntPredicate::Ne,
            ptr,
            ptr.ty().const_null(),
            name,
        )
    }

    /// Pointer-pointer comparison. Mirrors `IRBuilder::CreateICmp` with
    /// pointer operands; LLVM's `icmp` works on integers OR pointers, but
    /// our typed [`Self::int_cmp`] is integer-only. This helper
    /// covers the pointer arm directly (used by `is_null` /
    /// `is_not_null`).
    ///
    /// Both operands share one address-space marker, so comparing a
    /// `Space<0>` pointer with a `Space<1>` one is a type error; a `SpaceDyn`
    /// pair in different address spaces is [`IrError::TypeIdentityMismatch`],
    /// as a [`select`](Self::select)'s two arms are.
    pub fn pointer_cmp<L, R2, Name>(
        &self,
        pred: super::cmp_predicate::IntPredicate,
        lhs: L,
        rhs: R2,
        name: Name,
    ) -> IrResult<IntValueId<bool, B>>
    where
        Name: AsRef<str>,
        L: IntoPointerValue<'ctx, B>,
        R2: IntoPointerValue<'ctx, B, Space = L::Space>,
    {
        let lhs = lhs.into_pointer_value(self.mutable_ref())?;
        let rhs = rhs.into_pointer_value(self.mutable_ref())?;
        // `CmpInst::AssertOK`: the marker settles this for two `Space<N>`
        // pointers, and two `SpaceDyn` ones only know at run time.
        let (lhs_ty, rhs_ty) = (IsValue::as_erased(lhs).ty(), IsValue::as_erased(rhs).ty());
        if lhs_ty != rhs_ty {
            return Err(IrError::TypeIdentityMismatch {
                expected: lhs_ty.rendered(),
                got: rhs_ty.rendered(),
            });
        }
        if self.fold_operands_resolved([lhs, rhs])
            && let Some(folded) = folder::narrow_folded_bool(
                self.folder.fold_cmp_dyn(
                    self.fold_writer(),
                    pred.into(),
                    IsValue::as_erased(lhs),
                    IsValue::as_erased(rhs),
                )?,
                self.module.id(),
            )?
        {
            self.admit_fold_availability(folded.as_erased())?;
            return Ok(folded.id());
        }
        let payload = super::instr_types::CmpInstData::new(
            pred,
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        let i1 = self.mutable_ref().bool_type();
        Ok(self
            .append_int_at(i1, InstructionKindData::Icmp(payload), name)?
            .id())
    }

    // ---- Vector splat / ptr arithmetic / aggregate ret convenience ----

    /// Broadcast `scalar` across a fixed-width vector of `count` lanes.
    /// Mirrors `IRBuilderBase::CreateVectorSplat(unsigned NumElts, Value*,
    /// const Twine&)` (`lib/IR/IRBuilder.cpp`), which forwards to the
    /// `ElementCount` overload; that one expands to
    /// `insertelement <count x T> poison, <T> %v, i64 0` followed by
    /// `shufflevector ..., <count x T> poison, <count x i32> zeroinitializer`.
    /// The result is named `<name>.splat`; the intermediate insertelement
    /// is `<name>.splatinsert`.
    ///
    /// `count` is a [`NonZeroU32`] (`lanes::<N>()` spells a literal one): the
    /// `ElementCount` overload opens with
    /// `assert(EC.isNonZero() && "Cannot splat to an empty vector!")`. Refuses
    /// a `scalar` whose type is not a vector element
    /// ([`IrError::InvalidTypeComponent`]), as its
    /// `VectorType::get(V->getType(), EC)` asserts.
    pub fn vector_splat_dyn<V, Name>(
        &self,
        count: NonZeroU32,
        scalar: V,
        name: Name,
    ) -> IrResult<VectorValue<'ctx, ElemDyn, LenDyn, B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
    {
        let scalar_value = scalar.into_erased_value(self.mutable_ref())?;
        let elem_ty = scalar_value.ty();
        // `VectorType::get(V->getType(), EC)`, whose element assert is the
        // checked constructor's refusal here.
        let vec_ty = self.mutable_ref().vector_type(elem_ty, count)?;
        let poison = vec_ty.as_type().poison();
        let i64_ty = self.mutable_ref().i64_type();
        let zero_idx = i64_ty.const_int(0_u32);
        let name_ref = name.as_ref();
        let insert_name = if name_ref.is_empty() {
            String::from("splatinsert")
        } else {
            format!("{name_ref}.splatinsert")
        };
        let inserted =
            // Forward the already-erased scalar: `IntoErasedValue` consumes
            // its input (an id is not re-usable after resolution), and the
            // element slot erases it anyway.
            self.insert_element::<_, _, i64, _, _>(
                poison,
                scalar_value,
                zero_idx,
                insert_name,
            )?;
        let n = usize::try_from(count.get()).map_err(|_| BuilderError::SplatLaneCountTooWide)?;
        // A splat selects lane 0 of the inserted vector for every result lane.
        let mask = vec![ShuffleMaskElem::Lane(0); n];
        let splat_name = if name_ref.is_empty() {
            String::from("splat")
        } else {
            format!("{name_ref}.splat")
        };
        let shuf = self.resolve(self.shuffle_vector(inserted, poison, &mask, splat_name)?)?;
        Ok(VectorValue::from_value_unchecked(shuf))
    }

    // ---- ptr_add / inbounds_ptr_add ----

    /// `getelementptr i8, ptr <ptr>, <offset>` -- byte-offset pointer
    /// arithmetic. Mirrors `IRBuilder::CreatePtrAdd` in `IRBuilder.h`, which
    /// expands to `CreateGEP(getInt8Ty(), Ptr, Offset, ...)`.
    pub fn ptr_add<P, O, W, Name>(
        &self,
        ptr: P,
        offset: O,
        name: Name,
    ) -> IrResult<PointerValueId<P::Space, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
        W: super::int_width::IntWidth,
        O: IntoIntValue<'ctx, W, B>,
    {
        let i8_ty = self.mutable_ref().i8_type();
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let offset_v = offset.into_int_value(self.mutable_ref())?;
        self.gep(i8_ty, p, core::iter::once(offset_v.as_dyn()), name)
    }

    /// `getelementptr inbounds i8, ptr <ptr>, <offset>`. Mirrors
    /// `IRBuilder::CreateInBoundsPtrAdd` (`IRBuilder.h`), which
    /// expands to `CreateGEP(getInt8Ty(), Ptr, Offset, Name, GEPNoWrapFlags::inBounds())`.
    pub fn inbounds_ptr_add<P, O, W, Name>(
        &self,
        ptr: P,
        offset: O,
        name: Name,
    ) -> IrResult<PointerValueId<P::Space, B>>
    where
        Name: AsRef<str>,
        P: IntoPointerValue<'ctx, B>,
        W: super::int_width::IntWidth,
        O: IntoIntValue<'ctx, W, B>,
    {
        let i8_ty = self.mutable_ref().i8_type();
        let p = ptr.into_pointer_value(self.mutable_ref())?;
        let offset_v = offset.into_int_value(self.mutable_ref())?;
        self.inbounds_gep(i8_ty, p, core::iter::once(offset_v.as_dyn()), name)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Positioning,
    R: ReturnMarker,
{
    // ---- Integer comparison ----
    //
    // `icmp` yields `i1`, so every builder in this family -- and the `fcmp`
    // family above, and `pointer_cmp` / `is_null` /
    // `is_not_null` -- returns the storable `IntValueId<bool, B>`.

    /// Produce `icmp <pred> <ty> <lhs>, <rhs>`. Mirrors
    /// `IRBuilder::CreateICmp`.
    ///
    /// Both operands share width `W` at the type level. The result
    /// type is always `i1`, named by an
    /// [`IntValueId<bool, B>`](crate::IntValueId).
    pub fn int_cmp<W, Lhs, Rhs, Name>(
        &self,
        pred: IntPredicate,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp_with_flags::<W, Lhs, Rhs, Name>(pred, lhs, rhs, IcmpFlags::new(), name)
    }

    /// `icmp samesign` with explicit [`crate::IcmpFlags`]. Mirrors
    /// `IRBuilder::CreateICmp` plus `IcmpInst::setSameSign`. The `samesign`
    /// flag asserts both operands carry the same sign (LLVM 20+).
    ///
    /// Upstream sets `samesign` post-hoc via `IcmpInst::setSameSign`
    /// (`Instructions.h`) after construction; llvmkit's construction-time
    /// flag parameter is a deliberate Rust-side improvement -- the flag is
    /// part of the payload from the moment the instruction exists, so there
    /// is no window where an `IcmpInst` is live with a stale `samesign` bit.
    pub fn int_cmp_with_flags<W, Lhs, Rhs, Name>(
        &self,
        predicate: IntPredicate,
        lhs: Lhs,
        rhs: Rhs,
        flags: IcmpFlags,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.module.require_coherent()?;
        let lhs = lhs.lift(self, CrateOnly(()))?;
        let rhs = rhs.lift(self, CrateOnly(()))?;
        if W::static_bits().is_none() && lhs.ty() != rhs.ty() {
            return Err(BuilderError::OperandTypesDiffer {
                operation: OperandCheck::IntegerCompare,
            }
            .into());
        }
        if self.fold_operands_resolved([lhs, rhs])
            && let Some(folded) =
                self.folder
                    .fold_int_cmp(self.fold_writer(), predicate, lhs, rhs)?
        {
            let folded = self.accept_folded_compare(folded)?;
            return Ok(S::output(folded.id(), CrateOnly(())));
        }
        let mut payload = CmpInstData::new(
            predicate,
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        );
        payload.samesign = flags.samesign;
        let i1 = self.mutable_ref().bool_type();
        let value =
            self.append_checked_integer(i1, InstructionKindData::Icmp(payload), name.as_ref())?;
        Ok(S::output(value.id(), CrateOnly(())))
    }

    /// `icmp samesign` with explicit [`crate::IcmpFlags`]. Both operands
    /// must be dynamically-typed (`IntDyn`). The `samesign` flag asserts
    /// both operands carry the same sign (LLVM 20+).
    pub fn int_cmp_with_flags_dyn<Lhs, Rhs, Name>(
        &self,
        pred: IntPredicate,
        lhs: Lhs,
        rhs: Rhs,
        flags: IcmpFlags,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        Lhs: IntoPositionedIntValue<'ctx, IntDyn, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, IntDyn, B, S>,
    {
        self.int_cmp_with_flags::<IntDyn, Lhs, Rhs, Name>(pred, lhs, rhs, flags, name)
    }

    // Per-predicate convenience wrappers. Mirror the LLVM C++
    // `IRBuilder::CreateICmp{EQ,NE,SLT,...}` family (`IRBuilder.h`):
    // each one bakes the predicate into the method name so the call
    // site spells signedness intent explicitly. The predicate is
    // signedness-agnostic at the LLVM IR value level (the `i32` bit
    // pattern is the same either way) -- the *operation* is what
    // carries the sign, and these methods make that visible without a
    // free-floating `IntPredicate::Slt` token.

    /// `icmp eq` -- equal. Signedness-irrelevant. Mirrors
    /// `IRBuilder::CreateICmpEQ`.
    #[inline]
    pub fn icmp_eq<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Eq, lhs, rhs, name)
    }

    /// `icmp ne` -- not equal. Signedness-irrelevant. Mirrors
    /// `IRBuilder::CreateICmpNE`.
    #[inline]
    pub fn icmp_ne<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Ne, lhs, rhs, name)
    }

    /// `icmp ult` -- unsigned less than. Mirrors
    /// `IRBuilder::CreateICmpULT`.
    #[inline]
    pub fn icmp_ult<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Ult, lhs, rhs, name)
    }

    /// `icmp ule` -- unsigned less than or equal. Mirrors
    /// `IRBuilder::CreateICmpULE`.
    #[inline]
    pub fn icmp_ule<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Ule, lhs, rhs, name)
    }

    /// `icmp ugt` -- unsigned greater than. Mirrors
    /// `IRBuilder::CreateICmpUGT`.
    #[inline]
    pub fn icmp_ugt<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Ugt, lhs, rhs, name)
    }

    /// `icmp uge` -- unsigned greater than or equal. Mirrors
    /// `IRBuilder::CreateICmpUGE`.
    #[inline]
    pub fn icmp_uge<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Uge, lhs, rhs, name)
    }

    /// `icmp slt` -- signed less than. Mirrors
    /// `IRBuilder::CreateICmpSLT`.
    #[inline]
    pub fn icmp_slt<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Slt, lhs, rhs, name)
    }

    /// `icmp sle` -- signed less than or equal. Mirrors
    /// `IRBuilder::CreateICmpSLE`.
    #[inline]
    pub fn icmp_sle<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Sle, lhs, rhs, name)
    }

    /// `icmp sgt` -- signed greater than. Mirrors
    /// `IRBuilder::CreateICmpSGT`.
    #[inline]
    pub fn icmp_sgt<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Sgt, lhs, rhs, name)
    }

    /// `icmp sge` -- signed greater than or equal. Mirrors
    /// `IRBuilder::CreateICmpSGE`.
    #[inline]
    pub fn icmp_sge<W, Lhs, Rhs, Name>(
        &self,
        lhs: Lhs,
        rhs: Rhs,
        name: Name,
    ) -> IrResult<S::Output<IntValueId<bool, B>>>
    where
        Name: AsRef<str>,
        W: IntWidth,
        Lhs: IntoPositionedIntValue<'ctx, W, B, S>,
        Rhs: IntoPositionedIntValue<'ctx, W, B, S>,
    {
        self.int_cmp::<W, Lhs, Rhs, _>(IntPredicate::Sge, lhs, rhs, name)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    // ---- Phi ----

    /// Produce `phi <ty>` with no initial incoming edges. Marker-only
    /// form: the result type comes from the `W` type parameter via
    /// [`crate::StaticIntWidth`], so callers spell it as
    /// `b.int_phi::<i32, _>("acc")` without first binding
    /// `let i32_ty = m.i32_type();`. Mirrors `IRBuilder::CreatePHI`
    /// followed by zero `PHINode::addIncoming` calls. Returns the storable
    /// [`PhiInstId<W, B>`](crate::PhiInstId); view it
    /// ([`resolve`](Self::resolve)) to reach the typed phi surface, and add edges
    /// through [`crate::PhiInst::add_incoming`], which returns `Self` so calls
    /// chain. Inserted at the block's phi head regardless of cursor position,
    /// so phi placement is correct by construction.
    /// Crate-internal since slice 7 — block arguments
    /// (`append_block_with_params`) are the only public phi-authoring surface.
    /// No production caller today (parser/SSA use the `_dyn`/erased paths), so
    /// `dead_code` is allowed in non-test builds; the in-crate raw-phi tests
    /// exercise it.
    #[cfg(test)]
    pub(crate) fn int_phi<W, Name>(&self, name: Name) -> IrResult<PhiInstId<W, B>>
    where
        Name: AsRef<str>,
        W: StaticIntWidth,
    {
        let ty = W::ir_type(self.mutable_ref());
        let payload = PhiData::new();
        let inst = self.publish_instruction(
            ty.slot_trusting_same_module(),
            InstructionKindData::Phi(payload),
            name,
        )?;
        Ok(PhiInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Runtime-width phi for the [`crate::IntDyn`] case. Takes the
    /// type explicitly because the marker carries no static width. Returns the
    /// storable [`PhiInstId<IntDyn, B>`](crate::PhiInstId).
    /// Inserted at the block's phi head regardless of cursor position, so
    /// phi placement is correct by construction.
    /// Internal contract shared with the in-tree `.ll` parser (hence
    /// `#[doc(hidden)]`); block arguments are the public phi-authoring surface.
    #[doc(hidden)]
    pub fn int_phi_dyn<Name>(
        &self,
        ty: IntType<'ctx, IntDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<PhiInstId<IntDyn, B>>
    where
        Name: AsRef<str>,
    {
        let payload = PhiData::new();
        let inst = self.publish_instruction(
            ty.slot_in(self.module.id())?,
            InstructionKindData::Phi(payload),
            name,
        )?;
        Ok(PhiInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Float-typed phi: `phi <fpty>`. Marker-only form keyed on
    /// `K: StaticFloatKind`. Mirrors `IRBuilder::CreatePHI(Type*, ...)`
    /// applied to a floating-point type. Returns the storable
    /// [`FpPhiInstId<K, B>`](crate::FpPhiInstId). Inserted at the block's phi
    /// head regardless of cursor position, so phi placement is correct by
    /// construction.
    /// Crate-internal since slice 7 — block arguments
    /// (`append_block_with_params`) are the only public phi-authoring surface.
    /// No production caller today (parser/SSA use the `_dyn`/erased paths), so
    /// `dead_code` is allowed in non-test builds; the in-crate raw-phi tests
    /// exercise it.
    #[cfg(test)]
    pub(crate) fn fp_phi<K, Name>(&self, name: Name) -> IrResult<FpPhiInstId<K, B>>
    where
        Name: AsRef<str>,
        K: super::float_kind::StaticFloatKind,
    {
        let ty = K::ir_type(self.mutable_ref());
        let payload = super::instr_types::PhiData::new();
        let inst = self.publish_instruction(
            ty.slot_trusting_same_module(),
            InstructionKindData::Phi(payload),
            name,
        )?;
        Ok(FpPhiInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Runtime-kind float phi: takes the type explicitly because
    /// [`crate::FloatDyn`] carries no static kind. Returns the storable
    /// [`FpPhiInstId<FloatDyn, B>`](crate::FpPhiInstId). Inserted at the
    /// block's phi head regardless of cursor position, so phi placement is
    /// correct by construction.
    /// Internal contract shared with the in-tree `.ll` parser (hence
    /// `#[doc(hidden)]`); block arguments are the public phi-authoring surface.
    #[doc(hidden)]
    pub fn fp_phi_dyn<Name>(
        &self,
        ty: FloatType<'ctx, FloatDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<FpPhiInstId<FloatDyn, B>>
    where
        Name: AsRef<str>,
    {
        self.fp_phi_dyn_with_fast_math_flags(ty, name, crate::FastMathFlags::empty())
    }

    /// The parser supplies the flags before the PHI is linked.
    #[doc(hidden)]
    pub fn fp_phi_dyn_with_fast_math_flags<Name: AsRef<str>>(
        &self,
        ty: FloatType<'ctx, FloatDyn, B, impl Capability>,
        name: Name,
        flags: crate::FastMathFlags,
    ) -> IrResult<FpPhiInstId<FloatDyn, B>> {
        let slot = ty.slot_in(self.module.id())?;
        let mut payload = PhiData::new();
        *payload.fmf.get_mut() = flags;
        let inst = self.publish_instruction(slot, InstructionKindData::Phi(payload), name)?;
        Ok(FpPhiInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Pointer-typed phi in the default address space (addrspace 0).
    /// Mirrors `IRBuilder::CreatePHI(PointerType::getUnqual(...), ...)`.
    /// Returns the storable [`PointerPhiInstId<Space<0>, B>`](crate::PointerPhiInstId).
    /// Inserted at the block's phi head regardless of cursor position, so
    /// phi placement is correct by construction.
    /// Crate-internal since slice 7 — block arguments
    /// (`append_block_with_params`) are the only public phi-authoring surface.
    /// No production caller today (parser/SSA use the `_dyn`/erased paths), so
    /// `dead_code` is allowed in non-test builds; the in-crate raw-phi tests
    /// exercise it.
    #[cfg(test)]
    pub(crate) fn pointer_phi<Name>(
        &self,
        name: Name,
    ) -> IrResult<PointerPhiInstId<crate::Space<0>, B>>
    where
        Name: AsRef<str>,
    {
        let ty = self.module.ptr_type::<B>(crate::AddressSpace::DEFAULT);
        let payload = super::instr_types::PhiData::new();
        let inst = self.publish_instruction(
            ty.slot_trusting_same_module(),
            InstructionKindData::Phi(payload),
            name,
        )?;
        Ok(PointerPhiInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Pointer-typed phi in a caller-specified address space. Mirrors
    /// `IRBuilder::CreatePHI(PointerType::get(Ctx, AS), ...)`. Returns the
    /// storable [`PointerPhiInstId<A, B>`](crate::PointerPhiInstId), in the
    /// type's address-space marker. Inserted at the block's phi head
    /// regardless of cursor position, so phi placement is correct by
    /// construction.
    /// Internal contract shared with the in-tree `.ll` parser (hence
    /// `#[doc(hidden)]`); block arguments are the public phi-authoring surface.
    #[doc(hidden)]
    pub fn pointer_phi_in_addrspace<A: crate::AddrSpace, Name>(
        &self,
        ty: PointerType<'ctx, A, B, impl Capability>,
        name: Name,
    ) -> IrResult<PointerPhiInstId<A, B>>
    where
        Name: AsRef<str>,
    {
        let payload = super::instr_types::PhiData::new();
        let inst = self.publish_instruction(
            ty.slot_in(self.module.id())?,
            InstructionKindData::Phi(payload),
            name,
        )?;
        Ok(PointerPhiInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Runtime-typed phi for an *arbitrary* first-class result type — the
    /// vector / array / struct cases the int / float / pointer `_dyn`
    /// builders don't cover. Takes the [`Type`] explicitly (the erased
    /// handle carries no static shape) and yields the storable
    /// [`OtherPhiInstId<B>`](crate::OtherPhiInstId), whose view is the erased
    /// [`OtherPhiInst`] — the same classification
    /// [`PhiKind::Other`](crate::PhiKind) surfaces for such phis. Incoming
    /// edges are added through the type-checked
    /// [`phi_add_incoming_from_value`](Self::phi_add_incoming_from_value)
    /// path. Inserted at the block's phi head regardless of cursor position,
    /// so phi placement is correct by construction.
    ///
    /// # Precondition
    ///
    /// Unlike the typed `_dyn` builders, this takes a fully **erased**
    /// [`Type`] with no type-level first-class constraint, so it cannot
    /// reject a nonsense result type statically — the caller carries that
    /// obligation. `ty` **must** be a first-class *data* type: `int`,
    /// `float`, `pointer`, `vector`, `array`, or `struct`. `void`, function,
    /// and opaque-struct types are not valid phi result types; neither are
    /// the other first-class types `label`, `metadata`, and `token` (LLVM
    /// rejects e.g. `phi token`, and note
    /// [`Type::is_first_class`](crate::Type::is_first_class) returns `true`
    /// for those, so it is *not* a sufficient gate). The `.ll` parser
    /// enumerates the acceptable result types explicitly before routing here.
    ///
    /// This is an internal builder shared only with the in-tree `.ll` parser
    /// (hence `#[doc(hidden)]`); it is not part of the supported public
    /// surface and may change without notice.
    #[doc(hidden)]
    pub fn phi_dyn<Name>(
        &self,
        ty: Type<'ctx, B, impl Capability>,
        name: Name,
    ) -> IrResult<OtherPhiInstId<B>>
    where
        Name: AsRef<str>,
    {
        self.phi_dyn_with_fast_math_flags(ty, name, crate::FastMathFlags::empty())
    }

    /// The parser supplies the flags before the PHI is linked.
    #[doc(hidden)]
    pub fn phi_dyn_with_fast_math_flags<Name: AsRef<str>>(
        &self,
        ty: Type<'ctx, B, impl Capability>,
        name: Name,
        flags: crate::FastMathFlags,
    ) -> IrResult<OtherPhiInstId<B>> {
        let slot = ty.slot_in(self.module.id())?;
        crate::operator::require_phi_fast_math(ty, flags)?;
        let mut payload = PhiData::new();
        *payload.fmf.get_mut() = flags;
        // Boundary: the caller's phi type, admitted before the append.
        let inst = self.publish_instruction(slot, InstructionKindData::Phi(payload), name)?;
        Ok(OtherPhiInstId::from_raw(
            self.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }
}

// --------------------------------------------------------------------------
// Terminator builds (and the helpers only they use): every positioned state
// but a pass's lent `InPass` builder. Each takes its block through
// `into_block_to_terminate`, which requires `Terminating`, and every
// terminator payload is built inside an impl bounded `S: Terminating` —
// `tests/terminator_build_drift.rs` fails on one built anywhere else.
// --------------------------------------------------------------------------

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Terminating,
    R: ReturnMarker,
{
    // ---- Branch / Unreachable ----

    /// Resolve a branch target for an edge that carries **no** block
    /// arguments, rejecting a target created with block parameters.
    ///
    /// The plain terminator builders funnel their every successor through
    /// here, so "this edge seeds nothing, therefore its target must need
    /// nothing seeded" is checked once, in one place. Returns the resolved
    /// label so the caller can go straight on to emitting the terminator —
    /// the check runs *before* any instruction is appended, so a rejected
    /// edge leaves no half-formed terminator behind.
    ///
    /// See [`require_no_block_parameters`] for the cost story: an ordinary
    /// (param-less) target costs one `Cell` read on top of the label
    /// resolution the builder had to do anyway.
    fn plain_edge_target<T>(&self, target: T) -> IrResult<BasicBlockLabel<'ctx, R, B>>
    where
        T: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.mutable_ref();
        let target = target.into_basic_block_label(module_ref)?;
        require_no_block_parameters(module_ref, target.slot_trusting_same_module())?;
        Ok(target)
    }

    /// Produce `br label %target`. Mirrors `IRBuilder::CreateBr`.
    ///
    /// Consumes `self`: the builder's insertion block is terminated and
    /// returned alongside the new terminator instruction. The branch
    /// target may be in any termination state -- backward edges (loop
    /// back-edges) target already-terminated blocks.
    ///
    /// A plain `br` carries no block arguments, so `target` must not be a
    /// **parameterised** block — one created by
    /// [`append_block_with_params`](Self::append_block_with_params), its naming
    /// twin, or [`append_block_typed`](Self::append_block_typed). Such an edge
    /// would seed none of the target's parameters and leave an incomplete phi
    /// for a distant [`Module::verify`](crate::Module::verify) to find, so it is
    /// rejected here with [`IrError::PhiArgArityMismatch`] — the same error a
    /// wrong argument *count* gets from
    /// [`br_with_args`](Self::br_with_args), which is what to reach
    /// for instead. Blocks that merely *contain* phis (parsed `.ll`, auto-SSA,
    /// pass-created) are not parameterised and are unaffected: their incomings
    /// arrive through their own checked paths.
    ///
    /// The check runs before the terminator is emitted, so a rejected branch
    /// appends nothing. `self` is consumed either way, exactly as when the
    /// target fails to resolve ([`IrError::ForeignValueId`]) or as when
    /// `br_with_args` rejects an argument: the insertion block is left
    /// unterminated and a fresh builder must be positioned at it to retry.
    pub fn br<T>(self, target: T) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        T: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let target = self.plain_edge_target(target)?;
        self.br_seeded(target, None)
    }

    /// Emit `br label %target` with the parameterised-target guard already
    /// discharged: either the caller has just seeded `target`'s block
    /// parameters ([`br_with_args`](Self::br_with_args),
    /// [`br_call`](Self::br_call)) or it ran
    /// [`plain_edge_target`](Self::plain_edge_target) first
    /// ([`br`](Self::br)).
    fn br_seeded(
        self,
        target: BasicBlockLabel<'ctx, R, B>,
        arguments: Option<AdmittedEdge<'ctx, '_, B>>,
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>> {
        let edit = self.begin_seeded_terminator(arguments)?;
        let result = self.br_to_slot_in(target.slot_trusting_same_module(), &edit);
        edit.complete();
        Ok(result)
    }

    /// Emit `br label %target` for a `target` slot the caller has already
    /// admitted: a block of this builder's module whose phis, if it has any,
    /// the caller keeps consistent itself.
    ///
    /// Crate-internal. [`br_seeded`](Self::br_seeded) reaches it after its
    /// checks. [`BasicBlock::split_at`] reaches it with the block it has just
    /// created, which has no phis, and [`BasicBlock::split_before`] with the
    /// block it is splitting, whose phis it has already rewritten to name the
    /// branch's block. Taking the slot rather than a label keeps both free of a
    /// fallible conversion after their first mutation.
    pub(crate) fn br_to_slot_in(
        self,
        target: ValueSlot,
        edit: &crate::module::PendingSemanticEdit<'_>,
    ) -> TerminatedBlockInst<'ctx, R, B> {
        let payload = BranchInstData {
            kind: crate::publication_cell::PublicationStorage::new(BranchKind::Unconditional(
                target,
            )),
        };
        let void_ty = self
            .module
            .void_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let inst = self.link_instruction(edit, void_ty, InstructionKindData::Br(payload), None);
        let bb = self.into_block_to_terminate();
        (bb.retag_termination::<Terminated>(), inst)
    }

    /// Produce `br i1 <cond>, label %then, label %else`. Mirrors
    /// `IRBuilder::CreateCondBr`.
    ///
    /// Consumes `self`; both target blocks may be in any termination state.
    ///
    /// Neither arm carries block arguments, so neither target may be a
    /// **parameterised** block — both are checked, before the terminator is
    /// emitted, exactly as [`br`](Self::br) checks its single
    /// target and with the same [`IrError::PhiArgArityMismatch`]. Use
    /// [`cond_br_with_args`](Self::cond_br_with_args) when either
    /// successor has parameters; it takes a per-edge argument list, so one
    /// parameterised and one ordinary arm is spelled with an empty slice for
    /// the ordinary one.
    pub fn cond_br<C, Then, Else>(
        self,
        cond: C,
        then_bb: Then,
        else_bb: Else,
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        C: IntoIntValue<'ctx, bool, B>,
        Then: IntoBasicBlockLabel<'ctx, R, B>,
        Else: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let then_bb = self.plain_edge_target(then_bb)?;
        let else_bb = self.plain_edge_target(else_bb)?;
        let cond = cond.into_int_value(self.mutable_ref())?;
        self.cond_br_seeded(
            cond,
            [
                TerminatorEdge::Plain(then_bb),
                TerminatorEdge::Plain(else_bb),
            ],
        )
    }

    /// Emit `br i1 <cond>, label %then, label %else` with the
    /// parameterised-target guard already discharged on both arms — the
    /// conditional twin of [`br_seeded`](Self::br_seeded).
    fn cond_br_seeded(
        self,
        cond: IntValue<'ctx, bool, B>,
        edges: [TerminatorEdge<'ctx, '_, R, B>; 2],
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>> {
        let [then_bb, else_bb] = edges.each_ref().map(TerminatorEdge::target);
        let edges = self.admit_edge_pair(edges)?;
        let payload = BranchInstData {
            kind: crate::publication_cell::PublicationStorage::new(BranchKind::Conditional {
                cond: crate::publication_cell::PublicationCell::new(
                    cond.slot_trusting_same_module(),
                ),
                then_bb: then_bb.slot_trusting_same_module(),
                else_bb: else_bb.slot_trusting_same_module(),
            }),
        };
        let void_ty = self
            .module
            .void_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let edit = self.begin_seeded_terminator(edges.into_iter().flatten())?;
        let inst = self.link_instruction(&edit, void_ty, InstructionKindData::Br(payload), None);
        edit.complete();
        let bb = self.into_block_to_terminate();
        Ok((bb.retag_termination::<Terminated>(), inst))
    }

    /// Produce `br label %target` while carrying block arguments into
    /// `target`'s parameters. In the Swift-SIL / MLIR block-argument model a
    /// branch supplies the successor's parameters at the edge: `target`'s
    /// leading head-phis (created by
    /// [`append_block_with_params`](Self::append_block_with_params)) are its
    /// parameters, and `args[i]` becomes the incoming value for the `i`-th
    /// parameter from *this* block.
    ///
    /// The edge and the values move together, so a wrong argument fails here,
    /// not at a distant [`Module::verify`](crate::Module::verify): `args.len()`
    /// must equal `target`'s parameter count ([`IrError::PhiArgArityMismatch`]
    /// otherwise), and each argument's type must match its parameter
    /// ([`IrError::TypeIdentityMismatch`] otherwise). Both the arity and every argument
    /// type are checked up front — all-or-nothing for those two — before the
    /// `br` is emitted, so a mis-sized or mistyped argument leaves no
    /// half-formed terminator.
    ///
    /// Consumes `self`; the target may be in any termination state (a
    /// back-edge targets an already-terminated block).
    pub fn br_with_args<T>(
        self,
        target: T,
        args: &[Value<'ctx, B>],
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        T: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let target = target.into_basic_block_label(self.mutable_ref())?;
        // Capture the predecessor id before the terminator builder consumes
        // `self` — the incoming edges name *this* block as their predecessor.
        for argument in args {
            argument.slot_in(self.module.id())?;
        }
        let edge = self.admit_edge(TerminatorEdge::with_arguments(target, args), 1)?;
        self.br_seeded(target, edge)
    }

    /// Produce `br i1 <cond>, label %then, label %else` while carrying block
    /// arguments down each edge into the matching successor's parameters. Each
    /// edge supplies its own argument list to its own target, following the
    /// same Swift-SIL block-argument model as
    /// [`br_with_args`](Self::br_with_args): `then_args` seed
    /// `then_bb`'s parameter-phis and `else_args` seed `else_bb`'s, each with
    /// *this* block as the predecessor.
    ///
    /// Each edge's arity ([`IrError::PhiArgArityMismatch`]) and argument types
    /// ([`IrError::TypeIdentityMismatch`]) are checked up front — all-or-nothing for
    /// those two — before either edge's parameter-phis are seeded, so a mis-sized
    /// or mistyped argument fails here rather than at
    /// [`Module::verify`](crate::Module::verify). The edges are processed in
    /// order and this is *not* one atomic transaction across both: if
    /// `then_bb == else_bb` and the two argument lists differ, the `then`
    /// edge's incomings are already recorded when the `else` edge-add rejects
    /// the differing duplicate for the shared predecessor
    /// ([`IrError::AmbiguousPhiIncoming`]) — the `br` is never emitted and the
    /// consumed builder leaves the block unterminated for `verify()` to catch.
    ///
    /// Consumes `self`; both targets may be in any termination state.
    pub fn cond_br_with_args<C, Then, Else>(
        self,
        cond: C,
        then_bb: Then,
        then_args: &[Value<'ctx, B>],
        else_bb: Else,
        else_args: &[Value<'ctx, B>],
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        C: IntoIntValue<'ctx, bool, B>,
        Then: IntoBasicBlockLabel<'ctx, R, B>,
        Else: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let then_bb = then_bb.into_basic_block_label(self.mutable_ref())?;
        let else_bb = else_bb.into_basic_block_label(self.mutable_ref())?;
        let cond = cond.into_int_value(self.mutable_ref())?;
        for argument in then_args.iter().chain(else_args) {
            argument.slot_in(self.module.id())?;
        }
        self.cond_br_seeded(
            cond,
            [
                TerminatorEdge::with_arguments(then_bb, then_args),
                TerminatorEdge::with_arguments(else_bb, else_args),
            ],
        )
    }

    /// The second occurrence of a destination needs room for both inputs.
    /// A plain edge has already passed its no-parameter check.
    fn admit_edge_pair<'args>(
        &self,
        [left, right]: [TerminatorEdge<'ctx, 'args, R, B>; 2],
    ) -> IrResult<[Option<AdmittedEdge<'ctx, 'args, B>>; 2]> {
        let repeated = matches!(left, TerminatorEdge::Arguments { .. })
            && left.target().slot_trusting_same_module()
                == right.target().slot_trusting_same_module();
        Ok([
            self.admit_edge(left, 1)?,
            self.admit_edge(right, 1 + usize::from(repeated))?,
        ])
    }

    /// Targets and arguments have passed module and liveness admission.
    /// The leading PHIs and their block's membership may have changed since
    /// a stored BlockCall was made. Refuse conflicting known memberships
    /// before writing PHI operands. Ordinary construction can still use
    /// pending references and definitions whose placement is incomplete.
    fn admit_edge<'args>(
        &self,
        edge: TerminatorEdge<'ctx, 'args, R, B>,
        occurrences: usize,
    ) -> IrResult<Option<AdmittedEdge<'ctx, 'args, B>>> {
        let TerminatorEdge::Arguments {
            target,
            values: args,
            parameters,
        } = edge
        else {
            return Ok(None);
        };
        let module = self.mutable_ref();
        let params = block_parameter_phis(module, target.slot_trusting_same_module());
        if parameters == ParameterMatch::Unchecked && params.len() != args.len() {
            return Err(IrError::PhiArgArityMismatch {
                expected: params.len(),
                got: args.len(),
            });
        }
        let function = if params.is_empty() {
            None
        } else {
            // The positioned writer keeps the insertion block live and its
            // placement stable. An ordinary builder can position at an
            // orphan, so only a known contradiction is rejected here.
            let source = self.insert_block().parent_id();
            let destination = target.to_erased().local_parent_function_id();
            if let (Some(source), Some(destination)) = (source, destination)
                && source != destination
            {
                return Err(BlockError::BlockNotInFunction.into());
            }
            source.or(destination)
        };
        for (phi, arg) in params.iter().zip(args) {
            if let Some(function) = function
                && arg
                    .local_parent_function_id()
                    .is_some_and(|parent| parent != function)
            {
                return Err(BlockError::BlockNotInFunction.into());
            }
            let expected = phi.ty;
            if parameters != ParameterMatch::Exact
                && arg.ty().slot_trusting_same_module() != expected
            {
                return Err(IrError::TypeIdentityMismatch {
                    expected: Type::new(expected, module).rendered(),
                    got: arg.ty().rendered(),
                });
            }
            crate::instr_types::HungOffOperands::Phi
                .require_room(phi.payload.incoming.borrow().len(), occurrences)?;
        }
        Ok(Some(AdmittedEdge {
            parameters: params,
            arguments: args,
        }))
    }

    /// Preflight has established every shape and projected count. Each
    /// incoming and the terminator gets its own interruption guard, sharing
    /// only the analysis revision. Conflicting predecessor inputs can still
    /// refuse after earlier coherent writes.
    fn begin_seeded_terminator<'args>(
        &self,
        edges: impl IntoIterator<Item = AdmittedEdge<'ctx, 'args, B>>,
    ) -> IrResult<crate::module::PendingSemanticEdit<'ctx>>
    where
        'ctx: 'args,
    {
        let local = core::cell::Cell::new(0);
        let revision = Some(S::writer_revision(&self.publication).unwrap_or(&local));
        let predecessor = self.insert_block().slot_trusting_same_module();
        for edge in edges {
            for (phi, arg) in edge.parameters.into_iter().zip(edge.arguments) {
                self.add_admitted_phi_input(
                    revision,
                    phi.payload,
                    phi.id,
                    arg.slot_trusting_same_module(),
                    predecessor,
                )?;
            }
        }
        Ok(self.publication_authority().begin_publication(revision)?)
    }

    /// Produce `br label %target` for a **typed** [`BlockCall`] edge, seeding
    /// `target`'s leading head-phis with the edge's block-arguments. The typed
    /// analog of [`br_with_args`](Self::br_with_args). The
    /// [`CallArgs<Params>`](crate::CallArgs) bound fixes the arity. The
    /// declared parameter schema must still be live when the call is used.
    /// Typed lifts prove the per-position types. An open projected argument
    /// still needs its exact LLVM type checked.
    ///
    /// A distinct name from the label-taking [`br`](Self::br): both
    /// are inherent methods on the same builder type, so they cannot share the
    /// `br` name, and a [`BlockCall`] argument does not implement
    /// [`IntoBasicBlockLabel`] (it carries edge arguments the label form does
    /// not), so overloading by argument type is not possible either. The
    /// erased [`br`](Self::br) /
    /// [`br_with_args`](Self::br_with_args) are left unchanged.
    ///
    /// This still returns [`IrResult`]: the [`BlockCall`]'s eager argument
    /// lowering may have failed at a value level (the fallibility
    /// [`CallArgs::lower`](crate::CallArgs) carries), and that deferred error is
    /// surfaced here before the branch is emitted. Consumes `self`; the target
    /// may be in any termination state (a back-edge targets an already-terminated
    /// block).
    pub fn br_call<Params>(
        self,
        target: BlockCall<R, B, Params>,
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        Params: BlockParams + FunctionParamList,
    {
        let call = target.admit(self.mutable_ref())?;
        let edge = TerminatorEdge::for_call(&call);
        let target = edge.target();
        let admitted = self.admit_edge(edge, 1)?;
        self.br_seeded(target, admitted)
    }

    /// Produce `br i1 <cond>, label %then, label %else` for two **typed**
    /// [`BlockCall`] edges, seeding each successor's leading head-phis with its
    /// own edge's block-arguments. The typed analog of
    /// [`cond_br_with_args`](Self::cond_br_with_args). Each edge's
    /// arity comes from [`CallArgs<Params>`](crate::CallArgs). Each edge
    /// keeps its own declared schema and typed argument guarantees.
    ///
    /// Named `cond_br_call` for the same reason as
    /// [`br_call`](Self::br_call) — it cannot reuse the
    /// label-taking [`cond_br`](Self::cond_br) name. Any deferred
    /// value-level lowering error from either edge is surfaced here before the
    /// branch is emitted; the `then` edge is lowered and checked first.
    ///
    /// Consumes `self`; both targets may be in any termination state.
    pub fn cond_br_call<C, ThenP, ElseP>(
        self,
        cond: C,
        then_call: BlockCall<R, B, ThenP>,
        else_call: BlockCall<R, B, ElseP>,
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        C: IntoIntValue<'ctx, bool, B>,
        ThenP: BlockParams + FunctionParamList,
        ElseP: BlockParams + FunctionParamList,
    {
        let cond = cond.into_int_value(self.mutable_ref())?;
        let then_edge = then_call.admit(self.mutable_ref())?;
        let else_edge = else_call.admit(self.mutable_ref())?;
        self.cond_br_seeded(
            cond,
            [
                TerminatorEdge::for_call(&then_edge),
                TerminatorEdge::for_call(&else_edge),
            ],
        )
    }

    /// Produce a TYPED `switch <cond>, label <default> [...]` whose
    /// condition is a width-`W` integer. Mirrors `IRBuilder::CreateSwitch`
    /// with the case-value width statically pinned.
    ///
    /// The width `W` is inferred from a typed integer `cond` (e.g. an
    /// [`IntValue<'ctx, i32, B>`](crate::IntValue)); every case added
    /// through the returned [`Open`]-typestate [`SwitchInst`] must share
    /// that width `W`, so a wrong-width case (`IntValue<i64>` or a bare
    /// `i64` literal on a `W = i32` switch) is a *compile* error — there
    /// is no `IntoIntValue<'ctx, W, B>` impl for the mismatched value —
    /// rather than the runtime [`IrError::TypeMismatch`] the width-erased
    /// [`switch_dyn`](Self::switch_dyn) reports at
    /// [`SwitchInst::add_case`]. The caller still seals the case list with
    /// [`SwitchInst::finish`](SwitchInst::finish).
    ///
    /// Typed member of the pair, so it takes the unsuffixed name and its
    /// erased sibling carries the `_dyn` — as with
    /// [`call`](Self::call) / [`call_dyn`](Self::call_dyn)
    /// and [`invoke`](Self::invoke) /
    /// [`invoke_dyn`](Self::invoke_dyn).
    /// The default target carries no block arguments, so it must not be a
    /// **parameterised** block — the same guard, and the same
    /// [`IrError::PhiArgArityMismatch`], that
    /// [`br`](Self::br) applies. Every case target added through
    /// the returned handle is guarded identically by
    /// [`SwitchInst::add_case`]. Use
    /// [`switch_with_args`](Self::switch_with_args) when the
    /// default or any case reaches a parameterised block: it spells the whole
    /// case list at the call, each edge with its own arguments.
    pub fn switch<W, C, DefaultTarget, Name>(
        self,
        cond: C,
        default_target: DefaultTarget,
        name: Name,
    ) -> IrResult<TerminatedBlockSwitchTyped<'m, 'ctx, R, W, B>>
    where
        W: IntWidth,
        C: IntoIntValue<'ctx, W, B>,
        Name: AsRef<str>,
        DefaultTarget: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.mutable_ref();
        let cond_id = cond.into_int_value(module_ref)?.slot_trusting_same_module();
        let default_target = self.plain_edge_target(default_target)?;
        self.switch_seeded::<W, _, _>(cond_id, default_target, name)
    }

    /// Emit `switch <cond>, label <default> [...]` with the
    /// parameterised-target guard already discharged on the default edge:
    /// either the caller has just seeded it
    /// ([`switch_with_args`](Self::switch_with_args) and its erased
    /// twin) or it ran [`plain_edge_target`](Self::plain_edge_target) first.
    ///
    /// `W` is the condition width the returned [`Open`] handle carries; the
    /// erased builders instantiate it at [`IntDyn`], which is what makes this
    /// one body serve both flavours. The condition arrives pre-lowered as a
    /// [`ValueSlot`] because the typed and erased callers reach it through
    /// different bounds ([`IntoIntValue`] vs [`IntoErasedValue`]).
    fn switch_seeded<W, DefaultTarget, Name>(
        self,
        cond_id: ValueSlot,
        default_target: DefaultTarget,
        name: Name,
    ) -> IrResult<TerminatedBlockSwitchTyped<'m, 'ctx, R, W, B>>
    where
        W: IntWidth,
        Name: AsRef<str>,
        DefaultTarget: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.mutable_ref();
        let default_target = default_target.into_basic_block_label(module_ref)?;
        let void_ty = self
            .module
            .void_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let payload = SwitchInstData::new(cond_id, default_target.slot_trusting_same_module());
        let inst = self.publish_instruction(void_ty, InstructionKindData::Switch(payload), name)?;
        let open = Open(self.module);
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            SwitchInst::<Open, B, W>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                void_ty,
                open,
            ),
        ))
    }

    /// Produce a TYPED `switch` whose default edge **and every case edge**
    /// carry block arguments into their target's parameters. The switch
    /// generalisation of
    /// [`cond_br_with_args`](Self::cond_br_with_args): where a
    /// `cond_br` has two edges each with its own argument list, a `switch` has
    /// a default plus N cases.
    ///
    /// **Every edge is one parameter, bundled with the values it carries** —
    /// `default` is a `(target, args)` pair and each entry of `cases` a
    /// `(case_value, target, args)` triple. The case list forces that shape
    /// (an iterator has to yield one item per case), and applying it to the
    /// default too keeps the whole call reading the same way. The frozen
    /// [`br_with_args`](Self::br_with_args) /
    /// [`cond_br_with_args`](Self::cond_br_with_args) keep their
    /// flat `target, args` parameter pairs; their edge count is fixed at one
    /// and two.
    ///
    /// The whole case list is spelled here rather than chained through
    /// [`SwitchInst::add_case`], because an edge and the values it carries have
    /// to move together: the returned [`SwitchInst`] is therefore already
    /// [`Closed`], and there is no way to bolt on a later case whose target's
    /// parameters nothing seeds.
    ///
    /// Each edge's arity ([`IrError::PhiArgArityMismatch`]) and argument types
    /// ([`IrError::TypeIdentityMismatch`]) are checked for every edge before any
    /// parameter-phis are seeded, and every case value and target is lowered
    /// up front — so a malformed case fails before any incoming is recorded and
    /// before the terminator is emitted. As with
    /// [`cond_br_with_args`](Self::cond_br_with_args) this is *not*
    /// one atomic transaction across edges: two edges into the *same* target
    /// with differing arguments record the first and then reject the second
    /// ([`IrError::AmbiguousPhiIncoming`]), leaving the block unterminated for
    /// [`verify()`](crate::Module::verify) to catch. Two edges into the same
    /// target with the *same* arguments are legal — that is the ordinary
    /// multi-case-to-one-block shape.
    ///
    /// Typed member of the pair, so it takes the unsuffixed name and its erased
    /// sibling is
    /// [`switch_dyn_with_args`](Self::switch_dyn_with_args): the
    /// condition width `W` is inferred from `cond`. A statically typed case
    /// must be an integer constant of that width or a literal that lifts to
    /// one. With `IntDyn`, the builder admits the exact width at runtime.
    /// Two cases with the same integer value are rejected even if their
    /// destinations agree ([`IrError::DuplicateSwitchCase`]).
    ///
    /// Consumes `self`; every target may be in any termination state.
    pub fn switch_with_args<'args, W, C, DefaultTarget, Cases, CaseValue, CaseTarget, Name>(
        self,
        cond: C,
        default: (DefaultTarget, &'args [Value<'ctx, B>]),
        cases: Cases,
        name: Name,
    ) -> IrResult<TerminatedBlockSwitchTypedClosed<'ctx, R, W, B>>
    where
        'ctx: 'args,
        W: IntWidth,
        C: IntoIntValue<'ctx, W, B>,
        Name: AsRef<str>,
        DefaultTarget: IntoBasicBlockLabel<'ctx, R, B>,
        Cases: IntoIterator<Item = (CaseValue, CaseTarget, &'args [Value<'ctx, B>])>,
        CaseValue: IntoConstantInt<'ctx, W, B>,
        Result<ConstantIntValue<'ctx, W, B>, CaseValue::Error>:
            IntoIrResult<ConstantIntValue<'ctx, W, B>>,
        CaseTarget: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.mutable_ref();
        let cond = cond.into_int_value(module_ref)?;
        let cond_ty = cond.ty();
        let lowered = cases
            .into_iter()
            .map(|(case_value, case_target, case_args)| {
                let case = case_value.into_constant_int(cond_ty).into_ir_result()?;
                // This conversion is open to downstream implementations.
                let value = case.slot_in(module_ref.id())?;
                if W::static_bits().is_none() {
                    cond_ty.as_type().require_match(case.ty().as_type())?;
                }
                let target = case_target.into_basic_block_label(module_ref)?;
                Ok((value, target, case_args))
            })
            .collect::<IrResult<Vec<_>>>()?;
        self.switch_over_seeded_edges(cond.slot_trusting_same_module(), default, lowered, name)
    }

    /// Produce a width-ERASED `switch` whose default edge and every case edge
    /// carry block arguments. Erased sibling of
    /// [`switch_with_args`](Self::switch_with_args) — see it for
    /// the edge/argument contract, which is identical.
    ///
    /// `cond` and each case value are bound by [`IntoErasedValue`], so the
    /// builder checks that the condition is a scalar integer and each case is
    /// an integer constant of exactly that type. Prefer the typed form where
    /// the width is statically known.
    pub fn switch_dyn_with_args<'args, C, DefaultTarget, Cases, CaseValue, CaseTarget, Name>(
        self,
        cond: C,
        default: (DefaultTarget, &'args [Value<'ctx, B>]),
        cases: Cases,
        name: Name,
    ) -> IrResult<TerminatedBlockSwitchClosed<'ctx, R, B>>
    where
        'ctx: 'args,
        C: IntoErasedValue<'ctx, B>,
        Name: AsRef<str>,
        DefaultTarget: IntoBasicBlockLabel<'ctx, R, B>,
        Cases: IntoIterator<Item = (CaseValue, CaseTarget, &'args [Value<'ctx, B>])>,
        CaseValue: IntoErasedValue<'ctx, B>,
        CaseTarget: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.mutable_ref();
        let cond = cond.into_erased_value(module_ref)?;
        let cond_ty = cond.ty();
        if cond_ty.data().as_integer().is_none() {
            return Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Integer,
                got: cond_ty.kind_label(),
            });
        }
        let lowered = cases
            .into_iter()
            .map(|(case_value, case_target, case_args)| {
                let value = case_value.into_erased_value(module_ref)?;
                if !matches!(
                    &value.data().kind,
                    ValueKindData::Constant(ConstantData::Int(_))
                ) {
                    return Err(ConstantError::NotAnIntegerConstant.into());
                }
                if value.ty().slot_trusting_same_module() != cond_ty.slot_trusting_same_module() {
                    return Err(IrError::TypeMismatch {
                        expected: cond_ty.kind_label(),
                        got: value.ty().kind_label(),
                    });
                }
                let target = case_target.into_basic_block_label(module_ref)?;
                Ok((value.slot_trusting_same_module(), target, case_args))
            })
            .collect::<IrResult<Vec<_>>>()?;
        self.switch_over_seeded_edges::<IntDyn, _, _>(
            cond.slot_trusting_same_module(),
            default,
            lowered,
            name,
        )
    }

    /// Seed every edge of a `switch` and then emit it, cases included.
    ///
    /// Shared tail of [`switch_with_args`](Self::switch_with_args)
    /// and [`switch_dyn_with_args`](Self::switch_dyn_with_args),
    /// which differ only in how they lower the condition and the case values.
    /// The default edge is seeded first, then each case in order; the
    /// terminator is emitted only once every edge's arguments have been
    /// accepted. The condition, case values and widths are already admitted.
    /// Check for duplicate cases before seeding, then link the complete switch.
    fn switch_over_seeded_edges<'args, W, DefaultTarget, Name>(
        self,
        cond_id: ValueSlot,
        default: (DefaultTarget, &'args [Value<'ctx, B>]),
        cases: Vec<LoweredSwitchCase<'ctx, 'args, R, B>>,
        name: Name,
    ) -> IrResult<TerminatedBlockSwitchTypedClosed<'ctx, R, W, B>>
    where
        'ctx: 'args,
        W: IntWidth,
        Name: AsRef<str>,
        DefaultTarget: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.mutable_ref();
        let (default_target, default_args) = default;
        let default_target = default_target.into_basic_block_label(module_ref)?;
        // Preserve the name conversion before any publication. Switch is void.
        let _ = name.as_ref();
        let mut payload = SwitchInstData::new(cond_id, default_target.slot_trusting_same_module());
        for argument in default_args {
            argument.slot_in(self.module.id())?;
        }
        crate::instr_types::HungOffOperands::Switch.require_room(0, cases.len())?;
        payload.cases.get_mut().reserve(cases.len());
        let mut seen = SlotSet::default();
        for (value, target, args) in &cases {
            for argument in *args {
                argument.slot_in(self.module.id())?;
            }
            // Each exact integer constant has one canonical slot in the owner.
            if !seen.insert(*value) {
                return Err(IrError::DuplicateSwitchCase);
            }
            payload.cases.get_mut().push((
                crate::publication_cell::PublicationCell::new(*value),
                target.slot_trusting_same_module(),
            ));
        }

        let mut edges = Vec::new();
        let mut occurrences = std::collections::HashMap::new();
        for (target, args) in std::iter::once((default_target, default_args))
            .chain(cases.into_iter().map(|(_, target, args)| (target, args)))
        {
            // Empty argument lists need arity admission but no PHI storage.
            let count = if args.is_empty() {
                1
            } else {
                let count = occurrences
                    .entry(target.slot_trusting_same_module())
                    .or_insert(0);
                // Bounded by the admitted switch operand count.
                *count += 1;
                *count
            };
            let edge = self.admit_edge(TerminatorEdge::with_arguments(target, args), count)?;
            if let Some(edge) = edge.filter(|_| !args.is_empty()) {
                edges.push(edge);
            }
        }
        let void = self.module.context().void();
        let edit = self.begin_seeded_terminator(edges)?;
        let instruction =
            self.link_instruction(&edit, void, InstructionKindData::Switch(payload), None);
        edit.complete();
        let block = self.into_block_to_terminate();
        Ok((
            block.retag_termination::<Terminated>(),
            SwitchInst::<Closed, B, W>::from_raw(
                instruction.to_erased().slot_trusting_same_module(),
                module_ref,
                void,
                Closed(()),
            ),
        ))
    }

    /// Produce a width-ERASED `switch <cond>, label <default> [...]`.
    /// Mirrors `IRBuilder::CreateSwitch`.
    ///
    /// Returns the terminated parent block plus an [`Open`]-typestate
    /// [`SwitchInst`]. The caller adds
    /// cases via [`SwitchInst::add_case`](SwitchInst::add_case)
    /// (chainable) and seals the case list with
    /// [`SwitchInst::finish`](SwitchInst::finish).
    ///
    /// `cond` is bound by [`IntoErasedValue`], so the condition's width is not
    /// pinned and `add_case` checks each case value at *runtime*
    /// ([`IrError::TypeMismatch`]). Prefer the typed
    /// [`switch`](Self::switch) where the width is statically
    /// known — it makes a wrong-width case a compile error. This form is
    /// what the `.ll` parser and the auto-SSA builder land on, since
    /// neither knows the condition's width until run time.
    ///
    /// The default target is guarded against **parameterised** blocks exactly
    /// as [`switch`](Self::switch)'s is; reach for
    /// [`switch_dyn_with_args`](Self::switch_dyn_with_args) when an
    /// edge needs to carry block arguments.
    pub fn switch_dyn<C, DefaultTarget, Name>(
        self,
        cond: C,
        default_target: DefaultTarget,
        name: Name,
    ) -> IrResult<TerminatedBlockSwitch<'m, 'ctx, R, B>>
    where
        Name: AsRef<str>,
        C: IntoErasedValue<'ctx, B>,
        DefaultTarget: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let default_target = self.plain_edge_target(default_target)?;
        let cond_v = cond.into_erased_value(self.mutable_ref())?;
        self.switch_seeded::<IntDyn, _, _>(cond_v.slot_trusting_same_module(), default_target, name)
    }

    /// Produce `indirectbr <addr>, [...]`. Mirrors
    /// `IRBuilder::CreateIndirectBr`.
    ///
    /// The address is bound by [`IntoPointerValue<'ctx, B>`](crate::IntoPointerValue),
    /// so a typed [`PointerValue`] is accepted directly while a typed
    /// non-pointer handle (e.g. [`IntValue<'ctx, i32, B>`](crate::IntValue))
    /// is a *compile* error — there is no `IntoPointerValue` impl for it. An
    /// erased [`Value`]/[`Argument`](crate::Argument)/[`Instruction`] address is still accepted
    /// but is pointer-checked at *build* time (returns [`Err`] if it is not a
    /// pointer) rather than deferring to [`verify()`](crate::Module::verify).
    ///
    /// Returns the terminated parent block plus an [`Open`]-typestate
    /// [`IndirectBrInst`]. The
    /// caller adds destinations via
    /// [`IndirectBrInst::add_destination`](IndirectBrInst::add_destination)
    pub fn indirectbr<A, Name>(
        self,
        address: A,
        name: Name,
    ) -> IrResult<TerminatedBlockIndirectBr<'m, 'ctx, R, B>>
    where
        Name: AsRef<str>,
        A: IntoPointerValue<'ctx, B>,
    {
        let addr_v = IsValue::as_erased(address.into_pointer_value(self.mutable_ref())?);
        let void_ty = self
            .module
            .void_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let payload = IndirectBrInstData::new(addr_v.slot_trusting_same_module());
        let inst =
            self.publish_instruction(void_ty, InstructionKindData::IndirectBr(payload), name)?;
        let module_ref = self.mutable_ref();
        let open = Open(self.module);
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            IndirectBrInst::<Open, B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                void_ty,
                open,
            ),
        ))
    }

    /// TYPED `invoke <ret-ty> <callee>(<args>) to label %normal unwind
    /// label %unwind`. Wrong arity / wrong argument types / wrong
    /// result use are compile errors; the invoke's return marker is
    /// derived from the callee. Mirrors `IRBuilder::CreateInvoke` with
    /// the callee schema statically pinned.
    pub fn invoke<Ret, Params, A, Normal, Unwind, Name, C: Capability>(
        self,
        callee: TypedFunctionValue<'ctx, Ret, Params, B, C>,
        args: A,
        normal_dest: Normal,
        unwind_dest: Unwind,
        name: Name,
    ) -> IrResult<TerminatedBlockTypedInvoke<'ctx, R, Ret, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        A: CallArgs<'ctx, Params, B>,
        Name: AsRef<str>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
    {
        self.invoke_with_config(
            callee,
            args,
            normal_dest,
            unwind_dest,
            CallSiteConfig::new(name.as_ref()),
        )
    }

    /// Produce a TYPED `invoke` with explicit call-site configuration.
    ///
    /// Neither the normal nor the unwind edge carries block arguments, so
    /// neither destination may be a **parameterised** block — both are checked
    /// before the terminator is emitted, with the same
    /// [`IrError::PhiArgArityMismatch`] [`br`](Self::br) reports.
    /// [`invoke_with_args`](Self::invoke_with_args) is the
    /// argument-carrying form; both `invoke` edges are mandatory, so it takes
    /// an argument list for each.
    pub fn invoke_with_config<Ret, Params, A, Normal, Unwind, C: Capability>(
        self,
        callee: TypedFunctionValue<'ctx, Ret, Params, B, C>,
        args: A,
        normal_dest: Normal,
        unwind_dest: Unwind,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<TerminatedBlockTypedInvoke<'ctx, R, Ret, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        A: CallArgs<'ctx, Params, B>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
    {
        // Boundary: the caller's callee handle, admitted before anything reads it.
        callee.as_function().slot_in(self.module.id())?;
        let normal_dest = self.plain_edge_target(normal_dest)?;
        let unwind_dest = self.plain_edge_target(unwind_dest)?;
        self.invoke_seeded(
            callee,
            args,
            TerminatorEdge::Plain(normal_dest),
            TerminatorEdge::Plain(unwind_dest),
            config,
        )
    }

    /// Produce a TYPED `invoke` whose normal and unwind edges each carry block
    /// arguments into their destination's parameters. The `invoke` member of
    /// the [`br_with_args`](Self::br_with_args) family: an edge and
    /// the values it carries move together, so a destination's parameter-phis
    /// cannot be left one incoming short.
    ///
    /// Both edges are mandatory on an `invoke`, so both are supplied, each as a
    /// `(destination, args)` pair — the same bundled-edge shape
    /// [`switch_with_args`](Self::switch_with_args) uses, and what
    /// keeps `invoke`'s own call arguments and result name from crowding the
    /// signature. Pass an empty slice for a destination that has no parameters.
    ///
    /// `args` is the *call*'s argument list (compile-time-checked against the
    /// callee schema `Params`, as in [`invoke`](Self::invoke));
    /// the slice inside each edge pair holds that edge's *block* arguments,
    /// checked for arity ([`IrError::PhiArgArityMismatch`]) and type
    /// ([`IrError::TypeIdentityMismatch`]) against the destination's leading head-phis
    /// before either edge is seeded and before the terminator is emitted.
    ///
    /// The normal edge is seeded first; as with
    /// [`cond_br_with_args`](Self::cond_br_with_args), this is not
    /// one atomic transaction across the two edges — a differing-value
    /// duplicate on a shared destination is rejected
    /// ([`IrError::AmbiguousPhiIncoming`]) after the first edge is recorded,
    /// and the `invoke` is never emitted.
    ///
    /// Consumes `self`; both destinations may be in any termination state.
    pub fn invoke_with_args<Ret, Params, A, Normal, Unwind, Name, C: Capability>(
        self,
        callee: TypedFunctionValue<'ctx, Ret, Params, B, C>,
        args: A,
        normal: (Normal, &[Value<'ctx, B>]),
        unwind: (Unwind, &[Value<'ctx, B>]),
        name: Name,
    ) -> IrResult<TerminatedBlockTypedInvoke<'ctx, R, Ret, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        A: CallArgs<'ctx, Params, B>,
        Name: AsRef<str>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.mutable_ref();
        let (normal_dest, normal_args) = normal;
        let (unwind_dest, unwind_args) = unwind;
        let normal_dest = normal_dest.into_basic_block_label(module_ref)?;
        let unwind_dest = unwind_dest.into_basic_block_label(module_ref)?;
        // Boundary: the caller's callee handle, admitted before any edge is
        // seeded.
        callee.as_function().slot_in(self.module.id())?;
        self.invoke_seeded(
            callee,
            args,
            TerminatorEdge::with_arguments(normal_dest, normal_args),
            TerminatorEdge::with_arguments(unwind_dest, unwind_args),
            CallSiteConfig::new(name.as_ref()),
        )
    }

    /// Admit both edge argument lists and the result name before seeding
    /// either list. PHI conflicts remain per-occurrence refusals.
    fn publish_invoke_edges(
        &self,
        result_type: TypeSlot,
        payload: PreparedCall,
        name: &str,
        edges: [TerminatorEdge<'ctx, '_, R, B>; 2],
    ) -> IrResult<Instruction<'ctx, Attached, B>> {
        if edges
            .iter()
            .all(|edge| matches!(edge, TerminatorEdge::Plain(_)))
        {
            return self.publish_instruction(result_type, payload, name);
        }
        for edge in &edges {
            if let TerminatorEdge::Arguments { values, .. } = edge {
                for argument in *values {
                    argument.slot_in(self.module.id())?;
                }
            }
        }
        let name = if !name.is_empty()
            && result_type != self.module.context().void()
            && let Some(parent) = self.positioned_block().parent_id()
        {
            let function =
                FunctionValue::<Dyn, B>::from_parts_unchecked(parent, self.mutable_ref());
            Some(function.data().symbol_table.prepare_local_name(name)?)
        } else {
            None
        };
        let edges = self.admit_edge_pair(edges)?;
        let edit = self.begin_seeded_terminator(edges.into_iter().flatten())?;
        let instruction = self.link_instruction(&edit, result_type, payload.into_kind(&edit), None);
        if let Some(name) = name {
            name.publish(&edit, instruction.slot_trusting_same_module());
        }
        edit.complete();
        Ok(instruction)
    }

    /// Build a typed invoke after both edge targets have been admitted.
    fn invoke_seeded<Ret, Params, A, C: Capability>(
        self,
        callee: TypedFunctionValue<'ctx, Ret, Params, B, C>,
        args: A,
        normal: TerminatorEdge<'ctx, '_, R, B>,
        unwind: TerminatorEdge<'ctx, '_, R, B>,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<TerminatedBlockTypedInvoke<'ctx, R, Ret, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
        A: CallArgs<'ctx, Params, B>,
    {
        let f = callee.as_function();
        if let Some(spelled) = config.call_site_fn_ty() {
            f.signature()
                .as_type()
                .read_only()
                .require_match(spelled.as_type())?;
        }
        let arg_ids = args
            .lower(self.mutable_ref(), CrateOnly(()))?
            .for_call(self.module, || f.signature())?;
        let (name, parts) = config.into_parts(self.module)?;
        let payload = PreparedCall::invoke(
            f.slot_trusting_same_module(),
            f.signature().slot_trusting_same_module(),
            arg_ids.into_slots(),
            normal.target().slot_trusting_same_module(),
            unwind.target().slot_trusting_same_module(),
            parts,
        )?;
        let ret_ty = f.return_type().slot_trusting_same_module();
        let inst = self.publish_invoke_edges(ret_ty, payload, &name, [normal, unwind])?;
        let module_ref = self.mutable_ref();
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            InvokeInst::<Dyn, B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                ret_ty,
            )
            .retag::<Ret::Marker>(),
        ))
    }

    /// Produce `invoke <ret-ty> <callee>(<args>) to label %normal
    /// unwind label %unwind`. Mirrors `IRBuilder::CreateInvoke`.
    pub fn invoke_dyn<R2, I, V, Normal, Unwind, Name, C: Capability>(
        self,
        callee: FunctionValue<'ctx, R2, B, C>,
        args: I,
        normal_dest: Normal,
        unwind_dest: Unwind,
        name: Name,
    ) -> IrResult<TerminatedBlockInvoke<'ctx, R, R2, B>>
    where
        Name: AsRef<str>,
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
    {
        self.invoke_dyn_with_config(
            callee,
            args,
            normal_dest,
            unwind_dest,
            CallSiteConfig::new(name.as_ref()),
        )
    }

    /// The `(function_type, return_type)` a call site should carry: the
    /// caller-spelled override from [`CallSiteConfig::call_site_type`] when
    /// present (mirroring `CallBase`'s own `FunctionType`), else the callee's
    /// declared signature.
    ///
    /// The override is the caller's handle, admitted here through the checked
    /// door: one from another module is [`IrError::ForeignType`]. The callee
    /// must already be admitted by the entry that received it.
    fn resolve_call_site_type<R2: ReturnMarker, C: Capability>(
        &self,
        callee: &FunctionValue<'ctx, R2, B, C>,
        config: &CallSiteConfig<'ctx, B>,
    ) -> IrResult<(FunctionType<'ctx, B, ReadOnly>, TypeSlot)> {
        match config.call_site_fn_ty() {
            Some(fn_ty) => {
                // Boundary: the caller's `call_site_type` override.
                fn_ty.slot_in(self.module.id())?;
                Ok((fn_ty, fn_ty.return_type().slot_trusting_same_module()))
            }
            None => Ok((
                callee.signature().read_only(),
                callee.return_type().slot_trusting_same_module(),
            )),
        }
    }

    /// Produce `invoke` with explicit call-site configuration.
    ///
    /// Both destinations are guarded against **parameterised** blocks exactly
    /// as [`invoke_with_config`](Self::invoke_with_config)'s are;
    /// [`invoke_dyn_with_args`](Self::invoke_dyn_with_args) is the
    /// argument-carrying form.
    pub fn invoke_dyn_with_config<R2, I, V, Normal, Unwind, C: Capability>(
        self,
        callee: FunctionValue<'ctx, R2, B, C>,
        args: I,
        normal_dest: Normal,
        unwind_dest: Unwind,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<TerminatedBlockInvoke<'ctx, R, R2, B>>
    where
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
    {
        // Boundary: the caller's callee handle, admitted before anything reads it.
        callee.slot_in(self.module.id())?;
        let normal_dest = self.plain_edge_target(normal_dest)?;
        let unwind_dest = self.plain_edge_target(unwind_dest)?;
        self.invoke_dyn_seeded(
            callee,
            args,
            TerminatorEdge::Plain(normal_dest),
            TerminatorEdge::Plain(unwind_dest),
            config,
        )
    }

    /// Produce an `invoke` whose normal and unwind edges each carry block
    /// arguments into their destination's parameters. Erased sibling of
    /// [`invoke_with_args`](Self::invoke_with_args) — see it for
    /// the edge/argument contract, which is identical; only the callee's
    /// schema is erased (the call arguments are checked against the callee's
    /// declared signature at run time, as in
    /// [`invoke_dyn`](Self::invoke_dyn)).
    pub fn invoke_dyn_with_args<R2, I, V, Normal, Unwind, Name, C: Capability>(
        self,
        callee: FunctionValue<'ctx, R2, B, C>,
        args: I,
        normal: (Normal, &[Value<'ctx, B>]),
        unwind: (Unwind, &[Value<'ctx, B>]),
        name: Name,
    ) -> IrResult<TerminatedBlockInvoke<'ctx, R, R2, B>>
    where
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Name: AsRef<str>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let module_ref = self.mutable_ref();
        let (normal_dest, normal_args) = normal;
        let (unwind_dest, unwind_args) = unwind;
        let normal_dest = normal_dest.into_basic_block_label(module_ref)?;
        let unwind_dest = unwind_dest.into_basic_block_label(module_ref)?;
        // Boundary: the caller's callee handle, admitted before any edge is
        // seeded.
        callee.slot_in(self.module.id())?;
        self.invoke_dyn_seeded(
            callee,
            args,
            TerminatorEdge::with_arguments(normal_dest, normal_args),
            TerminatorEdge::with_arguments(unwind_dest, unwind_args),
            CallSiteConfig::new(name.as_ref()),
        )
    }

    /// Build an erased invoke after both edge targets have been admitted.
    fn invoke_dyn_seeded<R2, I, V, C: Capability>(
        self,
        callee: FunctionValue<'ctx, R2, B, C>,
        args: I,
        normal: TerminatorEdge<'ctx, '_, R, B>,
        unwind: TerminatorEdge<'ctx, '_, R, B>,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<TerminatedBlockInvoke<'ctx, R, R2, B>>
    where
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
    {
        let callee_v = callee.as_erased();
        let (fn_ty, ret_ty) = self.resolve_call_site_type(&callee, &config)?;
        if config.call_site_fn_ty().is_some() {
            // The invoke handle retains R2. Erasing the callee to Dyn
            // explicitly permits a different result at this call site.
            crate::function::require_return_marker::<R2, _>(fn_ty.return_type())?;
        }
        let (name, parts) = config.into_parts(self.module)?;
        let arg_ids: Vec<ValueSlot> = args
            .into_iter()
            .map(|a| {
                a.into_erased_value(self.mutable_ref())
                    .map(|v| v.slot_trusting_same_module())
            })
            .collect::<IrResult<_>>()?;
        self.validate_call_site_args(fn_ty, &arg_ids)?;
        let payload = PreparedCall::invoke(
            callee_v.slot_trusting_same_module(),
            fn_ty.slot_trusting_same_module(),
            arg_ids,
            normal.target().slot_trusting_same_module(),
            unwind.target().slot_trusting_same_module(),
            parts,
        )?;
        let inst = self.publish_invoke_edges(ret_ty, payload, &name, [normal, unwind])?;
        let module_ref = self.mutable_ref();
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            InvokeInst::<Dyn, B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                ret_ty,
            )
            .retag::<R2>(),
        ))
    }

    /// `invoke` through a function-pointer value (D3 dyn form of
    /// [`Self::invoke_dyn_with_config`]): the call-site function type
    /// is supplied explicitly, mirroring `IRBuilder::CreateInvoke(FunctionType*,
    /// Value* Callee, ...)`. Used by the parser for `invoke ... %fp(...)`.
    ///
    /// The operands go through the checks [`call_erased`](Self::call_erased)
    /// runs: a [`CallSiteConfig::call_site_type`] override wins over the
    /// spelled `fn_ty`, the arguments are validated against whichever type
    /// that leaves, and the marker `R2` must describe its return type or the
    /// build fails with [`IrError::ReturnTypeMismatch`].
    ///
    /// Both destinations are guarded against **parameterised** blocks like
    /// every other plain terminator edge. There is no argument-carrying twin
    /// for the *indirect*-callee shape (recorded in `docs/future-work.md`), so
    /// a parameterised destination is reachable only through
    /// [`invoke_dyn_with_args`](Self::invoke_dyn_with_args), whose
    /// callee is a named function.
    pub fn indirect_invoke_dyn_with_config<R2, I, V, Normal, Unwind, Callee>(
        self,
        callee: Callee,
        fn_ty: FunctionType<'ctx, B, impl Capability>,
        args: I,
        normal_dest: Normal,
        unwind_dest: Unwind,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<TerminatedBlockInvoke<'ctx, R, R2, B>>
    where
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
        Callee: IntoPointerValue<'ctx, B>,
    {
        let callee = callee.into_pointer_value(self.mutable_ref())?;
        let ErasedCallOperands {
            fn_ty,
            return_ty: ret_ty,
            callee,
            args: arg_ids,
        } = admit_erased_call_operands::<R2, B, I, V>(
            self.mutable_ref(),
            fn_ty,
            IsValue::as_erased(callee),
            args,
            &config,
        )?;
        let normal_dest = self.plain_edge_target(normal_dest)?;
        let unwind_dest = self.plain_edge_target(unwind_dest)?;
        let (name, parts) = config.into_parts(self.module)?;
        let payload = PreparedCall::invoke(
            callee,
            fn_ty.slot_trusting_same_module(),
            arg_ids,
            normal_dest.slot_trusting_same_module(),
            unwind_dest.slot_trusting_same_module(),
            parts,
        )?;
        let inst = self.publish_instruction(ret_ty, payload, name)?;
        let module_ref = self.mutable_ref();
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            InvokeInst::<Dyn, B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                ret_ty,
            )
            .retag::<R2>(),
        ))
    }

    /// Produce an `invoke` whose callee is an inline-assembly value.
    pub fn inline_asm_invoke<R2, I, V, Normal, Unwind, Name>(
        self,
        asm: InlineAsm<'ctx, B>,
        args: I,
        normal_dest: Normal,
        unwind_dest: Unwind,
        name: Name,
    ) -> IrResult<TerminatedBlockInvoke<'ctx, R, R2, B>>
    where
        Name: AsRef<str>,
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
    {
        self.inline_asm_invoke_with_config(
            asm,
            args,
            normal_dest,
            unwind_dest,
            CallSiteConfig::new(name.as_ref()),
        )
    }

    /// Produce an inline-assembly `invoke` with explicit call-site configuration.
    ///
    /// The call site's type is the asm's own function type unless a
    /// [`CallSiteConfig::call_site_type`] override says otherwise, which wins
    /// as it does in [`call_erased`](Self::call_erased); the arguments and the
    /// marker `R2` are checked against the type that leaves.
    ///
    /// Both destinations are guarded against **parameterised** blocks like
    /// every other plain terminator edge; as with the indirect-callee form
    /// there is no argument-carrying twin for an inline-asm callee.
    pub fn inline_asm_invoke_with_config<R2, I, V, Normal, Unwind>(
        self,
        asm: InlineAsm<'ctx, B>,
        args: I,
        normal_dest: Normal,
        unwind_dest: Unwind,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<TerminatedBlockInvoke<'ctx, R, R2, B>>
    where
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Normal: IntoBasicBlockLabel<'ctx, R, B>,
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
    {
        // Boundary: the caller's inline-asm handle, admitted before its
        // function type is read.
        asm.as_erased().slot_in(self.module.id())?;
        let ErasedCallOperands {
            fn_ty,
            return_ty: ret_ty,
            callee,
            args: arg_ids,
        } = admit_erased_call_operands::<R2, B, I, V>(
            self.mutable_ref(),
            asm.function_type(),
            asm.as_erased(),
            args,
            &config,
        )?;
        let normal_dest = self.plain_edge_target(normal_dest)?;
        let unwind_dest = self.plain_edge_target(unwind_dest)?;
        let (name, parts) = config.into_parts(self.module)?;
        let payload = PreparedCall::invoke(
            callee,
            fn_ty.slot_trusting_same_module(),
            arg_ids,
            normal_dest.slot_trusting_same_module(),
            unwind_dest.slot_trusting_same_module(),
            parts,
        )?;
        let inst = self.publish_instruction(ret_ty, payload, name)?;
        let module_ref = self.mutable_ref();
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            InvokeInst::<Dyn, B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                ret_ty,
            )
            .retag::<R2>(),
        ))
    }

    /// Produce `callbr <ret-ty> <callee>(<args>) to label %default
    /// [label %indirect1, ...]`. Mirrors `IRBuilder::CreateCallBr`.
    pub fn callbr<R2, I, V, Callee, Default, Indirects, Indirect, Name>(
        self,
        callee: Callee,
        args: I,
        default_dest: Default,
        indirect_dests: Indirects,
        name: Name,
    ) -> IrResult<(BasicBlock<'ctx, R, Terminated, B>, CallBrInst<'ctx, B>)>
    where
        Name: AsRef<str>,
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Callee: IntoCallee<'ctx, R2, B>,
        Default: IntoBasicBlockLabel<'ctx, R, B>,
        Indirects: IntoIterator<Item = Indirect>,
        Indirect: IntoBasicBlockLabel<'ctx, R, B>,
    {
        let callee = callee.into_callee(self.mutable_ref())?;
        self.callbr_with_config(
            callee,
            args,
            default_dest,
            indirect_dests,
            CallSiteConfig::new(name.as_ref()),
        )
    }

    /// Produce `callbr` with explicit call-site configuration.
    ///
    /// The default destination and every indirect destination are guarded
    /// against **parameterised** blocks like every other plain terminator
    /// edge. `callbr` has no argument-carrying form — its indirect edges are
    /// taken by inline assembly at run time, so there is nothing to hang a
    /// per-edge argument list on — so a parameterised destination is rejected
    /// outright ([`IrError::PhiArgArityMismatch`]), the same way an
    /// `indirectbr` destination is.
    pub fn callbr_with_config<R2, I, V, Default, Indirects, Indirect, C: Capability>(
        self,
        callee: FunctionValue<'ctx, R2, B, C>,
        args: I,
        default_dest: Default,
        indirect_dests: Indirects,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<(BasicBlock<'ctx, R, Terminated, B>, CallBrInst<'ctx, B>)>
    where
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Default: IntoBasicBlockLabel<'ctx, R, B>,
        Indirects: IntoIterator<Item = Indirect>,
        Indirect: IntoBasicBlockLabel<'ctx, R, B>,
    {
        // Boundary: the caller's callee handle, admitted before anything reads it.
        callee.slot_in(self.module.id())?;
        let default_dest = self.plain_edge_target(default_dest)?;
        let callee_v = callee.as_erased();
        let (fn_ty, ret_ty) = self.resolve_call_site_type(&callee, &config)?;
        let (name, parts) = config.into_parts(self.module)?;
        let arg_ids: Vec<ValueSlot> = args
            .into_iter()
            .map(|a| {
                a.into_erased_value(self.mutable_ref())
                    .map(|v| v.slot_trusting_same_module())
            })
            .collect::<IrResult<_>>()?;
        self.validate_call_site_args(fn_ty, &arg_ids)?;
        let indirect_ids: Vec<ValueSlot> = indirect_dests
            .into_iter()
            .map(|d| {
                self.plain_edge_target(d)
                    .map(|l| l.slot_trusting_same_module())
            })
            .collect::<IrResult<_>>()?;
        let payload = PreparedCall::call_br(
            callee_v.slot_trusting_same_module(),
            fn_ty.slot_trusting_same_module(),
            arg_ids,
            default_dest.slot_trusting_same_module(),
            indirect_ids,
            parts,
        )?;
        let inst = self.publish_instruction(ret_ty, payload, name)?;
        let module_ref = self.mutable_ref();
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            CallBrInst::<B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                ret_ty,
            ),
        ))
    }

    /// `callbr` through a function-pointer **value**, with the call-site
    /// function type supplied explicitly — the D3 dyn form of
    /// [`callbr_with_config`](Self::callbr_with_config), and the twin of
    /// [`indirect_invoke_dyn_with_config`](Self::indirect_invoke_dyn_with_config).
    ///
    /// Upstream has no separate entry point: `LLParser::parseCallBr` resolves
    /// its callee through the same `convertValIDToValue` path `parseCall` uses
    /// and stores whatever `Value *` comes back, so a `callbr` operand may be a
    /// function pointer or a not-yet-defined forward reference just as a
    /// `call`'s may. Whether that is *valid* is
    /// `Verifier::visitCallBrInst`'s question — `Check(CBI.getCalledFunction(),
    /// "Callbr: indirect function / invalid signature")` — not the builder's.
    ///
    /// A [`CallSiteConfig::call_site_type`] override wins over the spelled
    /// `fn_ty`, as in [`call_erased`](Self::call_erased), and the arguments are
    /// validated against whichever type that leaves.
    ///
    /// Every destination is guarded against **parameterised** blocks, exactly
    /// as in [`callbr_with_config`](Self::callbr_with_config).
    pub fn indirect_callbr_with_config<I, V, Default, Indirects, Indirect, Callee>(
        self,
        callee: Callee,
        fn_ty: FunctionType<'ctx, B, impl Capability>,
        args: I,
        default_dest: Default,
        indirect_dests: Indirects,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<(BasicBlock<'ctx, R, Terminated, B>, CallBrInst<'ctx, B>)>
    where
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Default: IntoBasicBlockLabel<'ctx, R, B>,
        Indirects: IntoIterator<Item = Indirect>,
        Indirect: IntoBasicBlockLabel<'ctx, R, B>,
        Callee: IntoPointerValue<'ctx, B>,
    {
        let callee = callee.into_pointer_value(self.mutable_ref())?;
        // A `callbr` view carries no return marker, so `Dyn` asks nothing of
        // the return type.
        let ErasedCallOperands {
            fn_ty,
            return_ty: ret_ty,
            callee,
            args: arg_ids,
        } = admit_erased_call_operands::<Dyn, B, I, V>(
            self.mutable_ref(),
            fn_ty,
            IsValue::as_erased(callee),
            args,
            &config,
        )?;
        let default_dest = self.plain_edge_target(default_dest)?;
        let indirect_ids: Vec<ValueSlot> = indirect_dests
            .into_iter()
            .map(|d| {
                self.plain_edge_target(d)
                    .map(|l| l.slot_trusting_same_module())
            })
            .collect::<IrResult<_>>()?;
        let (name, parts) = config.into_parts(self.module)?;
        let payload = PreparedCall::call_br(
            callee,
            fn_ty.slot_trusting_same_module(),
            arg_ids,
            default_dest.slot_trusting_same_module(),
            indirect_ids,
            parts,
        )?;
        let inst = self.publish_instruction(ret_ty, payload, name)?;
        let module_ref = self.mutable_ref();
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            CallBrInst::<B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                ret_ty,
            ),
        ))
    }

    /// Produce a `callbr` whose callee is an inline-assembly value.
    pub fn inline_asm_callbr<R2, I, V, Default, Indirects, Indirect, Name>(
        self,
        asm: InlineAsm<'ctx, B>,
        args: I,
        default_dest: Default,
        indirect_dests: Indirects,
        name: Name,
    ) -> IrResult<(BasicBlock<'ctx, R, Terminated, B>, CallBrInst<'ctx, B>)>
    where
        Name: AsRef<str>,
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Default: IntoBasicBlockLabel<'ctx, R, B>,
        Indirects: IntoIterator<Item = Indirect>,
        Indirect: IntoBasicBlockLabel<'ctx, R, B>,
    {
        self.inline_asm_callbr_with_config::<R2, _, _, _, _, _>(
            asm,
            args,
            default_dest,
            indirect_dests,
            CallSiteConfig::new(name.as_ref()),
        )
    }

    /// Produce an inline-assembly `callbr` with explicit call-site configuration.
    ///
    /// The call site's type is the asm's own function type unless a
    /// [`CallSiteConfig::call_site_type`] override says otherwise, which wins
    /// as it does in [`call_erased`](Self::call_erased); the arguments and the
    /// marker `R2` are checked against the type that leaves.
    ///
    /// Every destination is guarded against **parameterised** blocks, exactly
    /// as in [`callbr_with_config`](Self::callbr_with_config).
    pub fn inline_asm_callbr_with_config<R2, I, V, Default, Indirects, Indirect>(
        self,
        asm: InlineAsm<'ctx, B>,
        args: I,
        default_dest: Default,
        indirect_dests: Indirects,
        config: CallSiteConfig<'ctx, B>,
    ) -> IrResult<(BasicBlock<'ctx, R, Terminated, B>, CallBrInst<'ctx, B>)>
    where
        R2: ReturnMarker,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Default: IntoBasicBlockLabel<'ctx, R, B>,
        Indirects: IntoIterator<Item = Indirect>,
        Indirect: IntoBasicBlockLabel<'ctx, R, B>,
    {
        // Boundary: the caller's inline-asm handle, admitted before its
        // function type is read.
        asm.as_erased().slot_in(self.module.id())?;
        let ErasedCallOperands {
            fn_ty,
            return_ty: ret_ty,
            callee,
            args: arg_ids,
        } = admit_erased_call_operands::<R2, B, I, V>(
            self.mutable_ref(),
            asm.function_type(),
            asm.as_erased(),
            args,
            &config,
        )?;
        let default_dest = self.plain_edge_target(default_dest)?;
        let indirect_ids: Vec<ValueSlot> = indirect_dests
            .into_iter()
            .map(|d| {
                self.plain_edge_target(d)
                    .map(|l| l.slot_trusting_same_module())
            })
            .collect::<IrResult<_>>()?;
        let (name, parts) = config.into_parts(self.module)?;
        let payload = PreparedCall::call_br(
            callee,
            fn_ty.slot_trusting_same_module(),
            arg_ids,
            default_dest.slot_trusting_same_module(),
            indirect_ids,
            parts,
        )?;
        let inst = self.publish_instruction(ret_ty, payload, name)?;
        let module_ref = self.mutable_ref();
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            CallBrInst::<B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                ret_ty,
            ),
        ))
    }
}

// The exception-handling pads are no terminators, so every positioned state
// builds them.
impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Produce `landingpad <ty>`. Mirrors `IRBuilder::CreateLandingPad`.
    /// Returns an [`Open`]-typestate
    /// handle; the caller adds clauses with `add_catch_clause` /
    /// `add_filter_clause` and seals the list with `finish`.
    pub fn landingpad<Name>(
        &self,
        result_ty: Type<'ctx, B, impl Capability>,
        cleanup: bool,
        name: Name,
    ) -> IrResult<LandingPadInst<'ctx, Open<'_>, B>>
    where
        Name: AsRef<str>,
    {
        // Boundary: the caller's result type, admitted before the append.
        let result_slot = result_ty.slot_in(self.module.id())?;
        let payload = LandingPadInstData::new(cleanup);
        let inst =
            self.publish_instruction(result_slot, InstructionKindData::LandingPad(payload), name)?;
        Ok(LandingPadInst::<Open, B>::from_raw(
            inst.to_erased().slot_trusting_same_module(),
            self.mutable_ref(),
            result_slot,
            Open(self.module),
        ))
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Terminating,
    R: ReturnMarker,
{
    /// Produce `resume <ty> <value>`. Mirrors `IRBuilder::CreateResume`.
    /// The `value` is typically a previously-built `landingpad` result.
    pub fn resume<V, Name>(self, value: V, name: Name) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        Name: AsRef<str>,
        V: IntoErasedValue<'ctx, B>,
    {
        let v = value.into_erased_value(self.mutable_ref())?;
        let void_ty = self
            .module
            .void_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let payload = ResumeInstData::new(v.slot_trusting_same_module());
        let inst = self.publish_instruction(void_ty, InstructionKindData::Resume(payload), name)?;
        let bb = self.into_block_to_terminate();
        Ok((bb.retag_termination::<Terminated>(), inst))
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Produce `cleanuppad within <parent> [<args>]`. Mirrors
    /// `IRBuilder::CreateCleanupPad`.
    pub fn cleanup_pad<I, V, Pad, Name>(
        &self,
        parent_pad: Pad,
        args: I,
        name: Name,
    ) -> IrResult<CleanupPadInst<'ctx, B>>
    where
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Name: AsRef<str>,
        Pad: IntoErasedValue<'ctx, B>,
    {
        let parent_pad = parent_pad.into_erased_value(self.mutable_ref())?;
        self.cleanup_pad_raw(Some(parent_pad.slot_trusting_same_module()), args, name)
    }

    /// Produce `cleanuppad within none [<args>]`. Mirrors
    /// `IRBuilder::CreateCleanupPad`.
    pub fn cleanup_pad_within_none<I, V, Name>(
        &self,
        args: I,
        name: Name,
    ) -> IrResult<CleanupPadInst<'ctx, B>>
    where
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Name: AsRef<str>,
    {
        self.cleanup_pad_raw(None, args, name)
    }

    fn cleanup_pad_raw<I, V, Name>(
        &self,
        parent_id: Option<ValueSlot>,
        args: I,
        name: Name,
    ) -> IrResult<CleanupPadInst<'ctx, B>>
    where
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Name: AsRef<str>,
    {
        let arg_ids: Vec<ValueSlot> = args
            .into_iter()
            .map(|a| {
                a.into_erased_value(self.mutable_ref())
                    .map(|v| v.slot_trusting_same_module())
            })
            .collect::<IrResult<_>>()?;
        let payload = CleanupPadInstData::new(parent_id, arg_ids);
        let token_ty = self
            .module
            .token_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let inst =
            self.publish_instruction(token_ty, InstructionKindData::CleanupPad(payload), name)?;
        Ok(CleanupPadInst::<B>::from_raw(
            inst.to_erased().slot_trusting_same_module(),
            self.mutable_ref(),
            token_ty,
        ))
    }

    /// Produce `catchpad within <catchswitch> [<args>]`. Mirrors
    /// `IRBuilder::CreateCatchPad`.
    pub fn catch_pad<I, V, Switch, Name>(
        &self,
        catch_switch: Switch,
        args: I,
        name: Name,
    ) -> IrResult<CatchPadInst<'ctx, B>>
    where
        Name: AsRef<str>,
        I: IntoIterator<Item = V>,
        V: IntoErasedValue<'ctx, B>,
        Switch: IntoErasedValue<'ctx, B>,
    {
        let catch_switch = catch_switch.into_erased_value(self.mutable_ref())?;
        let arg_ids: Vec<ValueSlot> = args
            .into_iter()
            .map(|a| {
                a.into_erased_value(self.mutable_ref())
                    .map(|v| v.slot_trusting_same_module())
            })
            .collect::<IrResult<_>>()?;
        let payload =
            CatchPadInstData::new(Some(catch_switch.slot_trusting_same_module()), arg_ids);
        let token_ty = self
            .module
            .token_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let inst =
            self.publish_instruction(token_ty, InstructionKindData::CatchPad(payload), name)?;
        Ok(CatchPadInst::<B>::from_raw(
            inst.to_erased().slot_trusting_same_module(),
            self.mutable_ref(),
            token_ty,
        ))
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Terminating,
    R: ReturnMarker,
{
    /// Produce `catchret from <catchpad> to label <bb>`. Mirrors
    /// `IRBuilder::CreateCatchRet`.
    pub fn catch_ret<Target, Pad, Name>(
        self,
        catch_pad: Pad,
        target: Target,
        name: Name,
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        Name: AsRef<str>,
        Target: IntoBasicBlockLabel<'ctx, R, B>,
        Pad: IntoErasedValue<'ctx, B>,
    {
        let catch_pad = catch_pad.into_erased_value(self.mutable_ref())?;
        let target = target.into_basic_block_label(self.mutable_ref())?;
        let void_ty = self
            .module
            .void_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let payload = CatchReturnInstData::new(
            catch_pad.slot_trusting_same_module(),
            target.slot_trusting_same_module(),
        );
        let inst =
            self.publish_instruction(void_ty, InstructionKindData::CatchReturn(payload), name)?;
        let bb = self.into_block_to_terminate();
        Ok((bb.retag_termination::<Terminated>(), inst))
    }

    /// Produce `cleanupret from <cleanuppad> unwind label <bb>`.
    /// Mirrors `IRBuilder::CreateCleanupRet`.
    pub fn cleanup_ret<Unwind, Pad, Name>(
        self,
        cleanup_pad: Pad,
        unwind_dest: Unwind,
        name: Name,
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
        Name: AsRef<str>,
        Pad: IntoErasedValue<'ctx, B>,
    {
        let cleanup_pad = cleanup_pad.into_erased_value(self.mutable_ref())?;
        let unwind_dest = unwind_dest.into_basic_block_label(self.mutable_ref())?;
        self.cleanup_ret_raw(
            cleanup_pad.slot_trusting_same_module(),
            Some(unwind_dest.slot_trusting_same_module()),
            name,
        )
    }

    /// Produce `cleanupret from <cleanuppad> unwind to caller`.
    /// Mirrors `IRBuilder::CreateCleanupRet`.
    pub fn cleanup_ret_to_caller<Pad, Name>(
        self,
        cleanup_pad: Pad,
        name: Name,
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        Name: AsRef<str>,
        Pad: IntoErasedValue<'ctx, B>,
    {
        let cleanup_pad = cleanup_pad.into_erased_value(self.mutable_ref())?;
        self.cleanup_ret_raw(cleanup_pad.slot_trusting_same_module(), None, name)
    }

    fn cleanup_ret_raw<Name>(
        self,
        cleanup_pad_id: ValueSlot,
        unwind_id: Option<ValueSlot>,
        name: Name,
    ) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        Name: AsRef<str>,
    {
        let void_ty = self
            .module
            .void_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let payload = CleanupReturnInstData::new(cleanup_pad_id, unwind_id);
        let inst =
            self.publish_instruction(void_ty, InstructionKindData::CleanupReturn(payload), name)?;
        let bb = self.into_block_to_terminate();
        Ok((bb.retag_termination::<Terminated>(), inst))
    }

    /// Produce `catchswitch within <parent> [...] unwind label <bb>`.
    /// Mirrors `IRBuilder::CreateCatchSwitch`.
    pub fn catch_switch<Unwind, Pad, Name>(
        self,
        parent_pad: Pad,
        unwind_dest: Unwind,
        name: Name,
    ) -> IrResult<TerminatedBlockCatchSwitch<'m, 'ctx, R, B>>
    where
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
        Name: AsRef<str>,
        Pad: IntoErasedValue<'ctx, B>,
    {
        let parent_pad = parent_pad.into_erased_value(self.mutable_ref())?;
        let unwind_dest = unwind_dest.into_basic_block_label(self.mutable_ref())?;
        Ok(self.catch_switch_raw(
            Some(parent_pad.slot_trusting_same_module()),
            Some(unwind_dest.slot_trusting_same_module()),
            name,
        )?)
    }

    /// Produce `catchswitch within <parent> [...] unwind to caller`.
    /// Mirrors `IRBuilder::CreateCatchSwitch`.
    pub fn catch_switch_to_caller<Pad, Name>(
        self,
        parent_pad: Pad,
        name: Name,
    ) -> IrResult<TerminatedBlockCatchSwitch<'m, 'ctx, R, B>>
    where
        Name: AsRef<str>,
        Pad: IntoErasedValue<'ctx, B>,
    {
        let parent_pad = parent_pad.into_erased_value(self.mutable_ref())?;
        Ok(self.catch_switch_raw(Some(parent_pad.slot_trusting_same_module()), None, name)?)
    }

    /// Produce `catchswitch within none [...] unwind label <bb>`.
    /// Mirrors `IRBuilder::CreateCatchSwitch`.
    pub fn catch_switch_within_none<Unwind, Name>(
        self,
        unwind_dest: Unwind,
        name: Name,
    ) -> IrResult<TerminatedBlockCatchSwitch<'m, 'ctx, R, B>>
    where
        Unwind: IntoBasicBlockLabel<'ctx, R, B>,
        Name: AsRef<str>,
    {
        let unwind_dest = unwind_dest.into_basic_block_label(self.mutable_ref())?;
        Ok(self.catch_switch_raw(None, Some(unwind_dest.slot_trusting_same_module()), name)?)
    }

    /// Produce `catchswitch within none [...] unwind to caller`. Mirrors
    /// `IRBuilder::CreateCatchSwitch`. With no parent pad and no unwind block
    /// only name admission and publication can fail.
    pub fn catch_switch_within_none_to_caller<Name>(
        self,
        name: Name,
    ) -> Result<TerminatedBlockCatchSwitch<'m, 'ctx, R, B>, crate::NamedPublicationError>
    where
        Name: AsRef<str>,
    {
        self.catch_switch_raw(None, None, name)
    }

    fn catch_switch_raw<Name>(
        self,
        parent_id: Option<ValueSlot>,
        unwind_id: Option<ValueSlot>,
        name: Name,
    ) -> Result<TerminatedBlockCatchSwitch<'m, 'ctx, R, B>, crate::NamedPublicationError>
    where
        Name: AsRef<str>,
    {
        let token_ty = self
            .module
            .token_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let payload = CatchSwitchInstData::new(parent_id, unwind_id);
        let inst = self.append_admitted_value(
            token_ty,
            InstructionKindData::CatchSwitch(payload),
            name.as_ref(),
        )?;
        let module_ref = self.mutable_ref();
        let open = Open(self.module);
        let bb = self.into_block_to_terminate();
        Ok((
            bb.retag_termination::<Terminated>(),
            CatchSwitchInst::<Open, B>::from_raw(
                inst.to_erased().slot_trusting_same_module(),
                module_ref,
                token_ty,
                open,
            ),
        ))
    }

    /// Produce `unreachable` unless the owner refuses publication.
    pub fn unreachable(self) -> Result<TerminatedBlockInst<'ctx, R, B>, crate::PublicationError> {
        let inst = self.publish_void(InstructionKindData::Unreachable(UnreachableInstData))?;
        let bb = self.into_block_to_terminate();
        Ok((bb.retag_termination::<Terminated>(), inst))
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    // ---- Internal helpers ----

    /// Single-instruction publication for the ordinary fallible builders.
    /// Void instructions have no binding in the local symbol table.
    fn publish_instruction<N: AsRef<str>>(
        &self,
        ty: TypeSlot,
        kind: impl IntoInstructionKind,
        name: N,
    ) -> IrResult<Instruction<'ctx, Attached, B>> {
        let name = name.as_ref();
        let requested = if !name.is_empty() && Type::<B, ReadOnly>::new(ty, self.module).is_void() {
            ""
        } else {
            name
        };
        self.append_checked_value(ty, kind, requested)
    }

    /// Void instructions bypass name admission. Only ordinary builders
    /// can call this helper, so the protected geometry check is inapplicable.
    fn publish_void(
        &self,
        kind: InstructionKindData,
    ) -> Result<Instruction<'ctx, Attached, B>, crate::PublicationError> {
        self.append_unnamed_value(self.module.context().void(), kind)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Positioning,
    R: ReturnMarker,
{
    /// Current insertion block. Always populated in either positioned
    /// state.
    #[inline]
    fn positioned_block(&self) -> &BasicBlock<'ctx, R, Unterminated, B> {
        match self.insert_block.as_ref() {
            Some(bb) => bb,
            None => unreachable!("a positioned builder always has an insertion block (invariant)"),
        }
    }

    /// `ty` as a [`SizedType`], or [`IrError::UnsizedType`] where upstream's
    /// `getABITypeAlign` / `getPrefTypeAlign` assert `Ty->isSized()`.
    fn sized(&self, ty: TypeSlot) -> IrResult<SizedType<'ctx, B>> {
        SizedType::try_from(Type::new(ty, self.mutable_ref()))
    }

    /// Materialise the ABI alignment on loads and stores, like LLVM
    /// `IRBuilderBase::computeLoadStoreDefaultAlign`.
    fn default_abi_align(&self, ty: SizedType<'ctx, B>) -> MaybeAlign {
        MaybeAlign::new(self.module.data_layout().abi_type_align(ty))
    }

    /// Materialise the preferred alignment on an allocation, like LLVM
    /// `IRBuilderBase::computeAllocaDefaultAlign`.
    fn default_pref_align(&self, ty: SizedType<'ctx, B>) -> MaybeAlign {
        MaybeAlign::new(self.module.data_layout().pref_type_align(ty))
    }

    fn alloca_addr_space(&self) -> crate::AddressSpace {
        self.module.data_layout().alloca_addr_space()
    }

    /// Register the schema's physical type in this writer's owner.
    fn schema_ir_type<T: IrField>(&self) -> IrResult<Type<'ctx, B>> {
        self.mutable_ref()
            .mint_layout::<T::Layout>(self.publication_authority())
    }

    fn append_checked_integer<W: IntWidth>(
        &self,
        ty: IntType<'ctx, W, B>,
        kind: InstructionKindData,
        requested: &str,
    ) -> IrResult<IntValue<'ctx, W, B>> {
        let instruction =
            self.append_checked_value(ty.slot_trusting_same_module(), kind, requested)?;
        Ok(IntValue::from_value_unchecked(instruction.to_erased()))
    }

    fn append_checked_value(
        &self,
        ty: TypeSlot,
        kind: impl IntoInstructionKind,
        requested: &str,
    ) -> IrResult<Instruction<'ctx, Attached, B>> {
        if S::CHECK_AVAILABILITY {
            self.require_ordinary_insertion()?;
        }
        self.append_admitted_value(ty, kind, requested)
            .map_err(Into::into)
    }

    fn append_admitted_value(
        &self,
        ty: TypeSlot,
        kind: impl IntoInstructionKind,
        requested: &str,
    ) -> Result<Instruction<'ctx, Attached, B>, crate::NamedPublicationError> {
        if requested.is_empty() {
            return self.append_unnamed_value(ty, kind).map_err(Into::into);
        }
        if let Some(parent) = self.positioned_block().parent_id() {
            let function =
                FunctionValue::<Dyn, B>::from_parts_unchecked(parent, self.mutable_ref());
            return function.data().symbol_table.insert_local_name(
                self.publication_authority(),
                S::writer_revision(&self.publication),
                requested,
                |edit, name| {
                    let instruction =
                        self.link_instruction(edit, ty, kind.into_kind(edit), Some(name));
                    Ok((instruction.slot_trusting_same_module(), instruction))
                },
            );
        }
        self.append_unnamed_value(ty, kind).map_err(Into::into)
    }

    fn append_unnamed_value(
        &self,
        ty: TypeSlot,
        kind: impl IntoInstructionKind,
    ) -> Result<Instruction<'ctx, Attached, B>, crate::PublicationError> {
        self.append_unnamed_value_with(|edit| (ty, kind.into_kind(edit)))
    }

    fn append_unnamed_value_with(
        &self,
        payload: impl FnOnce(&crate::module::PendingSemanticEdit<'_>) -> (TypeSlot, InstructionKindData),
    ) -> Result<Instruction<'ctx, Attached, B>, crate::PublicationError> {
        let edit = self
            .publication_authority()
            .begin_publication(S::writer_revision(&self.publication))?;
        let (ty, kind) = payload(&edit);
        let instruction = self.link_instruction(&edit, ty, kind, None);
        edit.complete();
        Ok(instruction)
    }

    fn link_instruction(
        &self,
        edit: &crate::module::PendingSemanticEdit<'_>,
        ty: TypeSlot,
        kind: InstructionKindData,
        name: Option<String>,
    ) -> Instruction<'ctx, Attached, B> {
        let bb = self.positioned_block();
        // The insert block came from an infallible positioning call, which
        // cannot refuse a block of another module.
        // boundary (F1): refused by Task 26
        let bb_id = bb.to_erased().slot_trusting_same_module();
        // The operands' uses are registered as the instruction is created,
        // and its name is entered in the function's table below, once it is
        // in a block.
        let at_phi_head = matches!(kind, InstructionKindData::Phi(_));
        let id = push_instruction(edit, ty, Some(bb_id), kind, name);
        #[cfg(test)]
        if self.module.require_coherent().is_err() {
            emission_fault_tests::interrupt_publication(self.module.id());
        }
        match self.insert_before {
            _ if at_phi_head => bb.insert_instruction_at_phi_head(edit, id),
            Some(anchor) => {
                // Mirrors `IRBuilder::SetInsertPoint(Instruction*)`: new
                // instruction is inserted before the anchor.
                if bb.insert_instruction_before(edit, id, anchor).is_err() {
                    unreachable!(
                        "a builder's anchor stays in its block while the builder holds \
                         the layout token (invariant)"
                    );
                }
            }
            None => bb.append_instruction(edit, id),
        }
        Instruction::from_parts(id, self.mutable_ref())
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Append a floating-point result using the admitted operand's type.
    fn append_fp_like<K: FloatKind, N: AsRef<str>>(
        &self,
        like: FloatValue<'ctx, K, B>,
        kind: InstructionKindData,
        name: N,
    ) -> IrResult<FloatValue<'ctx, K, B>> {
        // Internal: `like` is an operand its caller has already admitted.
        let inst = self.publish_instruction(like.ty().slot_trusting_same_module(), kind, name)?;
        Ok(FloatValue::<K, B>::from_value_unchecked(inst.to_erased()))
    }

    /// Append `kind` at `ty` and wrap the result as width-`W`.
    ///
    /// Sound by construction: the instruction is created AT `ty`, and
    /// `ty: IntType<'ctx, W, B>` is W-typed by construction (`W::ir_type()` or a checked
    /// narrow), so the result is W-typed. The sanctioned constructor for results whose type
    /// comes from a typed DESTINATION handle -- casts, comparisons at a fixed `i1`, loads --
    /// removing the `from_value_unchecked` assertion at the call site
    /// (docs/design/unforgeable-markers-design.md, census pattern 2).
    fn append_int_at<W: IntWidth, N: AsRef<str>>(
        &self,
        ty: IntType<'ctx, W, B>,
        kind: InstructionKindData,
        name: N,
    ) -> IrResult<IntValue<'ctx, W, B>> {
        // Internal: every caller mints `ty`, or admits a caller's type at its
        // own entry before any folder or append sees it.
        let inst = self.publish_instruction(ty.slot_trusting_same_module(), kind, name)?;
        Ok(IntValue::<W, B>::from_value_unchecked(inst.to_erased()))
    }

    /// Float analogue of `append_int_at`. Sound: appended at `ty`, `ty: FloatType<'ctx, K, B>`
    /// is K-typed by construction.
    fn append_fp_at<K: FloatKind, N: AsRef<str>>(
        &self,
        ty: FloatType<'ctx, K, B>,
        kind: InstructionKindData,
        name: N,
    ) -> IrResult<FloatValue<'ctx, K, B>> {
        // Internal: every caller mints `ty`, or admits a caller's type at its
        // own entry before any folder or append sees it.
        let inst = self.publish_instruction(ty.slot_trusting_same_module(), kind, name)?;
        Ok(FloatValue::<K, B>::from_value_unchecked(inst.to_erased()))
    }

    /// Build and append a `load`, re-stamping the payload's pointee to `ty` and
    /// wrapping the result as width-`W`.
    ///
    /// Takes the whole [`LoadInstData`] (so the caller sets align/volatile/ordering/
    /// scope exactly as before) and overwrites `payload.pointee_ty` with `ty` — the
    /// appended type IS `ty` by construction, so the `W` marker is provably correct.
    /// Routes through [`Self::load_sized`], with the proof an integer type gives
    /// that it is sized, so the DataLayout default-align fill is preserved (a
    /// raw `append_int_at` would skip it and emit `align 0`). This
    /// removes the `from_value_unchecked` assertion at the load site
    /// (docs/design/unforgeable-markers-design.md, census pattern 2 -- load variant).
    fn append_int_load<W: IntWidth, N: AsRef<str>>(
        &self,
        ty: IntType<'ctx, W, B>,
        payload: LoadInstData,
        name: N,
    ) -> IrResult<IntValue<'ctx, W, B>> {
        // Internal: every caller mints `ty` or admits it at its own entry.
        let inst = self.load_sized(payload, SizedType::from(ty), name)?;
        Ok(IntValue::<W, B>::from_value_unchecked(inst.to_erased()))
    }

    /// Float analogue of `append_int_load`. Re-stamps `payload.pointee_ty` with `ty`
    /// so the appended type IS `ty` and the `K` marker is provably correct; routed
    /// through [`Self::load_sized`], with the proof a float type gives, so the
    /// default-align fill is preserved.
    fn append_fp_load<K: FloatKind, N: AsRef<str>>(
        &self,
        ty: FloatType<'ctx, K, B>,
        payload: LoadInstData,
        name: N,
    ) -> IrResult<FloatValue<'ctx, K, B>> {
        // Internal: every caller mints `ty` or admits it at its own entry.
        let inst = self.load_sized(payload, SizedType::from(ty), name)?;
        Ok(FloatValue::<K, B>::from_value_unchecked(inst.to_erased()))
    }

    /// Append `kind` at `ptr_ty` and wrap the result as a `PointerValue`.
    ///
    /// Sound by construction: the instruction is created AT `ptr_ty` (a `PointerType`,
    /// so provably a pointer type), and `PointerValue` asserts only pointer-ness — which
    /// `ptr_ty` supplies. The sanctioned constructor for pointer-result builders
    /// (alloca / GEP / int→ptr / addrspacecast / pointer bitcast); removes the
    /// `from_value_unchecked` assertion (docs/design/unforgeable-markers-design.md, census pattern 6).
    fn append_ptr<A: crate::AddrSpace, N: AsRef<str>>(
        &self,
        ptr_ty: PointerType<'ctx, A, B>,
        kind: InstructionKindData,
        name: N,
    ) -> IrResult<PointerValue<'ctx, A, B>> {
        // Internal: every caller mints `ptr_ty`, derives it from an admitted
        // operand, or admits a caller's type at its own entry.
        let inst = self.publish_instruction(ptr_ty.slot_trusting_same_module(), kind, name)?;
        Ok(PointerValue::from_value_unchecked(inst.to_erased()))
    }

    /// Pointer load: build+append a `load` whose pointee is `ptr_ty`, routed through
    /// [`Self::load_sized`], with the proof a pointer type gives, so the default-align
    /// fill is preserved (a raw append would emit `align 0`). Re-stamps
    /// `payload.pointee_ty = ptr_ty` — structural.
    fn append_ptr_load<A: crate::AddrSpace, N: AsRef<str>>(
        &self,
        ptr_ty: PointerType<'ctx, A, B>,
        payload: LoadInstData,
        name: N,
    ) -> IrResult<PointerValue<'ctx, A, B>> {
        let inst = self.load_sized(payload, SizedType::from(ptr_ty), name)?;
        Ok(PointerValue::from_value_unchecked(inst.to_erased()))
    }

    fn int_type_for_bits(&self, bits: u32) -> IrResult<IntType<'ctx, IntDyn, B>> {
        if !(MIN_INT_BITS..=MAX_INT_BITS).contains(&bits) {
            return Err(IrError::InvalidIntegerWidth { bits });
        }
        Ok(IntType::new(
            self.module.context().int_type(bits),
            self.mutable_ref(),
        ))
    }

    fn ptr_to_addr_result_type(&self, src_ty: Type<'ctx, B>) -> IrResult<Type<'ctx, B>> {
        let source = self.ptr_to_addr_source_shape(src_ty)?;
        let address_bits = self
            .module
            .data_layout()
            .index_size_in_bits(source.addr_space);
        let int_ty = self.int_type_for_bits(address_bits)?.as_type();
        let Some(lanes) = source.lanes else {
            return Ok(int_ty);
        };
        let vector_id = if lanes.scalable {
            self.module
                .context()
                .scalable_vector_type(int_ty.slot_trusting_same_module(), lanes.min)
        } else {
            self.module
                .context()
                .fixed_vector_type(int_ty.slot_trusting_same_module(), lanes.min)
        };
        Ok(Type::new(vector_id, self.mutable_ref()))
    }

    /// The shape `Verifier::visitPtrToAddrInst` reads off a `ptrtoaddr`
    /// source: a pointer, or a vector of pointers.
    fn ptr_to_addr_source_shape(&self, src_ty: Type<'ctx, B>) -> IrResult<PtrToAddrSource> {
        let (pointer, lanes) = match src_ty.data() {
            TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => (
                self.module.context().type_data(*elem),
                src_ty.data().element_count(),
            ),
            scalar => (scalar, None),
        };
        match pointer {
            TypeData::Pointer { addr_space } => Ok(PtrToAddrSource {
                addr_space: *addr_space,
                lanes,
            }),
            _ => Err(BuilderError::PtrToAddrSourceNotPointer.into()),
        }
    }

    fn fold_cast_dyn(
        &self,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        if !self.fold_operands_resolved([value]) {
            return Ok(None);
        }
        self.folder
            .fold_cast_dyn(self.fold_writer(), opcode, value, dest)
    }

    fn fold_cast_to_int<W: IntWidth>(
        &self,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest: IntType<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        if !self.fold_operands_resolved([value]) {
            return Ok(None);
        }
        self.folder
            .fold_cast_to_int(self.fold_writer(), opcode, value, dest)
    }

    fn fold_cast_to_fp<K: FloatKind>(
        &self,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest: FloatType<'ctx, K, B>,
    ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
        if !self.fold_operands_resolved([value]) {
            return Ok(None);
        }
        self.folder
            .fold_cast_to_fp(self.fold_writer(), opcode, value, dest)
    }

    /// Validate a custom folder's returned value before the builder narrows it
    /// to a typed handle or returns it as the instruction result.
    fn checked_folded_value(
        &self,
        folded: Value<'ctx, B>,
        expected_ty: TypeSlot,
    ) -> IrResult<Value<'ctx, B>> {
        // Boundary: a custom folder's result is its own handle, admitted
        // against this module before its type is compared or it is returned.
        folded.slot_in(self.module.id())?;
        Type::new(expected_ty, self.mutable_ref()).require_match(folded.ty())?;
        self.admit_fold_availability(folded)?;
        Ok(folded)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Positioning,
    R: ReturnMarker,
{
    /// Accept a typed fold result, checking the payload's runtime type
    /// against the operand's for **every** marker — static ones included.
    ///
    /// A static `W` is not self-guaranteeing here. The type system pins `W`
    /// only as tightly as whoever constructed the handle: the crate-internal
    /// [`IntValue::from_value_unchecked`] mints an `IntValue<W>` without
    /// consulting the payload's real type, so an in-crate folder overriding
    /// the typed `fold_int_bin_op<W>` hook can hand back a value whose IR
    /// type contradicts `W`. Keying this check on `W::static_bits().is_none()`
    /// would trust the very claim it exists to verify — the folder's word
    /// that `W` matches the payload. Both markers are checked instead
    /// (`hostile_native_typed_override_wrong_width_rejected_at_static_width`
    /// locks the static half; the `..._by_accept_folded_int` sibling the dyn).
    ///
    /// For the same reason this compares against `like`'s *runtime* type
    /// rather than narrowing to `W`: see [`Type::require_match`], which
    /// carries the error shape and the no-false-rejections argument.
    fn accept_folded_int<W: IntWidth>(
        &self,
        folded: IntValue<'ctx, W, B>,
        like: IntValue<'ctx, W, B>,
    ) -> IrResult<IntValue<'ctx, W, B>> {
        // Boundary: a custom folder's result is its own handle, admitted
        // against this module before its type is compared or it is returned.
        folded.slot_in(self.module.id())?;
        like.as_erased()
            .ty()
            .require_match(folded.as_erased().ty())?;
        self.admit_fold_availability(folded.as_erased())?;
        Ok(folded)
    }

    /// Accept a compare fold result. Its `i1` type is pinned by the `bool`
    /// marker the folder's narrow already checked. Its owner and availability
    /// still have to match this insertion point.
    fn accept_folded_compare(
        &self,
        folded: IntValue<'ctx, bool, B>,
    ) -> IrResult<IntValue<'ctx, bool, B>> {
        // Boundary: a custom folder's result is its own handle, admitted
        // against this module before it is returned.
        folded.slot_in(self.module.id())?;
        self.admit_fold_availability(folded.as_erased())?;
        Ok(folded)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Mirrors [`Self::accept_folded_int`] for float kinds — including its
    /// reason for checking every marker rather than only the erased
    /// `FloatDyn` one: `FloatValue::from_value_unchecked` forges a static
    /// `K` just as freely as `IntValue`'s does a static `W`.
    fn accept_folded_fp<K: FloatKind>(
        &self,
        folded: FloatValue<'ctx, K, B>,
        like: FloatValue<'ctx, K, B>,
    ) -> IrResult<FloatValue<'ctx, K, B>> {
        self.checked_folded_value(
            folded.as_erased(),
            like.as_erased().ty().slot_trusting_same_module(),
        )?;
        Ok(folded)
    }

    /// Accept a typed cast fold result against the destination int type.
    /// Casts have no same-type operand to compare against (unlike binops),
    /// so this checks against `dst_ty` instead of a `like` operand; otherwise
    /// mirrors [`Self::accept_folded_int`], including its every-marker check
    /// and the reasoning for it.
    fn accept_folded_cast_int<W: IntWidth>(
        &self,
        folded: IntValue<'ctx, W, B>,
        dst_ty: IntType<'ctx, W, B>,
    ) -> IrResult<IntValue<'ctx, W, B>> {
        self.checked_folded_value(
            folded.as_erased(),
            dst_ty.as_type().slot_trusting_same_module(),
        )?;
        Ok(folded)
    }

    /// Mirrors [`Self::accept_folded_cast_int`] for float destination kinds,
    /// checking every marker for the same reason.
    fn accept_folded_cast_fp<K: FloatKind>(
        &self,
        folded: FloatValue<'ctx, K, B>,
        dst_ty: FloatType<'ctx, K, B>,
    ) -> IrResult<FloatValue<'ctx, K, B>> {
        self.checked_folded_value(
            folded.as_erased(),
            dst_ty.as_type().slot_trusting_same_module(),
        )?;
        Ok(folded)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Terminating,
    R: ReturnMarker,
{
    /// Return type validation precedes this checked terminator publication.
    fn append_ret(
        &self,
        value: Option<Value<'ctx, B>>,
    ) -> Result<Instruction<'ctx, Attached, B>, crate::PublicationError> {
        let payload = ReturnOpData::new(value.map(|v| v.slot_trusting_same_module()));
        self.publish_void(InstructionKindData::Ret(payload))
    }

    /// The SSA layer has admitted the complete terminator payload. Its
    /// cursor, incoming edge log, use lists and insertion share the guard.
    pub(super) fn link_ssa_terminator(
        &self,
        edit: &crate::module::PendingSemanticEdit<'_>,
        kind: InstructionKindData,
    ) {
        self.link_instruction(edit, edit.core().context().void(), kind, None);
    }
}

// --------------------------------------------------------------------------
// `ret` dispatch via the [`IntoReturnValue`] trait
// --------------------------------------------------------------------------
//
// Rust's coherence checker rejects two blanket impls (`<W: IntWidth>` +
// `<K: FloatKind>`) on `IrBuilder<R>` even when no type implements both
// traits. We dispatch through a single sealed trait that pins the
// return-value lift per concrete marker. Each impl is concrete-typed so
// no overlap arises. Mirrors `IRBuilder::CreateRet` in `IRBuilder.h`.

/// Types that can be passed to [`IrBuilder::ret`] for a function
/// carrying [`ReturnMarker`] `R`. Concrete impls are provided per
/// `(value-shape, R)` pair: for a typed `R` the impls blanket over the
/// now-sealed lift traits ([`IntoIntValue`] / [`IntoFloatValue`] /
/// [`IntoPointerValue`]), so a typed builder accepts every Rust scalar /
/// typed handle that lifts to the correct IR type and an erased handle is
/// rejected; the [`Dyn`] builder blankets over [`IntoErasedValue`] and accepts
/// any value handle or id with a runtime type check. Only the crate's
/// owner-aware lifts can supply an operand, including for a typed return.
/// A derived wrapper can project a crate-owned operand. The builder
/// performs the sealed lift itself, even for a user-defined projection.
pub trait IntoReturnValue<'ctx, R: ReturnMarker, B: ModuleBrand>: Sized {
    /// An operand accepted by the sealed lift for this return marker.
    type Operand: return_value::Lift<'ctx, R, B>;

    fn into_return_operand(self) -> Self::Operand;
}

// Keep each blanket as narrow as the corresponding lift. In particular
// the Dyn blanket must coexist with external IrStruct projections.
macro_rules! identity_return_operand {
    ($marker:ty, $bound:path $(, const $space:ident: u32)?) => {
        impl<'ctx, B: ModuleBrand + 'ctx, V: $bound $(, const $space: u32)?>
            IntoReturnValue<'ctx, $marker, B> for V
        {
            type Operand = Self;

            #[inline]
            fn into_return_operand(self) -> Self { self }
        }
    };
}

/// The sealed lift admits both owner and liveness. Only erased markers
/// need to consult the function for its exact return type.
#[inline]
pub(super) fn admit_return<'ctx, R, B, V>(
    value: V,
    module: ModuleRef<'ctx, B>,
    expected: impl FnOnce() -> IrResult<Type<'ctx, B>>,
) -> IrResult<Value<'ctx, B>>
where
    R: ReturnMarker,
    B: ModuleBrand,
    V: IntoReturnValue<'ctx, R, B>,
{
    let value =
        return_value::Lift::<'ctx, R, B>::into_return_value(value.into_return_operand(), module)?;
    match R::expected_kind() {
        ExpectedRetKind::Dyn | ExpectedRetKind::IntDyn | ExpectedRetKind::FloatDyn => {
            let expected = expected()?;
            if value.ty() != expected {
                return Err(IrError::ReturnTypeMismatch {
                    expected: expected.kind_label(),
                    got: value.ty().kind_label(),
                });
            }
        }
        // No sealed lift exists for void.
        ExpectedRetKind::Void
        | ExpectedRetKind::IntStatic(_)
        | ExpectedRetKind::FloatStatic(_)
        | ExpectedRetKind::Ptr(_) => {}
    }
    Ok(value)
}

mod return_value {
    use super::{IrResult, ModuleBrand, ModuleRef, ReturnMarker, Value};

    pub trait Lift<'ctx, R: ReturnMarker, B: ModuleBrand>: Sized {
        fn into_return_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>>;
    }
}

// Int-marker impls: every `IntoIntValue<'ctx, W, B>` is also a
// `IntoReturnValue<'ctx, W>`. Expanded per concrete `W` so coherence
// stays sane (a single blanket would conflict with the float side).
macro_rules! impl_into_return_value_int {
    ($($w:ty),+ $(,)?) => { $(
        identity_return_operand!($w, IntoIntValue<'ctx, $w, B>);
        impl<'ctx, B: ModuleBrand + 'ctx, V> return_value::Lift<'ctx, $w, B> for V
        where
            V: IntoIntValue<'ctx, $w, B>,
        {
            #[inline]
            fn into_return_value(
                self,
                module: ModuleRef<'ctx, B>,
            ) -> IrResult<Value<'ctx, B>> {
                Ok(IsValue::as_erased(self.into_int_value(module)?))
            }
        }
    )+ };
}
impl_into_return_value_int!(bool, i8, i16, i32, i64, i128, IntDyn);

// Float markers dispatch through the corresponding sealed lifts.
macro_rules! impl_into_return_value_float {
    ($($k:ty),+ $(,)?) => { $(
        identity_return_operand!($k, IntoFloatValue<'ctx, $k, B>);
        impl<'ctx, B: ModuleBrand + 'ctx, V> return_value::Lift<'ctx, $k, B> for V
        where
            V: IntoFloatValue<'ctx, $k, B>,
        {
            #[inline]
            fn into_return_value(
                self,
                module: ModuleRef<'ctx, B>,
            ) -> IrResult<Value<'ctx, B>> {
                Ok(IsValue::as_erased(self.into_float_value(module)?))
            }
        }
    )+ };
}
impl_into_return_value_float!(f32, f64, Half, Bfloat, Fp128, X86Fp80, PpcFp128, FloatDyn,);

// Pointer-marker impl: `Ptr<AS>` accepts any pointer-valued operand source in
// address space `AS`, by type.
identity_return_operand!(Ptr<AS>, IntoPointerValue<'ctx, B, Space = crate::Space<AS>>, const AS: u32);
impl<'ctx, B: ModuleBrand + 'ctx, V, const AS: u32> return_value::Lift<'ctx, Ptr<AS>, B> for V
where
    V: IntoPointerValue<'ctx, B, Space = crate::Space<AS>>,
{
    #[inline]
    fn into_return_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        Ok(IsValue::as_erased(self.into_pointer_value(module)?))
    }
}

// Top-level erased `Dyn` accepts any erased-operand source: every value
// handle, plus the storable ids (which resolve against `module`).
identity_return_operand!(Dyn, IntoErasedValue<'ctx, B>);
impl<'ctx, B: ModuleBrand + 'ctx, V> return_value::Lift<'ctx, Dyn, B> for V
where
    V: IntoErasedValue<'ctx, B>,
{
    #[inline]
    fn into_return_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        self.into_erased_value(module)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Terminating,
    R: ReturnMarker,
{
    /// Produce `ret <value>` against the function's declared return
    /// type. The accepted operand types are pinned by `R` through the
    /// [`IntoReturnValue`] trait - a builder for `i32`-returning
    /// function takes any `IntoIntValue<'ctx, i32, B>`, the float / ptr
    /// builders take their corresponding handles, and a [`Dyn`]
    /// builder accepts anything implementing
    /// [`IntoErasedValue`] but runs an extra runtime
    /// type-equality check.
    pub fn ret<V>(self, value: V) -> IrResult<TerminatedBlockInst<'ctx, R, B>>
    where
        V: IntoReturnValue<'ctx, R, B>,
    {
        let v = admit_return::<R, _, _>(value, self.mutable_ref(), || {
            Ok(self.parent_function_dyn()?.return_type())
        })?;
        let inst = self.append_ret(Some(v))?;
        let bb = self.into_block_to_terminate();
        Ok((bb.retag_termination::<Terminated>(), inst))
    }

    /// Owning function of the current insertion block, in its
    /// runtime-checked form. Used by the `Dyn`-marker fall-back inside
    /// [`Self::ret`]. A builder positioned in an orphan block
    /// ([`BasicBlock::create_orphan`]) has none, so this refuses.
    fn parent_function_dyn(&self) -> IrResult<FunctionValue<'ctx, Dyn, B>> {
        let parent_id = self
            .insert_block()
            .parent_id()
            .ok_or(BuilderError::ReturnOutsideFunction)?;
        Ok(FunctionValue::<Dyn, B>::from_parts_unchecked(
            parent_id,
            self.mutable_ref(),
        ))
    }
}

impl<'m, 'ctx, B, F, S> IrBuilder<'m, 'ctx, B, F, S, ()>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Terminating,
{
    /// Produce `ret void`. Mirrors `IRBuilder::CreateRetVoid`. The
    /// `()` builder does not expose `ret(value)` at all (no
    /// `IntoReturnValue<'ctx, ()>` impls exist), so `ret_void`
    /// is the only return option. The return type is already known.
    pub fn ret_void(self) -> Result<VoidReturnInst<'ctx, B>, crate::PublicationError> {
        let inst = self.append_ret(None)?;
        let bb = self.into_block_to_terminate();
        Ok((bb.retag_termination::<Terminated>(), inst))
    }
}

impl<'m, 'ctx, B, F, S> IrBuilder<'m, 'ctx, B, F, S, Dyn>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: Terminating,
{
    /// Produce `ret void`. Errors with
    /// [`IrError::ReturnTypeMismatch`] if the parent function does
    /// not actually return `void`, and with
    /// [`BuilderError::ReturnOutsideFunction`] in a block that belongs to no
    /// function.
    pub fn ret_void(self) -> IrResult<TerminatedBlockInst<'ctx, Dyn, B>> {
        let parent_fn = self.parent_function_dyn()?;
        let expected = parent_fn.return_type();
        if !expected.is_void() {
            return Err(IrError::ReturnTypeMismatch {
                expected: expected.kind_label(),
                got: TypeKindLabel::Void,
            });
        }
        let inst = self.append_ret(None)?;
        let bb = self.into_block_to_terminate();
        Ok((bb.retag_termination::<Terminated>(), inst))
    }
}

// --------------------------------------------------------------------------
// CallBuilder
// --------------------------------------------------------------------------

/// Builder for [`crate::IrBuilder::call_builder`]. Accumulates
/// per-arg / flag state via chainable methods, then emits the call
/// instruction on `.build()`. Each `.arg(...)` call is statically
/// dispatched against `V: IntoErasedValue<'ctx, B>`; arg types can vary
/// across calls without trait objects.
pub struct CallBuilder<'a, 'm, 'ctx, B, F, S, RP, RC>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
    RC: ReturnMarker,
{
    parent: &'a IrBuilder<'m, 'ctx, B, F, S, RP>,
    /// The callee handed to [`IrBuilder::call_builder`], kept as a handle and
    /// admitted by [`build`](CallBuilder::build) through the checked door.
    /// Kept at [`ReadOnly`]: the builder only reads it until `build` admits
    /// it, so a callee of either capability is accepted.
    callee: Value<'ctx, B, ReadOnly>,
    /// The call site's function type — the callee's signature, or the
    /// [`call_site_type`](CallBuilder::call_site_type) override — admitted by
    /// `build` the same way, and kept at [`ReadOnly`] for the same reason.
    fn_ty: FunctionType<'ctx, B, ReadOnly>,
    /// The return type read from whichever of the two set `fn_ty`.
    return_ty: Type<'ctx, B, ReadOnly>,
    args: Vec<ValueSlot>,
    calling_conv: crate::CallingConv,
    tail_kind: TailCallKind,
    attrs: CallAttributeData,
    /// The caller's operand bundles, kept as handles and admitted by
    /// [`build`](CallBuilder::build) through the checked door.
    operand_bundles: Vec<OperandBundleDef<'ctx, B>>,
    name: String,
    intrinsic_descriptor: Option<IntrinsicDescriptor<'ctx, B, ReadOnly>>,
    /// First error raised by an [`arg`](CallBuilder::arg) operand, replayed by
    /// [`build`](CallBuilder::build). `arg` returns `Self` to keep the chain
    /// spellable, so a failed operand lift has nowhere to surface until the
    /// terminal call. Only an id or handle from a *foreign* module can set
    /// this: the operand lift refuses it with [`IrError::ForeignValueId`].
    arg_error: Option<IrError>,
    _rp: PhantomData<RP>,
    _rc: PhantomData<RC>,
}

/// Hand-written for the same reason as [`IrBuilder`]'s: a `derive` would
/// bound the folder parameter `F: Debug`. Arguments are summarised by count —
/// the accumulated slots are arena indices, not something a reader can act on.
impl<'a, 'm, 'ctx, B, F, S, RP, RC> core::fmt::Debug for CallBuilder<'a, 'm, 'ctx, B, F, S, RP, RC>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
    RC: ReturnMarker,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CallBuilder")
            .field("callee", &self.callee)
            .field("arguments", &self.args.len())
            .field("calling_conv", &self.calling_conv)
            .field("tail_kind", &self.tail_kind)
            .field("operand_bundles", &self.operand_bundles)
            .field("name", &self.name)
            .field("intrinsic_descriptor", &self.intrinsic_descriptor)
            .field("arg_error", &self.arg_error)
            .finish()
    }
}

impl<'a, 'm, 'ctx, B, F, S, RP, RC> CallBuilder<'a, 'm, 'ctx, B, F, S, RP, RC>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
    RC: ReturnMarker,
{
    /// Add an argument. Statically dispatched per `V: IntoErasedValue` so
    /// mixed-type argument lists work without homogeneity, and a storable id
    /// is accepted alongside a borrowing handle.
    ///
    /// An id or handle from a foreign module is the one input that can fail;
    /// because the chain returns `Self`, that error is parked in `arg_error`
    /// and reported by [`build`](Self::build).
    #[must_use]
    pub fn arg<V: IntoErasedValue<'ctx, B>>(mut self, value: V) -> Self {
        match value.into_erased_value(self.parent.mutable_ref()) {
            Ok(v) => self.args.push(v.slot_trusting_same_module()),
            Err(e) => {
                self.arg_error.get_or_insert(e);
            }
        }
        self
    }

    #[must_use]
    pub fn tail(mut self) -> Self {
        self.tail_kind = TailCallKind::Tail;
        self
    }

    #[must_use]
    pub fn must_tail(mut self) -> Self {
        self.tail_kind = TailCallKind::MustTail;
        self
    }

    #[must_use]
    pub fn no_tail(mut self) -> Self {
        self.tail_kind = TailCallKind::NoTail;
        self
    }

    #[must_use]
    pub fn calling_conv(mut self, cc: CallingConv) -> Self {
        self.calling_conv = cc;
        self
    }
    #[must_use]
    pub fn call_attributes(mut self, attrs: CallAttributeData) -> Self {
        self.attrs = attrs;
        self
    }

    /// The call's operand bundles, replacing any set before — the
    /// `ArrayRef<OperandBundleDef> OpBundles` parameter of
    /// `IRBuilderBase::CreateCall`. [`build`](Self::build) admits every input
    /// through the checked door before the call is created: an input of
    /// another module is refused with [`IrError::ForeignValueId`].
    #[must_use]
    pub fn operand_bundles<Bundles>(mut self, bundles: Bundles) -> Self
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
    {
        self.operand_bundles = bundles.into_iter().collect();
        self
    }

    #[must_use]
    pub fn name<Name>(mut self, name: Name) -> Self
    where
        Name: Into<String>,
    {
        self.name = name.into();
        self
    }

    fn validate_intrinsic_descriptor_args(&self) -> IrResult<()> {
        let Some(descriptor) = &self.intrinsic_descriptor else {
            return Ok(());
        };
        let fn_ty = descriptor.function_type_ref(self.parent.mutable_ref())?;
        let params: Vec<_> = fn_ty.params().collect();
        let wrong_count = if fn_ty.is_var_arg() {
            self.args.len() < params.len()
        } else {
            self.args.len() != params.len()
        };
        if wrong_count {
            return Err(IrError::IntrinsicSignatureMismatch {
                name: intrinsic_descriptor_error_name(descriptor),
            });
        }
        for (arg, expected) in self.args.iter().zip(params) {
            let actual_ty = self.parent.module.context().value_data(*arg).ty;
            // Internal: the descriptor's type is built in the parent module.
            if actual_ty != expected.slot_trusting_same_module() {
                return Err(IrError::IntrinsicSignatureMismatch {
                    name: intrinsic_descriptor_error_name(descriptor),
                });
            }
        }
        Ok(())
    }

    /// Emit the call instruction, named by the storable
    /// [`CallInstId<RC, B>`](crate::CallInstId).
    pub fn build(self) -> IrResult<CallInstId<RC, B>> {
        let module_id = self.parent.module.id();
        let inst = self.emit()?;
        Ok(CallInstId::from_raw(
            module_id,
            inst.to_erased().slot_trusting_same_module(),
        ))
    }

    /// Validate and append the call, handing back the freshly attached
    /// instruction. Shared by [`build`](Self::build) and the intrinsic
    /// wrapper, which needs the instruction itself to confirm the callee is a
    /// generated intrinsic declaration before minting its own id.
    fn emit(mut self) -> IrResult<Instruction<'ctx, Attached, B>> {
        if let Some(e) = self.arg_error.take() {
            return Err(e);
        }
        // Boundary: the callee handed to `call_builder` and the call site's
        // function type (the callee's signature or a `call_site_type`
        // override), admitted before either is read.
        let module_id = self.parent.module.id();
        let callee = self.callee.slot_in(module_id)?;
        let fn_ty = self.fn_ty.slot_in(module_id)?;
        self.attrs.require_owner(module_id)?;
        // Boundary: every operand-bundle input, admitted before anything is
        // read or created.
        let operand_bundles =
            store_operand_bundles(core::mem::take(&mut self.operand_bundles), module_id)?;
        self.validate_intrinsic_descriptor_args()?;
        self.parent
            .validate_call_site_args(self.fn_ty, &self.args)?;
        let payload = PreparedCall::call(
            callee,
            fn_ty,
            self.args.into_boxed_slice(),
            self.tail_kind,
            FastMathFlags::empty(),
            CallSiteParts::new(self.calling_conv, self.attrs, operand_bundles),
        )?;
        self.parent.publish_instruction(
            // Internal: read from the callee or the override, both admitted above.
            self.return_ty.slot_trusting_same_module(),
            payload,
            self.name,
        )
    }
}

impl<'a, 'm, 'ctx, B, F, S, RP> CallBuilder<'a, 'm, 'ctx, B, F, S, RP, Dyn>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
{
    /// Override the call site's function type so it no longer derives from
    /// the callee's declaration. Mirrors LLVM's `CallBase`, which carries
    /// its own `FunctionType` independent of the callee operand: a direct
    /// `call` may be spelled through a function type that differs from the
    /// declared callee (opaque-pointer IR — the verifier checks the call
    /// against its own type, not the declaration; `LLParser::parseCall`
    /// resolves the callee as a bare pointer). Offered only on the erased
    /// (`Dyn`) builder, where overriding the result type cannot desync a
    /// static return marker. A type from another module is refused by
    /// [`build`](CallBuilder::build) with [`IrError::ForeignType`].
    #[must_use]
    pub fn call_site_type<C: Capability>(mut self, fn_ty: FunctionType<'ctx, B, C>) -> Self {
        let fn_ty = fn_ty.read_only();
        self.return_ty = fn_ty.return_type();
        self.fn_ty = fn_ty;
        self
    }
}

// --------------------------------------------------------------------------
// TypedCallBuilder
// --------------------------------------------------------------------------

/// Chainable builder for [`crate::IrBuilder::typed_call_builder`]. Same
/// schema guarantees as [`crate::IrBuilder::call`] — the callee's
/// return marker, parameter schema, and lowered arguments are all
/// pinned by `Ret` / `Params` / `A` — with tail-call kind / calling
/// convention / attributes / result name accumulated via chainable
/// methods before `.build()` emits the call.
pub struct TypedCallBuilder<'a, 'm, 'ctx, B, F, S, RP, Ret, Params, A>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    A: CallArgs<'ctx, Params, B>,
{
    parent: &'a IrBuilder<'m, 'ctx, B, F, S, RP>,
    /// The resolved callee, or the error its lift raised. The chain
    /// constructor [`IrBuilder::typed_call_builder`](crate::IrBuilder::typed_call_builder)
    /// returns `Self` rather than `IrResult<Self>` to keep the chain
    /// spellable, so a failed callee lift has nowhere to surface until
    /// [`build`](TypedCallBuilder::build), which reads it before emitting
    /// anything. Only a [`TypedFunctionId`](crate::TypedFunctionId) or a
    /// borrowing facade from a *foreign* module can set it: both lifts refuse
    /// one with [`IrError::ForeignValueId`].
    callee: IrResult<TypedFunctionValue<'ctx, Ret, Params, B>>,
    args: A,
    tail_kind: TailCallKind,
    calling_conv: Option<CallingConv>,
    attrs: CallAttributeData,
    /// The caller's operand bundles, kept as handles and admitted by
    /// [`build`](TypedCallBuilder::build) through the checked door.
    operand_bundles: Vec<OperandBundleDef<'ctx, B>>,
    name: String,
}

/// Hand-written for the same reason as [`IrBuilder`]'s, plus one more: the
/// lowered argument tuple `A` is a user-supplied schema type with no `Debug`
/// obligation, so it is reported by type name rather than by value.
impl<'a, 'm, 'ctx, B, F, S, RP, Ret, Params, A> core::fmt::Debug
    for TypedCallBuilder<'a, 'm, 'ctx, B, F, S, RP, Ret, Params, A>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    A: CallArgs<'ctx, Params, B>,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TypedCallBuilder")
            .field(
                "callee",
                &self
                    .callee
                    .as_ref()
                    .map(|c| c.as_function().slot_trusting_same_module()),
            )
            .field("arguments", &core::any::type_name::<A>())
            .field("calling_conv", &self.calling_conv)
            .field("tail_kind", &self.tail_kind)
            .field("operand_bundles", &self.operand_bundles)
            .field("name", &self.name)
            .finish()
    }
}

impl<'a, 'm, 'ctx, B, F, S, RP, Ret, Params, A>
    TypedCallBuilder<'a, 'm, 'ctx, B, F, S, RP, Ret, Params, A>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
    Ret: FunctionReturn,
    Params: FunctionParamList,
    A: CallArgs<'ctx, Params, B>,
{
    #[must_use]
    pub fn tail(mut self) -> Self {
        self.tail_kind = TailCallKind::Tail;
        self
    }

    #[must_use]
    pub fn must_tail(mut self) -> Self {
        self.tail_kind = TailCallKind::MustTail;
        self
    }

    #[must_use]
    pub fn no_tail(mut self) -> Self {
        self.tail_kind = TailCallKind::NoTail;
        self
    }

    #[must_use]
    pub fn calling_conv(mut self, cc: CallingConv) -> Self {
        self.calling_conv = Some(cc);
        self
    }

    #[must_use]
    pub fn call_attributes(mut self, attrs: CallAttributeData) -> Self {
        self.attrs = attrs;
        self
    }

    /// The call's operand bundles, replacing any set before — the
    /// `ArrayRef<OperandBundleDef> OpBundles` parameter of
    /// `IRBuilderBase::CreateCall`. [`build`](Self::build) admits every input
    /// through the checked door before the call is created: an input of
    /// another module is refused with [`IrError::ForeignValueId`].
    #[must_use]
    pub fn operand_bundles<Bundles>(mut self, bundles: Bundles) -> Self
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
    {
        self.operand_bundles = bundles.into_iter().collect();
        self
    }

    #[must_use]
    pub fn name<Name>(mut self, name: Name) -> Self
    where
        Name: Into<String>,
    {
        self.name = name.into();
        self
    }

    /// Emit the call instruction, named by the storable
    /// [`TypedCallInstId<Ret, B>`](crate::TypedCallInstId).
    pub fn build(self) -> IrResult<TypedCallInstId<Ret, B>> {
        let f = self.callee?.as_function();
        self.attrs.require_owner(self.parent.module.id())?;
        let arg_ids = self
            .args
            .lower(self.parent.mutable_ref(), CrateOnly(()))?
            .for_call(self.parent.module, || f.signature())?;
        // Boundary: every operand-bundle input, admitted before the call is
        // created.
        let operand_bundles = store_operand_bundles(self.operand_bundles, self.parent.module.id())?;
        let calling_conv = self.calling_conv.unwrap_or_else(|| f.calling_conv());
        let payload = PreparedCall::call(
            f.slot_trusting_same_module(),
            f.signature().slot_trusting_same_module(),
            arg_ids.into_slots(),
            self.tail_kind,
            FastMathFlags::empty(),
            CallSiteParts::new(calling_conv, self.attrs, operand_bundles),
        )?;
        let inst = self.parent.publish_instruction(
            f.return_type().slot_trusting_same_module(),
            payload,
            self.name,
        )?;
        Ok(TypedCallInstId::from_raw(
            self.parent.module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }
}

/// Builder for descriptor-backed intrinsic calls.
pub struct IntrinsicCallBuilder<'a, 'm, 'ctx, B, F, S, RP>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
{
    inner: CallBuilder<'a, 'm, 'ctx, B, F, S, RP, Dyn>,
}

/// Hand-written for the same reason as [`CallBuilder`]'s (`F: Debug` would be
/// forced by a `derive`); the wrapped builder carries the whole state, so this
/// forwards to it under this type's own name.
impl<'a, 'm, 'ctx, B, F, S, RP> core::fmt::Debug for IntrinsicCallBuilder<'a, 'm, 'ctx, B, F, S, RP>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("IntrinsicCallBuilder")
            .field(&self.inner)
            .finish()
    }
}

impl<'a, 'm, 'ctx, B, F, S, RP> IntrinsicCallBuilder<'a, 'm, 'ctx, B, F, S, RP>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    RP: ReturnMarker,
{
    /// Add an argument. Statically dispatched per `V: IntoErasedValue` so
    /// mixed-type argument lists work without homogeneity, and a storable id
    /// is accepted alongside a borrowing handle. A foreign-module id surfaces
    /// from [`build`](Self::build), as on the wrapped [`CallBuilder`].
    #[must_use]
    pub fn arg<V: IntoErasedValue<'ctx, B>>(mut self, value: V) -> Self {
        self.inner = self.inner.arg(value);
        self
    }

    #[must_use]
    pub fn tail(mut self) -> Self {
        self.inner = self.inner.tail();
        self
    }

    #[must_use]
    pub fn must_tail(mut self) -> Self {
        self.inner = self.inner.must_tail();
        self
    }

    #[must_use]
    pub fn no_tail(mut self) -> Self {
        self.inner = self.inner.no_tail();
        self
    }

    #[must_use]
    pub fn calling_conv(mut self, cc: CallingConv) -> Self {
        self.inner = self.inner.calling_conv(cc);
        self
    }

    #[must_use]
    pub fn call_attributes(mut self, attrs: CallAttributeData) -> Self {
        self.inner = self.inner.call_attributes(attrs);
        self
    }

    /// Forwards to [`CallBuilder::operand_bundles`].
    #[must_use]
    pub fn operand_bundles<Bundles>(mut self, bundles: Bundles) -> Self
    where
        Bundles: IntoIterator<Item = OperandBundleDef<'ctx, B>>,
    {
        self.inner = self.inner.operand_bundles(bundles);
        self
    }

    #[must_use]
    pub fn name<Name>(mut self, name: Name) -> Self
    where
        Name: Into<String>,
    {
        self.inner = self.inner.name(name);
        self
    }

    /// Emit the intrinsic call instruction, named by the storable
    /// [`IntrinsicInstId<Dyn, B>`](crate::IntrinsicInstId).
    pub fn build(self) -> IrResult<IntrinsicInstId<Dyn, B>> {
        let descriptor = self.inner.intrinsic_descriptor.clone();
        let module = ModuleRef::<B, ReadOnly>::new(self.inner.parent.module);
        let inst = self.inner.emit()?;
        let call = CallInst::<Dyn, B, ReadOnly>::from_raw(
            inst.to_erased().slot_trusting_same_module(),
            module,
            inst.ty().slot_trusting_same_module(),
        );
        // Reject an ordinary call, exactly as `IntrinsicInst::from_call` does
        // — the id is only minted once the callee is a generated intrinsic
        // declaration, so viewing it can never fail that check afterwards.
        if IntrinsicInst::from_call(call).is_none() {
            return Err(IrError::IntrinsicSignatureMismatch {
                name: descriptor
                    .as_ref()
                    .map(intrinsic_descriptor_error_name)
                    .unwrap_or_else(|| "intrinsic call".to_owned()),
            });
        }
        Ok(IntrinsicInstId::from_raw(
            module.id(),
            inst.to_erased().slot_trusting_same_module(),
        ))
    }
}

fn intrinsic_descriptor_error_name<B: ModuleBrand, C: Capability>(
    descriptor: &IntrinsicDescriptor<'_, B, C>,
) -> String {
    match descriptor.mangled_name() {
        Ok(name) => name,
        Err(_) => descriptor.base_name().to_owned(),
    }
}

// --------------------------------------------------------------------------
// LoadBuilder / StoreBuilder / AllocaBuilder
// --------------------------------------------------------------------------

/// Builder for [`crate::IrBuilder::load_from`]. Accumulates the four
/// orthogonal optional knobs an upstream `LoadInst` carries — `volatile`,
/// `Align`, `AtomicOrdering`, `SyncScope::ID` (`Instructions.h`) — via
/// chainable setters, then emits through a **typed terminal** that picks
/// the result shape: [`int`](Self::int), [`fp`](Self::fp),
/// [`pointer`](Self::pointer), [`typed`](Self::typed), or
/// [`erased`](Self::erased). Mirrors the 5-arg
/// `LoadInst::LoadInst(Type*, Value*, const Twine&, bool isVolatile,
/// Align, AtomicOrdering, SyncScope::ID)` constructor
/// (`lib/IR/Instructions.cpp`) inserted at the builder's insert point.
///
/// The terminal, not a setter, carries the result name — the width /
/// kind / schema marker it takes is the only generic argument, so
/// `.int::<i32>("x")` needs no placeholder turbofish.
#[must_use = "a LoadBuilder emits nothing until a terminal (int / fp / pointer / typed / erased) is called"]
pub struct LoadBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    parent: &'a IrBuilder<'m, 'ctx, B, F, S, R>,
    /// Lifted pointer operand, or the error its lift produced — replayed by
    /// the terminal. [`crate::IrBuilder::load_from`] returns `Self` to keep
    /// the chain spellable, so a failed lift has nowhere to surface until
    /// then. Only an id or handle from a *foreign* module can set it: the
    /// pointer lift refuses one with [`IrError::ForeignValueId`].
    ptr: IrResult<ValueSlot>,
    align: MaybeAlign,
    volatile: bool,
    ordering: Option<AtomicLoadOrdering>,
    sync_scope: SyncScope,
}

/// Hand-written for the same reason as [`IrBuilder`]'s: a `derive` would
/// bound the folder parameter `F: Debug`.
impl<'a, 'm, 'ctx, B, F, S, R> core::fmt::Debug for LoadBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LoadBuilder")
            .field("pointer", &self.ptr)
            .field("align", &self.align)
            .field("volatile", &self.volatile)
            .field("ordering", &self.ordering)
            .field("sync_scope", &self.sync_scope)
            .finish()
    }
}

impl<'a, 'm, 'ctx, B, F, S, R> LoadBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Mark the load `volatile`. Mirrors `LoadInst::setVolatile(true)`.
    pub fn volatile(mut self) -> Self {
        self.volatile = true;
        self
    }

    /// Set an explicit alignment. Left unset, the DataLayout ABI
    /// alignment of the loaded type is materialised
    /// (`computeLoadStoreDefaultAlign`), exactly as the flat
    /// [`crate::IrBuilder::load`] does.
    pub fn align(mut self, align: Align) -> Self {
        self.align = MaybeAlign::new(align);
        self
    }

    /// Make the load atomic with `ordering`. Mirrors
    /// `LoadInst::setAtomic(AtomicOrdering, SyncScope::ID)`, whose scope
    /// argument defaults to `SyncScope::System`; [`sync_scope`](Self::sync_scope)
    /// overrides it, in either chain order.
    ///
    /// LangRef requires an atomic load to carry a non-zero alignment. An
    /// unset [`align`](Self::align) is filled with the DataLayout ABI
    /// alignment on the way out — never zero — which is what upstream's
    /// own builder path produces for an atomic load
    /// (`computeLoadStoreDefaultAlign` at construction, `setAtomic`
    /// leaving the alignment alone).
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{
    ///     AtomicStoreOrdering, LoadBuilder, IrBuilderFolder, ModuleBrand, OrdinaryPosition, ReturnMarker,
    /// };
    /// fn wrong_order<'ctx, B, F, S, R>(load: LoadBuilder<'_, '_, 'ctx, B, F, S, R>)
    /// where
    ///     B: ModuleBrand,
    ///     F: IrBuilderFolder<'ctx, B>,
    ///     S: OrdinaryPosition,
    ///     R: ReturnMarker,
    /// {
    ///     let _ = load.atomic(AtomicStoreOrdering::Release);
    /// }
    /// ```
    pub fn atomic(mut self, ordering: AtomicLoadOrdering) -> Self {
        self.ordering = Some(ordering);
        self
    }

    /// Set the synchronisation scope. Mirrors `LoadInst::setSyncScopeID`.
    /// Only meaningful on an atomic load — the verifier rejects a
    /// non-default scope on a non-atomic one
    /// (`Verifier::visitLoadInst`).
    pub fn sync_scope(mut self, sync_scope: SyncScope) -> Self {
        self.sync_scope = sync_scope;
        self
    }

    /// Emit with the result typed by the static width marker `W`:
    /// `b.load_from(p).atomic(ordering).align(a).int::<i32>("x")`.
    pub fn int<W>(self, name: &str) -> IrResult<IntValueId<W, B>>
    where
        W: StaticIntWidth,
    {
        let parent = self.parent;
        let ty = W::ir_type(parent.mutable_ref());
        let payload = self.payload(|| Ok(ty.as_type().slot_trusting_same_module()))?;
        Ok(parent.append_int_load(ty, payload, name)?.id())
    }

    /// Emit with the result typed by the static float-kind marker `K`.
    pub fn fp<K>(self, name: &str) -> IrResult<FloatValueId<K, B>>
    where
        K: StaticFloatKind,
    {
        let parent = self.parent;
        let ty = K::ir_type(parent.mutable_ref());
        let payload = self.payload(|| Ok(ty.as_type().slot_trusting_same_module()))?;
        Ok(parent.append_fp_load(ty, payload, name)?.id())
    }

    /// Emit a `ptr`-typed load in the default address space. Other
    /// address spaces go through [`erased`](Self::erased) with the
    /// matching pointer type, exactly as
    /// [`crate::IrBuilder::pointer_load`] documents.
    pub fn pointer(self, name: &str) -> IrResult<PointerValueId<crate::Space<0>, B>> {
        let parent = self.parent;
        let ty = parent.mutable_ref().ptr_type_in::<0>();
        let payload = self.payload(|| Ok(ty.as_type().slot_trusting_same_module()))?;
        Ok(parent.append_ptr_load(ty, payload, name)?.id())
    }

    /// Emit with the result type derived from the pointee schema `T`,
    /// the [`TypedPointerValue`] route (the flat
    /// [`crate::IrBuilder::typed_load`]'s knob-carrying twin).
    pub fn typed<T>(self, name: &str) -> IrResult<StaticAccessValue<'ctx, T, B>>
    where
        T: IrField,
    {
        let parent = self.parent;
        let payload = self.payload(|| {
            Ok(parent
                .memory_instruction_type::<T>(name)?
                .slot_trusting_same_module())
        })?;
        let inst = parent.load_inner(payload, name)?;
        // A load's result has the type it loads: the layout's.
        Ok(StaticAccessValue::new_admitted(inst.to_erased()))
    }

    /// Emit with an explicit pointee type; the caller narrows the
    /// returned [`ValueId`] by viewing it.
    pub fn erased<T>(self, ty: T, name: &str) -> IrResult<ValueId<B>>
    where
        T: IrType<'ctx, B>,
    {
        let parent = self.parent;
        // Boundary: the caller's pointee type. Admitted before the parked
        // pointer error replays; both are usage errors with no upstream
        // ordering to follow.
        let pointee_ty = ty.slot_in(parent.module.id())?;
        let payload = self.payload(|| Ok(pointee_ty))?;
        let inst = parent.load_inner(payload, name)?;
        Ok(inst.to_erased().id())
    }

    /// Admit the pointer and explicit alignment before deriving a schema.
    /// The default-alignment fill happens downstream in `load_sized`.
    fn payload(self, pointee_ty: impl FnOnce() -> IrResult<TypeSlot>) -> IrResult<LoadInstData> {
        let ptr = self.ptr?;
        let align = self.align.for_memory_instruction()?;
        Ok(LoadInstData::new(
            pointee_ty()?,
            ptr,
            align,
            self.volatile,
            self.ordering,
            self.sync_scope,
        ))
    }
}

/// Builder for [`crate::IrBuilder::store_to`]. The store counterpart of
/// [`LoadBuilder`]: the same four orthogonal knobs `StoreInst` carries —
/// `volatile`, `Align`, `AtomicOrdering`, `SyncScope::ID`
/// (`Instructions.h`) — set by chainable setters and emitted by
/// [`build`](Self::build). Mirrors the 6-arg
/// `StoreInst::StoreInst(Value*, Value*, bool isVolatile, Align,
/// AtomicOrdering, SyncScope::ID)` constructor
/// (`lib/IR/Instructions.cpp`). A store produces no value, so there is
/// one terminal rather than a typed family.
#[must_use = "a StoreBuilder emits nothing until build() is called"]
pub struct StoreBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    parent: &'a IrBuilder<'m, 'ctx, B, F, S, R>,
    /// Lifted `(value, pointer)` operands, or the first error their lift
    /// produced — replayed by [`build`](Self::build), on the same grounds
    /// as [`LoadBuilder::ptr`].
    operands: IrResult<(Value<'ctx, B>, ValueSlot)>,
    align: MaybeAlign,
    volatile: bool,
    ordering: Option<AtomicStoreOrdering>,
    sync_scope: SyncScope,
}

/// Hand-written for the same reason as [`IrBuilder`]'s: a `derive` would
/// bound the folder parameter `F: Debug`.
impl<'a, 'm, 'ctx, B, F, S, R> core::fmt::Debug for StoreBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StoreBuilder")
            .field("operands", &self.operands)
            .field("align", &self.align)
            .field("volatile", &self.volatile)
            .field("ordering", &self.ordering)
            .field("sync_scope", &self.sync_scope)
            .finish()
    }
}

impl<'a, 'm, 'ctx, B, F, S, R> StoreBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Mark the store `volatile`. Mirrors `StoreInst::setVolatile(true)`.
    pub fn volatile(mut self) -> Self {
        self.volatile = true;
        self
    }

    /// Set an explicit alignment. Left unset, the DataLayout ABI
    /// alignment of the *stored value's* type is materialised
    /// (`computeLoadStoreDefaultAlign` / `getABITypeAlign(Val->getType())`),
    /// exactly as the flat [`crate::IrBuilder::store`] does.
    pub fn align(mut self, align: Align) -> Self {
        self.align = MaybeAlign::new(align);
        self
    }

    /// Make the store atomic with `ordering`. Mirrors
    /// `StoreInst::setAtomic(AtomicOrdering, SyncScope::ID)`, whose scope
    /// argument defaults to `SyncScope::System`;
    /// [`sync_scope`](Self::sync_scope) overrides it, in either chain
    /// order. The alignment rule is
    /// [`LoadBuilder::atomic`]'s, applied to the stored value's type.
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{
    ///     AtomicLoadOrdering, StoreBuilder, IrBuilderFolder, ModuleBrand, OrdinaryPosition, ReturnMarker,
    /// };
    /// fn wrong_order<'ctx, B, F, S, R>(store: StoreBuilder<'_, '_, 'ctx, B, F, S, R>)
    /// where
    ///     B: ModuleBrand,
    ///     F: IrBuilderFolder<'ctx, B>,
    ///     S: OrdinaryPosition,
    ///     R: ReturnMarker,
    /// {
    ///     let _ = store.atomic(AtomicLoadOrdering::Acquire);
    /// }
    /// ```
    pub fn atomic(mut self, ordering: AtomicStoreOrdering) -> Self {
        self.ordering = Some(ordering);
        self
    }

    /// Set the synchronisation scope. Mirrors
    /// `StoreInst::setSyncScopeID`. Only meaningful on an atomic store —
    /// the verifier rejects a non-default scope on a non-atomic one
    /// (`Verifier::visitStoreInst`).
    pub fn sync_scope(mut self, sync_scope: SyncScope) -> Self {
        self.sync_scope = sync_scope;
        self
    }

    /// Emit the store.
    pub fn build(self) -> IrResult<StoreInst<'ctx, B>> {
        let parent = self.parent;
        let (value, ptr) = self.operands?;
        let payload = parent.store_payload_lifted(
            value,
            ptr,
            self.align,
            self.volatile,
            self.ordering,
            self.sync_scope,
        )?;
        parent.store_inner(payload)
    }
}

/// Builder for [`crate::IrBuilder::alloca_builder`]. Accumulates the
/// optional slots of an upstream `AllocaInst` — array size, `Align`,
/// address space, and the `inalloca` / `swifterror` markers
/// (`Instructions.h`) — via chainable setters, emitted by
/// [`build`](Self::build). Mirrors `IRBuilder::CreateAlloca`, whose
/// address space comes from `DataLayout::getAllocaAddrSpace` and whose
/// alignment defaults to `computeAllocaDefaultAlign`
/// (`getPrefTypeAlign`) unless overridden.
#[must_use = "an AllocaBuilder emits nothing until build() is called"]
pub struct AllocaBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    parent: &'a IrBuilder<'m, 'ctx, B, F, S, R>,
    /// The allocated type's slot, or the checked door's refusal of a type
    /// another module minted — replayed by [`build`](Self::build), on the same
    /// grounds as [`num_elements`](Self::array).
    allocated_ty: IrResult<TypeSlot>,
    /// Lifted array-size operand, or the first error a
    /// [`array`](Self::array) lift produced — replayed by
    /// [`build`](Self::build), on the same grounds as
    /// [`LoadBuilder::ptr`].
    num_elements: IrResult<Option<ValueSlot>>,
    align: MaybeAlign,
    addr_space: crate::AddressSpace,
    flags: AllocaFlags,
    name: String,
}

/// Hand-written for the same reason as [`IrBuilder`]'s: a `derive` would
/// bound the folder parameter `F: Debug`.
impl<'a, 'm, 'ctx, B, F, S, R> core::fmt::Debug for AllocaBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AllocaBuilder")
            .field("allocated_type", &self.allocated_ty)
            .field("num_elements", &self.num_elements)
            .field("align", &self.align)
            .field("addr_space", &self.addr_space)
            .field("flags", &self.flags)
            .field("name", &self.name)
            .finish()
    }
}

impl<'a, 'm, 'ctx, B, F, S, R> AllocaBuilder<'a, 'm, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Allocate `num_elements` of the type instead of one:
    /// `alloca <ty>, <size-ty> <n>`. Mirrors the `ArraySize` operand of
    /// `IRBuilder::CreateAlloca`.
    pub fn array<N>(mut self, num_elements: N) -> Self
    where
        N: IntoIntValue<'ctx, IntDyn, B>,
    {
        let lifted = num_elements.into_int_value(self.parent.mutable_ref());
        // Keep the FIRST failure, like `CallBuilder::arg`: the chain returns
        // `Self`, so an error has nowhere to surface until `build`.
        if self.num_elements.is_ok() {
            self.num_elements = lifted.map(|n| Some(n.slot_trusting_same_module()));
        }
        self
    }

    /// Set an explicit alignment. Left unset, the DataLayout preferred
    /// alignment of the allocated type is materialised
    /// (`computeAllocaDefaultAlign`).
    pub fn align(mut self, align: Align) -> Self {
        self.align = MaybeAlign::new(align);
        self
    }

    /// Override the result pointer's address space. Defaults to
    /// `DataLayout::getAllocaAddrSpace`, which is what
    /// `IRBuilder::CreateAlloca` uses.
    pub fn addr_space(mut self, addr_space: crate::AddressSpace) -> Self {
        self.addr_space = addr_space;
        self
    }

    /// Mark the allocation `inalloca`. Mirrors
    /// `AllocaInst::setUsedWithInAlloca(true)`.
    pub fn inalloca(mut self) -> Self {
        self.flags = self.flags.with_inalloca();
        self
    }

    /// Mark the allocation `swifterror`. Mirrors
    /// `AllocaInst::setSwiftError(true)`; the verifier constrains it to a
    /// non-array pointer allocation (`Verifier::visitAllocaInst`).
    pub fn swifterror(mut self) -> Self {
        self.flags = self.flags.with_swifterror();
        self
    }

    /// Name the result value.
    pub fn name<Name>(mut self, name: Name) -> Self
    where
        Name: Into<String>,
    {
        self.name = name.into();
        self
    }

    /// Emit the alloca, named by the storable
    /// [`PointerValueId<SpaceDyn, B>`](crate::PointerValueId): its address
    /// space is the builder's run-time setting.
    pub fn build(self) -> IrResult<PointerValueId<crate::SpaceDyn, B>> {
        let allocated_ty = self.allocated_ty?;
        let num_elements = self.num_elements?;
        self.parent
            .alloca_inner(
                allocated_ty,
                num_elements,
                self.align,
                self.parent.mutable_ref().ptr_type(self.addr_space),
                self.flags,
                &self.name,
            )
            .map(PointerValue::id)
    }
}

use crate::derived_types::SizedType;

// `require_same_int_width` is no longer needed: the IrBuilder's binary-

// --------------------------------------------------------------------------
// SelectArm + select
// --------------------------------------------------------------------------

#[doc(hidden)]
pub mod select_narrow_token {
    use core::marker::PhantomData;

    /// Evidence that a select fold/result value has already been checked
    /// against the arm type. Only this crate can mint it (private field,
    /// `pub(crate)` constructor), so downstream code can *name* the type in
    /// trait impls but cannot call `from_select_value` with a forged value.
    /// Follows the precedent of `struct_schema.rs`'s `ValidatedStructValue`
    /// token, since replaced there by the `SchemaValue` carrier.
    #[derive(Debug)]
    pub struct SelectNarrow<'a> {
        _private: PhantomData<&'a ()>,
    }

    impl<'a> SelectNarrow<'a> {
        #[inline]
        pub(crate) fn new() -> Self {
            Self {
                _private: PhantomData,
            }
        }
    }
}

pub use select_narrow_token::SelectNarrow;

/// Sealed: types that can appear as the true/false arms of a
/// `select`. The associated `Output` pins the result *id*'s shape to the
/// arm category, so `b.select(cond, a, b)` on `IntValue<W>` arms
/// yields an [`IntValueId<W, B>`](crate::IntValueId), on `FloatValue<K>`
/// arms a [`FloatValueId<K, B>`](crate::FloatValueId), and on
/// [`PointerValue<A>`] arms a [`PointerValueId<A, B>`](crate::PointerValueId),
/// in the arms' shared address space.
/// The narrowing itself is unchanged — only the currency the builder hands
/// back. Mirrors LangRef's invariant that the two arms must have identical
/// IR types.
///
/// Each category is implemented for **both** the borrowing handle and the
/// storable id, so chaining two flipped builder results into a select needs no
/// round trip through the module. An id arm resolves like every other operand
/// position — module-checked and fallible, yielding
/// [`IrError::ForeignValueId`] for an id minted elsewhere — which is why
/// The internal `arm_value` method takes a [`ModuleRef`] and returns
/// [`IrResult`], exactly as
/// [`IntoBasicBlockLabel`] does at branch targets.
/// `Output` is unchanged by that: an `IntValueId<W, B>` arm yields the same
/// `IntValueId<W, B>` its handle does, so the two spellings are
/// interchangeable at the call site *and* at the binding.
pub trait SelectArm<'ctx, B: ModuleBrand>: Sized + select_arm_sealed::Sealed {
    type Output;
    #[doc(hidden)]
    fn from_select_value(v: Value<'ctx, B>, narrow: &SelectNarrow<'_>) -> Self::Output;
    #[doc(hidden)]
    fn arm_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>>;
}

mod select_arm_sealed {
    use super::{
        FloatKind, FloatValue, FloatValueId, IntValue, IntValueId, IntWidth, ModuleBrand,
        PointerValue, PointerValueId,
    };

    pub trait Sealed {}

    impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx> Sealed for IntValue<'ctx, W, B> {}
    impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> Sealed for FloatValue<'ctx, K, B> {}
    impl<'ctx, A: crate::AddrSpace, B: ModuleBrand + 'ctx> Sealed for PointerValue<'ctx, A, B> {}

    impl<W: IntWidth, B: ModuleBrand> Sealed for IntValueId<W, B> {}
    impl<K: FloatKind, B: ModuleBrand> Sealed for FloatValueId<K, B> {}
    impl<A: crate::AddrSpace, B: ModuleBrand> Sealed for PointerValueId<A, B> {}
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for IntValue<'ctx, W, B> {
    type Output = IntValueId<W, B>;
    #[inline]
    fn from_select_value(v: Value<'ctx, B>, _narrow: &SelectNarrow<'_>) -> Self::Output {
        IntValue::<W, B>::from_value_unchecked(v).id()
    }
    #[inline]
    fn arm_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        // Boundary: refuse a handle minted by another module.
        self.slot_in(module.id())?;
        Ok(IsValue::as_erased(self))
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for FloatValue<'ctx, K, B> {
    type Output = FloatValueId<K, B>;
    #[inline]
    fn from_select_value(v: Value<'ctx, B>, _narrow: &SelectNarrow<'_>) -> Self::Output {
        FloatValue::<K, B>::from_value_unchecked(v).id()
    }
    #[inline]
    fn arm_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        // Boundary: refuse a handle minted by another module.
        self.slot_in(module.id())?;
        Ok(IsValue::as_erased(self))
    }
}

// Both arms are one Rust type, so they share `A`, and the result keeps it.
impl<'ctx, A: crate::AddrSpace, B: ModuleBrand + 'ctx> SelectArm<'ctx, B>
    for PointerValue<'ctx, A, B>
{
    type Output = PointerValueId<A, B>;
    #[inline]
    fn from_select_value(v: Value<'ctx, B>, _narrow: &SelectNarrow<'_>) -> Self::Output {
        PointerValue::from_value_unchecked(v).id()
    }
    #[inline]
    fn arm_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        // Boundary: refuse a handle minted by another module.
        self.slot_in(module.id())?;
        Ok(IsValue::as_erased(self))
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for IntValueId<W, B> {
    type Output = IntValueId<W, B>;
    #[inline]
    fn from_select_value(v: Value<'ctx, B>, _narrow: &SelectNarrow<'_>) -> Self::Output {
        IntValue::<W, B>::from_value_unchecked(v).id()
    }
    #[inline]
    fn arm_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        self.into_erased_value(module)
    }
}

impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for FloatValueId<K, B> {
    type Output = FloatValueId<K, B>;
    #[inline]
    fn from_select_value(v: Value<'ctx, B>, _narrow: &SelectNarrow<'_>) -> Self::Output {
        FloatValue::<K, B>::from_value_unchecked(v).id()
    }
    #[inline]
    fn arm_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        self.into_erased_value(module)
    }
}

impl<'ctx, A: crate::AddrSpace, B: ModuleBrand + 'ctx> SelectArm<'ctx, B> for PointerValueId<A, B> {
    type Output = PointerValueId<A, B>;
    #[inline]
    fn from_select_value(v: Value<'ctx, B>, _narrow: &SelectNarrow<'_>) -> Self::Output {
        PointerValue::from_value_unchecked(v).id()
    }
    #[inline]
    fn arm_value(self, module: ModuleRef<'ctx, B>) -> IrResult<Value<'ctx, B>> {
        self.into_erased_value(module)
    }
}

impl<'m, 'ctx, B, F, S, R> IrBuilder<'m, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    /// Produce `select i1 <cond>, <ty> <true>, <ty> <false>`.
    /// Mirrors `IRBuilder::CreateSelect`.
    ///
    /// Both arms must share the same Rust type `A`, which pins the
    /// IR-type invariant that LangRef requires. The returned storable id
    /// is `A::Output`, statically tied to the arm category.
    pub fn select<C, A, Name>(
        &self,
        cond: C,
        true_arm: A,
        false_arm: A,
        name: Name,
    ) -> IrResult<A::Output>
    where
        Name: AsRef<str>,
        C: IntoIntValue<'ctx, bool, B>,
        A: SelectArm<'ctx, B> + Copy,
    {
        let c = cond.into_int_value(self.mutable_ref())?;
        let true_v = true_arm.arm_value(self.mutable_ref())?;
        let true_ty = true_v.ty().slot_trusting_same_module();
        let false_v = false_arm.arm_value(self.mutable_ref())?;
        let false_ty = false_v.ty().slot_trusting_same_module();
        if true_ty != false_ty {
            return Err(IrError::TypeIdentityMismatch {
                expected: true_v.ty().rendered(),
                got: false_v.ty().rendered(),
            });
        }
        if self.fold_operands_resolved([c.as_erased(), true_v, false_v])
            && let Some(folded) =
                self.folder
                    .fold_select_dyn(self.fold_writer(), c.as_erased(), true_v, false_v)?
        {
            let folded = self.checked_folded_value(folded, true_ty)?;
            return Ok(A::from_select_value(folded, &SelectNarrow::new()));
        }
        // Internal: the condition and both arms were admitted by their lifts.
        let payload = SelectInstData::new(
            c.slot_trusting_same_module(),
            true_v.slot_trusting_same_module(),
            false_v.slot_trusting_same_module(),
        );
        let inst = self.publish_instruction(true_ty, InstructionKindData::Select(payload), name)?;
        Ok(A::from_select_value(inst.to_erased(), &SelectNarrow::new()))
    }
}

/// The `InstructionKindData` constructor for an integer binary opcode, or
/// `None` when the opcode is a floating-point one.
///
/// `BinaryOpcode` spans both domains — it is the union LLVM spells as
/// `BinaryOperator`'s opcode range — so a dispatcher over integer binops has
/// to reject the FP half rather than assume it away.
/// The `InstructionKindData` constructor for a floating-point binary opcode,
/// or `None` when the opcode is an integer one.
///
/// The mirror of [`int_binop_kind_ctor`]: `BinaryOpcode` spans both domains, so
/// a dispatcher over one half has to reject the other rather than assume it
/// away.
fn fp_binop_kind_ctor(opcode: BinaryOpcode) -> Option<fn(BinaryOpData) -> InstructionKindData> {
    Some(match opcode {
        BinaryOpcode::Fadd => InstructionKindData::Fadd,
        BinaryOpcode::Fsub => InstructionKindData::Fsub,
        BinaryOpcode::Fmul => InstructionKindData::Fmul,
        BinaryOpcode::Fdiv => InstructionKindData::Fdiv,
        BinaryOpcode::Frem => InstructionKindData::Frem,
        _ => return None,
    })
}

fn int_binop_kind_ctor(opcode: BinaryOpcode) -> Option<fn(BinaryOpData) -> InstructionKindData> {
    Some(match opcode {
        BinaryOpcode::Add => InstructionKindData::Add,
        BinaryOpcode::Sub => InstructionKindData::Sub,
        BinaryOpcode::Mul => InstructionKindData::Mul,
        BinaryOpcode::Udiv => InstructionKindData::Udiv,
        BinaryOpcode::Sdiv => InstructionKindData::Sdiv,
        BinaryOpcode::Urem => InstructionKindData::Urem,
        BinaryOpcode::Srem => InstructionKindData::Srem,
        BinaryOpcode::Shl => InstructionKindData::Shl,
        BinaryOpcode::Lshr => InstructionKindData::Lshr,
        BinaryOpcode::Ashr => InstructionKindData::Ashr,
        BinaryOpcode::And => InstructionKindData::And,
        BinaryOpcode::Or => InstructionKindData::Or,
        BinaryOpcode::Xor => InstructionKindData::Xor,
        BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem => return None,
    })
}

// --------------------------------------------------------------------------
// Aggregate path resolution helper
// --------------------------------------------------------------------------

/// Walk the aggregate `root` by `indices` and return the leaf type.
/// Mirrors `ExtractValueInst::getIndexedType` in `Instructions.cpp`, which
/// rejects (rather than clamps) an index at or past the element count.
fn walk_aggregate_for_builder(
    m: &ModuleCore,
    root: TypeSlot,
    indices: &[u32],
) -> IrResult<TypeSlot> {
    let mut cur = root;
    for &idx in indices {
        let d = m.context().type_data(cur);
        match d {
            TypeData::Array { elem, n } => {
                let count_u64 = *n;
                if u64::from(idx) >= count_u64 {
                    return Err(IrError::AggregateIndexOutOfRange {
                        index: idx,
                        count: count_u64,
                    });
                }
                cur = *elem;
            }
            TypeData::Struct(s) => {
                let body = s.body.borrow();
                match body.as_ref() {
                    Some(b) => {
                        // `elements.len()` is a `usize` count of an in-memory
                        // Vec, so it always fits `u64` on every platform this
                        // targets; treat overflow as out-of-range rather
                        // than masking it, matching the array arm above.
                        let count_u64 = u64::try_from(b.elements.len()).map_err(|_| {
                            IrError::AggregateIndexOutOfRange {
                                index: idx,
                                count: u64::MAX,
                            }
                        })?;
                        if u64::from(idx) >= count_u64 {
                            return Err(IrError::AggregateIndexOutOfRange {
                                index: idx,
                                count: count_u64,
                            });
                        }
                        // 16-bit-usize targets are unsupported; erroring (not unreachable!) here keeps
                        // the aggregate walk total without a new invariant.
                        let i = usize::try_from(idx).map_err(|_| {
                            IrError::AggregateIndexOutOfRange {
                                index: idx,
                                count: count_u64,
                            }
                        })?;
                        cur = b.elements[i];
                    }
                    None => {
                        return Err(IrError::TypeMismatch {
                            expected: TypeKindLabel::Struct,
                            got: Type::<DynBrand, ReadOnly>::new(cur, m).kind_label(),
                        });
                    }
                }
            }
            _ => {
                return Err(IrError::TypeMismatch {
                    expected: TypeKindLabel::Struct,
                    got: Type::<DynBrand, ReadOnly>::new(cur, m).kind_label(),
                });
            }
        }
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Linkage;

    /// llvmkit-specific. IRBuilderBase::SetInsertPoint has no layout
    /// token. An SSA cursor must borrow one and keep the current point
    /// when admission of a new block fails.
    #[test]
    fn ssa_cursor_holds_layout_across_failed_reposition() -> IrResult<()> {
        let mut owned = Module::dynamic("cursor")?;
        let mut key = owned.layout_token();
        let module = key.module();
        let id = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let function = module.resolve(id)?;
        let entry = function.append_basic_block(&mut key, "entry")?;
        let exit = function.append_basic_block(&mut key, "exit")?;
        let target = exit.id();
        IrBuilder::at_end(&mut key, exit)?.ret_void()?;
        let mut cursor = SsaCursor::new(&mut key);
        cursor.position(entry.id(), ConstantFolder)?;
        assert!(matches!(
            cursor.position(target, ConstantFolder),
            Err(IrError::Builder(BuilderError::PositionAfterTerminator))
        ));
        let current = cursor.current().unwrap();
        assert_eq!(current.insert_block().id(), entry.id());
        current.typed_alloca::<i32, _>("slot")?;
        IrBuilder::at_end(&mut key, entry)?.br(target)?;
        owned.verify()?;
        Ok(())
    }

    /// Hostile in-crate folder simulating a *buggy* native typed-hook
    /// override -- the class of bug `ConstantFolder`'s own native typed
    /// overrides (see `ir_builder/constant_folder.rs`) are now structurally
    /// incapable of committing, because every one of them re-types its
    /// erased fold result through `W::narrow` / `K::narrow` instead of
    /// rewrapping it unchecked on the authority of a prose invariant audit.
    /// Unlike `tests/constant_folder_builder.rs`'s external
    /// `WideningDynFolder` (which can only override the erased
    /// `fold_bin_op_dyn` hook and so gets caught by
    /// `folder::narrow_folded_int`'s TypeSlot re-check before the builder ever
    /// sees the result), this folder overrides the *typed* hooks directly
    /// and answers with an `IntValue<'ctx, W, B>` built via the
    /// crate-internal `IntValue::from_value_unchecked` escape hatch
    /// (`pub(crate)` in `value.rs`, reachable here because this module lives
    /// at the crate root, same as `value`). That constructor performs no
    /// width check at all, so these overrides can -- and deliberately do --
    /// lie about the width of the `stored` payload: they always answer with
    /// a 64-bit constant, regardless of `W`. Because these are *native*
    /// overrides (not the trait's delegating default bodies at `folder.rs`),
    /// `narrow_folded_int` / `narrow_folded_cast_int` never run on this
    /// path; the only remaining guard is the builder's own
    /// `accept_folded_int` / `accept_folded_cast_int` type check.
    #[derive(Branded)]
    #[branded(Debug, Clone, Copy)]
    struct HostileTypedFolder<'ctx, B: ModuleBrand + 'ctx> {
        /// Always a 64-bit constant, deliberately the wrong width for any
        /// 32-bit `W` the builder calls this with.
        stored: IntValue<'ctx, i64, B>,
    }

    impl<'ctx, B: ModuleBrand + 'ctx> IrBuilderFolder<'ctx, B> for HostileTypedFolder<'ctx, B> {
        fn fold_int_bin_op<W: IntWidth>(
            &self,
            _: crate::FoldWriter<'_, B>,
            _opcode: BinaryOpcode,
            _lhs: IntValue<'ctx, W, B>,
            _rhs: IntValue<'ctx, W, B>,
        ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
            // Bypasses `narrow_folded_int` entirely: this reuses the
            // already-erased `Value` payload behind `self.stored` (a
            // 64-bit constant) and rewraps it as `IntValue<'ctx, W, B>` via
            // the unchecked constructor. This is the shape
            // `ConstantFolder::fold_int_bin_op` used before `bf57e17`, when
            // a prose "kernel invariant" audit was the only thing standing
            // between it and a mistyped handle -- written out here by hand
            // with the audit deliberately false: the payload's true IR type
            // is `i64` and matches no 32-bit `W`, static or dyn.
            Ok(Some(IntValue::<W, B>::from_value_unchecked(
                self.stored.as_erased(),
            )))
        }

        // `IRBuilder::CreateAdd` reaches `FoldNoWrapBinOp`, `CreateUDiv`
        // reaches `FoldExactBinOp` and `CreateAnd` reaches `FoldBinOp`, so a
        // folder that means to lie to *any* integer emitter has to lie through
        // all three. Which one a given emitter picks is the dispatch's subject,
        // not this folder's, and keeping the three in step here is what stops a
        // re-route turning these tests green by accident -- "no fold happened"
        // and "the fold was rejected" both end in `expect_err` otherwise.
        fn fold_int_bin_op_no_wrap<W: IntWidth>(
            &self,
            writer: crate::FoldWriter<'_, B>,
            opcode: BinaryOpcode,
            lhs: IntValue<'ctx, W, B>,
            rhs: IntValue<'ctx, W, B>,
            _flags: OverflowFlags,
        ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
            self.fold_int_bin_op(writer, opcode, lhs, rhs)
        }

        fn fold_int_bin_op_exact<W: IntWidth>(
            &self,
            writer: crate::FoldWriter<'_, B>,
            opcode: BinaryOpcode,
            lhs: IntValue<'ctx, W, B>,
            rhs: IntValue<'ctx, W, B>,
            _exact: ExactFlags,
        ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
            self.fold_int_bin_op(writer, opcode, lhs, rhs)
        }

        fn fold_cast_to_int<W: IntWidth>(
            &self,
            _: crate::FoldWriter<'_, B>,
            _opcode: CastOpcode,
            _value: Value<'ctx, B>,
            _dest_ty: IntType<'ctx, W, B>,
        ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
            // Cast twin of `fold_int_bin_op` above, lying the same way: the
            // requested destination type is ignored and the 64-bit `stored`
            // payload is rewrapped as the destination's `W`. Drives
            // `accept_folded_cast_int`, which checks against `dst_ty`
            // rather than an operand.
            Ok(Some(IntValue::<W, B>::from_value_unchecked(
                self.stored.as_erased(),
            )))
        }
    }

    /// Float twin of [`HostileTypedFolder`], overriding the typed *float*
    /// hooks with the same lie: `FloatValue::from_value_unchecked` forges a
    /// static `K` exactly as freely as `IntValue`'s forges a static `W`, so
    /// both overrides answer with a `double` payload regardless of the `K`
    /// asked for. Drives the two float acceptors
    /// (`accept_folded_fp` / `accept_folded_cast_fp`), which the same
    /// `bf57e17` change made unconditional.
    #[derive(Branded)]
    #[branded(Debug, Clone, Copy)]
    struct HostileTypedFpFolder<'ctx, B: ModuleBrand + 'ctx> {
        /// Always a `double` constant, deliberately the wrong kind for any
        /// `float` `K` the builder calls this with.
        stored: FloatValue<'ctx, f64, B>,
    }

    impl<'ctx, B: ModuleBrand + 'ctx> IrBuilderFolder<'ctx, B> for HostileTypedFpFolder<'ctx, B> {
        fn fold_fp_bin_op<K: FloatKind>(
            &self,
            _: crate::FoldWriter<'_, B>,
            _opcode: BinaryOpcode,
            _lhs: FloatValue<'ctx, K, B>,
            _rhs: FloatValue<'ctx, K, B>,
            _fmf: FastMathFlags,
        ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
            Ok(Some(FloatValue::<K, B>::from_value_unchecked(
                IsValue::as_erased(self.stored),
            )))
        }

        fn fold_cast_to_fp<K: FloatKind>(
            &self,
            _: crate::FoldWriter<'_, B>,
            _opcode: CastOpcode,
            _value: Value<'ctx, B>,
            _dest_ty: FloatType<'ctx, K, B>,
        ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
            Ok(Some(FloatValue::<K, B>::from_value_unchecked(
                IsValue::as_erased(self.stored),
            )))
        }
    }

    /// Locks `accept_folded_int` (`ir_builder.rs`) as the seam that rejects a
    /// wrong-width result from a *native* typed-hook override -- the bug
    /// class external folders are compile-time barred from producing
    /// (see the sibling compile-fail golden
    /// `tests/compile_fail/folder_typed_wrong_width.rs`, which locks the
    /// external-facing half of this contract) but an in-crate folder can
    /// still write by hand via `from_value_unchecked`.
    ///
    /// Trace confirming *this* line rejects, not `narrow_folded_int`:
    /// `int_add::<IntDyn, _, _, _>` (this file, `int_add`) routes through
    /// `int_binop_flagged`, whose `Add` arm calls
    /// `self.folder.fold_int_bin_op_no_wrap(self.fold_writer(), BinaryOpcode::Add, lhs, rhs,
    /// OverflowFlags::new())` -- the hook `IRBuilder::CreateAdd` reaches.
    /// `HostileTypedFolder`'s override above is a *native* override of
    /// that hook, so it runs directly -- it never calls
    /// `fold_bin_op_dyn` or `folder::narrow_folded_int` (those only run
    /// inside the *trait's default* body, which this override replaces).
    /// The native override returns `Ok(Some(wrong_width_value))`
    /// straight back to `int_add`, which forwards it to
    /// `self.accept_folded_int(folded, lhs)`. Inside `accept_folded_int`,
    /// `folded.slot_in(self.module.id())` first admits the result through
    /// the checked door (it is this module's own constant, so it passes);
    /// then `like.as_erased().ty().require_match(folded.as_erased().ty())`
    /// compares the two types, which differ (the stored value's real type is
    /// `i64`, `lhs`'s is the 32-bit custom-width `IntDyn` type). Both are
    /// integers, so `require_match` reports the widths and
    /// `accept_folded_int` returns
    /// `Err(IrError::OperandWidthMismatch { lhs: 32, rhs: 64 })`.
    /// That is the exact line under test; `narrow_folded_int` is never
    /// reached on this path. The comparison is unconditional -- it no
    /// longer keys on `W::static_bits().is_none()` -- so `W = IntDyn` no
    /// longer selects it; the static-`W` sibling test below covers the
    /// other marker class.
    #[test]
    fn hostile_native_typed_override_wrong_width_rejected_by_accept_folded_int()
    -> Result<(), IrError> {
        let mut module = crate::module_new!("hostile-typed-folder")?;
        let mut key = module.layout_token();
        let m = key.module();
        let i32_dyn_ty = m.custom_width_int_type(32)?;
        let i64_dyn_ty = m.custom_width_int_type(64)?;
        let fn_ty = m.function_type_no_parameters(m.i32_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

        let stored: IntValue<'_, i64, _> =
            IntValue::from_value_unchecked(i64_dyn_ty.const_zero().as_erased());
        let folder = HostileTypedFolder { stored };
        let b = IrBuilder::with_folder(&mut key, folder).position_at_end(entry)?;

        let lhs = i32_dyn_ty.const_int_checked(1_i32)?;
        let rhs = i32_dyn_ty.const_int_checked(2_i32)?;

        let err = b
            .int_add::<IntDyn, _, _, _>(lhs, rhs, "sum")
            .expect_err("wrong-width native-override fold result is rejected");

        // Both sides are integers, so the acceptor reports the widths
        // rather than a `TypeMismatch { expected: Integer, got: Integer }`
        // that could not say which width was wrong.
        assert_eq!(err, IrError::OperandWidthMismatch { lhs: 32, rhs: 64 });
        assert_eq!(b.insert_block().instructions()?.len(), 0);
        Ok(())
    }

    /// Sibling of the `IntDyn` case above, at a *static* width. This is the
    /// half `accept_folded_int`'s old `W::static_bits().is_none() &&`
    /// short-circuit let through: the same `HostileTypedFolder` answers
    /// `int_add::<i32, _, _, _>` with its 64-bit `stored` payload
    /// rewrapped as `IntValue<'ctx, i32, B>`, and because the guard skipped
    /// the TypeSlot compare whenever the marker was static, the builder
    /// accepted it -- handing back an `IntValue<'_, i32>` whose real IR type
    /// is `i64`. A mistyped handle escaping into user code.
    ///
    /// The static marker is not self-guaranteeing: `from_value_unchecked`
    /// mints an `IntValue<W>` without ever consulting the payload's runtime
    /// type, so `W` is only as honest as the in-crate caller that wrote it.
    /// The acceptor now compares TypeIds for every marker, which is exactly
    /// what this test locks.
    #[test]
    fn hostile_native_typed_override_wrong_width_rejected_at_static_width() -> Result<(), IrError> {
        let mut module = crate::module_new!("hostile-typed-folder-static")?;
        let mut key = module.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let i64_ty = m.i64_type();
        let fn_ty = m.function_type_no_parameters(m.i32_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

        // `stored`'s REAL IR type is i64; the folder hands it back as
        // `IntValue<W>` for whatever `W` the builder asks for -- here i32.
        // The handle itself is built through the *checked* path: this is
        // the honest half of the setup (`const_zero()` on an `i64_ty`
        // genuinely is an i64), and in a test whose whole subject is
        // `from_value_unchecked` lying, the lie belongs only where it is
        // under test -- inside the folder's override.
        let stored: IntValue<'_, i64, _> = i64::narrow(i64_ty.const_zero().as_erased())?;
        let folder = HostileTypedFolder { stored };
        let b = IrBuilder::with_folder(&mut key, folder).position_at_end(entry)?;

        let lhs = i32_ty.const_int(1_i32);
        let rhs = i32_ty.const_int(2_i32);

        let err = b
            .int_add::<i32, _, _, _>(lhs, rhs, "sum")
            .expect_err("wrong-width fold result must be rejected at a static width too");

        assert_eq!(err, IrError::OperandWidthMismatch { lhs: 32, rhs: 64 });
        assert_eq!(b.insert_block().instructions()?.len(), 0);
        Ok(())
    }

    /// Locks `accept_folded_cast_int` at a *static* destination width --
    /// the cast sibling of the two `accept_folded_int` tests above, and one
    /// of the three acceptors `bf57e17` made unconditional without proof.
    ///
    /// Casts have no same-type operand to compare against, so the acceptor
    /// checks the fold result against `dst_ty` instead of a `like` operand.
    /// `trunc::<i64, i32>` asks the folder to narrow an i64 to i32;
    /// `HostileTypedFolder::fold_cast_to_int` ignores the destination and
    /// answers with its 64-bit `stored` payload rewrapped as
    /// `IntValue<'ctx, i32, B>`. Being a native override it bypasses
    /// `folder::narrow_folded_cast_int`, so `accept_folded_cast_int`'s
    /// TypeSlot compare against `dst_ty` is the only thing between that lie
    /// and a mistyped handle -- and before `bf57e17` it was skipped outright
    /// for a static `Dst`.
    #[test]
    fn hostile_native_typed_override_wrong_width_rejected_by_accept_folded_cast_int()
    -> Result<(), IrError> {
        let mut module = crate::module_new!("hostile-typed-folder-cast-int")?;
        let mut key = module.layout_token();
        let m = key.module();
        let i32_ty = m.i32_type();
        let i64_ty = m.i64_type();
        let fn_ty = m.function_type_no_parameters(m.i32_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

        let stored: IntValue<'_, i64, _> = i64::narrow(i64_ty.const_zero().as_erased())?;
        let folder = HostileTypedFolder { stored };
        let b = IrBuilder::with_folder(&mut key, folder).position_at_end(entry)?;

        let src: IntValue<'_, i64, _> = i64::narrow(i64_ty.const_int(1_i64).as_erased())?;
        let err = b
            .trunc::<i64, i32, _, _>(src, i32_ty, "narrowed")
            .expect_err("wrong-width cast fold result must be rejected at a static width");

        assert_eq!(err, IrError::OperandWidthMismatch { lhs: 32, rhs: 64 });
        assert_eq!(b.insert_block().instructions()?.len(), 0);
        Ok(())
    }

    /// Float twin of `..._rejected_at_static_width`, locking
    /// `accept_folded_fp` at a *static* kind.
    ///
    /// `HostileTypedFpFolder::fold_fp_bin_op` answers `fp_add::<f32>`
    /// with its `double` `stored` payload rewrapped as
    /// `FloatValue<'ctx, f32, B>`. Unlike the int side, the error names both
    /// kinds directly: `TypeKindLabel` has a distinct variant per float kind,
    /// so `TypeMismatch { expected: Float, got: Double }` is already precise
    /// and needs no width-carrying variant.
    #[test]
    fn hostile_native_typed_override_wrong_kind_rejected_by_accept_folded_fp() -> Result<(), IrError>
    {
        let mut module = crate::module_new!("hostile-typed-fp-folder")?;
        let mut key = module.layout_token();
        let m = key.module();
        let f32_ty = m.f32_type();
        let f64_ty = m.f64_type();
        let fn_ty = m.function_type_no_parameters(m.i32_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

        let stored: FloatValue<'_, f64, _> = f64::narrow(f64_ty.const_double(0.0).as_erased())?;
        let folder = HostileTypedFpFolder { stored };
        let b = IrBuilder::with_folder(&mut key, folder).position_at_end(entry)?;

        let lhs = f32_ty.const_float(1.0_f32);
        let rhs = f32_ty.const_float(2.0_f32);

        let err = b
            .fp_add::<f32, _, _, _>(lhs, rhs, "sum")
            .expect_err("wrong-kind fold result must be rejected at a static kind");

        // The acceptor compares two runtime types, so it reports their
        // spellings: `TypeKindLabel` alone would be contentless whenever both
        // sides landed on one kind.
        assert_eq!(
            err,
            IrError::TypeIdentityMismatch {
                expected: f32_ty.as_type().rendered(),
                got: f64_ty.as_type().rendered(),
            }
        );
        assert_eq!(b.insert_block().instructions()?.len(), 0);
        Ok(())
    }

    /// Locks `accept_folded_cast_fp` at a *static* destination kind -- the
    /// last of the four acceptors, and the float twin of
    /// `..._rejected_by_accept_folded_cast_int`.
    ///
    /// `fp_trunc::<f64, f32>` asks the folder to narrow a `double` to
    /// a `float`; `HostileTypedFpFolder::fold_cast_to_fp` ignores the
    /// destination and answers with the `double` `stored` payload rewrapped
    /// as `FloatValue<'ctx, f32, B>`, leaving the acceptor's compare against
    /// `dst_ty` as the only guard.
    #[test]
    fn hostile_native_typed_override_wrong_kind_rejected_by_accept_folded_cast_fp()
    -> Result<(), IrError> {
        let mut module = crate::module_new!("hostile-typed-fp-folder-cast")?;
        let mut key = module.layout_token();
        let m = key.module();
        let f32_ty = m.f32_type();
        let f64_ty = m.f64_type();
        let fn_ty = m.function_type_no_parameters(m.i32_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

        let stored: FloatValue<'_, f64, _> = f64::narrow(f64_ty.const_double(0.0).as_erased())?;
        let folder = HostileTypedFpFolder { stored };
        let b = IrBuilder::with_folder(&mut key, folder).position_at_end(entry)?;

        let src: FloatValue<'_, f64, _> = f64::narrow(f64_ty.const_double(1.0).as_erased())?;
        let err = b
            .fp_trunc::<f64, f32, _, _>(src, f32_ty, "narrowed")
            .expect_err("wrong-kind cast fold result must be rejected at a static kind");

        // The acceptor compares two runtime types, so it reports their
        // spellings: `TypeKindLabel` alone would be contentless whenever both
        // sides landed on one kind.
        assert_eq!(
            err,
            IrError::TypeIdentityMismatch {
                expected: f32_ty.as_type().rendered(),
                got: f64_ty.as_type().rendered(),
            }
        );
        assert_eq!(b.insert_block().instructions()?.len(), 0);
        Ok(())
    }
}
