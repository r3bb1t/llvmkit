#![forbid(unsafe_code)]
//! LLVM optimization passes and the built-in textual pass registry.

pub mod passes;
pub mod scalar;
pub mod utils;

pub use passes::pass_builder::{
    AliasEvaluationOutput, RegisteredFunctionPass, RegisteredModulePass,
    parse_function_pass_pipeline, parse_module_pass_pipeline,
    parse_module_pass_pipeline_with_alias_output,
};
pub use scalar::dce::dce;
pub use scalar::inst_simplify_pass::InstSimplifyPass;
pub use scalar::redundant_loads::eliminate_redundant_loads;
pub use utils::debugify::debugify;
pub use utils::promote_memory_to_register::{alloca_phi_blocks, is_alloca_promotable};
