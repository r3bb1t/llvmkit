//! Typed handler adapters for the capability-graded function pass runner.

use core::marker::PhantomData;

use crate::analysis::{FunctionAnalysisManager, PrefetchableAnalysis};
use crate::dominator_tree::{DominatorTree, DominatorTreeAnalysis};
use crate::pass_context::{FnCx, FnPatch, FnReport, FnReshape, FunctionView};
use crate::pass_manager::FunctionPass;
use crate::verifier::Verifier;
use crate::{
    CrateOnly, Inspect, IrError, IrResult, Module, ModuleBrand, PatchBody, PreservedAnalyses,
    ReshapeCfg, Unverified,
};

/// An analysis result lent to a read handler for one invocation.
pub struct FunctionAnalysisInput<'read, B: ModuleBrand, A, R> {
    result: &'read R,
    marker: PhantomData<fn(B, A) -> B>,
}

impl<B: ModuleBrand, A, R> FunctionAnalysisInput<'_, B, A, R> {
    /// Borrow the result during this read.
    pub fn result(&self) -> &R {
        self.result
    }
}

/// The forward dominator tree of the current function.
pub type Dominators<'read, B> =
    FunctionAnalysisInput<'read, B, DominatorTreeAnalysis, DominatorTree>;

/// Editor lent to the application half of a body patch.
pub type BodyEditor<'edit, B> = FnPatch<'edit, 'edit, 'edit, B, ()>;

/// Editor lent to a CFG editing phase.
pub type CfgEditor<'edit, B> = FnReshape<'edit, 'edit, 'edit, B, ()>;

mod sealed {
    pub trait Input {}
    pub trait Handler<Args> {}
}

/// Plumbing for argument inference. Only the driver can lend an input.
#[doc(hidden)]
pub trait FunctionInput<B: ModuleBrand>: sealed::Input {
    type Read<'read>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()>;

    fn extract<'read, 'ctx>(
        _: CrateOnly,
        fam: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
    ) -> IrResult<Self::Read<'read>>
    where
        'ctx: 'read;
}

impl<B: ModuleBrand> sealed::Input for FunctionView<'static, B> {}

impl<B: ModuleBrand> FunctionInput<B> for FunctionView<'static, B> {
    type Read<'read> = FunctionView<'read, B>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        _: &mut FunctionAnalysisManager<'ctx, B>,
        _: FunctionView<'_, B>,
    ) -> IrResult<()> {
        Ok(())
    }

    fn extract<'read, 'ctx>(
        _: CrateOnly,
        _: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
    ) -> IrResult<Self::Read<'read>>
    where
        'ctx: 'read,
    {
        Ok(function)
    }
}

impl<B: ModuleBrand, A, R: 'static> sealed::Input for FunctionAnalysisInput<'static, B, A, R> {}

impl<B: ModuleBrand, A, R: 'static> FunctionInput<B> for FunctionAnalysisInput<'static, B, A, R>
where
    A: for<'ctx> PrefetchableAnalysis<'ctx, B, Result = R>,
{
    type Read<'read> = FunctionAnalysisInput<'read, B, A, R>;

    fn prefetch<'ctx>(
        _: CrateOnly,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'_, B>,
    ) -> IrResult<()> {
        if fam.cached_result::<A, _>(function).is_none() {
            A::ensure_registered(fam);
            fam.result::<A, _>(function)?;
        }
        Ok(())
    }

    fn extract<'read, 'ctx>(
        _: CrateOnly,
        fam: &'read FunctionAnalysisManager<'ctx, B>,
        function: FunctionView<'read, B>,
    ) -> IrResult<Self::Read<'read>>
    where
        'ctx: 'read,
    {
        let result = fam
            .cached_result::<A, _>(function)
            .ok_or(IrError::AnalysisNotCached {
                name: core::any::type_name::<A>(),
            })?;
        Ok(FunctionAnalysisInput {
            result,
            marker: PhantomData,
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
pub trait FunctionHandler<B: ModuleBrand, Args, Output>: sealed::Handler<Args> {
    fn invoke<'read, 'ctx>(
        &mut self,
        _: CrateOnly,
        function: FunctionView<'read, B>,
        fam: &'read mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<Output>
    where
        'ctx: 'read;
}

macro_rules! function_handler {
    ($($arg:ident),*) => {
        impl<H, O, $($arg,)*> sealed::Handler<($($arg,)*)> for H
        where H: FnMut($($arg),*) -> O {}

        impl<B, H, O, $($arg,)*> FunctionHandler<B, ($($arg,)*), O> for H
        where
            B: ModuleBrand,
            $($arg: FunctionInput<B>,)*
            H: FnMut($($arg),*) -> O
                + for<'read> FnMut($($arg::Read<'read>),*) -> O,
        {
            fn invoke<'read, 'ctx>(
                &mut self,
                _: CrateOnly,
                _function: FunctionView<'read, B>,
                _fam: &'read mut FunctionAnalysisManager<'ctx, B>,
            ) -> IrResult<O>
            where 'ctx: 'read
            {
                $($arg::prefetch(CrateOnly(()), _fam, _function)?;)*
                Ok((self)($($arg::extract(CrateOnly(()), _fam, _function)?),*))
            }
        }
    };
}

function_handler!();
function_handler!(P1);
function_handler!(P1, P2);
function_handler!(P1, P2, P3);
function_handler!(P1, P2, P3, P4);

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

struct RequireDomtreeName;

impl HandlerName for RequireDomtreeName {
    const NAME: &'static str = crate::pass_pipeline::REQUIRE_DOMTREE.as_str();
    const REQUIRED: bool = true;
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

/// Function pass created by [`inspect_then_patch`].
pub struct InspectThenPatch<H, E, Args, Plan, Output> {
    inspect: H,
    apply: E,
    args: PhantomData<fn(Args, Plan, Output)>,
}

/// Read a function, produce an owned edit plan, then lend a body editor to apply it.
pub fn inspect_then_patch<B, H, E, Args, Plan, Output>(
    inspect: H,
    apply: E,
) -> InspectThenPatch<H, E, Args, Plan, Output>
where
    B: ModuleBrand,
    H: FunctionHandler<B, Args, Output>,
    Output: HandlerOutput<Option<Plan>>,
    E: for<'edit> FnMut(&mut BodyEditor<'edit, B>, Plan) -> IrResult<()>,
{
    InspectThenPatch {
        inspect,
        apply,
        args: PhantomData,
    }
}

/// A function pass whose handler alternates read and CFG edit phases.
pub struct IterativeFunction<H>(H);

/// Adapt a function that drives its own sequence of read and edit phases.
pub fn iterative_function<B, H>(handler: H) -> IterativeFunction<H>
where
    B: ModuleBrand,
    H: for<'m, 'a, 'ctx> FnMut(&mut FunctionPhases<'m, 'a, 'ctx, B>) -> IrResult<()>,
{
    IterativeFunction(handler)
}

/// Exclusive access to the read and edit phases of one function pass.
pub struct FunctionPhases<'m, 'a, 'ctx, B: ModuleBrand> {
    module: &'m Module<B, Unverified>,
    function: FunctionView<'m, B>,
    fam: &'a mut FunctionAnalysisManager<'ctx, B>,
    preserved: PreservedAnalyses,
}

impl<'ctx, B: ModuleBrand> FunctionPhases<'_, '_, 'ctx, B> {
    /// Verify the current IR and lend the analyses declared by the handler.
    ///
    /// The output must be independent of the read lifetime. Use IDs in an edit plan.
    /// Errors propagate from verification, analysis preparation, or the handler.
    pub fn read<H, Args, Output>(&mut self, mut handler: H) -> IrResult<Output>
    where
        H: FunctionHandler<B, Args, Output>,
    {
        self.module.verify_borrowed()?;
        handler.invoke(CrateOnly(()), self.function, self.fam)
    }

    /// Lend the CFG editor for an edit and invalidate or repair the cached analyses.
    ///
    /// A failed edit can leave changes in the IR. Cached results are cleared before
    /// returning the error, and a subsequent read must pass verification again.
    pub fn edit<Output>(
        &mut self,
        apply: impl for<'edit> FnOnce(&mut CfgEditor<'edit, B>) -> IrResult<Output>,
    ) -> IrResult<Output> {
        let mut editor = FnReshape::new(self.module, self.function, ());
        let output = apply(&mut editor);
        let (mut preservation, changes) = editor.done().into_parts();
        if output.is_err() {
            self.preserved = PreservedAnalyses::none();
            self.fam.clear_function(self.function);
            return output;
        }
        if !changes.is_empty() {
            // Repair only on verified IR. If the editor left the IR temporarily
            // malformed, discard results and let the next read's verifier decide.
            if let Err(error) = self.module.verify_borrowed() {
                self.preserved = PreservedAnalyses::none();
                self.fam.clear_function(self.function);
                return Err(error);
            }
            self.fam
                .flush_cfg_updates(self.function, &changes, &mut preservation);
        }
        // The outward report describes the edits, even when local caches repaired.
        self.preserved
            .intersect(if preservation.are_all_preserved() {
                PreservedAnalyses::all()
            } else {
                PreservedAnalyses::none()
            });
        if let Err(error) = self.fam.invalidate(self.function, &preservation) {
            self.fam.clear_function(self.function);
            return Err(error);
        }
        output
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
        _: (),
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        Verifier::new(function.module()).run()?;
        self.handler
            .invoke(CrateOnly(()), function, fam)?
            .into_result(CrateOnly(()))?;
        Ok(FnReport::from_pa(PreservedAnalyses::all()))
    }
}

impl<B, H, E, Args, Plan, Output> FunctionPass<B> for InspectThenPatch<H, E, Args, Plan, Output>
where
    B: ModuleBrand,
    H: FunctionHandler<B, Args, Output>,
    Output: HandlerOutput<Option<Plan>>,
    E: for<'edit> FnMut(&mut BodyEditor<'edit, B>, Plan) -> IrResult<()>,
{
    driver_only!(PatchBody, "inspect-then-patch");

    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        module: &'m Module<B, Unverified>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        module.verify_borrowed()?;
        let Some(plan) = self
            .inspect
            .invoke(CrateOnly(()), function, fam)?
            .into_result(CrateOnly(()))?
        else {
            return Ok(FnReport::from_pa(PreservedAnalyses::all()));
        };
        let mut editor = FnPatch::new(module, function, ());
        (self.apply)(&mut editor, plan)?;
        Ok(editor.done())
    }
}

impl<B, H> FunctionPass<B> for IterativeFunction<H>
where
    B: ModuleBrand,
    H: for<'m, 'a, 'ctx> FnMut(&mut FunctionPhases<'m, 'a, 'ctx, B>) -> IrResult<()>,
{
    driver_only!(ReshapeCfg, "iterative-function");

    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        module: &'m Module<B, Unverified>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut phases = FunctionPhases {
            module,
            function,
            fam,
            preserved: PreservedAnalyses::all(),
        };
        (self.0)(&mut phases)?;
        Ok(FnReport::from_pa(phases.preserved))
    }
}
