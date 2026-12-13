//! Typed handler adapters for the capability-graded pass runners.

use core::{any::type_name, marker::PhantomData};
use std::io::{self, Write};

use crate::analysis::alias_analysis::{AAManager, AAResults};
use crate::analysis::alias_analysis_evaluator::{evaluate_aliases, write_alias_queries};
use crate::analysis::iterated_dominance_frontier::ForwardIdfCalculator;
use crate::analysis::memory_ssa::{MemorySsaAnalysis, MemorySsaRead};
use crate::dominators::{DominatorTree, DominatorTreeAnalysis};
use crate::module::AnalysisRevision;
use crate::pass_access::{ModAccess, MutatingFn};
use crate::pass_context::{
    BasicBlockView, FnCx, FnPatch, FnReport, FnReshape, FunctionView, ModCx, ModReport,
    ModuleEditor,
};
use crate::pass_manager::analysis_manager::{
    FunctionAnalysisManager, ModuleAnalysis, ModuleAnalysisManager, PrefetchableAnalysis,
};
use crate::pass_manager::{FunctionPass, ManagedPassToken, ModulePass};
use crate::passes::pass_pipeline::{
    AA_EVAL, NO_OP_FUNCTION, NO_OP_MODULE, PRINT_MEMORYSSA, REQUIRE_DOMTREE, VERIFY_MEMORYSSA,
};
use crate::{
    CrateOnly, Dyn, FunctionId, Inspect, IrError, IrResult, LayoutToken, ModuleBrand, ModuleView,
    PatchBody, PreservedAnalyses, ReshapeCfg, RewriteModule, VerifiedRead,
};

type Invariant<'identity> = PhantomData<fn(&'identity ()) -> &'identity ()>;

/// Shared membership of function inputs extracted in one handler invocation.
#[derive(Clone, Copy)]
pub struct InFunction<'module, 'function>(Invariant<'module>, Invariant<'function>);

/// An analysis result lent to a read handler for one invocation.
pub struct FunctionAnalysisInput<'read, B: ModuleBrand, A, R, Scope = ()> {
    result: &'read R,
    marker: PhantomData<fn(B, A) -> B>,
    function: FunctionView<'read, B>,
    scope: Scope,
}

impl<B: ModuleBrand, A, R> FunctionAnalysisInput<'_, B, A, R> {
    /// Borrow the result during this read.
    pub fn result(&self) -> &R {
        self.result
    }
}

impl<'read, B: ModuleBrand, A, R, Scope> FunctionAnalysisInput<'read, B, A, R, Scope> {
    /// The function whose result was lent by the driver.
    pub fn function(&self) -> FunctionView<'read, B> {
        self.function
    }
}

/// The forward dominator tree of the current function.
pub type Dominators<'read, B, Scope = ()> =
    FunctionAnalysisInput<'read, B, DominatorTreeAnalysis, DominatorTree, Scope>;

impl<'read, 'module, 'function, B: ModuleBrand>
    Dominators<'read, B, InFunction<'module, 'function>>
{
    /// Walk reachable blocks with the membership shared by this invocation's inputs.
    pub fn reachable_blocks(
        &self,
    ) -> impl Iterator<Item = BasicBlockView<'read, B, InFunction<'module, 'function>>> + '_ {
        self.function
            .stored_basic_blocks()
            .filter(|&block| self.result.is_reachable_from_entry(block))
            .map(|block| block.with_function_scope(self.scope))
    }
}

/// Editor lent to the application half of a body patch.
pub type BodyEditor<'edit, B> = FnPatch<'edit, 'edit, 'edit, B, ()>;

/// Editor lent to a CFG editing phase.
pub type CfgEditor<'edit, B> = FnReshape<'edit, 'edit, 'edit, B, ()>;

/// A lending function editor at the selected mutation rung.
#[doc(hidden)]
pub type FunctionEditor<'edit, B, Access> =
    <Access as MutatingFn>::Mutator<'edit, 'edit, 'edit, B, ()>;

mod sealed {
    pub trait Input {}
}

/// Plumbing for argument inference. Only the driver can lend an input.
#[doc(hidden)]
pub trait FunctionInput<B: ModuleBrand>: sealed::Input {
    type Read<'read, 'module, 'function>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()>;

    fn extract<'read, 'ctx, 'module, 'function>(
        _: CrateOnly,
        fam: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        _: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read;
}

impl<B: ModuleBrand> sealed::Input for FunctionView<'static, B> {}

impl<B: ModuleBrand> FunctionInput<B> for FunctionView<'static, B> {
    type Read<'read, 'module, 'function> = FunctionView<'read, B>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        _: &mut FunctionAnalysisManager<'ctx, B>,
        _: FunctionView<'_, B>,
    ) -> IrResult<()> {
        Ok(())
    }

    fn extract<'read, 'ctx, 'module, 'function>(
        _: CrateOnly,
        _: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        _: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read,
    {
        Ok(function)
    }
}

impl<B: ModuleBrand> sealed::Input for VerifiedRead<'static, B> {}

impl<B: ModuleBrand> FunctionInput<B> for VerifiedRead<'static, B> {
    type Read<'read, 'module, 'function> = VerifiedRead<'read, B>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        _: &mut FunctionAnalysisManager<'ctx, B>,
        _: FunctionView<'_, B>,
    ) -> IrResult<()> {
        Ok(())
    }

    fn extract<'read, 'ctx, 'module, 'function>(
        _: CrateOnly,
        _: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        _: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read,
    {
        VerifiedRead::for_pass(function.module())
    }
}

impl<B: ModuleBrand> sealed::Input for AAResults<'static, B> {}

impl<B: ModuleBrand> FunctionInput<B> for AAResults<'static, B> {
    type Read<'read, 'module, 'function> = AAResults<'read, B>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()> {
        function.module().verify_for_pass()?;
        fam.prefetch_result::<AAManager>(function)
    }

    fn extract<'read, 'ctx, 'module, 'function>(
        _: CrateOnly,
        fam: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        _: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read,
    {
        let configuration =
            fam.cached_result_view::<AAManager>(function)
                .ok_or(IrError::AnalysisNotCached {
                    name: type_name::<AAManager>(),
                })?;
        let read = VerifiedRead::for_pass(function.module())?;
        configuration.for_read(&read, function.id())
    }
}

impl<B: ModuleBrand> sealed::Input for MemorySsaRead<'static, B> {}

impl<B: ModuleBrand> FunctionInput<B> for MemorySsaRead<'static, B> {
    type Read<'read, 'module, 'function> = MemorySsaRead<'read, B>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        manager: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()> {
        function.module().verify_for_pass()?;
        manager.prefetch_result::<MemorySsaAnalysis>(function)
    }

    fn extract<'read, 'ctx, 'module, 'function>(
        token: CrateOnly,
        manager: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        scope: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read,
    {
        let graph = manager
            .cached_result_view::<MemorySsaAnalysis>(function)
            .ok_or(IrError::AnalysisNotCached {
                name: type_name::<MemorySsaAnalysis>(),
            })?;
        let alias = AAResults::extract(token, manager, function, scope)?;
        let dominators = manager
            .cached_result_view::<DominatorTreeAnalysis>(function)
            .ok_or(IrError::AnalysisNotCached {
                name: type_name::<DominatorTreeAnalysis>(),
            })?;
        Ok(MemorySsaRead {
            graph,
            alias,
            dominators,
            scope: PhantomData,
        })
    }
}

impl<B: ModuleBrand> sealed::Input for ForwardIdfCalculator<'static, B> {}

impl<B: ModuleBrand> FunctionInput<B> for ForwardIdfCalculator<'static, B> {
    type Read<'read, 'module, 'function> = ForwardIdfCalculator<'read, B>;

    fn prefetch<'ctx>(
        token: CrateOnly,
        manager: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()> {
        function.module().verify_for_pass()?;
        Dominators::<B>::prefetch(token, manager, function)
    }

    fn extract<'read, 'ctx, 'module, 'function>(
        token: CrateOnly,
        manager: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        scope: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read,
    {
        let dominators = Dominators::<B>::extract(token, manager, function, scope)?;
        Ok(Self::Read::new(function, dominators.result()))
    }
}

impl<B: ModuleBrand, A, R: 'static> sealed::Input for FunctionAnalysisInput<'static, B, A, R> {}

impl<B: ModuleBrand, A, R: 'static> FunctionInput<B> for FunctionAnalysisInput<'static, B, A, R>
where
    A: for<'ctx> PrefetchableAnalysis<'ctx, B, Result = R>,
{
    type Read<'read, 'module, 'function> = FunctionAnalysisInput<'read, B, A, R>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()> {
        fam.prefetch_result::<A>(function)
    }

    fn extract<'read, 'ctx, 'module, 'function>(
        _: CrateOnly,
        fam: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        _: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read,
    {
        let result = fam
            .cached_result_view::<A>(function)
            .ok_or(IrError::AnalysisNotCached {
                name: type_name::<A>(),
            })?;
        Ok(FunctionAnalysisInput {
            result,
            marker: PhantomData,
            function,
            scope: (),
        })
    }
}

impl<B: ModuleBrand> sealed::Input for Dominators<'static, B, InFunction<'static, 'static>> {}
impl<B: ModuleBrand> FunctionInput<B> for Dominators<'static, B, InFunction<'static, 'static>> {
    type Read<'read, 'module, 'function> = Dominators<'read, B, InFunction<'module, 'function>>;

    fn prefetch<'ctx>(
        token: CrateOnly,
        manager: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()> {
        Dominators::<B>::prefetch(token, manager, function)
    }

    fn extract<'read, 'ctx, 'module, 'function>(
        token: CrateOnly,
        manager: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        scope: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read,
    {
        let input = Dominators::<B>::extract(token, manager, function, scope)?;
        Ok(FunctionAnalysisInput {
            result: input.result,
            marker: PhantomData,
            function,
            scope,
        })
    }
}

impl<B: ModuleBrand> sealed::Input for MemorySsaRead<'static, B, InFunction<'static, 'static>> {}
impl<B: ModuleBrand> FunctionInput<B> for MemorySsaRead<'static, B, InFunction<'static, 'static>> {
    type Read<'read, 'module, 'function> = MemorySsaRead<'read, B, InFunction<'module, 'function>>;

    fn prefetch<'ctx>(
        token: CrateOnly,
        manager: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()> {
        MemorySsaRead::<B>::prefetch(token, manager, function)
    }

    fn extract<'read, 'ctx, 'module, 'function>(
        token: CrateOnly,
        manager: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
        scope: InFunction<'module, 'function>,
    ) -> IrResult<Self::Read<'read, 'module, 'function>>
    where
        'ctx: 'read,
    {
        let input = MemorySsaRead::<B>::extract(token, manager, function, scope)?;
        Ok(MemorySsaRead {
            graph: input.graph,
            alias: input.alias,
            dominators: input.dominators,
            scope: PhantomData,
        })
    }
}

/// Implemented for ordinary functions and closures whose inputs can be lent by
/// the function runner. `Args` is inferred from the function's parameters.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "this handler cannot run in a function read phase",
    note = "use read-only function inputs and return owned data or branded IDs"
)]
pub trait FunctionHandler<B: ModuleBrand, Args, Output> {
    fn invoke<'read, 'ctx>(
        &mut self,
        _: CrateOnly,
        function: FunctionView<'read, B>,
        fam: &'read mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<Output>
    where
        'ctx: 'read;
}

// Both scopes infer the argument tuple from the plain FnMut bound and lend
// fresh inputs through the higher-ranked bound.
macro_rules! handler_tuple {
    ($handler:ident, $input:ident, $view:ident, $manager:ident; $($arg:ident),*) => {
        impl<B, H, O, $($arg,)*> $handler<B, ($($arg,)*), O> for H
        where
            B: ModuleBrand,
            $($arg: $input<B>,)*
            H: FnMut($($arg),*) -> O
                + for<'read> FnMut($($arg::Read<'read>),*) -> O,
        {
            fn invoke<'read, 'ctx>(
                &mut self,
                _: CrateOnly,
                _view: $view<'read, B>,
                _manager: &'read mut $manager<'ctx, B>,
            ) -> IrResult<O>
            where 'ctx: 'read
            {
                $($arg::prefetch(CrateOnly(()), _manager, _view)?;)*
                Ok((self)($($arg::extract(CrateOnly(()), _manager, _view)?),*))
            }
        }
    };
}

macro_rules! handler_arities {
    ($handler:ident, $input:ident, $view:ident, $manager:ident) => {
        handler_tuple!($handler, $input, $view, $manager;);
        handler_tuple!($handler, $input, $view, $manager; P1);
        handler_tuple!($handler, $input, $view, $manager; P1, P2);
        handler_tuple!($handler, $input, $view, $manager; P1, P2, P3);
        handler_tuple!($handler, $input, $view, $manager; P1, P2, P3, P4);
    };
}

fn in_function<T, Handler>(handler: Handler) -> IrResult<T>
where
    Handler: for<'module, 'function> FnOnce(InFunction<'module, 'function>) -> IrResult<T>,
{
    handler(InFunction(PhantomData, PhantomData))
}

macro_rules! function_handler_tuple {
    ($($arg:ident),*) => {
        impl<B, H, O, $($arg,)*> FunctionHandler<B, ($($arg,)*), O> for H
        where
            B: ModuleBrand,
            $($arg: FunctionInput<B>,)*
            H: FnMut($($arg),*) -> O
                + for<'read, 'module, 'function> FnMut($($arg::Read<'read, 'module, 'function>),*) -> O,
        {
            fn invoke<'read, 'ctx>(
                &mut self,
                _: CrateOnly,
                _function: FunctionView<'read, B>,
                _manager: &'read mut FunctionAnalysisManager<'ctx, B>,
            ) -> IrResult<O>
            where 'ctx: 'read
            {
                $($arg::prefetch(CrateOnly(()), _manager, _function)?;)*
                in_function(|_scope| {
                    Ok((self)($($arg::extract(CrateOnly(()), _manager, _function, _scope)?),*))
                })
            }
        }
    };
}

function_handler_tuple!();
function_handler_tuple!(P1);
function_handler_tuple!(P1, P2);
function_handler_tuple!(P1, P2, P3);
function_handler_tuple!(P1, P2, P3, P4);
handler_arities!(
    ModuleHandler,
    ModuleInput,
    ModuleView,
    ModuleAnalysisManager
);

/// Read-only function pass created by [`inspect_function`].
pub struct InspectFunction<H, Args, Output, Name = InspectName> {
    handler: H,
    args: PhantomData<fn(Args, Output, Name)>,
}

/// A handler can produce a value directly or report an IR error.
#[doc(hidden)]
pub trait HandlerOutput<T> {
    fn into_result(self, _: CrateOnly) -> IrResult<T>;
}

impl<T> HandlerOutput<T> for T {
    fn into_result(self, _: CrateOnly) -> IrResult<T> {
        Ok(self)
    }
}

impl<T> HandlerOutput<T> for IrResult<T> {
    fn into_result(self, _: CrateOnly) -> IrResult<T> {
        self
    }
}

/// Default instrumentation name for an inspect adapter.
#[doc(hidden)]
pub struct InspectName;

#[doc(hidden)]
pub trait HandlerName {
    const NAME: &'static str;
    const REQUIRED: bool = false;
}

impl HandlerName for InspectName {
    const NAME: &'static str = "inspect-function";
}

struct AliasEvaluatorName;

impl HandlerName for AliasEvaluatorName {
    const NAME: &'static str = AA_EVAL.as_str();
}

/// Evaluate alias analysis and write the summary of each function to stderr.
///
/// For an owned report that can be used without output, see
/// [`evaluate_aliases`].
pub fn alias_evaluator<B: ModuleBrand>() -> impl FunctionPass<B, Access = Inspect, Requires = ()> {
    InspectFunction::<_, (AAResults<'static, B>,), _, AliasEvaluatorName> {
        handler: write_alias_evaluation::<B>,
        args: PhantomData,
    }
}

/// Evaluate alias analysis and write each query and its result to stderr,
/// as requested by LLVM's `-print-all-alias-modref-info`.
pub fn alias_evaluator_with_queries<B: ModuleBrand>()
-> impl FunctionPass<B, Access = Inspect, Requires = ()> {
    InspectFunction::<_, (AAResults<'static, B>,), _, AliasEvaluatorName> {
        handler: write_detailed_alias_evaluation::<B>,
        args: PhantomData,
    }
}

fn write_detailed_alias_evaluation<B: ModuleBrand>(alias: AAResults<'_, B>) -> IrResult<()> {
    let mut output = io::stderr().lock();
    let report = write_alias_queries(alias, &mut output)?;
    write!(output, "{report}")
        .map_err(|error| IrError::AliasEvaluationOutput { kind: error.kind() })
}

fn write_alias_evaluation<B: ModuleBrand>(alias: AAResults<'_, B>) -> IrResult<()> {
    let report = evaluate_aliases(alias)?;
    write!(io::stderr().lock(), "{report}")
        .map_err(|error| IrError::AliasEvaluationOutput { kind: error.kind() })
}

struct NoOpFunctionName;

impl HandlerName for NoOpFunctionName {
    const NAME: &'static str = NO_OP_FUNCTION.as_str();
}

/// LLVM's `no-op-function` pass.
pub fn no_op_function<B: ModuleBrand>() -> impl FunctionPass<B, Access = Inspect, Requires = ()> {
    InspectFunction::<_, (), (), NoOpFunctionName> {
        handler: || (),
        args: PhantomData,
    }
}

struct RequireDomtreeName;

impl HandlerName for RequireDomtreeName {
    const NAME: &'static str = REQUIRE_DOMTREE.as_str();
    const REQUIRED: bool = true;
}

struct VerifyMemorySsaName;

impl HandlerName for VerifyMemorySsaName {
    const NAME: &'static str = VERIFY_MEMORYSSA.as_str();
    const REQUIRED: bool = true;
}

/// LLVM's `verify<memoryssa>` read-only function pass.
pub fn verify_memory_ssa<B: ModuleBrand>() -> impl FunctionPass<B, Access = Inspect, Requires = ()>
{
    InspectFunction::<_, (MemorySsaRead<'static, B>,), _, VerifyMemorySsaName> {
        handler: verify_graph::<B>,
        args: PhantomData,
    }
}

fn verify_graph<B: ModuleBrand>(graph: MemorySsaRead<'_, B>) -> IrResult<()> {
    graph.verify()
}

struct PrintMemorySsaName;

impl HandlerName for PrintMemorySsaName {
    const NAME: &'static str = PRINT_MEMORYSSA.as_str();
}

/// Print the current function and its MemorySSA access annotations.
pub fn print_memory_ssa<B: ModuleBrand>() -> impl FunctionPass<B, Access = Inspect, Requires = ()> {
    InspectFunction::<_, (MemorySsaRead<'static, B>,), _, PrintMemorySsaName> {
        handler: print_graph::<B>,
        args: PhantomData,
    }
}

fn print_graph<B: ModuleBrand>(graph: MemorySsaRead<'_, B>) -> IrResult<()> {
    let assembly = graph.assembly()?;
    write!(io::stderr().lock(), "{assembly}")
        .map_err(|error| IrError::MemorySsaOutput { kind: error.kind() })
}

/// The `require<domtree>` pass used by the typed and textual pipelines.
pub fn require_dominator_tree<B: ModuleBrand>()
-> impl FunctionPass<B, Access = Inspect, Requires = ()> {
    // Successful extraction fulfills the pass's only requirement.
    InspectFunction::<_, (Dominators<'static, B>,), (), RequireDomtreeName> {
        handler: |_: Dominators<'_, B>| (),
        args: PhantomData,
    }
}

/// Adapt a read-only function whose parameters declare its analysis inputs.
pub fn inspect_function<B, H, Args, Output>(handler: H) -> InspectFunction<H, Args, Output>
where
    B: ModuleBrand,
    H: FunctionHandler<B, Args, Output>,
    Output: HandlerOutput<()>,
{
    InspectFunction {
        handler,
        args: PhantomData,
    }
}

/// Function pass that reads an owned edit plan before opening an editor.
pub struct InspectThenEdit<H, E, Args, Plan, Output, Access> {
    inspect: H,
    apply: E,
    args: PhantomData<fn(Args, Plan, Output) -> Access>,
}

/// Read a function, produce an owned edit plan, then lend a body editor to apply it.
pub fn inspect_then_patch<B, H, E, Args, Plan, Output>(
    inspect: H,
    apply: E,
) -> InspectThenEdit<H, E, Args, Plan, Output, PatchBody>
where
    B: ModuleBrand,
    H: FunctionHandler<B, Args, Output>,
    Output: HandlerOutput<Option<Plan>>,
    E: for<'edit> FnMut(&mut BodyEditor<'edit, B>, Plan) -> IrResult<()>,
{
    InspectThenEdit {
        inspect,
        apply,
        args: PhantomData,
    }
}

/// Read a function, produce an owned edit plan, then lend a CFG editor to apply it.
pub fn inspect_then_reshape<B, H, E, Args, Plan, Output>(
    inspect: H,
    apply: E,
) -> InspectThenEdit<H, E, Args, Plan, Output, ReshapeCfg>
where
    B: ModuleBrand,
    H: FunctionHandler<B, Args, Output>,
    Output: HandlerOutput<Option<Plan>>,
    E: for<'edit> FnMut(&mut CfgEditor<'edit, B>, Plan) -> IrResult<()>,
{
    InspectThenEdit {
        inspect,
        apply,
        args: PhantomData,
    }
}

/// Default instrumentation name for an iterative function handler.
#[doc(hidden)]
pub struct IterativeFunctionName;

impl HandlerName for IterativeFunctionName {
    const NAME: &'static str = "iterative-function";
}

/// A function pass whose handler alternates reads and capability-limited edits.
pub struct IterativeFunction<H, Access = ReshapeCfg, Name = IterativeFunctionName> {
    handler: H,
    marker: PhantomData<fn(Access, Name)>,
}

/// Adapt a function that drives its own sequence of read and edit phases.
pub fn iterative_function<B, H>(handler: H) -> IterativeFunction<H>
where
    B: ModuleBrand,
    H: for<'m, 'a, 'ctx> FnMut(&mut FunctionPhases<'m, 'a, 'ctx, B>) -> IrResult<()>,
{
    IterativeFunction {
        handler,
        marker: PhantomData,
    }
}

/// Adapt a function that alternates reads and edits that leave the CFG unchanged.
pub fn iterative_patch<B, H>(handler: H) -> IterativeFunction<H, PatchBody>
where
    B: ModuleBrand,
    H: for<'m, 'a, 'ctx> FnMut(&mut FunctionPhases<'m, 'a, 'ctx, B, PatchBody>) -> IrResult<()>,
{
    named_iterative_patch(handler)
}

/// Adapt a body-editing handler with a static instrumentation name.
pub fn named_iterative_patch<B, H, Name>(handler: H) -> IterativeFunction<H, PatchBody, Name>
where
    B: ModuleBrand,
    H: for<'m, 'a, 'ctx> FnMut(&mut FunctionPhases<'m, 'a, 'ctx, B, PatchBody>) -> IrResult<()>,
    Name: HandlerName,
{
    IterativeFunction {
        handler,
        marker: PhantomData,
    }
}

/// Exclusive access to the read and edit phases of one function pass.
pub struct FunctionPhases<'m, 'a, 'ctx, B: ModuleBrand, Access: MutatingFn = ReshapeCfg> {
    token: Access::Token<'m, B>,
    function: FunctionView<'m, B>,
    fam: &'a mut FunctionAnalysisManager<'ctx, B>,
    preserved: PreservedAnalyses,
    pending: Option<AnalysisRevision>,
}

impl<'ctx, B: ModuleBrand, Access: MutatingFn> FunctionPhases<'_, '_, 'ctx, B, Access> {
    /// Verify the current IR and lend the analyses declared by the handler.
    ///
    /// The output must be independent of the read lifetime. Use IDs in an edit plan.
    /// Errors propagate from verification, analysis preparation, or the handler.
    pub fn read<H, Args, Output>(&mut self, mut handler: H) -> IrResult<Output>
    where
        H: FunctionHandler<B, Args, Output>,
    {
        self.recover_interrupted_edit();
        self.function.module().verify_for_pass()?;
        handler.invoke(CrateOnly(()), self.function, self.fam)
    }

    /// Lend this pass's editor and invalidate or repair the cached analyses.
    ///
    /// A nonempty CFG update log requires verification before this phase
    /// succeeds, even when no analysis is cached. A coherent edit that
    /// fails verification may be corrected in a later edit phase.
    ///
    /// A failed edit can leave changes in the IR. Changed inputs lose cached results before
    /// returning the error, and a subsequent read must pass verification again.
    /// An interrupted publication prevents further editor loans.
    pub fn edit<Output>(
        &mut self,
        apply: impl for<'edit> FnOnce(&mut FunctionEditor<'edit, B, Access>) -> IrResult<Output>,
    ) -> IrResult<Output> {
        self.recover_interrupted_edit();
        let module = self.function.module();
        module.core_ref().require_coherent()?;

        let before = module.analysis_revision();
        self.pending = Some(before);
        let (output, report) = match self.apply_edit(apply) {
            Ok(result) => result,
            Err(error) => {
                self.recover_interrupted_edit();
                return Err(error);
            }
        };
        let (mut preservation, changes) = report.for_run(self.function, before);
        self.preserved.intersect(preservation.clone());
        if let Err(error) =
            self.fam
                .flush_cfg_updates(self.function, before, &changes, &mut preservation)
        {
            self.recover_interrupted_edit();
            return Err(error);
        }
        if let Err(error) = self
            .fam
            .invalidate_after_edit(self.function, before, &preservation)
        {
            self.recover_interrupted_edit();
            return Err(error);
        }
        self.pending = None;
        Ok(output)
    }

    // End the loan before either repair or recovery needs the phase controller.
    fn apply_edit<Output>(
        &mut self,
        apply: impl for<'edit> FnOnce(&mut FunctionEditor<'edit, B, Access>) -> IrResult<Output>,
    ) -> IrResult<(Output, FnReport<B>)> {
        let token = Access::borrow_token::<B>(CrateOnly(()), &mut self.token);
        let mut editor = Access::into_mutator::<B, ()>(CrateOnly(()), token, self.function, ());
        let output = apply(&mut editor)?;
        self.function.module().core_ref().require_coherent()?;
        Ok((output, Access::finish_editor::<B>(CrateOnly(()), editor)))
    }

    fn recover_interrupted_edit(&mut self) {
        // A handler may catch an unwind after a publication but before
        // returning its report. Only a changed or incoherent owner loses
        // its analysis entries. A refused attempt can use the same proof.
        if let Some(before) = self.pending.take() {
            let module = self.function.module();
            if !module.matches_analysis_revision(before)
                || module.core_ref().require_coherent().is_err()
            {
                self.preserved = PreservedAnalyses::none();
                self.fam.clear_function(self.function);
            }
        }
    }
}

// These adapters can only be executed by the driver because their read phases
// need the manager after the previous phase has released its borrow.
macro_rules! driver_only {
    ($access:ty, $name:expr) => {
        type Access = $access;
        type Requires = ();
        const NAME: &'static str = $name;

        fn run<'m, 'ctx>(
            &mut self,
            _: FnCx<'m, '_, 'ctx, B, Self::Access, ()>,
        ) -> IrResult<FnReport<B>>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            Err(IrError::PassRequiresManagedExecution)
        }
    };
}

impl<B, H, Args, Output, Name> FunctionPass<B> for InspectFunction<H, Args, Output, Name>
where
    B: ModuleBrand,
    H: FunctionHandler<B, Args, Output>,
    Output: HandlerOutput<()>,
    Name: HandlerName,
{
    driver_only!(Inspect, Name::NAME);
    const REQUIRED: bool = Name::REQUIRED;

    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        _: ManagedPassToken<()>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        function.module().verify_for_pass()?;
        self.handler
            .invoke(CrateOnly(()), function, fam)?
            .into_result(CrateOnly(()))?;
        Ok(FnReport::from_pa(function, PreservedAnalyses::all()))
    }
}

impl<B, H, E, Args, Plan, Output, Access> FunctionPass<B>
    for InspectThenEdit<H, E, Args, Plan, Output, Access>
where
    B: ModuleBrand,
    H: FunctionHandler<B, Args, Output>,
    Output: HandlerOutput<Option<Plan>>,
    Access: MutatingFn,
    E: for<'edit> FnMut(&mut FunctionEditor<'edit, B, Access>, Plan) -> IrResult<()>,
{
    driver_only!(Access, "inspect-then-edit");

    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        token: ManagedPassToken<Access::Token<'m, B>>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        function.module().verify_for_pass()?;
        let Some(plan) = self
            .inspect
            .invoke(CrateOnly(()), function, fam)?
            .into_result(CrateOnly(()))?
        else {
            return Ok(FnReport::from_pa(function, PreservedAnalyses::all()));
        };
        let mut editor = Access::into_mutator::<B, ()>(CrateOnly(()), token.0, function, ());
        (self.apply)(&mut editor, plan)?;
        Ok(Access::finish_editor::<B>(CrateOnly(()), editor))
    }
}

impl<B, H, Access, Name> FunctionPass<B> for IterativeFunction<H, Access, Name>
where
    B: ModuleBrand,
    Access: MutatingFn,
    H: for<'m, 'a, 'ctx> FnMut(&mut FunctionPhases<'m, 'a, 'ctx, B, Access>) -> IrResult<()>,
    Name: HandlerName,
{
    driver_only!(Access, Name::NAME);
    const REQUIRED: bool = Name::REQUIRED;

    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        token: ManagedPassToken<Access::Token<'m, B>>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut phases = FunctionPhases {
            token: token.0,
            function,
            fam,
            preserved: PreservedAnalyses::all(),
            pending: None,
        };
        (self.handler)(&mut phases)?;
        phases.recover_interrupted_edit();
        Ok(FnReport::from_pa(function, phases.preserved))
    }
}

/// A module analysis result lent to a module read handler.
pub struct ModuleAnalysisInput<'read, B: ModuleBrand, A, R> {
    result: &'read R,
    marker: PhantomData<fn(B, A) -> B>,
}

impl<B: ModuleBrand, A, R> ModuleAnalysisInput<'_, B, A, R> {
    /// Borrow the result during this read.
    pub fn result(&self) -> &R {
        self.result
    }
}

/// Argument extraction for module handlers.
#[doc(hidden)]
pub trait ModuleInput<B: ModuleBrand>: sealed::Input {
    type Read<'read>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        module: ModuleView<'_, B>,
    ) -> IrResult<()>;

    fn extract<'read, 'ctx>(
        _: CrateOnly,
        mam: &'read ModuleAnalysisManager<'ctx, B>,
        module: ModuleView<'read, B>,
    ) -> IrResult<Self::Read<'read>>
    where
        'ctx: 'read;
}

impl<B: ModuleBrand> sealed::Input for ModuleView<'static, B> {}

impl<B: ModuleBrand> ModuleInput<B> for ModuleView<'static, B> {
    type Read<'read> = ModuleView<'read, B>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        _: &mut ModuleAnalysisManager<'ctx, B>,
        _: ModuleView<'_, B>,
    ) -> IrResult<()> {
        Ok(())
    }

    fn extract<'read, 'ctx>(
        _: CrateOnly,
        _: &'read ModuleAnalysisManager<'ctx, B>,
        module: ModuleView<'read, B>,
    ) -> IrResult<Self::Read<'read>>
    where
        'ctx: 'read,
    {
        Ok(module)
    }
}

impl<B: ModuleBrand> ModuleInput<B> for VerifiedRead<'static, B> {
    type Read<'read> = VerifiedRead<'read, B>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        _: &mut ModuleAnalysisManager<'ctx, B>,
        _: ModuleView<'_, B>,
    ) -> IrResult<()> {
        Ok(())
    }

    fn extract<'read, 'ctx>(
        _: CrateOnly,
        _: &'read ModuleAnalysisManager<'ctx, B>,
        module: ModuleView<'read, B>,
    ) -> IrResult<Self::Read<'read>>
    where
        'ctx: 'read,
    {
        VerifiedRead::for_pass(module)
    }
}

impl<B: ModuleBrand, A, R: 'static> sealed::Input for ModuleAnalysisInput<'static, B, A, R> {}

impl<B: ModuleBrand, A, R: 'static> ModuleInput<B> for ModuleAnalysisInput<'static, B, A, R>
where
    A: for<'ctx> ModuleAnalysis<'ctx, B, Result = R>,
{
    type Read<'read> = ModuleAnalysisInput<'read, B, A, R>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        module: ModuleView<'_, B>,
    ) -> IrResult<()> {
        if mam.cached_result_view::<A, _>(module).is_none() {
            mam.result_view::<A>(module)?;
        }
        Ok(())
    }

    fn extract<'read, 'ctx>(
        _: CrateOnly,
        mam: &'read ModuleAnalysisManager<'ctx, B>,
        module: ModuleView<'read, B>,
    ) -> IrResult<Self::Read<'read>>
    where
        'ctx: 'read,
    {
        let result = mam
            .cached_result_view::<A, _>(module)
            .ok_or(IrError::AnalysisNotCached {
                name: type_name::<A>(),
            })?;
        Ok(ModuleAnalysisInput {
            result,
            marker: PhantomData,
        })
    }
}

/// Ordinary functions and closures with module-scoped read inputs.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "this handler cannot run in a module read phase",
    note = "use read-only module inputs and return owned data or branded IDs"
)]
pub trait ModuleHandler<B: ModuleBrand, Args, Output> {
    fn invoke<'read, 'ctx>(
        &mut self,
        _: CrateOnly,
        module: ModuleView<'read, B>,
        mam: &'read mut ModuleAnalysisManager<'ctx, B>,
    ) -> IrResult<Output>
    where
        'ctx: 'read;
}

/// A read-only module pass built by [`inspect_module`].
pub struct InspectModule<H, Args, Output, Name = ModuleInspectName> {
    handler: H,
    args: PhantomData<fn(Args, Output, Name)>,
}

/// Default instrumentation name for an inspect adapter at module scope.
#[doc(hidden)]
pub struct ModuleInspectName;

impl HandlerName for ModuleInspectName {
    const NAME: &'static str = "inspect-module";
}

struct NoOpModuleName;

impl HandlerName for NoOpModuleName {
    const NAME: &'static str = NO_OP_MODULE.as_str();
}

/// LLVM's `no-op-module` pass.
pub fn no_op_module<B: ModuleBrand>() -> impl ModulePass<B, Access = Inspect, Requires = ()> {
    InspectModule::<_, (), (), NoOpModuleName> {
        handler: || (),
        args: PhantomData,
    }
}

/// Adapt a read-only module handler. Register its module analyses in
/// [`crate::Analyses`] before executing the pass.
pub fn inspect_module<B, H, Args, Output>(handler: H) -> InspectModule<H, Args, Output>
where
    B: ModuleBrand,
    H: ModuleHandler<B, Args, Output>,
    Output: HandlerOutput<()>,
{
    InspectModule {
        handler,
        args: PhantomData,
    }
}

/// A split-phase module pass built by [`inspect_then_rewrite`].
pub struct InspectThenRewrite<H, E, Args, Plan, Output> {
    inspect: H,
    apply: E,
    args: PhantomData<fn(Args, Plan, Output)>,
}

/// Inspect a module and apply an optional owned plan through a module editor.
pub fn inspect_then_rewrite<B, H, E, Args, Plan, Output>(
    inspect: H,
    apply: E,
) -> InspectThenRewrite<H, E, Args, Plan, Output>
where
    B: ModuleBrand,
    H: ModuleHandler<B, Args, Output>,
    Output: HandlerOutput<Option<Plan>>,
    E: for<'edit> FnMut(&mut ModuleEditor<'edit, B>, Plan) -> IrResult<()>,
{
    InspectThenRewrite {
        inspect,
        apply,
        args: PhantomData,
    }
}

/// Default instrumentation name for an iterative module handler.
#[doc(hidden)]
pub struct IterativeModuleName;

impl HandlerName for IterativeModuleName {
    const NAME: &'static str = "iterative-module";
}

/// Instrumentation name for a module handler with scoped function reads.
#[doc(hidden)]
pub struct ScopedModuleReadName;

impl HandlerName for ScopedModuleReadName {
    const NAME: &'static str = "inspect-module-with-functions";
}

/// A module pass that controls the sequence of its scoped operations.
pub struct ScopedModule<H, Access = RewriteModule, Name = IterativeModuleName> {
    handler: H,
    marker: PhantomData<fn(Access, Name)>,
}

/// Inspect module and function analyses for functions selected at runtime.
pub fn inspect_module_with_functions<B, H>(
    handler: H,
) -> ScopedModule<H, Inspect, ScopedModuleReadName>
where
    B: ModuleBrand,
    H: for<'m, 'a, 'ctx> FnMut(&mut ModulePhases<'m, 'a, 'ctx, B, Inspect>) -> IrResult<()>,
{
    ScopedModule {
        handler,
        marker: PhantomData,
    }
}

/// Adapt a module pass that controls its own read and rewrite phases.
pub fn iterative_module<B, H>(handler: H) -> ScopedModule<H>
where
    B: ModuleBrand,
    H: for<'m, 'a, 'ctx> FnMut(&mut ModulePhases<'m, 'a, 'ctx, B>) -> IrResult<()>,
{
    named_iterative_module(handler)
}

/// Adapt a module rewrite handler with a stable pass instrumentation name.
pub fn named_iterative_module<B, H, Name>(handler: H) -> ScopedModule<H, RewriteModule, Name>
where
    B: ModuleBrand,
    H: for<'m, 'a, 'ctx> FnMut(&mut ModulePhases<'m, 'a, 'ctx, B>) -> IrResult<()>,
    Name: HandlerName,
{
    ScopedModule {
        handler,
        marker: PhantomData,
    }
}

/// The exclusive phase controller for module and selected-function reads.
/// A module pass with [`RewriteModule`] can also open an edit phase.
pub struct ModulePhases<'m, 'a, 'ctx, B: ModuleBrand, Access: ModAccess = RewriteModule> {
    token: Access::Token<'m, B>,
    module: ModuleView<'m, B>,
    mam: &'a mut ModuleAnalysisManager<'ctx, B>,
    fam: &'a mut FunctionAnalysisManager<'ctx, B>,
    preserved: PreservedAnalyses,
    pending: Option<AnalysisRevision>,
}

impl<'ctx, B: ModuleBrand, Access: ModAccess> ModulePhases<'_, '_, 'ctx, B, Access> {
    /// A callback may unwind and be caught before a normal phase exit.
    /// Always reconcile any such publication before the next loan.
    fn finish_edit(&mut self) {
        if let Some(before) = self.pending.take()
            && (!self.module.matches_analysis_revision(before)
                || self.module.core_ref().require_coherent().is_err())
        {
            self.preserved = PreservedAnalyses::none();
            self.mam.clear_module(self.module.id());
            self.fam.clear_module(self.module.id());
        }
    }

    /// Verify if needed and lend the module inputs requested by the handler.
    ///
    /// Errors propagate from verification or analysis preparation.
    pub fn read<H, Args, Output>(&mut self, mut handler: H) -> IrResult<Output>
    where
        H: ModuleHandler<B, Args, Output>,
    {
        self.finish_edit();
        self.module.verify_for_pass()?;
        handler.invoke(CrateOnly(()), self.module, self.mam)
    }

    /// Lend typed function inputs for a selected function in this module.
    ///
    /// Errors propagate from admission, verification, or analysis preparation.
    pub fn read_function<H, Args, Output>(
        &mut self,
        function: FunctionId<Dyn, B>,
        mut handler: H,
    ) -> IrResult<Output>
    where
        H: FunctionHandler<B, Args, Output>,
    {
        self.finish_edit();
        let function = self.module.resolve(function)?;
        let function = FunctionView::from(function);
        function.module().verify_for_pass()?;
        handler.invoke(CrateOnly(()), function, self.fam)
    }
}

impl<B: ModuleBrand> ModulePhases<'_, '_, '_, B, RewriteModule> {
    /// Lend a module editor for one rewrite. Both manager caches for this
    /// module expire on publication. An interrupted publication
    /// prevents this phase from succeeding or lending another editor.
    pub fn edit<Output>(
        &mut self,
        edit: impl for<'edit> FnOnce(&mut ModuleEditor<'edit, B>) -> IrResult<Output>,
    ) -> IrResult<Output> {
        self.finish_edit();
        self.module.core_ref().require_coherent()?;
        let mut editor = ModuleEditor::new(self.token.reborrow());
        self.pending = Some(editor.start_revision());
        let output = edit(&mut editor);
        self.finish_edit();
        self.module.core_ref().require_coherent()?;
        output
    }
}

macro_rules! managed_module {
    ($access:ty, $name:expr) => {
        type Access = $access;
        type Requires = ();
        const NAME: &'static str = $name;

        fn run<'m, 'ctx>(
            &mut self,
            _: ModCx<'m, '_, '_, 'ctx, B, Self::Access, ()>,
        ) -> IrResult<ModReport>
        where
            'ctx: 'm,
            Self: 'ctx,
        {
            Err(IrError::PassRequiresManagedExecution)
        }
    };
}

impl<B, H, Args, Output, Name> ModulePass<B> for InspectModule<H, Args, Output, Name>
where
    B: ModuleBrand,
    H: ModuleHandler<B, Args, Output>,
    Output: HandlerOutput<()>,
    Name: HandlerName,
{
    managed_module!(Inspect, Name::NAME);
    const REQUIRED: bool = Name::REQUIRED;

    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        _: ManagedPassToken<()>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        _: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<ModReport>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        module.verify_for_pass()?;
        self.handler
            .invoke(CrateOnly(()), module, mam)?
            .into_result(CrateOnly(()))?;
        Ok(ModReport::from_pa(module, PreservedAnalyses::all()))
    }
}

impl<B, H, E, Args, Plan, Output> ModulePass<B> for InspectThenRewrite<H, E, Args, Plan, Output>
where
    B: ModuleBrand,
    H: ModuleHandler<B, Args, Output>,
    Output: HandlerOutput<Option<Plan>>,
    E: for<'edit> FnMut(&mut ModuleEditor<'edit, B>, Plan) -> IrResult<()>,
{
    managed_module!(RewriteModule, "inspect-then-rewrite");

    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        token: ManagedPassToken<LayoutToken<'m, B>>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        _: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<ModReport>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        module.verify_for_pass()?;
        let Some(plan) = self
            .inspect
            .invoke(CrateOnly(()), module, mam)?
            .into_result(CrateOnly(()))?
        else {
            return Ok(ModReport::from_pa(module, PreservedAnalyses::all()));
        };
        let mut editor = ModuleEditor::new(token.0);
        (self.apply)(&mut editor, plan)?;
        Ok(editor.done())
    }
}

impl<B, H, Access, Name> ModulePass<B> for ScopedModule<H, Access, Name>
where
    B: ModuleBrand,
    Access: ModAccess,
    H: for<'m, 'a, 'ctx> FnMut(&mut ModulePhases<'m, 'a, 'ctx, B, Access>) -> IrResult<()>,
    Name: HandlerName,
{
    managed_module!(Access, Name::NAME);
    const REQUIRED: bool = Name::REQUIRED;

    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        token: ManagedPassToken<Access::Token<'m, B>>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<ModReport>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut phases = ModulePhases {
            token: token.0,
            module,
            mam,
            fam,
            preserved: PreservedAnalyses::all(),
            pending: None,
        };
        (self.handler)(&mut phases)?;
        phases.finish_edit();
        Ok(ModReport::from_pa(module, phases.preserved))
    }
}
