//! The name-to-pass half of `PassBuilder` (`llvm/lib/Passes/PassBuilder.cpp`).
//! Resolves a textual pipeline ([`parse_pass_pipeline_text`]) into a runnable
//! [`DynModulePipeline`] or [`DynFunctionPipeline`].
//!
//! Each routine here ports its upstream counterpart arm for arm:
//! [`parse_module_pass_pipeline`] is `parsePassPipeline(ModulePassManager &,
//! StringRef)`, [`parse_function_pass_pipeline`] is
//! `parsePassPipeline(FunctionPassManager &, StringRef)`, and the element
//! walks are `parseModulePass` / `parseFunctionPass`. Two things are narrower
//! than upstream, and each refuses rather than guesses:
//!
//! - **The registry is the passes llvmkit ports.** [`RegisteredModulePass`]
//!   and [`RegisteredFunctionPass`] are the rows of upstream's
//!   `PassRegistry.def` that exist here; any other name is refused with
//!   upstream's "unknown pass" message, as upstream refuses a name it does not
//!   register.
//! - **Only the module and function layers are modeled.** The pass managers
//!   of the other layers (`cgscc`, `coro-cond`, `loop`, `loop-mssa`,
//!   `machine-function`) are refused with [`IrError::UnmodeledPassManager`],
//!   which names the manager.
//!
//! Both are recorded in `docs/divergences.md`.

use crate::scalar::dce::dce;
use crate::scalar::inst_simplify_pass::InstSimplifyPass;
use crate::utils::debugify::debugify;
use llvmkit_ir::module::ModuleBrand;
use llvmkit_ir::pass_handler::{
    alias_evaluator, alias_evaluator_with_queries, no_op_function, no_op_module, print_memory_ssa,
    require_dominator_tree, verify_memory_ssa,
};
use llvmkit_ir::pass_manager::{
    DynFunctionPipeline, DynModulePipeline, FunctionAdaptorInvalidation,
};
use llvmkit_ir::passes::pass_pipeline::{
    AA_EVAL, DCE, DEBUGIFY, FunctionPassScope, INSTSIMPLIFY, ModulePassScope, NO_OP_FUNCTION,
    NO_OP_MODULE, PRINT_MEMORYSSA, PassName, PassPipelineElement, REQUIRE_DOMTREE,
    VERIFY_MEMORYSSA, parse_pass_pipeline_text,
};
use llvmkit_ir::{IrError, IrResult, PassLayer, PipelineEntryKind, UnmodeledPassManager};

/// Diagnostic output of a textual pipeline's `aa-eval` passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AliasEvaluationOutput {
    /// Print aggregate query counts.
    #[default]
    Summary,
    /// Print individual query answers and the counts.
    QueriesAndSummary,
}

/// Declares a closed name table: the enum, its every variant in declaration
/// order (`all()`), each variant's spelling (`$spelling_fn`), and the lookup
/// from a spelling back to its variant (`from_name`, `Name == NAME` as
/// upstream's `PassRegistry.def` rows match), all from one list. A variant
/// cannot exist without appearing in `all()`, so it cannot be left out of
/// name resolution.
macro_rules! name_table {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident => $spelling:expr,
            )+
        }
        $(#[$spelling_meta:meta])*
        pub const fn $spelling_fn:ident(self) -> $spelling_ty:ty;
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $(
                $(#[$variant_meta])*
                $variant,
            )+
        }

        impl $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Every variant, in declaration order.
            pub fn all() -> impl Iterator<Item = Self> {
                Self::ALL.iter().copied()
            }

            $(#[$spelling_meta])*
            pub const fn $spelling_fn(self) -> $spelling_ty {
                match self {
                    $(Self::$variant => $spelling,)+
                }
            }

            /// The variant spelled `name`, if any.
            pub fn from_name(name: &str) -> Option<Self> {
                Self::all().find(|variant| variant.$spelling_fn().as_str() == name)
            }
        }
    };
}

name_table! {
    /// A module pass a textual pipeline can name: the `MODULE_PASS` rows of
    /// upstream's `PassRegistry.def` that llvmkit ports, in that file's order.
    pub enum RegisteredModulePass {
        /// `debugify`: [`debugify`].
        Debugify => DEBUGIFY,
        /// `no-op-module`: [`no_op_module`].
        NoOp => NO_OP_MODULE,
    }
    /// The name a textual pipeline spells this pass with.
    pub const fn name(self) -> PassName<ModulePassScope>;
}

impl RegisteredModulePass {
    /// Appends a new instance of this pass: the row's `CREATE_PASS`.
    pub fn push_into<'ctx, B: ModuleBrand + 'ctx>(self, pipeline: &mut DynModulePipeline<'ctx, B>) {
        match self {
            Self::Debugify => pipeline.push(debugify::<B>()),
            Self::NoOp => pipeline.push(no_op_module::<B>()),
        }
    }
}

name_table! {
    /// A function pass a textual pipeline can name: the `FUNCTION_PASS` rows
    /// of upstream's `PassRegistry.def` that llvmkit ports, in that file's
    /// order.
    pub enum RegisteredFunctionPass {
        /// `aa-eval`: [`alias_evaluator`].
        AliasEvaluator => AA_EVAL,
        /// `dce`: [`dce`].
        Dce => DCE,
        /// `instsimplify`: [`InstSimplifyPass`].
        InstSimplify => INSTSIMPLIFY,
        /// `no-op-function`: [`no_op_function`].
        NoOp => NO_OP_FUNCTION,
        /// `require<domtree>`: compute the forward dominator tree.
        RequireDomtree => REQUIRE_DOMTREE,
        /// `verify<memoryssa>`: [`verify_memory_ssa`].
        VerifyMemorySsa => VERIFY_MEMORYSSA,
        /// `print<memoryssa>`: [`print_memory_ssa`].
        PrintMemorySsa => PRINT_MEMORYSSA,
    }
    /// The name a textual pipeline spells this pass with.
    pub const fn name(self) -> PassName<FunctionPassScope>;
}

impl RegisteredFunctionPass {
    /// Appends a new instance of this pass: the row's `CREATE_PASS`.
    pub fn push_into<'ctx, B: ModuleBrand + 'ctx>(
        self,
        pipeline: &mut DynFunctionPipeline<'ctx, B>,
    ) {
        self.push_with_output(pipeline, AliasEvaluationOutput::Summary);
    }

    fn push_with_output<'ctx, B: ModuleBrand + 'ctx>(
        self,
        pipeline: &mut DynFunctionPipeline<'ctx, B>,
        alias_output: AliasEvaluationOutput,
    ) {
        match self {
            Self::AliasEvaluator => match alias_output {
                AliasEvaluationOutput::Summary => pipeline.push(alias_evaluator::<B>()),
                AliasEvaluationOutput::QueriesAndSummary => {
                    pipeline.push(alias_evaluator_with_queries::<B>());
                }
            },
            Self::Dce => pipeline.push(dce::<B>()),
            Self::InstSimplify => pipeline.push(InstSimplifyPass),
            Self::NoOp => pipeline.push(no_op_function::<B>()),
            Self::RequireDomtree => pipeline.push(require_dominator_tree::<B>()),
            Self::VerifyMemorySsa => pipeline.push(verify_memory_ssa::<B>()),
            Self::PrintMemorySsa => pipeline.push(print_memory_ssa::<B>()),
        }
    }
}

/// Builds the module pipeline `text` names.
///
/// Mirrors `PassBuilder::parsePassPipeline(ModulePassManager &, StringRef)`
/// (`PassBuilder.cpp`): when the first name is not a module-layer name but a
/// function-layer one, the whole pipeline runs over every function, as
/// upstream wraps it in `function(...)`; a first name of neither layer is
/// "unknown pass name" (or "unknown pipeline name" when it carries an inner
/// pipeline).
pub fn parse_module_pass_pipeline<'ctx, B: ModuleBrand + 'ctx>(
    text: &str,
) -> IrResult<DynModulePipeline<'ctx, B>> {
    parse_module_pass_pipeline_with_alias_output(text, AliasEvaluationOutput::Summary)
}

/// Build a module pipeline and select the diagnostic output of `aa-eval`.
pub fn parse_module_pass_pipeline_with_alias_output<'ctx, B: ModuleBrand + 'ctx>(
    text: &str,
    alias_output: AliasEvaluationOutput,
) -> IrResult<DynModulePipeline<'ctx, B>> {
    let pipeline = parse_pass_pipeline_text(text)?;
    let first = pipeline.first();
    let first_name = first.name().as_str();
    let mut module_pipeline = DynModulePipeline::new();
    if is_module_pass_name(first_name) {
        parse_module_pass_elements(&mut module_pipeline, pipeline.elements(), alias_output)?;
    } else if is_function_pass_name(first_name) {
        // Upstream rewrites the pipeline as `function(<pipeline>)`, which
        // `parseModulePass` resolves through `parseFunctionPipelineName`
        // (`function` carries no parameters) into a module-to-function
        // adaptor over the parsed function pipeline: built here directly.
        let mut function_pipeline = DynFunctionPipeline::with_opt_none_instrumentation();
        parse_function_pass_elements(&mut function_pipeline, pipeline.elements(), alias_output)?;
        module_pipeline
            .push_function_pipeline(function_pipeline, FunctionAdaptorInvalidation::FromReport)?;
    } else {
        // Upstream's CGSCC, loop-nest, loop and machine-function arms wrap
        // names of layers llvmkit does not model, and no name of those
        // layers is registered here, so the name is unknown.
        let kind = if first.is_leaf() {
            PipelineEntryKind::Pass
        } else {
            PipelineEntryKind::Pipeline
        };
        return Err(IrError::UnknownPipelineEntry {
            kind,
            name: first_name.to_owned(),
        });
    }
    Ok(module_pipeline)
}

/// Builds the function pipeline `text` names.
///
/// Mirrors `PassBuilder::parsePassPipeline(FunctionPassManager &, StringRef)`
/// (`PassBuilder.cpp`): the first name must be a function-layer name, or the
/// text is refused as "unknown function pass '…' in pipeline '…'".
pub fn parse_function_pass_pipeline<'ctx, B: ModuleBrand + 'ctx>(
    text: &str,
) -> IrResult<DynFunctionPipeline<'ctx, B>> {
    let pipeline = parse_pass_pipeline_text(text)?;
    let first_name = pipeline.first().name().as_str();
    if !is_function_pass_name(first_name) {
        return Err(IrError::UnknownFunctionPassInPipeline {
            name: first_name.to_owned(),
            pipeline: text.to_owned(),
        });
    }
    let mut function_pipeline = DynFunctionPipeline::with_opt_none_instrumentation();
    parse_function_pass_elements(
        &mut function_pipeline,
        pipeline.elements(),
        AliasEvaluationOutput::Summary,
    )?;
    Ok(function_pipeline)
}

/// Mirrors `parseModulePassPipeline`: each element in order, stopping at the
/// first error.
fn parse_module_pass_elements<'ctx, B: ModuleBrand + 'ctx>(
    pipeline: &mut DynModulePipeline<'ctx, B>,
    elements: &[PassPipelineElement],
    alias_output: AliasEvaluationOutput,
) -> IrResult<()> {
    for element in elements {
        parse_module_pass(pipeline, element, alias_output)?;
    }
    Ok(())
}

/// Mirrors `parseFunctionPassPipeline`: each element in order, stopping at
/// the first error.
fn parse_function_pass_elements<'ctx, B: ModuleBrand + 'ctx>(
    pipeline: &mut DynFunctionPipeline<'ctx, B>,
    elements: &[PassPipelineElement],
    alias_output: AliasEvaluationOutput,
) -> IrResult<()> {
    for element in elements {
        parse_function_pass(pipeline, element, alias_output)?;
    }
    Ok(())
}

/// Mirrors `PassBuilder::parseModulePass` (`PassBuilder.cpp`).
fn parse_module_pass<'ctx, B: ModuleBrand + 'ctx>(
    pipeline: &mut DynModulePipeline<'ctx, B>,
    element: &PassPipelineElement,
    alias_output: AliasEvaluationOutput,
) -> IrResult<()> {
    let name = element.name().as_str();
    let inner = element.inner_pipeline();

    // First handle complex passes like the pass managers which carry
    // pipelines.
    if !inner.is_empty() {
        if name == "module" {
            let mut nested = DynModulePipeline::new();
            parse_module_pass_elements(&mut nested, inner, alias_output)?;
            pipeline.push_pipeline(nested)?;
            return Ok(());
        }
        match UnmodeledPassManager::from_name(name) {
            Some(UnmodeledPassManager::CoroCond) => {
                // Upstream parses the inner module pipeline before wrapping
                // it, so an error inside is reported first.
                let mut nested = DynModulePipeline::<'ctx, B>::new();
                parse_module_pass_elements(&mut nested, inner, alias_output)?;
                return Err(IrError::UnmodeledPassManager {
                    manager: UnmodeledPassManager::CoroCond,
                });
            }
            // A CGSCC pipeline has no parser here to report its errors.
            Some(manager @ UnmodeledPassManager::Cgscc) => {
                return Err(IrError::UnmodeledPassManager { manager });
            }
            // The function-layer managers are not module-pipeline elements:
            // upstream falls through to "invalid use", as here.
            Some(
                UnmodeledPassManager::Loop
                | UnmodeledPassManager::LoopMssa
                | UnmodeledPassManager::MachineFunction,
            )
            | None => {}
        }
        if let Some(parameters) = parse_function_pipeline_name(name) {
            if parameters.no_rerun {
                return Err(IrError::NoRerunFunctionAdaptor);
            }
            let mut function_pipeline = DynFunctionPipeline::with_opt_none_instrumentation();
            parse_function_pass_elements(&mut function_pipeline, inner, alias_output)?;
            let invalidation = if parameters.eager_invalidate {
                FunctionAdaptorInvalidation::Eager
            } else {
                FunctionAdaptorInvalidation::FromReport
            };
            pipeline.push_function_pipeline(function_pipeline, invalidation)?;
            return Ok(());
        }
        // Normal passes can't have pipelines.
        return Err(IrError::PassUsedAsPipeline {
            layer: PassLayer::WholeModule,
            name: name.to_owned(),
        });
    }

    // Finally expand the registered passes: the module rows, then a function
    // row wrapped in a module-to-function adaptor.
    if let Some(pass) = RegisteredModulePass::from_name(name) {
        pass.push_into(pipeline);
        return Ok(());
    }
    if let Some(pass) = RegisteredFunctionPass::from_name(name) {
        // `createModuleToFunctionPassAdaptor(CREATE_PASS)`. A one-pass
        // function pipeline in the adaptor runs and invalidates exactly as
        // the bare pass would: its member invalidates from its own report,
        // and the pipeline's report adds only the function-analysis set the
        // adaptor preserves anyway.
        let mut function_pipeline = DynFunctionPipeline::with_opt_none_instrumentation();
        pass.push_with_output(&mut function_pipeline, alias_output);
        pipeline
            .push_function_pipeline(function_pipeline, FunctionAdaptorInvalidation::FromReport)?;
        return Ok(());
    }
    Err(IrError::UnknownPass {
        layer: PassLayer::WholeModule,
        name: name.to_owned(),
    })
}

/// Mirrors `PassBuilder::parseFunctionPass` (`PassBuilder.cpp`).
fn parse_function_pass<'ctx, B: ModuleBrand + 'ctx>(
    pipeline: &mut DynFunctionPipeline<'ctx, B>,
    element: &PassPipelineElement,
    alias_output: AliasEvaluationOutput,
) -> IrResult<()> {
    let name = element.name().as_str();
    let inner = element.inner_pipeline();

    // First handle complex passes like the pass managers which carry
    // pipelines.
    if !inner.is_empty() {
        if name == "function" {
            let mut nested = DynFunctionPipeline::new();
            parse_function_pass_elements(&mut nested, inner, alias_output)?;
            pipeline.push_pipeline(nested)?;
            return Ok(());
        }
        if let Some(manager) = UnmodeledPassManager::from_name(name)
            && manager.layer() == PassLayer::PerFunction
        {
            // A loop or machine-function pipeline has no parser here to
            // report its errors.
            return Err(IrError::UnmodeledPassManager { manager });
        }
        // Normal passes can't have pipelines.
        return Err(IrError::PassUsedAsPipeline {
            layer: PassLayer::PerFunction,
            name: name.to_owned(),
        });
    }

    // Now expand the registered passes.
    if let Some(pass) = RegisteredFunctionPass::from_name(name) {
        pass.push_with_output(pipeline, alias_output);
        return Ok(());
    }
    Err(IrError::UnknownPass {
        layer: PassLayer::PerFunction,
        name: name.to_owned(),
    })
}

/// `Name.take_until('<')`: the name before any `<…>` parameters.
fn name_without_parameters(name: &str) -> &str {
    name.split_once('<').map_or(name, |(head, _)| head)
}

/// Mirrors `isModulePassName` (`PassBuilder.cpp`): the pass-manager names a
/// module pipeline accepts, then the registered module passes.
fn is_module_pass_name(name: &str) -> bool {
    name == "module"
        || name_without_parameters(name) == "function"
        || is_manager_of(name, PassLayer::WholeModule)
        || RegisteredModulePass::from_name(name).is_some()
}

/// Whether `name` is an unmodeled pass manager a `layer` pipeline holds:
/// `cgscc` / `coro-cond` in a module pipeline, `loop` / `loop-mssa` /
/// `machine-function` in a function pipeline.
fn is_manager_of(name: &str, layer: PassLayer) -> bool {
    UnmodeledPassManager::from_name(name).is_some_and(|manager| manager.layer() == layer)
}

/// Mirrors `isFunctionPassName` (`PassBuilder.cpp`): the pass-manager names a
/// function pipeline accepts, then the registered function passes.
fn is_function_pass_name(name: &str) -> bool {
    name_without_parameters(name) == "function"
        || is_manager_of(name, PassLayer::PerFunction)
        || RegisteredFunctionPass::from_name(name).is_some()
}

/// The parameters of a `function<…>` module-to-function adaptor.
#[derive(Debug, Clone, Copy, Default)]
struct FunctionPipelineParameters {
    eager_invalidate: bool,
    no_rerun: bool,
}

/// Mirrors `parseFunctionPipelineName` (`PassBuilder.cpp`): `function`, or
/// `function<…>` with `;`-separated `eager-inv` / `no-rerun` parameters.
fn parse_function_pipeline_name(name: &str) -> Option<FunctionPipelineParameters> {
    let mut parameters = FunctionPipelineParameters::default();
    let rest = name.strip_prefix("function")?;
    if rest.is_empty() {
        return Some(parameters);
    }
    let mut rest = rest.strip_prefix('<')?.strip_suffix('>')?;
    while !rest.is_empty() {
        let (front, back) = rest.split_once(';').unwrap_or((rest, ""));
        rest = back;
        match front {
            "eager-inv" => parameters.eager_invalidate = true,
            "no-rerun" => parameters.no_rerun = true,
            _ => return None,
        }
    }
    Some(parameters)
}
