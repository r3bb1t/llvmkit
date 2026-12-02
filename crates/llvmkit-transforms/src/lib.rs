#![forbid(unsafe_code)]
//! LLVM optimization passes and the built-in textual pass registry.

pub mod dce;
pub mod debugify;
pub mod inst_simplify;
pub mod pass_builder;
mod promote_memory_to_register;
pub mod redundant_loads;

pub use dce::dce;
pub use debugify::debugify;
pub use inst_simplify::InstSimplifyPass;
pub use pass_builder::{
    AliasEvaluationOutput, RegisteredFunctionPass, RegisteredModulePass,
    parse_function_pass_pipeline, parse_module_pass_pipeline,
    parse_module_pass_pipeline_with_alias_output,
};
pub use promote_memory_to_register::{alloca_phi_blocks, is_alloca_promotable};
pub use redundant_loads::eliminate_redundant_loads;
