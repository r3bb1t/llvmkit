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
//! A pass is one `impl` block. Declare a capability *rung* (`type Access`) — how
//! much of the IR it may touch — plus the analyses it needs; the driver derives
//! preservation and whether the output module stays [`Verified`]. Over-claiming
//! what a pass preserves is a compile error, not a stale-analysis miscompile.
//!
//! ```
//! use llvmkit_ir::{function_pass, DominatorTreeAnalysis, IrResult};
//!
//! struct EntryReachable;
//!
//! #[function_pass(name = "entry-reachable", access = Inspect, requires = [DominatorTreeAnalysis])]
//! impl EntryReachable {
//!     fn run(&mut self, cx: FnCx<Self>) -> IrResult<FnReport> {
//!         let dt = cx.analysis::<DominatorTreeAnalysis, _>();
//!         if let Some(entry) = cx.function().entry_block() {
//!             let _reachable = dt.is_reachable_from_entry(entry);
//!         }
//!         Ok(cx.done()) // `Inspect` has no `cx.mutate()`; the module stays Verified
//!     }
//! }
//! ```
//!
//! Run one pass with [`run_function_pass`] / [`run_module_pass`], compose several
//! at compile time with [`function_pipeline`] / [`module_pipeline`], or assemble
//! one at run time with [`DynFunctionPipeline`]. **The full pass guide — the
//! capability rungs, the three run modes, and mutating passes — is in the
//! [`pass_manager`] module docs**; the `#[function_pass]` / `#[module_pass]`
//! sugar is documented on [`macro@function_pass`]. Runnable end-to-end demos are
//! in the crate's `examples/` (`pass_manager_demo.rs`, `authored_pass.rs`).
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
//! A few transform passes ship today (`dce`, `InstSimplifyPass`,
//! `simplify_demanded_bits_pass`), and pipeline recipes plus a textual-pipeline
//! parser are in [`pass_pipeline`]. The surface is still intentionally
//! incomplete: a broad built-in transform library, bitcode, and a
//! pipeline-*execution* engine (running a parsed pipeline) are ahead.

pub mod addr_space;
pub mod alias_analysis;
pub mod alias_analysis_evaluator;
pub mod align;
pub mod analysis;
pub mod ap_float;
pub mod ap_int;
pub mod argument;
pub mod array_len;
pub mod asm_writer;
pub mod assumptions;
pub mod atomic_ordering;
pub mod atomicrmw_binop;
pub mod attribute_mask;
pub mod attributes;
pub mod auto_upgrade;
mod basic_alias_analysis;
pub mod basic_block;
pub mod block_params;
pub mod block_state;
pub mod calling_conv;
pub mod capability;
pub mod cfg;
pub mod cfg_update;
pub mod cmp_predicate;
pub mod comdat;
pub mod constant;
pub mod constant_fold;
pub mod constant_folding;
pub mod constant_range;
pub mod constant_range_list;
pub mod constants;
pub mod data_layout;
pub mod dce;
pub mod debug_loc;
pub mod demanded_bits;
pub mod denormal_mode;
pub mod derived_types;
pub mod dominator_tree;
pub mod dwarf;
pub mod eh_personalities;
pub mod element;
pub mod error;
pub mod float_kind;
pub mod fmf;
pub mod fp_class;
pub mod fp_predicate;
pub mod function;
pub mod function_signature;
pub mod gc_strategy;
pub mod gep_no_wrap_flags;
pub mod global_alias;
pub mod global_ifunc;
pub mod global_value;
pub mod global_variable;
pub mod implied_conditions;
pub mod inline_asm;
pub mod inst_simplify;
pub mod instr_types;
pub mod instruction;
pub mod instructions;
pub mod int_width;
pub mod intrinsic_inst;
pub mod intrinsics;
pub mod ir_builder;
pub mod iter;
pub(crate) mod keyed_list;
pub mod known_bits;
pub mod known_fp_class;
pub mod layout_token;
pub(crate) mod llvm_context;
pub mod marker;
pub mod matchers;
pub mod md5;
pub mod memory_location;
pub mod memory_ssa;
pub mod metadata;
pub mod module;
pub mod module_flags;
pub mod module_summary_index;
pub mod named_md_node;
pub mod operator;
pub mod optimization_level;
pub mod pass_access;
pub mod pass_builder;
pub mod pass_context;
pub mod pass_handler;
pub mod pass_instrumentation;
pub mod pass_manager;
pub mod pass_pipeline;
pub(crate) mod phi_check;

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
pub mod pointer_analysis;
pub mod redundant_loads;
pub mod select_pattern;
pub(crate) mod slot_hash;
pub mod speculation;
pub mod ssa_builder;
pub mod struct_body_state;
pub mod struct_schema;
pub mod sync_scope;
pub mod target_library_info;
pub mod term_open_state;
pub mod r#type;
pub mod type_components;
pub mod type_size;
pub mod typed_pointer_type;
pub mod typed_pointer_value;
pub mod r#use;
pub(crate) mod use_list;
pub mod user;
pub mod value;
pub mod value_id;
pub mod value_symbol_table;
pub mod value_tracking;
pub mod vec_len;
pub mod vector_utils;
pub mod verifier;
pub mod worklist;

pub mod unnamed_addr;
pub use analysis::{
    AllAnalysesOnFunction, AllAnalysesOnModule, Analyses, AnalysisKeyId, AnalysisSelector,
    AnalysisSetKeyId, CfgAnalyses, CfgIncremental, FunctionAnalysis, FunctionAnalysisInvalidator,
    FunctionAnalysisList, FunctionAnalysisManager, FunctionAnalysisManagerModuleProxy,
    FunctionAnalysisResult, Idx0, Idx1, Idx2, Idx3, Idx4, Idx5, Idx6, Idx7, ModuleAnalysis,
    ModuleAnalysisInvalidator, ModuleAnalysisList, ModuleAnalysisManager, ModuleAnalysisResult,
    ModuleAnalysisSelector, PrefetchableAnalysis, PreservedAnalyses, PreservedAnalysisChecker,
    RepairOutcome,
};
pub use ap_float::{
    ApFloat, ApFloatCategory, ApFloatCmpResult, ApFloatNextDirection, ApFloatSemantics,
    ApFloatSign, ApFloatStatus, BinaryExponent, Exactness, LosesInfo, NanPayload, RoundingMode,
};
pub use ap_int::{ApInt, ApIntDivRem, ApIntRounding, ApIntTruncation, Signedness};
pub use argument::Argument;
pub use atomic_ordering::AtomicOrdering;
pub use atomicrmw_binop::AtomicRmwBinOp;
pub use attribute_mask::AttributeMask;
pub use attributes::{
    AllocFnKind, AttrIndex, AttrKind, Attribute, AttributeList, AttributePositions, AttributeSet,
    AttributeStorage, CaptureComponents, CaptureInfo, MemoryClass, MemoryEffects, ModRefInfo,
    StrBoolAttrKind,
};
pub use basic_block::{BasicBlock, BasicBlockLabel, BlockCall, IntoBasicBlockLabel};
pub use block_params::{BlockParams, BlockParamsDyn};
pub use block_state::{BlockTerminationState, Terminated, Unterminated};
pub use calling_conv::CallingConv;
pub use capability::{CanMutate, Capability, CapabilityOf, ModuleState, Mutable, ReadOnly};
pub use cfg::{BasicBlockEdge, FunctionCfg};
pub use cfg_update::{CfgEdge, CfgUpdate};
pub use cmp_predicate::{CmpPredicate, FloatPredicate, IntPredicate, PredicateWithSameSign};
pub use comdat::{ComdatRef, SelectionKind};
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
pub use constant_folding::{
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
pub use dce::dce;
pub use debug_loc::DebugLoc;
pub use demanded_bits::{
    DemandedBits, DemandedBitsAnalysis, SimplifyDemandedBitsResult, simplify_demanded_bits,
    simplify_demanded_bits_pass,
};
pub use denormal_mode::{DenormalMode, DenormalModeKind, DenormalModeSide};
pub use derived_types::{
    AggregateType, AnyTypeEnum, ArrayType, BasicMetadataTypeEnum, BasicTypeEnum, FloatType,
    FunctionType, IntType, LabelType, MetadataType, PointerType, SizedType, StructType,
    TargetExtProperty, TargetExtType, TokenType, VectorType, VoidType,
};
pub use dominator_tree::{DominatorTree, DominatorTreeAnalysis, DominatorTreeBlock};
pub use error::{
    AggregateInstruction, ArithmeticFamily, Blame, BlockError, BlockSplit, BrandError,
    BuilderError, CfgEditError, ConstantError, ConstantExprError, DataLayoutError,
    EditedTerminator, GepConstantError, InvalidValueNameReason, IrError, IrResult, OperandCheck,
    PtrAuthRequirement, RenderedType, SwitchSuccessorEdit, TargetExtParameterRule, TypeKindLabel,
    TypePosition, ValueCategoryLabel, VerifierRule, VerifierSubject,
};
pub use fmf::FastMathFlags;
pub use function::{FunctionBasicBlocks, FunctionBuilder, FunctionValue, IntoCallee};
pub use function_signature::{
    CallArgs, FunctionParam, FunctionParamList, FunctionReturn, FunctionSignature, IntoCallArg,
    IntoTypedCallee, IntoVarArgsCallee, TypedFunctionValue, TypedVarArgsFunctionValue,
};
pub use gep_no_wrap_flags::GepNoWrapFlags;
pub use global_alias::{GlobalAlias, GlobalAliasBuilder};
pub use global_ifunc::{GlobalIfunc, GlobalIfuncBuilder};
pub use global_value::{DllStorageClass, GlobalValue, Linkage, ThreadLocalMode, Visibility};
pub use global_variable::{CodeModel, GlobalBuilder, GlobalVariable, SanitizerMetadata};
pub use inline_asm::{
    AsmDialect, ConstraintInfo, ConstraintKind, ConstraintParseError, InlineAsm, InlineAsmOptions,
    InlineAsmVerifyError, SubConstraint, parse_constraints, verify_inline_asm,
};
pub use inst_simplify::InstSimplifyPass;
pub use instr_types::{
    AddFlags, AshrFlags, AtomicCmpXchgConfig, AtomicRmwConfig, AtomicRmwFlags, BinaryOpcode,
    CallAttributeData, CastOpcode, CastOperation, CmpXchgFlags, ExactFlags, IcmpFlags,
    IntBinOpFlags, LshrFlags, MulFlags, OperandBundleDef, OperandBundleTag, OperandBundleUse,
    OrFlags, OverflowFlags, SdivFlags, ShlFlags, ShuffleMaskElem, SubFlags, TailCallKind,
    TruncFlags, UdivFlags, UiToFpFlags, UnaryOpcode, ZextFlags,
};
pub use instruction::{
    CastKind, Classified, Instruction, InstructionKind, InstructionView, NonTerminator, PhiKind,
    PlacedInstruction, TerminatorKind,
};
pub use instructions::{
    AddInst, AddrSpaceCastInst, AllocaInst, AndInst, AshrInst, AtomicCmpXchgInst, AtomicRmwInst,
    BinaryOp, BitCastInst, BranchInst, CallBase, CallBrInst, CallInst, Callee, CatchPadInst,
    CatchReturnInst, CatchSwitchInst, CleanupPadInst, CleanupReturnInst, Cmp, DetachedCallSite,
    ExtractElementInst, ExtractValueInst, FaddInst, FcmpInst, FdivInst, FenceInst, FmulInst,
    FnegInst, FpExtInst, FpPhiInst, FpToSiInst, FpToUiInst, FpTruncInst, FreezeInst, FremInst,
    FsubInst, GepInst, IcmpInst, IndirectBrInst, InsertElementInst, InsertValueInst, IntToPtrInst,
    InvokeInst, LandingPadInst, LoadInst, LshrInst, MulInst, OrInst, OtherPhiInst, PhiInst,
    PointerPhiInst, PtrToAddrInst, PtrToIntInst, ResumeInst, RetInst, SdivInst, SelectInst,
    SextInst, ShlInst, ShuffleVectorInst, SiToFpInst, SremInst, StoreInst, SubInst, SwitchInst,
    TruncInst, TypedCallInst, UdivInst, UiToFpInst, UnreachableInst, UremInst, VaArgInst, XorInst,
    ZextInst,
};
pub use instructions::{
    cast_is_valid, indexed_aggregate_type, indexed_gep_type, is_eliminable_cast_pair,
};
pub use intrinsic_inst::{IntrinsicInst, LifetimeIntrinsic, MemIntrinsic};
pub use intrinsics::{
    BinaryIntrinsic, IntrinsicDescriptor, IntrinsicId, IntrinsicNameResolution,
    descriptor_for_callee, resolve_intrinsic_name,
};
pub use ir_builder::constant_folder::ConstantFolder;
pub use ir_builder::folder::{IrBuilderFolder, TrustedFolder};
pub use ir_builder::no_folder::NoFolder;
pub use ir_builder::{
    AllocaBuilder, BuilderPositionState, CallBuilder, CallSiteConfig, InPass, InsertPoint,
    InsertionPlace, IrBuilder, LoadBuilder, PastAllocas, PositionedAtEnd, PositionedBefore,
    Positioning, Repositionable, SelectArm, SelectNarrow, StoreBuilder, Terminating, Unpositioned,
};
pub use known_bits::{AddSubOperation, KnownBits, ShiftAmountKnowledge};
pub use layout_token::LayoutToken;
pub use marker::{Dyn, Ptr, ReturnMarker};
pub use memory_location::{
    AliasMetadata, LocationExtent, LocationSize, MemoryInstruction, MemoryLocation, VerifiedRead,
};
pub use memory_ssa::{
    MemoryAccess, MemoryAccessKind, MemoryIncoming, MemorySsa, MemorySsaAnalysis, MemorySsaRead,
    MemorySsaViolation, MemoryVersion,
};
pub use metadata::{
    DwarfExpressionOperand, MetadataAttachmentKind, MetadataAttachmentSet, MetadataField,
    MetadataFieldKind, MetadataFieldValue, MetadataId, MetadataKind, SpecializedMetadataBody,
    SpecializedMetadataField, SpecializedMetadataKind, SpecializedMetadataNode,
};
pub use module::{
    ComdatView, DynBrand, GlobalAliasView, GlobalIfuncView, GlobalVariableView, Module,
    ModuleBrand, ModuleId, ModuleRef, ModuleView, PreservedUseListOrder, UniqueBrand, Unverified,
    Verified,
};
pub use module_flags::{ModuleFlagBehavior, ModuleFlagEntry, ModuleFlagKey};
pub use named_md_node::{NamedMetadataId, NamedMetadataName};
pub use operator::{
    OverflowingBinaryOperator, PossiblyExactOperator, is_supported_floating_point_type,
};
pub use optimization_level::{
    OptLevelO0, OptLevelO1, OptLevelO2, OptLevelO3, OptLevelOs, OptLevelOz, OptimizationLevel,
    OptimizationLevelMarker, ThinOrFullLtoPhase,
};
pub use pass_access::{
    Downgrades, FnAccess, Inspect, ModAccess, MutatingFn, MutatingModule, PatchBody,
    PipelineVerdict, ReshapeCfg, RewriteModule, StaysVerified, VerdictFold,
};
pub use pass_builder::{
    PassLayer, PipelineEntryKind, RegisteredFunctionPass, RegisteredModulePass,
    UnmodeledPassManager, parse_function_pass_pipeline, parse_module_pass_pipeline,
};
pub use pass_context::{
    BasicBlockView, BlockInstructionViews, BrEdit, CallBrEdit, CondBrEdit, FnCx, FnPatch, FnReport,
    FnReshape, FunctionBasicBlockViews, FunctionBody, FunctionView, IntoFunctionId, InvokeEdit,
    ModCx, ModReport, ModuleEditor, ModuleFunctionViews, PatchFunctions, ReshapeFunctions,
    SwitchEdit, TermEdit,
};
pub use pass_handler::{
    BodyEditor, CfgEditor, Dominators, FunctionAnalysisInput, FunctionPhases, ModuleAnalysisInput,
    ModulePhases, alias_evaluator, inspect_function, inspect_module, inspect_module_with_functions,
    inspect_then_patch, inspect_then_reshape, inspect_then_rewrite, iterative_function,
    iterative_module, iterative_patch, no_op_function, no_op_module, require_dominator_tree,
    verify_memory_ssa,
};
pub use pass_instrumentation::{PassInstrumentationAnalysis, PassInstrumentationCallbacks};
pub use pass_manager::{
    DynFunctionPipeline, DynModulePipeline, DynReadOnlyFunctionPipeline, DynReadOnlyModulePipeline,
    ForEachFunction, FunctionAdaptorInvalidation, FunctionPass, FunctionPassList, FunctionPipeline,
    FunctionPipelineExecute, FunctionPipelineMember, ModulePass, ModulePassList, ModulePipeline,
    ModulePipelineExecute, ModulePipelineMember, PassExecution, PipelineOutline, ProvidesToken,
    ReadOnlyFn, ReadOnlyMod, VerdictCarry, for_each_function, function_pipeline, module_pipeline,
    run_function_pass, run_module_pass,
};
pub use pass_pipeline::{
    MAX_COMPOSED_PASS_PIPELINE_NESTING, MAX_PASS_PIPELINE_NESTING, PipelineNestingBound,
};
// Textual-pipeline names, recipe data and the parsed AST. The text is made
// runnable by `pass_builder` (`parse_module_pass_pipeline`,
// `parse_function_pass_pipeline`, re-exported above); the recipes are data
// only, since most of their passes are not ported. Kept importable from the
// crate root, but hidden from the crate-root doc listing so the runnable
// pass-authoring surface stays findable; browse them on the [`pass_pipeline`]
// module page instead.
#[doc(hidden)]
pub use pass_pipeline::{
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
#[doc(hidden)]
pub use phi_check::{PhiCoherenceError, check_function_phi_coherence};
pub use redundant_loads::eliminate_redundant_loads;
pub use ssa_builder::{
    FloatVariable, IntVariable, IntoIrResult, PointerVariable, SsaBlock, SsaBuilder, SsaBuilderId,
    SsaState,
};
pub use struct_body_state::{BodySet, Opaque, StructBodyDyn, StructBodyState};
pub use struct_schema::{
    ArrayElementLayout, FieldArg, FieldLayout, FieldList, FieldOf, IntoIrField, IntoLayoutValue,
    IrField, LayoutValue, LoweredField, SchemaValue, StructFieldAt, StructFields, StructOf,
    StructSchema, StructSchemaValue,
};
pub use sync_scope::SyncScope;
pub use target_library_info::{LibFunc, TargetLibraryInfo};
pub use r#type::{IrType, MAX_INT_BITS, MIN_INT_BITS, Type, TypeKind};
pub use type_components::{ArrayElement, VectorElement, lanes};
pub use type_size::TypeSize;
pub use typed_pointer_type::{TypedPointee, TypedPointerElement, TypedPointerType};
pub use typed_pointer_value::TypedPointerValue;
pub use unnamed_addr::UnnamedAddr;
pub use r#use::Use;
pub use user::User;
pub use value::{
    ArrayValue, FloatValue, FunctionTypedValue, HasDebugLoc, HasName, IntValue, IntoErasedValue,
    IntoPointerValue, IsValue, PointerValue, SetName, StructValue, Typed, UseListOrderError, Value,
    ValueCategory, VectorValue,
};
pub use value_id::{
    AtomicCmpXchgInstId, AtomicRmwInstId, BlockId, CallInstId, FloatValueId, FpPhiInstId,
    FreezeInstId, FunctionId, GlobalAliasId, GlobalId, GlobalIfuncId, IntValueId, IntrinsicInstId,
    OtherPhiInstId, PhiInstId, PointerPhiInstId, PointerValueId, TypedCallInstId, TypedFunctionId,
    TypedVarArgsFunctionId, VaArgInstId, ValueId, ViewIn,
};
pub use worklist::Worklist;

pub use alias_analysis::{AAConfiguration, AAManager, AAResults, AliasResult};
pub use alias_analysis_evaluator::{
    AliasEvaluation, evaluate_aliases, evaluate_aliases_with_metadata,
};
pub use align::{Align, MaybeAlign};
pub use float_kind::{
    Bfloat, FloatDyn, FloatKind, FloatWiderThan, Fp128, Half, IntoConstantFloat, IntoFloatValue,
    PpcFp128, StaticFloatKind, X86Fp80,
};
// `f32`/`f64` are std types — no re-export needed.
pub use fp_class::{FloatUnitKind, FpClassTest, KnownFpClass, MinMaxKind, RoundingIntrinsic};
pub use fp_predicate::{
    ImpliedFpClasses, fcmp_implies_class, fcmp_implies_class_of_class,
    fcmp_implies_class_of_constant, fcmp_to_class_test, fcmp_to_class_test_of_constant,
};
pub use known_fp_class::{
    adjust_known_fp_class_for_select_arm, can_ignore_sign_bit_of_nan, can_ignore_sign_bit_of_zero,
    cannot_be_negative_zero, cannot_be_ordered_less_than_zero, compute_known_fp_class,
    compute_known_fp_class_all, compute_known_fp_class_with_flags, compute_known_fp_sign_bit,
    is_known_never_infinity, is_known_never_infinity_or_nan, is_known_never_nan,
};
pub use value_tracking::analyze_known_bits_from_and_xor_or;

pub use addr_space::{AddrSpace, AddressSpace, Space, SpaceDyn, address_space};
pub use array_len::{ArrLen, ArrLenDyn, ArrayLen, StaticArrayLen};
pub use assumptions::{
    Assumption, AssumptionCache, AssumptionSource, DomConditionCache,
    find_values_affected_by_condition, is_valid_assume_for_context, will_not_free_between,
};
pub use element::{ElemDyn, StaticVecElem, VecElem, WrapWitness};
pub use implied_conditions::{
    is_implied_by_dom_condition, is_implied_by_dom_condition_decomposed, is_implied_condition,
    is_implied_condition_decomposed,
};
pub use int_width::{
    IntDyn, IntWidth, IntoConstantInt, IntoIntValue, StaticIntWidth, WiderThan, Width,
};
pub use pointer_analysis::{
    BytewiseValue, ConstantDataArraySlice, MAX_LOOKUP_SEARCH_DEPTH,
    argument_aliasing_to_returned_pointer, constant_data_array_info, constant_string_info,
    find_alloca_for_value, find_inserted_value, is_bytewise_value,
    is_intrinsic_returning_pointer_aliasing_argument_without_capturing,
    only_used_by_lifetime_markers, only_used_by_lifetime_markers_or_droppable_instructions,
    pointer_base_with_constant_offset, string_length, underlying_object,
    underlying_object_aggressive, underlying_objects, underlying_objects_for_code_gen,
};
pub use select_pattern::{
    MinMaxIntrinsic, MinMaxOperation, SelectPatternFlavor, SelectPatternMatch,
    SelectPatternNanBehavior, SelectPatternResult, can_convert_to_min_or_max_intrinsic,
    match_decomposed_select_pattern, match_select_pattern, select_pattern,
};
pub use speculation::{
    DEFAULT_TRANSFER_SCAN_LIMIT, SpeculationOptions, block_transfers_execution_to_successor,
    instructions_transfer_execution_to_successor, intrinsic_propagates_poison,
    is_assume_like_intrinsic, is_guaranteed_to_execute_for_every_iteration,
    is_guaranteed_to_transfer_execution_to_successor, is_not_cross_lane_operation,
    is_safe_to_speculatively_execute, is_safe_to_speculatively_execute_with_opcode,
    is_safe_to_speculatively_execute_with_variable_replaced, may_have_non_def_use_dependency,
    must_execute_ub_if_poison_on_path_to, must_trigger_ub, program_undefined_if_poison,
    program_undefined_if_undef_or_poison,
};
pub use value_tracking::{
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
pub use vec_len::{Len, LenDyn, StaticVecLen, VecLen};
pub use vector_utils::{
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
// `bool`/`i8`/`i16`/`i32`/`i64`/`i128` are std types — no re-export.

#[cfg(feature = "macros")]
pub use llvmkit_macros::{IrStruct, function_pass, module_pass};

// Crate-internal: the bound-free derive every branded view type uses. One
// re-export so the sites say `use crate::Branded;` — if the derive ever moves
// in-crate (RFC 3698 `macro_derive`), this is the only line that changes.
pub(crate) use llvmkit_macros::Branded;
