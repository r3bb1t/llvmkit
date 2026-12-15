//! Shared payload structs for instructions. Mirrors
//! `llvm/include/llvm/IR/InstrTypes.h`.
//!
//! The upstream `InstrTypes.h` is a grab-bag of base classes
//! (`UnaryInstruction`, `BinaryOperator`, `CastInst`, `CallBase`, ...)
//! that lift shared layout out of [`Instructions.h`](crate::instructions).
//! The payloads here cover the full opcode set the crate models: binary
//! operators, casts, memory ops, calls, comparisons, `phi`,
//! vector/aggregate ops, atomics, and the EH/funclet family.
//!
//! The structs here are **storage payloads**, not public handles. They
//! are stored inside the per-instruction storage record
//! in the value arena. Public per-opcode handles live in
//! [`crate::instructions`].

use core::cell::Cell;

use crate::publication_cell::{PublicationCell, PublicationStorage};

use super::atomicrmw_binop::AtomicRmwBinOp;
use super::cmp_predicate::{FloatPredicate, IntPredicate};
use super::gep_no_wrap_flags::GepNoWrapFlags;
use crate::Branded;
use crate::attributes::{
    AllocFnKind, AttrIndex, AttrKind, AttributeStorage, CaptureInfo, MemoryEffects,
};
use crate::capability::{Capability, Mutable};
use crate::constant::ConstantData;
use crate::constant_range::{ConstantRange, PreferredRangeType};
use crate::error::{IrError, IrResult};
use crate::fmf::FastMathFlags;
use crate::function::FunctionValue;
use crate::instruction::{InstructionData, InstructionKindData};
use crate::intrinsics::IntrinsicId;
use crate::llvm_context::Context;
use crate::marker::Dyn;
use crate::module::{ModuleBrand, ModuleCore, ModuleId, ModuleRef, PendingSemanticEdit};
use crate::support::alignment::MaybeAlign;
use crate::support::atomic_ordering::{
    AtomicLoadOrdering, AtomicRmwOrdering, AtomicStoreOrdering, CmpXchgFailureOrdering,
    CmpXchgSuccessOrdering, FenceOrdering,
};
use crate::support::known_fp_class::FpClassTest;
use crate::sync_scope::SyncScope;
use crate::value::{IsValue, Value, ValueKindData, ValueSlot, ValueSlotAccess};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOpcode {
    Add,
    Sub,
    Mul,
    Udiv,
    Sdiv,
    Urem,
    Srem,
    Shl,
    Lshr,
    Ashr,
    And,
    Or,
    Xor,
    Fadd,
    Fsub,
    Fmul,
    Fdiv,
    Frem,
}

impl BinaryOpcode {
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Sub => "sub",
            Self::Mul => "mul",
            Self::Udiv => "udiv",
            Self::Sdiv => "sdiv",
            Self::Urem => "urem",
            Self::Srem => "srem",
            Self::Shl => "shl",
            Self::Lshr => "lshr",
            Self::Ashr => "ashr",
            Self::And => "and",
            Self::Or => "or",
            Self::Xor => "xor",
            Self::Fadd => "fadd",
            Self::Fsub => "fsub",
            Self::Fmul => "fmul",
            Self::Fdiv => "fdiv",
            Self::Frem => "frem",
        }
    }

    pub const fn is_commutative(self) -> bool {
        matches!(
            self,
            Self::Add | Self::Mul | Self::And | Self::Or | Self::Xor | Self::Fadd | Self::Fmul
        )
    }

    pub const fn is_associative(self) -> bool {
        matches!(
            self,
            Self::Add | Self::Mul | Self::And | Self::Or | Self::Xor
        )
    }

    pub const fn is_int_div_rem(self) -> bool {
        matches!(self, Self::Udiv | Self::Sdiv | Self::Urem | Self::Srem)
    }

    /// Mirrors `ConstantExpr::isDesirableBinOp`: whether LLVM 22 keeps a
    /// constant expression of this operator. Answered by the one opcode map
    /// the folders build expressions from, so the two cannot disagree.
    pub const fn is_desirable_constant_expr(self) -> bool {
        crate::constant::ConstantExprOpcode::from_binary_opcode(self).is_some()
    }

    pub const fn is_supported_constant_expr(self) -> bool {
        self.is_desirable_constant_expr()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOpcode {
    Fneg,
}

/// Every instruction opcode, as one closed enum.
///
/// Mirrors the enumerator set `llvm/IR/Instruction.def` generates into
/// `Instruction::TermOps` / `UnaryOps` / `BinaryOps` / `MemoryOps` / `CastOps`
/// / `FuncletPadOps` / `OtherOps`, which upstream reads back through
/// `Instruction::getOpcode` as a bare `unsigned`.
///
/// llvmkit spells it as one enum rather than an integer for the usual reason —
/// a `match` on it is total and an out-of-range opcode is unrepresentable — and
/// as *one* enum rather than seven because upstream's own switches
/// (`isSafeToSpeculativelyExecuteWithOpcode`, `Instruction::mayThrow`) span the
/// groups. [`Self::group`] recovers the group when a caller wants it.
///
/// `UserOp1` and `UserOp2` are **absent**. `Instruction.def` reserves them for
/// out-of-tree passes to use internally; llvmkit has no storage variant that
/// could hold one, so listing them would name opcodes no instruction here can
/// have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Opcode {
    // Terminators, in `Instruction.def` order.
    /// `ret`
    Ret,
    /// `br`
    Br,
    /// `switch`
    Switch,
    /// `indirectbr`
    IndirectBr,
    /// `invoke`
    Invoke,
    /// `resume`
    Resume,
    /// `unreachable`
    Unreachable,
    /// `cleanupret`
    CleanupReturn,
    /// `catchret`
    CatchReturn,
    /// `catchswitch`
    CatchSwitch,
    /// `callbr`
    CallBr,
    // Unary operators.
    /// `fneg`
    Fneg,
    // Binary operators.
    /// `add`
    Add,
    /// `fadd`
    Fadd,
    /// `sub`
    Sub,
    /// `fsub`
    Fsub,
    /// `mul`
    Mul,
    /// `fmul`
    Fmul,
    /// `udiv`
    Udiv,
    /// `sdiv`
    Sdiv,
    /// `fdiv`
    Fdiv,
    /// `urem`
    Urem,
    /// `srem`
    Srem,
    /// `frem`
    Frem,
    /// `shl`
    Shl,
    /// `lshr`
    Lshr,
    /// `ashr`
    Ashr,
    /// `and`
    And,
    /// `or`
    Or,
    /// `xor`
    Xor,
    // Memory operators.
    /// `alloca`
    Alloca,
    /// `load`
    Load,
    /// `store`
    Store,
    /// `getelementptr`
    GetElementPtr,
    /// `fence`
    Fence,
    /// `cmpxchg`
    AtomicCmpXchg,
    /// `atomicrmw`
    AtomicRmw,
    // Cast operators.
    /// `trunc`
    Trunc,
    /// `zext`
    Zext,
    /// `sext`
    Sext,
    /// `fptoui`
    FpToUi,
    /// `fptosi`
    FpToSi,
    /// `uitofp`
    UiToFp,
    /// `sitofp`
    SiToFp,
    /// `fptrunc`
    FpTrunc,
    /// `fpext`
    FpExt,
    /// `ptrtoint`
    PtrToInt,
    /// `ptrtoaddr`
    PtrToAddr,
    /// `inttoptr`
    IntToPtr,
    /// `bitcast`
    BitCast,
    /// `addrspacecast`
    AddrSpaceCast,
    // Funclet pad operators.
    /// `cleanuppad`
    CleanupPad,
    /// `catchpad`
    CatchPad,
    // Other operators.
    /// `icmp`
    Icmp,
    /// `fcmp`
    Fcmp,
    /// `phi`
    Phi,
    /// `call`
    Call,
    /// `select`
    Select,
    /// `va_arg`
    VaArg,
    /// `extractelement`
    ExtractElement,
    /// `insertelement`
    InsertElement,
    /// `shufflevector`
    ShuffleVector,
    /// `extractvalue`
    ExtractValue,
    /// `insertvalue`
    InsertValue,
    /// `landingpad`
    LandingPad,
    /// `freeze`
    Freeze,
}

/// Which `Instruction.def` group an [`Opcode`] belongs to.
///
/// Mirrors the `HANDLE_*_INST` families and the `FIRST_*` / `LAST_*` range
/// tests upstream derives from them (`Instruction::isTerminator`,
/// `isBinaryOp`, `isCast`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpcodeGroup {
    /// `HANDLE_TERM_INST`
    Terminator,
    /// `HANDLE_UNARY_INST`
    Unary,
    /// `HANDLE_BINARY_INST`
    Binary,
    /// `HANDLE_MEMORY_INST`
    Memory,
    /// `HANDLE_CAST_INST`
    Cast,
    /// `HANDLE_FUNCLETPAD_INST`
    FuncletPad,
    /// `HANDLE_OTHER_INST`
    Other,
}

impl Opcode {
    /// `.ll` keyword for this opcode. Mirrors `Instruction::getOpcodeName`.
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Ret => "ret",
            Self::Br => "br",
            Self::Switch => "switch",
            Self::IndirectBr => "indirectbr",
            Self::Invoke => "invoke",
            Self::Resume => "resume",
            Self::Unreachable => "unreachable",
            Self::CleanupReturn => "cleanupret",
            Self::CatchReturn => "catchret",
            Self::CatchSwitch => "catchswitch",
            Self::CallBr => "callbr",
            Self::Fneg => "fneg",
            Self::Add => "add",
            Self::Fadd => "fadd",
            Self::Sub => "sub",
            Self::Fsub => "fsub",
            Self::Mul => "mul",
            Self::Fmul => "fmul",
            Self::Udiv => "udiv",
            Self::Sdiv => "sdiv",
            Self::Fdiv => "fdiv",
            Self::Urem => "urem",
            Self::Srem => "srem",
            Self::Frem => "frem",
            Self::Shl => "shl",
            Self::Lshr => "lshr",
            Self::Ashr => "ashr",
            Self::And => "and",
            Self::Or => "or",
            Self::Xor => "xor",
            Self::Alloca => "alloca",
            Self::Load => "load",
            Self::Store => "store",
            Self::GetElementPtr => "getelementptr",
            Self::Fence => "fence",
            Self::AtomicCmpXchg => "cmpxchg",
            Self::AtomicRmw => "atomicrmw",
            Self::Trunc => "trunc",
            Self::Zext => "zext",
            Self::Sext => "sext",
            Self::FpToUi => "fptoui",
            Self::FpToSi => "fptosi",
            Self::UiToFp => "uitofp",
            Self::SiToFp => "sitofp",
            Self::FpTrunc => "fptrunc",
            Self::FpExt => "fpext",
            Self::PtrToInt => "ptrtoint",
            Self::PtrToAddr => "ptrtoaddr",
            Self::IntToPtr => "inttoptr",
            Self::BitCast => "bitcast",
            Self::AddrSpaceCast => "addrspacecast",
            Self::CleanupPad => "cleanuppad",
            Self::CatchPad => "catchpad",
            Self::Icmp => "icmp",
            Self::Fcmp => "fcmp",
            Self::Phi => "phi",
            Self::Call => "call",
            Self::Select => "select",
            Self::VaArg => "va_arg",
            Self::ExtractElement => "extractelement",
            Self::InsertElement => "insertelement",
            Self::ShuffleVector => "shufflevector",
            Self::ExtractValue => "extractvalue",
            Self::InsertValue => "insertvalue",
            Self::LandingPad => "landingpad",
            Self::Freeze => "freeze",
        }
    }

    /// Which `Instruction.def` family declares this opcode.
    pub const fn group(self) -> OpcodeGroup {
        match self {
            Self::Ret
            | Self::Br
            | Self::Switch
            | Self::IndirectBr
            | Self::Invoke
            | Self::Resume
            | Self::Unreachable
            | Self::CleanupReturn
            | Self::CatchReturn
            | Self::CatchSwitch
            | Self::CallBr => OpcodeGroup::Terminator,
            Self::Fneg => OpcodeGroup::Unary,
            Self::Add
            | Self::Fadd
            | Self::Sub
            | Self::Fsub
            | Self::Mul
            | Self::Fmul
            | Self::Udiv
            | Self::Sdiv
            | Self::Fdiv
            | Self::Urem
            | Self::Srem
            | Self::Frem
            | Self::Shl
            | Self::Lshr
            | Self::Ashr
            | Self::And
            | Self::Or
            | Self::Xor => OpcodeGroup::Binary,
            Self::Alloca
            | Self::Load
            | Self::Store
            | Self::GetElementPtr
            | Self::Fence
            | Self::AtomicCmpXchg
            | Self::AtomicRmw => OpcodeGroup::Memory,
            Self::Trunc
            | Self::Zext
            | Self::Sext
            | Self::FpToUi
            | Self::FpToSi
            | Self::UiToFp
            | Self::SiToFp
            | Self::FpTrunc
            | Self::FpExt
            | Self::PtrToInt
            | Self::PtrToAddr
            | Self::IntToPtr
            | Self::BitCast
            | Self::AddrSpaceCast => OpcodeGroup::Cast,
            Self::CleanupPad | Self::CatchPad => OpcodeGroup::FuncletPad,
            Self::Icmp
            | Self::Fcmp
            | Self::Phi
            | Self::Call
            | Self::Select
            | Self::VaArg
            | Self::ExtractElement
            | Self::InsertElement
            | Self::ShuffleVector
            | Self::ExtractValue
            | Self::InsertValue
            | Self::LandingPad
            | Self::Freeze => OpcodeGroup::Other,
        }
    }

    /// Ports `Instruction::isTerminator`.
    pub const fn is_terminator(self) -> bool {
        matches!(self.group(), OpcodeGroup::Terminator)
    }

    /// Ports `Instruction::isEHPad`.
    pub(crate) const fn is_eh_pad(self) -> bool {
        matches!(
            self,
            Self::CatchSwitch | Self::CatchPad | Self::CleanupPad | Self::LandingPad
        )
    }

    /// Ports `Instruction::isUnaryOp`.
    pub const fn is_unary_op(self) -> bool {
        matches!(self.group(), OpcodeGroup::Unary)
    }

    /// Ports `Instruction::isBinaryOp`.
    pub const fn is_binary_op(self) -> bool {
        matches!(self.group(), OpcodeGroup::Binary)
    }

    /// Ports `Instruction::isCast`.
    pub const fn is_cast(self) -> bool {
        matches!(self.group(), OpcodeGroup::Cast)
    }

    /// The binary-operator opcode this is, when it is one.
    pub const fn as_binary_opcode(self) -> Option<BinaryOpcode> {
        Some(match self {
            Self::Add => BinaryOpcode::Add,
            Self::Sub => BinaryOpcode::Sub,
            Self::Mul => BinaryOpcode::Mul,
            Self::Udiv => BinaryOpcode::Udiv,
            Self::Sdiv => BinaryOpcode::Sdiv,
            Self::Urem => BinaryOpcode::Urem,
            Self::Srem => BinaryOpcode::Srem,
            Self::Shl => BinaryOpcode::Shl,
            Self::Lshr => BinaryOpcode::Lshr,
            Self::Ashr => BinaryOpcode::Ashr,
            Self::And => BinaryOpcode::And,
            Self::Or => BinaryOpcode::Or,
            Self::Xor => BinaryOpcode::Xor,
            Self::Fadd => BinaryOpcode::Fadd,
            Self::Fsub => BinaryOpcode::Fsub,
            Self::Fmul => BinaryOpcode::Fmul,
            Self::Fdiv => BinaryOpcode::Fdiv,
            Self::Frem => BinaryOpcode::Frem,
            _ => return None,
        })
    }

    /// The cast opcode this is, when it is one.
    pub const fn as_cast_opcode(self) -> Option<CastOpcode> {
        Some(match self {
            Self::Trunc => CastOpcode::Trunc,
            Self::Zext => CastOpcode::Zext,
            Self::Sext => CastOpcode::Sext,
            Self::FpToUi => CastOpcode::FpToUi,
            Self::FpToSi => CastOpcode::FpToSi,
            Self::UiToFp => CastOpcode::UiToFp,
            Self::SiToFp => CastOpcode::SiToFp,
            Self::FpTrunc => CastOpcode::FpTrunc,
            Self::FpExt => CastOpcode::FpExt,
            Self::PtrToInt => CastOpcode::PtrToInt,
            Self::PtrToAddr => CastOpcode::PtrToAddr,
            Self::IntToPtr => CastOpcode::IntToPtr,
            Self::BitCast => CastOpcode::BitCast,
            Self::AddrSpaceCast => CastOpcode::AddrSpaceCast,
            _ => return None,
        })
    }
}

impl From<BinaryOpcode> for Opcode {
    fn from(opcode: BinaryOpcode) -> Self {
        match opcode {
            BinaryOpcode::Add => Self::Add,
            BinaryOpcode::Sub => Self::Sub,
            BinaryOpcode::Mul => Self::Mul,
            BinaryOpcode::Udiv => Self::Udiv,
            BinaryOpcode::Sdiv => Self::Sdiv,
            BinaryOpcode::Urem => Self::Urem,
            BinaryOpcode::Srem => Self::Srem,
            BinaryOpcode::Shl => Self::Shl,
            BinaryOpcode::Lshr => Self::Lshr,
            BinaryOpcode::Ashr => Self::Ashr,
            BinaryOpcode::And => Self::And,
            BinaryOpcode::Or => Self::Or,
            BinaryOpcode::Xor => Self::Xor,
            BinaryOpcode::Fadd => Self::Fadd,
            BinaryOpcode::Fsub => Self::Fsub,
            BinaryOpcode::Fmul => Self::Fmul,
            BinaryOpcode::Fdiv => Self::Fdiv,
            BinaryOpcode::Frem => Self::Frem,
        }
    }
}

impl From<UnaryOpcode> for Opcode {
    fn from(opcode: UnaryOpcode) -> Self {
        match opcode {
            UnaryOpcode::Fneg => Self::Fneg,
        }
    }
}

impl From<CastOpcode> for Opcode {
    fn from(opcode: CastOpcode) -> Self {
        match opcode {
            CastOpcode::Trunc => Self::Trunc,
            CastOpcode::Zext => Self::Zext,
            CastOpcode::Sext => Self::Sext,
            CastOpcode::FpTrunc => Self::FpTrunc,
            CastOpcode::FpExt => Self::FpExt,
            CastOpcode::FpToUi => Self::FpToUi,
            CastOpcode::FpToSi => Self::FpToSi,
            CastOpcode::UiToFp => Self::UiToFp,
            CastOpcode::SiToFp => Self::SiToFp,
            CastOpcode::PtrToAddr => Self::PtrToAddr,
            CastOpcode::PtrToInt => Self::PtrToInt,
            CastOpcode::IntToPtr => Self::IntToPtr,
            CastOpcode::BitCast => Self::BitCast,
            CastOpcode::AddrSpaceCast => Self::AddrSpaceCast,
        }
    }
}

/// Storage payload for the binary-operator opcodes (`add`, `sub`,
/// `mul`, ...). Mirrors the operand/flag layout of `BinaryOperator`
/// (`InstrTypes.h`).
///
/// Operand slots use [`PublicationCell`] so `Value::replaceAllUsesWith`
/// and single-use rewrites require a pending edit. The flags stay fixed
/// through operand replacement.
#[derive(Debug)]
pub(crate) struct BinaryOpData {
    pub(crate) lhs: PublicationCell<ValueSlot>,
    pub(crate) rhs: PublicationCell<ValueSlot>,
    /// `nuw` (no-unsigned-wrap) flag. Mirrors
    /// `OverflowingBinaryOperator::NoUnsignedWrap`. Applies to
    /// `add` / `sub` / `mul` / `shl`.
    pub(crate) no_unsigned_wrap: bool,
    /// `nsw` (no-signed-wrap) flag. Mirrors
    /// `OverflowingBinaryOperator::NoSignedWrap`. Applies to `add` /
    /// `sub` / `mul` / `shl`.
    pub(crate) no_signed_wrap: bool,
    /// `exact` flag. Mirrors `PossiblyExactOperator::IsExact`.
    /// Applies to `udiv` / `sdiv` / `lshr` / `ashr`.
    pub(crate) is_exact: bool,
    /// Per-instruction fast-math flags. Applies only to FP binops
    /// (`fadd` / `fsub` / `fmul` / `fdiv` / `frem`); empty for integer
    /// opcodes. Mirrors the `FastMathFlags` slot on `FPMathOperator`
    /// (`Operator.h`).
    pub(crate) fmf: FastMathFlags,
    /// `disjoint` flag for `or`. Mirrors `PossiblyDisjointOperator` in
    /// `Operator.h`. When set, the two operands have no bits in common.
    pub(crate) disjoint: bool,
}

impl BinaryOpData {
    pub(crate) fn new(lhs: ValueSlot, rhs: ValueSlot) -> Self {
        Self {
            lhs: PublicationCell::new(lhs),
            rhs: PublicationCell::new(rhs),
            no_unsigned_wrap: false,
            no_signed_wrap: false,
            is_exact: false,
            fmf: FastMathFlags::empty(),
            disjoint: false,
        }
    }
}

// Clones own independent operand cells. Equality compares current values.
impl Clone for BinaryOpData {
    fn clone(&self) -> Self {
        Self {
            lhs: PublicationCell::new(self.lhs.get()),
            rhs: PublicationCell::new(self.rhs.get()),
            no_unsigned_wrap: self.no_unsigned_wrap,
            no_signed_wrap: self.no_signed_wrap,
            is_exact: self.is_exact,
            fmf: self.fmf,
            disjoint: self.disjoint,
        }
    }
}
impl PartialEq for BinaryOpData {
    fn eq(&self, other: &Self) -> bool {
        self.lhs.get() == other.lhs.get()
            && self.rhs.get() == other.rhs.get()
            && self.no_unsigned_wrap == other.no_unsigned_wrap
            && self.no_signed_wrap == other.no_signed_wrap
            && self.is_exact == other.is_exact
            && self.fmf == other.fmf
            && self.disjoint == other.disjoint
    }
}
impl Eq for BinaryOpData {}
impl core::hash::Hash for BinaryOpData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.lhs.get().hash(h);
        self.rhs.get().hash(h);
        self.no_unsigned_wrap.hash(h);
        self.no_signed_wrap.hash(h);
        self.is_exact.hash(h);
        self.fmf.bits().hash(h);
        self.disjoint.hash(h);
    }
}

/// Storage payload for the `ret` terminator. `value: None` is `ret
/// void`. Mirrors `ReturnInst`'s operand layout (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct ReturnOpData {
    pub(crate) value: PublicationCell<Option<ValueSlot>>,
}

impl ReturnOpData {
    pub(crate) fn new(value: Option<ValueSlot>) -> Self {
        Self {
            value: PublicationCell::new(value),
        }
    }
}

impl Clone for ReturnOpData {
    fn clone(&self) -> Self {
        Self {
            value: PublicationCell::new(self.value.get()),
        }
    }
}
impl PartialEq for ReturnOpData {
    fn eq(&self, other: &Self) -> bool {
        self.value.get() == other.value.get()
    }
}
impl Eq for ReturnOpData {}
impl core::hash::Hash for ReturnOpData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.value.get().hash(h);
    }
}

/// Closed enum mirroring the cast opcodes in
/// `Instruction::CastOps` (`Instructions.h`). The set is fixed by the
/// IR spec; new entries are not expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CastOpcode {
    /// `trunc` — narrow an integer to a smaller width.
    Trunc,
    /// `zext` — widen an integer with zero-extension.
    Zext,
    /// `sext` — widen an integer with sign-extension.
    Sext,
    /// `fptrunc` — narrow a float kind.
    FpTrunc,
    /// `fpext` — widen a float kind.
    FpExt,
    /// `fptoui` — float to unsigned integer.
    FpToUi,
    /// `fptosi` — float to signed integer.
    FpToSi,
    /// `uitofp` — unsigned integer to float.
    UiToFp,
    /// `sitofp` — signed integer to float.
    SiToFp,
    /// `ptrtoaddr` — pointer to integer address bits.
    PtrToAddr,
    /// `ptrtoint` — pointer to integer.
    PtrToInt,
    /// `inttoptr` — integer to pointer.
    IntToPtr,
    /// `bitcast` — same-size bit reinterpretation.
    BitCast,
    /// `addrspacecast` — address-space change on a pointer.
    AddrSpaceCast,
}

impl CastOpcode {
    /// `.ll` keyword for this cast opcode.
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Trunc => "trunc",
            Self::Zext => "zext",
            Self::Sext => "sext",
            Self::FpTrunc => "fptrunc",
            Self::FpExt => "fpext",
            Self::FpToUi => "fptoui",
            Self::FpToSi => "fptosi",
            Self::UiToFp => "uitofp",
            Self::SiToFp => "sitofp",
            Self::PtrToAddr => "ptrtoaddr",
            Self::PtrToInt => "ptrtoint",
            Self::IntToPtr => "inttoptr",
            Self::BitCast => "bitcast",
            Self::AddrSpaceCast => "addrspacecast",
        }
    }

    /// Mirrors `ConstantExpr::isDesirableCastOp`: whether LLVM 22 keeps a
    /// constant expression of this cast. Answered by the one opcode map the
    /// folders build expressions from, so the two cannot disagree.
    pub const fn is_desirable_constant_expr(self) -> bool {
        crate::constant::ConstantExprOpcode::from_cast_opcode(self).is_some()
    }

    pub const fn is_supported_constant_expr(self) -> bool {
        self.is_desirable_constant_expr()
    }
}

/// Storage payload for a cast instruction. The destination type is
/// carried in the host [`crate::value::ValueData::ty`] field; this
/// payload only needs the source operand and which opcode to emit.
/// Mirrors the operand layout of `CastInst` (`InstrTypes.h`).
#[derive(Debug)]
pub(crate) struct CastOpData {
    pub(crate) kind: CastOpcode,
    pub(crate) src: PublicationCell<ValueSlot>,
    /// `nneg` flag: applies to `zext` and `uitofp`. When set, the source
    /// value is guaranteed non-negative. Mirrors `PossiblyNonNegInst` in
    /// `Operator.h`.
    nneg: PublicationCell<bool>,
    /// `nuw` flag: applies to `trunc`. Mirrors `PossiblyNoUnsignedWrapInst`.
    pub(crate) nuw: bool,
    /// `nsw` flag: applies to `trunc`. Mirrors `PossiblyNoSignedWrapInst`.
    pub(crate) nsw: bool,
    /// Fast-math flags for `fptrunc` and `fpext`, fixed before publication.
    pub(crate) fmf: FastMathFlags,
}

impl CastOpData {
    pub(crate) fn nneg(&self) -> bool {
        self.nneg.get()
    }

    pub(crate) fn new(kind: CastOpcode, src: ValueSlot) -> Self {
        Self {
            kind,
            src: PublicationCell::new(src),
            nneg: PublicationCell::new(false),
            nuw: false,
            nsw: false,
            fmf: FastMathFlags::empty(),
        }
    }
}

impl InstructionData {
    /// The published cast flag that SimplifyDemandedBits may infer or
    /// drop. Invalidate retained matches even on a reused analysis key.
    pub(crate) fn set_zext_non_negative(&self, edit: &PendingSemanticEdit<'_>, value: bool) {
        if let InstructionKindData::Cast(cast) = &self.kind
            && cast.kind == CastOpcode::Zext
            && cast.nneg() != value
        {
            self.invalidate_match();
            cast.nneg.set(edit, value);
        }
    }
}

impl Clone for CastOpData {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind,
            src: PublicationCell::new(self.src.get()),
            nneg: PublicationCell::new(self.nneg.get()),
            nuw: self.nuw,
            nsw: self.nsw,
            fmf: self.fmf,
        }
    }
}
impl PartialEq for CastOpData {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.src.get() == other.src.get()
            && self.nneg.get() == other.nneg.get()
            && self.nuw == other.nuw
            && self.nsw == other.nsw
            && self.fmf == other.fmf
    }
}
impl Eq for CastOpData {}
impl core::hash::Hash for CastOpData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.kind.hash(h);
        self.src.get().hash(h);
        self.nneg.get().hash(h);
        self.nuw.hash(h);
        self.nsw.hash(h);
        self.fmf.bits().hash(h);
    }
}

// --------------------------------------------------------------------------
// Unary ops: fneg / freeze / va_arg
// --------------------------------------------------------------------------

/// Storage payload for `fneg`. Mirrors `UnaryOperator` restricted to the
/// `Instruction::FNeg` opcode in `InstrTypes.h`. Carries fast-math flags
/// because every `FPMathOperator` instruction subclass may set them
/// (`Operator.h`, `FPMathOperator`).
#[derive(Debug)]
pub(crate) struct FnegInstData {
    pub(crate) src: PublicationCell<ValueSlot>,
    pub(crate) fmf: FastMathFlags,
}

impl FnegInstData {
    pub(crate) fn new(src: ValueSlot, fmf: FastMathFlags) -> Self {
        Self {
            src: PublicationCell::new(src),
            fmf,
        }
    }
}
impl Clone for FnegInstData {
    fn clone(&self) -> Self {
        Self {
            src: PublicationCell::new(self.src.get()),
            fmf: self.fmf,
        }
    }
}
impl PartialEq for FnegInstData {
    fn eq(&self, other: &Self) -> bool {
        self.src.get() == other.src.get() && self.fmf == other.fmf
    }
}
impl Eq for FnegInstData {}
impl core::hash::Hash for FnegInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.src.get().hash(h);
        self.fmf.bits().hash(h);
    }
}

/// Storage payload for `freeze`. Mirrors `FreezeInst`
/// (`Instructions.h`). The result type matches the operand type and
/// is carried in the host [`crate::value::ValueData::ty`].
#[derive(Debug)]
pub(crate) struct FreezeInstData {
    pub(crate) src: PublicationCell<ValueSlot>,
}

impl FreezeInstData {
    pub(crate) fn new(src: ValueSlot) -> Self {
        Self {
            src: PublicationCell::new(src),
        }
    }
}
impl Clone for FreezeInstData {
    fn clone(&self) -> Self {
        Self {
            src: PublicationCell::new(self.src.get()),
        }
    }
}
impl PartialEq for FreezeInstData {
    fn eq(&self, other: &Self) -> bool {
        self.src.get() == other.src.get()
    }
}
impl Eq for FreezeInstData {}
impl core::hash::Hash for FreezeInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.src.get().hash(h);
    }
}

/// Storage payload for `va_arg`. Mirrors `VaArgInst`
/// (`Instructions.h`). The destination type is carried in the host
/// `ValueData::ty`; the payload stores only the `va_list` pointer.
#[derive(Debug)]
pub(crate) struct VaArgInstData {
    pub(crate) src: PublicationCell<ValueSlot>,
}

impl VaArgInstData {
    pub(crate) fn new(src: ValueSlot) -> Self {
        Self {
            src: PublicationCell::new(src),
        }
    }
}
impl Clone for VaArgInstData {
    fn clone(&self) -> Self {
        Self {
            src: PublicationCell::new(self.src.get()),
        }
    }
}
impl PartialEq for VaArgInstData {
    fn eq(&self, other: &Self) -> bool {
        self.src.get() == other.src.get()
    }
}
impl Eq for VaArgInstData {}
impl core::hash::Hash for VaArgInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.src.get().hash(h);
    }
}

// --------------------------------------------------------------------------
// Comparison instructions (icmp)
// --------------------------------------------------------------------------

/// Storage payload for `icmp`. Mirrors the operand layout of
/// `CmpInst` (`InstrTypes.h`) restricted to integer compares. Float
/// comparisons (`fcmp`) live in their own `FcmpInstData`. Keeping the
/// two payloads separate means this one carries an [`IntPredicate`]
/// directly — no predicate-enum envelope, so no `match` arms going
/// stale.
///
/// The host [`crate::value::ValueData::ty`] is `i1` (or `<N x i1>`
/// once vector compares ship).
#[derive(Debug)]
pub(crate) struct CmpInstData {
    pub(crate) predicate: IntPredicate,
    pub(crate) lhs: PublicationCell<ValueSlot>,
    pub(crate) rhs: PublicationCell<ValueSlot>,
    /// `samesign` flag. LLVM 20+: asserts both operands have the same sign.
    /// Mirrors `IcmpInst::hasSameSign` / `setSameSign`.
    pub(crate) samesign: bool,
}

impl CmpInstData {
    pub(crate) fn new(predicate: IntPredicate, lhs: ValueSlot, rhs: ValueSlot) -> Self {
        Self {
            predicate,
            lhs: PublicationCell::new(lhs),
            rhs: PublicationCell::new(rhs),
            samesign: false,
        }
    }
}
impl Clone for CmpInstData {
    fn clone(&self) -> Self {
        Self {
            predicate: self.predicate,
            lhs: PublicationCell::new(self.lhs.get()),
            rhs: PublicationCell::new(self.rhs.get()),
            samesign: self.samesign,
        }
    }
}
impl PartialEq for CmpInstData {
    fn eq(&self, other: &Self) -> bool {
        self.predicate == other.predicate
            && self.lhs.get() == other.lhs.get()
            && self.rhs.get() == other.rhs.get()
            && self.samesign == other.samesign
    }
}
impl Eq for CmpInstData {}
impl core::hash::Hash for CmpInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.predicate.hash(h);
        self.lhs.get().hash(h);
        self.rhs.get().hash(h);
        self.samesign.hash(h);
    }
}

/// Storage payload for `fcmp`. Mirrors the float-side of `CmpInst`
/// (`InstrTypes.h`). Distinct struct from [`CmpInstData`] so the
/// predicate field's type pins `FloatPredicate` at the storage
/// layer.
#[derive(Debug)]
pub(crate) struct FcmpInstData {
    pub(crate) predicate: FloatPredicate,
    pub(crate) lhs: PublicationCell<ValueSlot>,
    pub(crate) rhs: PublicationCell<ValueSlot>,
    /// Per-instruction fast-math flags. `fcmp` is an `FPMathOperator`
    /// upstream, so the same FMF slot applies. Empty by default.
    pub(crate) fmf: FastMathFlags,
}

impl FcmpInstData {
    pub(crate) fn new(predicate: FloatPredicate, lhs: ValueSlot, rhs: ValueSlot) -> Self {
        Self {
            predicate,
            lhs: PublicationCell::new(lhs),
            rhs: PublicationCell::new(rhs),
            fmf: FastMathFlags::empty(),
        }
    }
}
impl Clone for FcmpInstData {
    fn clone(&self) -> Self {
        Self {
            predicate: self.predicate,
            lhs: PublicationCell::new(self.lhs.get()),
            rhs: PublicationCell::new(self.rhs.get()),
            fmf: self.fmf,
        }
    }
}
impl PartialEq for FcmpInstData {
    fn eq(&self, other: &Self) -> bool {
        self.predicate == other.predicate
            && self.lhs.get() == other.lhs.get()
            && self.rhs.get() == other.rhs.get()
            && self.fmf == other.fmf
    }
}
impl Eq for FcmpInstData {}
impl core::hash::Hash for FcmpInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.predicate.hash(h);
        self.lhs.get().hash(h);
        self.rhs.get().hash(h);
        self.fmf.bits().hash(h);
    }
}

// --------------------------------------------------------------------------
// Branch / Unreachable terminators
// --------------------------------------------------------------------------

/// Storage payload for `br`. Mirrors `BranchInst` (`Instructions.h`)
/// with the C++ swizzled operand order normalised to logical
/// (cond, then, else) for the conditional case.
#[derive(Debug, Clone)]
pub(crate) struct BranchInstData {
    /// CFG edits retarget successors or collapse a conditional branch.
    /// RAUW can change just the condition. Both edits require the module's
    /// pending publication, including through a shared arena reference.
    pub(crate) kind: PublicationStorage<BranchKind>,
}

impl PartialEq for BranchInstData {
    fn eq(&self, other: &Self) -> bool {
        match (&*self.kind.borrow(), &*other.kind.borrow()) {
            (BranchKind::Unconditional(a), BranchKind::Unconditional(b)) => a == b,
            (
                BranchKind::Conditional {
                    cond: c1,
                    then_bb: t1,
                    else_bb: e1,
                },
                BranchKind::Conditional {
                    cond: c2,
                    then_bb: t2,
                    else_bb: e2,
                },
            ) => c1.get() == c2.get() && t1 == t2 && e1 == e2,
            _ => false,
        }
    }
}
impl Eq for BranchInstData {}
impl core::hash::Hash for BranchInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        match &*self.kind.borrow() {
            BranchKind::Unconditional(t) => {
                0u8.hash(h);
                t.hash(h);
            }
            BranchKind::Conditional {
                cond,
                then_bb,
                else_bb,
            } => {
                1u8.hash(h);
                cond.get().hash(h);
                then_bb.hash(h);
                else_bb.hash(h);
            }
        }
    }
}

#[derive(Debug)]
pub(crate) enum BranchKind {
    /// `br label %target`. Carries the target block's value-id.
    Unconditional(ValueSlot),
    /// `br i1 %cond, label %then, label %else`. The block ids are
    /// stored alongside `cond`, the data occurrence of this variant.
    Conditional {
        cond: PublicationCell<ValueSlot>,
        then_bb: ValueSlot,
        else_bb: ValueSlot,
    },
}

impl Clone for BranchKind {
    fn clone(&self) -> Self {
        match self {
            BranchKind::Unconditional(t) => BranchKind::Unconditional(*t),
            BranchKind::Conditional {
                cond,
                then_bb,
                else_bb,
            } => BranchKind::Conditional {
                cond: PublicationCell::new(cond.get()),
                then_bb: *then_bb,
                else_bb: *else_bb,
            },
        }
    }
}

/// Storage payload for `unreachable`. Mirrors `UnreachableInst`
/// (`Instructions.h`) -- no operands.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub(crate) struct UnreachableInstData;

// --------------------------------------------------------------------------
// PHI
// --------------------------------------------------------------------------

/// Value::NumUserOperandsBits and User::setNumHungOffUseOperands
/// (Value.h and User.h). A list must fit together with its fixed operands.
/// This bound also keeps SSA operands addressable by llvmkit's u32 Use.
#[derive(Clone, Copy)]
pub(super) enum HungOffOperands {
    Phi,
    LandingPad,
    Switch,
    IndirectBr,
    CatchSwitch { unwind: bool },
}

impl HungOffOperands {
    pub(super) fn require_room(self, used: usize, additional: usize) -> crate::IrResult<()> {
        // Instructions.cpp: SwitchInst::init counts condition and default.
        // SwitchInst::addCase adds one destination. Its case constant lives
        // in the parallel extra-values array. A PHI's labels are parallel too.
        let (opcode, fixed) = match self {
            Self::Phi => (Opcode::Phi, 0),
            Self::LandingPad => (Opcode::LandingPad, 0),
            Self::Switch => (Opcode::Switch, 2),
            Self::IndirectBr => (Opcode::IndirectBr, 1),
            Self::CatchSwitch { unwind } => (Opcode::CatchSwitch, 1 + usize::from(unwind)),
        };
        if used
            .checked_add(additional)
            .is_none_or(|count| count > MAX_USER_OPERANDS - fixed)
        {
            return Err(crate::IrError::TooManyInstructionOperands { opcode });
        }
        Ok(())
    }
}

/// Storage payload for `phi`. Mirrors `PHINode` (`Instructions.h`).
///
/// LLVM's `PHINode::addIncoming` lets callers extend the list after
/// construction, for example to add a loop-edge value defined later in
/// the same block. Each update publishes the list and its uses together.
#[derive(Debug)]
pub(crate) struct PhiData {
    /// First slot in each pair is the SSA value (operand); second is
    /// the predecessor block. RAUW rewrites the value slot only; block
    /// edges are CFG-level data, not SSA operands.
    pub(crate) incoming: PublicationStorage<Vec<(PublicationCell<ValueSlot>, ValueSlot)>>,
    /// Fast-math flags. A `phi` of floating-point type is an
    /// `FPMathOperator`; `LLParser::parseInstruction` eats flags before
    /// `parsePHI` and rejects them on a non-FP result.
    pub(crate) fmf: PublicationCell<FastMathFlags>,
}

impl PhiData {
    pub(crate) fn new() -> Self {
        Self {
            incoming: PublicationStorage::new(Vec::new()),
            fmf: PublicationCell::new(FastMathFlags::empty()),
        }
    }
}

// Compare flags and incoming pairs in operand order.
impl PartialEq for PhiData {
    fn eq(&self, other: &Self) -> bool {
        let a = self.incoming.borrow();
        let b = other.incoming.borrow();
        self.fmf.get() == other.fmf.get()
            && a.len() == b.len()
            && a.iter()
                .zip(b.iter())
                .all(|((va, ba), (vb, bbid))| va.get() == vb.get() && ba == bbid)
    }
}
impl Eq for PhiData {}
impl core::hash::Hash for PhiData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.fmf.get().bits().hash(h);
        for (v, b) in self.incoming.borrow().iter() {
            v.get().hash(h);
            b.hash(h);
        }
    }
}
impl Clone for PhiData {
    fn clone(&self) -> Self {
        Self {
            incoming: PublicationStorage::new(
                self.incoming
                    .borrow()
                    .iter()
                    .map(|(v, b)| (PublicationCell::new(v.get()), *b))
                    .collect(),
            ),
            fmf: PublicationCell::new(self.fmf.get()),
        }
    }
}

// --------------------------------------------------------------------------
// Per-opcode flag types
// --------------------------------------------------------------------------
//
// Each integer binary opcode that accepts flags has its own flag type
// exposing only the flags LLVM permits for that opcode. Mirrors the
// per-class flag bits on `OverflowingBinaryOperator` (`add`/`sub`/`mul`/
// `shl`) and `PossiblyExactOperator` (`udiv`/`sdiv`/`lshr`/`ashr`) in
// `Operator.h`. Replaces a single shared `BinopFlags` + runtime
// `validate` call with type-state: `AddFlags` has no `.exact()` method,
// so passing `exact` to an `add` is a *compile* error rather than a
// runtime `IrError::InvalidOperation`.
//
// Opcodes without flags (`urem`/`srem`/`and`/`xor`) have no matching
// flag type. `or` has its own `OrFlags` for `disjoint`.

macro_rules! decl_overflowing_flags {
    ($(#[$attr:meta])* $name:ident) => {
        $(#[$attr])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
        pub struct $name {
            pub(crate) nuw: bool,
            pub(crate) nsw: bool,
        }

        impl $name {
            #[inline]
            pub const fn new() -> Self {
                Self { nuw: false, nsw: false }
            }

            /// Set the `nuw` (no-unsigned-wrap) flag.
            #[inline]
            #[must_use]
            pub const fn nuw(mut self) -> Self { self.nuw = true; self }

            /// Set the `nsw` (no-signed-wrap) flag.
            #[inline]
            #[must_use]
            pub const fn nsw(mut self) -> Self { self.nsw = true; self }
        }
    };
}

macro_rules! decl_exact_flags {
    ($(#[$attr:meta])* $name:ident) => {
        $(#[$attr])*
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
        pub struct $name {
            pub(crate) exact: bool,
        }

        impl $name {
            #[inline]
            pub const fn new() -> Self { Self { exact: false } }

            // Crate-internal per the no-bool-params convention.
            #[inline]
            pub(crate) const fn from_parts(exact: bool) -> Self {
                Self { exact }
            }

            /// Set the `exact` flag.
            #[inline]
            #[must_use]
            pub const fn exact(mut self) -> Self { self.exact = true; self }
        }
    };
}

decl_overflowing_flags!(
    /// Flags for `add`. Mirrors `OverflowingBinaryOperator` in
    /// `Operator.h`.
    AddFlags
);
decl_overflowing_flags!(
    /// Flags for `sub`.
    SubFlags
);
decl_overflowing_flags!(
    /// Flags for `mul`.
    MulFlags
);
decl_overflowing_flags!(
    /// Flags for `shl`.
    ShlFlags
);

// Crate-internal lifts for analyses holding runtime flag bits
// (value_tracking). Only the structs a caller actually lifts get one —
// a macro-emitted blanket impl would leave MulFlags's copy dead.
impl AddFlags {
    #[inline]
    pub(crate) const fn from_parts(nuw: bool, nsw: bool) -> Self {
        Self { nuw, nsw }
    }
}
impl SubFlags {
    #[inline]
    pub(crate) const fn from_parts(nuw: bool, nsw: bool) -> Self {
        Self { nuw, nsw }
    }
}
impl ShlFlags {
    #[inline]
    pub(crate) const fn from_parts(nuw: bool, nsw: bool) -> Self {
        Self { nuw, nsw }
    }
}

decl_exact_flags!(
    /// Flags for `udiv`. Mirrors `PossiblyExactOperator`.
    UdivFlags
);
decl_exact_flags!(
    /// Flags for `sdiv`.
    SdivFlags
);
decl_exact_flags!(
    /// Flags for `lshr`.
    LshrFlags
);
decl_exact_flags!(
    /// Flags for `ashr`.
    AshrFlags
);

/// Crate-internal: write a flag-set onto the underlying
/// [`BinaryOpData`] storage payload. Each per-opcode flag struct
/// implements this; the IR builder uses it to lift the flags into
/// the storage record without per-opcode duplication.
pub(crate) trait WriteBinopFlags {
    fn apply(self, payload: &mut BinaryOpData);
}

macro_rules! impl_overflowing_flags_writer {
    ($name:ident) => {
        impl WriteBinopFlags for $name {
            #[inline]
            fn apply(self, payload: &mut BinaryOpData) {
                payload.no_unsigned_wrap = self.nuw;
                payload.no_signed_wrap = self.nsw;
            }
        }
    };
}
macro_rules! impl_exact_flags_writer {
    ($name:ident) => {
        impl WriteBinopFlags for $name {
            #[inline]
            fn apply(self, payload: &mut BinaryOpData) {
                payload.is_exact = self.exact;
            }
        }
    };
}
impl_overflowing_flags_writer!(AddFlags);
impl_overflowing_flags_writer!(SubFlags);
impl_overflowing_flags_writer!(MulFlags);
impl_overflowing_flags_writer!(ShlFlags);
impl_exact_flags_writer!(UdivFlags);
impl_exact_flags_writer!(SdivFlags);
impl_exact_flags_writer!(LshrFlags);
impl_exact_flags_writer!(AshrFlags);

/// nuw/nsw pair for overflowing binary operators. Mirrors the flag
/// pair on `OverflowingBinaryOperator` (`IR/Operator.h`). Public
/// construction is chainable (`OverflowFlags::new().nuw().nsw()`),
/// matching the sibling `decl_overflowing_flags!`-generated flag
/// structs' (`AddFlags`, `SubFlags`, ...) `new()` convention; the
/// bool-pair constructor is crate-internal per the no-bool-params
/// convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct OverflowFlags {
    pub(crate) nuw: bool,
    pub(crate) nsw: bool,
}

impl OverflowFlags {
    /// No wrap flags set.
    #[inline]
    pub const fn new() -> Self {
        Self {
            nuw: false,
            nsw: false,
        }
    }

    /// Set `nuw` (no unsigned wrap).
    #[inline]
    pub const fn nuw(self) -> Self {
        Self { nuw: true, ..self }
    }

    /// Set `nsw` (no signed wrap).
    #[inline]
    pub const fn nsw(self) -> Self {
        Self { nsw: true, ..self }
    }

    #[inline]
    pub const fn has_nuw(self) -> bool {
        self.nuw
    }

    #[inline]
    pub const fn has_nsw(self) -> bool {
        self.nsw
    }

    /// Crate-internal bool-pair constructor. Builder call sites that carry
    /// runtime nuw/nsw bools (rather than the chainable public builder)
    /// funnel through here instead of duplicating the two `.nuw()`/`.nsw()`
    /// calls behind an `if`.
    #[inline]
    pub(crate) const fn from_parts(nuw: bool, nsw: bool) -> Self {
        Self { nuw, nsw }
    }
}

/// The `exact` bit for `udiv` / `sdiv` / `lshr` / `ashr`. Mirrors
/// `PossiblyExactOperator` (`IR/Operator.h`), and stands in the same
/// relation to upstream's `bool IsExact` that [`OverflowFlags`] stands in
/// to its `bool HasNUW, bool HasNSW` pair: the four
/// `IRBuilder::CreateUDiv`-family entry points thread one exactness bit
/// down to `IRBuilderFolder::FoldExactBinOp`, and this is what carries it
/// across the equivalent seam here. Public construction is chainable
/// (`ExactFlags::new().exact()`); the bool constructor is crate-internal
/// per the no-bool-params convention.
///
/// Distinct from the per-opcode [`UdivFlags`] / [`SdivFlags`] /
/// [`LshrFlags`] / [`AshrFlags`] structs for the same reason
/// [`IntBinOpFlags`] is distinct from [`AddFlags`]: a dispatcher holding a
/// runtime [`BinaryOpcode`] cannot name which of the four to construct.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ExactFlags {
    pub(crate) exact: bool,
}

impl ExactFlags {
    /// No `exact` flag set.
    #[inline]
    pub const fn new() -> Self {
        Self { exact: false }
    }

    /// Set the `exact` flag.
    #[inline]
    #[must_use]
    pub const fn exact(mut self) -> Self {
        self.exact = true;
        self
    }

    #[inline]
    pub const fn is_exact(self) -> bool {
        self.exact
    }

    /// Crate-internal bool constructor, mirroring
    /// [`OverflowFlags::from_parts`]: builder call sites carrying a runtime
    /// exactness bool funnel through here rather than duplicating a
    /// `.exact()` call behind an `if`.
    #[inline]
    pub(crate) const fn from_parts(exact: bool) -> Self {
        Self { exact }
    }
}

/// Flags for `or`. The `disjoint` flag asserts the two operands have no set
/// bits in common. Mirrors `PossiblyDisjointOperator` in `Operator.h`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct OrFlags {
    pub(crate) disjoint: bool,
}
impl OrFlags {
    #[inline]
    pub const fn new() -> Self {
        Self { disjoint: false }
    }
    /// Set the `disjoint` flag.
    #[inline]
    #[must_use]
    pub const fn disjoint(mut self) -> Self {
        self.disjoint = true;
        self
    }
}
impl WriteBinopFlags for OrFlags {
    #[inline]
    fn apply(self, payload: &mut BinaryOpData) {
        payload.disjoint = self.disjoint;
    }
}

/// Every integer-binop flag in one value, for callers holding a *runtime*
/// [`BinaryOpcode`] rather than a statically-known one.
///
/// The per-opcode structs above ([`AddFlags`], [`ShlFlags`], [`UdivFlags`],
/// [`OrFlags`], …) are the right shape when the opcode is known at the call
/// site: each admits exactly the flags its opcode accepts, so `exact` on an
/// `add` is unspellable. A dispatcher cannot use them — it does not know which
/// one to name until it inspects the opcode — so it takes this instead and the
/// *opcode* decides which flags survive.
///
/// Flags that do not apply to the opcode are dropped rather than rejected,
/// mirroring how LLVM's `BinaryOperator` simply has no slot for them. The
/// parser, this type's reason for existing, has already rejected the
/// ill-formed spellings at the keyword level.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct IntBinOpFlags {
    pub(crate) no_unsigned_wrap: bool,
    pub(crate) no_signed_wrap: bool,
    pub(crate) is_exact: bool,
    pub(crate) disjoint: bool,
}

impl IntBinOpFlags {
    /// No flags set.
    #[inline]
    pub const fn new() -> Self {
        Self {
            no_unsigned_wrap: false,
            no_signed_wrap: false,
            is_exact: false,
            disjoint: false,
        }
    }

    /// Set `nuw`. Applies to `add` / `sub` / `mul` / `shl`.
    #[inline]
    #[must_use]
    pub const fn nuw(mut self) -> Self {
        self.no_unsigned_wrap = true;
        self
    }

    /// Set `nsw`. Applies to `add` / `sub` / `mul` / `shl`.
    #[inline]
    #[must_use]
    pub const fn nsw(mut self) -> Self {
        self.no_signed_wrap = true;
        self
    }

    /// Set `exact`. Applies to `udiv` / `sdiv` / `lshr` / `ashr`.
    #[inline]
    #[must_use]
    pub const fn exact(mut self) -> Self {
        self.is_exact = true;
        self
    }

    /// Set `disjoint`. Applies to `or`.
    #[inline]
    #[must_use]
    pub const fn disjoint(mut self) -> Self {
        self.disjoint = true;
        self
    }
}

impl WriteBinopFlags for IntBinOpFlags {
    /// Writes only the flags `opcode` accepts — see the type docs. The opcode
    /// filtering happens in the builder, which knows it; this writes what it
    /// is handed.
    #[inline]
    fn apply(self, payload: &mut BinaryOpData) {
        payload.no_unsigned_wrap = self.no_unsigned_wrap;
        payload.no_signed_wrap = self.no_signed_wrap;
        payload.is_exact = self.is_exact;
        payload.disjoint = self.disjoint;
    }
}

impl BinaryOpcode {
    /// Restrict `flags` to the ones this opcode actually carries, so a
    /// dispatcher cannot attach `exact` to an `add`.
    ///
    /// Mirrors which LLVM operator subclass each opcode belongs to:
    /// `OverflowingBinaryOperator` (`nuw`/`nsw`), `PossiblyExactOperator`
    /// (`exact`), `PossiblyDisjointInst` (`disjoint`).
    #[inline]
    pub(crate) const fn accepted_flags(self, flags: IntBinOpFlags) -> IntBinOpFlags {
        match self {
            Self::Add | Self::Sub | Self::Mul | Self::Shl => IntBinOpFlags {
                no_unsigned_wrap: flags.no_unsigned_wrap,
                no_signed_wrap: flags.no_signed_wrap,
                is_exact: false,
                disjoint: false,
            },
            Self::Udiv | Self::Sdiv | Self::Lshr | Self::Ashr => IntBinOpFlags {
                no_unsigned_wrap: false,
                no_signed_wrap: false,
                is_exact: flags.is_exact,
                disjoint: false,
            },
            Self::Or => IntBinOpFlags {
                no_unsigned_wrap: false,
                no_signed_wrap: false,
                is_exact: false,
                disjoint: flags.disjoint,
            },
            _ => IntBinOpFlags::new(),
        }
    }
}

// --------------------------------------------------------------------------
// Cast-instruction flag types
// --------------------------------------------------------------------------

/// A cast opcode together with the flags that opcode accepts: the input of
/// [`IrBuilder::cast_erased`](crate::IrBuilder::cast_erased).
///
/// Upstream builds a cast with `CastInst::Create(Opc, V, DestTy)` and sets its
/// flags afterwards, each setter valid on some opcodes only:
/// `LLParser::parseInstruction` calls `setHasNoUnsignedWrap` /
/// `setHasNoSignedWrap` on a `trunc`, `setNonNeg` on a `zext` or `uitofp`,
/// and `setFastMathFlags` on an `fptrunc` or `fpext` (the two casts that are
/// `FPMathOperator`s). llvmkit passes the flags at construction, so each
/// variant carries the flags its opcode accepts and no other: a `nneg`
/// `trunc` cannot be spelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CastOperation {
    /// `trunc`, with its `nuw` / `nsw` flags.
    Trunc(TruncFlags),
    /// `zext`, with its `nneg` flag.
    Zext(ZextFlags),
    /// `sext`.
    Sext,
    /// `fptrunc`, with its fast-math flags.
    FpTrunc(FastMathFlags),
    /// `fpext`, with its fast-math flags.
    FpExt(FastMathFlags),
    /// `fptoui`.
    FpToUi,
    /// `fptosi`.
    FpToSi,
    /// `uitofp`, with its `nneg` flag.
    UiToFp(UiToFpFlags),
    /// `sitofp`.
    SiToFp,
    /// `ptrtoaddr`.
    PtrToAddr,
    /// `ptrtoint`.
    PtrToInt,
    /// `inttoptr`.
    IntToPtr,
    /// `bitcast`.
    BitCast,
    /// `addrspacecast`.
    AddrSpaceCast,
}

impl CastOperation {
    /// The opcode, without its flags.
    pub const fn opcode(self) -> CastOpcode {
        match self {
            Self::Trunc(_) => CastOpcode::Trunc,
            Self::Zext(_) => CastOpcode::Zext,
            Self::Sext => CastOpcode::Sext,
            Self::FpTrunc(_) => CastOpcode::FpTrunc,
            Self::FpExt(_) => CastOpcode::FpExt,
            Self::FpToUi => CastOpcode::FpToUi,
            Self::FpToSi => CastOpcode::FpToSi,
            Self::UiToFp(_) => CastOpcode::UiToFp,
            Self::SiToFp => CastOpcode::SiToFp,
            Self::PtrToAddr => CastOpcode::PtrToAddr,
            Self::PtrToInt => CastOpcode::PtrToInt,
            Self::IntToPtr => CastOpcode::IntToPtr,
            Self::BitCast => CastOpcode::BitCast,
            Self::AddrSpaceCast => CastOpcode::AddrSpaceCast,
        }
    }

    /// Initialize private flags on a fresh cast before publishing it.
    pub(crate) fn payload(self, source: ValueSlot) -> CastOpData {
        let mut payload = CastOpData::new(self.opcode(), source);
        match self {
            Self::Trunc(flags) => {
                payload.nuw = flags.nuw;
                payload.nsw = flags.nsw;
            }
            Self::Zext(ZextFlags { nneg }) | Self::UiToFp(UiToFpFlags { nneg }) => {
                *payload.nneg.get_mut() = nneg;
            }
            Self::FpTrunc(fmf) | Self::FpExt(fmf) => payload.fmf = fmf,
            Self::Sext
            | Self::FpToUi
            | Self::FpToSi
            | Self::SiToFp
            | Self::PtrToAddr
            | Self::PtrToInt
            | Self::IntToPtr
            | Self::BitCast
            | Self::AddrSpaceCast => {}
        }
        payload
    }
}

/// Flags for `zext`. The `nneg` flag asserts the source value is non-negative.
/// Mirrors `PossiblyNonNegInst` in `Operator.h`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ZextFlags {
    pub(crate) nneg: bool,
}
impl ZextFlags {
    #[inline]
    pub const fn new() -> Self {
        Self { nneg: false }
    }
    /// Set the `nneg` (non-negative) flag.
    #[inline]
    #[must_use]
    pub const fn nneg(mut self) -> Self {
        self.nneg = true;
        self
    }
}

/// Flags for `trunc`. `nuw` / `nsw` assert no unsigned / signed wrap.
/// Mirrors `PossiblyNoUnsignedWrapInst` / `PossiblyNoSignedWrapInst`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TruncFlags {
    pub(crate) nuw: bool,
    pub(crate) nsw: bool,
}
impl TruncFlags {
    #[inline]
    pub const fn new() -> Self {
        Self {
            nuw: false,
            nsw: false,
        }
    }
    /// Set the `nuw` (no-unsigned-wrap) flag.
    #[inline]
    #[must_use]
    pub const fn nuw(mut self) -> Self {
        self.nuw = true;
        self
    }
    /// Set the `nsw` (no-signed-wrap) flag.
    #[inline]
    #[must_use]
    pub const fn nsw(mut self) -> Self {
        self.nsw = true;
        self
    }
}

/// Flags for `uitofp`. The `nneg` flag asserts the source is non-negative.
/// Mirrors `PossiblyNonNegInst` in `Operator.h`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct UiToFpFlags {
    pub(crate) nneg: bool,
}
impl UiToFpFlags {
    #[inline]
    pub const fn new() -> Self {
        Self { nneg: false }
    }
    /// Set the `nneg` (non-negative) flag.
    #[inline]
    #[must_use]
    pub const fn nneg(mut self) -> Self {
        self.nneg = true;
        self
    }
}

// --------------------------------------------------------------------------
// icmp flag type
// --------------------------------------------------------------------------

/// Flags for `icmp`. The `samesign` flag asserts both operands carry the same
/// sign. Mirrors `IcmpInst::hasSameSign` / `setSameSign` (LLVM 20+).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct IcmpFlags {
    pub(crate) samesign: bool,
}
impl IcmpFlags {
    #[inline]
    pub const fn new() -> Self {
        Self { samesign: false }
    }
    /// Set the `samesign` flag.
    #[inline]
    #[must_use]
    pub const fn samesign(mut self) -> Self {
        self.samesign = true;
        self
    }
}

// --------------------------------------------------------------------------
// Memory ops: alloca / load / store
// --------------------------------------------------------------------------

/// The `inalloca` / `swifterror` markers on an `alloca` (mirrors
/// `AllocaInst::isUsedWithInAlloca` / `isSwiftError`). A typed carrier rather
/// than trailing bool parameters.
///
/// Crate-internal: the public spellings are
/// [`AllocaBuilder::inalloca`](crate::AllocaBuilder::inalloca) /
/// [`AllocaBuilder::swifterror`](crate::AllocaBuilder::swifterror) going in and
/// [`AllocaInst::is_inalloca`](crate::AllocaInst::is_inalloca) /
/// [`AllocaInst::is_swifterror`](crate::AllocaInst::is_swifterror) coming back
/// out — one spelling per direction, as with every other `alloca` knob.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct AllocaFlags {
    inalloca: bool,
    swifterror: bool,
}

impl AllocaFlags {
    /// No markers.
    pub(crate) fn none() -> Self {
        Self::default()
    }
    /// Set `inalloca`.
    #[must_use]
    pub(crate) fn with_inalloca(mut self) -> Self {
        self.inalloca = true;
        self
    }
    /// Set `swifterror`.
    #[must_use]
    pub(crate) fn with_swifterror(mut self) -> Self {
        self.swifterror = true;
        self
    }
    pub(crate) fn is_inalloca(self) -> bool {
        self.inalloca
    }
    pub(crate) fn is_swifterror(self) -> bool {
        self.swifterror
    }
}

/// Storage payload for `alloca`. Mirrors `AllocaInst`
/// (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct AllocaInstData {
    pub(crate) allocated_ty: crate::r#type::TypeSlot,
    pub(crate) num_elements: PublicationCell<Option<ValueSlot>>,
    pub(crate) align: MaybeAlign,
    pub(crate) addr_space: crate::AddressSpace,
    pub(crate) flags: AllocaFlags,
}

impl AllocaInstData {
    pub(crate) fn new_with_flags(
        allocated_ty: crate::r#type::TypeSlot,
        num_elements: Option<ValueSlot>,
        align: MaybeAlign,
        addr_space: crate::AddressSpace,
        flags: AllocaFlags,
    ) -> Self {
        Self {
            allocated_ty,
            num_elements: PublicationCell::new(num_elements),
            align,
            addr_space,
            flags,
        }
    }
}
impl Clone for AllocaInstData {
    fn clone(&self) -> Self {
        Self {
            allocated_ty: self.allocated_ty,
            num_elements: PublicationCell::new(self.num_elements.get()),
            align: self.align,
            addr_space: self.addr_space,
            flags: self.flags,
        }
    }
}
impl PartialEq for AllocaInstData {
    fn eq(&self, other: &Self) -> bool {
        self.allocated_ty == other.allocated_ty
            && self.num_elements.get() == other.num_elements.get()
            && self.align == other.align
            && self.addr_space == other.addr_space
            && self.flags == other.flags
    }
}
impl Eq for AllocaInstData {}
impl core::hash::Hash for AllocaInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.allocated_ty.hash(h);
        self.num_elements.get().hash(h);
        self.align.hash(h);
        self.addr_space.hash(h);
        self.flags.hash(h);
    }
}

/// Storage payload for `load`. Mirrors `LoadInst`
/// (`Instructions.h`). Atomic ordering and sync-scope mirror the
/// `OrderingField` / `SSID` slots on the upstream class; the default
/// (`None`, `SyncScope::System`) represents an ordinary non-atomic load.
#[derive(Debug)]
pub(crate) struct LoadInstData {
    pub(crate) pointee_ty: crate::r#type::TypeSlot,
    pub(crate) ptr: PublicationCell<ValueSlot>,
    pub(crate) align: MaybeAlign,
    pub(crate) volatile: bool,
    pub(crate) ordering: Option<AtomicLoadOrdering>,
    pub(crate) sync_scope: SyncScope,
}

impl LoadInstData {
    pub(crate) fn new(
        pointee_ty: crate::r#type::TypeSlot,
        ptr: ValueSlot,
        align: MaybeAlign,
        volatile: bool,
        ordering: Option<AtomicLoadOrdering>,
        sync_scope: SyncScope,
    ) -> Self {
        Self {
            pointee_ty,
            ptr: PublicationCell::new(ptr),
            align,
            volatile,
            ordering,
            sync_scope,
        }
    }

    /// `true` when the load carries an atomic ordering. Mirrors
    /// `LoadInst::isAtomic` in `Instructions.h`.
    pub(crate) fn is_atomic(&self) -> bool {
        self.ordering.is_some()
    }

    /// `true` when the load has no memory-ordering side effects: non-volatile
    /// and either non-atomic or `unordered`. Mirrors `LoadInst::isUnordered`.
    pub(crate) fn is_unordered(&self) -> bool {
        !self.volatile && matches!(self.ordering, None | Some(AtomicLoadOrdering::Unordered))
    }
}
impl Clone for LoadInstData {
    fn clone(&self) -> Self {
        Self {
            pointee_ty: self.pointee_ty,
            ptr: PublicationCell::new(self.ptr.get()),
            align: self.align,
            volatile: self.volatile,
            ordering: self.ordering,
            sync_scope: self.sync_scope.clone(),
        }
    }
}
impl PartialEq for LoadInstData {
    fn eq(&self, other: &Self) -> bool {
        self.pointee_ty == other.pointee_ty
            && self.ptr.get() == other.ptr.get()
            && self.align == other.align
            && self.volatile == other.volatile
            && self.ordering == other.ordering
            && self.sync_scope == other.sync_scope
    }
}
impl Eq for LoadInstData {}
impl core::hash::Hash for LoadInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.pointee_ty.hash(h);
        self.ptr.get().hash(h);
        self.align.hash(h);
        self.volatile.hash(h);
        self.ordering.hash(h);
        self.sync_scope.hash(h);
    }
}

/// Storage payload for `store`. Mirrors `StoreInst`
/// (`Instructions.h`). Atomic ordering and sync-scope mirror the
/// `OrderingField` / `SSID` slots on the upstream class; the default
/// (`None`, `SyncScope::System`) represents an ordinary non-atomic store.
#[derive(Debug)]
pub(crate) struct StoreInstData {
    pub(crate) value: PublicationCell<ValueSlot>,
    pub(crate) ptr: PublicationCell<ValueSlot>,
    pub(crate) align: MaybeAlign,
    pub(crate) volatile: bool,
    pub(crate) ordering: Option<AtomicStoreOrdering>,
    pub(crate) sync_scope: SyncScope,
}

impl StoreInstData {
    pub(crate) fn new(
        value: ValueSlot,
        ptr: ValueSlot,
        align: MaybeAlign,
        volatile: bool,
        ordering: Option<AtomicStoreOrdering>,
        sync_scope: SyncScope,
    ) -> Self {
        Self {
            value: PublicationCell::new(value),
            ptr: PublicationCell::new(ptr),
            align,
            volatile,
            ordering,
            sync_scope,
        }
    }

    /// `true` when the store carries an atomic ordering. Mirrors
    /// `StoreInst::isAtomic` in `Instructions.h`.
    pub(crate) fn is_atomic(&self) -> bool {
        self.ordering.is_some()
    }

    /// Mirrors `StoreInst::isUnordered`.
    pub(crate) fn is_unordered(&self) -> bool {
        !self.volatile && matches!(self.ordering, None | Some(AtomicStoreOrdering::Unordered))
    }
}

impl Clone for StoreInstData {
    fn clone(&self) -> Self {
        Self {
            value: PublicationCell::new(self.value.get()),
            ptr: PublicationCell::new(self.ptr.get()),
            align: self.align,
            volatile: self.volatile,
            ordering: self.ordering,
            sync_scope: self.sync_scope.clone(),
        }
    }
}
impl PartialEq for StoreInstData {
    fn eq(&self, other: &Self) -> bool {
        self.value.get() == other.value.get()
            && self.ptr.get() == other.ptr.get()
            && self.align == other.align
            && self.volatile == other.volatile
            && self.ordering == other.ordering
            && self.sync_scope == other.sync_scope
    }
}
impl Eq for StoreInstData {}
impl core::hash::Hash for StoreInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.value.get().hash(h);
        self.ptr.get().hash(h);
        self.align.hash(h);
        self.volatile.hash(h);
        self.ordering.hash(h);
        self.sync_scope.hash(h);
    }
}

// --------------------------------------------------------------------------
// GEP
// --------------------------------------------------------------------------

/// Storage payload for `getelementptr`. Mirrors `GetElementPtrInst`
/// (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct GepInstData {
    pub(crate) source_ty: crate::r#type::TypeSlot,
    pub(crate) ptr: PublicationCell<ValueSlot>,
    pub(crate) indices: Box<[PublicationCell<ValueSlot>]>,
    pub(crate) flags: GepNoWrapFlags,
    // Derived only from the source and operands after the first index.
    // Unknown after an edit until that new path has been admitted.
    indexed_element: Cell<Option<crate::r#type::TypeSlot>>,
}

impl GepInstData {
    pub(crate) fn new<Indices>(
        source_ty: crate::r#type::TypeSlot,
        indexed_element: crate::r#type::TypeSlot,
        ptr: ValueSlot,
        indices: Indices,
        flags: GepNoWrapFlags,
    ) -> Self
    where
        Indices: IntoIterator<Item = ValueSlot>,
    {
        Self {
            source_ty,
            ptr: PublicationCell::new(ptr),
            indices: indices.into_iter().map(PublicationCell::new).collect(),
            flags,
            indexed_element: Cell::new(Some(indexed_element)),
        }
    }

    /// The indexed element is derived from the current source and indices.
    /// A successful walk can only traverse already defined struct bodies,
    /// which are immutable. Failure is left uncached because an opaque
    /// struct can acquire a body.
    pub(crate) fn indexed_element(&self, module: &ModuleCore) -> Option<crate::r#type::TypeSlot> {
        if let Some(indexed) = self.indexed_element.get() {
            return Some(indexed);
        }
        let indexed = crate::constants::gep_indexed_type(
            module,
            self.source_ty,
            self.indices.iter().map(PublicationCell::get),
        )?;
        self.indexed_element.set(Some(indexed));
        Some(indexed)
    }

    pub(crate) fn invalidate_indexed_element(&self) {
        self.indexed_element.set(None);
    }

    /// Admit the proposed field path before replacing an index.
    pub(crate) fn indexed_element_after_replacement(
        &self,
        module: &ModuleCore,
        index: usize,
        replacement: ValueSlot,
    ) -> IrResult<crate::r#type::TypeSlot> {
        let indices = self.indices.iter().enumerate().map(|(position, current)| {
            if position == index {
                replacement
            } else {
                current.get()
            }
        });
        crate::constants::gep_indexed_type(module, self.source_ty, indices)
            .ok_or(IrError::GepInvalidIndices)
    }

    /// Retain the path proved by admission of the just-written index.
    pub(crate) fn remember_indexed_element(&self, indexed: crate::r#type::TypeSlot) {
        self.indexed_element.set(Some(indexed));
    }
}
impl Clone for GepInstData {
    fn clone(&self) -> Self {
        Self {
            source_ty: self.source_ty,
            ptr: PublicationCell::new(self.ptr.get()),
            indices: self
                .indices
                .iter()
                .map(|c| PublicationCell::new(c.get()))
                .collect(),
            flags: self.flags,
            indexed_element: Cell::new(self.indexed_element.get()),
        }
    }
}
impl PartialEq for GepInstData {
    fn eq(&self, other: &Self) -> bool {
        if self.source_ty != other.source_ty
            || self.flags != other.flags
            || self.ptr.get() != other.ptr.get()
            || self.indices.len() != other.indices.len()
        {
            return false;
        }
        self.indices
            .iter()
            .zip(other.indices.iter())
            .all(|(a, b)| a.get() == b.get())
    }
}
impl Eq for GepInstData {}
impl core::hash::Hash for GepInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.source_ty.hash(h);
        self.ptr.get().hash(h);
        for idx in self.indices.iter() {
            idx.get().hash(h);
        }
        self.flags.hash(h);
    }
}

// --------------------------------------------------------------------------
// Call
// --------------------------------------------------------------------------

/// Tail-call modifier on a call site. Mirrors
/// `CallInst::TailCallKind` (`Instructions.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TailCallKind {
    #[default]
    None,
    Tail,
    MustTail,
    NoTail,
}

impl TailCallKind {
    /// `.ll` keyword for this kind, or `None` for the default
    /// (no marker).
    pub const fn keyword(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Tail => Some("tail"),
            Self::MustTail => Some("musttail"),
            Self::NoTail => Some("notail"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OperandBundleTag {
    Deopt,
    Funclet,
    GcTransition,
    CfGuardTarget,
    Preallocated,
    GcLive,
    ClangArcAttachedCall,
    PtrAuth,
    Kcfi,
    ConvergenceCtrl,
    Align,
    DeactivationSymbol,
    /// An assumption bundle whose facts have been dropped.
    Ignore,
    Custom(String),
}

impl OperandBundleTag {
    /// Interpret a bundle's IR spelling. Unrecognized tags stay available
    /// through the open custom namespace.
    pub fn from_name(name: String) -> Self {
        match name.as_str() {
            "deopt" => Self::Deopt,
            "funclet" => Self::Funclet,
            "gc-transition" => Self::GcTransition,
            "cfguardtarget" => Self::CfGuardTarget,
            "preallocated" => Self::Preallocated,
            "gc-live" => Self::GcLive,
            "clang.arc.attachedcall" => Self::ClangArcAttachedCall,
            "ptrauth" => Self::PtrAuth,
            "kcfi" => Self::Kcfi,
            "convergencectrl" => Self::ConvergenceCtrl,
            "align" => Self::Align,
            "deactivation-symbol" => Self::DeactivationSymbol,
            "ignore" => Self::Ignore,
            _ => Self::Custom(name),
        }
    }
}

/// An operand bundle to attach to a call site, holding its inputs as value
/// handles. Mirrors `OperandBundleDefT<Value *>` (`OperandBundleDef`,
/// `IR/InstrTypes.h`), the form upstream's `IRBuilderBase::CreateCall`,
/// `CreateInvoke` and `CreateCallBr` take beside the arguments.
///
/// Building one is infallible, as upstream's constructor is: there is no
/// receiving module yet. Each input keeps the module it was minted in, and the
/// call-site builder that receives the bundle
/// ([`CallSiteConfig::operand_bundles`](crate::CallSiteConfig::operand_bundles),
/// [`CallBuilder::operand_bundles`](crate::CallBuilder::operand_bundles)) admits
/// every input through the checked door before anything is created, refusing
/// one of another module with [`IrError::ForeignValueId`] — a check upstream
/// cannot express, since a `Value *` carries no module to compare.
#[derive(Branded)]
#[branded(Debug, Clone)]
pub struct OperandBundleDef<'ctx, B: ModuleBrand> {
    tag: OperandBundleTag,
    /// At `ReadOnly`: an input of any capability is accepted, and the
    /// call-site builder that receives the bundle admits each one.
    inputs: Vec<Value<'ctx, B, crate::capability::ReadOnly>>,
}

impl<'ctx, B: ModuleBrand + 'ctx> OperandBundleDef<'ctx, B> {
    /// A bundle tagged `tag` over the values `inputs`. Mirrors
    /// `OperandBundleDefT(std::string Tag, std::vector<InputTy> Inputs)`.
    pub fn new<V, Inputs>(tag: OperandBundleTag, inputs: Inputs) -> Self
    where
        V: IsValue<'ctx, B>,
        Inputs: IntoIterator<Item = V>,
    {
        Self {
            tag: match tag {
                OperandBundleTag::Custom(name) => OperandBundleTag::from_name(name),
                known => known,
            },
            inputs: inputs
                .into_iter()
                .map(|input| input.as_erased().read_only())
                .collect(),
        }
    }

    /// The bundle's tag. Mirrors `OperandBundleDefT::getTag`.
    pub fn tag(&self) -> &OperandBundleTag {
        &self.tag
    }

    /// The bundle's inputs, in order, at `ReadOnly`. Mirrors
    /// `OperandBundleDefT::inputs`.
    pub fn inputs(
        &self,
    ) -> impl ExactSizeIterator<Item = Value<'ctx, B, crate::capability::ReadOnly>> + '_ {
        self.inputs.iter().copied()
    }

    /// Crate-internal: the storage form for the call site `owner` is building,
    /// admitting every input through the checked door. The one route from a
    /// caller's bundle to stored input slots, so the check cannot be skipped
    /// one level up.
    pub(crate) fn into_stored(self, owner: ModuleId) -> IrResult<OperandBundleData> {
        let inputs = self
            .inputs
            .into_iter()
            .map(|input| input.slot_in(owner).map(PublicationCell::new))
            .collect::<IrResult<Box<[_]>>>()?;
        Ok(OperandBundleData {
            tag: self.tag,
            inputs,
        })
    }
}

/// Crate-internal: an operand bundle as a call site stores it — its tag and
/// its inputs' arena slots, in the owning module. Built only by
/// [`OperandBundleDef::into_stored`], so every stored input was admitted
/// through the checked door; read back publicly through [`OperandBundleUse`].
#[derive(Debug)]
pub(crate) struct OperandBundleData {
    tag: OperandBundleTag,
    inputs: Box<[PublicationCell<ValueSlot>]>,
}

impl OperandBundleData {
    pub(crate) fn tag(&self) -> &OperandBundleTag {
        &self.tag
    }

    pub(crate) fn inputs(&self) -> impl ExactSizeIterator<Item = ValueSlot> + '_ {
        self.inputs.iter().map(|input| input.get())
    }

    pub(crate) fn input_cells(&self) -> &[PublicationCell<ValueSlot>] {
        &self.inputs
    }
}

/// A read view of one operand bundle on a call site. Mirrors
/// `OperandBundleUse` (`IR/InstrTypes.h`), as `CallBase::getOperandBundleAt` /
/// `getOperandBundle` hand it out.
///
/// Reached from the call views — [`CallInst::operand_bundles`](crate::CallInst::operand_bundles),
/// [`InvokeInst::operand_bundles`](crate::InvokeInst::operand_bundles) and
/// [`CallBrInst::operand_bundles`](crate::CallBrInst::operand_bundles) and their
/// `operand_bundle` lookups. Borrows the module, like every view.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub struct OperandBundleUse<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    data: &'ctx OperandBundleData,
    module: ModuleRef<'ctx, B, C>,
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> OperandBundleUse<'ctx, B, C> {
    /// The bundle's tag. Mirrors `OperandBundleUse::getTagName` /
    /// `getTagID`, which the tag enum carries together.
    pub fn tag(self) -> &'ctx OperandBundleTag {
        &self.data.tag
    }

    /// The bundle's inputs, in order. Mirrors `OperandBundleUse::Inputs`.
    pub fn inputs(self) -> impl ExactSizeIterator<Item = Value<'ctx, B, C>> + 'ctx {
        let module = self.module;
        // `data` borrows the module's arena for `'ctx`, so its input cells are
        // read lazily, with nothing copied out first.
        self.data.inputs.iter().map(move |input| {
            let slot = input.get();
            Value::from_parts(slot, module, module.value_data(slot).ty)
        })
    }

    /// Every bundle a call site stores, in order.
    pub(crate) fn all(
        bundles: &'ctx [OperandBundleData],
        module: ModuleRef<'ctx, B, C>,
    ) -> impl ExactSizeIterator<Item = Self> + 'ctx {
        bundles.iter().map(move |data| Self { data, module })
    }

    /// The bundle tagged `tag` among the bundles a call site stores. Ports
    /// `CallBase::getOperandBundle`, whose precondition — at most one bundle
    /// of the tag, `assert(countOperandBundlesOfType(ID) < 2 && "Precondition
    /// violated!")` — is refused here with
    /// [`IrError::DuplicateOperandBundle`] instead of asserting: the verifier
    /// rejects a second bundle only for the tags it knows
    /// (`Verifier::visitCallBase`), so a call with two bundles of one custom
    /// tag is valid IR, and choosing one of them for the caller would answer a
    /// question it did not ask.
    pub(crate) fn find(
        bundles: &'ctx [OperandBundleData],
        module: ModuleRef<'ctx, B, C>,
        tag: &OperandBundleTag,
    ) -> IrResult<Option<Self>> {
        let mut matching = Self::all(bundles, module).filter(|bundle| bundle.data.tag == *tag);
        let first = matching.next();
        if matching.next().is_some() {
            return Err(IrError::DuplicateOperandBundle { tag: tag.clone() });
        }
        Ok(first)
    }
}

impl Clone for OperandBundleData {
    fn clone(&self) -> Self {
        Self {
            tag: self.tag.clone(),
            inputs: self
                .inputs
                .iter()
                .map(|v| PublicationCell::new(v.get()))
                .collect(),
        }
    }
}

impl PartialEq for OperandBundleData {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag
            && self.inputs.len() == other.inputs.len()
            && self
                .inputs
                .iter()
                .zip(other.inputs.iter())
                .all(|(a, b)| a.get() == b.get())
    }
}
impl Eq for OperandBundleData {}

impl core::hash::Hash for OperandBundleData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.tag.hash(h);
        for input in self.inputs.iter() {
            input.get().hash(h);
        }
    }
}

/// A call site's attribute list: its return, argument and function
/// attributes, and the `#N` groups it names. The `AttributeList` a `CallBase`
/// holds (`IR/InstrTypes.h`), and nothing else — a call's operand bundles are
/// operands and its fast-math flags are `SubclassOptionalData`, so both live
/// on the call site beside this list, as they do upstream, where
/// `CallBase::setAttributes` replacing the list leaves them alone.
///
/// A call site stores its list interned in the module, as
/// `AttributeList::get` uniques one in the `LLVMContext`: two call sites with
/// equal lists share one copy, and the call site holds the slot naming it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CallAttributeData {
    return_attrs: AttributeStorage,
    arg_attrs: Box<[AttributeStorage]>,
    function_attrs: AttributeStorage,
    function_attr_groups: Box<[u32]>,
}

impl CallAttributeData {
    pub fn new(
        return_attrs: AttributeStorage,
        arg_attrs: Box<[AttributeStorage]>,
        function_attrs: AttributeStorage,
    ) -> Self {
        Self {
            return_attrs,
            arg_attrs,
            function_attrs,
            function_attr_groups: Box::new([]),
        }
    }

    #[must_use]
    pub fn function_attr_groups(mut self, groups: Box<[u32]>) -> Self {
        self.function_attr_groups = groups;
        self
    }

    pub fn return_attrs(&self) -> &AttributeStorage {
        &self.return_attrs
    }

    pub fn arg_attrs(&self) -> &[AttributeStorage] {
        &self.arg_attrs
    }

    pub fn function_attrs(&self) -> &AttributeStorage {
        &self.function_attrs
    }

    pub fn function_attr_groups_slice(&self) -> &[u32] {
        &self.function_attr_groups
    }

    /// Group numbers refer to the destination's own definitions. The inline
    /// lists may each have been assembled with types from different modules.
    pub(crate) fn require_owner(&self, owner: ModuleId) -> IrResult<()> {
        self.return_attrs.require_owner(owner)?;
        for argument in &self.arg_attrs {
            argument.require_owner(owner)?;
        }
        self.function_attrs.require_owner(owner)
    }

    pub(super) fn resolving_groups(&self, module: &ModuleCore) -> Self {
        let mut attributes = self.clone();
        module.merge_attribute_groups(
            &mut attributes.function_attrs,
            &attributes.function_attr_groups,
        );
        attributes.function_attr_groups = Box::new([]);
        attributes
    }

    /// `Attrs.hasFnAttr(Kind)` — whether the call site's own attribute list
    /// carries the function attribute `kind`. Parsed groups are merged
    /// into the list during `LLParser::validateEndOfModule`. Lookups also
    /// consult pending group numbers on modules under construction.
    fn has_fn_attr_in(&self, module: &ModuleCore, kind: AttrKind) -> bool {
        self.function_attrs.has_kind(AttrIndex::Function, kind)
            || self.function_attr_groups.iter().any(|group| {
                module
                    .attribute_group(*group)
                    .is_some_and(|storage| storage.has_kind(AttrIndex::Function, kind))
            })
    }
}

/// Whether a call site has the function attribute `kind`, on itself or on the
/// function it calls. The one port of `CallBase::hasFnAttr(Attribute::AttrKind)`
/// (`IR/InstrTypes.h`) — its `hasFnAttrImpl` body and the
/// `CallBase::hasFnAttrOnCalledFunction` it falls back to
/// (`lib/IR/Instructions.cpp`) — for every caller in the crate: the call-site
/// views' [`CallInst::has_fn_attr`](crate::CallInst::has_fn_attr) and its
/// siblings, [`CallBaseParts::has_function_attribute`], the speculation and
/// assumption analyses, and the verifier.
///
/// `callee` is the call's called operand as stored — upstream's
/// `getCalledOperand()`, not stripped of pointer casts — and `attrs` the call
/// site's stored attributes, both of `module`.
///
/// Upstream's `hasFnAttr` asserts `Kind != Attribute::NoBuiltin` ("Use
/// CallBase::isNoBuiltin() to check for Attribute::NoBuiltin"); this routine
/// is `hasFnAttrImpl`, which has no such guard, and answers for `NoBuiltin`
/// the way `isNoBuiltin`'s first half asks it.
pub(crate) fn call_site_has_function_attribute<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    callee: ValueSlot,
    attrs: &CallAttributeData,
    kind: AttrKind,
) -> bool {
    // `if (Attrs.hasFnAttr(Kind)) return true;`
    if attrs.has_fn_attr_in(module.module(), kind) {
        return true;
    }
    // `return hasFnAttrOnCalledFunction(Kind);`, which is
    // `if (auto *F = dyn_cast<Function>(getCalledOperand()))
    //    return F->getAttributes().hasFnAttr(Kind);
    //  return false;` — the cell read through the `GlobalValueRef` wrapper a
    // forward reference leaves there (`docs/divergences.md` D3), as
    // [`called_function`] reads it.
    let callee = module.context().use_edge_target(callee);
    match &module.value_data(callee).kind {
        ValueKindData::Function(_) => {
            FunctionValue::<Dyn, B, C>::from_parts_unchecked(callee, module).has_fn_attribute(kind)
        }
        _ => false,
    }
}

/// The `CallBase` fields the attribute queries and the verifier read,
/// projected out of a `call`, `invoke` or `callbr` payload: the slice of
/// `CallBase` those routines take. Each `CallBase` attribute query that reads
/// the called function as well as the call site is ported once, as a method
/// here, and every reader in the crate asks it.
///
/// The attribute list is resolved in the module's `Context` when the parts are
/// taken, so the methods ask for the module only to read the callee.
#[derive(Clone, Copy)]
pub(crate) struct CallBaseParts<'a> {
    /// `Instruction::getOpcode()`: `Call`, `Invoke` or `CallBr`. Upstream's
    /// `CallBase` routines that ask `dyn_cast<IntrinsicInst>` (a `CallInst`
    /// only) read it, `Instruction::isVolatile`'s `case Instruction::Call:`
    /// among them.
    pub(crate) opcode: Opcode,
    /// `CallBase::getCalledOperand()`, as the operand cell stores it: the
    /// function itself, or the `GlobalValueRef` wrapper a forward reference
    /// resolved to (`docs/divergences.md` D3).
    pub(crate) callee: ValueSlot,
    /// `CallBase::getFunctionType()`.
    pub(crate) function_type: crate::r#type::TypeSlot,
    /// `CallBase::args()`.
    pub(crate) args: &'a [PublicationCell<ValueSlot>],
    /// `CallBase::getAttributes()`.
    pub(crate) attributes: &'a CallAttributeData,
    /// The operand bundles, `CallBase::getOperandBundleAt(0 ..
    /// getNumOperandBundles())`.
    pub(crate) operand_bundles: &'a [OperandBundleData],
}

impl<'a> CallBaseParts<'a> {
    /// The one projection the three call forms share, the attribute list
    /// resolved in `context`, the context of the module that holds the call.
    fn project(
        context: &'a Context,
        opcode: Opcode,
        callee: &PublicationCell<ValueSlot>,
        function_type: crate::r#type::TypeSlot,
        args: &'a [PublicationCell<ValueSlot>],
        attributes: CallAttributesSlot,
        operand_bundles: &'a [OperandBundleData],
    ) -> Self {
        Self {
            opcode,
            callee: callee.get(),
            function_type,
            args,
            attributes: context.call_attributes(attributes),
            operand_bundles,
        }
    }

    /// A `call`, its attribute list resolved in `context`, the context of the
    /// module that holds it.
    pub(crate) fn of_call(context: &'a Context, c: &'a CallInstData) -> Self {
        Self::project(
            context,
            Opcode::Call,
            &c.callee,
            c.fn_ty,
            &c.args,
            c.attrs.get(),
            &c.operand_bundles,
        )
    }

    /// An `invoke`, as [`Self::of_call`].
    pub(crate) fn of_invoke(context: &'a Context, i: &'a InvokeInstData) -> Self {
        Self::project(
            context,
            Opcode::Invoke,
            &i.callee,
            i.fn_ty,
            &i.args,
            i.attrs.get(),
            &i.operand_bundles,
        )
    }

    /// A `callbr`, as [`Self::of_call`].
    pub(crate) fn of_call_branch(context: &'a Context, c: &'a CallBrInstData) -> Self {
        Self::project(
            context,
            Opcode::CallBr,
            &c.callee,
            c.fn_ty,
            &c.args,
            c.attrs.get(),
            &c.operand_bundles,
        )
    }

    /// `dyn_cast<CallBase>(I)`: the parts of a `call`, `invoke` or `callbr`, or
    /// `None` for any other instruction.
    pub(crate) fn of(context: &'a Context, kind: &'a InstructionKindData) -> Option<Self> {
        match kind {
            InstructionKindData::Call(c) => Some(Self::of_call(context, c)),
            InstructionKindData::Invoke(i) => Some(Self::of_invoke(context, i)),
            InstructionKindData::CallBr(c) => Some(Self::of_call_branch(context, c)),
            _ => None,
        }
    }

    /// `CallBase::getCalledFunction()`: [`called_function`].
    pub(crate) fn called_function<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> Option<FunctionValue<'ctx, Dyn, B, C>> {
        called_function(module, self.callee, self.function_type)
    }

    /// `CallBase::hasFnAttr(Kind)`: [`call_site_has_function_attribute`].
    pub(crate) fn has_function_attribute<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
        kind: AttrKind,
    ) -> bool {
        call_site_has_function_attribute(module, self.callee, self.attributes, kind)
    }

    /// Whether the call's return has the attribute `kind`, on the call site or
    /// on the function it calls. The one port of
    /// `CallBase::hasRetAttr(Attribute::AttrKind)` (`IR/InstrTypes.h`), whose
    /// body is `hasRetAttrImpl`:
    ///
    /// ```text
    /// if (Attrs.hasRetAttr(Kind)) return true;
    /// if (const Function *F = getCalledFunction())
    ///   return F->getAttributes().hasRetAttr(Kind);
    /// return false;
    /// ```
    ///
    /// A call through a function of another signature does not read that
    /// function's attributes ([`called_function`]).
    pub(crate) fn has_return_attribute<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
        kind: AttrKind,
    ) -> bool {
        // `if (Attrs.hasRetAttr(Kind)) return true;`
        if self
            .attributes
            .return_attrs
            .has_kind(AttrIndex::Return, kind)
        {
            return true;
        }
        // `if (const Function *F = getCalledFunction())
        //    return F->getAttributes().hasRetAttr(Kind);
        //  return false;`
        self.called_function(module).is_some_and(|function| {
            function
                .data()
                .attributes()
                .has_kind(AttrIndex::Return, kind)
        })
    }

    /// Whether argument `argument` has the attribute `kind`, on the call site
    /// or on the function it calls. The one port of
    /// `CallBase::paramHasAttr(unsigned ArgNo, Attribute::AttrKind Kind)`
    /// (`Instructions.cpp`):
    ///
    /// ```text
    /// assert(ArgNo < arg_size() && "Param index out of bounds!");
    /// if (Attrs.hasParamAttr(ArgNo, Kind)) return true;
    /// const Function *F = getCalledFunction();
    /// if (!F) return false;
    /// if (!F->getAttributes().hasParamAttr(ArgNo, Kind)) return false;
    /// // Take into account mod/ref by operand bundles.
    /// switch (Kind) {
    /// case Attribute::ReadNone:
    ///   return !hasReadingOperandBundles() && !hasClobberingOperandBundles();
    /// case Attribute::ReadOnly:  return !hasClobberingOperandBundles();
    /// case Attribute::WriteOnly: return !hasReadingOperandBundles();
    /// default: return true;
    /// }
    /// ```
    ///
    /// The two attribute lists are keyed differently. A call site stores one
    /// attribute set per argument, each at `AttrIndex::Param(0)`
    /// (`LLParser::parseOptionalParamAttrs` builds one per argument, and
    /// `AsmWriter` reads it back there), so the argument is the slice index. A
    /// function's one list keys parameter `i` at `AttrIndex::Param(i)`.
    ///
    /// The assertion is no runtime panic here: an argument past the end has no
    /// attribute.
    ///
    /// **Guarded by: nothing, for the three bundle arms.** No caller in the
    /// crate asks `ReadNone`, `ReadOnly` or `WriteOnly` of a parameter (the
    /// swifterror, `elementtype`, `noundef` and dereferenceability queries reach
    /// only `default: return true`), so no answer depends on those arms yet.
    /// Upstream's readers of them are `CallBase::doesNotAccessMemory(OpNo)`,
    /// `onlyReadsMemory(OpNo)` and `onlyWritesMemory(OpNo)`, each through
    /// `dataOperandHasImpliedAttr` (`IR/InstrTypes.h`), which llvmkit has not
    /// ported; the first such port is what will test them
    /// (`docs/future-work.md`, "`paramHasAttr`'s operand-bundle arms").
    pub(crate) fn has_parameter_attribute<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
        argument: usize,
        kind: AttrKind,
    ) -> bool {
        if argument >= self.args.len() {
            return false;
        }
        // `if (Attrs.hasParamAttr(ArgNo, Kind)) return true;`
        if self
            .attributes
            .arg_attrs
            .get(argument)
            .is_some_and(|set| set.has_kind(AttrIndex::Param(0), kind))
        {
            return true;
        }
        // `const Function *F = getCalledFunction(); if (!F) return false;`
        let Some(function) = self.called_function(module) else {
            return false;
        };
        // `if (!F->getAttributes().hasParamAttr(ArgNo, Kind)) return false;`
        let Ok(parameter) = u32::try_from(argument) else {
            return false;
        };
        if !function
            .data()
            .attributes()
            .has_kind(AttrIndex::Param(parameter), kind)
        {
            return false;
        }
        // "Take into account mod/ref by operand bundles."
        match kind {
            AttrKind::ReadNone => {
                !self.has_reading_operand_bundles(module)
                    && !self.has_clobbering_operand_bundles(module)
            }
            AttrKind::ReadOnly => !self.has_clobbering_operand_bundles(module),
            AttrKind::WriteOnly => !self.has_reading_operand_bundles(module),
            _ => true,
        }
    }

    /// `CallBase::isPassingUndefUB(unsigned ArgNo)` (`IR/InstrTypes.h`): "If
    /// passing undef to this argument is UB, passing poison is UB as well
    /// because poison is more undefined than undef."
    ///
    /// ```text
    /// return paramHasAttr(ArgNo, Attribute::NoUndef) ||
    ///        // dereferenceable implies noundef.
    ///        paramHasAttr(ArgNo, Attribute::Dereferenceable) ||
    ///        // dereferenceable implies noundef, and null is a well-defined value.
    ///        paramHasAttr(ArgNo, Attribute::DereferenceableOrNull);
    /// ```
    pub(crate) fn is_passing_undef_undefined_behaviour<
        'ctx,
        B: ModuleBrand + 'ctx,
        C: Capability,
    >(
        &self,
        module: ModuleRef<'ctx, B, C>,
        argument: usize,
    ) -> bool {
        self.has_parameter_attribute(module, argument, AttrKind::NoUndef)
            || self.has_parameter_attribute(module, argument, AttrKind::Dereferenceable)
            || self.has_parameter_attribute(module, argument, AttrKind::DereferenceableOrNull)
    }

    /// `CallBase::getRange()` (`Instructions.cpp`): the call site's `range`
    /// return attribute intersected with the called function's, or whichever of
    /// the two exists.
    ///
    /// ```text
    /// Attribute CallAttr = Attrs.getRetAttr(Attribute::Range);
    /// Attribute FnAttr;
    /// if (const Function *F = getCalledFunction())
    ///   FnAttr = F->getRetAttribute(Attribute::Range);
    /// if (CallAttr.isValid() && FnAttr.isValid())
    ///   return CallAttr.getRange().intersectWith(FnAttr.getRange());
    /// if (CallAttr.isValid()) return CallAttr.getRange();
    /// if (FnAttr.isValid()) return FnAttr.getRange();
    /// return std::nullopt;
    /// ```
    pub(crate) fn range<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> Option<ConstantRange> {
        let call_attribute = self.attributes.return_attrs.range(AttrIndex::Return);
        let function_attribute = self
            .called_function(module)
            .and_then(|function| function.data().attributes().range(AttrIndex::Return));
        match (call_attribute, function_attribute) {
            (Some(call), Some(function)) => {
                Some(call.intersect_with(&function, PreferredRangeType::Smallest))
            }
            (Some(call), None) => Some(call),
            (None, Some(function)) => Some(function),
            (None, None) => None,
        }
    }

    /// `CallBase::getRetNoFPClass()` (`Instructions.cpp`): the call site's
    /// `nofpclass` return mask ORed with the called function's.
    ///
    /// ```text
    /// FPClassTest Mask = Attrs.getRetNoFPClass();
    /// if (const Function *F = getCalledFunction())
    ///   Mask |= F->getAttributes().getRetNoFPClass();
    /// return Mask;
    /// ```
    pub(crate) fn return_no_fp_class<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> FpClassTest {
        let mut mask = self
            .attributes
            .return_attrs
            .no_fp_class(AttrIndex::Return)
            .unwrap_or(FpClassTest::NONE);
        if let Some(function) = self.called_function(module)
            && let Some(declared) = function.data().attributes().no_fp_class(AttrIndex::Return)
        {
            mask |= declared;
        }
        mask
    }

    /// `CallBase::getIntrinsicID()` (`Instructions.cpp`): `if (auto *F =
    /// dyn_cast_or_null<Function>(getCalledOperand())) return
    /// F->getIntrinsicID(); return Intrinsic::not_intrinsic;`, with no
    /// function-type test. `None` is `not_intrinsic`. The called operand is
    /// read through the `GlobalValueRef` wrapper a forward reference left in
    /// the cell, as [`called_function`] reads it.
    pub(crate) fn intrinsic_id<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> Option<IntrinsicId> {
        let callee = module.context().use_edge_target(self.callee);
        match &module.value_data(callee).kind {
            ValueKindData::Function(_) => {
                FunctionValue::<Dyn, B, C>::from_parts_unchecked(callee, module).intrinsic_id()
            }
            _ => None,
        }
    }

    /// The explicit contract read by `getAllocFnKind` (MemoryBuiltins.cpp).
    /// The call-site contract takes precedence over a direct callee's.
    pub(crate) fn allocation_kind<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> Option<AllocFnKind> {
        merged_function_attribute(
            module.module(),
            &self.attributes.function_attrs,
            &self.attributes.function_attr_groups,
            AttributeStorage::allocation_kind,
        )
        .or_else(|| {
            let callee = module.context().use_edge_target(self.callee);
            let ValueKindData::Function(data) = &module.value_data(callee).kind else {
                return None;
            };
            merged_function_attribute(
                module.module(),
                &data.attributes(),
                &data.function_attr_groups(),
                AttributeStorage::allocation_kind,
            )
        })
    }

    /// The argument named by `CallBase::getArgOperandWithAttribute` for
    /// `AllocatedPointer`. Prefer the call-site list as a whole.
    pub(crate) fn allocated_pointer<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> Option<Value<'ctx, B, C>> {
        let index = self.allocated_pointer_index(module)?;
        let id = self.args.get(index)?.get();
        Some(Value::from_parts(id, module, module.value_data(id).ty))
    }

    pub(crate) fn allocated_pointer_index<B: ModuleBrand, C: Capability>(
        &self,
        module: ModuleRef<'_, B, C>,
    ) -> Option<usize> {
        self.attributes
            .arg_attrs
            .iter()
            .position(|set| set.has_kind(AttrIndex::Param(0), AttrKind::AllocatedPointer))
            .or_else(|| {
                let function = self.called_function(module)?;
                let attributes = function.data().attributes();
                (0..self.args.len()).position(|index| {
                    u32::try_from(index).is_ok_and(|parameter| {
                        attributes.has_kind(AttrIndex::Param(parameter), AttrKind::AllocatedPointer)
                    })
                })
            })
    }

    /// The argument arm of `CallBase::getCaptureInfo` (`Instructions.cpp`),
    /// restricted to the `doesNotCapture` predicate.
    pub(crate) fn argument_does_not_capture<B: ModuleBrand, C: Capability>(
        &self,
        module: ModuleRef<'_, B, C>,
        argument: usize,
    ) -> bool {
        if argument >= self.args.len() {
            return false;
        }
        if self.has_parameter_attribute(module, argument, AttrKind::ByVal) {
            return true;
        }
        let site = self
            .attributes
            .arg_attrs
            .get(argument)
            .map_or_else(CaptureInfo::all, |attributes| {
                attributes.capture_info(AttrIndex::Param(0))
            });
        let callee = module.context().use_edge_target(self.callee);
        let declared = match (&module.value_data(callee).kind, u32::try_from(argument)) {
            (ValueKindData::Function(data), Ok(parameter)) => {
                data.attributes().capture_info(AttrIndex::Param(parameter))
            }
            _ => CaptureInfo::all(),
        };
        ((site.other & declared.other) | (site.ret & declared.ret)).captures_nothing()
    }

    /// `CallBase::getMemoryEffects()` (`Instructions.cpp`), in its order:
    ///
    /// ```text
    /// MemoryEffects ME = getAttributes().getMemoryEffects();
    /// if (auto *Fn = dyn_cast<Function>(getCalledOperand())) {
    ///   MemoryEffects FnME = Fn->getMemoryEffects();
    ///   if (hasOperandBundles()) {
    ///     if (hasReadingOperandBundles())   FnME |= MemoryEffects::readOnly();
    ///     if (hasClobberingOperandBundles()) FnME |= MemoryEffects::writeOnly();
    ///   }
    ///   if (isVolatile())
    ///     // Volatile operations also access inaccessible memory.
    ///     FnME |= MemoryEffects::inaccessibleMemOnly();
    ///   ME &= FnME;
    /// }
    /// return ME;
    /// ```
    ///
    /// `getMemoryEffects` of an attribute set is its `memory(...)` attribute,
    /// or `MemoryEffects::unknown()` without one (`AttributeSetNode::getMemoryEffects`).
    /// `dyn_cast<Function>` takes no function-type test, and reads through the
    /// wrapper as [`Self::intrinsic_id`] does.
    ///
    /// Generated and parsed intrinsic declarations receive canonical attributes.
    /// A subsequent attribute edit can remove the memory contract.
    pub(crate) fn memory_effects<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> MemoryEffects {
        // `MemoryEffects ME = getAttributes().getMemoryEffects();`
        let mut effects = merged_function_memory_effects(
            module.module(),
            &self.attributes.function_attrs,
            &self.attributes.function_attr_groups,
        )
        .unwrap_or_else(MemoryEffects::unknown);
        // `if (auto *Fn = dyn_cast<Function>(getCalledOperand())) {`
        let callee = module.context().use_edge_target(self.callee);
        if let ValueKindData::Function(data) = &module.value_data(callee).kind {
            // `MemoryEffects FnME = Fn->getMemoryEffects();`
            let mut function_effects = merged_function_memory_effects(
                module.module(),
                &data.attributes(),
                &data.function_attr_groups(),
            )
            .unwrap_or_else(MemoryEffects::unknown);
            // `if (hasOperandBundles()) { ... }`
            if !self.operand_bundles.is_empty() {
                if self.has_reading_operand_bundles(module) {
                    function_effects |= MemoryEffects::read_only();
                }
                if self.has_clobbering_operand_bundles(module) {
                    function_effects |= MemoryEffects::write_only();
                }
            }
            // `if (isVolatile()) FnME |= MemoryEffects::inaccessibleMemOnly();`
            if self.is_volatile(module) {
                function_effects |= MemoryEffects::inaccessible_mem_only();
            }
            // `ME &= FnME;`
            effects &= function_effects;
        }
        effects
    }

    /// `Instruction::isVolatile()` (`Instruction.cpp`) of a call form, its
    /// `case Instruction::Call: case Instruction::Invoke:` arm:
    ///
    /// ```text
    /// // There are a very limited number of intrinsics with volatile flags.
    /// if (auto *II = dyn_cast<IntrinsicInst>(this)) {
    ///   if (auto *MI = dyn_cast<MemIntrinsic>(II))
    ///     return MI->isVolatile();
    ///   switch (II->getIntrinsicID()) {
    ///   default: break;
    ///   case Intrinsic::matrix_column_major_load:
    ///     return cast<ConstantInt>(II->getArgOperand(2))->isOne();
    ///   case Intrinsic::matrix_column_major_store:
    ///     return cast<ConstantInt>(II->getArgOperand(3))->isOne();
    ///   }
    /// }
    /// return false;
    /// ```
    ///
    /// `IntrinsicInst::classof` admits a `CallInst` only, whose
    /// `getCalledFunction()` is an intrinsic, so an `invoke` or a `callbr`
    /// answers `false` (a `callbr` reaches the switch's `default: return
    /// false;`). `MemIntrinsic::classof` is `memcpy`, `memmove`, `memset`,
    /// `memset_inline` and `memcpy_inline`, and `MemIntrinsic::isVolatile` is
    /// `!getVolatileCst()->isZero()`, the `ConstantInt` at `ARG_VOLATILE = 3`.
    /// Each `cast<ConstantInt>` asserts; an operand that is no integer constant
    /// answers `true` here, the reading that claims more memory is touched.
    fn is_volatile<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> bool {
        // `dyn_cast<IntrinsicInst>(this)`.
        if self.opcode != Opcode::Call {
            return false;
        }
        let Some(intrinsic) = self
            .called_function(module)
            .and_then(|function| function.intrinsic_id())
        else {
            return false;
        };
        // `cast<ConstantInt>(II->getArgOperand(index))`: its words, or `None`
        // where the cast would assert.
        let constant_words = |index: usize| -> Option<&[u64]> {
            match &module.value_data(self.args.get(index)?.get()).kind {
                ValueKindData::Constant(ConstantData::Int(words)) => Some(words),
                _ => None,
            }
        };
        // `APInt::isZero` and `APInt::isOne` of the stored words.
        let is_zero = |words: &[u64]| words.iter().all(|word| *word == 0);
        let is_one = |words: &[u64]| {
            words
                .split_first()
                .is_some_and(|(low, high)| *low == 1 && is_zero(high))
        };
        // `if (auto *MI = dyn_cast<MemIntrinsic>(II)) return MI->isVolatile();`
        if intrinsic == IntrinsicId::MEMCPY
            || intrinsic == IntrinsicId::MEMMOVE
            || intrinsic == IntrinsicId::MEMSET
            || intrinsic == IntrinsicId::MEMSET_INLINE
            || intrinsic == IntrinsicId::MEMCPY_INLINE
        {
            // `!getVolatileCst()->isZero()`, `ARG_VOLATILE = 3`.
            return constant_words(3).is_none_or(|words| !is_zero(words));
        }
        match intrinsic {
            // `return cast<ConstantInt>(II->getArgOperand(2))->isOne();`
            id if id == IntrinsicId::MATRIX_COLUMN_MAJOR_LOAD => {
                constant_words(2).is_none_or(is_one)
            }
            // `return cast<ConstantInt>(II->getArgOperand(3))->isOne();`
            id if id == IntrinsicId::MATRIX_COLUMN_MAJOR_STORE => {
                constant_words(3).is_none_or(is_one)
            }
            // `default: break;` then `return false;`.
            _ => false,
        }
    }

    /// `CallBase::hasOperandBundlesOtherThan(ArrayRef<uint32_t> IDs)`
    /// (`IR/InstrTypes.h`): whether some bundle's tag is not in `tags`.
    fn has_operand_bundles_other_than(&self, tags: &[OperandBundleTag]) -> bool {
        self.operand_bundles
            .iter()
            .any(|bundle| !tags.contains(bundle.tag()))
    }

    /// `CallBase::hasReadingOperandBundles()` (`Instructions.cpp`):
    /// "Implementation note: this is a conservative implementation of operand
    /// bundle semantics, where *any* non-assume operand bundle (other than
    /// ptrauth) forces a callsite to be at least readonly."
    pub(crate) fn has_reading_operand_bundles<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> bool {
        self.has_operand_bundles_other_than(&[
            OperandBundleTag::PtrAuth,
            OperandBundleTag::Kcfi,
            OperandBundleTag::ConvergenceCtrl,
            OperandBundleTag::DeactivationSymbol,
        ]) && self.intrinsic_id(module) != Some(IntrinsicId::ASSUME)
    }

    /// `CallBase::hasClobberingOperandBundles()` (`Instructions.cpp`).
    pub(crate) fn has_clobbering_operand_bundles<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &self,
        module: ModuleRef<'ctx, B, C>,
    ) -> bool {
        self.has_operand_bundles_other_than(&[
            OperandBundleTag::Deopt,
            OperandBundleTag::Funclet,
            OperandBundleTag::PtrAuth,
            OperandBundleTag::Kcfi,
            OperandBundleTag::ConvergenceCtrl,
            OperandBundleTag::DeactivationSymbol,
        ]) && self.intrinsic_id(module) != Some(IntrinsicId::ASSUME)
    }
}

/// Read `memory(...)` with the merge precedence of inline attributes and any
/// pending group references.
///
/// `LLParser::validateEndOfModule` merges a holder's groups, in the order it
/// names them, into one `AttrBuilder B`, then merges `B` over the inline
/// function attributes (`FnAttrs.merge(B)`). `AttrBuilder::merge` is
/// `addAttribute` per attribute, which replaces one of the same kind, so the
/// last named group carrying `memory(...)` wins, and the inline attribute
/// counts only when no group carries one. `AttributeSetNode::getMemoryEffects`
/// then reads that one attribute; `None` here is its `MemoryEffects::unknown()`
/// fallback, left to the caller.
pub(crate) fn merged_function_memory_effects(
    module: &ModuleCore,
    inline: &AttributeStorage,
    groups: &[u32],
) -> Option<MemoryEffects> {
    merged_function_attribute(module, inline, groups, |storage| {
        storage.memory_effects(AttrIndex::Function)
    })
}

fn merged_function_attribute<T>(
    module: &ModuleCore,
    inline: &AttributeStorage,
    groups: &[u32],
    lookup: impl Fn(&AttributeStorage) -> Option<T>,
) -> Option<T> {
    groups
        .iter()
        .rev()
        .find_map(|group| lookup(&module.attribute_group(*group)?))
        .or_else(|| lookup(inline))
}

/// The function a call site calls directly, or `None`. A port of
/// `CallBase::getCalledFunction` (`IR/InstrTypes.h`):
///
/// ```text
/// if (auto *F = dyn_cast_or_null<Function>(getCalledOperand()))
///   if (F->getValueType() == getFunctionType())
///     return F;
/// return nullptr;
/// ```
///
/// A call whose own function type is not the callee's does not call it
/// directly. Types are uniqued, so the comparison is of slots. `callee` is the
/// call's called operand as stored and `function_type` its
/// `getFunctionType()`, both of `module`. The sites that still spell
/// `getCalledFunction` as the bare `dyn_cast` are `docs/divergences.md` D134.
///
/// The cell may hold the `GlobalValueRef` wrapper rather than the function:
/// a call that precedes its callee's `declare` or `define` resolves its
/// forward reference to `ptr @f` (`docs/divergences.md` D3). Upstream's
/// called operand *is* the `Function` either way, so the cell is read through
/// [`Context::use_edge_target`] before the `dyn_cast`.
pub(crate) fn called_function<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    callee: ValueSlot,
    function_type: crate::r#type::TypeSlot,
) -> Option<FunctionValue<'ctx, Dyn, B, C>> {
    let callee = module.context().use_edge_target(callee);
    match &module.value_data(callee).kind {
        ValueKindData::Function(function) if function.signature == function_type => Some(
            FunctionValue::<Dyn, B, C>::from_parts_unchecked(callee, module),
        ),
        _ => None,
    }
}

impl Default for CallAttributeData {
    fn default() -> Self {
        Self::new(
            AttributeStorage::new(),
            Box::new([]),
            AttributeStorage::new(),
        )
    }
}

/// Crate-internal: where a call site's [`CallAttributeData`] is interned in
/// its module. The `AttributeList` a `CallBase` holds is a handle to a list
/// uniqued in the `LLVMContext`, never a list of its own, so two call sites
/// with equal lists hold equal slots — and slot equality is list equality,
/// which is what the payloads' `PartialEq` compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CallAttributesSlot(usize);

impl CallAttributesSlot {
    #[inline]
    pub(crate) fn from_index(index: usize) -> Self {
        Self(index)
    }

    #[inline]
    pub(crate) fn arena_index(self) -> usize {
        self.0
    }
}

/// Value::NumUserOperandsBits (Value.h) covers the *whole* User, including
/// the callee and any successors, not just the registered SSA data uses.
const MAX_USER_OPERANDS: usize = (1 << 27) - 1;

/// CallBase::BundleOpInfo (InstrTypes.h) stores one pointer and two
/// unsigned indices. User::allocateFixedOperandUser (User.cpp) also adds
/// one intptr_t DescriptorInfo to nonempty descriptor storage, still in
/// unsigned bytes. These are host sizes, independent of the IR data layout.
fn require_bundle_descriptors(count: usize) -> IrResult<()> {
    const HEADER: usize = size_of::<usize>();
    const DESCRIPTOR: usize = HEADER + 2 * size_of::<u32>();
    if count
        .checked_mul(DESCRIPTOR)
        .and_then(|bytes| bytes.checked_add(HEADER))
        .is_some_and(|bytes| u32::try_from(bytes).is_ok())
    {
        Ok(())
    } else {
        Err(IrError::TooManyOperandBundles)
    }
}

#[derive(Clone, Copy)]
enum CallOperands {
    Call,
    Invoke,
    CallBr { indirect: usize },
}

impl CallOperands {
    /// CallInst/InvokeInst/CallBrInst::ComputeNumOperands (Instructions.h)
    /// and CallBase::CountBundleInputs (InstrTypes.h). Only bundle inputs
    /// count against the operand limit. Empty bundles still need descriptors.
    fn require_room<Inputs>(self, arguments: usize, inputs: Inputs) -> IrResult<()>
    where
        Inputs: IntoIterator<Item = usize>,
        Inputs::IntoIter: ExactSizeIterator,
    {
        let (opcode, fixed, indirect) = match self {
            Self::Call => (Opcode::Call, 1, 0),
            Self::Invoke => (Opcode::Invoke, 3, 0),
            Self::CallBr { indirect } => (Opcode::CallBr, 2, indirect),
        };
        let mut inputs = inputs.into_iter();
        require_bundle_descriptors(inputs.len())?;
        let room = (MAX_USER_OPERANDS - fixed)
            .checked_sub(indirect)
            .and_then(|left| left.checked_sub(arguments))
            .and_then(|left| inputs.try_fold(left, usize::checked_sub));
        room.map(|_| ())
            .ok_or(IrError::TooManyInstructionOperands { opcode })
    }
}

/// A new list is interned only once its instruction can publish. Rebuilding
/// with different bundles can reuse the original slot.
enum CallAttributes {
    Pending(CallAttributeData),
    Existing(CallAttributesSlot),
}

/// One payload shared by call, invoke and callbr before publication.
pub(crate) struct CallSiteParts {
    calling_conv: crate::CallingConv,
    attrs: CallAttributes,
    operand_bundles: Box<[OperandBundleData]>,
}

impl CallSiteParts {
    pub(crate) fn new(
        calling_conv: crate::CallingConv,
        attrs: CallAttributeData,
        operand_bundles: Box<[OperandBundleData]>,
    ) -> Self {
        Self {
            calling_conv,
            attrs: CallAttributes::Pending(attrs),
            operand_bundles,
        }
    }

    pub(crate) fn replacing_bundles(
        calling_conv: crate::CallingConv,
        attrs: CallAttributesSlot,
        operand_bundles: Box<[OperandBundleData]>,
    ) -> Self {
        Self {
            calling_conv,
            attrs: CallAttributes::Existing(attrs),
            operand_bundles,
        }
    }

    pub(crate) fn plain(calling_conv: crate::CallingConv) -> Self {
        Self::new(calling_conv, CallAttributeData::default(), Box::new([]))
    }

    fn require_room(&self, site: CallOperands, arguments: usize) -> IrResult<()> {
        site.require_room(
            arguments,
            self.operand_bundles
                .iter()
                .map(|bundle| bundle.inputs.len()),
        )
    }
}

/// Most instructions can be built entirely off-module. A call needs the
/// owner's attribute table once its name, insertion point and revision fit.
pub(crate) trait IntoInstructionKind {
    fn into_kind(self, edit: &PendingSemanticEdit<'_>) -> InstructionKindData;
}

impl IntoInstructionKind for InstructionKindData {
    fn into_kind(self, _edit: &PendingSemanticEdit<'_>) -> Self {
        self
    }
}

impl<F> IntoInstructionKind for F
where
    F: FnOnce(&PendingSemanticEdit<'_>) -> InstructionKindData,
{
    fn into_kind(self, edit: &PendingSemanticEdit<'_>) -> InstructionKindData {
        self(edit)
    }
}

/// The common part of CallInst::init, InvokeInst::init and CallBrInst::init
/// (Instructions.cpp). Consume all iterators before starting publication.
pub(crate) struct PreparedCall {
    callee: ValueSlot,
    fn_ty: crate::r#type::TypeSlot,
    args: Box<[PublicationCell<ValueSlot>]>,
    parts: CallSiteParts,
    kind: PreparedCallKind,
}

enum PreparedCallKind {
    Call {
        tail_kind: TailCallKind,
        fmf: FastMathFlags,
    },
    Invoke {
        normal_dest: ValueSlot,
        unwind_dest: ValueSlot,
    },
    CallBr {
        default_dest: ValueSlot,
        indirect_dests: Box<[PublicationCell<ValueSlot>]>,
    },
}

impl PreparedCall {
    pub(crate) fn call<Args>(
        callee: ValueSlot,
        fn_ty: crate::r#type::TypeSlot,
        args: Args,
        tail_kind: TailCallKind,
        fmf: FastMathFlags,
        parts: CallSiteParts,
    ) -> IrResult<Self>
    where
        Args: IntoIterator<Item = ValueSlot>,
        Args::IntoIter: ExactSizeIterator,
    {
        let args = args.into_iter();
        parts.require_room(CallOperands::Call, args.len())?;
        Ok(Self {
            callee,
            fn_ty,
            args: args.map(PublicationCell::new).collect(),
            parts,
            kind: PreparedCallKind::Call { tail_kind, fmf },
        })
    }

    /// A sealed fixed tuple with no bundles always fits with its callee.
    /// The count proof comes from the lowering, not a schema's ARITY.
    pub(crate) fn plain_typed(
        callee: ValueSlot,
        fn_ty: crate::r#type::TypeSlot,
        args: crate::function_signature::FixedCallArguments,
        calling_conv: crate::CallingConv,
    ) -> Self {
        Self {
            callee,
            fn_ty,
            args: args
                .into_slots()
                .into_iter()
                .map(PublicationCell::new)
                .collect(),
            parts: CallSiteParts::plain(calling_conv),
            kind: PreparedCallKind::Call {
                tail_kind: TailCallKind::None,
                fmf: FastMathFlags::empty(),
            },
        }
    }

    pub(crate) fn invoke<Args>(
        callee: ValueSlot,
        fn_ty: crate::r#type::TypeSlot,
        args: Args,
        normal_dest: ValueSlot,
        unwind_dest: ValueSlot,
        parts: CallSiteParts,
    ) -> IrResult<Self>
    where
        Args: IntoIterator<Item = ValueSlot>,
        Args::IntoIter: ExactSizeIterator,
    {
        let args = args.into_iter();
        parts.require_room(CallOperands::Invoke, args.len())?;
        Ok(Self {
            callee,
            fn_ty,
            args: args.map(PublicationCell::new).collect(),
            parts,
            kind: PreparedCallKind::Invoke {
                normal_dest,
                unwind_dest,
            },
        })
    }

    pub(crate) fn call_br<Args, IndirectDests>(
        callee: ValueSlot,
        fn_ty: crate::r#type::TypeSlot,
        args: Args,
        default_dest: ValueSlot,
        indirect_dests: IndirectDests,
        parts: CallSiteParts,
    ) -> IrResult<Self>
    where
        Args: IntoIterator<Item = ValueSlot>,
        Args::IntoIter: ExactSizeIterator,
        IndirectDests: IntoIterator<Item = ValueSlot>,
        IndirectDests::IntoIter: ExactSizeIterator,
    {
        let args = args.into_iter();
        let indirect_dests = indirect_dests.into_iter();
        parts.require_room(
            CallOperands::CallBr {
                indirect: indirect_dests.len(),
            },
            args.len(),
        )?;
        Ok(Self {
            callee,
            fn_ty,
            args: args.map(PublicationCell::new).collect(),
            parts,
            kind: PreparedCallKind::CallBr {
                default_dest,
                indirect_dests: indirect_dests.map(PublicationCell::new).collect(),
            },
        })
    }
}

impl IntoInstructionKind for PreparedCall {
    fn into_kind(self, edit: &PendingSemanticEdit<'_>) -> InstructionKindData {
        let Self {
            callee,
            fn_ty,
            args,
            parts,
            kind,
        } = self;
        let CallSiteParts {
            calling_conv,
            attrs,
            operand_bundles,
        } = parts;
        let callee = PublicationCell::new(callee);
        let attrs = PublicationCell::new(match attrs {
            CallAttributes::Pending(attrs) => edit.intern_call_attributes(attrs),
            CallAttributes::Existing(slot) => slot,
        });
        match kind {
            PreparedCallKind::Call { tail_kind, fmf } => InstructionKindData::Call(CallInstData {
                callee,
                fn_ty,
                args,
                calling_conv,
                attrs,
                operand_bundles,
                tail_kind: PublicationCell::new(tail_kind),
                fmf,
            }),
            PreparedCallKind::Invoke {
                normal_dest,
                unwind_dest,
            } => InstructionKindData::Invoke(InvokeInstData {
                callee,
                fn_ty,
                args,
                calling_conv,
                attrs,
                operand_bundles,
                normal_dest: PublicationCell::new(normal_dest),
                unwind_dest: PublicationCell::new(unwind_dest),
            }),
            PreparedCallKind::CallBr {
                default_dest,
                indirect_dests,
            } => InstructionKindData::CallBr(CallBrInstData {
                callee,
                fn_ty,
                args,
                calling_conv,
                attrs,
                operand_bundles,
                default_dest: PublicationCell::new(default_dest),
                indirect_dests,
            }),
        }
    }
}

/// Storage payload for `call`. Mirrors `CallInst`
/// (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct CallInstData {
    pub(crate) callee: PublicationCell<ValueSlot>,
    pub(crate) fn_ty: crate::r#type::TypeSlot,
    pub(crate) args: Box<[PublicationCell<ValueSlot>]>,
    pub(crate) calling_conv: crate::CallingConv,
    /// `CallInst::setTailCallKind` replaces it after creation, under the
    /// layout loan and its publication guard.
    pub(crate) tail_kind: crate::publication_cell::PublicationCell<TailCallKind>,
    /// The call's fast-math flags — upstream's `SubclassOptionalData` on a
    /// call that is an `FPMathOperator`, kept on the instruction rather than
    /// in its attribute list.
    pub(crate) fmf: FastMathFlags,
    /// `CallBase::setAttributes` swaps the interned list after creation,
    /// under the layout loan and its publication guard.
    pub(crate) attrs: crate::publication_cell::PublicationCell<CallAttributesSlot>,
    pub(crate) operand_bundles: Box<[OperandBundleData]>,
}

impl CallInstData {
    /// `CallInst::isMustTailCall` in LLVM.
    pub(super) fn is_must_tail(&self) -> bool {
        self.tail_kind.get() == TailCallKind::MustTail
    }
}
impl Clone for CallInstData {
    fn clone(&self) -> Self {
        Self {
            callee: PublicationCell::new(self.callee.get()),
            fn_ty: self.fn_ty,
            args: self
                .args
                .iter()
                .map(|c| PublicationCell::new(c.get()))
                .collect(),
            calling_conv: self.calling_conv,
            tail_kind: crate::publication_cell::PublicationCell::new(self.tail_kind.get()),
            fmf: self.fmf,
            attrs: crate::publication_cell::PublicationCell::new(self.attrs.get()),
            operand_bundles: self.operand_bundles.clone(),
        }
    }
}
impl PartialEq for CallInstData {
    fn eq(&self, other: &Self) -> bool {
        if self.callee.get() != other.callee.get()
            || self.fn_ty != other.fn_ty
            || self.calling_conv != other.calling_conv
            || self.tail_kind.get() != other.tail_kind.get()
            || self.fmf != other.fmf
            || self.attrs.get() != other.attrs.get()
            || self.operand_bundles != other.operand_bundles
            || self.args.len() != other.args.len()
        {
            return false;
        }
        self.args
            .iter()
            .zip(other.args.iter())
            .all(|(a, b)| a.get() == b.get())
    }
}
impl Eq for CallInstData {}
impl core::hash::Hash for CallInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.callee.get().hash(h);
        self.fn_ty.hash(h);
        for arg in self.args.iter() {
            arg.get().hash(h);
        }
        self.calling_conv.hash(h);
        self.tail_kind.get().hash(h);
        self.fmf.bits().hash(h);
        self.attrs.get().hash(h);
        self.operand_bundles.hash(h);
    }
}

// --------------------------------------------------------------------------
// Select
// --------------------------------------------------------------------------

/// Storage payload for `select`. Mirrors `SelectInst`
/// (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct SelectInstData {
    pub(crate) cond: PublicationCell<ValueSlot>,
    pub(crate) true_val: PublicationCell<ValueSlot>,
    pub(crate) false_val: PublicationCell<ValueSlot>,
    /// Fast-math flags for floating-point arms, fixed before publication.
    pub(crate) fmf: FastMathFlags,
}

impl SelectInstData {
    pub(crate) fn new(cond: ValueSlot, true_val: ValueSlot, false_val: ValueSlot) -> Self {
        Self {
            cond: PublicationCell::new(cond),
            true_val: PublicationCell::new(true_val),
            false_val: PublicationCell::new(false_val),
            fmf: FastMathFlags::empty(),
        }
    }
}
impl Clone for SelectInstData {
    fn clone(&self) -> Self {
        Self {
            cond: PublicationCell::new(self.cond.get()),
            true_val: PublicationCell::new(self.true_val.get()),
            false_val: PublicationCell::new(self.false_val.get()),
            fmf: self.fmf,
        }
    }
}
impl PartialEq for SelectInstData {
    fn eq(&self, other: &Self) -> bool {
        self.cond.get() == other.cond.get()
            && self.true_val.get() == other.true_val.get()
            && self.false_val.get() == other.false_val.get()
            && self.fmf == other.fmf
    }
}
impl Eq for SelectInstData {}
impl core::hash::Hash for SelectInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.cond.get().hash(h);
        self.true_val.get().hash(h);
        self.false_val.get().hash(h);
        self.fmf.bits().hash(h);
    }
}

// --------------------------------------------------------------------------
// Aggregate ops: extractvalue / insertvalue
// --------------------------------------------------------------------------

/// Storage payload for `extractvalue`. Mirrors `ExtractValueInst`
/// (`Instructions.h`). Indices are `u32` because LangRef restricts them
/// to `i32`-fitting compile-time constants (see
/// `Instructions.h::ExtractValueInst::Indices` -- `SmallVector<unsigned,4>`).
#[derive(Debug)]
pub(crate) struct ExtractValueInstData {
    pub(crate) aggregate: PublicationCell<ValueSlot>,
    pub(crate) indices: Box<[u32]>,
}

impl ExtractValueInstData {
    pub(crate) fn new<Indices>(aggregate: ValueSlot, indices: Indices) -> Self
    where
        Indices: IntoIterator<Item = u32>,
    {
        Self {
            aggregate: PublicationCell::new(aggregate),
            indices: indices.into_iter().collect(),
        }
    }
}
impl Clone for ExtractValueInstData {
    fn clone(&self) -> Self {
        Self {
            aggregate: PublicationCell::new(self.aggregate.get()),
            indices: self.indices.clone(),
        }
    }
}
impl PartialEq for ExtractValueInstData {
    fn eq(&self, other: &Self) -> bool {
        self.aggregate.get() == other.aggregate.get() && self.indices == other.indices
    }
}
impl Eq for ExtractValueInstData {}
impl core::hash::Hash for ExtractValueInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.aggregate.get().hash(h);
        self.indices.hash(h);
    }
}

/// Storage payload for `insertvalue`. Mirrors `InsertValueInst`
/// (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct InsertValueInstData {
    pub(crate) aggregate: PublicationCell<ValueSlot>,
    pub(crate) value: PublicationCell<ValueSlot>,
    pub(crate) indices: Box<[u32]>,
}

impl InsertValueInstData {
    pub(crate) fn new<Indices>(aggregate: ValueSlot, value: ValueSlot, indices: Indices) -> Self
    where
        Indices: IntoIterator<Item = u32>,
    {
        Self {
            aggregate: PublicationCell::new(aggregate),
            value: PublicationCell::new(value),
            indices: indices.into_iter().collect(),
        }
    }
}
impl Clone for InsertValueInstData {
    fn clone(&self) -> Self {
        Self {
            aggregate: PublicationCell::new(self.aggregate.get()),
            value: PublicationCell::new(self.value.get()),
            indices: self.indices.clone(),
        }
    }
}
impl PartialEq for InsertValueInstData {
    fn eq(&self, other: &Self) -> bool {
        self.aggregate.get() == other.aggregate.get()
            && self.value.get() == other.value.get()
            && self.indices == other.indices
    }
}
impl Eq for InsertValueInstData {}
impl core::hash::Hash for InsertValueInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.aggregate.get().hash(h);
        self.value.get().hash(h);
        self.indices.hash(h);
    }
}

// --------------------------------------------------------------------------
// Vector ops: extractelement / insertelement / shufflevector
// --------------------------------------------------------------------------

/// Storage payload for `extractelement`. Mirrors `ExtractElementInst`
/// (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct ExtractElementInstData {
    pub(crate) vector: PublicationCell<ValueSlot>,
    pub(crate) index: PublicationCell<ValueSlot>,
}

impl ExtractElementInstData {
    pub(crate) fn new(vector: ValueSlot, index: ValueSlot) -> Self {
        Self {
            vector: PublicationCell::new(vector),
            index: PublicationCell::new(index),
        }
    }
}
impl Clone for ExtractElementInstData {
    fn clone(&self) -> Self {
        Self {
            vector: PublicationCell::new(self.vector.get()),
            index: PublicationCell::new(self.index.get()),
        }
    }
}
impl PartialEq for ExtractElementInstData {
    fn eq(&self, other: &Self) -> bool {
        self.vector.get() == other.vector.get() && self.index.get() == other.index.get()
    }
}
impl Eq for ExtractElementInstData {}
impl core::hash::Hash for ExtractElementInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.vector.get().hash(h);
        self.index.get().hash(h);
    }
}

/// Storage payload for `insertelement`. Mirrors `InsertElementInst`
/// (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct InsertElementInstData {
    pub(crate) vector: PublicationCell<ValueSlot>,
    pub(crate) value: PublicationCell<ValueSlot>,
    pub(crate) index: PublicationCell<ValueSlot>,
}

impl InsertElementInstData {
    pub(crate) fn new(vector: ValueSlot, value: ValueSlot, index: ValueSlot) -> Self {
        Self {
            vector: PublicationCell::new(vector),
            value: PublicationCell::new(value),
            index: PublicationCell::new(index),
        }
    }
}
impl Clone for InsertElementInstData {
    fn clone(&self) -> Self {
        Self {
            vector: PublicationCell::new(self.vector.get()),
            value: PublicationCell::new(self.value.get()),
            index: PublicationCell::new(self.index.get()),
        }
    }
}
impl PartialEq for InsertElementInstData {
    fn eq(&self, other: &Self) -> bool {
        self.vector.get() == other.vector.get()
            && self.value.get() == other.value.get()
            && self.index.get() == other.index.get()
    }
}
impl Eq for InsertElementInstData {}
impl core::hash::Hash for InsertElementInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.vector.get().hash(h);
        self.value.get().hash(h);
        self.index.get().hash(h);
    }
}

/// One element of a `shufflevector` mask: a source lane, or poison.
///
/// Upstream spells this a bare `int` with `-1` for poison — `PoisonMaskElem`
/// in `Instructions.h` — and reads it back with `M < 0` tests spread across
/// every consumer. Naming the two cases means the compiler requires the poison
/// branch rather than trusting a convention, and `Lane` carries a `u32` so no
/// consumer needs a fallible narrowing to use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShuffleMaskElem {
    /// Selects this lane of the two operands taken as one concatenated vector.
    Lane(u32),
    /// Upstream's `-1`. The corresponding result lane is poison.
    Poison,
}

impl ShuffleMaskElem {
    /// The lane this selects, or `None` when it is poison.
    #[inline]
    pub const fn lane(self) -> Option<u32> {
        match self {
            Self::Lane(lane) => Some(lane),
            Self::Poison => None,
        }
    }

    /// The element an upstream-style mask integer denotes.
    ///
    /// Mirrors `ShuffleVectorInst::getMaskValue`, where *any* negative value —
    /// not only `-1` — reads as poison. This is the one place that encoding is
    /// understood; parsers call it, and nothing else should inspect a raw
    /// integer.
    #[inline]
    pub fn from_encoded(value: i64) -> Self {
        match u32::try_from(value) {
            Ok(lane) => Self::Lane(lane),
            Err(_) => Self::Poison,
        }
    }
}

/// Storage payload for `shufflevector`. Mirrors `ShuffleVectorInst`
/// (`Instructions.h`), whose mask is a `SmallVector<int, 4>`; here each
/// element is a [`ShuffleMaskElem`] so the poison case is a variant rather
/// than a negative sentinel.
#[derive(Debug)]
pub(crate) struct ShuffleVectorInstData {
    pub(crate) lhs: PublicationCell<ValueSlot>,
    pub(crate) rhs: PublicationCell<ValueSlot>,
    pub(crate) mask: Box<[ShuffleMaskElem]>,
}

impl ShuffleVectorInstData {
    pub(crate) fn new<Mask>(lhs: ValueSlot, rhs: ValueSlot, mask: Mask) -> Self
    where
        Mask: IntoIterator<Item = ShuffleMaskElem>,
    {
        Self {
            lhs: PublicationCell::new(lhs),
            rhs: PublicationCell::new(rhs),
            mask: mask.into_iter().collect(),
        }
    }
}
impl Clone for ShuffleVectorInstData {
    fn clone(&self) -> Self {
        Self {
            lhs: PublicationCell::new(self.lhs.get()),
            rhs: PublicationCell::new(self.rhs.get()),
            mask: self.mask.clone(),
        }
    }
}
impl PartialEq for ShuffleVectorInstData {
    fn eq(&self, other: &Self) -> bool {
        self.lhs.get() == other.lhs.get()
            && self.rhs.get() == other.rhs.get()
            && self.mask == other.mask
    }
}
impl Eq for ShuffleVectorInstData {}
impl core::hash::Hash for ShuffleVectorInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.lhs.get().hash(h);
        self.rhs.get().hash(h);
        self.mask.hash(h);
    }
}

// --------------------------------------------------------------------------
// Atomic ops: fence / cmpxchg / atomicrmw
// --------------------------------------------------------------------------

/// Storage payload for `fence`. Mirrors `FenceInst` (`Instructions.h`).
/// No SSA operands; ordering and sync-scope only.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct FenceInstData {
    pub(crate) ordering: FenceOrdering,
    pub(crate) sync_scope: SyncScope,
}

impl FenceInstData {
    pub(crate) fn new(ordering: FenceOrdering, sync_scope: SyncScope) -> Self {
        Self {
            ordering,
            sync_scope,
        }
    }
}

/// Storage payload for `cmpxchg`. Mirrors `AtomicCmpXchgInst`
/// (`Instructions.h`). The result type is the literal struct
/// `{ <pointee>, i1 }` (carried in the host `ValueData::ty`).
#[derive(Debug)]
pub(crate) struct AtomicCmpXchgInstData {
    pub(crate) ptr: PublicationCell<ValueSlot>,
    pub(crate) cmp: PublicationCell<ValueSlot>,
    pub(crate) new_val: PublicationCell<ValueSlot>,
    pub(crate) align: MaybeAlign,
    pub(crate) success_ordering: CmpXchgSuccessOrdering,
    pub(crate) failure_ordering: CmpXchgFailureOrdering,
    pub(crate) sync_scope: SyncScope,
    pub(crate) weak: bool,
    pub(crate) volatile: bool,
}

impl AtomicCmpXchgInstData {
    pub(crate) fn new(
        ptr: ValueSlot,
        cmp: ValueSlot,
        new_val: ValueSlot,
        config: crate::instr_types::AtomicCmpXchgConfig,
    ) -> Self {
        Self {
            ptr: PublicationCell::new(ptr),
            cmp: PublicationCell::new(cmp),
            new_val: PublicationCell::new(new_val),
            align: config.align_value(),
            success_ordering: config.success_ordering_value(),
            failure_ordering: config.failure_ordering_value(),
            sync_scope: config.sync_scope_value().clone(),
            weak: config.flags_value().weak,
            volatile: config.flags_value().volatile,
        }
    }
}
impl Clone for AtomicCmpXchgInstData {
    fn clone(&self) -> Self {
        Self {
            ptr: PublicationCell::new(self.ptr.get()),
            cmp: PublicationCell::new(self.cmp.get()),
            new_val: PublicationCell::new(self.new_val.get()),
            align: self.align,
            success_ordering: self.success_ordering,
            failure_ordering: self.failure_ordering,
            sync_scope: self.sync_scope.clone(),
            weak: self.weak,
            volatile: self.volatile,
        }
    }
}
impl PartialEq for AtomicCmpXchgInstData {
    fn eq(&self, other: &Self) -> bool {
        self.ptr.get() == other.ptr.get()
            && self.cmp.get() == other.cmp.get()
            && self.new_val.get() == other.new_val.get()
            && self.align == other.align
            && self.success_ordering == other.success_ordering
            && self.failure_ordering == other.failure_ordering
            && self.sync_scope == other.sync_scope
            && self.weak == other.weak
            && self.volatile == other.volatile
    }
}
impl Eq for AtomicCmpXchgInstData {}
impl core::hash::Hash for AtomicCmpXchgInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.ptr.get().hash(h);
        self.cmp.get().hash(h);
        self.new_val.get().hash(h);
        self.align.hash(h);
        self.success_ordering.hash(h);
        self.failure_ordering.hash(h);
        self.sync_scope.hash(h);
        self.weak.hash(h);
        self.volatile.hash(h);
    }
}

/// Storage payload for `atomicrmw`. Mirrors `AtomicRMWInst`
/// (`Instructions.h`).
#[derive(Debug)]
pub(crate) struct AtomicRmwInstData {
    pub(crate) op: AtomicRmwBinOp,
    pub(crate) ptr: PublicationCell<ValueSlot>,
    pub(crate) value: PublicationCell<ValueSlot>,
    pub(crate) align: MaybeAlign,
    pub(crate) ordering: AtomicRmwOrdering,
    pub(crate) sync_scope: SyncScope,
    pub(crate) volatile: bool,
}

impl AtomicRmwInstData {
    pub(crate) fn new(
        op: AtomicRmwBinOp,
        ptr: ValueSlot,
        value: ValueSlot,
        config: crate::instr_types::AtomicRmwConfig,
    ) -> Self {
        Self {
            op,
            ptr: PublicationCell::new(ptr),
            value: PublicationCell::new(value),
            align: config.align_value(),
            ordering: config.ordering_value(),
            sync_scope: config.sync_scope_value().clone(),
            volatile: config.flags_value().volatile,
        }
    }
}
impl Clone for AtomicRmwInstData {
    fn clone(&self) -> Self {
        Self {
            op: self.op,
            ptr: PublicationCell::new(self.ptr.get()),
            value: PublicationCell::new(self.value.get()),
            align: self.align,
            ordering: self.ordering,
            sync_scope: self.sync_scope.clone(),
            volatile: self.volatile,
        }
    }
}
impl PartialEq for AtomicRmwInstData {
    fn eq(&self, other: &Self) -> bool {
        self.op == other.op
            && self.ptr.get() == other.ptr.get()
            && self.value.get() == other.value.get()
            && self.align == other.align
            && self.ordering == other.ordering
            && self.sync_scope == other.sync_scope
            && self.volatile == other.volatile
    }
}
impl Eq for AtomicRmwInstData {}
impl core::hash::Hash for AtomicRmwInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.op.hash(h);
        self.ptr.get().hash(h);
        self.value.get().hash(h);
        self.align.hash(h);
        self.ordering.hash(h);
        self.sync_scope.hash(h);
        self.volatile.hash(h);
    }
}

/// Flags for `cmpxchg`. Mirrors `AtomicCmpXchgInst::isWeak` /
/// `isVolatile`. Default is non-weak, non-volatile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct CmpXchgFlags {
    pub(crate) weak: bool,
    pub(crate) volatile: bool,
}

impl CmpXchgFlags {
    /// Default flags: not weak, not volatile.
    #[inline]
    pub const fn new() -> Self {
        Self {
            weak: false,
            volatile: false,
        }
    }
    /// Set the `weak` flag (mirrors `cmpxchg weak ...`).
    #[inline]
    #[must_use]
    pub const fn weak(mut self) -> Self {
        self.weak = true;
        self
    }
    /// Set the `volatile` flag.
    #[inline]
    #[must_use]
    pub const fn volatile(mut self) -> Self {
        self.volatile = true;
        self
    }
}

/// Flags for `atomicrmw`. Mirrors `AtomicRMWInst::isVolatile`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct AtomicRmwFlags {
    pub(crate) volatile: bool,
}

impl AtomicRmwFlags {
    #[inline]
    pub const fn new() -> Self {
        Self { volatile: false }
    }
    #[inline]
    #[must_use]
    pub const fn volatile(mut self) -> Self {
        self.volatile = true;
        self
    }
}

// --------------------------------------------------------------------------
// Variable-arity terminators: switch / indirectbr
// --------------------------------------------------------------------------

/// Storage payload for `switch`. Mirrors `SwitchInst`
/// (`Instructions.h`). The case list is mutable through the
/// [`Open`](crate::term_open_state::Open)-typestate handle's
/// `add_case` method (Doctrine D1). This method retains the layout loan
/// and publishes each case together with both reverse uses.
#[derive(Debug)]
pub(crate) struct SwitchInstData {
    pub(crate) cond: PublicationCell<ValueSlot>,
    pub(crate) default_bb: PublicationCell<ValueSlot>,
    /// Each entry is `(case_value_id, dest_bb_id)`. Mirrors the
    /// `(Constant, BB)` pairs in `SwitchInst::Case`.
    pub(crate) cases: PublicationStorage<Vec<(PublicationCell<ValueSlot>, ValueSlot)>>,
}

impl SwitchInstData {
    pub(crate) fn new(cond: ValueSlot, default_bb: ValueSlot) -> Self {
        Self {
            cond: PublicationCell::new(cond),
            default_bb: PublicationCell::new(default_bb),
            cases: PublicationStorage::new(Vec::new()),
        }
    }
}
impl Clone for SwitchInstData {
    fn clone(&self) -> Self {
        Self {
            cond: PublicationCell::new(self.cond.get()),
            default_bb: PublicationCell::new(self.default_bb.get()),
            cases: PublicationStorage::new(
                self.cases
                    .borrow()
                    .iter()
                    .map(|(v, b)| (PublicationCell::new(v.get()), *b))
                    .collect(),
            ),
        }
    }
}
impl PartialEq for SwitchInstData {
    fn eq(&self, other: &Self) -> bool {
        if self.cond.get() != other.cond.get() || self.default_bb.get() != other.default_bb.get() {
            return false;
        }
        let a = self.cases.borrow();
        let b = other.cases.borrow();
        a.len() == b.len()
            && a.iter()
                .zip(b.iter())
                .all(|((va, ba), (vb, bbid))| va.get() == vb.get() && ba == bbid)
    }
}
impl Eq for SwitchInstData {}
impl core::hash::Hash for SwitchInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.cond.get().hash(h);
        self.default_bb.get().hash(h);
        for (v, b) in self.cases.borrow().iter() {
            v.get().hash(h);
            b.hash(h);
        }
    }
}

/// Storage payload for `indirectbr`. Mirrors `IndirectBrInst`
/// (`Instructions.h`). Destinations are mutable through the
/// [`Open`](crate::term_open_state::Open)-typestate handle's
/// `add_destination` method.
#[derive(Debug)]
pub(crate) struct IndirectBrInstData {
    pub(crate) addr: PublicationCell<ValueSlot>,
    pub(crate) destinations: PublicationStorage<Vec<ValueSlot>>,
}

impl IndirectBrInstData {
    pub(crate) fn new(addr: ValueSlot) -> Self {
        Self {
            addr: PublicationCell::new(addr),
            destinations: PublicationStorage::new(Vec::new()),
        }
    }
}
impl Clone for IndirectBrInstData {
    fn clone(&self) -> Self {
        Self {
            addr: PublicationCell::new(self.addr.get()),
            destinations: PublicationStorage::new(self.destinations.borrow().clone()),
        }
    }
}
impl PartialEq for IndirectBrInstData {
    fn eq(&self, other: &Self) -> bool {
        self.addr.get() == other.addr.get()
            && *self.destinations.borrow() == *other.destinations.borrow()
    }
}
impl Eq for IndirectBrInstData {}
impl core::hash::Hash for IndirectBrInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.addr.get().hash(h);
        for d in self.destinations.borrow().iter() {
            d.hash(h);
        }
    }
}

// --------------------------------------------------------------------------
// EH-call terminators: invoke / callbr
// --------------------------------------------------------------------------

/// Storage payload for `invoke`. Mirrors `InvokeInst`
/// (`Instructions.h`). Layout reuses the call-site shape from
/// [`CallInstData`] plus the normal/unwind destination block ids.
#[derive(Debug)]
pub(crate) struct InvokeInstData {
    pub(crate) callee: PublicationCell<ValueSlot>,
    pub(crate) fn_ty: crate::r#type::TypeSlot,
    pub(crate) args: Box<[PublicationCell<ValueSlot>]>,
    pub(crate) calling_conv: crate::CallingConv,
    pub(crate) normal_dest: PublicationCell<ValueSlot>,
    pub(crate) unwind_dest: PublicationCell<ValueSlot>,
    /// A guarded slot for `CallBase::setAttributes`, as on [`CallInstData`].
    pub(crate) attrs: crate::publication_cell::PublicationCell<CallAttributesSlot>,
    pub(crate) operand_bundles: Box<[OperandBundleData]>,
}

impl Clone for InvokeInstData {
    fn clone(&self) -> Self {
        Self {
            callee: PublicationCell::new(self.callee.get()),
            fn_ty: self.fn_ty,
            args: self
                .args
                .iter()
                .map(|c| PublicationCell::new(c.get()))
                .collect(),
            calling_conv: self.calling_conv,
            normal_dest: PublicationCell::new(self.normal_dest.get()),
            unwind_dest: PublicationCell::new(self.unwind_dest.get()),
            attrs: crate::publication_cell::PublicationCell::new(self.attrs.get()),
            operand_bundles: self.operand_bundles.clone(),
        }
    }
}
impl PartialEq for InvokeInstData {
    fn eq(&self, other: &Self) -> bool {
        if self.callee.get() != other.callee.get()
            || self.fn_ty != other.fn_ty
            || self.calling_conv != other.calling_conv
            || self.normal_dest.get() != other.normal_dest.get()
            || self.unwind_dest.get() != other.unwind_dest.get()
            || self.attrs.get() != other.attrs.get()
            || self.operand_bundles != other.operand_bundles
            || self.args.len() != other.args.len()
        {
            return false;
        }
        self.args
            .iter()
            .zip(other.args.iter())
            .all(|(a, b)| a.get() == b.get())
    }
}
impl Eq for InvokeInstData {}
impl core::hash::Hash for InvokeInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.callee.get().hash(h);
        self.fn_ty.hash(h);
        for arg in self.args.iter() {
            arg.get().hash(h);
        }
        self.calling_conv.hash(h);
        self.normal_dest.get().hash(h);
        self.unwind_dest.get().hash(h);
        self.attrs.get().hash(h);
        self.operand_bundles.hash(h);
    }
}

/// Storage payload for `callbr`. Mirrors `CallBrInst`
/// (`Instructions.h`). The default destination is the fallthrough
/// block; the indirect destinations are the asm-listed labels.
#[derive(Debug)]
pub(crate) struct CallBrInstData {
    pub(crate) callee: PublicationCell<ValueSlot>,
    pub(crate) fn_ty: crate::r#type::TypeSlot,
    pub(crate) args: Box<[PublicationCell<ValueSlot>]>,
    pub(crate) calling_conv: crate::CallingConv,
    pub(crate) default_dest: PublicationCell<ValueSlot>,
    pub(crate) indirect_dests: Box<[PublicationCell<ValueSlot>]>,
    /// A guarded slot for `CallBase::setAttributes`, as on [`CallInstData`].
    pub(crate) attrs: crate::publication_cell::PublicationCell<CallAttributesSlot>,
    pub(crate) operand_bundles: Box<[OperandBundleData]>,
}

impl Clone for CallBrInstData {
    fn clone(&self) -> Self {
        Self {
            callee: PublicationCell::new(self.callee.get()),
            fn_ty: self.fn_ty,
            args: self
                .args
                .iter()
                .map(|c| PublicationCell::new(c.get()))
                .collect(),
            calling_conv: self.calling_conv,
            default_dest: PublicationCell::new(self.default_dest.get()),
            indirect_dests: self
                .indirect_dests
                .iter()
                .map(|c| PublicationCell::new(c.get()))
                .collect(),
            attrs: crate::publication_cell::PublicationCell::new(self.attrs.get()),
            operand_bundles: self.operand_bundles.clone(),
        }
    }
}
impl PartialEq for CallBrInstData {
    fn eq(&self, other: &Self) -> bool {
        if self.callee.get() != other.callee.get()
            || self.fn_ty != other.fn_ty
            || self.calling_conv != other.calling_conv
            || self.default_dest.get() != other.default_dest.get()
            || self.attrs.get() != other.attrs.get()
            || self.operand_bundles != other.operand_bundles
            || self.args.len() != other.args.len()
            || self.indirect_dests.len() != other.indirect_dests.len()
        {
            return false;
        }
        self.args
            .iter()
            .zip(other.args.iter())
            .all(|(a, b)| a.get() == b.get())
            && self
                .indirect_dests
                .iter()
                .zip(other.indirect_dests.iter())
                .all(|(a, b)| a.get() == b.get())
    }
}
impl Eq for CallBrInstData {}
impl core::hash::Hash for CallBrInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.callee.get().hash(h);
        self.fn_ty.hash(h);
        for arg in self.args.iter() {
            arg.get().hash(h);
        }
        self.calling_conv.hash(h);
        self.default_dest.get().hash(h);
        for d in self.indirect_dests.iter() {
            d.get().hash(h);
        }
        self.attrs.get().hash(h);
        self.operand_bundles.hash(h);
    }
}

// --------------------------------------------------------------------------
// EH-data: landingpad / resume
// --------------------------------------------------------------------------

/// One clause of a `landingpad`. Mirrors `LandingPadInst::ClauseType`
/// in `Instructions.h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LandingPadClauseKind {
    /// `catch <ty> <val>` --- a typeinfo. Mirrors
    /// `LandingPadInst::ClauseType::Catch`.
    Catch,
    /// `filter <ty> <val>` --- an array constant of typeinfos.
    /// Mirrors `LandingPadInst::ClauseType::Filter`.
    Filter,
}

/// Storage payload for `landingpad`. Mirrors `LandingPadInst`
/// (`Instructions.h`).
///
/// The result type lives in the host `ValueData::ty`. The clause list
/// is mutable through the [`crate::term_open_state::Open`]-typestate
/// handle's `add_catch_clause` / `add_filter_clause` methods.
#[derive(Debug)]
pub(crate) struct LandingPadInstData {
    pub(crate) cleanup: PublicationCell<bool>,
    pub(crate) clauses: PublicationStorage<Vec<(LandingPadClauseKind, PublicationCell<ValueSlot>)>>,
}

impl LandingPadInstData {
    pub(crate) fn new(cleanup: bool) -> Self {
        Self {
            cleanup: PublicationCell::new(cleanup),
            clauses: PublicationStorage::new(Vec::new()),
        }
    }
}
impl Clone for LandingPadInstData {
    fn clone(&self) -> Self {
        Self {
            cleanup: PublicationCell::new(self.cleanup.get()),
            clauses: PublicationStorage::new(
                self.clauses
                    .borrow()
                    .iter()
                    .map(|(k, c)| (*k, PublicationCell::new(c.get())))
                    .collect(),
            ),
        }
    }
}
impl PartialEq for LandingPadInstData {
    fn eq(&self, other: &Self) -> bool {
        if self.cleanup.get() != other.cleanup.get() {
            return false;
        }
        let a = self.clauses.borrow();
        let b = other.clauses.borrow();
        a.len() == b.len()
            && a.iter()
                .zip(b.iter())
                .all(|((ka, ca), (kb, cb))| ka == kb && ca.get() == cb.get())
    }
}
impl Eq for LandingPadInstData {}
impl core::hash::Hash for LandingPadInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.cleanup.get().hash(h);
        for (k, c) in self.clauses.borrow().iter() {
            k.hash(h);
            c.get().hash(h);
        }
    }
}

/// Storage payload for `resume`. Mirrors `ResumeInst`
/// (`Instructions.h`). Single SSA operand; no successors; terminator.
#[derive(Debug)]
pub(crate) struct ResumeInstData {
    pub(crate) value: PublicationCell<ValueSlot>,
}

impl ResumeInstData {
    pub(crate) fn new(value: ValueSlot) -> Self {
        Self {
            value: PublicationCell::new(value),
        }
    }
}
impl Clone for ResumeInstData {
    fn clone(&self) -> Self {
        Self {
            value: PublicationCell::new(self.value.get()),
        }
    }
}
impl PartialEq for ResumeInstData {
    fn eq(&self, other: &Self) -> bool {
        self.value.get() == other.value.get()
    }
}
impl Eq for ResumeInstData {}
impl core::hash::Hash for ResumeInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.value.get().hash(h);
    }
}

// --------------------------------------------------------------------------
// Funclet ops: cleanuppad / cleanupret / catchpad / catchret / catchswitch
// --------------------------------------------------------------------------

/// Storage payload for `cleanuppad`. Mirrors `CleanupPadInst`
/// (`Instructions.h`). The result is a `token`-typed value.
#[derive(Debug)]
pub(crate) struct CleanupPadInstData {
    pub(crate) parent_pad: PublicationCell<Option<ValueSlot>>,
    pub(crate) args: Box<[PublicationCell<ValueSlot>]>,
}

impl CleanupPadInstData {
    pub(crate) fn new<Args>(parent_pad: Option<ValueSlot>, args: Args) -> Self
    where
        Args: IntoIterator<Item = ValueSlot>,
    {
        Self {
            parent_pad: PublicationCell::new(parent_pad),
            args: args.into_iter().map(PublicationCell::new).collect(),
        }
    }
}
impl Clone for CleanupPadInstData {
    fn clone(&self) -> Self {
        Self {
            parent_pad: PublicationCell::new(self.parent_pad.get()),
            args: self
                .args
                .iter()
                .map(|c| PublicationCell::new(c.get()))
                .collect(),
        }
    }
}
impl PartialEq for CleanupPadInstData {
    fn eq(&self, other: &Self) -> bool {
        if self.parent_pad.get() != other.parent_pad.get() || self.args.len() != other.args.len() {
            return false;
        }
        self.args
            .iter()
            .zip(other.args.iter())
            .all(|(a, b)| a.get() == b.get())
    }
}
impl Eq for CleanupPadInstData {}
impl core::hash::Hash for CleanupPadInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.parent_pad.get().hash(h);
        for arg in self.args.iter() {
            arg.get().hash(h);
        }
    }
}

/// Storage payload for `catchpad`. Mirrors `CatchPadInst`
/// (`Instructions.h`). Same shape as [`CleanupPadInstData`] but the
/// parent must be a `catchswitch` (verifier rule).
#[derive(Debug)]
pub(crate) struct CatchPadInstData {
    pub(crate) parent_pad: PublicationCell<Option<ValueSlot>>,
    pub(crate) args: Box<[PublicationCell<ValueSlot>]>,
}

impl CatchPadInstData {
    pub(crate) fn new<Args>(parent_pad: Option<ValueSlot>, args: Args) -> Self
    where
        Args: IntoIterator<Item = ValueSlot>,
    {
        Self {
            parent_pad: PublicationCell::new(parent_pad),
            args: args.into_iter().map(PublicationCell::new).collect(),
        }
    }
}
impl Clone for CatchPadInstData {
    fn clone(&self) -> Self {
        Self {
            parent_pad: PublicationCell::new(self.parent_pad.get()),
            args: self
                .args
                .iter()
                .map(|c| PublicationCell::new(c.get()))
                .collect(),
        }
    }
}
impl PartialEq for CatchPadInstData {
    fn eq(&self, other: &Self) -> bool {
        if self.parent_pad.get() != other.parent_pad.get() || self.args.len() != other.args.len() {
            return false;
        }
        self.args
            .iter()
            .zip(other.args.iter())
            .all(|(a, b)| a.get() == b.get())
    }
}
impl Eq for CatchPadInstData {}
impl core::hash::Hash for CatchPadInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.parent_pad.get().hash(h);
        for arg in self.args.iter() {
            arg.get().hash(h);
        }
    }
}

/// Storage payload for `catchret`. Mirrors `CatchReturnInst`
/// (`Instructions.h`).
#[derive(Debug, Clone)]
pub(crate) struct CatchReturnInstData {
    pub(crate) catch_pad: PublicationCell<ValueSlot>,
    /// Retargeted by `Instruction::replaceSuccessorWith` under the CFG edit.
    pub(crate) target_bb: PublicationCell<ValueSlot>,
}

impl CatchReturnInstData {
    pub(crate) fn new(catch_pad: ValueSlot, target_bb: ValueSlot) -> Self {
        Self {
            catch_pad: PublicationCell::new(catch_pad),
            target_bb: PublicationCell::new(target_bb),
        }
    }
}
impl PartialEq for CatchReturnInstData {
    fn eq(&self, other: &Self) -> bool {
        self.catch_pad.get() == other.catch_pad.get()
            && self.target_bb.get() == other.target_bb.get()
    }
}
impl Eq for CatchReturnInstData {}
impl core::hash::Hash for CatchReturnInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.catch_pad.get().hash(h);
        self.target_bb.get().hash(h);
    }
}

/// Storage payload for `cleanupret`. Mirrors `CleanupReturnInst`
/// (`Instructions.h`). `unwind_dest = None` represents `unwind to
/// caller`; `Some(bb_id)` is `unwind label %bb`.
#[derive(Debug, Clone)]
pub(crate) struct CleanupReturnInstData {
    pub(crate) cleanup_pad: PublicationCell<ValueSlot>,
    /// Retargeted by `Instruction::replaceSuccessorWith` under the CFG edit.
    pub(crate) unwind_dest: PublicationCell<Option<ValueSlot>>,
}

impl CleanupReturnInstData {
    pub(crate) fn new(cleanup_pad: ValueSlot, unwind_dest: Option<ValueSlot>) -> Self {
        Self {
            cleanup_pad: PublicationCell::new(cleanup_pad),
            unwind_dest: PublicationCell::new(unwind_dest),
        }
    }
}
impl PartialEq for CleanupReturnInstData {
    fn eq(&self, other: &Self) -> bool {
        self.cleanup_pad.get() == other.cleanup_pad.get()
            && self.unwind_dest.get() == other.unwind_dest.get()
    }
}
impl Eq for CleanupReturnInstData {}
impl core::hash::Hash for CleanupReturnInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.cleanup_pad.get().hash(h);
        self.unwind_dest.get().hash(h);
    }
}

/// Storage payload for `catchswitch`. Mirrors `CatchSwitchInst`
/// (`Instructions.h`). Variable-arity (handlers).
#[derive(Debug)]
pub(crate) struct CatchSwitchInstData {
    pub(crate) parent_pad: PublicationCell<Option<ValueSlot>>,
    pub(crate) unwind_dest: PublicationCell<Option<ValueSlot>>,
    pub(crate) handlers: PublicationStorage<Vec<ValueSlot>>,
}

impl CatchSwitchInstData {
    pub(crate) fn new(parent_pad: Option<ValueSlot>, unwind_dest: Option<ValueSlot>) -> Self {
        Self {
            parent_pad: PublicationCell::new(parent_pad),
            unwind_dest: PublicationCell::new(unwind_dest),
            handlers: PublicationStorage::new(Vec::new()),
        }
    }
}
impl Clone for CatchSwitchInstData {
    fn clone(&self) -> Self {
        Self {
            parent_pad: PublicationCell::new(self.parent_pad.get()),
            unwind_dest: PublicationCell::new(self.unwind_dest.get()),
            handlers: PublicationStorage::new(self.handlers.borrow().clone()),
        }
    }
}
impl PartialEq for CatchSwitchInstData {
    fn eq(&self, other: &Self) -> bool {
        self.parent_pad.get() == other.parent_pad.get()
            && self.unwind_dest.get() == other.unwind_dest.get()
            && *self.handlers.borrow() == *other.handlers.borrow()
    }
}
impl Eq for CatchSwitchInstData {}
impl core::hash::Hash for CatchSwitchInstData {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.parent_pad.get().hash(h);
        self.unwind_dest.get().hash(h);
        for h_id in self.handlers.borrow().iter() {
            h_id.hash(h);
        }
    }
}

/// Bundled configuration for [`crate::IrBuilder::atomic_cmpxchg`].
/// Mirrors the per-instruction state stored on `AtomicCmpXchgInst`
/// (orderings + scope + flags + alignment).
#[derive(Debug, Clone)]
pub struct AtomicCmpXchgConfig {
    success_ordering: CmpXchgSuccessOrdering,
    failure_ordering: CmpXchgFailureOrdering,
    sync_scope: SyncScope,
    flags: CmpXchgFlags,
    align: MaybeAlign,
}

impl AtomicCmpXchgConfig {
    /// Configure compare-exchange with independent success and failure
    /// orderings.
    ///
    /// ```compile_fail,E0599
    /// use llvmkit_ir::{AtomicCmpXchgConfig, CmpXchgFailureOrdering, CmpXchgSuccessOrdering, SyncScope};
    /// let _ = AtomicCmpXchgConfig::new(
    ///     CmpXchgSuccessOrdering::AcquireRelease,
    ///     CmpXchgFailureOrdering::Release,
    ///     SyncScope::System,
    /// );
    /// ```
    pub fn new(
        success_ordering: CmpXchgSuccessOrdering,
        failure_ordering: CmpXchgFailureOrdering,
        sync_scope: SyncScope,
    ) -> Self {
        Self {
            success_ordering,
            failure_ordering,
            sync_scope,
            flags: CmpXchgFlags::new(),
            align: MaybeAlign::NONE,
        }
    }

    #[must_use]
    pub fn success_ordering(mut self, ordering: CmpXchgSuccessOrdering) -> Self {
        self.success_ordering = ordering;
        self
    }

    #[must_use]
    pub fn failure_ordering(mut self, ordering: CmpXchgFailureOrdering) -> Self {
        self.failure_ordering = ordering;
        self
    }

    #[must_use]
    pub fn sync_scope(mut self, sync_scope: SyncScope) -> Self {
        self.sync_scope = sync_scope;
        self
    }

    #[must_use]
    pub fn flags(mut self, flags: CmpXchgFlags) -> Self {
        self.flags = flags;
        self
    }

    #[must_use]
    pub fn weak(mut self) -> Self {
        self.flags = self.flags.weak();
        self
    }

    #[must_use]
    pub fn volatile(mut self) -> Self {
        self.flags = self.flags.volatile();
        self
    }

    #[must_use]
    pub fn align(mut self, align: MaybeAlign) -> Self {
        self.align = align;
        self
    }

    pub fn success_ordering_value(&self) -> CmpXchgSuccessOrdering {
        self.success_ordering
    }

    pub fn failure_ordering_value(&self) -> CmpXchgFailureOrdering {
        self.failure_ordering
    }

    pub fn sync_scope_value(&self) -> &SyncScope {
        &self.sync_scope
    }

    pub fn flags_value(&self) -> CmpXchgFlags {
        self.flags
    }

    pub fn align_value(&self) -> MaybeAlign {
        self.align
    }
}

/// Bundled configuration for [`crate::IrBuilder::atomicrmw`].
/// Mirrors the per-instruction state stored on `AtomicRMWInst`.
#[derive(Debug, Clone)]
pub struct AtomicRmwConfig {
    ordering: AtomicRmwOrdering,
    sync_scope: SyncScope,
    flags: AtomicRmwFlags,
    align: MaybeAlign,
}

impl AtomicRmwConfig {
    /// Configure an atomic read-modify-write.
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{AtomicOrdering, AtomicRmwConfig, SyncScope};
    /// let _ = AtomicRmwConfig::new(AtomicOrdering::Unordered, SyncScope::System);
    /// ```
    pub fn new(ordering: AtomicRmwOrdering, sync_scope: SyncScope) -> Self {
        Self {
            ordering,
            sync_scope,
            flags: AtomicRmwFlags::new(),
            align: MaybeAlign::NONE,
        }
    }

    #[must_use]
    pub fn ordering(mut self, ordering: AtomicRmwOrdering) -> Self {
        self.ordering = ordering;
        self
    }

    #[must_use]
    pub fn sync_scope(mut self, sync_scope: SyncScope) -> Self {
        self.sync_scope = sync_scope;
        self
    }

    #[must_use]
    pub fn flags(mut self, flags: AtomicRmwFlags) -> Self {
        self.flags = flags;
        self
    }

    #[must_use]
    pub fn volatile(mut self) -> Self {
        self.flags = self.flags.volatile();
        self
    }

    #[must_use]
    pub fn align(mut self, align: MaybeAlign) -> Self {
        self.align = align;
        self
    }

    pub fn ordering_value(&self) -> AtomicRmwOrdering {
        self.ordering
    }

    pub fn sync_scope_value(&self) -> &SyncScope {
        &self.sync_scope
    }

    pub fn flags_value(&self) -> AtomicRmwFlags {
        self.flags
    }

    pub fn align_value(&self) -> MaybeAlign {
        self.align
    }
}

/// llvmkit-specific. Exercise the exact arithmetic of
/// CallInst/InvokeInst/CallBrInst::ComputeNumOperands (Instructions.h)
/// and User::allocateFixedOperandUser (User.cpp) without large allocations.
#[test]
fn call_operand_limits_include_destinations_and_bundle_inputs() {
    use CallOperands::{Call, CallBr, Invoke};

    let max = (1 << 27) - 1;
    for (site, opcode, fixed) in [
        (Call, Opcode::Call, 1),
        (Invoke, Opcode::Invoke, 3),
        (CallBr { indirect: 0 }, Opcode::CallBr, 2),
        (CallBr { indirect: 5 }, Opcode::CallBr, 7),
    ] {
        let arguments = max - fixed;
        assert!(site.require_room(arguments, []).is_ok());
        assert!(site.require_room(arguments - 3, [0, 1, 2]).is_ok());
        for overflow in [
            site.require_room(arguments + 1, []),
            site.require_room(arguments - 3, [0, 1, 3]),
            site.require_room(usize::MAX, [1]),
            site.require_room(1, [usize::MAX]),
        ] {
            assert!(matches!(
                overflow,
                Err(crate::IrError::TooManyInstructionOperands { opcode: actual }) if actual == opcode
            ));
        }
    }
    assert!(CallBr { indirect: max - 2 }.require_room(0, []).is_ok());
    assert!(CallBr { indirect: max - 1 }.require_room(0, []).is_err());
    assert!(
        CallBr {
            indirect: usize::MAX
        }
        .require_room(1, [])
        .is_err()
    );

    // Empty bundles contribute descriptors even without operand uses.
    let last = (usize::try_from(u32::MAX).unwrap() - size_of::<usize>())
        / (size_of::<usize>() + 2 * size_of::<u32>());
    assert!(require_bundle_descriptors(last).is_ok());
    assert!(matches!(
        require_bundle_descriptors(last + 1),
        Err(crate::IrError::TooManyOperandBundles)
    ));
    assert!(require_bundle_descriptors(usize::MAX).is_err());
}
