//! Crate-wide error type.
//!
//! General construction and verification use [`IrResult`]. Narrow publication
//! errors convert into the same [`IrError`] variants for composition.
//!
//! Variants are added phase-by-phase as new failure modes appear. Where the
//! `B: ModuleBrand` type parameter catches a class of bugs at compile time
//! (e.g. mixing handles from two modules carrying *distinct* brand types),
//! the corresponding runtime variant is deliberately *not* present here.
//! The brand is a backstop, not a guarantee, for the rungs where it cannot
//! separate two modules — two modules sharing a brand type (`DynBrand`, or a
//! named brand reused after the first was dropped) fall back to the runtime
//! `ModuleId` tag, which is what [`IrError::ForeignValueId`] reports.

#![deny(missing_docs)]

use core::fmt;
use std::io::ErrorKind;

use crate::addr_space::AddressSpace;
use crate::analysis::memory_ssa::MemorySsaViolation;
use crate::constant::ConstantExprOpcode;
use crate::instr_types::{CastOpcode, Opcode, OperandBundleTag};
use crate::passes::pass_pipeline::PipelineNestingBound;
use crate::passes::pipeline_diagnostic::{PassLayer, PipelineEntryKind, UnmodeledPassManager};

/// Whether a failure indicates a bug in llvmkit.
///
/// The distinction is upstream's. `llvm/include/llvm/Support/ErrorHandling.h`
/// deprecated `report_fatal_error`'s `gen_crash_diag` boolean in favour of two
/// named entry points, and their contracts define these two answers:
/// `reportFatalInternalError` "will produce a crash trace and *will* ask users
/// to report an LLVM bug"; `reportFatalUsageError` "will *not*".
///
/// Two variants, not three, deliberately. Upstream's usage-error class folds
/// invalid inputs, environment conditions outside its control, and
/// unimplemented functionality into one; splitting them here would invent a
/// taxonomy upstream does not have (D11), and the finer distinction is already
/// carried by the variant's own identity — [`IrError::InvalidIntegerWidth`] is
/// a bound, [`IrError::TypeIdentityMismatch`] is a mistake, and a caller reads
/// which one it got. Cranelift, D10's model, carries no blame axis at all and
/// documents the distinction per variant instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Blame {
    /// llvmkit failed to maintain something it promised. The caller cannot fix
    /// it; it is a bug report. Ports `reportFatalInternalError`'s contract.
    LlvmkitInvariant,
    /// Not a bug in llvmkit: an invalid argument, a bound imposed by LLVM or
    /// the host, or functionality llvmkit does not implement. Ports
    /// `reportFatalUsageError`'s contract, including its explicit folding of
    /// those three into one class.
    UsageError,
}

/// Human-readable label for a [`Type`](crate::Type) kind, embedded in
/// diagnostics that don't want to carry a borrowed type handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeKindLabel {
    /// The `void` type.
    Void,
    /// The 16-bit IEEE half-precision float (`half`).
    Half,
    /// The 16-bit brain-float (`bfloat`).
    Bfloat,
    /// The 32-bit IEEE single-precision float (`float`).
    Float,
    /// The 64-bit IEEE double-precision float (`double`).
    Double,
    /// The 80-bit x87 extended-precision float (`x86_fp80`).
    X86Fp80,
    /// The 128-bit IEEE quad-precision float (`fp128`).
    Fp128,
    /// The 128-bit PowerPC double-double float (`ppc_fp128`).
    PpcFp128,
    /// A basic-block `label` type.
    Label,
    /// The `metadata` type.
    Metadata,
    /// The `token` type.
    Token,
    /// The x86 AMX tile type (`x86_amx`).
    X86Amx,
    /// The WebAssembly exception-reference type (`exnref`).
    WasmExnRef,
    /// An arbitrary-width integer type (`iN`).
    Integer,
    /// A function type.
    Function,
    /// A pointer type.
    Pointer,
    /// A struct type.
    Struct,
    /// An array type.
    Array,
    /// A fixed-length vector type.
    FixedVector,
    /// A scalable vector type (`<vscale x N x T>`).
    ScalableVector,
    /// A target extension type (`target("...")`).
    TargetExt,
}

impl fmt::Display for TypeKindLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Lowercase forms match LLVM's IR textual syntax where applicable.
        let s = match self {
            TypeKindLabel::Void => "void",
            TypeKindLabel::Half => "half",
            TypeKindLabel::Bfloat => "bfloat",
            TypeKindLabel::Float => "float",
            TypeKindLabel::Double => "double",
            TypeKindLabel::X86Fp80 => "x86_fp80",
            TypeKindLabel::Fp128 => "fp128",
            TypeKindLabel::PpcFp128 => "ppc_fp128",
            TypeKindLabel::Label => "label",
            TypeKindLabel::Metadata => "metadata",
            TypeKindLabel::Token => "token",
            TypeKindLabel::X86Amx => "x86_amx",
            TypeKindLabel::WasmExnRef => "exnref",
            TypeKindLabel::Integer => "integer",
            TypeKindLabel::Function => "function",
            TypeKindLabel::Pointer => "pointer",
            TypeKindLabel::Struct => "struct",
            TypeKindLabel::Array => "array",
            TypeKindLabel::FixedVector => "fixed-vector",
            TypeKindLabel::ScalableVector => "scalable-vector",
            TypeKindLabel::TargetExt => "target-ext",
        };
        f.write_str(s)
    }
}

/// Where a component type sits in the type being built — the position an
/// [`IrError::InvalidTypeComponent`] names.
///
/// Positions for LLVM type components use `LLParser`'s diagnostic wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypePosition {
    /// The physical type selected for an opaque-pointer access schema.
    AccessSchema,
    /// A vector's element: `VectorType::isValidElementType`.
    VectorElement,
    /// An array's element: `ArrayType::isValidElementType`.
    ArrayElement,
    /// A struct's element: `StructType::isValidElementType`.
    StructElement {
        /// The element's position in the body.
        index: usize,
    },
    /// A typed pointer's pointee: `TypedPointerType::isValidElementType`
    /// (the same body as `PointerType::isValidElementType`).
    PointerElement,
    /// A function type's result: `FunctionType::isValidReturnType`.
    FunctionReturn,
    /// A function type's parameter: `FunctionType::isValidArgumentType`.
    FunctionParameter {
        /// The parameter's position.
        index: usize,
    },
}

impl fmt::Display for TypePosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TypePosition::AccessSchema => f.write_str("invalid access schema type"),
            TypePosition::VectorElement => f.write_str("invalid vector element type"),
            TypePosition::ArrayElement => f.write_str("invalid array element type"),
            TypePosition::StructElement { index } => {
                write!(f, "invalid element type for struct (element {index})")
            }
            TypePosition::PointerElement => f.write_str("pointer to this type is invalid"),
            TypePosition::FunctionReturn => f.write_str("invalid function return type"),
            TypePosition::FunctionParameter { index } => {
                write!(f, "invalid type for function argument (parameter {index})")
            }
        }
    }
}

/// A target type rule `TargetExtType::checkParams` (`lib/IR/Type.cpp`)
/// enforces on the parameter counts of a named target type. `Display` is
/// upstream's message, verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetExtParameterRule {
    /// `aarch64.svcount` takes no parameters.
    Aarch64Svcount,
    /// `riscv.vector.tuple` takes one type parameter and one integer parameter.
    RiscvVectorTuple,
    /// `amdgcn.named.barrier` takes no type parameters and one integer parameter.
    AmdgcnNamedBarrier,
}

impl TargetExtParameterRule {
    /// The rule `name` breaks with these parameter counts, if any — the
    /// branches of `TargetExtType::checkParams`, in its order.
    pub(crate) fn broken_by(name: &str, types: usize, ints: usize) -> Option<Self> {
        match (name, types, ints) {
            ("aarch64.svcount", types, ints) if types != 0 || ints != 0 => {
                Some(Self::Aarch64Svcount)
            }
            ("riscv.vector.tuple", types, ints) if types != 1 || ints != 1 => {
                Some(Self::RiscvVectorTuple)
            }
            ("amdgcn.named.barrier", types, ints) if types != 0 || ints != 1 => {
                Some(Self::AmdgcnNamedBarrier)
            }
            _ => None,
        }
    }
}

impl fmt::Display for TargetExtParameterRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Aarch64Svcount => {
                "target extension type aarch64.svcount should have no parameters"
            }
            Self::RiscvVectorTuple => {
                "target extension type riscv.vector.tuple should have one type parameter and one \
                 integer parameter"
            }
            Self::AmdgcnNamedBarrier => {
                "target extension type amdgcn.named.barrier should have no type parameters and \
                 one integer parameter"
            }
        })
    }
}

/// A type's kind together with its printed form, captured where a diagnostic
/// is raised.
///
/// [`TypeKindLabel`] alone cannot separate two types of the same kind: every
/// struct labels `struct`, every array `array`. A diagnostic comparing two
/// *runtime* types and reporting only their labels can therefore render
/// "expected struct, got struct", which names no fact about either operand.
/// This carries the spelling as well, so the two sides differ in the rendered
/// text exactly when the types differ.
///
/// Both halves earn their place: `spelling` is what a reader needs,
/// `kind` is what a consumer branches on without parsing text.
///
/// **The fields are private**, unlike every other error payload in this crate.
/// They are a projection of one [`Type`](crate::Type), not two independent
/// facts, so a public pair would make `RenderedType { kind: Integer, spelling:
/// "float" }` writable — a representable state that no `Type` can produce, and
/// the same disease the variants using this type exist to cure.
/// [`Type::rendered`](crate::Type::rendered) is the public constructor;
/// [`kind`](Self::kind) and [`spelling`](Self::spelling) read it back. A
/// schema's type is rendered from its name alone (`of_named_struct`), so a
/// check can name the type it wanted without creating it.
///
/// llvmkit-specific: upstream passes a `Type *` into its `Twine` and prints it
/// at render time, which needs the context llvmkit's errors deliberately do
/// not borrow, so there is nothing to port — only the same information,
/// captured eagerly.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RenderedType {
    kind: TypeKindLabel,
    spelling: Box<str>,
}

impl RenderedType {
    /// Captures a type's kind and spelling. Crate-internal so that no caller
    /// outside llvmkit can write a disagreeing pair.
    pub(crate) fn new(kind: TypeKindLabel, spelling: Box<str>) -> Self {
        Self { kind, spelling }
    }

    /// What [`Type::rendered`](crate::Type::rendered) answers for the
    /// identified struct `%name`, with no such struct in hand.
    pub(crate) fn of_named_struct(name: &str) -> Self {
        Self::new(
            TypeKindLabel::Struct,
            crate::asm_writer::struct_name_spelling(name).into_boxed_str(),
        )
    }

    /// The type's kind — branch on this rather than on the spelling.
    pub fn kind(&self) -> TypeKindLabel {
        self.kind
    }

    /// The type's printed form, as `Display for Type` renders it.
    pub fn spelling(&self) -> &str {
        &self.spelling
    }
}

impl fmt::Display for RenderedType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.spelling)
    }
}

/// Human-readable label for a [`Value`](crate::Value)'s category, embedded
/// in diagnostics that don't want to carry a borrowed value handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueCategoryLabel {
    /// A constant value.
    Constant,
    /// A function argument.
    Argument,
    /// A basic block referenced as a value.
    BasicBlock,
    /// A function value.
    Function,
    /// An instruction result.
    Instruction,
    /// A global variable.
    GlobalVariable,
    /// A global alias.
    GlobalAlias,
    /// A global indirect function (`ifunc`).
    GlobalIfunc,
    /// Metadata wrapped as a value.
    MetadataAsValue,
    /// An inline-assembly value.
    InlineAsm,
}

impl fmt::Display for ValueCategoryLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            ValueCategoryLabel::Constant => "constant",
            ValueCategoryLabel::Argument => "argument",
            ValueCategoryLabel::BasicBlock => "basic-block",
            ValueCategoryLabel::Function => "function",
            ValueCategoryLabel::Instruction => "instruction",
            ValueCategoryLabel::GlobalVariable => "global-variable",
            ValueCategoryLabel::GlobalAlias => "global-alias",
            ValueCategoryLabel::GlobalIfunc => "global-ifunc",
            ValueCategoryLabel::MetadataAsValue => "metadata-as-value",
            ValueCategoryLabel::InlineAsm => "inline-asm",
        };
        f.write_str(s)
    }
}

/// Why [`IrError::InvalidValueName`] refused a name: which assertion of
/// `Value::setNameImpl` (`lib/IR/Value.cpp`) the request breaks, in the order
/// upstream checks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvalidValueNameReason {
    /// The name contains a NUL byte: `assert(!NameRef.contains(0) && "Null
    /// bytes are not allowed in names")`. Printed, such a name is a quoted
    /// `"\00"` escape that `LLLexer` refuses to read back.
    ContainsNul,
    /// The value's type is `void`: `assert(!getType()->isVoidTy() && "Cannot
    /// assign a name to void values!")`.
    VoidValue,
    /// The value is an inline-assembly value, which no symbol table holds:
    /// `getSymTab` reaches its last arm and asserts `isa<Constant>(V) &&
    /// "Unknown value type!"` — `InlineAsm` is a `Value`, not a `Constant`.
    InlineAsm,
    /// The value is metadata wrapped as a value, which no symbol table holds:
    /// the same `getSymTab` assertion — `MetadataAsValue` is a `Value`, not a
    /// `Constant`.
    MetadataAsValue,
}

impl fmt::Display for InvalidValueNameReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            InvalidValueNameReason::ContainsNul => "null bytes are not allowed in names",
            InvalidValueNameReason::VoidValue => "cannot assign a name to void values",
            InvalidValueNameReason::InlineAsm => "cannot assign a name to an inline-asm value",
            InvalidValueNameReason::MetadataAsValue => {
                "cannot assign a name to a metadata-as-value value"
            }
        })
    }
}

/// Categorical discriminator over the verifier-rule set.
///
/// One variant per rule the verifier can enforce. Tests pattern-match
/// on this enum to assert which invariant fired without coupling to the
/// human-readable diagnostic message. The enum is exhaustive, so a new rule
/// is a breaking change every un-updated `match` reports.
///
/// Each variant cites its `Verifier::visit*` C++ method in
/// `llvm/lib/IR/Verifier.cpp`.
///
/// # Where upstream's text lives
///
/// This enum's [`Display`](core::fmt::Display) is llvmkit's own label for the
/// invariant, deliberately: it is the *category*, and several variants stand
/// for several of upstream's `Check`s. Upstream's `Check` literal — the string
/// a `llvm/test/Verifier/*.ll` `CHECK` line matches — is carried verbatim in
/// [`IrError::VerifierFailure`]'s `message`, at the head of the string, with
/// llvmkit's extra detail appended in parentheses. A rule with no upstream
/// `Check` to reproduce (`AtomicRmwOperandTypeMismatch`'s result-type arm,
/// the `cmpxchg` orderings, …) says so in a comment at the check site in
/// `verifier.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VerifierRule {
    /// Binary operator: LHS and RHS operand types differ.
    /// Mirrors `Verifier::visitBinaryOperator`.
    BinaryOperandsTypeMismatch,
    /// Binary operator's result type does not match its operand type.
    /// Mirrors `Verifier::visitBinaryOperator`.
    BinaryResultTypeMismatch,
    /// Integer arithmetic / shift / logical opcode given a non-integer
    /// operand. Mirrors `Verifier::visitBinaryOperator`.
    IntegerOpNonIntegerOperand,
    /// Floating-point arithmetic opcode given a non-float operand.
    /// Mirrors `Verifier::visitBinaryOperator`.
    FloatOpNonFloatOperand,
    /// `icmp` operands have different types or are not integer/pointer.
    /// Mirrors `Verifier::visitICmpInst`.
    IcmpOperandTypeMismatch,
    /// `fcmp` operands have different types or are not floating-point.
    /// Mirrors `Verifier::visitFCmpInst`.
    FcmpOperandTypeMismatch,
    /// `ret` operand type does not match the function's declared
    /// return type. Mirrors `Verifier::visitReturnInst`.
    ReturnTypeMismatch,
    /// Conditional `br` was given a non-`i1` condition operand.
    /// Mirrors `Verifier::visitBranchInst`.
    BranchConditionNotI1,
    /// A function's entry block has a predecessor.
    /// Mirrors `Verifier::visitFunction`.
    EntryBlockHasPredecessors,
    /// A basic block has no terminator at all.
    /// Mirrors `Verifier::visitBasicBlock`.
    MissingTerminator,
    /// A basic block has more than one terminator, or a terminator
    /// that is not the last instruction.
    /// Mirrors `Verifier::visitInstruction` ("It is not the terminator
    /// of its parent").
    MisplacedTerminator,
    /// `phi` appears after a non-phi instruction within the same
    /// block. Mirrors `Verifier::visitPHINode` ("PHI nodes not grouped
    /// at top of block").
    PhiNotAtTop,
    /// `phi` references a predecessor block that is not actually a
    /// CFG predecessor of the phi's block, or omits a real predecessor.
    /// Mirrors `Verifier::visitPHINode`.
    PhiPredecessorMismatch,
    /// `phi` incoming-value type differs from the phi's result type.
    /// Mirrors `Verifier::visitPHINode`.
    PhiIncomingTypeMismatch,
    /// `phi` has duplicate entries from the same predecessor with
    /// differing values. Mirrors `Verifier::visitPHINode`
    /// ("PHI node has multiple entries for the same basic block with
    /// different incoming values").
    AmbiguousPhi,
    /// `phi` result type is not a valid first-class *data* type. Accepted: int,
    /// float, pointer (the opaque `ptr` **and** the legacy typed `i32*`), vector,
    /// array, and non-opaque struct — the exact set the `.ll` parser's
    /// `parse_phi` accepts, so parser and verifier cannot drift.
    ///
    /// **Stricter than upstream.** `Verifier::visitPHINode` spells out only "PHI
    /// nodes cannot have token type"; llvmkit additionally rejects `label`,
    /// `metadata`, `x86_amx`, target-extension types, opaque structs, `void`, and
    /// function types as phi results. All but `void`/function are
    /// `Type::is_first_class`, so that predicate alone is *not* a sufficient
    /// gate — hence the explicit enumeration. Defense in depth: the rule holds
    /// regardless of construction path, not just for parsed IR.
    PhiInvalidResultType,
    /// `call` callee is not a function-typed value.
    /// Mirrors `Verifier::visitCallBase`.
    CallNonFunction,
    /// `call` argument count differs from the callee signature's
    /// parameter count (and the callee is not vararg).
    /// Mirrors `Verifier::visitCallBase`.
    CallArgCountMismatch,
    /// `call` argument type differs from the callee signature's
    /// parameter type at the same slot.
    /// Mirrors `Verifier::visitCallBase`.
    CallArgTypeMismatch,
    /// A call site carries two operand bundles with an at-most-once tag.
    /// Mirrors the nine `Multiple … operand bundles` `Check`s of
    /// `Verifier::visitCallBase`'s operand-bundle loop.
    CallDuplicateOperandBundle,
    /// An operand bundle whose tag fixes its arity carries the wrong number of
    /// operands. Mirrors the `Expected exactly one …` / `Expected exactly two
    /// …` `Check`s of `Verifier::visitCallBase`'s operand-bundle loop.
    CallOperandBundleOperandCount,
    /// A `"funclet"` bundle operand is not a `catchpad` / `cleanuppad`.
    /// Mirrors `Verifier::visitCallBase` ("Funclet bundle operands should
    /// correspond to a FuncletPadInst").
    CallFuncletBundleOperand,
    /// A `"ptrauth"` bundle's key operand is not an `i32` constant, or its
    /// discriminator operand is not `i64`.
    /// Mirrors `Verifier::visitCallBase`.
    CallPtrauthBundleOperand,
    /// A `"kcfi"` bundle operand is not an `i32` constant.
    /// Mirrors `Verifier::visitCallBase`.
    CallKcfiBundleOperand,
    /// A `"preallocated"` bundle operand is not the token produced by
    /// `llvm.call.preallocated.setup`.
    /// Mirrors `Verifier::visitCallBase`.
    CallPreallocatedBundleOperand,
    /// A **direct** call carries a `"ptrauth"` operand bundle.
    /// Mirrors `Verifier::visitCallBase` ("Direct call cannot have a ptrauth
    /// bundle"), the one bundle rule raised after the loop rather than in it.
    CallDirectPtrauthBundle,
    /// A `"clang.arc.attachedcall"` bundle whose call signature, operand
    /// count, or operand function is not one of the three ARC entry points.
    /// Mirrors `Verifier::verifyAttachedCallBundle`.
    CallAttachedCallBundle,
    /// An inline-asm call argument disagrees with the constraint it answers:
    /// an indirect constraint whose operand is not a pointer or carries no
    /// `elementtype` attribute, or a direct constraint whose operand carries
    /// one. Mirrors `Verifier::verifyInlineAsmCall`.
    InlineAsmConstraintOperand,
    /// An inline-asm call's label-constraint count is wrong for the call form
    /// — non-zero on a `call` / `invoke`, or unequal to the indirect
    /// destination count on a `callbr`. Mirrors the tail of
    /// `Verifier::verifyInlineAsmCall`.
    InlineAsmLabelConstraint,
    /// A non-inline-asm `callbr` carries operand bundles. Mirrors
    /// `Verifier::visitCallBrInst` ("Callbr for intrinsics currently doesn't
    /// support operand bundles").
    CallBrOperandBundle,
    /// A non-inline-asm `callbr` names something other than the one intrinsic
    /// its `switch` supports, or names it with the wrong indirect
    /// destinations. Mirrors `Verifier::visitCallBrInst`'s `switch` — the
    /// `Intrinsic::amdgcn_kill` case and its `default:`.
    CallBrUnsupportedIntrinsic,
    /// An inline-asm `callbr` whose asm carries the `unwind` keyword. Mirrors
    /// `Verifier::visitCallBrInst` ("Unwinding from Callbr is not allowed").
    CallBrInlineAsmUnwinds,
    /// A `landingpad`, `resume`, `catchpad`, `cleanuppad` or `catchswitch` in a
    /// function with no `personality`. Mirrors the first `Check` of
    /// `Verifier::visitLandingPadInst` / `visitResumeInst` /
    /// `visitCatchPadInst` / `visitCleanupPadInst` / `visitCatchSwitchInst`.
    EhPadMissingPersonality,
    /// An EH-pad instruction is malformed in itself: not first in its block,
    /// nested in the wrong parent, given the wrong operand kind, unwinding to
    /// a non-EH block, or disagreeing with the function's `landingpad` result
    /// type. Mirrors the per-opcode `Check`s of `Verifier`'s EH `visit*`
    /// methods and `visitInvokeInst`'s unwind-destination `Check`.
    EhPadInvalidStructure,
    /// An edge into an EH pad is not a legal unwind edge, or passes through the
    /// wrong pads on its way. Mirrors `Verifier::visitEHPadPredecessors`.
    EhPadPredecessorEdge,
    /// Funclet pads are ill-nested, or the unwind edges leaving one disagree
    /// on where they go. Mirrors `Verifier::visitFuncletPadInst` and
    /// `Verifier::verifySiblingFuncletUnwinds`.
    FuncletPadNesting,
    /// An intrinsic that may lower to a real call, sitting inside an EH funclet
    /// of a scoped-EH-personality function, carries no `"funclet"` operand
    /// bundle. Mirrors the tail of `Verifier::visitIntrinsicCall` ("Missing
    /// funclet token on intrinsic call").
    MissingFuncletToken,
    /// An intrinsic declaration has a body. Mirrors the head of
    /// `Verifier::visitIntrinsicCall` ("Intrinsic functions should never be
    /// defined!").
    IntrinsicDefined,
    /// An `llvm.`-prefixed function is named somewhere other than the callee
    /// position of a direct call. Mirrors `Verifier::visitFunction`'s
    /// `Function::hasAddressTaken` guard ("Invalid user of intrinsic
    /// instruction!").
    IntrinsicAddressTaken,
    /// A constant argument to an intrinsic has type `x86_amx`. Mirrors
    /// `Verifier::visitIntrinsicCall`'s argument walk ("const x86_amx is not
    /// allowed in argument!").
    ConstX86AmxArgument,
    /// `llvm.callbr.landingpad` is not the first instruction of a block whose
    /// one predecessor ends in the `callbr` it names, with that block among the
    /// `callbr`'s indirect destinations. Mirrors
    /// `Verifier::visitIntrinsicCall`'s `case Intrinsic::callbr_landingpad:`.
    CallbrLandingPadPlacement,
    /// `musttail call` whose callee is inline assembly.
    /// Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallInlineAsm,
    /// `musttail call` whose call-site signature disagrees with the enclosing
    /// function's on the variadic bit.
    /// Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallVarArgsMismatch,
    /// `musttail call` whose return type is not congruent with the enclosing
    /// function's. Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallReturnTypeMismatch,
    /// `musttail call` whose calling convention differs from the enclosing
    /// function's. Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallCallingConvMismatch,
    /// The `bitcast` following a `musttail call` does not use the call.
    /// Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallBitcastMustUseCall,
    /// `musttail call` not immediately followed by a `ret`, with at most an
    /// intervening `bitcast`. Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallNotInTailPosition,
    /// The `ret` after a `musttail call` returns something other than the
    /// call's (possibly bitcast) result.
    /// Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallResultNotReturned,
    /// An ABI-impacting parameter attribute that `tailcc` / `swifttailcc`
    /// forbids on a `musttail` caller or callee.
    /// Mirrors `Verifier::verifyTailCCMustTailAttrs`.
    TailCcMustTailForbiddenAttribute,
    /// A `tailcc` / `swifttailcc` `musttail` call in a varargs function.
    /// Mirrors `Verifier::verifyMustTailCall`.
    TailCcMustTailVarArgsFunction,
    /// `musttail call` whose parameter count differs from the enclosing
    /// function's. Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallParamCountMismatch,
    /// `musttail call` with a parameter type not congruent with the enclosing
    /// function's at the same slot.
    /// Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallParamTypeMismatch,
    /// `musttail call` whose ABI-impacting parameter attributes differ from
    /// the enclosing function's at the same slot.
    /// Mirrors `Verifier::verifyMustTailCall`.
    MustTailCallAbiAttributeMismatch,
    /// `select` condition operand is not `i1`.
    /// Mirrors `Verifier::visitSelectInst`.
    SelectConditionNotI1,
    /// `select` true-arm and false-arm types differ, or differ from
    /// the result type. Mirrors `Verifier::visitSelectInst`.
    SelectArmTypeMismatch,
    /// `getelementptr` base operand is not a pointer (or vector of
    /// pointers). Mirrors `Verifier::visitGetElementPtrInst`.
    GepNonPointerBase,
    /// `getelementptr` source element type is unsized.
    /// Mirrors `Verifier::visitGetElementPtrInst`.
    GepUnsizedSourceType,
    /// `getelementptr` index operand is non-integer.
    /// Mirrors `Verifier::visitGetElementPtrInst`.
    GepNonIntegerIndex,
    /// `getelementptr` indices do not index into the source element type
    /// (out-of-range or non-i32 struct index, or walking past a
    /// non-aggregate). Mirrors `Verifier::visitGetElementPtrInst`
    /// ("Invalid indices for GEP pointer type!").
    GepInvalidIndices,
    /// `getelementptr` source element type is a struct that is, or contains,
    /// a scalable vector. Mirrors `Verifier::visitGetElementPtrInst`'s
    /// `Check(!STy->isScalableTy(), ...)`.
    GepScalableStructSource,
    /// `getelementptr` result type's scalar type is not a pointer. Mirrors
    /// the `PtrTy` half of `Verifier::visitGetElementPtrInst`'s
    /// `Check(PtrTy && GEP.getResultElementType() == ElTy, "GEP is not of
    /// right type for indices!")`; the `getResultElementType() == ElTy` half
    /// has no counterpart, since `GepInstData` stores no result element type
    /// (docs/divergences.md).
    GepNonPointerResult,
    /// A vector `getelementptr`'s result width disagrees with its vector base
    /// or with one of its vector indices. Mirrors
    /// `Verifier::visitGetElementPtrInst`'s "Vector GEP result width doesn't
    /// match operand's" and "Invalid GEP index vector width".
    GepVectorWidthMismatch,
    /// `alloca` allocated type is unsized (function/void/label/...).
    /// Mirrors `Verifier::visitAllocaInst`.
    AllocaUnsizedType,
    /// `alloca`'s type is or contains a target extension that cannot be local.
    AllocaIllegalTargetExtType,
    /// `alloca` num-elements operand is not an integer.
    /// Mirrors `Verifier::visitAllocaInst`.
    AllocaNonIntegerCount,
    /// `swifterror` alloca is not pointer-typed, or is an array allocation.
    /// Mirrors `Verifier::visitAllocaInst`.
    SwiftErrorAlloca,
    /// A `swifterror` value is used somewhere other than a `load`, a `store`'s
    /// pointer operand, or a `swifterror`-attributed call argument. Mirrors
    /// `Verifier::verifySwiftErrorValue` and `Verifier::verifySwiftErrorCall`.
    SwiftErrorValueUse,
    /// A call argument carrying the `swifterror` attribute does not come from
    /// a `swifterror` alloca or a `swifterror` parameter. Mirrors the
    /// `swifterror` loop of `Verifier::visitCallBase`.
    SwiftErrorCallArgument,
    /// `load` pointer operand is not a pointer.
    /// Mirrors `Verifier::visitLoadInst`.
    LoadNonPointer,
    /// `load` pointee type is unsized.
    /// Mirrors `Verifier::visitLoadInst`.
    LoadUnsizedType,
    /// `store` pointer operand is not a pointer.
    /// Mirrors `Verifier::visitStoreInst`.
    StoreNonPointer,
    /// `store` value-operand type is unsized.
    /// Mirrors `Verifier::visitStoreInst`.
    StoreUnsizedType,
    /// Atomic load/store operand type is not integer / pointer / floating-point.
    /// Mirrors `Verifier::visitLoadInst` / `visitStoreInst` ("atomic load/store
    /// operand must have integer, pointer, floating point, or vector type!").
    AtomicLoadStoreInvalidType,
    /// Atomic memory access' size is scalable, smaller than eight bits,
    /// or not a power of two. Mirrors `Verifier::checkAtomicMemAccessSize`.
    AtomicLoadStoreInvalidSize,
    /// Non-atomic load/store carries a non-default `syncscope`. Mirrors
    /// `Verifier::visitLoadInst` / `visitStoreInst` ("Non-atomic load/store
    /// cannot have SynchronizationScope specified").
    NonAtomicWithSyncScope,
    /// A `bitcast` that `CastInst::castIsValid` refuses: differing bit
    /// widths, a pointer cast to a non-pointer, differing address spaces, or
    /// differing element counts. Mirrors `Verifier::visitBitCastInst`
    /// ("Invalid bitcast").
    InvalidBitCast,
    /// Cast opcode source/destination kind constraint failed
    /// (e.g. `zext` from a non-integer, `fptrunc` to an integer).
    /// Mirrors `Verifier::visit{Trunc,ZExt,SExt,FpTrunc,FpExt,FpToUI,
    /// FpToSI,UIToFp,SIToFp,PtrToInt,IntToPtr}Inst`.
    CastTypeMismatch,
    /// Cast width relationship is wrong (e.g. `trunc` to a wider
    /// integer; `fpext` to a narrower float).
    /// Mirrors the same `visit*Inst` family.
    CastWidthMismatch,
    /// A non-`phi` instruction references its own result as an operand.
    /// Mirrors `Verifier::visitInstruction` ("Only PHI nodes may
    /// reference their own value").
    SelfReference,
    /// `fneg` operand or result is not floating-point, or result type
    /// does not match operand type. Mirrors `Verifier::visitFNeg`.
    FnegTypeMismatch,
    /// `freeze` result type differs from operand type. Mirrors
    /// `Verifier::visitFreeze` ("Freeze should produce its operand's
    /// type").
    FreezeTypeMismatch,
    /// `va_arg` source operand is not a pointer. Mirrors
    /// `Verifier::visitVAArgInst`.
    VaArgNonPointerOperand,
    /// `extractvalue` / `insertvalue` aggregate operand is not
    /// struct- or array-typed. Mirrors `Verifier::visitExtractValueInst`
    /// / `Verifier::visitInsertValueInst`.
    AggregateOpNonAggregate,
    /// `extractvalue` / `insertvalue` index walks past the leaves of
    /// the aggregate. Mirrors the same C++ visitors.
    AggregateIndexOutOfRange,
    /// `insertvalue` inserted-value type does not match the aggregate's
    /// leaf type at the index path.
    InsertValueLeafTypeMismatch,
    /// `extractelement` / `insertelement` operand is not vector-typed,
    /// or `extractelement` result type does not match the vector's
    /// element type. Mirrors `Verifier::visitExtractElementInst` /
    /// `Verifier::visitInsertElementInst`.
    VectorElementOpTypeMismatch,
    /// `shufflevector` operands fail `ShuffleVectorInst::isValidOperands`, or
    /// — with no upstream counterpart — the recorded result type disagrees
    /// with the operands or the mask length. Mirrors
    /// `Verifier::visitShuffleVectorInst`.
    ShuffleVectorTypeMismatch,
    /// `cmpxchg` / `atomicrmw` pointer operand is not a pointer.
    AtomicNonPointerOperand,
    /// `cmpxchg` compare operand is neither a scalar integer nor a pointer.
    /// Mirrors `Verifier::visitAtomicCmpXchgInst`.
    AtomicCmpXchgInvalidOperandType,
    /// `atomicrmw` operand value type does not match the operation's
    /// expected element type, or the FP-only ops were given a non-FP
    /// operand.
    AtomicRmwOperandTypeMismatch,
    /// `switch` condition is not integer-typed, or a case value type
    /// disagrees with the condition. Mirrors `Verifier::visitSwitchInst`.
    SwitchOperandTypeMismatch,
    /// `Verifier::visitSwitchInst` requires each case to be a ConstantInt.
    SwitchCaseNotIntegerConstant,
    /// `Verifier::visitSwitchInst` requires unique case values.
    DuplicateSwitchCase,
    /// `indirectbr` address operand is not a pointer. Mirrors
    /// `Verifier::visitIndirectBrInst`.
    IndirectBrNonPointerAddress,
    /// Global variable initializer type does not match the global's
    /// value type. Mirrors `Verifier::visitGlobalVariable`
    /// ("Global variable initializer type does not match global
    /// variable type!").
    GlobalInitializerTypeMismatch,
    /// Global variable initializer is unsized. Mirrors
    /// `Verifier::visitGlobalVariable` ("Global variable initializer
    /// must be sized").
    GlobalInitializerUnsized,
    /// `common`-linkage global has a non-zero initializer, is
    /// `constant`, or is in a comdat. Mirrors
    /// `Verifier::visitGlobalVariable` (`hasCommonLinkage` arm).
    CommonLinkageInvariantViolated,
    /// Global value type contains a scalable vector. Mirrors
    /// `Verifier::visitGlobalVariable` ("Globals cannot contain
    /// scalable types").
    GlobalScalableType,
    /// `ifunc` carries a linkage `GlobalIFunc::isValidLinkage` rejects.
    /// Mirrors `Verifier::visitGlobalIFunc`.
    ///
    /// This is a *verifier* rule because upstream's parser has none:
    /// `parseAliasOrIFunc` checks `isValidLinkage` for aliases only
    /// (`if (IsAlias && ...)`), so `@i = appending ifunc ...` parses and is
    /// caught later.
    IfuncInvalidLinkage,
    /// `ifunc` carries a `!dbg` or `!prof` attachment. Mirrors the
    /// attachment loop of `Verifier::visitGlobalIFunc` ("an ifunc may not have
    /// a !dbg attachment", "an ifunc may not have a !prof attachment").
    IfuncMetadataAttachment,
    /// `ifunc` resolver is not a `Function` once pointer casts and aliases
    /// are stripped, is not a definition, does not return a pointer, or is not
    /// a pointer in the ifunc's address space. Mirrors the resolver checks of
    /// `Verifier::visitGlobalIFunc` ("IFunc must have a Function resolver",
    /// "IFunc resolver must be a definition", "IFunc resolver must return a
    /// pointer", "IFunc resolver has incorrect type").
    IfuncInvalidResolver,
    /// `!range` attached to an instruction kind other than load/call/invoke.
    /// Mirrors `Verifier::visitInstruction`.
    RangeMetadataInvalidAttachment,
    /// `!range` / `!absolute_symbol` operand list shape or integer bounds are invalid.
    /// Mirrors `Verifier::verifyRangeLikeMetadata`.
    RangeMetadataMalformed,
    /// Range bound integer types disagree with each other or with the value type.
    /// Mirrors `Verifier::verifyRangeLikeMetadata`.
    RangeMetadataTypeMismatch,
    /// Range intervals overlap. Mirrors `Verifier::verifyRangeLikeMetadata`.
    RangeMetadataOverlapping,
    /// Range intervals are not sorted. Mirrors `Verifier::verifyRangeLikeMetadata`.
    RangeMetadataOutOfOrder,
    /// Range intervals are adjacent and should be coalesced.
    /// Mirrors `Verifier::verifyRangeLikeMetadata`.
    RangeMetadataContiguous,

    /// A `llvm.module.flags` operand is not a three-operand metadata tuple.
    /// Mirrors `Verifier::visitModuleFlag` ("incorrect number of operands in
    /// module flag").
    ModuleFlagInvalidOperandCount,
    /// A module flag's behavior operand is not a constant integer, or is a
    /// constant outside the `ModFlagBehavior` range `1..=8`. Mirrors
    /// `Verifier::visitModuleFlag` (both "invalid behavior operand in module
    /// flag" messages, split by `Module::isValidModFlagBehavior`).
    ModuleFlagInvalidBehavior,
    /// A module flag's ID operand is not a metadata string. Mirrors
    /// `Verifier::visitModuleFlag` ("invalid ID operand in module flag
    /// (expected metadata string)").
    ModuleFlagInvalidId,
    /// A module flag's value operand does not satisfy its behavior's
    /// constraint: `min` needs a constant non-negative integer, `max` a
    /// constant integer, `require` a two-element metadata pair whose first
    /// operand is a string, `append`/`appendunique` a metadata node — plus
    /// the per-key constant-integer constraints on `wchar_size` and
    /// `SemanticInterposition`. Mirrors the behavior `switch` and per-key
    /// checks of `Verifier::visitModuleFlag`.
    ModuleFlagInvalidValue,
    /// Two non-`require` module flags share one ID. Mirrors
    /// `Verifier::visitModuleFlag` ("module flag identifiers must be unique
    /// (or of 'require' type)").
    ModuleFlagDuplicateId,
    /// A `require` module flag names a flag that is absent, or one whose
    /// value differs from the required value. Mirrors the requirement
    /// validation loop of `Verifier::visitModuleFlags`.
    ModuleFlagInvalidRequirement,
    /// Exactly one of the `aarch64-elf-pauthabi-platform` /
    /// `aarch64-elf-pauthabi-version` module flags is present. Mirrors
    /// `Verifier::visitModuleFlags`.
    ModuleFlagPauthAbiPairing,
    /// A `Linker Options` module flag without the `llvm.linker.options`
    /// named metadata the bitcode reader upgrades it to. Mirrors
    /// `Verifier::visitModuleFlag` ("'Linker Options' named metadata no
    /// longer supported").
    ModuleFlagLinkerOptionsUnsupported,
    /// A `CG Profile` entry is not a `(function, function, count)` triple:
    /// not a three-operand node, a non-function non-null callee/caller, or a
    /// non-integer count. Mirrors `Verifier::visitModuleFlagCGProfileEntry`.
    ModuleFlagCgProfileMalformed,

    /// Verifier::visitInstruction requires function-local operands to
    /// belong to the function containing the use, even in unreachable code.
    ForeignFunctionOperand,
    /// Verifier::visitValueAsMetadata forbids wrapping metadata through a value.
    MetadataValueRoundTrip,
    /// In-block use-before-def: an operand whose defining instruction follows
    /// the use within the same basic block. Mirrors
    /// `Verifier::verifyDominatesUse`.
    UseBeforeDef,
}

impl fmt::Display for VerifierRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::BinaryOperandsTypeMismatch => "binary operands have differing types",
            Self::BinaryResultTypeMismatch => "binary result type differs from operand type",
            Self::IntegerOpNonIntegerOperand => "integer opcode with non-integer operand",
            Self::FloatOpNonFloatOperand => "float opcode with non-floating-point operand",
            Self::IcmpOperandTypeMismatch => {
                "icmp operand types do not match or are not integer/pointer"
            }
            Self::FcmpOperandTypeMismatch => {
                "fcmp operand types do not match or are not floating-point"
            }
            Self::ReturnTypeMismatch => "return value does not match function result type",
            Self::BranchConditionNotI1 => "conditional branch condition is not i1",
            Self::EntryBlockHasPredecessors => "entry block has predecessors",
            Self::MissingTerminator => "basic block has no terminator",
            Self::MisplacedTerminator => "terminator is not the last instruction in its block",
            Self::PhiNotAtTop => "PHI nodes not grouped at top of block",
            Self::PhiPredecessorMismatch => {
                "PHI predecessor list disagrees with control-flow graph"
            }
            Self::PhiIncomingTypeMismatch => {
                "PHI incoming value type does not match the PHI result type"
            }
            Self::AmbiguousPhi => {
                "PHI node has multiple entries for the same basic block with different incoming values"
            }
            Self::PhiInvalidResultType => {
                "PHI node result type is not a valid first-class data type"
            }
            Self::CallNonFunction => "call callee is not a function value",
            Self::CallArgCountMismatch => "call argument count does not match callee signature",
            Self::CallArgTypeMismatch => "call argument type does not match callee parameter type",
            Self::CallDuplicateOperandBundle => {
                "call site repeats an at-most-once operand bundle tag"
            }
            Self::CallOperandBundleOperandCount => {
                "operand bundle carries the wrong number of operands"
            }
            Self::CallFuncletBundleOperand => "funclet bundle operand is not a funclet pad",
            Self::CallPtrauthBundleOperand => "ptrauth bundle operand has the wrong type",
            Self::CallKcfiBundleOperand => "kcfi bundle operand is not an i32 constant",
            Self::CallPreallocatedBundleOperand => {
                "preallocated bundle operand is not a llvm.call.preallocated.setup token"
            }
            Self::CallDirectPtrauthBundle => "direct call carries a ptrauth operand bundle",
            Self::CallAttachedCallBundle => "invalid clang.arc.attachedcall operand bundle",
            Self::InlineAsmConstraintOperand => {
                "inline asm argument does not satisfy its constraint's indirect/elementtype rules"
            }
            Self::InlineAsmLabelConstraint => {
                "inline asm label-constraint count is wrong for this call form"
            }
            Self::CallBrOperandBundle => "non-asm callbr carries operand bundles",
            Self::CallBrUnsupportedIntrinsic => {
                "callbr callee is not asm-goto or a supported intrinsic used the supported way"
            }
            Self::CallBrInlineAsmUnwinds => "callbr inline asm is marked unwind",
            Self::EhPadMissingPersonality => "EH pad instruction in a function with no personality",
            Self::EhPadInvalidStructure => "EH pad instruction is malformed",
            Self::EhPadPredecessorEdge => "an edge into an EH pad is not a legal unwind edge",
            Self::FuncletPadNesting => {
                "funclet pads are ill-nested, or unwind edges out of one disagree"
            }
            Self::MissingFuncletToken => "intrinsic call in an EH funclet has no funclet token",
            Self::IntrinsicDefined => "an intrinsic function has a body",
            Self::IntrinsicAddressTaken => "an intrinsic is used other than as a call target",
            Self::ConstX86AmxArgument => "a constant argument to an intrinsic has type x86_amx",
            Self::CallbrLandingPadPlacement => {
                "llvm.callbr.landingpad is not first in a block reached only by its callbr"
            }
            Self::MustTailCallInlineAsm => "musttail call callee is inline assembly",
            Self::MustTailCallVarArgsMismatch => {
                "musttail call and caller disagree on the variadic bit"
            }
            Self::MustTailCallReturnTypeMismatch => {
                "musttail call return type is not congruent with the caller's"
            }
            Self::MustTailCallCallingConvMismatch => {
                "musttail call calling convention differs from the caller's"
            }
            Self::MustTailCallBitcastMustUseCall => {
                "bitcast after a musttail call does not use the call"
            }
            Self::MustTailCallNotInTailPosition => "musttail call is not in tail position",
            Self::MustTailCallResultNotReturned => "musttail call result is not returned",
            Self::TailCcMustTailForbiddenAttribute => {
                "parameter attribute is forbidden on a tailcc musttail call"
            }
            Self::TailCcMustTailVarArgsFunction => "tailcc musttail call in a varargs function",
            Self::MustTailCallParamCountMismatch => {
                "musttail call parameter count differs from the caller's"
            }
            Self::MustTailCallParamTypeMismatch => {
                "musttail call parameter type is not congruent with the caller's"
            }
            Self::MustTailCallAbiAttributeMismatch => {
                "musttail call ABI-impacting parameter attributes differ from the caller's"
            }
            Self::SelectConditionNotI1 => "select condition is not i1",
            Self::SelectArmTypeMismatch => {
                "select arm types differ from each other or from the result"
            }
            Self::GepNonPointerBase => "getelementptr base is not a pointer",
            Self::GepUnsizedSourceType => "getelementptr source element type is unsized",
            Self::GepNonIntegerIndex => "getelementptr index operand is not an integer",
            Self::GepInvalidIndices => "getelementptr indices are invalid for the source type",
            Self::GepScalableStructSource => {
                "getelementptr source element type is a struct containing a scalable vector"
            }
            Self::GepNonPointerResult => "getelementptr result type is not a pointer",
            Self::GepVectorWidthMismatch => {
                "vector getelementptr width does not match its operands"
            }
            Self::AllocaUnsizedType => "alloca allocated type is unsized",
            Self::AllocaIllegalTargetExtType => "alloca has illegal target extension type",
            Self::AllocaNonIntegerCount => "alloca num-elements operand is not an integer",
            Self::SwiftErrorAlloca => "swifterror alloca must be a non-array pointer allocation",
            Self::SwiftErrorValueUse => {
                "swifterror value is used somewhere other than a load, a store's pointer operand, \
                 or a swifterror call argument"
            }
            Self::SwiftErrorCallArgument => {
                "swifterror call argument does not come from a swifterror alloca or parameter"
            }
            Self::LoadNonPointer => "load pointer operand is not a pointer",
            Self::LoadUnsizedType => "loading unsized types is not allowed",
            Self::StoreNonPointer => "store pointer operand is not a pointer",
            Self::StoreUnsizedType => "storing unsized types is not allowed",
            Self::AtomicLoadStoreInvalidType => {
                "atomic load/store operand must have integer, pointer, floating point, or vector type"
            }
            Self::AtomicLoadStoreInvalidSize => {
                "atomic memory access' size must be byte-sized and a power of two"
            }
            Self::NonAtomicWithSyncScope => {
                "non-atomic load/store cannot have a non-default syncscope"
            }
            Self::InvalidBitCast => "invalid bitcast",
            Self::CastTypeMismatch => "cast source/destination kind constraint failed",
            Self::CastWidthMismatch => "cast width relationship is invalid",
            Self::SelfReference => "only PHI nodes may reference their own value",
            Self::FnegTypeMismatch => "fneg operand/result is not floating-point or types differ",
            Self::FreezeTypeMismatch => "freeze result type does not match operand type",
            Self::VaArgNonPointerOperand => "va_arg source operand is not a pointer",
            Self::AggregateOpNonAggregate => {
                "extractvalue/insertvalue aggregate is not struct- or array-typed"
            }
            Self::AggregateIndexOutOfRange => {
                "extractvalue/insertvalue index walks past the leaves"
            }
            Self::InsertValueLeafTypeMismatch => {
                "insertvalue leaf type does not match inserted value"
            }
            Self::VectorElementOpTypeMismatch => {
                "extractelement/insertelement operand types are inconsistent with the vector"
            }
            Self::ShuffleVectorTypeMismatch => {
                "shufflevector operand or result type does not match mask"
            }
            Self::AtomicNonPointerOperand => "atomic op pointer operand is not a pointer",
            Self::AtomicCmpXchgInvalidOperandType => {
                "cmpxchg operand type is not a scalar integer or pointer"
            }
            Self::AtomicRmwOperandTypeMismatch => "atomicrmw operand type does not match operation",
            Self::SwitchOperandTypeMismatch => "switch operand types disagree",
            Self::SwitchCaseNotIntegerConstant => "switch case value is not a constant integer",
            Self::DuplicateSwitchCase => "duplicate switch case value",
            Self::IndirectBrNonPointerAddress => "indirectbr address operand is not a pointer",
            Self::GlobalInitializerTypeMismatch => {
                "global variable initializer type does not match value type"
            }
            Self::GlobalInitializerUnsized => "global variable initializer must be sized",
            Self::CommonLinkageInvariantViolated => {
                "common-linkage global must have a zero initializer, must not be constant, and must not be in a comdat"
            }
            Self::GlobalScalableType => "globals cannot contain scalable types",
            Self::IfuncInvalidLinkage => {
                "IFunc should have private, internal, linkonce, weak, linkonce_odr, weak_odr, or external linkage!"
            }
            Self::IfuncMetadataAttachment => "ifunc carries a !dbg or !prof attachment",
            Self::IfuncInvalidResolver => {
                "ifunc resolver is not a defined function returning a pointer in the ifunc's address space"
            }
            Self::RangeMetadataInvalidAttachment => {
                "range metadata is only valid on loads, calls, and invokes"
            }
            Self::RangeMetadataMalformed => "range-like metadata operand list is malformed",
            Self::RangeMetadataTypeMismatch => "range metadata bound types are invalid",
            Self::RangeMetadataOverlapping => "range intervals overlap",
            Self::RangeMetadataOutOfOrder => "range intervals are not in order",
            Self::RangeMetadataContiguous => "range intervals are contiguous",
            Self::ModuleFlagInvalidOperandCount => "incorrect number of operands in module flag",
            Self::ModuleFlagInvalidBehavior => "invalid behavior operand in module flag",
            Self::ModuleFlagInvalidId => {
                "invalid ID operand in module flag (expected metadata string)"
            }
            Self::ModuleFlagInvalidValue => {
                "module flag value does not satisfy its behavior's requirements"
            }
            Self::ModuleFlagDuplicateId => {
                "module flag identifiers must be unique (or of 'require' type)"
            }
            Self::ModuleFlagInvalidRequirement => "invalid requirement on module flag",
            Self::ModuleFlagPauthAbiPairing => {
                "either both or no 'aarch64-elf-pauthabi-platform' and 'aarch64-elf-pauthabi-version' module flags must be present"
            }
            Self::ModuleFlagLinkerOptionsUnsupported => {
                "'Linker Options' named metadata no longer supported"
            }
            Self::ModuleFlagCgProfileMalformed => "CG Profile module flag entry is malformed",
            Self::ForeignFunctionOperand => "operand belongs to another function",
            Self::MetadataValueRoundTrip => "unexpected metadata round-trip through values",
            Self::UseBeforeDef => "instruction does not dominate all uses",
        };
        f.write_str(s)
    }
}

/// What a verifier finding was raised about.
///
/// Replaces the independent `function: Option<String>` / `block:
/// Option<String>` pair [`IrError::VerifierFailure`] used to carry. That pair
/// had two problems, and both were live:
///
/// - `function: None, block: Some(_)` was representable and cannot happen — a
///   basic block has no existence outside its function.
/// - `function`'s own rustdoc said "name of the function under verification",
///   and two of the five construction sites filled it with something else: a
///   `GlobalVariable`'s name (`Verifier::fail_global`) and a `GlobalIfunc`'s
///   (`Verifier::visit_global_ifunc`). A consumer reading the field to name
///   the offending function was told about a global.
///
/// Names are stored **bare**, without the `@` or `%` sigil. Upstream's
/// `Verifier::CheckFailed` renders its context through `Value::print`, which
/// supplies the sigil; three of llvmkit's sites had baked `@` into the stored
/// string and one had not, so the same field held two spellings of one
/// concept. The sigil is now the renderer's business, not the payload's.
///
/// This carries *context*, not text: [`IrError::VerifierFailure`]'s `Display`
/// renders `rule` and `message` only, exactly as before, so the byte-exact
/// `CHECK`-line contract with `llvm/test/Verifier/*.ll` is untouched.
///
/// llvmkit-specific shape: upstream threads a `Value *` into `CheckFailed` and
/// prints it, so it has no enum to port — the partition is llvmkit's way of
/// spelling which `Value` kind that pointer held.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VerifierSubject {
    /// A module-wide check with no named subject — the shape of
    /// `Verifier::visitModuleFlags`.
    ///
    /// Spelled `WholeModule` rather than `Module`, and the reason is
    /// mechanical rather than stylistic: rustc trims a type's path in a
    /// diagnostic only while its short name is unique across the crate. A
    /// variant named `Module` collides with [`Module`](crate::Module), and
    /// every diagnostic in every downstream crate that mentions the struct
    /// then prints `llvmkit_ir::Module<B, S>` instead of `Module<B, S>`.
    /// Measured: naming it `Module` moved 12 such spellings across 8 blessed
    /// `tests/compile_fail/*.stderr` fixtures, none of which is about
    /// verification.
    WholeModule,
    /// A `GlobalVariable`, checked by `Verifier::visitGlobalVariable`.
    GlobalVariable {
        /// The global's name, without its `@` sigil.
        name: String,
    },
    /// A `GlobalIfunc`, checked by `Verifier::visitGlobalIFunc`.
    GlobalIfunc {
        /// The ifunc's name, without its `@` sigil.
        name: String,
    },
    /// A whole function, checked outside any of its basic blocks.
    Function {
        /// The function's name, without its `@` sigil.
        name: String,
    },
    /// A basic block, and the function that contains it.
    Block {
        /// The enclosing function's name, without its `@` sigil.
        function: String,
        /// The block's name without its `%` sigil, or `None` when the block is
        /// unnamed — llvmkit has no slot number to substitute at this point,
        /// and inventing one would make the field disagree with the printer.
        block: Option<String>,
    },
}

impl fmt::Display for VerifierSubject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Sigils are applied here, once, rather than stored per construction
        // site — which is how the same field came to hold both `@name` and
        // `name` for a function.
        match self {
            Self::WholeModule => f.write_str("module"),
            Self::GlobalVariable { name } => write!(f, "global @{name}"),
            Self::GlobalIfunc { name } => write!(f, "ifunc @{name}"),
            Self::Function { name } => write!(f, "function @{name}"),
            Self::Block {
                function,
                block: Some(block),
            } => write!(f, "function @{function}, block %{block}"),
            Self::Block {
                function,
                block: None,
            } => write!(f, "function @{function}, unnamed block"),
        }
    }
}

/// The process has already assigned every nonzero [`ModuleId`](crate::ModuleId).
///
/// Issuing an old tag could let handles from a dropped module name new storage.
/// Dropping modules therefore never replenishes the identity space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("module identities exhausted")]
pub struct ModuleIdExhausted;

impl From<ModuleIdExhausted> for IrError {
    fn from(error: ModuleIdExhausted) -> Self {
        Self::Brand(error.into())
    }
}

/// Why [`Module::branded`](crate::Module::branded) or
/// [`Module::branded_once`](crate::Module::branded_once) failed.
///
/// The registry checks the brand before reserving a runtime identity.
/// A caller returning [`IrResult`] can propagate any outcome with `?`
/// through [`IrError::Brand`].
///
/// llvmkit-specific. LLVM's `Module` has no compile-time brand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum BrandError {
    /// The brand was free but no module identities remain. The claim leaves
    /// the brand unregistered, even for `branded_once`.
    #[error(transparent)]
    IdentityExhausted(#[from] ModuleIdExhausted),

    /// A **live** module already holds the requested brand.
    ///
    /// At most one module may carry a given brand at a time, which is what lets
    /// the brand stand in for module identity at compile time. Drop the
    /// incumbent module to free the brand, pick a different brand type, or use
    /// [`Module::dynamic`](crate::Module::dynamic) when the module count is not
    /// statically known.
    ///
    /// Note that leaking a module (e.g. [`core::mem::forget`]) never releases
    /// its brand — see [`Module::branded`](crate::Module::branded).
    #[error("module brand `{brand}` is already held by a live module")]
    InUse {
        /// Rendered name of the brand type, from [`core::any::type_name`].
        brand: &'static str,
    },

    /// A brand retired by [`Module::branded_once`](crate::Module::branded_once)
    /// was claimed again.
    ///
    /// Retirement is permanent by design: a brand whose module is gone must
    /// never name a *successor*, or handles minted from two different
    /// generations of storage would share one static type.
    #[error("module brand `{brand}` was permanently retired by a `branded_once` module")]
    Retired {
        /// Rendered name of the brand type, from [`core::any::type_name`].
        brand: &'static str,
    },
}

impl BrandError {
    /// Whether this failure indicates a bug in llvmkit — see [`Blame`].
    ///
    /// Brand conflicts and running out of identities are usage limits.
    pub fn blame(&self) -> Blame {
        match self {
            Self::InUse { .. } | Self::Retired { .. } | Self::IdentityExhausted(_) => {
                Blame::UsageError
            }
        }
    }
}

/// A `target datalayout = "..."` string could not be parsed.
///
/// Mirrors the `Error` returns of
/// `lib/IR/DataLayout.cpp::DataLayout::parseLayoutString`, whose
/// `Expected<DataLayout>` likewise carries exactly one failure kind. A struct
/// rather than an enum because there is one outcome; making it a variant of
/// [`IrError`] would oblige every consumer to write an arm for 54 unreachable
/// ones.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
#[error("invalid datalayout: {reason}")]
pub struct DataLayoutError {
    /// Why the `target datalayout` string could not be parsed.
    pub reason: String,
}

impl DataLayoutError {
    /// Whether this failure indicates a bug in llvmkit — see [`Blame`].
    ///
    /// It does not: the one outcome is a layout string the caller supplied,
    /// which `DataLayout::parseLayoutString` likewise returns as an `Error`
    /// rather than reporting as a fatal internal error.
    pub fn blame(&self) -> Blame {
        Blame::UsageError
    }
}

/// Crate-wide error.
///
/// Variants are added incrementally as new subsystems land, and the enum is
/// **exhaustive**: a new variant is a breaking change, flagged as one (`!`)
/// in its commit under the pre-1.0 policy.
///
/// That is the deliberate trade. `#[non_exhaustive]` would make each addition
/// non-breaking, but it does so by handing every downstream `match` a `_ =>`
/// arm — and a catch-all on an error type is where a caller is forced to
/// invent an outcome it cannot describe. This crate has already paid that
/// bill: a 56-variant return type obliged the parser's brand mapper to write
/// an arm for 54 unreachable variants, and it filled that arm by stuffing a
/// stringified error into an I/O error with `ErrorKind::Other`. Narrower
/// errors ([`BrandError`], [`DataLayoutError`], [`ConstantError`],
/// [`BuilderError`]) and an exhaustive `IrError`
/// are two halves of removing that pressure.
///
/// `Hash` alongside `Eq` so an error can be de-duplicated: a verifier or a
/// pass driver that collects failures across a whole module wants a
/// `HashSet<IrError>`, not a `Vec` it has to scan.
/// Every payload is `Hash + Eq + Clone` -- scalars, owned strings, and the
/// crate's own label and nested-error types -- so the derive is total. That bound, not a list of types, is what a new
/// payload has to satisfy; `crates/llvmkit-ir/tests/ir_error_bounds.rs`
/// checks it. The sibling
/// `llvmkit_asmparser::ParseError` already carried `Hash` for the same reason.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum IrError {
    /// Integer width outside `[`[`MIN_INT_BITS`]`, `[`MAX_INT_BITS`]`]`.
    ///
    /// Mirrors LLVM's `IntegerType::MIN_INT_BITS` / `MAX_INT_BITS`
    /// (`DerivedTypes.h`).
    ///
    /// [`MIN_INT_BITS`]: crate::MIN_INT_BITS
    /// [`MAX_INT_BITS`]: crate::MAX_INT_BITS
    #[error("integer width {bits} out of range [1, 1<<23]")]
    InvalidIntegerWidth {
        /// The rejected integer bit width.
        bits: u32,
    },

    /// A type was passed where a different *kind* was expected — the shape
    /// where the expectation is fixed at the call site ("this operand must be
    /// an integer") and only `got` varies.
    ///
    /// When both sides come from runtime types, use
    /// [`IrError::TypeIdentityMismatch`] instead: two types of one kind render
    /// the same label, and a diagnostic that says "expected struct, got
    /// struct" names no fact about either operand.
    #[error("type mismatch: expected {expected}, got {got}")]
    TypeMismatch {
        /// The type kind the API required.
        expected: TypeKindLabel,
        /// The type kind actually supplied.
        got: TypeKindLabel,
    },

    /// Two types that were required to be *identical* differ.
    ///
    /// The distinction from [`IrError::TypeMismatch`] is which question was
    /// asked. That variant answers "is this the right kind?", so a
    /// [`TypeKindLabel`] is the whole answer. This one answers "are these the
    /// same type?", where the kinds can agree and the types still differ —
    /// `%Point` against `%Rect`, `[4 x i32]` against `[8 x i32]`. Both sides
    /// are therefore [`RenderedType`], and the rendered text differs whenever
    /// the types do.
    #[error("type mismatch: expected '{expected}', got '{got}'")]
    TypeIdentityMismatch {
        /// The type the operation required, as captured at the call site.
        expected: RenderedType,
        /// The type actually supplied.
        got: RenderedType,
    },

    /// Two integer or vector types that were required to agree have
    /// differing element widths or vector lengths.
    ///
    /// The field names are positional, not semantic — `lhs` / `rhs` are
    /// **not** reliably a left and a right operand. Most producers pass
    /// `lhs` = the width that was *expected* and `rhs` = the width actually
    /// *supplied*: `Type::require_match` (the crate's one type compare,
    /// reached from the fold and variable-def seams) and the per-marker
    /// `TryFrom<Value>` / constant narrowings all read expected/got. Only
    /// the genuinely symmetric peer-compares — `ConstantRange`'s
    /// lower/upper bounds and `KnownBits`' zero/one masks — pass two
    /// operands in left/right order. The names predate that split and are
    /// kept for API compatibility.
    #[error("operand widths differ: lhs={lhs} rhs={rhs}")]
    OperandWidthMismatch {
        /// First width: the *expected* element width (or vector length) at
        /// the expected/got producers; the left peer at the symmetric ones.
        lhs: u32,
        /// Second width: the element width (or vector length) actually
        /// *supplied* at the expected/got producers; the right peer at the
        /// symmetric ones.
        rhs: u32,
    },

    /// A [`ConstantRange`](crate::ConstantRange) was asked for with equal
    /// endpoints that name neither the empty set nor the full one.
    ///
    /// `[lower, upper)` encodes empty as `lower == upper == 0` and full as
    /// `lower == upper == max`. Any other equal pair is unrepresentable: it
    /// would describe a range containing nothing while claiming not to be
    /// empty. Upstream asserts on it in `ConstantRange::ConstantRange`; this
    /// crate has no runtime asserts in production paths, so the constructor
    /// rejects instead. Use
    /// [`ConstantRange::non_empty`](crate::ConstantRange::non_empty) to read
    /// an equal pair as the full set, which is what
    /// `ConstantRange::getNonEmpty` does.
    #[error(
        "constant range endpoints are equal at {value}, which is neither the minimum \
         (the empty set) nor the maximum (the full set) for {bit_width} bits"
    )]
    DegenerateConstantRange {
        /// The shared endpoint value, rendered unsigned.
        value: String,
        /// Width of the range's integer domain.
        bit_width: u32,
    },

    /// A statically-lengthed array handle (`ArrayValue<_, ArrLen<N>>`) was
    /// narrowed from an array of a different length. Distinct from
    /// [`OperandWidthMismatch`](Self::OperandWidthMismatch), whose `u32` fields
    /// fit integer/vector widths but not the `u64` length of an `ArrayType`.
    #[error("array length mismatch: expected [{expected} x _], got [{got} x _]")]
    ArrayLengthMismatch {
        /// The statically-required length `N`.
        expected: u64,
        /// The array's actual length.
        got: u64,
    },

    /// Two pointer types differ only in their address space.
    ///
    /// The pointer analogue of
    /// [`OperandWidthMismatch`](Self::OperandWidthMismatch), and it exists
    /// for the same reason: [`TypeKindLabel`] has a *single*, address-space-less
    /// `Pointer` variant, so an `addrspace(0)`-vs-`addrspace(1)` drift would
    /// otherwise report `TypeMismatch { expected: Pointer, got: Pointer }` —
    /// true, and silent about the only fact that distinguishes the two. An
    /// address space is not a width, so `OperandWidthMismatch` cannot stand in
    /// here; the drift needs fields that say what they mean. Mirrors the
    /// distinction `LLParser::parseType` draws when it spells the full
    /// `ptr addrspace(N)` in its diagnostics rather than the bare kind.
    #[error("pointer address space mismatch: expected addrspace({expected}), got addrspace({got})")]
    AddressSpaceMismatch {
        /// Address space the API required.
        expected: AddressSpace,
        /// Address space actually supplied.
        got: AddressSpace,
    },

    /// A named struct declaration already has its fixed body.
    #[error("named struct {name:?} already has a body")]
    StructBodyAlreadySet {
        /// Name of the named struct that already has a body.
        name: String,
    },

    /// `set_struct_body_dyn` was handed a *literal* struct type.
    ///
    /// A literal struct's body is its identity — `{ i32, i8 }` is interned by
    /// structure — so there is nothing to set, and no name to report.
    /// `StructType::setBodyOrError` (`llvm/lib/IR/Type.cpp`) states the same
    /// contract as `assert(isOpaque() && "Struct body already set!")`; a
    /// literal struct is never opaque, so that assert is what upstream fires.
    ///
    /// Only the `_dyn` setter can reach this. `TypeWriter::set_struct_body` takes
    /// a `StructType<'ctx, Opaque, B>`, whose typestate has already answered
    /// the question; `set_struct_body_dyn`'s `StructBodyDyn` marker erases it.
    #[error("a literal struct type has no settable body")]
    LiteralStructBodyNotSettable,

    /// A name was set on a literal struct. Upstream's header says not to:
    /// `StructType::setName` is documented "Do not call this on an literal
    /// type", and a literal struct is uniqued by its shape, so it has no
    /// identity for a name to attach to.
    #[error("a literal struct type has no settable name")]
    LiteralStructNameNotSettable,
    /// All suffixes in the context's unsigned sequence are occupied.
    #[error("identified struct name suffixes exhausted")]
    StructNameExhausted,

    /// A name was set on a struct a schema minted, or a whole check confirmed.
    /// llvmkit-only: upstream has no schemas, and `StructType::setName` renames anything. A
    /// `StructOf` or a `SchemaValue` proves its struct is `%S`, and the
    /// infallible builds rest on that proof, so the name has to stay.
    #[error("the struct type {name:?} is held by a schema and has no settable name")]
    SchemaStructNameNotSettable {
        /// Name of the struct the schema holds.
        name: String,
    },

    /// An identified struct's body reaches the struct being defined. Port of
    /// `StructType::checkBody` (`lib/IR/Type.cpp`), whose message this
    /// reproduces verbatim so `LLParser::parseStructDefinition` can hand it
    /// straight to `tokError`. An anonymous identified struct has no name, and
    /// upstream's `getName()` renders empty there too.
    #[error("identified structure type '{name}' is recursive")]
    RecursiveStructBody {
        /// Name of the identified struct being defined; empty if anonymous.
        name: String,
    },

    /// A function pass requested an absent or opaque identified type. Its
    /// builder can emit local instructions but cannot define module types.
    #[error("define struct {name:?} through the module's type writer before the function pass")]
    SchemaDefinitionRequiresLayout {
        /// The first schema that would require a definition.
        name: &'static str,
    },

    /// A struct schema found an existing named struct with a different body.
    #[error("named struct {name:?} has a different body")]
    StructBodyMismatch {
        /// Name of the named struct whose existing body differs.
        name: String,
    },

    /// An operation that requires a sized type was passed a type that has
    /// no size (e.g. `function`, `label`, an opaque struct): an `alloca`,
    /// `load` or `store` whose alignment the builder would fill from the
    /// `DataLayout`, or a `SizedType` asked of an unsized type. Upstream
    /// asserts `Ty->isSized()` at the same points.
    #[error("operation requires a sized type, got unsized type {kind}")]
    UnsizedType {
        /// Kind of the unsized type that was rejected.
        kind: TypeKindLabel,
    },

    /// An operation that reads a type's size as one bit count, upstream's
    /// `unsigned BitWidth = DL.getTypeSizeInBits(T)`, was given a type whose
    /// size is a multiple of `vscale`. Upstream's implicit conversion
    /// `TypeSize::operator ScalarTy` reports a fatal error at the same point.
    #[error("operation requires a fixed bit width, got type {kind} whose size scales with vscale")]
    ScalableBitWidth {
        /// Kind of the scalable type that was rejected.
        kind: TypeKindLabel,
    },

    /// An operation that reads a type's size as one bit count was given a
    /// type wider than `u32::MAX` bits, the most a bit width can name.
    /// Upstream's `unsigned BitWidth = DL.getTypeSizeInBits(T)` narrows the
    /// 64-bit size silently and goes on with the remainder; llvmkit refuses
    /// instead of answering for a width the type does not have.
    #[error("type {kind} is {bits} bits wide, more than a bit width can hold")]
    BitWidthTooWide {
        /// Kind of the rejected type.
        kind: TypeKindLabel,
        /// The type's size in bits.
        bits: u64,
    },

    /// A type constructor was given a component type LLVM forbids in that
    /// position — `<4 x void>`, `[2 x label]`, `{ token }`, `label ()`.
    ///
    /// Upstream's constructors `assert` these rules (`FixedVectorType::get`,
    /// `ArrayType::get`, `FunctionType::FunctionType`, `PointerType::get`), and
    /// an `assert` is compiled out of a release build; `StructType::get`
    /// checks nothing, though `LLParser` refuses the same elements. The
    /// message is `LLParser`'s wording for the position, then the kind.
    #[error("{position}: {kind}")]
    InvalidTypeComponent {
        /// Where the component sits.
        position: TypePosition,
        /// The kind of the refused component type.
        kind: TypeKindLabel,
    },

    /// A named target type was given parameter counts its rule forbids —
    /// `target("aarch64.svcount", i32)`. Mirrors the errors
    /// `TargetExtType::checkParams` returns through `TargetExtType::getOrError`;
    /// the message is upstream's.
    #[error("{rule}")]
    TargetExtTypeParameters {
        /// The rule the counts break.
        rule: TargetExtParameterRule,
    },

    /// A `shufflevector` mask whose length is not a vector lane count: empty,
    /// or longer than a `u32` holds.
    ///
    /// A shuffle's result has one lane per mask element, and upstream builds
    /// that type as `VectorType::get(…, Mask.size(), …)` (the
    /// `ShuffleVectorInst` constructor, `ConstantExpr::getShuffleVector`),
    /// which asserts a non-zero `unsigned` count; llvmkit has no zero-lane
    /// vector to build.
    #[error("shufflevector mask of {len} elements is not a vector lane count")]
    InvalidShuffleMaskLength {
        /// The mask's length.
        len: usize,
    },

    /// A cast whose operand and result types `CastInst::castIsValid` refuses
    /// for its opcode — a `trunc` that widens, a `bitcast` between sizes, a
    /// vector cast that changes the element count. Each cast class's
    /// constructor (`TruncInst::TruncInst`, `BitCastInst::BitCastInst`, …,
    /// `lib/IR/Instructions.cpp`) asserts it; `LLParser::parseCast` reports
    /// it as `invalid cast opcode for cast from '…' to '…'`.
    #[error("invalid {} cast from {src} to {dst}", .opcode.keyword())]
    InvalidCast {
        /// The cast's opcode.
        opcode: CastOpcode,
        /// The kind of the operand's type.
        src: TypeKindLabel,
        /// The kind of the result type.
        dst: TypeKindLabel,
    },

    /// A known-bits query was given a value whose type is neither an integer
    /// nor a pointer, nor a vector of either — so it has no bit pattern to
    /// reason about.
    ///
    /// Mirrors the `assert((Ty->isIntOrIntVectorTy(BitWidth) ||
    /// Ty->isPtrOrPtrVectorTy()) && "Not integer or pointer type!")` at the
    /// head of `computeKnownBits` (`ValueTracking.cpp`). llvmkit takes no
    /// runtime panics in production paths, so upstream's assert is an error
    /// here — the same spelling the sibling `assert(Depth <=
    /// MaxAnalysisRecursionDepth)` already gets in that routine.
    #[error("not integer or pointer type: {kind}")]
    NotIntOrPointerType {
        /// Kind of the type that was rejected.
        kind: TypeKindLabel,
    },

    /// A value with the wrong category was passed where a specific kind was
    /// expected (e.g. an instruction handed to an API that needs a constant).
    #[error("value category mismatch: expected {expected}, got {got}")]
    ValueCategoryMismatch {
        /// The value category the API required.
        expected: ValueCategoryLabel,
        /// The value category actually supplied.
        got: ValueCategoryLabel,
    },

    /// The instruction exceeds LLVM's 27-bit operand count.
    #[error("{} exceeds LLVM's 27-bit operand count", opcode.keyword())]
    TooManyInstructionOperands {
        /// Instruction whose operand list would overflow.
        opcode: Opcode,
    },

    /// The parameter types plus the return type do not fit in LLVM's
    /// unsigned count of contained types.
    #[error("function parameters and return type exceed LLVM's contained type limit")]
    TooManyFunctionParameters,

    /// The call's operand bundle descriptors exceed LLVM's unsigned
    /// descriptor byte count, even if the bundles have no inputs.
    #[error("operand bundles exceed LLVM's descriptor byte limit")]
    TooManyOperandBundles,

    /// A function argument or PHI incoming index is out of range.
    #[error("argument index {index} out of range (have {count})")]
    ArgumentIndexOutOfRange {
        /// The requested slot.
        index: usize,
        /// The actual number of arguments or incoming values.
        count: usize,
    },

    /// `extractvalue` / `insertvalue` indexed past the end of an array or
    /// struct's element list. Mirrors `ExtractValueInst::getIndexedType`
    /// (`lib/IR/Instructions.cpp`), which rejects out-of-range indices
    /// rather than clamping them.
    #[error("aggregate index {index} out of range (have {count})")]
    AggregateIndexOutOfRange {
        /// The out-of-range aggregate index that was requested.
        index: u32,
        /// The number of elements in the indexed array or struct.
        count: u64,
    },

    /// A `getelementptr` index sequence does not index into the source
    /// element type: a struct index that is not a constant `i32` in range,
    /// or an index that walks past a non-aggregate. Mirrors
    /// `GetElementPtrInst::getIndexedType` returning null (`LLParser`
    /// "invalid getelementptr indices").
    #[error("invalid getelementptr indices for the source type")]
    GepInvalidIndices,

    /// A typed function facade was requested with a parameter tuple whose arity
    /// does not match the function signature.
    #[error("function parameter count mismatch: expected {expected}, got {got}")]
    FunctionParameterCountMismatch {
        /// The arity the function signature declares.
        expected: u32,
        /// The arity of the parameter tuple that was supplied.
        got: usize,
    },

    /// A call/invoke/callbr site passed a wrong number of arguments for its
    /// callee's signature. Mirrors the `CallInst::init` /
    /// `CallBrInst::init` `NDEBUG` assertion ("Calling a function with a
    /// bad signature!", `lib/IR/Instructions.cpp`) and
    /// `Verifier::visitCallBase`'s authoritative arity check: a
    /// non-vararg callee requires an exact match, a vararg callee
    /// requires at least as many arguments as declared parameters.
    #[error("call argument count mismatch: expected {expected}, got {got}")]
    CallArgumentCountMismatch {
        /// The parameter count the callee's signature declares.
        expected: usize,
        /// The number of arguments actually passed.
        got: usize,
    },

    /// A call/invoke/callbr site passed an argument whose type does not
    /// exactly match the callee's parameter type at that position.
    /// Mirrors the same `CallInst::init` assertion and
    /// `Verifier::visitCallBase`'s per-argument type check. Both sides
    /// carry the IR-textual rendering of the type (`Type`'s `Display`,
    /// e.g. `i32`), not just its kind, so same-kind mismatches such as
    /// i8-vs-i32 stay distinguishable — the way `LLParser::parseCall`'s
    /// "argument is not of expected type 'i32'" spells the full type.
    #[error("call argument #{index} type mismatch: expected {expected}, got {got}")]
    CallArgumentTypeMismatch {
        /// Zero-based position of the mismatched argument.
        index: usize,
        /// IR-textual rendering of the callee's parameter type at `index`.
        expected: String,
        /// IR-textual rendering of the argument type actually passed.
        got: String,
    },

    /// A typed function facade ([`crate::TypedFunctionValue`]) was requested
    /// to wrap a raw function whose signature is variadic. The fixed-arity
    /// facade cannot represent a `...` tail; use
    /// [`crate::function_signature::TypedVarArgsFunctionValue`] instead.
    #[error("typed function facade does not accept a variadic signature")]
    UnexpectedVarArgsSignature,

    /// A varargs typed function facade
    /// ([`crate::function_signature::TypedVarArgsFunctionValue`]) was
    /// requested to wrap a raw function whose signature is not variadic.
    #[error("varargs typed function facade requires a variadic signature")]
    MissingVarArgsSignature,

    /// A function-declaring constructor (`add_typed_function`,
    /// `add_function_dyn`, …) saw a name already bound at module scope.
    #[error("a function named {name:?} already exists in this module")]
    DuplicateFunctionName {
        /// The function name that is already bound at module scope.
        name: String,
    },

    /// Installing a global-scope symbol (global variable, alias, or
    /// ifunc) saw a name already bound at module scope. Global variables,
    /// aliases, and ifuncs share the module's global-symbol namespace, so
    /// this one variant covers all three.
    #[error("a global named {name:?} already exists in this module")]
    DuplicateGlobalName {
        /// The global-scope name that is already bound at module scope.
        name: String,
    },

    /// [`Value::set_name`](crate::Value::set_name) was handed a name for a
    /// value `Value::setNameImpl` asserts no name may be given to, or a name
    /// it asserts no value may carry. llvmkit refuses where upstream asserts,
    /// and the value keeps the name it had.
    #[error("{reason}: {name:?}")]
    InvalidValueName {
        /// The name the caller asked for.
        name: String,
        /// Which of `setNameImpl`'s assertions the request breaks.
        reason: InvalidValueNameReason,
    },

    /// [`GlobalAliasBuilder::build`](crate::GlobalAliasBuilder::build) found
    /// the type this module's arena records for the aliasee different from the
    /// type the aliasee's handle carried.
    ///
    /// No caller input reaches this. `build` first refuses an aliasee from
    /// another module with [`ForeignValueId`](Self::ForeignValueId), so the
    /// slot it reads names the value the handle named. What is left is a handle
    /// whose cached type disagrees with its value's, and a caller cannot choose
    /// the type a handle carries: `TypeSlot` has a private field and its only
    /// constructor, `TypeSlot::from_index`, is crate-private. llvmkit does not
    /// otherwise prove that every handle it builds carries its value's own
    /// type, which is why this comparison is made rather than trusted. It
    /// stays an error because this crate takes no runtime panics in production
    /// paths; [`IrError::blame`] answers [`Blame::LlvmkitInvariant`].
    #[error("alias aliasee type changed before build")]
    AliaseeTypeChangedBeforeBuild,

    /// The ifunc twin of
    /// [`AliaseeTypeChangedBeforeBuild`](Self::AliaseeTypeChangedBeforeBuild):
    /// [`GlobalIfuncBuilder::build`](crate::GlobalIfuncBuilder::build) found
    /// the resolver's type different from the type its handle carried when the
    /// builder was created. Beyond caller input for the same reasons, and
    /// blamed on llvmkit the same way.
    #[error("ifunc resolver type changed before build")]
    IfuncResolverTypeChangedBeforeBuild,

    /// A reserved `llvm.*` name is absent from the generated LLVM intrinsic table.
    #[error("unknown intrinsic `{name}`")]
    UnknownIntrinsic {
        /// The `llvm.*` name absent from the generated intrinsic table.
        name: String,
    },

    /// Ordinary function construction attempted to use a generated intrinsic name.
    #[error(
        "intrinsic name `{name}` is reserved; use Globals::get_or_insert_intrinsic_declaration"
    )]
    ReservedIntrinsicName {
        /// The reserved intrinsic name that ordinary construction attempted.
        name: String,
    },

    /// A known intrinsic's name, overload suffix, or function signature is invalid.
    #[error("intrinsic `{name}` signature mismatch")]
    IntrinsicSignatureMismatch {
        /// Name of the intrinsic whose signature could not be satisfied.
        name: String,
    },

    /// `IrBuilder::ret` was given a value whose type does not
    /// match the function's declared return type.
    #[error("return type mismatch: function returns {expected}, got {got}")]
    ReturnTypeMismatch {
        /// The type kind the function is declared to return.
        expected: TypeKindLabel,
        /// The type kind of the value passed to `ret`.
        got: TypeKindLabel,
    },

    /// An immediate value does not fit in the destination integer type.
    #[error("immediate {value} does not fit in {bits} bits")]
    ImmediateOverflow {
        /// The immediate value that does not fit.
        value: u128,
        /// Bit width of the destination integer type.
        bits: u32,
    },
    /// A builder method was called with arguments that violate
    /// LangRef invariants the type system can't catch (e.g. `exact`
    /// flag on `add`, non-power-of-two alignment).
    #[error("invalid operation: {message}")]
    InvalidOperation {
        /// Human-readable description of the violated LangRef invariant.
        message: &'static str,
    },
    /// A single-bundle lookup (`CallInst::operand_bundle` and its
    /// `InvokeInst` / `CallBrInst` twins) asked for a tag the call site
    /// carries more than once. Upstream's `CallBase::getOperandBundle`
    /// (`IR/InstrTypes.h`) asserts `countOperandBundlesOfType(ID) < 2`; the
    /// IR itself is valid, since the verifier rejects a repeated bundle only
    /// for the tags it knows (`Verifier::visitCallBase`). Read every bundle
    /// with `operand_bundles()` instead.
    #[error(
        "the call site carries more than one operand bundle tagged \"{}\"",
        crate::asm_writer::operand_bundle_tag_name(.tag)
    )]
    DuplicateOperandBundle {
        /// The tag the call site carries more than once.
        tag: OperandBundleTag,
    },
    /// A `.ll` keyword did not name any variant of the enum it was parsed
    /// into — the error of the [`FromStr`](core::str::FromStr) family
    /// ([`Linkage`](crate::Linkage), [`Visibility`](crate::Visibility),
    /// [`AtomicOrdering`](crate::AtomicOrdering),
    /// [`CallingConv`](crate::CallingConv), …).
    ///
    /// `target` names the type that rejected it, so one message serves the
    /// whole family without each enum inventing its own error. Mirrors the
    /// shape of `LLParser`'s `error(Loc, "invalid ... keyword")` diagnostics —
    /// upstream's parser reaches the same dead end from its generated keyword
    /// tables.
    #[error("invalid {target} keyword '{keyword}'")]
    InvalidKeyword {
        /// The type that rejected the keyword, e.g. `"linkage"`.
        target: &'static str,
        /// The unrecognized keyword text.
        keyword: String,
    },
    /// A raw numeric discriminant did not name any variant of the enum it was
    /// converted into — the error of the [`TryFrom`] family that pairs with
    /// each enum's `from_raw` const constructor
    /// ([`IntPredicate`](crate::IntPredicate),
    /// [`FloatPredicate`](crate::FloatPredicate)). `from_raw` stays the
    /// `const fn` path and returns [`Option`]; `TryFrom` is the `?`-friendly
    /// one and says which value was rejected.
    #[error("invalid {target} discriminant {value}")]
    InvalidDiscriminant {
        /// The type that rejected the value, e.g. `"icmp predicate"`.
        target: &'static str,
        /// The rejected raw discriminant, widened to the largest raw width in
        /// the family so one variant serves them all.
        value: u64,
    },
    /// A textual optimization level did not match LLVM's built-in aliases.
    #[error("invalid optimization level '{level}'")]
    InvalidOptimizationLevel {
        /// The unrecognized optimization-level text.
        level: String,
    },
    /// A textual pass or pipeline name contains invalid syntax.
    #[error("invalid pass pipeline name '{name}'")]
    InvalidPassPipelineName {
        /// The pass or pipeline name containing invalid syntax.
        name: String,
    },
    /// A textual pass pipeline has invalid delimiter nesting. Upstream's
    /// "invalid pipeline" (`PassBuilder::parsePassPipeline`).
    #[error("invalid pipeline '{pipeline}'")]
    InvalidPassPipeline {
        /// The pipeline string with invalid delimiter nesting.
        pipeline: String,
    },
    /// A textual pipeline names a pass the registry has no entry for at the
    /// layer it is resolved at. Upstream's "unknown module pass" / "unknown
    /// function pass" (`PassBuilder::parseModulePass`, `parseFunctionPass`).
    #[error("unknown {layer} pass '{name}'")]
    UnknownPass {
        /// The layer the name was resolved at.
        layer: PassLayer,
        /// The unknown name.
        name: String,
    },
    /// A function pipeline's first name is not a function-layer name.
    /// Upstream's "unknown function pass '…' in pipeline '…'"
    /// (`PassBuilder::parsePassPipeline(FunctionPassManager &, StringRef)`).
    #[error("unknown function pass '{name}' in pipeline '{pipeline}'")]
    UnknownFunctionPassInPipeline {
        /// The pipeline's first name.
        name: String,
        /// The whole pipeline text.
        pipeline: String,
    },
    /// A module pipeline's first name belongs to no layer. Upstream's
    /// "unknown pass name" / "unknown pipeline name"
    /// (`PassBuilder::parsePassPipeline(ModulePassManager &, StringRef)`).
    #[error("unknown {kind} name '{name}'")]
    UnknownPipelineEntry {
        /// Whether the name carried an inner pipeline.
        kind: PipelineEntryKind,
        /// The pipeline's first name.
        name: String,
    },
    /// A pass that is not a pass manager was given an inner pipeline.
    /// Upstream's "invalid use of '…' pass as … pipeline".
    #[error("invalid use of '{name}' pass as {layer} pipeline")]
    PassUsedAsPipeline {
        /// The layer the name was resolved at.
        layer: PassLayer,
        /// The pass name.
        name: String,
    },
    /// `function<no-rerun>(…)` in a module pipeline. Upstream's message,
    /// from `PassBuilder::parseModulePass`.
    #[error("cannot have a no-rerun module to function adaptor")]
    NoRerunFunctionAdaptor,
    /// A pass pipeline nests past one of llvmkit's nesting bounds: text or a
    /// parsed element past [`crate::MAX_PASS_PIPELINE_NESTING`] parentheses,
    /// or a composed `Dyn` pipeline past
    /// [`crate::MAX_COMPOSED_PASS_PIPELINE_NESTING`] levels. Upstream has no
    /// bound: its recursive parse, run and teardown exhaust the stack first.
    #[error("pass pipeline nests {bound}")]
    PassPipelineTooDeep {
        /// The bound it passed.
        bound: PipelineNestingBound,
    },
    /// A textual pipeline names a pass manager upstream accepts and llvmkit
    /// does not model (no CGSCC, loop or machine-function layer).
    #[error("pass manager '{manager}' is not modeled")]
    UnmodeledPassManager {
        /// The pass manager named.
        manager: UnmodeledPassManager,
    },
    /// A typed handler must be run through a pass driver.
    #[error("typed handler requires the pass driver")]
    PassRequiresManagedExecution,
    /// The module's cache generation counter has no successor.
    #[error("module verification generation is exhausted")]
    VerificationGenerationExhausted,
    /// The IR edit revision has no successor.
    #[error("module edit revision is exhausted")]
    EditRevisionExhausted,
    /// The module cannot issue another distinct SSA session or declaration scope.
    #[error("module SSA identity counter is exhausted")]
    SsaIdentityExhausted,
    /// A structural change began but failed to complete.
    #[error("an interrupted IR mutation must be repaired before continuing")]
    MutationInterrupted,
    /// A formatting callback attempted to change the module being printed.
    #[error("cannot mutate a module while printing its assembly")]
    MutationWhilePrinting,
    /// Synthetic debug information exhausted its LLVM-sized numbering.
    #[error("synthetic debug information numbering is exhausted")]
    DebugifyCounterExhausted,
    /// The skip message from debugify could not be written.
    #[error("could not write the debugify diagnostic: {kind}")]
    DebugifyOutput {
        /// The I/O failure reported by the host.
        kind: ErrorKind,
    },
    /// A callback attachment does not encode a 64-bit callee operand index.
    #[error("invalid callback callee metadata")]
    InvalidCallbackCalleeMetadata,
    /// An analysis result was requested before its analysis pass was registered.
    #[error("analysis {name} is not registered")]
    AnalysisNotRegistered {
        /// Type name of the analysis that was never registered.
        name: &'static str,
    },
    /// An invalidator asked for a cached analysis result that is absent, or a
    /// `Requires` list's `collect` ran without its `prefetch`.
    #[error("analysis {name} is not cached")]
    AnalysisNotCached {
        /// Type name of the analysis whose cached result is absent.
        name: &'static str,
    },
    /// The IR changed after an edit plan recorded its analysis premise.
    #[error("the analysis premise of this edit is stale")]
    StaleAnalysis,
    /// Writing an alias evaluation report failed.
    #[error("could not write the alias analysis evaluator report: {kind}")]
    AliasEvaluationOutput {
        /// The I/O failure reported by the host.
        kind: ErrorKind,
    },
    /// Writing MemorySSA annotations failed.
    #[error("could not write the MemorySSA report: {kind}")]
    MemorySsaOutput {
        /// The I/O failure reported by the host.
        kind: ErrorKind,
    },
    /// A MemorySSA graph disagrees with verified IR.
    #[error(transparent)]
    MemorySsaVerification(#[from] MemorySsaViolation),
    /// A provider requested a result that is already being computed on
    /// this subject, directly or through a dependency.
    #[error("analysis {name} depends on its own unfinished result")]
    AnalysisDependencyCycle {
        /// Type name of the provider whose query closed the cycle.
        name: &'static str,
    },
    /// While invalidating, a result's `invalidate` hook asked, directly or
    /// through the results it asked in turn, whether its own analysis's
    /// result is invalidated: a dependency cycle. Upstream asserts on it
    /// (`Invalidator::invalidateImpl`, "likely indicates a dependency cycle").
    #[error("analysis {name} depends on itself while it is invalidated")]
    AnalysisInvalidationCycle {
        /// Type name of the analysis asked for while its own hook ran.
        name: &'static str,
    },
    /// An analysis manager ran analysis `name`, inserted the result into its
    /// cache, and could not read that result straight back.
    ///
    /// No caller input reaches this. The read uses the key the insert just
    /// used; nothing runs between the two but instrumentation callbacks, which
    /// receive only the analysis name; and the result was boxed by the
    /// operations registered under that analysis's own `TypeId`, so the
    /// downcast names the type they produced. [`IrError::blame`] therefore
    /// answers [`Blame::LlvmkitInvariant`]. Distinct from
    /// [`AnalysisNotCached`](Self::AnalysisNotCached), which a caller can
    /// provoke.
    #[error("analysis {name} was cached, but its result could not be read back")]
    AnalysisResultMissingAfterCaching {
        /// Type name of the analysis whose freshly cached result could not be
        /// read.
        name: &'static str,
    },
    /// IR validation failure detected by [`Module::verify`](crate::Module::verify) /
    /// [`Module::verify_borrowed`](crate::Module::verify_borrowed). The
    /// `rule` discriminator names the LangRef invariant that was
    /// violated; `function` / `block` carry diagnostic context, and
    /// `message` **begins with upstream's own `Check` literal**, verbatim, so
    /// a `llvm/test/Verifier/*.ll` fixture can be driven by its `CHECK` lines;
    /// llvmkit's extra detail follows in parentheses. See [`VerifierRule`] for
    /// the split between the two, and for the rules that have no upstream
    /// literal to carry.
    #[error("verifier: {rule}: {message}")]
    VerifierFailure {
        /// The LangRef invariant that was violated.
        rule: VerifierRule,
        /// What the finding was raised about. A partition, not two
        /// independent `Option`s — see [`VerifierSubject`] for the two states
        /// the old pair could spell and should not have.
        subject: VerifierSubject,
        /// `Verifier::CheckFailed`'s own literal for the failing `Check`,
        /// followed by llvmkit's detail in parentheses where it has any.
        message: String,
    },

    /// [`crate::SsaBuilder`] read a strict (non-poison) variable on a path
    /// that reaches function entry without a preceding write. Mirrors the
    /// "use of undefined value" outcome of Braun et al. 2013's on-the-fly
    /// SSA construction when the caller declared the variable without
    /// opting into poison-on-undef.
    #[error("use of undefined SSA variable {variable:?} in block {block:?}")]
    SsaUseOfUndefinedVariable {
        /// Name of the variable read on a path with no preceding write.
        variable: String,
        /// Name of the block where the undefined read occurred.
        block: String,
    },

    /// One of [`crate::SsaBuilder`]'s terminator methods (`br` / `cond_br`
    /// / `switch`) recorded an incoming edge against a destination block
    /// that was already sealed at the time the edge was added. Braun's
    /// algorithm requires every predecessor edge to be recorded before
    /// the block is sealed.
    #[error("branch to already-sealed SSA block {block:?}")]
    SsaBranchToSealedBlock {
        /// Name of the destination block that was already sealed.
        block: String,
    },

    /// Two cases in a checked switch share the same integer value.
    #[error("Duplicate integer as switch case")]
    DuplicateSwitchCase,

    /// [`crate::SsaBuilder::seal_block`] was called twice on the same
    /// block.
    #[error("SSA block {block:?} is already sealed")]
    SsaBlockAlreadySealed {
        /// Name of the block that was sealed a second time.
        block: String,
    },

    /// An [`crate::SsaBuilder`] operation required a block that has not
    /// yet received its terminator (still open for phi head-insertion or
    /// further construction) but found one whose insertion capability was
    /// already consumed by a terminator.
    #[error("SSA block {block:?} is already filled (terminated)")]
    SsaBlockAlreadyFilled {
        /// Name of the block whose insertion capability was already consumed.
        block: String,
    },

    /// [`crate::SsaBuilder`] required a block to be filled (terminated)
    /// before proceeding, but the block has no terminator yet.
    #[error("SSA block {block:?} is not yet filled (unterminated)")]
    SsaUnfilledBlock {
        /// Name of the block that still lacks a terminator.
        block: String,
    },

    /// An [`crate::ssa_builder::IntVariable`] / `FloatVariable` /
    /// `PointerVariable` handle was used against a different
    /// [`crate::SsaBuilder`] than the one that declared it.
    #[error("SSA variable belongs to a different SsaBuilder")]
    SsaForeignVariable,

    /// An [`crate::ssa_builder::SsaBlock`] handle was used against a
    /// different [`crate::SsaBuilder`] than the one that created it.
    #[error("SSA block belongs to a different SsaBuilder")]
    SsaForeignBlock,

    /// A resumed [`crate::SsaBuilder`] found a predecessor edge missing
    /// from its saved state or missing from the current CFG.
    #[error("saved SSA predecessor edges differ from the current control-flow graph")]
    SsaPredecessorsChanged,

    /// A storable value id (e.g. [`crate::IntValueId`]) was resolved against a
    /// different [`Module`](crate::Module) than the one that minted it. The
    /// id's module tag did not match the target module, so it cannot name a
    /// value there. Raised by the fallible operand conversions
    /// ([`IntoIntValue`](crate::IntoIntValue) /
    /// [`IntoFloatValue`](crate::IntoFloatValue) /
    /// [`IntoPointerValue`](crate::IntoPointerValue)) when handed a foreign id.
    ///
    /// Raised for a value or constant *handle* from another module too, by the
    /// APIs that keep only the handle's slot, which names a different value —
    /// or nothing — in this module's arena: the global, alias and ifunc
    /// builders, [`GlobalEditor::set_initializer`](crate::GlobalEditor::set_initializer),
    /// [`GlobalEditor::set_aliasee`](crate::GlobalEditor::set_aliasee),
    /// [`GlobalEditor::set_resolver`](crate::GlobalEditor::set_resolver) and
    /// [`LayoutToken::metadata_constant`](crate::LayoutToken::metadata_constant). And
    /// for a block of another module by every builder-positioning entry —
    /// [`IrBuilder::at_end`](crate::IrBuilder::at_end),
    /// [`BasicBlock::builder`](crate::BasicBlock::builder),
    /// [`IrBuilder::try_position_at_end`](crate::IrBuilder::try_position_at_end),
    /// [`IrBuilder::position_at_end_dyn`](crate::IrBuilder::position_at_end_dyn)
    /// and [`IrBuilder::restore_insert_point`](crate::IrBuilder::restore_insert_point).
    /// A layout edit raises it for a second handle (a `dest` block, an
    /// anchor) of another module than the edited one; a token of another
    /// module is [`Self::ForeignLayoutToken`].
    #[error("value belongs to a different Module")]
    ForeignValueId,

    /// An instruction or block was erased after this identity was issued.
    /// Detaching an instruction keeps its identity live.
    #[error("IR value has been erased")]
    ErasedValueId,

    /// The block remains live, but its original typed parameter list changed.
    #[error("the block's typed parameter list has been retired")]
    RetiredBlockParameters,

    /// Retiring a definition with outstanding uses would leave dangling operands.
    #[error("instruction still has uses")]
    InstructionStillUsed,

    /// Removing this instruction would leave its debug records without a
    /// following instruction to own them.
    #[error("cannot remove the last instruction while it has debug records")]
    TrailingDebugRecords,

    /// The stored value does not have the category the ID denotes.
    #[error("ID category does not match stored value")]
    ValueIdKindMismatch,

    /// Verification found an unfinished parser reference in reachable IR.
    #[error("unresolved forward-reference placeholder")]
    UnresolvedForwardReference,

    /// A use cannot represent this operand's position.
    #[error("instruction operand index exceeds u32::MAX")]
    OperandIndexOverflow,

    /// A layout edit was handed a [`LayoutToken`](crate::LayoutToken) that is
    /// not the token of the edited handle's module. Raised by the ten edits
    /// that take one — `Instruction::erase_from_parent`,
    /// `detach_from_parent`, `move_before`, `move_after`, `insert_before`,
    /// `insert_after`, `append_to`, and `BasicBlock::split_at`,
    /// `split_before`, `splice_into` — before any other check, so it names
    /// the token argument and no handle. Two modules of one shared brand
    /// (every `Module::dynamic` is `DynBrand`) have tokens of one type, so
    /// only the module tag tells them apart (D7).
    #[error("layout token belongs to another module")]
    ForeignLayoutToken,

    /// An instruction that is in no block was handed to an API that needs the
    /// block it sits in — the anchor of
    /// [`IrBuilder::position_before`](crate::IrBuilder::position_before), or
    /// the `other` of [`Instruction::move_before`](crate::Instruction::move_before)
    /// and its siblings.
    ///
    /// `Instruction::getParent` is null for an instruction created without an
    /// insert position and for one `Instruction::removeFromParent` took out of
    /// its block; upstream's callers dereference it, so this is llvmkit
    /// answering what upstream leaves undefined (D10).
    #[error("instruction is in no basic block")]
    InstructionHasNoParent,

    /// A type handle minted by one [`Module`](crate::Module) reached an API of
    /// another that would store its slot. Each module interns types in its own
    /// arena, so the slot would name a different type there, or nothing.
    ///
    /// The type twin of [`ForeignValueId`](Self::ForeignValueId): two modules
    /// sharing a brand (`DynBrand`, or a re-issued named brand) accept each
    /// other's [`Type`](crate::Type) handles without a type error, and the
    /// module tag is what refuses them. Raised by the global, alias and ifunc
    /// builders for a value type from another module.
    #[error("type belongs to a different Module")]
    ForeignType,

    /// A [`MetadataId`](crate::MetadataId) named nothing in the target
    /// [`Module`](crate::Module) — the id's tag matched, but its slot is past
    /// the end of the arena.
    ///
    /// Raised by [`LayoutToken::metadata_set`](crate::LayoutToken::metadata_set) and
    /// [`LayoutToken::metadata_as_value`](crate::LayoutToken::metadata_as_value). A
    /// *foreign* id is [`ForeignMetadataId`](Self::ForeignMetadataId) instead:
    /// the tag separates the two cases, so an in-range slot from another module
    /// is rejected rather than silently mis-resolved.
    ///
    /// Not a caller outcome: an id whose tag matches was minted by this module
    /// from a slot its append-only arena had just handed out, so
    /// [`IrError::blame`] answers [`Blame::LlvmkitInvariant`].
    #[error("metadata slot {index} names nothing in this Module (holds {len})")]
    UnknownMetadataSlot {
        /// The index that was out of range.
        index: usize,
        /// How many entries the target store actually holds.
        len: usize,
    },

    /// A [`MetadataId`](crate::MetadataId) was used against a different
    /// [`Module`](crate::Module) than the one that minted it. The id's module
    /// tag did not match the target module, so it cannot name a node there.
    ///
    /// The metadata twin of [`ForeignValueId`](Self::ForeignValueId), raised by
    /// every module-level metadata API that accepts an id
    /// ([`LayoutToken::metadata_tuple`](crate::LayoutToken::metadata_tuple),
    /// [`metadata_node`](crate::LayoutToken::metadata_node),
    /// [`metadata_set`](crate::LayoutToken::metadata_set),
    /// [`named_metadata_add_operand`](crate::LayoutToken::named_metadata_add_operand),
    /// …) and by the attachment setters
    /// ([`Module::set_instruction_metadata`](crate::Module::set_instruction_metadata),
    /// [`push_instruction_debug_record`](crate::LayoutToken::push_instruction_debug_record), and
    /// the `FunctionValue` / global siblings).
    #[error("metadata id belongs to a different Module")]
    ForeignMetadataId,

    /// A [`NamedMetadataId`](crate::NamedMetadataId) was used against a
    /// different [`Module`](crate::Module) than the one that minted it. The
    /// id's module tag did not match the target module, so it cannot name a
    /// node there.
    ///
    /// The named-metadata twin of
    /// [`ForeignMetadataId`](Self::ForeignMetadataId), raised by
    /// [`LayoutToken::named_metadata_add_operand`](crate::LayoutToken::named_metadata_add_operand)
    /// when the *id* (rather than the operand) is foreign. The lookup,
    /// [`Module::named_metadata_get`](crate::Module::named_metadata_get),
    /// returns `None` for a foreign id instead.
    #[error("named metadata id belongs to a different Module")]
    ForeignNamedMetadataId,

    /// A [`ComdatRef`](crate::ComdatRef) minted by one
    /// [`Module`](crate::Module) was attached to a global variable or function
    /// of another. A global stores its comdat by name, and that name names
    /// nothing in this module's comdat table — so the attachment would vanish
    /// from the printed module — or names a different comdat that happens to
    /// share it.
    ///
    /// The comdat twin of [`ForeignValueId`](Self::ForeignValueId): two modules
    /// sharing a brand (`DynBrand`, or a re-issued named brand) accept each
    /// other's `ComdatRef` handles without a type error, and the module tag is
    /// what refuses them. Raised by
    /// [`GlobalEditor::set_comdat`](crate::GlobalEditor::set_comdat),
    /// [`FunctionEditor::set_comdat`](crate::FunctionEditor::set_comdat) and the
    /// `build` of the global and function builders.
    #[error("comdat belongs to a different Module")]
    ForeignComdat,

    /// [`crate::SsaState::for_function`] was given a function that
    /// already has a body. The layer must observe every CFG edge from
    /// birth (Braun's algorithm needs to see every `br` as it is
    /// recorded), so grafting onto a partially-built function is
    /// rejected.
    #[error("SsaBuilder requires a function with no existing basic blocks")]
    SsaFunctionHasBlocks,

    /// A [`crate::SsaBuilder`] was minted over an [`crate::SsaState`]
    /// that was opened for a *different* function. The state carries
    /// Braun bookkeeping keyed to one function's blocks, so pairing it
    /// with another would append blocks nowhere near the recorded edges.
    #[error("SsaState was opened for a different function")]
    SsaForeignFunction,

    /// An [`crate::SsaBuilder`] operation that needs an insertion point
    /// was called while the cursor was empty — either before the first
    /// [`switch_to_block`](crate::SsaBuilder::switch_to_block) or after a
    /// terminator cleared it.
    ///
    /// This is the *runtime rendering of a static law*: before llvmkit
    /// 2.0 cycle D the SSA layer carried an `Unpositioned`/`Positioned`
    /// type-state, so this case was an `E0599`. It became a runtime error
    /// on the on-the-fly SSA layer only (the crate's `_dyn` convention),
    /// because that layer's whole purpose is authoring a CFG discovered
    /// at run time — see `ssa_builder.rs`'s module docs. The plain
    /// [`IrBuilder`](crate::IrBuilder) keeps its static positioning
    /// type-state untouched.
    #[error("SsaBuilder has no current block; call switch_to_block first")]
    SsaUnpositioned,

    /// A phi already has an entry for this predecessor block with a
    /// different value; a second, differing entry is meaningless in any
    /// CFG. Same-block same-value duplicates are legal (multi-edges from
    /// `switch`). Mirrors the class of upstream bug llvm/llvm-project#196954,
    /// enforced at the edge-add call site rather than deferred to
    /// [`Module::verify`](crate::Module::verify)'s `AmbiguousPhi` rule.
    #[error("phi already has an entry for block %{block} with a different value")]
    AmbiguousPhiIncoming {
        /// Printed name of the predecessor block.
        block: String,
    },

    /// A block-argument branch supplied a number of arguments that does not
    /// match the target block's parameter (leading-phi) count. The branch
    /// carries exactly one value per target parameter; a differing count is
    /// rejected at the branch builder rather than deferred to
    /// [`Module::verify`](crate::Module::verify).
    #[error("phi argument arity mismatch: target expects {expected}, got {got}")]
    PhiArgArityMismatch {
        /// Number of parameters (leading head-phis) the target block declares.
        expected: usize,
        /// Number of arguments the branch supplied.
        got: usize,
    },

    /// A phi inserted through
    /// [`FnReshape::insert_phi`](crate::FnReshape::insert_phi) names an incoming
    /// value that does not dominate the CFG edge it flows in on: the value is
    /// defined in `value_block`, which does not dominate the predecessor
    /// `pred_block` the incoming enters from. Because a `ReshapeCfg` pass sees a
    /// complete CFG, this SSA-dominance obligation is witnessed at the insertion
    /// call (against the repaired dominator tree) rather than deferred to
    /// [`Module::verify`](crate::Module::verify)'s `verifyDominatesUse` rule.
    #[error(
        "phi incoming value defined in %{value_block} does not dominate its edge from predecessor %{pred_block}"
    )]
    PhiIncomingNotDominating {
        /// Printed name of the block that defines the offending incoming value.
        value_block: String,
        /// Printed name of the predecessor block the incoming edge enters from.
        pred_block: String,
    },

    /// A phi's operands are inconsistent with its result type or CFG edges.
    #[error(transparent)]
    PhiCoherence(#[from] PhiCoherenceViolation),

    /// Module construction failed. Named constructors return [`BrandError`].
    /// [`Module::dynamic`](crate::Module::dynamic) can only run out of identities
    /// and returns [`ModuleIdExhausted`]. Both errors widen here with `?`.
    #[error(transparent)]
    Brand(#[from] BrandError),

    /// A `target datalayout` string failed to parse — see [`DataLayoutError`]
    /// for its single outcome.
    ///
    /// This is a *wrapper*, and the distinction is the whole point of the
    /// split. [`DataLayout::parse`](crate::DataLayout::parse) returns the
    /// narrow [`DataLayoutError`] directly, so code that handles a parse
    /// failure needs no arm for the 54 outcomes a layout string cannot
    /// produce. This variant exists only so a caller whose function already
    /// returns [`IrResult`] can widen with `?` when it does not want to
    /// distinguish — the crate-level-error idiom in `AGENTS.md`, "wrap
    /// third-party errors with `#[from]` so `?` works".
    ///
    /// Renders transparently, so the text is [`DataLayoutError`]'s and the
    /// two spellings cannot drift.
    ///
    /// It replaces the former flat `InvalidDataLayout` variant, whose
    /// presence here is what let `DataLayout::parse` declare 55 outcomes for
    /// an operation with one.
    #[error(transparent)]
    DataLayout(#[from] DataLayoutError),
    /// A constant that cannot be built as asked; see [`ConstantError`].
    #[error(transparent)]
    Constant(#[from] ConstantError),
    /// An instruction the builder cannot create or position as asked; see
    /// [`BuilderError`].
    #[error(transparent)]
    Builder(#[from] BuilderError),
    /// A basic-block operation refused for where its block or instruction is;
    /// see [`BlockError`].
    #[error(transparent)]
    Block(#[from] BlockError),
    /// A CFG edit the edited terminator cannot take; see [`CfgEditError`].
    #[error(transparent)]
    CfgEdit(#[from] CfgEditError),
    /// An atomic CFG plan failed validation.
    #[error(transparent)]
    CfgPlan(#[from] crate::CfgPlanError),
    /// A phi batch declaration cannot be resolved.
    #[error(transparent)]
    PhiBatch(#[from] PhiInsertionError),
    /// A request to change a PHI incoming value did not match the live PHI.
    #[error(transparent)]
    PhiEdit(#[from] PhiEditError),
    /// An operand occurrence could not be replaced through a body editor.
    #[error(transparent)]
    OperandEdit(#[from] OperandEditError),
    /// An SSA definition could not be registered for repair.
    #[error(transparent)]
    SsaRepair(#[from] crate::SsaRepairError),
    /// An instruction cannot be cloned at the requested position.
    #[error(transparent)]
    InstructionClone(#[from] InstructionCloneError),
    /// A clone of a same-function region failed validation.
    #[error(transparent)]
    RegionClone(#[from] crate::RegionCloneError),
}

impl IrError {
    /// Whether this failure indicates a bug in llvmkit.
    ///
    /// One exhaustive match, deliberately: a new variant is a compile error
    /// here, which is the only thing that keeps the classification honest. The
    /// nested errors answer for themselves.
    ///
    /// [`Blame::LlvmkitInvariant`] only where no caller input could have
    /// produced the variant — llvmkit reached a state it had promised was
    /// impossible. Blame is a property of the *variant*, since that is all this
    /// method sees, so a site no caller can reach raises a variant of its own
    /// rather than sharing one with caller-reachable sites: a shared variant
    /// would have to answer [`Blame::UsageError`] and under-report the bug.
    /// Over-claiming an llvmkit bug sends users to report their own mistakes
    /// against it.
    pub fn blame(&self) -> Blame {
        match self {
            // llvmkit failing its own promise. A `MetadataId` is minted only
            // by the module whose tag it carries (`MetadataId::from_raw` is
            // crate-private), from a slot `MetadataStore` had just appended,
            // and `ModuleId::fresh` never re-issues a tag. So once
            // `metadata_slot_of`'s tag check has passed, a slot past the end
            // of the arena is not something a caller can hand in.
            Self::UnknownMetadataSlot { .. } => Blame::LlvmkitInvariant,

            // The same, for the sites split out of `AnalysisNotCached` and
            // `InvalidOperation` so that neither shares a variant with a
            // caller-reachable site. Each variant's rustdoc states why no
            // caller input reaches it.
            Self::AnalysisResultMissingAfterCaching { .. }
            | Self::MemorySsaVerification(_)
            | Self::AliaseeTypeChangedBeforeBuild
            | Self::IfuncResolverTypeChangedBeforeBuild => Blame::LlvmkitInvariant,

            // The caller's operand has the wrong type, width, length, address
            // space or value category. `InvalidIntegerWidth` is a bound LLVM
            // itself imposes — upstream's usage class folds bounds in.
            Self::InvalidIntegerWidth { .. }
            | Self::TypeMismatch { .. }
            | Self::TypeIdentityMismatch { .. }
            | Self::OperandWidthMismatch { .. }
            | Self::ArrayLengthMismatch { .. }
            | Self::AddressSpaceMismatch { .. }
            | Self::UnsizedType { .. }
            | Self::ScalableBitWidth { .. }
            | Self::BitWidthTooWide { .. }
            | Self::InvalidTypeComponent { .. }
            | Self::TargetExtTypeParameters { .. }
            | Self::InvalidShuffleMaskLength { .. }
            | Self::InvalidCast { .. }
            | Self::NotIntOrPointerType { .. }
            | Self::ValueCategoryMismatch { .. }
            | Self::ReturnTypeMismatch { .. }
            | Self::ImmediateOverflow { .. }
            | Self::DegenerateConstantRange { .. } => Blame::UsageError,

            // Struct bodies the caller set, reset, or described inconsistently.
            Self::StructBodyAlreadySet { .. }
            | Self::LiteralStructBodyNotSettable
            | Self::StructNameExhausted
            | Self::LiteralStructNameNotSettable
            | Self::SchemaStructNameNotSettable { .. }
            | Self::RecursiveStructBody { .. }
            | Self::SchemaDefinitionRequiresLayout { .. }
            | Self::StructBodyMismatch { .. } => Blame::UsageError,

            // An index or an arity the caller supplied does not fit.
            Self::TooManyInstructionOperands { .. }
            | Self::TooManyFunctionParameters
            | Self::TooManyOperandBundles
            | Self::ArgumentIndexOutOfRange { .. }
            | Self::AggregateIndexOutOfRange { .. }
            | Self::GepInvalidIndices
            | Self::FunctionParameterCountMismatch { .. }
            | Self::CallArgumentCountMismatch { .. }
            | Self::CallArgumentTypeMismatch { .. }
            | Self::UnexpectedVarArgsSignature
            | Self::MissingVarArgsSignature
            | Self::PhiArgArityMismatch { .. } => Blame::UsageError,

            // A name the caller chose is taken, reserved, unknown or one
            // `setNameImpl` asserts against, or its signature does not match
            // the intrinsic it names.
            Self::DuplicateFunctionName { .. }
            | Self::DuplicateGlobalName { .. }
            | Self::InvalidValueName { .. }
            | Self::UnknownIntrinsic { .. }
            | Self::ReservedIntrinsicName { .. }
            | Self::IntrinsicSignatureMismatch { .. } => Blame::UsageError,

            // Text or a raw number the caller supplied names nothing.
            Self::InvalidKeyword { .. }
            | Self::InvalidDiscriminant { .. }
            | Self::InvalidOptimizationLevel { .. }
            | Self::InvalidPassPipelineName { .. }
            | Self::InvalidPassPipeline { .. }
            | Self::UnknownPass { .. }
            | Self::UnknownFunctionPassInPipeline { .. }
            | Self::UnknownPipelineEntry { .. }
            | Self::PassUsedAsPipeline { .. }
            | Self::NoRerunFunctionAdaptor
            | Self::PassPipelineTooDeep { .. }
            | Self::UnmodeledPassManager { .. } => Blame::UsageError,

            // The broad LangRef-rule family, classified as one class: its sites
            // reject a caller's argument or report a host bound. The two
            // traced as beyond any caller's reach — an alias's and an ifunc's
            // type re-check at `build` — raise their own variants, above.
            Self::InvalidOperation { .. } => Blame::UsageError,

            // A single-bundle lookup asked of a call site that carries the tag
            // more than once: the precondition `CallBase::getOperandBundle`
            // asserts, broken by the caller's question. The IR is valid; the
            // caller holds a call it did not inspect.
            Self::DuplicateOperandBundle { .. } => Blame::UsageError,

            // Analysis-manager contracts the caller broke: an unregistered
            // analysis, an invalidator asking about a dependency it never
            // cached, or a `Requires` list's `collect` run without its
            // `prefetch`, or invalidation hooks that ask for each other in a
            // cycle. The manager's own read-back straight after caching is
            // `AnalysisResultMissingAfterCaching`, above.
            Self::PassRequiresManagedExecution
            | Self::VerificationGenerationExhausted
            | Self::EditRevisionExhausted
            | Self::SsaIdentityExhausted
            | Self::MutationInterrupted
            | Self::MutationWhilePrinting
            | Self::DebugifyCounterExhausted
            | Self::DebugifyOutput { .. }
            | Self::AliasEvaluationOutput { .. }
            | Self::MemorySsaOutput { .. }
            | Self::AnalysisNotRegistered { .. }
            | Self::AnalysisNotCached { .. }
            | Self::StaleAnalysis
            | Self::AnalysisDependencyCycle { .. }
            | Self::AnalysisInvalidationCycle { .. } => Blame::UsageError,

            // IR the caller built, parsed, or asked a pass to insert breaks a
            // LangRef rule.
            Self::VerifierFailure { .. }
            | Self::InvalidCallbackCalleeMetadata
            | Self::AmbiguousPhiIncoming { .. }
            | Self::PhiIncomingNotDominating { .. }
            | Self::PhiCoherence(_) => Blame::UsageError,

            // The on-the-fly SSA layer's runtime laws, broken by the caller's
            // sequencing or by mixing handles between builders.
            Self::SsaUseOfUndefinedVariable { .. }
            | Self::SsaBranchToSealedBlock { .. }
            | Self::DuplicateSwitchCase
            | Self::SsaBlockAlreadySealed { .. }
            | Self::SsaBlockAlreadyFilled { .. }
            | Self::SsaUnfilledBlock { .. }
            | Self::SsaForeignVariable
            | Self::SsaForeignBlock
            | Self::SsaPredecessorsChanged
            | Self::SsaFunctionHasBlocks
            | Self::SsaForeignFunction
            | Self::SsaUnpositioned => Blame::UsageError,

            // An instruction the caller had taken out of its block, or never
            // put in one, handed to an API that needs that block.
            Self::InstructionHasNoParent
            | Self::InstructionStillUsed
            | Self::TrailingDebugRecords
            | Self::ErasedValueId
            | Self::RetiredBlockParameters
            | Self::ValueIdKindMismatch
            | Self::UnresolvedForwardReference
            | Self::OperandIndexOverflow => Blame::UsageError,

            // A handle, id or layout token the caller took from one module
            // and handed to an entry working in another.
            Self::ForeignValueId
            | Self::ForeignLayoutToken
            | Self::ForeignType
            | Self::ForeignMetadataId
            | Self::ForeignNamedMetadataId
            | Self::ForeignComdat => Blame::UsageError,

            Self::Brand(error) => error.blame(),
            Self::DataLayout(error) => error.blame(),
            // Every constant refusal rejects operands the caller (or the
            // text it parsed) supplied.
            Self::Constant(_) => Blame::UsageError,
            // Every builder refusal rejects operands or a position the caller
            // supplied.
            Self::Builder(_) => Blame::UsageError,
            Self::Block(error) => error.blame(),
            Self::CfgEdit(error) => error.blame(),
            Self::CfgPlan(_)
            | Self::PhiBatch(_)
            | Self::PhiEdit(_)
            | Self::OperandEdit(_)
            | Self::SsaRepair(_)
            | Self::InstructionClone(_)
            | Self::RegionClone(_) => Blame::UsageError,
        }
    }
}

/// A phi's incoming edge list violates a CFG or type constraint.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PhiCoherenceViolation {
    /// An inline assembly value may only be used as a call target.
    #[error("Cannot take the address of an inline asm!")]
    InlineAssemblyOperand,
    /// The number of incoming entries does not match the predecessor edge count.
    #[error("phi has {entries} incoming entries but block has {predecessors} predecessors")]
    CountMismatch {
        /// Number of incoming entries.
        entries: usize,
        /// Number of predecessor edges, including duplicates.
        predecessors: usize,
    },
    /// An incoming block is not a predecessor of the phi.
    #[error("phi incoming block %{block} is not a predecessor")]
    NotAPredecessor {
        /// Printed predecessor label.
        block: String,
    },
    /// An incoming block occurs more often than its number of edges.
    #[error("phi has too many incoming entries from block %{block}")]
    TooManyFromBlock {
        /// Printed predecessor label.
        block: String,
    },
    /// Multiple edges from one predecessor disagree on the incoming value.
    #[error("phi has multiple entries for block %{block} with different values")]
    AmbiguousValues {
        /// Printed predecessor label.
        block: String,
    },
    /// An incoming value's type does not match the phi result.
    #[error("phi expects {expected} but incoming from %{block} is {found}")]
    IncomingTypeMismatch {
        /// Printed predecessor label.
        block: String,
        /// Phi result type.
        expected: RenderedType,
        /// Incoming operand type.
        found: RenderedType,
    },
}

/// Failure to resolve a declaration in a batch of new phis.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PhiInsertionError {
    /// An incoming refers to a declaration outside the batch.
    #[error("phi batch reference {index} is outside the batch of {count} phis")]
    UnknownReference {
        /// Zero-based index of the referenced declaration.
        index: usize,
        /// Number of declarations supplied.
        count: usize,
    },
    /// A phi cannot have the requested result type.
    #[error("invalid phi result type {result_type}")]
    InvalidResultType {
        /// The type requested by the caller.
        result_type: RenderedType,
    },
}

/// Crate-wide `Result` alias.
pub type IrResult<T> = core::result::Result<T, IrError>;

/// Failure to identify the incoming value to change on a PHI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PhiEditError {
    /// The named block contributes no incoming edge to the PHI.
    #[error("the block is not an incoming predecessor of the phi")]
    MissingPredecessor,
    /// The incoming has changed since the caller observed it.
    #[error("the observed phi incoming changed")]
    StaleIncomingValue,
}

/// A checked replacement for one instruction operand was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum OperandEditError {
    /// The selected semantic role is absent from the instruction.
    #[error("the selected operand role is absent from {opcode:?}")]
    MissingRole {
        /// Opcode of the user.
        opcode: Opcode,
    },
    /// The observed occurrence is no longer current.
    #[error("the observed instruction operand changed")]
    StaleUse,
    /// The requested opcode requires a more specific editor.
    #[error("operand replacement for {opcode:?} requires an opcode-specific editor")]
    UnsupportedOpcode {
        /// Opcode of the user.
        opcode: Opcode,
    },
    /// The selected role requires more specific editing rules.
    #[error("the selected operand role on {opcode:?} requires an opcode-specific editor")]
    UnsupportedRole {
        /// Opcode of the user.
        opcode: Opcode,
    },
    /// The replacement is unavailable at the use.
    #[error("replacement does not dominate the instruction operand use")]
    NotDominating,
    /// A store would use a swifterror value without that value as its address.
    #[error("a swifterror value used by a store must be its address operand")]
    SwiftErrorStoreOperand,
}

/// A checked instruction clone was refused before insertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum InstructionCloneError {
    /// The observed computation or its immediate placement changed.
    #[error("the matched computation is no longer current")]
    StaleTarget,
    /// The anchor's PHI, EH pad or musttail placement forbids the insertion.
    #[error("an ordinary instruction cannot be inserted at this anchor")]
    InvalidAnchor,
    /// The clone needs a metadata policy other than copying the debug location.
    #[error("source instruction has attachments that require metadata remapping")]
    MetadataRequiresRemapping,
    /// A cloned operand is unavailable at the requested position.
    #[error("operand {index} does not dominate the clone position")]
    OperandNotDominating {
        /// Operand occurrence in the internal registration order.
        index: u32,
    },
}

/// A constant that cannot be built as asked: refused where upstream's
/// constant constructors (`ConstantInt::get`, `ConstantExpr::get*`,
/// `BlockAddress::get`, `ConstantPtrAuth::get`, ...) assert, or where
/// `LLParser::parseValID` reports the same condition. Each variant's
/// `Display` is the text the condition was reported with, upstream's own
/// where `LLParser` spells one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ConstantError {
    /// A typed integer handle asked of a constant of integer type that is
    /// not a `ConstantInt` (a constant expression, `poison`, ...).
    #[error("constant is not an integer constant")]
    NotAnIntegerConstant,
    /// A typed floating-point handle asked of a constant of floating-point
    /// type that is not a `ConstantFP`.
    #[error("constant is not a floating-point constant")]
    NotAFloatingPointConstant,
    /// A scalable vector constant built from lanes that are not all the same
    /// constant: `ConstantVector::getSplat` is the only way upstream builds
    /// one.
    #[error(
        "a scalable vector constant must be a splat: every lane the same constant, as \
         `ConstantVector::getSplat` builds it"
    )]
    ScalableVectorNotSplat,
    /// `blockaddress(@f, %bb)` with `%bb` not a block of `@f`.
    #[error("blockaddress block must belong to function")]
    BlockAddressOfForeignBlock,
    /// `dso_local_equivalent` of a value that is not a function, an alias to
    /// a function, or an ifunc.
    #[error("dso_local_equivalent expects a function, alias to function, or ifunc")]
    DsoLocalEquivalentTarget,
    /// `no_cfi` of a value that is not a global value.
    #[error("no_cfi expects a global value")]
    NoCfiTarget,
    /// A `ptrauth` operand that breaks its rule (`LLParser::parseValID`'s
    /// `kw_ptrauth` arm).
    #[error(transparent)]
    PtrAuth(#[from] PtrAuthRequirement),
    /// `zeroinitializer` / `none` of a target extension type without the
    /// `HasZeroInit` property.
    #[error("invalid type for null constant")]
    NullOfTypeWithoutZeroInit,
    /// A forward-reference placeholder of a type that is not first-class.
    #[error("forward-reference placeholder must have first-class type")]
    ForwardReferenceNotFirstClass,
    /// A local value cannot be an operand of a constant expression.
    #[error("constant expression requires constant operands")]
    NonConstantOperand,
    /// A value used inside a constant replaced by a value that is not a
    /// constant: a constant's operands are constants.
    #[error("a value embedded in a constant can only be replaced by a constant")]
    NonConstantReplacement,
    /// Value::doRAUW forbids replacing a sentinel by itself or a constant containing it.
    #[error("constant replacement contains the forward reference")]
    RecursiveReplacement,
    /// A constant expression whose operands, flags or shape do not fit its
    /// opcode.
    #[error(transparent)]
    Expression(#[from] ConstantExprError),
}

impl From<ConstantExprError> for IrError {
    fn from(error: ConstantExprError) -> Self {
        Self::Constant(ConstantError::Expression(error))
    }
}

impl From<GepConstantError> for IrError {
    fn from(error: GepConstantError) -> Self {
        Self::Constant(ConstantError::Expression(ConstantExprError::GetElementPtr(
            error,
        )))
    }
}

impl From<PtrAuthRequirement> for IrError {
    fn from(error: PtrAuthRequirement) -> Self {
        Self::Constant(ConstantError::PtrAuth(error))
    }
}

/// The rule a `ptrauth` constant's operand broke, each with
/// `LLParser::parseValID`'s message for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PtrAuthRequirement {
    /// The signed value is not a pointer.
    #[error("constant ptrauth base pointer must be a pointer")]
    BasePointer,
    /// The key is not an `i32` constant.
    #[error("constant ptrauth key must be i32 constant")]
    Key,
    /// The integer discriminator is not an `i64` constant.
    #[error("constant ptrauth integer discriminator must be i64 constant")]
    IntegerDiscriminator,
    /// The address discriminator is not a pointer.
    #[error("constant ptrauth address discriminator must be a pointer")]
    AddressDiscriminator,
    /// The deactivation symbol is not a pointer.
    #[error("constant ptrauth deactivation symbol must be a pointer")]
    DeactivationSymbolType,
    /// The deactivation symbol is neither a global value nor `null`.
    #[error("constant ptrauth deactivation symbol must be a global value or null")]
    DeactivationSymbolValue,
}

/// Why a constant expression was refused: the asserts of upstream's
/// `ConstantExpr::get*` constructors (`CastInst::castIsValid`,
/// `ExtractElementInst::isValidOperands`, `ShuffleVectorInst::isValidOperands`,
/// ...), and the checks `LLParser::parseValID` makes before calling them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ConstantExprError {
    /// The expression was given the wrong number of operands for its opcode.
    #[error(
        "{} constant expression expects {}",
        opcode.keyword(),
        opcode.expected_operands()
    )]
    OperandCount {
        /// The expression's opcode.
        opcode: ConstantExprOpcode,
    },
    /// The operands' or result's types do not fit the opcode: a cast
    /// `castIsValid` refuses, a non-vector `extractelement` /
    /// `insertelement` / `shufflevector` operand, mismatched element types,
    /// a binary operator over non-integer operands.
    #[error("invalid {} constant expression", opcode.keyword())]
    InvalidOperands {
        /// The expression's opcode.
        opcode: ConstantExprOpcode,
    },
    /// Flags that do not belong to the opcode (`nuw` on `xor`, GEP flags on
    /// a cast, ...).
    #[error("invalid constant expression flags")]
    FlagsForOpcode,
    /// A GEP `inrange(start, end)` whose range is empty
    /// (`LLParser::parseValID`'s wording).
    #[error("expected end to be larger than start")]
    EmptyInRange,
    /// A `ptrtoaddr` whose result is not the width of its pointer's address
    /// (`Verifier::visitPtrToAddrInst`'s wording).
    #[error("PtrToAddr result must be address width")]
    PtrToAddrResultWidth,
    /// A `getelementptr` that does not fit its source type, base or
    /// indices.
    #[error(transparent)]
    GetElementPtr(#[from] GepConstantError),
}

/// Why a `getelementptr` constant expression was refused. Each condition is
/// its own variant; several share upstream's one message for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum GepConstantError {
    /// No source element type was given.
    #[error("getelementptr constant expression missing source type")]
    MissingSourceType,
    /// The source element type is, or contains, a scalable vector
    /// (`ConstantExpr::isSupportedGetElementPtr`).
    #[error("invalid base element for constant getelementptr")]
    ScalableSourceElement,
    /// The base or the result is not a pointer or pointer vector, the source
    /// type is unsized while indices are given, or an index is not an
    /// integer or integer vector.
    #[error("invalid getelementptr constant expression")]
    OperandTypes,
    /// The result's address space differs from the base's.
    #[error("invalid getelementptr constant expression")]
    AddressSpaceMismatch,
    /// An index vector's lane count differs from the pointer vector's, or the
    /// result's from the expression's.
    #[error("invalid getelementptr constant expression")]
    VectorWidthMismatch,
    /// The `inrange` bounds are not the width of the base's index type.
    #[error("invalid getelementptr inrange bit width")]
    InRangeBitWidth,
    /// An index does not select an element of the type it steps into: a
    /// struct index that is not a constant in range, an opaque struct, or a
    /// step into a type that has no elements (`LLParser::parseValID`'s
    /// "invalid getelementptr indices").
    #[error("invalid getelementptr indices")]
    InvalidIndices,
}

/// An earlier write never reached a coherent publication boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("IR mutation was interrupted")]
pub struct MutationInterrupted;

impl From<MutationInterrupted> for IrError {
    fn from(_: MutationInterrupted) -> Self {
        Self::MutationInterrupted
    }
}

/// Failures of publishing an already admitted, unnamed instruction.
/// Refusal leaves IR unchanged. An interrupted owner remains restricted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PublicationError {
    /// An earlier write never reached a coherent publication boundary.
    #[error("IR mutation was interrupted")]
    Interrupted,
    /// No new cache identity can be issued for this write.
    #[error("edit revision exhausted")]
    RevisionExhausted,
    /// A formatting callback is still reading the assembly of this owner.
    #[error("cannot mutate a module while printing its assembly")]
    PrintingAssembly,
}

impl From<MutationInterrupted> for PublicationError {
    fn from(_: MutationInterrupted) -> Self {
        Self::Interrupted
    }
}

impl From<PublicationError> for IrError {
    fn from(error: PublicationError) -> Self {
        match error {
            PublicationError::Interrupted => Self::MutationInterrupted,
            PublicationError::PrintingAssembly => Self::MutationWhilePrinting,
            PublicationError::RevisionExhausted => Self::EditRevisionExhausted,
        }
    }
}

/// Two independently available scalar integers have different LLVM widths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("integer operands have different types")]
pub struct IntegerPairTypeMismatch;

impl From<IntegerPairTypeMismatch> for IrError {
    fn from(_: IntegerPairTypeMismatch) -> Self {
        BuilderError::OperandTypesDiffer {
            operation: OperandCheck::IntegerBinaryOperator,
        }
        .into()
    }
}

/// Failures when choosing and publishing a value name.
/// A folded result never requests a binding.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NamedPublicationError {
    /// The owner cannot publish this change.
    #[error(transparent)]
    Publication(#[from] PublicationError),
    /// The requested name contains an embedded NUL.
    #[error("value name contains NUL: {0:?}")]
    ContainsNul(String),
    /// Every spelling in the suffix sequence already has a binding.
    #[error("no unique spelling remains for the requested value name")]
    NameExhausted,
}

impl From<NamedPublicationError> for IrError {
    fn from(error: NamedPublicationError) -> Self {
        match error {
            NamedPublicationError::Publication(error) => error.into(),
            NamedPublicationError::ContainsNul(name) => Self::InvalidValueName {
                name,
                reason: InvalidValueNameReason::ContainsNul,
            },
            NamedPublicationError::NameExhausted => BuilderError::InstructionNameExhausted.into(),
        }
    }
}

/// Effects of emitting a statically selected field read or write from a
/// schema value. A value view can outlive an erase through the layout token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FieldEmissionError {
    /// The aggregate or field value was erased.
    #[error("field operation refers to an erased value")]
    ErasedOperand,
    /// Naming or publishing the resulting instruction failed.
    #[error(transparent)]
    Publication(#[from] NamedPublicationError),
}

impl From<FieldEmissionError> for IrError {
    fn from(error: FieldEmissionError) -> Self {
        match error {
            FieldEmissionError::ErasedOperand => Self::ErasedValueId,
            FieldEmissionError::Publication(error) => error.into(),
        }
    }
}

/// An instruction the IR builder cannot create or position as asked: where
/// upstream's `IRBuilder` and instruction constructors assert, or where
/// `Verifier` would refuse what they built. Each variant's `Display` is the
/// text the condition was reported with, upstream's own where one exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum BuilderError {
    /// A getelementptr base has an unrelated physical type.
    #[error("base of getelementptr must be a pointer")]
    GepNonPointerBase,
    /// A getelementptr index has an unrelated physical type.
    #[error("getelementptr index must be an integer")]
    GepNonIntegerIndex,
    /// The GEP source is a struct that contains a scalable vector.
    #[error("getelementptr cannot target a structure that contains a scalable vector type")]
    GepScalableStructSource,
    /// Two vector operands differ in fixed or scalable element count.
    #[error("getelementptr vector operands must have the same element count")]
    GepVectorWidthMismatch,
    /// The stack type is or contains a target extension that cannot be local.
    #[error("Alloca has illegal target extension type")]
    AllocaIllegalTargetExtType,
    /// An explicit alignment exceeds the memory instruction bitfield limit.
    #[error("memory instruction alignment {alignment} exceeds 4294967296 bytes")]
    MemoryAlignmentTooLarge {
        /// The requested alignment in bytes.
        alignment: u64,
    },
    /// The data-layout allocation space conflicts with an AMDGPU target.
    #[error("alloca on amdgpu must be in addrspace(5) (got {got})")]
    AmdgpuAllocaAddressSpace {
        /// The allocation address space in the data layout.
        got: AddressSpace,
    },
    /// The access and the value carry different nominal interpretations.
    #[error("the value's nominal schema differs from the selected memory access schema")]
    AccessSchemaMismatch,
    /// The position would place an ordinary instruction before a required
    /// leading instruction or within a required terminator sequence.
    #[error("cannot emit ordinary instructions at this insertion position")]
    IllegalInsertionPosition,
    /// An operand's definition has no availability proof at this position.
    #[error("value is unavailable at this insertion position")]
    OperandUnavailable,
    /// A protected ordinary store value cannot be a swifterror definition.
    #[error("a swifterror value needs an address-specific store")]
    SwiftErrorStoreValue,
    /// The requested value name and all LLVM numeric suffixes are occupied.
    #[error("no unique spelling remains for the requested value name")]
    InstructionNameExhausted,
    /// The block already ends in a terminator. An earlier open-block
    /// handle can survive termination via an independent block ID.
    #[error("cannot position at end of a terminated block")]
    PositionAfterTerminator,
    /// `restore_insert_point` at the end of a block that has since been
    /// terminated.
    #[error("cannot restore insert point at end of terminated block")]
    RestoreAfterTerminator,
    /// An incoming added to a value that is not an instruction.
    #[error("phi_add_incoming_from_value: target is not an instruction")]
    PhiTargetNotAnInstruction,
    /// An incoming added to an instruction that is not a `phi`.
    #[error("phi_add_incoming_from_value: instruction is not a phi")]
    PhiTargetNotAPhi,
    /// A binary operator's or comparison's two operands differ in type.
    #[error("{} operands must have the same type", operation.label())]
    OperandTypesDiffer {
        /// The operation the operands were given to.
        operation: OperandCheck,
    },
    /// A binary operator's or comparison's operand is not of a type the
    /// operation takes.
    #[error(
        "{} operand is neither {}",
        operation.label(),
        operation.admitted_types()
    )]
    OperandType {
        /// The operation the operand was given to.
        operation: OperandCheck,
    },
    /// An `fneg` operand that is not a float or float vector.
    #[error("fneg operand is neither a float nor a float vector")]
    FnegOperandType,
    /// A runtime opcode handed to a binary-operator entry of the other
    /// family, or one that is no binary operator.
    #[error("opcode is not {} binary operator", family.article_label())]
    NotABinaryOpcode {
        /// The family the entry builds.
        family: ArithmeticFamily,
    },
    /// A `select` of `token` values.
    #[error("select values cannot have token type")]
    SelectOfToken,
    /// A vector `select` whose condition's elements are not `i1`.
    #[error("vector select condition element type must be i1")]
    VectorSelectConditionNotI1,
    /// A vector `select` whose selected values do not have the condition's
    /// lane count.
    #[error(
        "vector select requires selected vectors to have the same vector length as select \
         condition"
    )]
    VectorSelectLengthMismatch,
    /// A scalar `select` whose condition is not `i1`.
    #[error("select condition must be i1 or <n x i1>")]
    SelectConditionNotI1,
    /// Fast-math flags on a `select` whose result is not floating-point.
    #[error("fast-math flags require a floating-point select result")]
    SelectFastMathNotFloatingPoint,
    /// LLVM FPMathOperator::classof tests the result type of a PHI.
    #[error("fast-math flags require a floating-point phi result")]
    PhiFastMathNotFloatingPoint,
    /// An `extractvalue` / `insertvalue` with no indices.
    #[error("{} indices must not be empty", instruction.keyword())]
    EmptyAggregateIndices {
        /// The instruction that was given no indices.
        instruction: AggregateInstruction,
    },
    /// A `shufflevector` `ShuffleVectorInst::isValidOperands` refuses.
    #[error("invalid shufflevector operands")]
    InvalidShuffleVectorOperands,
    /// Fast-math flags on a call whose return type is not floating-point
    /// (`LLParser::parseCall`'s wording).
    #[error(
        "fast-math-flags specified for call without floating-point scalar or vector return type"
    )]
    CallFastMathNotFloatingPoint,
    /// A `struct_gep` field index that does not fit the `i32` constant it
    /// is spelled with.
    #[error("struct field index exceeds i32::MAX")]
    StructFieldIndexTooWide {
        /// The index asked for.
        index: u32,
    },
    /// A `ptrtoaddr` whose result is not the width of its pointer's address
    /// (`Verifier::visitPtrToAddrInst`'s wording).
    #[error("PtrToAddr result must be address width")]
    PtrToAddrResultWidth,
    /// A `ptrtoaddr` whose source is not a pointer or pointer vector
    /// (`Verifier::visitPtrToAddrInst`'s wording).
    #[error("PtrToAddr source must be pointer")]
    PtrToAddrSourceNotPointer,
    /// A vector splat whose lane count does not fit the platform's `usize`.
    #[error("vector splat lane count exceeds the platform address range")]
    SplatLaneCountTooWide,
    /// A `ret` from a `Dyn`-marker builder positioned in a block that belongs
    /// to no function: the builder checks a return against its function's
    /// return type, and an orphan block has none to check against. Upstream's
    /// `ReturnInst` checks no type; the typed markers carry theirs statically
    /// and need no parent.
    #[error("cannot check a `ret` in a block that belongs to no function")]
    ReturnOutsideFunction,
    /// `position_past_allocas` of a function with no blocks: a declaration
    /// has no entry block to position in.
    #[error("cannot position past the allocas of a function with no blocks")]
    FunctionWithoutBlocks,
}

/// The operation an operand-type check in [`BuilderError`] belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperandCheck {
    /// An integer binary operator (`add`, `and`, `shl`, ...).
    IntegerBinaryOperator,
    /// An integer or pointer comparison (`icmp`).
    IntegerCompare,
    /// A floating-point binary operator (`fadd`, `frem`, ...).
    FloatingPointBinaryOperator,
    /// A floating-point comparison (`fcmp`).
    FloatingPointCompare,
}

impl OperandCheck {
    /// The operation as the diagnostic names it.
    fn label(self) -> &'static str {
        match self {
            Self::IntegerBinaryOperator => "integer binop",
            Self::IntegerCompare => "icmp",
            Self::FloatingPointBinaryOperator => "floating-point binop",
            Self::FloatingPointCompare => "fcmp",
        }
    }

    /// The operand types the operation takes, as the diagnostic lists them.
    fn admitted_types(self) -> &'static str {
        match self {
            Self::IntegerBinaryOperator => "an integer nor an integer vector",
            Self::IntegerCompare => "an integer nor a pointer",
            Self::FloatingPointBinaryOperator | Self::FloatingPointCompare => {
                "a float nor a float vector"
            }
        }
    }
}

/// The two families of binary operator the builder's erased entries take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArithmeticFamily {
    /// `add` through `xor`.
    Integer,
    /// `fadd` through `frem`.
    FloatingPoint,
}

impl ArithmeticFamily {
    /// The family with its indefinite article, as the diagnostic reads.
    fn article_label(self) -> &'static str {
        match self {
            Self::Integer => "an integer",
            Self::FloatingPoint => "a floating-point",
        }
    }
}

/// The aggregate instructions that take a list of constant indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AggregateInstruction {
    /// `extractvalue`.
    ExtractValue,
    /// `insertvalue`.
    InsertValue,
}

impl AggregateInstruction {
    /// The instruction's `.ll` keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Self::ExtractValue => "extractvalue",
            Self::InsertValue => "insertvalue",
        }
    }
}

/// A basic-block operation refused for where its block or instruction is:
/// upstream's `BasicBlock::splitBasicBlock*` and `Function` block-list
/// asserts, and llvmkit's insertion-handle rules. Each variant's `Display` is
/// the text the condition was reported with, upstream's own where one exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum BlockError {
    /// An instruction used as an insertion anchor is not in the block. A live
    /// builder holds the layout token, so its anchor cannot move; the anchor
    /// can leave the block only between a saved
    /// [`InsertPoint`](crate::InsertPoint) and its restore (erased, moved, or
    /// split off while no builder lived), or when a caller hands the
    /// insert-before/after primitives an anchor from another block: the
    /// caller's mutation, not an llvmkit bug.
    #[error("instruction anchor is not in this block")]
    AnchorNotInBlock,
    /// The instruction a block is split at is not in the block.
    #[error("split instruction is not in this block")]
    SplitPointNotInBlock,
    /// A block that belongs to no function was asked to split.
    #[error("cannot split an orphan basic block")]
    SplitOrphanBlock,
    /// A block named as one of a function's belongs to another function, or
    /// to none — including a block a function pass names that is not in the
    /// function the pass runs on.
    #[error("block does not belong to function")]
    BlockNotInFunction,
    /// A block whose parent is the function but which the function's block
    /// list does not hold: the two are kept together, so this is an llvmkit
    /// bug, not the caller's.
    #[error(
        "block names the function as its parent, but the function's block list does not hold it"
    )]
    ParentListMissingBlock,
    /// A split of a block that has no terminator (upstream's
    /// `assert(getTerminator() && "Can't use splitBasicBlock on degenerate BB!")`).
    #[error("Can't use {} on degenerate BB!", split.upstream_name())]
    DegenerateSplit {
        /// Which split was asked for.
        split: BlockSplit,
    },
    /// `split_before` at a block whose successor phis have more than one
    /// incoming from it (`BasicBlock::splitBasicBlockBefore`'s assert).
    #[error("cannot split on multi incoming phis")]
    SplitBeforeMultiIncomingPhis,
    /// An insertion handle asked for a block that already has a terminator.
    #[error("cannot create insertion handle for terminated block")]
    InsertionIntoTerminatedBlock,
}

impl BlockError {
    /// Who the refusal blames: the caller, for a block or instruction it
    /// named that breaks the rule, or llvmkit, for a broken invariant.
    pub fn blame(self) -> Blame {
        match self {
            Self::ParentListMissingBlock => Blame::LlvmkitInvariant,
            Self::AnchorNotInBlock
            | Self::SplitPointNotInBlock
            | Self::SplitOrphanBlock
            | Self::BlockNotInFunction
            | Self::DegenerateSplit { .. }
            | Self::SplitBeforeMultiIncomingPhis
            | Self::InsertionIntoTerminatedBlock => Blame::UsageError,
        }
    }
}

/// The two ways a block is split, by upstream's routine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockSplit {
    /// `split_at`: the instructions from the split point on move to the new
    /// block (`BasicBlock::splitBasicBlock`).
    At,
    /// `split_before`: the instructions before the split point move to the
    /// new block (`BasicBlock::splitBasicBlockBefore`).
    Before,
}

impl BlockSplit {
    /// Upstream's name for the split.
    fn upstream_name(self) -> &'static str {
        match self {
            Self::At => "splitBasicBlock",
            Self::Before => "splitBasicBlockBefore",
        }
    }
}

/// A CFG edit a pass asked for that the edited terminator cannot take. Each
/// variant's `Display` is the text the condition was reported with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum CfgEditError {
    /// The selected successor occurrence does not exist on the terminator.
    #[error("successor occurrence is absent from the terminator")]
    MissingSuccessorOccurrence,
    /// Splitting this edge needs loop metadata remapping.
    #[error("the terminator has loop metadata")]
    SplitEdgeWithLoopMetadata,
    /// An intrinsic callbr's indirect destination has opcode-specific
    /// requirements that a forwarding branch may not meet.
    #[error("splitting the indirect edge of an intrinsic callbr requires a specialized editor")]
    SplitCallBrIntrinsicEdge,
    /// The indirect destination starts with an intrinsic that must stay
    /// directly reachable from the callbr.
    #[error("splitting this edge requires relocating llvm.callbr.landingpad")]
    SplitCallBrLandingPadEdge,
    /// Replacing the terminator would change its outgoing edge multiset.
    #[error("replace_with_branch: replacement must preserve successor occurrences")]
    ReplacementChangesSuccessors,
    /// Terminator metadata must be remapped when the branch shape changes.
    #[error("replace_with_branch: terminator has metadata that requires remapping")]
    ReplacementRequiresMetadataRemapping,
    /// A branch condition must dominate the terminator it replaces.
    #[error("replace_with_branch: condition does not dominate the terminator")]
    ReplacementConditionNotDominating,
    /// Adding an edge to the entry block would give it a predecessor.
    #[error("redirect: the entry block cannot have predecessors")]
    EntryBlockTarget,
    /// `redirect` to a block the source already branches to.
    #[error("redirect: `from` already reaches `new_to`")]
    AlreadyReaches,
    /// `redirect_indirect` past the end of a `callbr`'s indirect
    /// destinations.
    #[error(
        "redirect_indirect: `callbr` indirect destination index {index} out of range for \
         {count} indirect destinations"
    )]
    IndirectDestinationOutOfRange {
        /// The index asked for.
        index: usize,
        /// How many indirect destinations the `callbr` has.
        count: usize,
    },
    /// An edit of a block that has no last instruction. A pass runs on a
    /// verified module, can name only a block of its own function (any other
    /// is refused as [`BlockError::BlockNotInFunction`] first), can erase only
    /// a `NonTerminator`, and can restore a builder only before an anchor or
    /// at the end of an unterminated block — of which a verified function has
    /// none. So this is an llvmkit bug, not the caller's.
    #[error("edit_terminator: `from` has no terminator")]
    NoTerminator,
    /// An edit of a block whose last instruction is not a terminator; an
    /// llvmkit bug for the same reason as [`Self::NoTerminator`].
    #[error("edit_terminator: `from`'s last instruction is not a terminator")]
    LastInstructionNotTerminator,
    /// A typed edit of a terminator of another kind.
    #[error(
        "edit_{}: `from`'s terminator is not {}",
        expected.edit_name(),
        expected.described()
    )]
    TerminatorKindMismatch {
        /// The kind the edit expected.
        expected: EditedTerminator,
    },
    /// `insert_phi` with no incoming to read the result type from.
    #[error(
        "insert_phi: needs at least one typed incoming to derive the result type; use \
         insert_phi_dyn for the zero-incoming case"
    )]
    PhiWithoutIncoming,
    /// A `switch` edit of a block that is no case successor.
    #[error("{}: `old_to` is not a case successor of this switch", edit.name())]
    NotACaseSuccessor {
        /// The edit asked for.
        edit: SwitchSuccessorEdit,
    },
    /// `remove_successor` of a `switch`'s default edge, which a `switch`
    /// always has.
    #[error("remove_successor: cannot remove a `switch`'s default edge")]
    RemoveSwitchDefault,
}

impl CfgEditError {
    /// Who the refusal blames: the caller, for an edit the terminator cannot
    /// take, or llvmkit, for a broken invariant.
    pub fn blame(self) -> Blame {
        match self {
            Self::NoTerminator | Self::LastInstructionNotTerminator => Blame::LlvmkitInvariant,
            Self::AlreadyReaches
            | Self::EntryBlockTarget
            | Self::MissingSuccessorOccurrence
            | Self::SplitEdgeWithLoopMetadata
            | Self::SplitCallBrIntrinsicEdge
            | Self::SplitCallBrLandingPadEdge
            | Self::ReplacementChangesSuccessors
            | Self::ReplacementRequiresMetadataRemapping
            | Self::ReplacementConditionNotDominating
            | Self::IndirectDestinationOutOfRange { .. }
            | Self::TerminatorKindMismatch { .. }
            | Self::PhiWithoutIncoming
            | Self::NotACaseSuccessor { .. }
            | Self::RemoveSwitchDefault => Blame::UsageError,
        }
    }
}

/// The terminator kinds a typed CFG edit narrows to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EditedTerminator {
    /// `switch`.
    Switch,
    /// A conditional `br`.
    ConditionalBranch,
    /// An unconditional `br`.
    Branch,
    /// `invoke`.
    Invoke,
    /// `callbr`.
    CallBr,
}

impl EditedTerminator {
    /// The suffix of the edit entry's name (`edit_switch`, ...).
    fn edit_name(self) -> &'static str {
        match self {
            Self::Switch => "switch",
            Self::ConditionalBranch => "cond_br",
            Self::Branch => "br",
            Self::Invoke => "invoke",
            Self::CallBr => "callbr",
        }
    }

    /// The kind with its article, as the diagnostic names it.
    fn described(self) -> &'static str {
        match self {
            Self::Switch => "a `switch`",
            Self::ConditionalBranch => "a `cond_br`",
            Self::Branch => "an unconditional `br`",
            Self::Invoke => "an `invoke`",
            Self::CallBr => "a `callbr`",
        }
    }
}

/// The `switch` successor edits that name a case successor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SwitchSuccessorEdit {
    /// `redirect_successor`.
    Redirect,
    /// `remove_successor`.
    Remove,
}

impl SwitchSuccessorEdit {
    /// The edit entry's name.
    fn name(self) -> &'static str {
        match self {
            Self::Redirect => "redirect_successor",
            Self::Remove => "remove_successor",
        }
    }
}
