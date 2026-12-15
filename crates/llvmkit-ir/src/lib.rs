#![forbid(unsafe_code)]
//! LLVM IR data model in pure safe Rust.
//!
//! `llvmkit-ir` mirrors the relevant `llvm/lib/IR/` and `llvm/include/llvm/IR/`
//! surfaces from LLVM 22.1.4: typed IR construction, SSA construction, an
//! instruction taxonomy with a pattern-matcher DSL, AsmWriter printing,
//! structural verification, CFG and dominance queries, and a capability-graded,
//! new-pass-manager-inspired analysis and pass API. It does not link `libLLVM`.
//!
//! # Writing a pass
//!
//! Adapt an ordinary handler for typed analysis injection, or implement
//! [`FunctionPass`] or [`ModulePass`] directly when a pass owns state.
//!
//! ```
//! use llvmkit_ir::{Dominators, IrResult, ModuleBrand, inspect_function};
//!
//! fn inspect<B: ModuleBrand>(dominators: Dominators<'_, B>) -> IrResult<()> {
//!     let _entry = dominators.function().entry_block();
//!     Ok(())
//! }
//! let _pass = inspect_function(inspect::<llvmkit_ir::DynBrand>);
//! ```
//!
//! Run one pass with [`run_function_pass`] / [`run_module_pass`], compose several
//! at compile time with [`function_pipeline`] / [`module_pipeline`], or assemble
//! one at run time with [`DynFunctionPipeline`]. **The full pass guide — the
//! capability rungs, the three run modes, and mutating passes — is in the
//! [`pass_manager`] module docs**. Runnable end-to-end demos are
//! in the umbrella crate's `llvmkit/examples/` (`pass_manager_demo`, `authored_pass`).
//!
//! # Where to look
//!
//! - [`Module`] + [`IrBuilder`] — build and print IR (the crate README has a
//!   guided tour of the builder and typed-handle surface).
//! - [`pass_manager`] — author and run passes (start here for passes).
//! - [`pass_access`] — the capability rungs and the derived verified-state lattice.
//! - [`pass_context`] — the pass-author contexts ([`FnCx`]/[`ModCx`]) and mutators.
//! - [`analysis`] — built-in analyses and the bundled [`Analyses`] manager.
//!
//! The `llvmkit-transforms` crate provides built-in scalar transforms and
//! textual pipeline construction. Pipeline recipes and textual syntax are
//! in [`passes::pass_pipeline`].

mod abstract_call_site;
mod access_schema;
pub mod addr_space;
mod adt;
pub mod analysis;
pub mod argument;
pub mod array_len;
pub mod asm_writer;
pub mod atomicrmw_binop;
pub mod attribute_mask;
pub mod attributes;
pub mod auto_upgrade;
pub mod basic_block;
pub mod binary_format;
pub mod block_params;
pub mod block_state;
pub mod builtin_gcs;
pub mod calling_conv;
pub mod capability;
pub mod cfg;
mod cfg_edit_plan;
pub mod cmp_predicate;
pub mod comdat;
mod comparison;
pub mod constant;
pub mod constant_fold;
pub mod constant_range;
pub mod constant_range_list;
pub mod constants;
pub mod data_layout;
pub mod debug_loc;
pub mod derived_types;
mod di_expression_optimizer;
pub mod dominators;
mod dynamic_pointer_value;
pub mod eh_personalities;
pub mod element;
pub mod error;
pub mod float_kind;
mod floating_shape;
pub mod fmf;
pub mod function;
pub mod function_signature;
mod gep_access;
pub mod gep_no_wrap_flags;
pub mod global_alias;
pub mod global_ifunc;
pub mod global_value;
pub mod global_variable;
pub mod inline_asm;
pub mod instr_types;
pub mod instruction;
pub mod instructions;
pub mod int_width;
mod integer_binary;
pub mod intrinsic_inst;
pub mod intrinsics;
pub mod ir_builder;
pub mod iter;
pub(crate) mod keyed_list;
pub mod layout_token;
pub(crate) mod llvm_context;
pub mod marker;
pub mod metadata;
pub mod module;
pub mod module_flags;
pub mod module_summary_index;
pub mod named_md_node;
pub mod operator;
pub mod pass_access;
pub mod pass_context;
pub mod pass_handler;
pub mod pass_instrumentation;
pub mod pass_manager;
pub mod passes;
pub mod pattern_match;
pub(crate) mod phi_check;
mod phi_insertion;
mod publication_cell;
mod region_clone;
pub mod support;
pub mod transforms;

/// Home of [`CrateOnly`], the crate's one call token (D5). Private, so the
/// token is nameable nowhere outside llvmkit.
mod crate_only {
    /// A value only llvmkit can build. A method of a public trait that takes
    /// one cannot be called outside the crate, even where a bound on the
    /// trait brings the method into scope: the dominator seal's
    /// `dominator_block_id` and `CallArgs::lower`. The declaring module is
    /// private and the field crate-private, so no caller outside llvmkit can
    /// construct one, and so none can supply the argument.
    #[derive(Debug, Clone, Copy)]
    pub struct CrateOnly(pub(crate) ());
}

pub(crate) use crate_only::CrateOnly;
#[cfg(test)]
mod phi_raw_tests;
pub(crate) mod slot_hash;
pub mod ssa_builder;
mod ssa_repair;
pub mod struct_body_state;
pub mod struct_schema;
pub mod sync_scope;
pub mod term_open_state;
pub mod r#type;
pub mod type_components;
pub mod typed_pointer_type;
pub mod typed_pointer_value;
pub mod r#use;
pub(crate) mod use_list;
pub mod value;
pub mod value_id;
pub mod value_symbol_table;
pub mod vec_len;
pub mod verifier;

pub mod unnamed_addr;
pub use analysis::call_graph::{
    CallGraph, CallGraphAnalysis, CallGraphEdge, CallGraphNode, CallGraphRead, CallTarget,
};
pub use analysis::constant_folding::{
    ConstantOffsetFromGlobal, FoldNonDeterminism, PreservedCastFlags, can_constant_fold_call_to,
    constant_fold_binary_intrinsic, constant_fold_binary_op_operands, constant_fold_call,
    constant_fold_cast_operand, constant_fold_compare_inst_operands, constant_fold_constant,
    constant_fold_fp_inst_operands, constant_fold_inst_operands, constant_fold_integer_cast,
    constant_fold_load_from_const, constant_fold_load_from_const_ptr,
    constant_fold_load_from_uniform_value, constant_fold_load_through_bitcast,
    constant_fold_unary_op_operand, constant_offset_from_global, flush_fp_constant,
    is_constant_offset_from_global, lossless_inv_cast, lossless_signed_trunc,
    lossless_unsigned_trunc,
};
pub use analysis::demanded_bits::{
    DemandedBits, DemandedBitsAnalysis, SimplifyDemandedBitsResult, simplify_demanded_bits,
    simplify_demanded_bits_pass,
};
pub use analysis::globals_mod_ref::{GlobalsModRef, GlobalsModRefAnalysis, GlobalsModRefRead};
pub use analysis::iterated_dominance_frontier::ForwardIdfCalculator;
pub use analysis::memory_location::{
    AliasMetadata, LocationExtent, LocationSize, MemoryInstruction, MemoryLocation, VerifiedRead,
};
pub use analysis::memory_ssa::{
    MemoryAccess, MemoryAccessKind, MemoryIncoming, MemorySsa, MemorySsaAnalysis, MemorySsaRead,
    MemorySsaViolation, MemoryVersion, RedundantLoads,
};
pub use argument::Argument;
pub use atomicrmw_binop::AtomicRmwBinOp;
pub use attribute_mask::AttributeMask;
pub use attributes::{
    AllocFnKind, AttrIndex, AttrKind, Attribute, AttributeFlagError, AttributeList,
    AttributePositions, AttributeSet, AttributeStorage, CaptureComponents, CaptureInfo,
    MemoryClass, MemoryEffects, ModRefInfo, ParameterAttributeFlag, ReturnAttributeFlag,
    StrBoolAttrKind,
};
pub use basic_block::{BasicBlock, BasicBlockLabel, BlockCall, IntoBasicBlockLabel};
pub use block_params::{BlockParams, BlockParamsDyn};
pub use block_state::{BlockTerminationState, Terminated, Unterminated};
pub use calling_conv::CallingConv;
pub use capability::{CanMutate, Capability, CapabilityOf, ModuleState, Mutable, ReadOnly};
pub use cfg::{BasicBlockEdge, FunctionCfg, ParallelPredecessors};
pub use cfg_edit_plan::{
    CfgBlockPlacement, CfgEdgeTarget, CfgEditPlan, CfgEditResult, CfgPlanError,
    CfgPlanIdentityExhausted, CfgSwitchCase, CfgTerminator, ForeignBlockReservation, PlannedBlock,
    UnterminatedPlannedBlock,
};
pub use cmp_predicate::{CmpPredicate, FloatPredicate, IntPredicate, PredicateWithSameSign};
pub use comdat::{ComdatRef, SelectionKind};
pub use comparison::{
    ComparisonShape, ComparisonShapeAt, FcmpKind, FloatingComparisonShape, IcmpKind,
    IntegerComparisonShape,
};
pub use constant::{
    Constant, ConstantAggregateKind, ConstantDataKind, ConstantExprFlags, ConstantExprInRange,
    ConstantExprOpcode, ConstantGepFlags, ConstantKind, ConstantSequentialKind, ForwardRefValue,
    IntoConstantValue, IsConstant, OverflowingConstantExprFlags, Undefined,
};
pub use constant_fold::{
    constant_fold_binary_instruction, constant_fold_cast_instruction,
    constant_fold_compare_instruction, constant_fold_extract_element_instruction,
    constant_fold_extract_value_instruction, constant_fold_get_element_ptr,
    constant_fold_insert_element_instruction, constant_fold_insert_value_instruction,
    constant_fold_instruction, constant_fold_select_instruction,
    constant_fold_shuffle_vector_instruction, constant_fold_unary_instruction,
    shufflevector_mask_from_constant,
};
pub use constant_range::{
    ConstantRange, EquivalentIcmp, NoWrapKind, OverflowResult, PosNegHalves, PreferredRangeType,
    RangeIntrinsic,
};
pub use constant_range_list::ConstantRangeList;
pub use constants::{
    ConstantAggregate, ConstantExprOptions, ConstantFloatValue, ConstantIntValue,
    ConstantPointerNull, PoisonValue, UndefValue, float_value_is_valid_for_type,
};
pub use data_layout::{
    DataLayout, FunctionPtrAlignType, ManglingMode, PointerSpec, PrimitiveSpec, StructLayoutInfo,
};
pub use debug_loc::DebugLoc;
pub use derived_types::{
    AggregateType, AnyTypeEnum, ArrayType, BasicMetadataTypeEnum, BasicTypeEnum, FloatType,
    FunctionType, IntType, LabelType, MetadataType, PointerType, SizedType, StructType,
    TargetExtProperty, TargetExtType, TokenType, VectorType, VoidType,
};
pub use dominators::{DominatorTree, DominatorTreeAnalysis, DominatorTreeBlock};
pub use error::{
    AggregateInstruction, ArithmeticFamily, Blame, BlockError, BlockSplit, BrandError,
    BuilderError, CfgEditError, ConstantError, ConstantExprError, DataLayoutError,
    EditedTerminator, FieldEmissionError, GepConstantError, InstructionCloneError,
    IntegerPairTypeMismatch, InvalidValueNameReason, IrError, IrResult, ModuleIdExhausted,
    MutationInterrupted, NamedPublicationError, OperandCheck, OperandEditError,
    PhiCoherenceViolation, PhiEditError, PhiInsertionError, PtrAuthRequirement, PublicationError,
    RenderedType, SwitchSuccessorEdit, TargetExtParameterRule, TypeKindLabel, TypePosition,
    ValueCategoryLabel, VerifierRule, VerifierSubject,
};
pub use fmf::FastMathFlags;
pub use function::{
    FunctionBasicBlocks, FunctionBlock, FunctionBuilder, FunctionEditor, FunctionValue, IntoCallee,
};
pub use function_signature::{
    CallArgs, CheckedCallArg, FunctionParam, FunctionParamList, FunctionReturn, FunctionSignature,
    IntoCallArg, IntoTypedCallee, IntoVarArgsCallee, SignatureTypes, TypedFunctionValue,
    TypedVarArgsFunctionValue,
};
pub use gep_no_wrap_flags::GepNoWrapFlags;
pub use global_alias::{GlobalAlias, GlobalAliasBuilder};
pub use global_ifunc::{GlobalIfunc, GlobalIfuncBuilder};
pub use global_value::{
    DllStorageClass, GlobalEditor, GlobalValue, Linkage, ThreadLocalMode, Visibility,
};
pub use global_variable::{
    CodeModel, GlobalBuilder, GlobalVariable, SanitizerMetadata, SymbolDeltaValue,
};
pub use inline_asm::{
    AsmDialect, ConstraintInfo, ConstraintKind, ConstraintParseError, InlineAsm, InlineAsmOptions,
    InlineAsmVerifyError, SubConstraint, parse_constraints, verify_inline_asm,
};
pub use instr_types::{
    AddFlags, AshrFlags, AtomicCmpXchgConfig, AtomicRmwConfig, AtomicRmwFlags, BinaryOpcode,
    CallAttributeData, CastOpcode, CastOperation, CmpXchgFlags, ExactFlags, IcmpFlags,
    IntBinOpFlags, LshrFlags, MulFlags, OperandBundleDef, OperandBundleTag, OperandBundleUse,
    OrFlags, OverflowFlags, SdivFlags, ShlFlags, ShuffleMaskElem, SubFlags, TailCallKind,
    TruncFlags, UdivFlags, UiToFpFlags, UnaryOpcode, ZextFlags,
};
pub use instruction::{
    CastKind, Classified, ComputationInstruction, ComputationTarget, Instruction, InstructionKind,
    InstructionView, NonTerminator, OperandTarget, PhiIncomingTarget, PhiKind, PlacedInstruction,
    ReplaceableTerminator, TerminatorKind,
};
pub use instructions::{
    AddInst, AddrSpaceCastInst, AllocaInst, AndInst, AshrInst, AtomicCmpXchgInst, AtomicRmwInst,
    AtomicRmwValuePair, AtomicRmwValues, BinaryOp, BitCastInst, BranchInst, CallBase, CallBrInst,
    CallInst, Callee, CatchPadInst, CatchReturnInst, CatchSwitchInst, CleanupPadInst,
    CleanupReturnInst, Cmp, CmpXchgOperandPair, CmpXchgOperands, DetachedCallSite,
    ExtractElementInst, ExtractValueInst, FaddInst, FcmpInst, FdivInst, FenceInst, FmulInst,
    FnegInst, FnegKind, FpExtInst, FpPhiInst, FpToSiInst, FpToUiInst, FpTruncInst, FreezeInst,
    FremInst, FsubInst, GepIndex, GepInst, GepPointer, GepPointerId, IcmpInst, IndirectBrInst,
    InsertElementInst, InsertValueInst, IntToPtrInst, InvokeInst, LandingPadInst, LoadInst,
    LshrInst, MulInst, OrInst, OtherPhiInst, PhiInst, PointerPhiInst, PtrToAddrInst, PtrToIntInst,
    ResumeInst, RetInst, SdivInst, SelectInst, SextInst, ShlInst, ShuffleVectorInst, SiToFpInst,
    SremInst, StoreInst, SubInst, SwitchInst, TruncInst, TypedCallInst, UdivInst, UiToFpInst,
    UnreachableInst, UremInst, VaArgInst, XorInst, ZextInst,
};
pub use instructions::{
    cast_is_valid, indexed_aggregate_type, indexed_gep_type, is_eliminable_cast_pair,
};
pub use integer_binary::{
    AddKind, AndKind, AshrKind, BinaryOperands, Emission, FaddKind, FdivKind, FloatingBinary,
    FmulKind, FremKind, FsubKind, IntegerBinary, IntegerOperandsTarget, IntegerShape,
    IntegerShapeAt, IntegerValue, LshrKind, MulKind, OrKind, ProducesValue, SameOperands,
    ScalarOrVector, SdivKind, ShlKind, SremKind, SubKind, UdivKind, UremKind, VectorShape, XorKind,
};
pub use intrinsic_inst::{IntrinsicInst, LifetimeIntrinsic, MemIntrinsic};
pub use intrinsics::{
    BinaryIntrinsic, IntrinsicDescriptor, IntrinsicId, IntrinsicNameResolution,
    descriptor_for_callee, resolve_intrinsic_name,
};
pub use ir_builder::constant_folder::ConstantFolder;
pub use ir_builder::folder::{FoldWriter, IrBuilderFolder, TrustedFolder};
pub use ir_builder::no_folder::NoFolder;
pub use ir_builder::{
    AllocaBuilder, Available, AvailableAddress, BuilderPositionState, CallBuilder, CallSiteConfig,
    InPass, InsertPoint, InsertionPlace, IrBuilder, LoadBuilder, OrdinaryPosition, PastAllocas,
    PositionedAtEnd, PositionedBefore, Positioning, ProtectedAddress, ProtectedIntOperand,
    ProtectedStoreOperand, Repositionable, SelectArm, SelectNarrow, StackAddress, StackSchema,
    StoreBuilder, Terminating, Unpositioned,
};
pub use layout_token::{
    BlockEmission, BlockWriters, BodyOperands, ConstantWriter, ForwardBlocks, FunctionEmission,
    FunctionWriters, LayoutToken,
};
pub use marker::{Dyn, Ptr, ReturnMarker};
pub use metadata::{
    DwarfExpressionOperand, MetadataAttachmentKind, MetadataAttachmentSet, MetadataField,
    MetadataFieldKind, MetadataFieldValue, MetadataId, MetadataKind, SpecializedMetadataBody,
    SpecializedMetadataField, SpecializedMetadataKind, SpecializedMetadataNode,
};
pub use module::metadata_edit::MetadataDeclarations;
pub use module::{
    ComdatView, DynBrand, GlobalAliasView, GlobalIfuncView, GlobalVariableView, Module,
    ModuleBrand, ModuleId, ModuleRef, ModuleView, PreservedUseListOrder, TypeWriter, UniqueBrand,
    Unverified, Verified,
};
pub use module_flags::{ModuleFlagBehavior, ModuleFlagEntry, ModuleFlagKey};
pub use named_md_node::{NamedMetadataId, NamedMetadataName};
pub use operator::{
    OverflowingBinaryOperator, PossiblyExactOperator, is_supported_floating_point_type,
};
pub use pass_access::{
    Downgrades, FnAccess, Inspect, ModAccess, MutatingFn, MutatingModule, PatchBody,
    PipelineVerdict, ReshapeCfg, RewriteModule, StaysVerified, VerdictFold,
};
pub use pass_context::{
    BasicBlockView, BlockInstructionViews, BrEdit, BranchReplacement, CallBrEdit, CondBrEdit, FnCx,
    FnPatch, FnReport, FnReshape, FunctionBasicBlockViews, FunctionBody, FunctionView, Globals,
    IntoFunctionId, InvokeEdit, ModCx, ModReport, ModuleEditor, ModuleFunctionViews,
    PatchFunctions, ReshapeFunctions, SwitchEdit, TermEdit,
};
pub use pass_handler::{
    BodyEditor, CfgEditor, Dominators, FunctionAnalysisInput, FunctionPhases, InFunction,
    ModuleAnalysisInput, ModulePhases, alias_evaluator, alias_evaluator_with_queries,
    inspect_function, inspect_module, inspect_module_with_functions, inspect_then_patch,
    inspect_then_reshape, inspect_then_rewrite, iterative_function, iterative_module,
    iterative_patch, no_op_function, no_op_module, print_memory_ssa, require_dominator_tree,
    verify_memory_ssa,
};
pub use pass_instrumentation::{PassInstrumentationAnalysis, PassInstrumentationCallbacks};
pub use pass_manager::analysis_manager::{
    AllAnalysesOnFunction, AllAnalysesOnModule, Analyses, AnalysisKeyId, AnalysisRead,
    AnalysisSelector, AnalysisSetKeyId, CfgAnalyses, CfgIncremental, FunctionAnalysis,
    FunctionAnalysisInvalidator, FunctionAnalysisList, FunctionAnalysisManager,
    FunctionAnalysisManagerModuleProxy, FunctionAnalysisQueries, FunctionAnalysisResult,
    FunctionAnalysisVacancy, Idx0, Idx1, Idx2, Idx3, Idx4, Idx5, Idx6, Idx7, ModuleAnalysis,
    ModuleAnalysisInvalidator, ModuleAnalysisList, ModuleAnalysisManager, ModuleAnalysisQueries,
    ModuleAnalysisResult, ModuleAnalysisSelector, PrefetchableAnalysis, PreservedAnalyses,
    PreservedAnalysisChecker, RepairOutcome,
};
pub use pass_manager::{
    DynFunctionPipeline, DynModulePipeline, DynReadOnlyFunctionPipeline, DynReadOnlyModulePipeline,
    ForEachFunction, FunctionAdaptorInvalidation, FunctionPass, FunctionPassList, FunctionPipeline,
    FunctionPipelineExecute, FunctionPipelineMember, InterruptedModule, ModulePass, ModulePassList,
    ModulePipeline, ModulePipelineExecute, ModulePipelineMember, PassExecution, PassFailure,
    PipelineOutline, ProvidesToken, ReadOnlyFn, ReadOnlyMod, RecoveredModule, VerdictCarry,
    for_each_function, function_pipeline, module_pipeline, run_function_pass,
    run_function_pass_recover, run_module_pass, run_module_pass_recover,
};
pub use passes::optimization_level::{
    OptLevelO0, OptLevelO1, OptLevelO2, OptLevelO3, OptLevelOs, OptLevelOz, OptimizationLevel,
    OptimizationLevelMarker, ThinOrFullLtoPhase,
};
pub use passes::pass_pipeline::{
    MAX_COMPOSED_PASS_PIPELINE_NESTING, MAX_PASS_PIPELINE_NESTING, PipelineNestingBound,
};
pub use passes::pipeline_diagnostic::{PassLayer, PipelineEntryKind, UnmodeledPassManager};
pub use region_clone::{ClonedRegion, RegionCloneError};
pub use support::ap_float::{
    ApFloat, ApFloatCategory, ApFloatCmpResult, ApFloatNextDirection, ApFloatSemantics,
    ApFloatSign, ApFloatStatus, BinaryExponent, Exactness, LosesInfo, NanPayload, RoundingMode,
};
pub use support::ap_int::{ApInt, ApIntDivRem, ApIntRounding, ApIntTruncation, Signedness};
pub use support::atomic_ordering::{
    AtomicLoadOrdering, AtomicOrdering, AtomicRmwOrdering, AtomicStoreOrdering,
    CmpXchgFailureOrdering, CmpXchgSuccessOrdering, FenceOrdering, InvalidAtomicOrdering,
};
pub use support::cfg_update::{CfgEdge, CfgUpdate};
pub use support::floating_point_mode::{DenormalMode, DenormalModeKind, DenormalModeSide};
pub use support::known_bits::{AddSubOperation, KnownBits, ShiftAmountKnowledge};
pub use transforms::utils::local::{is_trivially_dead, is_trivially_dead_after_debug_salvage};
// Textual-pipeline names, recipe data and the parsed AST. The text is made
// runnable by `llvmkit_transforms` (`parse_module_pass_pipeline`,
// `parse_function_pass_pipeline`); the recipes are data
// only, since most of their passes are not ported. Kept importable from the
// crate root, but hidden from the crate-root doc listing so the runnable
// pass-authoring surface stays findable; browse them on the [`pass_pipeline`]
// module page instead.
#[doc(hidden)]
pub use passes::pass_pipeline::{
    BDCE, CLEANUP_LIFT, CLEANUP_MIN, CLEANUP_O1_ISH, DCE, DEFAULT_O0, DEFAULT_O1, EARLY_CSE,
    FunctionPassScope, FunctionPipelineScope, FunctionPipelineStep, GVN_LITE, HasOptimizationLevel,
    INSTCOMBINE, INSTSIMPLIFY, ModulePassScope, ModulePipelineScope, ModulePipelineStep,
    NO_OP_FUNCTION, NO_OP_MODULE, NoOptimizationLevel, PassName, PassPipeline, PassPipelineElement,
    PassPipelineRecipe, PassPipelineTextName, PassScope, PipelineName, PipelineScope,
    RecipeLevelState, SCCP, SIMPLIFYCFG, cleanup_lift_pipeline, cleanup_min_pipeline,
    cleanup_o1_ish_pipeline, default_o0_pipeline, default_o1_pipeline, default_pipeline,
    parse_pass_pipeline_text,
};
// Internal contract for llvmkit-asmparser; not public API, may change
// without notice. The parser runs the verifier's phi-coherence algorithm
// via this shared helper so the two cannot drift.
pub use access_schema::{
    AccessSchema, AccessValue, FieldLiteral, LiteralFieldLayout, SchemaAt, StaticAccessValue,
    StaticAccessValueId, StoreOperand,
};
pub use analysis::target_library_info::{LibFunc, TargetLibraryInfo};
pub use dynamic_pointer_value::{
    DynamicAccessValue, DynamicAccessValueId, DynamicPointerValue, DynamicPointerValueId,
};
pub use gep_access::{
    DynamicVectorPointerValue, DynamicVectorPointerValueId, GepAccess, GepAccessId,
};
#[doc(hidden)]
pub use phi_check::{PhiCoherenceError, check_function_phi_coherence};
pub use phi_insertion::{PhiBatchIndex, PhiIncoming, PhiIncomingValue, PhiInsertion};
pub use ssa_builder::{
    FloatVariable, IntVariable, IntoIrResult, PointerVariable, SsaBlock, SsaBuilder, SsaBuilderId,
    SsaState,
};
pub use ssa_repair::{SsaDefinition, SsaPosition, SsaRepairError, SsaRepairResult};
pub use struct_body_state::{BodySet, Opaque, StructBodyDyn, StructBodyState};
pub use struct_schema::{
    ArrayElementLayout, FieldArg, FieldLayout, FieldList, FieldOf, FieldSelector, IntoIrField,
    IntoLayoutValue, IrField, LayoutValue, LoweredField, SchemaValue, StructFieldAt, StructFields,
    StructOf, StructSchema, StructSchemaValue,
};
pub use support::type_size::{BitSize, ByteSize};
pub use sync_scope::SyncScope;
pub use transforms::utils::instruction_worklist::Worklist;
pub use r#type::{ElementCount, IrType, MAX_INT_BITS, MIN_INT_BITS, Type, TypeKind};
pub use type_components::{ArrayElement, VectorElement, lanes};
pub use typed_pointer_type::{TypedPointee, TypedPointerElement, TypedPointerType};
pub use typed_pointer_value::{
    IntoAccessPointer, PointeeAssertion, TypedPointerValue, TypedPointerValueId,
};
pub use unnamed_addr::UnnamedAddr;
pub use r#use::{OperandRole, Use};
pub use value::{
    ArrayValue, FloatValue, FunctionTypedValue, HasDebugLoc, HasName, IntValue, IntoErasedValue,
    IntoPointerValue, IsValue, PointerValue, SetName, StructValue, Typed, UseListEditError,
    UseListOrderError, Value, ValueCategory, VectorValue,
};
pub use value_id::{
    AddId, AllocaInstId, AndId, AshrId, AtomicCmpXchgInstId, AtomicRmwInstId, BlockId, CallInstId,
    FaddId, FcmpId, FdivId, FloatValueId, FmulId, FnegId, FpPhiInstId, FreezeInstId, FremId,
    FsubId, FunctionId, GlobalAliasId, GlobalId, GlobalIfuncId, IcmpId, IntValueId,
    IntrinsicInstId, LshrId, MulId, OrId, OtherPhiInstId, PhiInstId, PhiValueId, PointerPhiInstId,
    PointerValueId, SdivId, ShlId, SremId, SubId, TypedCallInstId, TypedFunctionId,
    TypedVarArgsFunctionId, UdivId, UremId, VaArgInstId, ValueId, VectorValueId, ViewIn, XorId,
};

pub use analysis::alias_analysis::{AAConfiguration, AAManager, AAResults, AliasResult};
pub use analysis::alias_analysis_evaluator::{
    AliasEvaluation, evaluate_aliases, evaluate_aliases_with_metadata,
};
pub use float_kind::{
    Bfloat, FloatDyn, FloatKind, FloatWiderThan, Fp128, Half, IntoConstantFloat, IntoFloatValue,
    PpcFp128, StaticFloatKind, X86Fp80,
};
pub use floating_shape::{FloatingShape, FloatingShapeAt, FloatingValue};
pub use support::alignment::{Align, MaybeAlign};
// `f32`/`f64` are std types — no re-export needed.
pub use analysis::floating_point_predicate_utils::{
    ImpliedFpClasses, fcmp_implies_class, fcmp_implies_class_of_class,
    fcmp_implies_class_of_constant, fcmp_to_class_test, fcmp_to_class_test_of_constant,
};
pub use analysis::value_tracking::analyze_known_bits_from_and_xor_or;
pub use analysis::value_tracking::known_fp_class::{
    adjust_known_fp_class_for_select_arm, can_ignore_sign_bit_of_nan, can_ignore_sign_bit_of_zero,
    cannot_be_negative_zero, cannot_be_ordered_less_than_zero, compute_known_fp_class,
    compute_known_fp_class_all, compute_known_fp_class_with_flags, compute_known_fp_sign_bit,
    is_known_never_infinity, is_known_never_infinity_or_nan, is_known_never_nan,
};
pub use support::known_fp_class::{
    FloatUnitKind, FpClassTest, KnownFpClass, MinMaxKind, RoundingIntrinsic,
};

pub use addr_space::{AddrSpace, AddressSpace, Space, SpaceDyn, address_space};
pub use analysis::assumption_cache::{
    Assumption, AssumptionCache, AssumptionSource, DomConditionCache,
    find_values_affected_by_condition, is_valid_assume_for_context, will_not_free_between,
};
pub use analysis::value_tracking::implied_conditions::{
    is_implied_by_dom_condition, is_implied_by_dom_condition_decomposed, is_implied_condition,
    is_implied_condition_decomposed,
};
pub use analysis::value_tracking::pointer_analysis::{
    BytewiseValue, ConstantDataArraySlice, MAX_LOOKUP_SEARCH_DEPTH,
    argument_aliasing_to_returned_pointer, constant_data_array_info, constant_string_info,
    find_alloca_for_value, find_inserted_value, is_bytewise_value,
    is_intrinsic_returning_pointer_aliasing_argument_without_capturing,
    only_used_by_lifetime_markers, only_used_by_lifetime_markers_or_droppable_instructions,
    pointer_base_with_constant_offset, string_length, underlying_object,
    underlying_object_aggressive, underlying_objects, underlying_objects_for_code_gen,
};
pub use analysis::value_tracking::select_pattern::{
    MinMaxIntrinsic, MinMaxOperation, SelectPatternFlavor, SelectPatternMatch,
    SelectPatternNanBehavior, SelectPatternResult, can_convert_to_min_or_max_intrinsic,
    match_decomposed_select_pattern, match_select_pattern, select_pattern,
};
pub use analysis::value_tracking::speculation::{
    DEFAULT_TRANSFER_SCAN_LIMIT, SpeculationOptions, block_transfers_execution_to_successor,
    instructions_transfer_execution_to_successor, intrinsic_propagates_poison,
    is_assume_like_intrinsic, is_guaranteed_to_execute_for_every_iteration,
    is_guaranteed_to_transfer_execution_to_successor, is_not_cross_lane_operation,
    is_safe_to_speculatively_execute, is_safe_to_speculatively_execute_with_opcode,
    is_safe_to_speculatively_execute_with_variable_replaced, may_have_non_def_use_dependency,
    must_execute_ub_if_poison_on_path_to, must_trigger_ub, program_undefined_if_poison,
    program_undefined_if_undef_or_poison,
};
pub use analysis::value_tracking::{
    CondContext, KnownBitsAnalysis, KnownBitsAnalysisResult, MAX_ANALYSIS_RECURSION_DEPTH,
    NswRequirement, PoisonPolicy, ValueTrackingQuery, adjust_known_bits_for_select_arm,
    can_create_poison, can_create_undef_or_poison, collect_possible_values, compute_constant_range,
    compute_constant_range_including_known_bits, compute_known_bits,
    compute_known_bits_from_context, compute_max_significant_bits, compute_num_sign_bits,
    compute_overflow_for_signed_add, compute_overflow_for_signed_mul,
    compute_overflow_for_signed_sub, compute_overflow_for_unsigned_add,
    compute_overflow_for_unsigned_mul, compute_overflow_for_unsigned_sub, have_no_common_bits_set,
    implies_poison, is_known_inversion, is_known_negation, is_known_negative, is_known_non_equal,
    is_known_non_negative, is_known_non_zero, is_known_not_poison, is_known_not_undef,
    is_known_not_undef_or_poison, is_known_one, is_known_positive, is_known_to_be_a_power_of_two,
    is_known_zero, is_only_used_in_zero_comparison, is_only_used_in_zero_equality_comparison,
    is_sign_bit_check, known_bits_from_operator, masked_value_is_zero, propagates_poison,
    strip_null_test, vscale_range,
};
pub use analysis::vector_utils::{
    DemandedOperandElements, MaskedSlide, ShuffleSource, create_interleave_mask,
    create_replicated_mask, create_sequential_mask, create_stride_mask, create_unary_mask,
    deinterleave_intrinsic_factor, find_scalar_element,
    horizontal_demanded_elements_for_first_operand, interleave_intrinsic_factor, is_splat_value,
    is_trivially_scalarizable, is_trivially_vectorizable,
    is_vector_intrinsic_with_struct_return_overload_at_field, mask_contains_all_one_or_undefined,
    mask_is_all_one_or_undefined, mask_is_all_zero_or_undefined, masked_slide_pair,
    narrow_shuffle_mask_elements, possibly_demanded_elements_in_mask, scale_shuffle_mask_elements,
    shuffle_demanded_elements, shuffle_mask_with_widest_elements, splat_index, splat_value,
    widen_shuffle_mask_elements, widen_shuffle_mask_elements_in_pairs,
};
pub use array_len::{ArrLen, ArrLenDyn, ArrayLen, StaticArrayLen};
pub use element::{ElemDyn, PointerShape, StaticVecElem, VecElem, WrapWitness};
pub use int_width::{
    IntDyn, IntWidth, IntoConstantInt, IntoIntValue, StaticIntWidth, WiderThan, Width,
};
pub use vec_len::{Len, LenDyn, ScalableLen, StaticVecLen, VecLen};
// `bool`/`i8`/`i16`/`i32`/`i64`/`i128` are std types — no re-export.

#[cfg(feature = "macros")]
pub use llvmkit_macros::IrStruct;

/// Derive standard traits on branded analysis results without adding bounds on the brand.
pub use llvmkit_macros::Branded;
