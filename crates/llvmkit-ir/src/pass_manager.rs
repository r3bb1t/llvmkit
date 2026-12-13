//! Single-pass driver for the capability-graded pass API.
//!
//! A pass declares a capability *rung* ([`FnAccess`]/[`ModAccess`]) and its
//! required analyses; the driver derives everything else. This module supplies
//! the two public pass traits ([`FunctionPass`]/[`ModulePass`]), the
//! verdict→output-module mapping ([`PassExecution`]) shared with the pipeline
//! task, and the single-pass runners ([`run_function_pass`]/[`run_module_pass`])
//! that prefetch a pass's `Requires`, build its entry context, run it, and honor
//! the report's preservation set when invalidating the analysis managers.
//!
//! Scope: exactly one pass over one function / one module. Tuple pipelines,
//! instrumentation, and the erased `dyn` containers are separate tasks; the
//! [`PassExecution`] GAT here is written so the pipeline task can reuse it.
//!
//! The read-only path threads a verified module through untouched
//! ([`StaysVerified`] → `Module<Verified>`); a mutating rung downgrades the
//! module ([`Downgrades`] → `Module<Unverified>`), which must be re-verified
//! before the next verified-only stage (D8).
//!
//! # Example: author a pass, then run it three ways
//!
//! One `impl` block is a pass. The rung (`type Access`) is the only preservation
//! knob, and the verified-state of every driver's output module is *derived*
//! from the rungs that ran — an `Inspect` pass keeps it `Verified`, any mutating
//! pass downgrades it to `Unverified`.
//!
//! ```
//! use llvmkit_ir::{Analyses, DynReadOnlyFunctionPipeline, FnCx, FnReport, FunctionPass, IrBuilder, Inspect, IrError, IrResult, Linkage, Module, ModuleBrand, Unverified, Verified, function_pipeline, module_new, run_function_pass};
//! use llvmkit_transforms::{InstSimplifyPass, dce};
//!
//! // A read-only (`Inspect`) function pass. `Inspect` has no `cx.mutate()`, so the
//! // only report it can build is all-preserved and the module stays `Verified`.
//! struct CountBlocks;
//!
//! // The pass fixes neither the brand nor either context region: `run` is
//! // higher-ranked over both, so the DRIVER picks them.
//! impl<B: ModuleBrand> FunctionPass<B> for CountBlocks {
//!     type Access = Inspect;
//!     type Requires = ();
//!     const NAME: &'static str = "count-blocks";
//!
//!     fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, Inspect, ()>) -> IrResult<FnReport<B>>
//!     where
//!         'ctx: 'm,
//!         Self: 'ctx,
//!     {
//!         let _blocks = cx.function().basic_blocks().count();
//!         Ok(cx.done())
//!     }
//! }
//!
//! fn main() -> Result<(), IrError> {
//!     let mut module = module_new!("pass-doc")?;
//!     // Build `i32 @f()` returning a constant. Building borrows the module's
//!     // layout token; `m` reads the module through it meanwhile.
//!     let mut key = module.layout_token();
//!     let m = key.module();
//!     let i32_ty = m.i32_type();
//!     let fn_ty = m.function_type_no_parameters(i32_ty)?;
//!     let f = key.globals().add_function_dyn("f", fn_ty, Linkage::External)?;
//!     let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
//!     let b = IrBuilder::at_end(&mut key, entry)?;
//!     b.ret(i32_ty.const_int(1_u32))?;
//!
//!     let verified = module.verify()?;
//!     let mut analyses = Analyses::new();
//!     // The drivers name the function by **id**: each one consumes the
//!     // module token, and a view would borrow the very token being moved.
//!     // `f` is the lifetime-free id `add_function_dyn` handed back, so it
//!     // threads through every run below unchanged.
//!
//!     // 1. Single-pass driver. `CountBlocks` is `Inspect`, so the module is
//!     //    still `Verified` on the way out (the explicit binding proves it).
//!     let verified: Module<_, Verified> =
//!         run_function_pass(CountBlocks, verified, f, &mut analyses)?;
//!
//!     // 2. A compile-time tuple pipeline of two `PatchBody` passes, run in
//!     //    written order. The output typestate folds the members' rungs: any
//!     //    mutator ⇒ `Module<Unverified>`, so re-verifying is enforced by the
//!     //    type system, not by convention.
//!     let cleaned: Module<_, Unverified> =
//!         function_pipeline((InstSimplifyPass, dce())).run(verified, f, &mut analyses)?;
//!     let reverified = cleaned.verify()?;
//!
//!     // 3. A runtime-assembled read-only pipeline (opt-style CLIs). `push` is
//!     //    bounded to `Inspect`, so a mutating pass cannot be added and the
//!     //    module threads through `Verified`.
//!     let mut read_only = DynReadOnlyFunctionPipeline::new();
//!     read_only.push(CountBlocks);
//!     let _final: Module<_, Verified> = read_only.run(reverified, f, &mut analyses)?;
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod analysis_manager;

use crate::attributes::AttrKind;
use crate::capability::ModuleState;
use crate::marker::Dyn;
use crate::module::{
    AnalysisRevision, Module, ModuleBrand, ModuleId, ModuleView, Unverified, Verified,
};
use crate::pass_access::{
    Downgrades, FnAccess, Inspect, ModAccess, PatchBody, PipelineVerdict, ReshapeCfg,
    RewriteModule, StaysVerified, VerdictFold,
};
use crate::pass_context::{FnCx, FnReport, FunctionView, IntoFunctionId, ModCx, ModReport};
use crate::pass_manager::analysis_manager::{
    AllAnalysesOnFunction, AllAnalysesOnModule, Analyses, FunctionAnalysisList,
    FunctionAnalysisManager, FunctionAnalysisManagerModuleProxy, ModuleAnalysisList,
    ModuleAnalysisManager, PreservedAnalyses,
};
use crate::passes::pass_pipeline::{MAX_COMPOSED_PASS_PIPELINE_NESTING, PipelineNestingBound};
use crate::value_id::FunctionId;
use crate::{CrateOnly, IrError, IrResult, LayoutToken};

/// Driver-only token passed to phased adapters. The raw mutation token is
/// private to the driver and crate-owned adapters.
#[doc(hidden)]
pub struct ManagedPassToken<T>(pub(crate) T);

/// A pass over one function body at capability rung [`Self::Access`].
///
/// The rung fixes how much the pass may mutate; the driver derives the verdict
/// (does the module stay verified?) and the preservation floor from it. The
/// `run` method takes its [`FnCx`] **by value**: the consuming transition into a
/// mutator is what makes over-claiming preservation unspellable (D1/D8).
///
/// # Why the pass names neither the brand nor a context region
///
/// The trait is generic over the brand `B` only; **both** context regions live on
/// [`run`](Self::run) itself, quantified per call. A pass impl therefore cannot
/// pin the region its module borrow comes from — the *driver* chooses it, and can
/// point it at a module value living in the driver's own frame. That is the
/// property the whole single-pass/pipeline surface is built on, and the one an
/// `impl<'ctx> FunctionPass<'ctx>`-shaped trait could not offer.
///
/// The two `run` bounds pay for it:
///
/// * `'ctx: 'm` — the analyses were collected at `'ctx`; the module borrow `'m`
///   nests inside it.
/// * `Self: 'ctx` — the pass value outlives that region, which is what lets a
///   pass legitimately *stash* a `'ctx`-bound handle (an `InsertPoint`, whose
///   snapshot is id-shaped and borrows nothing) in its own fields and still use
///   it from a per-call `run`. A handle that genuinely *borrows* the module
///   token — a `Type`, a `Value` — cannot be stashed this way: the driver moves
///   the token, so the pass re-mints such handles inside `run` from an id.
///
/// [`Self::Requires`] carries no trait bound here for the same reason: it can
/// only be a [`FunctionAnalysisList`] *at a region*, and no region is in scope at
/// the trait level, so the bound sits on `run` where `'ctx` exists. Drivers
/// restate it (`P::Requires: FunctionAnalysisList<'ctx, B>`) at the region they
/// pick; impls may omit it, since a concrete `Requires` discharges it directly.
///
/// For a function or closure, use [`crate::inspect_function`] or a phased
/// adapter such as [`crate::inspect_then_patch`].
pub trait FunctionPass<B: ModuleBrand> {
    /// Capability rung: how much of the function body this pass may touch.
    type Access: FnAccess;
    /// Analyses prefetched before `run`; the context accessor is infallible.
    /// Bounded on [`FunctionAnalysisList`] at `run`'s `'ctx`, not here — see the
    /// trait docs.
    type Requires;
    /// Name used by function pass instrumentation.
    const NAME: &'static str;
    /// Required passes run even when an instrumentation callback requests a skip.
    const REQUIRED: bool = false;

    /// Run the pass over one function, consuming its capability context.
    ///
    /// The driver verifies before prefetching analyses. A returned report
    /// with CFG updates requires verification before the driver accepts
    /// the edit, regardless of which analyses are cached.
    ///
    /// Higher-ranked over **both** context regions: `'m` (the driver's borrow of
    /// the module and everything minted from it) and `'ctx` (the region the
    /// prefetched analyses were collected at). The driver picks both, so it may
    /// hand the pass a module borrow rooted in the driver's own frame.
    fn run<'m, 'ctx>(
        &mut self,
        cx: FnCx<'m, '_, 'ctx, B, Self::Access, Self::Requires>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
        Self::Requires: FunctionAnalysisList<'ctx, B>;

    /// Driver entry for passes that manage multiple read and edit phases.
    #[doc(hidden)]
    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        token: ManagedPassToken<<Self::Access as FnAccess>::Token<'m, B>>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
        Self::Requires: FunctionAnalysisList<'ctx, B>,
    {
        Self::Requires::prefetch(CrateOnly(()), fam, function)?;
        let results = Self::Requires::collect(CrateOnly(()), fam, function)?;
        self.run(FnCx::new(token.0, function, results))
    }
}

/// A pass over one module at capability rung [`Self::Access`]. The module-level
/// mirror of [`FunctionPass`]. A module pass reaches per-function bodies by
/// walking `rewrite.patch_functions()` / `rewrite.reshape_functions()` inline
/// (lending cursors: `while let Some(patch) = functions.step()`),
/// so there is no `FnAccess`/`FnRequires` associated type here — the function
/// rung is the method name, chosen at the call site.
pub trait ModulePass<B: ModuleBrand> {
    /// Capability rung: how much of the module this pass may rewrite.
    type Access: ModAccess;
    /// Module analyses prefetched before `run`; the context accessor is
    /// infallible. Bounded on [`ModuleAnalysisList`] at `run`'s `'ctx`, mirroring
    /// [`FunctionPass::Requires`].
    type Requires;
    /// Instrumentation-facing name (unused by the bare driver; part of the API).
    const NAME: &'static str;
    /// Whether the pass must always run. See [`FunctionPass::REQUIRED`].
    const REQUIRED: bool = false;

    /// Run the pass over one module, consuming its capability context.
    /// Higher-ranked over both context regions — see [`FunctionPass::run`].
    fn run<'m, 'ctx>(
        &mut self,
        cx: ModCx<'m, '_, '_, 'ctx, B, Self::Access, Self::Requires>,
    ) -> IrResult<ModReport>
    where
        'ctx: 'm,
        Self: 'ctx,
        Self::Requires: ModuleAnalysisList<'ctx, B>;

    /// Driver entry for multiple module read and edit phases.
    #[doc(hidden)]
    fn run_managed<'m, 'ctx>(
        &mut self,
        _: CrateOnly,
        token: ManagedPassToken<<Self::Access as ModAccess>::Token<'m, B>>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<ModReport>
    where
        'ctx: 'm,
        Self: 'ctx,
        Self::Requires: ModuleAnalysisList<'ctx, B>,
    {
        Self::Requires::prefetch(CrateOnly(()), mam, module)?;
        let results = Self::Requires::collect(CrateOnly(()), mam, module)?;
        self.run(ModCx::new(module, token.0, results, mam, fam))
    }
}

mod pass_execution_sealed {
    pub trait Sealed {}
    impl Sealed for super::StaysVerified {}
    impl Sealed for super::Downgrades {}
}

/// Maps a pass's derived [`PipelineVerdict`] to the module typestate a run
/// yields: [`StaysVerified`] keeps `Module<Verified>`; [`Downgrades`] hands back
/// `Module<Unverified>` (D8). Sealed to the two verdict markers.
///
/// This is the verdict→output-module seam, keyed on the pipeline
/// verdict. The token construction lives on the
/// per-rung [`FnRungExecute`]/[`ModRungExecute`] traits below (only there is a
/// rung's `Token` concrete); this trait owns just the output-module GAT, which
/// the pipeline task reuses to spell a whole pipeline's return type.
#[doc(hidden)]
pub trait PassExecution: PipelineVerdict + pass_execution_sealed::Sealed {
    /// Module typestate produced by a run whose derived verdict is `Self`.
    type OutModule<'ctx, B: ModuleBrand + 'ctx>;
    /// Ownership returned on failure at this verdict.
    type Recovery<B: ModuleBrand>;
}

impl PassExecution for StaysVerified {
    type OutModule<'ctx, B: ModuleBrand + 'ctx> = Module<B, Verified>;
    type Recovery<B: ModuleBrand> = Module<B, Verified>;
}

impl PassExecution for Downgrades {
    type OutModule<'ctx, B: ModuleBrand + 'ctx> = Module<B, Unverified>;
    type Recovery<B: ModuleBrand> = RecoveredModule<B>;
}

/// A pass failure and the module that the driver was running.
#[derive(Debug)]
pub struct PassFailure<M> {
    /// The actual module, with the strongest state available at recovery.
    pub module: M,
    /// The pass, admission or consistency error.
    pub cause: Box<IrError>,
}

impl<M> PassFailure<M> {
    fn new(module: M, cause: IrError) -> Self {
        Self {
            module,
            cause: Box::new(cause),
        }
    }

    /// Discard the module and propagate the pass error.
    pub fn into_cause(self) -> IrError {
        *self.cause
    }
}

/// Recovered ownership when a pass can mutate the module.
#[derive(crate::Branded)]
#[branded(Debug)]
pub enum RecoveredModule<B: ModuleBrand> {
    /// The original verified state survived admission or pass execution.
    Unchanged(Module<B, Verified>),
    /// The pass was called and may have changed the IR. Verify it anew before
    /// running another verified pass.
    Modified(Module<B, Unverified>),
    /// A structural write failed to complete.
    Interrupted(InterruptedModule<B>),
}

/// Ownership of a module with an interrupted structural write.
#[derive(crate::Branded)]
#[branded(Debug)]
pub struct InterruptedModule<B: ModuleBrand>(Module<B, Unverified>);

impl<B: ModuleBrand> InterruptedModule<B> {
    /// The identity of the interrupted module.
    pub fn id(&self) -> ModuleId {
        self.0.id()
    }
}

impl<B: ModuleBrand> RecoveredModule<B> {
    fn after_pass(module: Module<B, Unverified>, before: AnalysisRevision) -> Self {
        let module = match module.recover_verification(before) {
            Ok(module) => return Self::Unchanged(module),
            Err(module) => module,
        };
        match module.core_ref().require_coherent() {
            Ok(()) => Self::Modified(module),
            Err(_) => Self::Interrupted(InterruptedModule(module)),
        }
    }
}

type PassRun<B, Verdict, Output> =
    Result<Output, PassFailure<<Verdict as PassExecution>::Recovery<B>>>;

/// Result of a recovering pass driver at the given verification verdict.
pub type PassResult<'context, B, Verdict> =
    PassRun<B, Verdict, <Verdict as PassExecution>::OutModule<'context, B>>;

/// Mint a function view against a live module token.
///
/// The view's region is the **borrow of the token**, not the token's `'ctx`
/// parameter: a `Module` owns its storage, so a handle it lends out cannot
/// outlive the borrow. Every driver below re-mints its view this way after each
/// typestate move instead of threading one across it.
#[inline]
fn view_in<'a, 'ctx, B, S>(
    module: &'a Module<B, S>,
    function: FunctionId<Dyn, B>,
) -> IrResult<FunctionView<'a, B>>
where
    B: ModuleBrand + 'ctx,
    S: ModuleState,
    'ctx: 'a,
{
    module.resolve(function).map(FunctionView::from)
}

mod fn_rung_sealed {
    pub trait Sealed {}
    impl Sealed for super::Inspect {}
    impl Sealed for super::PatchBody {}
    impl Sealed for super::ReshapeCfg {}
}

/// What [`FnRungExecute::execute`] hands back: the preservation set and the module in the typestate the rung's verdict maps it
/// to.
type FnRungOutcome<'ctx, B, Verdict> = (
    PreservedAnalyses,
    <Verdict as PassExecution>::OutModule<'ctx, B>,
);

/// Per-rung execution seam for [`run_function_pass`]: builds the rung's entry
/// token, runs the pass, and returns the report plus the verdict-mapped module.
///
/// This lives on the rung (not on [`PassExecution`]) because only in a concrete
/// rung impl is [`FnAccess::Token`] a nameable type: the read-only rung's token
/// is `()` (no unverify), and the mutating rungs' token is a
/// [`LayoutToken`] borrowed from the downgraded module. A verdict-keyed
/// method could not construct that token generically. Sealed to the three
/// function rungs; hidden plumbing.
#[doc(hidden)]
pub trait FnRungExecute: FnAccess + fn_rung_sealed::Sealed {
    /// Run `pass` over `function` at this rung, using the analysis manager.
    ///
    /// `function` arrives as a lifetime-free [`FunctionId`], not a view: the
    /// module is consumed here (the typestate flip is a move), so the view has
    /// to be minted *inside*, against whichever token the rung produces.
    fn execute<'ctx, B, R, P>(
        pass: &mut P,
        module: Module<B, Verified>,
        function: FunctionId<Dyn, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> PassRun<B, Self::Verdict, FnRungOutcome<'ctx, B, Self::Verdict>>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        P: FunctionPass<B, Access = Self, Requires = R> + 'ctx,
        Self::Verdict: PassExecution;
}

impl FnRungExecute for Inspect {
    fn execute<'ctx, B, R, P>(
        pass: &mut P,
        module: Module<B, Verified>,
        function: FunctionId<Dyn, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> PassRun<B, StaysVerified, FnRungOutcome<'ctx, B, StaysVerified>>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        P: FunctionPass<B, Access = Inspect, Requires = R> + 'ctx,
    {
        // Read-only: no unverify, the token is `()`, the module flows out verified.
        let report = view_in(&module, function)
            .and_then(|view| run_function_member::<B, Self, R, P>(pass, (), view, fam));
        match report {
            Ok(report) => Ok((report, module)),
            Err(cause) => Err(PassFailure::new(module, cause)),
        }
    }
}

impl FnRungExecute for PatchBody {
    fn execute<'ctx, B, R, P>(
        pass: &mut P,
        module: Module<B, Verified>,
        function: FunctionId<Dyn, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> PassRun<B, Downgrades, FnRungOutcome<'ctx, B, Downgrades>>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        P: FunctionPass<B, Access = PatchBody, Requires = R> + 'ctx,
    {
        run_mutating_function::<B, Self, R, P>(pass, module, function, fam)
    }
}

impl FnRungExecute for ReshapeCfg {
    fn execute<'ctx, B, R, P>(
        pass: &mut P,
        module: Module<B, Verified>,
        function: FunctionId<Dyn, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> PassRun<B, Downgrades, FnRungOutcome<'ctx, B, Downgrades>>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        P: FunctionPass<B, Access = ReshapeCfg, Requires = R> + 'ctx,
    {
        run_mutating_function::<B, Self, R, P>(pass, module, function, fam)
    }
}

fn run_mutating_function<'ctx, B, A, R, P>(
    pass: &mut P,
    module: Module<B, Verified>,
    function: FunctionId<Dyn, B>,
    fam: &mut FunctionAnalysisManager<'ctx, B>,
) -> PassRun<B, Downgrades, FnRungOutcome<'ctx, B, Downgrades>>
where
    B: ModuleBrand,
    A: for<'edit> FnAccess<Token<'edit, B> = LayoutToken<'edit, B>>,
    R: FunctionAnalysisList<'ctx, B>,
    P: FunctionPass<B, Access = A, Requires = R> + 'ctx,
{
    if let Err(cause) = view_in(&module, function) {
        return Err(PassFailure::new(RecoveredModule::Unchanged(module), cause));
    }
    let before = module.as_view().analysis_revision();
    let mut module = module.into_pass_token();
    let token = module.layout_token();
    let report = view_in(token.module(), function)
        .and_then(|view| run_function_member::<B, A, R, P>(pass, token, view, fam));
    match report {
        Ok(report) => Ok((report, module)),
        Err(cause) => Err(PassFailure::new(
            RecoveredModule::after_pass(module, before),
            cause,
        )),
    }
}

mod mod_rung_sealed {
    pub trait Sealed {}
    impl Sealed for super::Inspect {}
    impl Sealed for super::RewriteModule {}
}

/// Per-rung execution seam for [`run_module_pass`] — the module-level mirror of
/// [`FnRungExecute`]. Sealed to the two module rungs; hidden plumbing.
#[doc(hidden)]
pub trait ModRungExecute: ModAccess + mod_rung_sealed::Sealed {
    /// Run `pass` over `module` at this rung, given the prefetched `results`.
    fn execute<'ctx, B, R, P>(
        pass: &mut P,
        module: Module<B, Verified>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> PassRun<B, Self::Verdict, FnRungOutcome<'ctx, B, Self::Verdict>>
    where
        B: ModuleBrand + 'ctx,
        R: ModuleAnalysisList<'ctx, B>,
        P: ModulePass<B, Access = Self, Requires = R> + 'ctx,
        Self::Verdict: PassExecution;
}

impl ModRungExecute for Inspect {
    fn execute<'ctx, B, R, P>(
        pass: &mut P,
        module: Module<B, Verified>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> PassRun<B, StaysVerified, FnRungOutcome<'ctx, B, StaysVerified>>
    where
        B: ModuleBrand + 'ctx,
        R: ModuleAnalysisList<'ctx, B>,
        P: ModulePass<B, Access = Inspect, Requires = R> + 'ctx,
    {
        let view = module.as_view();
        match run_module_member::<B, Self, R, P>(pass, (), view, mam, fam) {
            Ok(report) => Ok((report, module)),
            Err(cause) => Err(PassFailure::new(module, cause)),
        }
    }
}

impl ModRungExecute for RewriteModule {
    fn execute<'ctx, B, R, P>(
        pass: &mut P,
        module: Module<B, Verified>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> PassRun<B, Downgrades, FnRungOutcome<'ctx, B, Downgrades>>
    where
        B: ModuleBrand + 'ctx,
        R: ModuleAnalysisList<'ctx, B>,
        P: ModulePass<B, Access = RewriteModule, Requires = R> + 'ctx,
    {
        let before = module.as_view().analysis_revision();
        let mut unverified = module.into_pass_token();
        let token = unverified.layout_token();
        let view = token.module().as_view();
        match run_module_member::<B, Self, R, P>(pass, token, view, mam, fam) {
            Ok(report) => Ok((report, unverified)),
            Err(cause) => Err(PassFailure::new(
                RecoveredModule::after_pass(unverified, before),
                cause,
            )),
        }
    }
}

/// Run a single [`FunctionPass`] over one function of a verified module.
///
/// Prefetches the pass's `Requires`, builds its rung-specific entry context,
/// runs it, and invalidates `fam` with the report's preservation set. Returns
/// the verdict-mapped module: `Module<Verified>` for a read-only pass, the
/// downgraded `Module<Unverified>` for a mutating one (D8).
pub fn run_function_pass<'ctx, B, P, F>(
    pass: P,
    module: Module<B, Verified>,
    function: F,
    analyses: &mut Analyses<'ctx, B>,
) -> IrResult<<<P::Access as FnAccess>::Verdict as PassExecution>::OutModule<'ctx, B>>
where
    B: ModuleBrand + 'ctx,
    P: FunctionPass<B> + 'ctx,
    P::Requires: FunctionAnalysisList<'ctx, B>,
    P::Access: FnRungExecute,
    <P::Access as FnAccess>::Verdict: PassExecution,
    F: IntoFunctionId<B>,
{
    run_function_pass_recover(pass, module, function, analyses).map_err(PassFailure::into_cause)
}

/// Run a function pass and return ownership of the module on failure.
pub fn run_function_pass_recover<'ctx, B, P, F>(
    mut pass: P,
    module: Module<B, Verified>,
    function: F,
    analyses: &mut Analyses<'ctx, B>,
) -> PassResult<'ctx, B, <P::Access as FnAccess>::Verdict>
where
    B: ModuleBrand + 'ctx,
    P: FunctionPass<B> + 'ctx,
    P::Requires: FunctionAnalysisList<'ctx, B>,
    P::Access: FnRungExecute,
    <P::Access as FnAccess>::Verdict: PassExecution,
    F: IntoFunctionId<B>,
{
    // The driver names the function by **id**, never by a view: it consumes the
    // module (the typestate flip is a move), and a view is a borrow of the very
    // token being moved. Each phase below re-mints its own view.
    let module_id = module.id();
    let result = <P::Access as FnRungExecute>::execute::<B, P::Requires, P>(
        &mut pass,
        module,
        function.into_function_id(),
        analyses.function_manager_mut(),
    );
    if !matches!(&result, Ok((preserved, _)) if preserved.are_all_preserved()) {
        analyses.module_manager_mut().clear_module(module_id);
    }
    if result.is_err() {
        analyses.function_manager_mut().clear_module(module_id);
    }
    result.map(|(_, output)| output)
}

// A module summary can depend on any function body, without an entry in
// that function's manager. A standalone function driver therefore expires
// the module's summaries whenever its report records a possible edit.
fn finish_function_run<'ctx, B: ModuleBrand, Output>(
    result: IrResult<(PreservedAnalyses, Output)>,
    module: ModuleId,
    analyses: &mut Analyses<'ctx, B>,
) -> IrResult<Output> {
    if !matches!(&result, Ok((pa, _)) if pa.are_all_preserved()) {
        analyses.module_manager_mut().clear_module(module);
    }
    result.map(|(_, output)| output)
}

/// Run a single [`ModulePass`] over a verified module — the module-level mirror
/// of [`run_function_pass`]. Prefetches module `Requires`, runs the pass, and
/// invalidates both the module and function analysis managers with the report's
/// preservation set.
pub fn run_module_pass<'ctx, B, P>(
    pass: P,
    module: Module<B, Verified>,
    analyses: &mut Analyses<'ctx, B>,
) -> IrResult<<<P::Access as ModAccess>::Verdict as PassExecution>::OutModule<'ctx, B>>
where
    B: ModuleBrand + 'ctx,
    P: ModulePass<B> + 'ctx,
    P::Requires: ModuleAnalysisList<'ctx, B>,
    P::Access: ModRungExecute,
    <P::Access as ModAccess>::Verdict: PassExecution,
{
    run_module_pass_recover(pass, module, analyses).map_err(PassFailure::into_cause)
}

/// Run a module pass and return ownership of the module on failure.
pub fn run_module_pass_recover<'ctx, B, P>(
    mut pass: P,
    module: Module<B, Verified>,
    analyses: &mut Analyses<'ctx, B>,
) -> PassResult<'ctx, B, <P::Access as ModAccess>::Verdict>
where
    B: ModuleBrand + 'ctx,
    P: ModulePass<B> + 'ctx,
    P::Requires: ModuleAnalysisList<'ctx, B>,
    P::Access: ModRungExecute,
    <P::Access as ModAccess>::Verdict: PassExecution,
{
    let (mam, fam) = analyses.managers_mut();
    let (_, out) =
        <P::Access as ModRungExecute>::execute::<B, P::Requires, P>(&mut pass, module, mam, fam)?;
    Ok(out)
}

// ==========================================================================
// capability-graded pass API — typed tuple pipelines (verdict-derived verification)
// ==========================================================================
//
// A pipeline composes several passes (and/or nested pipelines) and runs them in
// written order over one function / one module. Its output typestate is DERIVED
// from the members' capability rungs: the pipeline verdict is the [`VerdictFold`]
// of the members' [`FnAccess::Verdict`]/[`ModAccess::Verdict`] (all
// [`StaysVerified`] ⇒ `Module<Verified>`; any [`Downgrades`] ⇒
// `Module<Unverified>`), never a hand-written preservation claim (D1/D8). Ported
// from the retired effect-typed `FunctionPassList`/`ModulePassList` machinery,
// swapping the old effect/`ModuleToken`/`ProvidesToken`/`EffectFold` for the new
// verdict/[`VerdictCarry`]/[`ProvidesToken`]/[`VerdictFold`]. The public `run`
// entry points below take a single `&mut Analyses` bundling both managers;
// instrumentation is deliberately out of scope here (a later task).

/// The module borrow a pipeline of verdict `Self` passes to its members.
///
/// The driver's private call token gates dispatch. A shared module borrow
/// alone cannot establish that the driver admitted the subject or that
/// a previous pass has finished its edits.
///
/// [`StaysVerified`] carries nothing (`()`, all members are read-only).
/// [`Downgrades`] carries a [`LayoutToken`] from the module owned by the
/// pipeline. Each member gets a fresh reborrow. No pipeline or function
/// adaptor can start its next member while the previous loan is live.
#[doc(hidden)]
pub trait VerdictCarry: PipelineVerdict {
    /// Driver authority for this pipeline's verdict.
    type Token<'m, B: ModuleBrand + 'm>;

    /// Lend the token to a single pipeline member.
    fn reborrow<'loan, 'm: 'loan, B: ModuleBrand>(
        token: &'loan mut Self::Token<'m, B>,
    ) -> Self::Token<'loan, B>;
}

impl VerdictCarry for StaysVerified {
    type Token<'m, B: ModuleBrand + 'm> = ();

    fn reborrow<'loan, 'm: 'loan, B: ModuleBrand>(_: &'loan mut ()) {}
}

impl VerdictCarry for Downgrades {
    type Token<'m, B: ModuleBrand + 'm> = LayoutToken<'m, B>;

    fn reborrow<'loan, 'm: 'loan, B: ModuleBrand>(
        token: &'loan mut LayoutToken<'m, B>,
    ) -> LayoutToken<'loan, B> {
        token.reborrow()
    }
}

/// Project the pipeline's loan to one member. A read-only member receives
/// `()`, while a mutating member receives the loan itself.
///
/// The missing `StaysVerified: ProvidesToken<Downgrades>` impl is intentional
/// (D1): a verified-staying pipeline cannot hand a mutation token to a mutating
/// member — but that pairing never arises, because a mutating member folds the
/// whole pipeline's verdict to [`Downgrades`] via [`VerdictFold`].
#[doc(hidden)]
pub trait ProvidesToken<Member: VerdictCarry>: VerdictCarry {
    /// Project this pipeline verdict's token to `Member`'s token.
    fn member_token<'m, B: ModuleBrand + 'm>(token: Self::Token<'m, B>) -> Member::Token<'m, B>;
}

impl ProvidesToken<StaysVerified> for StaysVerified {
    fn member_token<'m, B: ModuleBrand + 'm>(_token: ()) {}
}

impl ProvidesToken<StaysVerified> for Downgrades {
    fn member_token<'m, B: ModuleBrand + 'm>(_token: LayoutToken<'m, B>) {}
}

impl ProvidesToken<Downgrades> for Downgrades {
    fn member_token<'m, B: ModuleBrand + 'm>(token: LayoutToken<'m, B>) -> LayoutToken<'m, B> {
        token
    }
}

/// Type-level left-fold of a member-verdict cons list through [`VerdictFold`],
/// starting from [`StaysVerified`], to spell a pipeline's derived verdict. Folding
/// one pairwise join at a time (rather than a flat `where`-clause) is what makes
/// naming the folded type legal without the compiler first case-splitting the
/// sealed verdict set.
macro_rules! fold_verdicts {
    (@cons $only:ty) => { ($only, ()) };
    (@cons $head:ty, $($tail:ty),+) => {
        ($head, fold_verdicts!(@cons $($tail),+))
    };
    ($($verdict:ty),+) => {
        <fold_verdicts!(@cons $($verdict),+) as VerdictFold<StaysVerified>>::Out
    };
}

// -------------------------------------------------------------------------
// Function pipelines
// -------------------------------------------------------------------------

/// Prefetch `R`, build the member's [`FnCx`] at rung `A` from a pre-built `token`,
/// run `pass`, honor the report's preservation set when invalidating `fam`, and
/// return that set for the pipeline to intersect.
///
/// The shared per-member body factored from the pipeline runners: it is exactly
/// the prefetch/collect/invalidate flow of [`run_function_pass`] minus the
/// module-by-value verdict mapping (a pipeline threads a single pre-downgraded
/// token to all members instead of consuming a fresh `Module<Verified>` per
/// member). Because each member invalidates `fam` from its own report here, the
/// next member's prefetch already sees the fresh cache.
fn run_function_member<'m, 'ctx, B, A, R, P>(
    pass: &mut P,
    token: A::Token<'m, B>,
    function: FunctionView<'m, B>,
    fam: &mut FunctionAnalysisManager<'ctx, B>,
) -> IrResult<PreservedAnalyses>
where
    B: ModuleBrand + 'ctx,
    A: FnAccess,
    R: FunctionAnalysisList<'ctx, B>,
    P: FunctionPass<B, Access = A, Requires = R> + 'ctx,
    'ctx: 'm,
{
    let callbacks = fam.instrumentation();
    if callbacks
        .as_ref()
        .is_some_and(|callbacks| !callbacks.run_before_pass(P::NAME, P::REQUIRED))
    {
        return Ok(PreservedAnalyses::all());
    }
    let outcome = (|| {
        // A preceding member may have invalidated the pipeline's entry
        // witness. Check before ordinary passes can prefetch requirements.
        function.module().verify_for_pass()?;
        let before = function.module().analysis_revision();
        let report = pass.run_managed(CrateOnly(()), ManagedPassToken(token), function, fam)?;
        function.module().core_ref().require_coherent()?;
        let (mut pa, updates) = report.for_run(function, before);
        fam.flush_cfg_updates(function, before, &updates, &mut pa)?;
        fam.invalidate_after_edit(function, before, &pa)?;
        Ok(pa)
    })();
    if outcome.is_err() {
        fam.clear_function(function);
    }
    if let Some(callbacks) = callbacks {
        callbacks.run_after_pass(P::NAME, &outcome);
    }
    outcome
}

mod fn_member_sealed {
    pub trait Sealed {}
    impl Sealed for super::Inspect {}
    impl Sealed for super::PatchBody {}
    impl Sealed for super::ReshapeCfg {}
}

/// Per-rung member-execution seam for a function pipeline — the pipeline analog of
/// [`FnRungExecute`]. It exists for the same reason: only in a concrete rung impl
/// is the member's carried token (`<Self::Verdict as VerdictCarry>::Token`)
/// nameable as the concrete [`FnAccess::Token`] the [`FnCx`] wants, so a generic
/// leaf member cannot build its context without dispatching through the rung.
/// Sealed to the three function rungs; hidden plumbing.
#[doc(hidden)]
pub trait FnMemberExec: FnAccess + fn_member_sealed::Sealed {
    /// Run `pass` at this rung with the member's already-weakened `token`.
    fn run_member<'m, 'ctx, B, R, P>(
        _: CrateOnly,
        pass: &mut P,
        token: <Self::Verdict as VerdictCarry>::Token<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        P: FunctionPass<B, Access = Self, Requires = R> + 'ctx,
        Self::Verdict: VerdictCarry,
        'ctx: 'm;
}

impl FnMemberExec for Inspect {
    fn run_member<'m, 'ctx, B, R, P>(
        _: CrateOnly,
        pass: &mut P,
        token: (),
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        P: FunctionPass<B, Access = Inspect, Requires = R> + 'ctx,
        'ctx: 'm,
    {
        run_function_member::<B, Inspect, R, P>(pass, token, function, fam)
    }
}

impl FnMemberExec for PatchBody {
    fn run_member<'m, 'ctx, B, R, P>(
        _: CrateOnly,
        pass: &mut P,
        token: LayoutToken<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        P: FunctionPass<B, Access = PatchBody, Requires = R> + 'ctx,
        'ctx: 'm,
    {
        run_function_member::<B, PatchBody, R, P>(pass, token, function, fam)
    }
}

impl FnMemberExec for ReshapeCfg {
    fn run_member<'m, 'ctx, B, R, P>(
        _: CrateOnly,
        pass: &mut P,
        token: LayoutToken<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        B: ModuleBrand + 'ctx,
        R: FunctionAnalysisList<'ctx, B>,
        P: FunctionPass<B, Access = ReshapeCfg, Requires = R> + 'ctx,
        'ctx: 'm,
    {
        run_function_member::<B, ReshapeCfg, R, P>(pass, token, function, fam)
    }
}

/// Dispatch tag distinguishing a leaf [`FunctionPass`] member from a nested
/// [`FunctionPipeline`] member. An inferred type parameter on
/// [`FunctionPipelineMember`]/[`ModulePipelineMember`] rather than an overlap: a
/// leaf pass implements the member trait only at [`LeafMember`], a pipeline only
/// at [`NestedMember`], so the blanket-vs-concrete pair never collides even
/// though nothing stops a downstream type from being both. The tag pattern is
/// coherence-safe.
#[doc(hidden)]
#[derive(Debug)]
pub struct LeafMember(());
/// Dispatch tag for a nested pipeline member. See [`LeafMember`].
#[doc(hidden)]
#[derive(Debug)]
pub struct NestedMember(());

/// One member of a typed function pipeline: either a [`FunctionPass`] (via the
/// [`LeafMember`] impl) or a nested [`FunctionPipeline`] (via the
/// [`NestedMember`] impl). The private call token on `run_member` restricts
/// implementation and invocation to the driver. Implement [`FunctionPass`]
/// to add a pass. The member type determines `Kind`.
#[doc(hidden)]
pub trait FunctionPipelineMember<'ctx, B: ModuleBrand + 'ctx, Kind> {
    /// This member's contribution to the pipeline verdict.
    type MemberVerdict: VerdictCarry;

    #[doc(hidden)]
    fn run_member<'m>(
        &mut self,
        driver: CrateOnly,
        token: <Self::MemberVerdict as VerdictCarry>::Token<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm;
}

impl<'ctx, B, T> FunctionPipelineMember<'ctx, B, LeafMember> for T
where
    B: ModuleBrand + 'ctx,
    T: FunctionPass<B> + 'ctx,
    T::Requires: FunctionAnalysisList<'ctx, B>,
    T::Access: FnMemberExec,
    <T::Access as FnAccess>::Verdict: VerdictCarry,
{
    type MemberVerdict = <T::Access as FnAccess>::Verdict;

    fn run_member<'m>(
        &mut self,
        driver: CrateOnly,
        token: <Self::MemberVerdict as VerdictCarry>::Token<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        <T::Access as FnMemberExec>::run_member::<B, T::Requires, T>(
            driver, self, token, function, fam,
        )
    }
}

mod pass_list_sealed {
    pub trait Sealed {}
}

/// Tuple of function-pipeline members with a verdict derived by [`VerdictFold`].
/// Sealed — arities 1..=8, nest a [`FunctionPipeline`] as a member for longer
/// pipelines. `run_all` runs the members in written order; each member invalidates
/// `fam` from its own report (so member N+1 sees member N's invalidations), then
/// the aggregate is force-preserved over [`AllAnalysesOnFunction`] for the caller.
#[doc(hidden)]
pub trait FunctionPassList<'ctx, B: ModuleBrand + 'ctx, Kinds>: pass_list_sealed::Sealed {
    /// Fold of every member's verdict: [`StaysVerified`] iff all members are.
    type Verdict: VerdictCarry;

    #[doc(hidden)]
    fn run_all<'m>(
        &mut self,
        driver: CrateOnly,
        token: <Self::Verdict as VerdictCarry>::Token<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm;
}

macro_rules! impl_function_pass_list {
    ($($member:ident . $kind:ident . $slot:tt),+) => {
        impl<$($member),+> pass_list_sealed::Sealed for ($($member,)+) {}

        impl<'ctx, B, $($member, $kind),+> FunctionPassList<'ctx, B, ($($kind,)+)>
            for ($($member,)+)
        where
            B: ModuleBrand + 'ctx,
            $($member: FunctionPipelineMember<'ctx, B, $kind>,)+
            fold_verdicts!($(<$member as FunctionPipelineMember<'ctx, B, $kind>>::MemberVerdict),+):
                $(ProvidesToken<
                    <$member as FunctionPipelineMember<'ctx, B, $kind>>::MemberVerdict,
                > +)+ VerdictCarry,
        {
            type Verdict =
                fold_verdicts!(
                    $(<$member as FunctionPipelineMember<'ctx, B, $kind>>::MemberVerdict),+
                );

            fn run_all<'m>(
                &mut self,
                driver: CrateOnly,
                mut token: <Self::Verdict as VerdictCarry>::Token<'m, B>,
                function: FunctionView<'m, B>,
                fam: &mut FunctionAnalysisManager<'ctx, B>,
            ) -> IrResult<PreservedAnalyses>
            where
                'ctx: 'm,
            {
                let mut preserved = PreservedAnalyses::all();
                $(
                    let member_token = <Self::Verdict as ProvidesToken<
                        <$member as FunctionPipelineMember<'ctx, B, $kind>>::MemberVerdict,
                    >>::member_token(Self::Verdict::reborrow::<B>(&mut token));
                    let pa = FunctionPipelineMember::<'ctx, B, $kind>::run_member(
                        &mut self.$slot,
                        driver,
                        member_token,
                        function,
                        fam,
                    )?;
                    preserved.intersect(pa);
                )+
                preserved.preserve_set::<AllAnalysesOnFunction>();
                Ok(preserved)
            }
        }
    };
}

impl_function_pass_list!(P0.K0.0);
impl_function_pass_list!(P0.K0.0, P1.K1.1);
impl_function_pass_list!(P0.K0.0, P1.K1.1, P2.K2.2);
impl_function_pass_list!(P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3);
impl_function_pass_list!(P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3, P4.K4.4);
impl_function_pass_list!(P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3, P4.K4.4, P5.K5.5);
impl_function_pass_list!(
    P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3, P4.K4.4, P5.K5.5, P6.K6.6
);
impl_function_pass_list!(
    P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3, P4.K4.4, P5.K5.5, P6.K6.6, P7.K7.7
);

/// Statically-composed function pipeline. Built with [`function_pipeline`]; its
/// `run` output typestate (`Module<Verified>` vs `Module<Unverified>`) is derived
/// from the members' rungs via [`VerdictFold`], never declared (D8).
#[derive(Debug)]
pub struct FunctionPipeline<P> {
    passes: P,
}

/// Compose a typed function pipeline from a tuple of [`FunctionPass`] impls and/or
/// nested [`FunctionPipeline`]s.
pub fn function_pipeline<P>(passes: P) -> FunctionPipeline<P> {
    FunctionPipeline { passes }
}

impl<P> FunctionPipeline<P> {
    /// Run over one function of a verified module. Returns `Module<Verified>` when
    /// every member's verdict folds to [`StaysVerified`], else the downgraded
    /// `Module<Unverified>` (D8). Each member runs on a fresh context built from
    /// the current `fam` state. `Kinds` is the inferred leaf/nested dispatch tuple.
    pub fn run<'ctx, B, F, Kinds>(
        &mut self,
        module: Module<B, Verified>,
        function: F,
        analyses: &mut Analyses<'ctx, B>,
    ) -> IrResult<
        <<P as FunctionPassList<'ctx, B, Kinds>>::Verdict as PassExecution>::OutModule<'ctx, B>,
    >
    where
        B: ModuleBrand + 'ctx,
        P: FunctionPassList<'ctx, B, Kinds>,
        <P as FunctionPassList<'ctx, B, Kinds>>::Verdict: FunctionPipelineExecute,
        F: IntoFunctionId<B>,
    {
        let module_id = module.id();
        let result =
            <<P as FunctionPassList<'ctx, B, Kinds>>::Verdict as FunctionPipelineExecute>::execute::<
                B,
                P,
                Kinds,
            >(
                &mut self.passes,
                module,
                function.into_function_id(),
                analyses.function_manager_mut(),
            );
        finish_function_run(result, module_id, analyses)
    }
}

/// Nested-pipeline member: a whole pipeline runs as one member of an outer list,
/// so the arity-8 cap never binds. Goes through [`FunctionPipelineMember`] at
/// [`NestedMember`] rather than the leaf [`FunctionPass`] blanket — the two never
/// overlap because [`FunctionPipeline`] does not implement [`FunctionPass`].
impl<'ctx, B, P, Kinds> FunctionPipelineMember<'ctx, B, (NestedMember, Kinds)>
    for FunctionPipeline<P>
where
    B: ModuleBrand + 'ctx,
    P: FunctionPassList<'ctx, B, Kinds>,
{
    type MemberVerdict = <P as FunctionPassList<'ctx, B, Kinds>>::Verdict;

    fn run_member<'m>(
        &mut self,
        driver: CrateOnly,
        token: <Self::MemberVerdict as VerdictCarry>::Token<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        self.passes.run_all(driver, token, function, fam)
    }
}

/// Per-verdict `run` dispatch for a function pipeline: [`StaysVerified`] threads
/// the verified module through untouched (all members read-only, carry `()`);
/// [`Downgrades`] unverifies once up front and lends the layout token
/// to the members. Implemented by the two verdict markers.
#[doc(hidden)]
pub trait FunctionPipelineExecute: VerdictCarry + PassExecution {
    #[doc(hidden)]
    fn execute<'ctx, B, P, Kinds>(
        passes: &mut P,
        module: Module<B, Verified>,
        function: FunctionId<Dyn, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<(
        PreservedAnalyses,
        <Self as PassExecution>::OutModule<'ctx, B>,
    )>
    where
        B: ModuleBrand + 'ctx,
        P: FunctionPassList<'ctx, B, Kinds, Verdict = Self>;
}

impl FunctionPipelineExecute for StaysVerified {
    fn execute<'ctx, B, P, Kinds>(
        passes: &mut P,
        module: Module<B, Verified>,
        function: FunctionId<Dyn, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<(PreservedAnalyses, Module<B, Verified>)>
    where
        B: ModuleBrand + 'ctx,
        P: FunctionPassList<'ctx, B, Kinds, Verdict = Self>,
    {
        let preserved = passes.run_all(CrateOnly(()), (), view_in(&module, function)?, fam)?;
        Ok((preserved, module))
    }
}

impl FunctionPipelineExecute for Downgrades {
    fn execute<'ctx, B, P, Kinds>(
        passes: &mut P,
        module: Module<B, Verified>,
        function: FunctionId<Dyn, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<(PreservedAnalyses, Module<B, Unverified>)>
    where
        B: ModuleBrand + 'ctx,
        P: FunctionPassList<'ctx, B, Kinds, Verdict = Self>,
    {
        let mut unverified = module.into_pass_token();
        let token = unverified.layout_token();
        let view = view_in(token.module(), function)?;
        let preserved = passes.run_all(CrateOnly(()), token, view, fam)?;
        Ok((preserved, unverified))
    }
}

// -------------------------------------------------------------------------
// Module pipelines
// -------------------------------------------------------------------------

/// Run a module leaf and complete invalidation before notifying observers.
fn run_module_member<'m, 'ctx, B, A, R, P>(
    pass: &mut P,
    token: A::Token<'m, B>,
    module: ModuleView<'m, B>,
    mam: &mut ModuleAnalysisManager<'ctx, B>,
    fam: &mut FunctionAnalysisManager<'ctx, B>,
) -> IrResult<PreservedAnalyses>
where
    B: ModuleBrand + 'ctx,
    A: ModAccess,
    R: ModuleAnalysisList<'ctx, B>,
    P: ModulePass<B, Access = A, Requires = R> + 'ctx,
    'ctx: 'm,
{
    let callbacks = mam.instrumentation();
    if callbacks
        .as_ref()
        .is_some_and(|callbacks| !callbacks.run_before_pass(P::NAME, P::REQUIRED))
    {
        return Ok(PreservedAnalyses::all());
    }
    let outcome = (|| {
        module.verify_for_pass()?;
        let before = module.analysis_revision();
        let report = pass.run_managed(CrateOnly(()), ManagedPassToken(token), module, mam, fam)?;
        module.core_ref().require_coherent()?;
        Ok(report.into_pa(module, before))
    })();
    let outcome = finish_module_member(module, outcome, mam, fam);
    if let Some(callbacks) = callbacks {
        callbacks.run_after_pass(P::NAME, &outcome);
    }
    outcome
}

fn finish_module_member<'ctx, B: ModuleBrand>(
    module: ModuleView<'_, B>,
    outcome: IrResult<PreservedAnalyses>,
    mam: &mut ModuleAnalysisManager<'ctx, B>,
    fam: &mut FunctionAnalysisManager<'ctx, B>,
) -> IrResult<PreservedAnalyses> {
    // Each publication invalidates its verification. A preservation floor
    // must not discard verification regained by a later read or repair.
    let outcome = outcome.and_then(|pa| {
        mam.invalidate(module, &pa)?;
        fam.invalidate_module(module, &pa)?;
        Ok(pa)
    });
    if outcome.is_err() {
        mam.clear_module(module.id());
        fam.clear_module(module.id());
    }
    outcome
}

mod mod_member_sealed {
    pub trait Sealed {}
    impl Sealed for super::Inspect {}
    impl Sealed for super::RewriteModule {}
}

/// Per-rung member-execution seam for a module pipeline — the module-level mirror
/// of [`FnMemberExec`]. Sealed to the two module rungs; hidden plumbing.
#[doc(hidden)]
pub trait ModMemberExec: ModAccess + mod_member_sealed::Sealed {
    /// Run `pass` at this rung with the member's already-weakened `token`.
    fn run_member<'m, 'ctx, B, R, P>(
        _: CrateOnly,
        pass: &mut P,
        token: <Self::Verdict as VerdictCarry>::Token<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        B: ModuleBrand + 'ctx,
        R: ModuleAnalysisList<'ctx, B>,
        P: ModulePass<B, Access = Self, Requires = R> + 'ctx,
        Self::Verdict: VerdictCarry,
        'ctx: 'm;
}

impl ModMemberExec for Inspect {
    fn run_member<'m, 'ctx, B, R, P>(
        _: CrateOnly,
        pass: &mut P,
        token: (),
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        B: ModuleBrand + 'ctx,
        R: ModuleAnalysisList<'ctx, B>,
        P: ModulePass<B, Access = Inspect, Requires = R> + 'ctx,
        'ctx: 'm,
    {
        run_module_member::<B, Inspect, R, P>(pass, token, module, mam, fam)
    }
}

impl ModMemberExec for RewriteModule {
    fn run_member<'m, 'ctx, B, R, P>(
        _: CrateOnly,
        pass: &mut P,
        token: LayoutToken<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        B: ModuleBrand + 'ctx,
        R: ModuleAnalysisList<'ctx, B>,
        P: ModulePass<B, Access = RewriteModule, Requires = R> + 'ctx,
        'ctx: 'm,
    {
        run_module_member::<B, RewriteModule, R, P>(pass, token, module, mam, fam)
    }
}

/// One member of a typed module pipeline: a [`ModulePass`] (via [`LeafMember`]), a
/// nested [`ModulePipeline`] (via [`NestedMember`]), or a [`ForEachFunction`]
/// adaptor (via the `(Kinds,)` tag). As for [`FunctionPipelineMember`], the
/// driver alone implements and invokes `run_member`. Implement [`ModulePass`]
/// to add a module pass.
#[doc(hidden)]
pub trait ModulePipelineMember<'ctx, B: ModuleBrand + 'ctx, Kind> {
    /// This member's contribution to the pipeline verdict.
    type MemberVerdict: VerdictCarry;

    #[doc(hidden)]
    fn run_member<'m>(
        &mut self,
        driver: CrateOnly,
        token: <Self::MemberVerdict as VerdictCarry>::Token<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm;
}

impl<'ctx, B, T> ModulePipelineMember<'ctx, B, LeafMember> for T
where
    B: ModuleBrand + 'ctx,
    T: ModulePass<B> + 'ctx,
    T::Requires: ModuleAnalysisList<'ctx, B>,
    T::Access: ModMemberExec,
    <T::Access as ModAccess>::Verdict: VerdictCarry,
{
    type MemberVerdict = <T::Access as ModAccess>::Verdict;

    fn run_member<'m>(
        &mut self,
        driver: CrateOnly,
        token: <Self::MemberVerdict as VerdictCarry>::Token<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        <T::Access as ModMemberExec>::run_member::<B, T::Requires, T>(
            driver, self, token, module, mam, fam,
        )
    }
}

/// Runs a typed function pipeline over every function definition in module order
/// — upstream's `ModuleToFunctionPassAdaptor` (`createModuleToFunctionPassAdaptor`,
/// IR/PassManager.h) for a typed pipeline; its erased twin is
/// [`DynModulePipeline::push_function_pipeline`], and the two share one loop. A module-pipeline
/// member; its verdict is the wrapped function pipeline's verdict (a mutating
/// function pipeline downgrades the module). Distinct from
/// [`crate::pass_context::ModuleEditor::patch_functions`] and its
/// [`reshape_functions`](crate::pass_context::ModuleEditor::reshape_functions)
/// twin, which are mutator methods for hand-written module passes.
#[derive(Debug)]
pub struct ForEachFunction<P> {
    pipeline: FunctionPipeline<P>,
}

/// Wrap a function pipeline so it can run as one member of a [`ModulePipeline`],
/// visiting every function definition in module order.
pub fn for_each_function<P>(pipeline: FunctionPipeline<P>) -> ForEachFunction<P> {
    ForEachFunction { pipeline }
}

// The `Kind` slot is `(Kinds,)` — a 1-tuple wrapping the inner
// `FunctionPassList` dispatch tuple — rather than `Kinds` directly. That keeps
// this impl's `Kind` structurally distinct from the leaf `LeafMember` impl and
// the nested `(NestedMember, Kinds)` impl below, so coherence sees three
// non-overlapping shapes instead of a bare `Kinds` that could unify with either.
impl<'ctx, B, P, Kinds> ModulePipelineMember<'ctx, B, (Kinds,)> for ForEachFunction<P>
where
    B: ModuleBrand + 'ctx,
    P: FunctionPassList<'ctx, B, Kinds>,
{
    type MemberVerdict = <P as FunctionPassList<'ctx, B, Kinds>>::Verdict;

    fn run_member<'m>(
        &mut self,
        driver: CrateOnly,
        mut token: <Self::MemberVerdict as VerdictCarry>::Token<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        // The inner pipeline invalidates `fam` per member itself, and its
        // report preserves every function analysis, so the per-function
        // invalidation from it returns at once unless a member abandoned an
        // analysis (then each cached result is consulted, as upstream's
        // are); the force-preserved set keeps the module loop's
        // `fam.invalidate_module` from invalidating twice.
        let outcome = for_each_definition(
            module,
            fam,
            FunctionAdaptorInvalidation::FromReport,
            |function, fam| {
                let loan = Self::MemberVerdict::reborrow::<B>(&mut token);
                self.pipeline.passes.run_all(driver, loan, function, fam)
            },
        );
        finish_module_member(module, outcome, mam, fam)
    }
}

mod module_pass_list_sealed {
    pub trait Sealed {}
}

/// Tuple of module-pipeline members with a verdict derived by [`VerdictFold`].
/// Sealed — arities 1..=8, nest a [`ModulePipeline`] as a member for longer
/// pipelines. `run_all` invalidates both the module and function analysis managers
/// after each member (mirroring [`run_module_pass`]), then force-preserves
/// [`AllAnalysesOnModule`] for the caller.
#[doc(hidden)]
pub trait ModulePassList<'ctx, B: ModuleBrand + 'ctx, Kinds>:
    module_pass_list_sealed::Sealed
{
    /// Fold of every member's verdict: [`StaysVerified`] iff all members are.
    type Verdict: VerdictCarry;

    #[doc(hidden)]
    fn run_all<'m>(
        &mut self,
        driver: CrateOnly,
        token: <Self::Verdict as VerdictCarry>::Token<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm;
}

macro_rules! impl_module_pass_list {
    ($($member:ident . $kind:ident . $slot:tt),+) => {
        impl<$($member),+> module_pass_list_sealed::Sealed for ($($member,)+) {}

        impl<'ctx, B, $($member, $kind),+> ModulePassList<'ctx, B, ($($kind,)+)>
            for ($($member,)+)
        where
            B: ModuleBrand + 'ctx,
            $($member: ModulePipelineMember<'ctx, B, $kind>,)+
            fold_verdicts!($(<$member as ModulePipelineMember<'ctx, B, $kind>>::MemberVerdict),+):
                $(ProvidesToken<
                    <$member as ModulePipelineMember<'ctx, B, $kind>>::MemberVerdict,
                > +)+ VerdictCarry,
        {
            type Verdict =
                fold_verdicts!(
                    $(<$member as ModulePipelineMember<'ctx, B, $kind>>::MemberVerdict),+
                );

            fn run_all<'m>(
                &mut self,
                driver: CrateOnly,
                mut token: <Self::Verdict as VerdictCarry>::Token<'m, B>,
                module: ModuleView<'m, B>,
                mam: &mut ModuleAnalysisManager<'ctx, B>,
                fam: &mut FunctionAnalysisManager<'ctx, B>,
            ) -> IrResult<PreservedAnalyses>
            where
                'ctx: 'm,
            {
                let mut preserved = PreservedAnalyses::all();
                $(
                    let member_token = <Self::Verdict as ProvidesToken<
                        <$member as ModulePipelineMember<'ctx, B, $kind>>::MemberVerdict,
                    >>::member_token(Self::Verdict::reborrow::<B>(&mut token));
                    let pa = ModulePipelineMember::<'ctx, B, $kind>::run_member(
                        &mut self.$slot,
                        driver,
                        member_token,
                        module,
                        mam,
                        fam,
                    )?;
                    preserved.intersect(pa);
                )+
                preserved.preserve_set::<AllAnalysesOnModule>();
                Ok(preserved)
            }
        }
    };
}

impl_module_pass_list!(P0.K0.0);
impl_module_pass_list!(P0.K0.0, P1.K1.1);
impl_module_pass_list!(P0.K0.0, P1.K1.1, P2.K2.2);
impl_module_pass_list!(P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3);
impl_module_pass_list!(P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3, P4.K4.4);
impl_module_pass_list!(P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3, P4.K4.4, P5.K5.5);
impl_module_pass_list!(
    P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3, P4.K4.4, P5.K5.5, P6.K6.6
);
impl_module_pass_list!(
    P0.K0.0, P1.K1.1, P2.K2.2, P3.K3.3, P4.K4.4, P5.K5.5, P6.K6.6, P7.K7.7
);

/// Statically-composed module pipeline. Built with [`module_pipeline`]; its `run`
/// output typestate is derived from the members' rungs via [`VerdictFold`], never
/// declared (D8). Mirrors [`FunctionPipeline`] at module scope.
#[derive(Debug)]
pub struct ModulePipeline<P> {
    passes: P,
}

/// Compose a typed module pipeline from a tuple of [`ModulePass`] impls, nested
/// [`ModulePipeline`]s, and/or [`ForEachFunction`] adaptors.
pub fn module_pipeline<P>(passes: P) -> ModulePipeline<P> {
    ModulePipeline { passes }
}

impl<P> ModulePipeline<P> {
    /// Run over a verified module. Returns `Module<Verified>` when every member's
    /// verdict folds to [`StaysVerified`], else the downgraded `Module<Unverified>`
    /// (D8). Invalidates both managers after each member. `Kinds` is the inferred
    /// leaf/nested/for-each dispatch tuple.
    pub fn run<'ctx, B, Kinds>(
        &mut self,
        module: Module<B, Verified>,
        analyses: &mut Analyses<'ctx, B>,
    ) -> IrResult<
        <<P as ModulePassList<'ctx, B, Kinds>>::Verdict as PassExecution>::OutModule<'ctx, B>,
    >
    where
        B: ModuleBrand + 'ctx,
        P: ModulePassList<'ctx, B, Kinds>,
        <P as ModulePassList<'ctx, B, Kinds>>::Verdict: ModulePipelineExecute,
    {
        let (mam, fam) = analyses.managers_mut();
        <<P as ModulePassList<'ctx, B, Kinds>>::Verdict as ModulePipelineExecute>::execute::<
            B,
            P,
            Kinds,
        >(&mut self.passes, module, mam, fam)
    }
}

/// Nested-pipeline member: a whole pipeline runs as one member of an outer list.
/// Mirrors the [`FunctionPipelineMember`] nesting impl at module scope — the two
/// never overlap because [`ModulePipeline`] does not implement [`ModulePass`].
impl<'ctx, B, P, Kinds> ModulePipelineMember<'ctx, B, (NestedMember, Kinds)> for ModulePipeline<P>
where
    B: ModuleBrand + 'ctx,
    P: ModulePassList<'ctx, B, Kinds>,
{
    type MemberVerdict = <P as ModulePassList<'ctx, B, Kinds>>::Verdict;

    fn run_member<'m>(
        &mut self,
        driver: CrateOnly,
        token: <Self::MemberVerdict as VerdictCarry>::Token<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        self.passes.run_all(driver, token, module, mam, fam)
    }
}

/// Per-verdict `run` dispatch for a module pipeline — the module-level mirror of
/// [`FunctionPipelineExecute`]. Implemented by the two verdict markers.
#[doc(hidden)]
pub trait ModulePipelineExecute: VerdictCarry + PassExecution {
    #[doc(hidden)]
    fn execute<'m, 'ctx, B, P, Kinds>(
        passes: &mut P,
        module: Module<B, Verified>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<<Self as PassExecution>::OutModule<'ctx, B>>
    where
        B: ModuleBrand + 'ctx,
        P: ModulePassList<'ctx, B, Kinds, Verdict = Self>;
}

impl ModulePipelineExecute for StaysVerified {
    fn execute<'m, 'ctx, B, P, Kinds>(
        passes: &mut P,
        module: Module<B, Verified>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<Module<B, Verified>>
    where
        B: ModuleBrand + 'ctx,
        P: ModulePassList<'ctx, B, Kinds, Verdict = Self>,
    {
        let view = module.as_view();
        passes.run_all(CrateOnly(()), (), view, mam, fam)?;
        Ok(module)
    }
}

impl ModulePipelineExecute for Downgrades {
    fn execute<'m, 'ctx, B, P, Kinds>(
        passes: &mut P,
        module: Module<B, Verified>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<Module<B, Unverified>>
    where
        B: ModuleBrand + 'ctx,
        P: ModulePassList<'ctx, B, Kinds, Verdict = Self>,
    {
        let mut unverified = module.into_pass_token();
        let token = unverified.layout_token();
        let view = token.module().as_view();
        passes.run_all(CrateOnly(()), token, view, mam, fam)?;
        Ok(unverified)
    }
}

// ==========================================================================
// capability-graded pass API — Dyn runtime-composition pipelines (the opt-style escape hatch)
// ==========================================================================
//
// Everything above composes passes STATICALLY: a source-level tuple whose length
// and members are fixed at compile time, monomorphized, `dyn`-free. This section
// adds the one explicitly opt-in escape hatch (Doctrine D3): a pipeline ASSEMBLED
// AT RUNTIME — from a loop, CLI flags, or a config file — where neither the length
// nor the members are known until the program runs. That needs boxed passes, and
// boxing needs an object-safe (`dyn`-able) trait.
//
// The whole coherence saga of the old design lands here — and structurally
// vanishes. The boxing goes through the CRATE-PRIVATE `erased::ErasedFunctionPass`
// / `ErasedModulePass` traits below. Because those traits are private (a private
// `mod erased`, never re-exported), NO downstream crate can name them, so their
// single blanket `impl<P: FunctionPass> ErasedFunctionPass for P` can NEVER overlap
// any impl a downstream crate could write — there can be none. No sealing trait, no
// newtype wrapper, no adaptor: the blanket is coherence-trivial by construction.
// `dyn` lives ONLY behind these private traits and the public `Dyn…` containers;
// the tuple/single-pass path above never sees it (D8's typestate is untouched).
//
// Output typestate is preserved exactly as the tuple pipelines preserve it, but the
// verdict is fixed by WHICH CONTAINER you build (chosen at runtime) rather than
// folded from a member tuple: a transform container downgrades once and yields
// `Module<Unverified>`; a read-only container's `push` is bounded to `Inspect` and
// threads the original `Module<Verified>` out untouched (D8). A mutating pass simply
// does not satisfy the read-only `push` bound, so it cannot enter a read-only
// container — the verified/unverified split is enforced at the TYPE level, never at
// runtime.

mod erased {
    use super::{
        Downgrades, FnAccess, FnMemberExec, FunctionPass, ModAccess, ModMemberExec, ModulePass,
        ProvidesToken, VerdictCarry,
    };
    use crate::module::{ModuleBrand, ModuleView};
    use crate::pass_context::FunctionView;
    use crate::pass_manager::analysis_manager::{
        FunctionAnalysisList, FunctionAnalysisManager, ModuleAnalysisList, ModuleAnalysisManager,
        PreservedAnalyses,
    };
    use crate::{CrateOnly, IrResult, LayoutToken};

    /// Object-safe erasure of a [`FunctionPass`] — the boxing seam for the runtime
    /// `Dyn…` function pipelines.
    ///
    /// **This trait is the payoff of the whole capability-graded pass API redesign.** It is
    /// CRATE-PRIVATE (`pub(crate)` inside a private `mod erased`, never
    /// re-exported): no downstream crate can name it, so the single blanket impl
    /// below — `impl<P: FunctionPass> ErasedFunctionPass for P` — is
    /// *coherence-trivial*. It cannot overlap anything, because nothing outside
    /// this crate can write an impl of a trait it cannot name. No sealing trait, no
    /// wrapper newtype, no adaptor: the old "coherence saga" is structurally gone.
    ///
    /// `run_erased` erases only the RETURN (into `PreservedAnalyses`, never the
    /// module typestate), so it stays object-safe; the container owns the
    /// verified/unverified threading.
    pub(crate) trait ErasedFunctionPass<'ctx, B: ModuleBrand + 'ctx> {
        /// Prefetch the pass's `Requires`, build its rung context from `token`
        /// (projected to `()` for a read-only pass, a layout loan for a
        /// mutating one), run it, and invalidate `fam` from the report — the same
        /// per-member flow the tuple pipelines use, just behind `dyn`.
        fn run_erased<'m>(
            &mut self,
            token: LayoutToken<'m, B>,
            function: FunctionView<'m, B>,
            fam: &mut FunctionAnalysisManager<'ctx, B>,
        ) -> IrResult<PreservedAnalyses>
        where
            'ctx: 'm;

        /// The pass's `NAME` (instrumentation-facing; object-safe accessor).
        fn name(&self) -> &str;

        /// The pass's `REQUIRED` flag (object-safe accessor).
        fn required(&self) -> bool;
    }

    // The SINGLE blanket impl. Coherence-trivial: `ErasedFunctionPass` is private,
    // so this can never overlap a downstream impl (there can be none). The body is
    // exactly the tuple pipeline's per-member flow, reached through the same
    // `FnMemberExec` rung seam and `run_function_member` prefetch/invalidate loop.
    impl<'ctx, B, P> ErasedFunctionPass<'ctx, B> for P
    where
        B: ModuleBrand + 'ctx,
        P: FunctionPass<B> + 'ctx,
        P::Requires: FunctionAnalysisList<'ctx, B>,
        P::Access: FnMemberExec,
        <P::Access as FnAccess>::Verdict: VerdictCarry,
        Downgrades: ProvidesToken<<P::Access as FnAccess>::Verdict>,
    {
        fn run_erased<'m>(
            &mut self,
            token: LayoutToken<'m, B>,
            function: FunctionView<'m, B>,
            fam: &mut FunctionAnalysisManager<'ctx, B>,
        ) -> IrResult<PreservedAnalyses>
        where
            'ctx: 'm,
        {
            // Project the container's single downgraded token down to THIS pass's
            // rung token: a read-only member drops it to `()`, a mutating member
            // receives the layout loan unchanged (`ProvidesToken`).
            let member_token =
                <Downgrades as ProvidesToken<<P::Access as FnAccess>::Verdict>>::member_token(
                    token,
                );
            <P::Access as FnMemberExec>::run_member::<B, P::Requires, P>(
                CrateOnly(()),
                self,
                member_token,
                function,
                fam,
            )
        }

        fn name(&self) -> &str {
            P::NAME
        }

        fn required(&self) -> bool {
            P::REQUIRED
        }
    }

    /// Object-safe erasure of a [`ModulePass`] — the module-level mirror of
    /// [`ErasedFunctionPass`], and equally coherence-trivial for the same reason
    /// (private trait, single blanket impl).
    pub(crate) trait ErasedModulePass<'ctx, B: ModuleBrand + 'ctx> {
        /// Prefetch the module `Requires`, build the rung context from `token`, run
        /// the pass, and return the report's preservation set. The container owns
        /// invalidation (mirrors `run_module_member`), so this does not invalidate.
        fn run_erased<'m>(
            &mut self,
            token: LayoutToken<'m, B>,
            module: ModuleView<'m, B>,
            mam: &mut ModuleAnalysisManager<'ctx, B>,
            fam: &mut FunctionAnalysisManager<'ctx, B>,
        ) -> IrResult<PreservedAnalyses>
        where
            'ctx: 'm;

        /// The pass's `NAME`.
        fn name(&self) -> &str;

        /// The pass's `REQUIRED` flag.
        fn required(&self) -> bool;
    }

    // The SINGLE blanket impl (module level). Coherence-trivial, private trait.
    impl<'ctx, B, P> ErasedModulePass<'ctx, B> for P
    where
        B: ModuleBrand + 'ctx,
        P: ModulePass<B> + 'ctx,
        P::Requires: ModuleAnalysisList<'ctx, B>,
        P::Access: ModMemberExec,
        <P::Access as ModAccess>::Verdict: VerdictCarry,
        Downgrades: ProvidesToken<<P::Access as ModAccess>::Verdict>,
    {
        fn run_erased<'m>(
            &mut self,
            token: LayoutToken<'m, B>,
            module: ModuleView<'m, B>,
            mam: &mut ModuleAnalysisManager<'ctx, B>,
            fam: &mut FunctionAnalysisManager<'ctx, B>,
        ) -> IrResult<PreservedAnalyses>
        where
            'ctx: 'm,
        {
            let member_token =
                <Downgrades as ProvidesToken<<P::Access as ModAccess>::Verdict>>::member_token(
                    token,
                );
            <P::Access as ModMemberExec>::run_member::<B, P::Requires, P>(
                CrateOnly(()),
                self,
                member_token,
                module,
                mam,
                fam,
            )
        }

        fn name(&self) -> &str {
            P::NAME
        }

        fn required(&self) -> bool {
            P::REQUIRED
        }
    }
}

use erased::{ErasedFunctionPass, ErasedModulePass};

/// A read-only function capability rung admissible in a
/// [`DynReadOnlyFunctionPipeline`].
///
/// Implemented for [`Inspect`] only — the mutating rungs ([`PatchBody`],
/// [`ReshapeCfg`]) deliberately have no impl, which is exactly what makes a
/// mutating pass a compile error at a read-only container's `push` (D1): a
/// read-only container's `Module<Verified>` output is guaranteed by REFUSING
/// entry to anything that could downgrade it, not by a runtime check. Sealed
/// through the [`FnAccess`] supertrait.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is a mutating function rung; a read-only Dyn pipeline accepts only `Inspect` passes",
    label = "not a read-only (`Inspect`) capability rung",
    note = "push mutating passes into `DynFunctionPipeline` (the transform container), which yields `Module<Unverified>`"
)]
pub trait ReadOnlyFn: FnMemberExec + FnAccess<Verdict = StaysVerified> {}
impl ReadOnlyFn for Inspect {}

/// A read-only module capability rung admissible in a
/// [`DynReadOnlyModulePipeline`] — the module-level mirror of [`ReadOnlyFn`].
/// Implemented for [`Inspect`] only; [`RewriteModule`] has no impl.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is a mutating module rung; a read-only Dyn pipeline accepts only `Inspect` passes",
    label = "not a read-only (`Inspect`) capability rung",
    note = "push mutating passes into `DynModulePipeline` (the transform container), which yields `Module<Unverified>`"
)]
pub trait ReadOnlyMod: ModMemberExec + ModAccess<Verdict = StaysVerified> {}
impl ReadOnlyMod for Inspect {}

// -------------------------------------------------------------------------
// Function Dyn pipelines
// -------------------------------------------------------------------------

/// Runtime-assembled **transform** function pipeline (Doctrine D3): `push` any
/// [`FunctionPass`] — read-only or mutating — in a loop, then `run` over one
/// function. Because the member list is unknown until runtime, the output is
/// unconditionally `Module<Unverified>` (the container downgrades once up front and
/// threads the shared mutation token to every member; D8). For a compile-time tuple
/// whose verdict is DERIVED, use [`function_pipeline`]; for a pipeline that provably
/// only reads, use [`DynReadOnlyFunctionPipeline`].
///
/// Internally a `Vec` of members, each a `Box<dyn ErasedFunctionPass>` over the
/// crate-private erased trait or a nested pipeline ([`Self::push_pipeline`]) —
/// the erased trait is the only place `dyn` appears for pass *dispatch*. (The unrelated
/// `Box<dyn ExactSizeIterator>` in `ModuleFunctionViews` is plain std iterator
/// type-erasure, with no bearing on pass coherence.)
pub struct DynFunctionPipeline<'ctx, B: ModuleBrand + 'ctx> {
    passes: Vec<FunctionMember<'ctx, B>>,
    /// How many pipelines deep its members nest (0 when none is a
    /// pipeline), at most [`MAX_COMPOSED_PASS_PIPELINE_NESTING`].
    nesting: usize,
    opt_none: OptNoneInstrumentation,
}

enum OptNoneInstrumentation {
    Disabled,
    Enabled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OptionalPasses {
    Run,
    Skip,
}

/// Prints the member count, not the members: an erased pipeline holds
/// `Box<dyn Erased…Pass>`, which carries no `Debug`. Hand-written also
/// because a `derive` would put a spurious `B: Debug` bound on the brand.
impl<B: ModuleBrand> core::fmt::Debug for DynFunctionPipeline<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DynFunctionPipeline")
            .field("passes", &self.passes.len())
            .finish()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DynFunctionPipeline<'ctx, B> {
    /// A new, empty transform pipeline. Add passes with [`Self::push`].
    pub fn new() -> Self {
        Self {
            passes: Vec::new(),
            nesting: 0,
            opt_none: OptNoneInstrumentation::Disabled,
        }
    }

    /// Create a function pipeline with the optimizer's optional-pass gate.
    ///
    /// Mirrors `OptNoneInstrumentation::shouldRun` in
    /// `StandardInstrumentations.cpp`. Required passes still run on
    /// `optnone` functions. Nested pipelines inherit the gate.
    pub fn with_opt_none_instrumentation() -> Self {
        Self {
            opt_none: OptNoneInstrumentation::Enabled,
            ..Self::new()
        }
    }

    /// Append a pass to the end of the pipeline. Callable in a loop, from a `match`
    /// on CLI flags, etc. — the runtime-composition property tuples cannot express.
    pub fn push<P>(&mut self, pass: P)
    where
        P: FunctionPass<B> + 'ctx,
        P::Requires: FunctionAnalysisList<'ctx, B>,
        P::Access: FnMemberExec,
        <P::Access as FnAccess>::Verdict: VerdictCarry,
        Downgrades: ProvidesToken<<P::Access as FnAccess>::Verdict>,
    {
        self.passes.push(FunctionMember::Pass(Box::new(pass)));
    }

    /// Append `nested` as one member: upstream's `FPM.addPass(NestedFPM)`, a
    /// `function(…)` element inside a function pipeline. The nested pipeline
    /// runs its members in order, each invalidating from its own report, and
    /// reports what `PassManager::run` does: the intersection of its
    /// members' reports, with every function analysis preserved, since its
    /// members did that invalidation. Its name is `function`, and it is
    /// required, as upstream's pass managers are.
    ///
    /// Refused with [`IrError::PassPipelineTooDeep`] when `nested` already
    /// nests [`MAX_COMPOSED_PASS_PIPELINE_NESTING`] pipelines deep.
    pub fn push_pipeline(&mut self, nested: DynFunctionPipeline<'ctx, B>) -> IrResult<()> {
        let nesting = nested_depth(nested.nesting)?;
        self.nesting = self.nesting.max(nesting);
        self.passes.push(FunctionMember::Pipeline(nested));
        Ok(())
    }

    /// The members as a tree: each pass by its `NAME`, each nested pipeline
    /// by its name with its own members. What upstream's
    /// `-debug-pass-manager` trace names, without running anything.
    pub fn outline(&self) -> Vec<PipelineOutline<'_>> {
        self.passes.iter().map(FunctionMember::outline).collect()
    }

    /// Number of passes queued.
    pub fn len(&self) -> usize {
        self.passes.len()
    }

    /// Whether the pipeline has no passes.
    pub fn is_empty(&self) -> bool {
        self.passes.is_empty()
    }

    /// Names of the queued passes, in push order (instrumentation-facing; the
    /// per-pass `NAME` surfaced through the erased boxes).
    pub fn pass_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.passes.iter().map(|pass| pass.name())
    }

    /// Whether any member is required (would run even when instrumentation
    /// elects to skip it — instrumentation itself is future work): a pass
    /// marked `REQUIRED`, or a nested pipeline, which is required as
    /// upstream's `PassManager::isRequired` says.
    pub fn has_required_pass(&self) -> bool {
        self.passes.iter().any(|pass| pass.required())
    }

    /// Run every pushed pass, in push order, over one function of `module`. Each
    /// member prefetches its `Requires` and invalidates `fam` from its own report
    /// before the next runs. Always returns `Module<Unverified>` (D8).
    pub fn run<F>(
        &mut self,
        module: Module<B, Verified>,
        function: F,
        analyses: &mut Analyses<'ctx, B>,
    ) -> IrResult<Module<B, Unverified>>
    where
        F: IntoFunctionId<B>,
    {
        let function = function.into_function_id();
        // Downgrade once; thread the shared `&Module<Unverified>` to every member.
        let mut unverified = module.into_pass_token();
        let id = unverified.id();
        let token = unverified.layout_token();
        let view = view_in(token.module(), function)?;
        let result = self.run_members(token, view, analyses.function_manager_mut());
        finish_function_run(result.map(|pa| (pa, unverified)), id, analyses)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Default for DynFunctionPipeline<'ctx, B> {
    fn default() -> Self {
        Self::new()
    }
}

/// Runtime-assembled **read-only** function pipeline. Its `push` is bounded to
/// [`ReadOnlyFn`] (only [`Inspect`] passes), so it cannot hold anything that would
/// downgrade the module; `run` therefore threads the ORIGINAL `Module<Verified>`
/// straight through, with no mutation and no re-verification (D8). A mutating pass
/// fails to compile at `push` — that missing impl is the type-level guarantee of
/// the verified output.
pub struct DynReadOnlyFunctionPipeline<'ctx, B: ModuleBrand + 'ctx> {
    passes: Vec<Box<dyn ErasedFunctionPass<'ctx, B> + 'ctx>>,
}

/// Prints the member count, not the members: an erased pipeline holds
/// `Box<dyn Erased…Pass>`, which carries no `Debug`. Hand-written also
/// because a `derive` would put a spurious `B: Debug` bound on the brand.
impl<B: ModuleBrand> core::fmt::Debug for DynReadOnlyFunctionPipeline<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DynReadOnlyFunctionPipeline")
            .field("passes", &self.passes.len())
            .finish()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DynReadOnlyFunctionPipeline<'ctx, B> {
    /// A new, empty read-only pipeline. Add passes with [`Self::push`].
    pub fn new() -> Self {
        Self { passes: Vec::new() }
    }

    /// Append a READ-ONLY pass. The `P::Access: ReadOnlyFn` bound admits only
    /// [`Inspect`] passes; a mutating pass fails to compile here — that is how the
    /// `Module<Verified>` output is guaranteed (nothing that could downgrade it can
    /// enter the container).
    pub fn push<P>(&mut self, pass: P)
    where
        P: FunctionPass<B> + 'ctx,
        P::Requires: FunctionAnalysisList<'ctx, B>,
        P::Access: ReadOnlyFn,
    {
        self.passes.push(Box::new(pass));
    }

    /// Number of passes queued.
    pub fn len(&self) -> usize {
        self.passes.len()
    }

    /// Whether the pipeline has no passes.
    pub fn is_empty(&self) -> bool {
        self.passes.is_empty()
    }

    /// Names of the queued passes, in push order (instrumentation-facing).
    pub fn pass_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.passes.iter().map(|pass| pass.name())
    }

    /// Whether any queued pass is marked `REQUIRED`.
    pub fn has_required_pass(&self) -> bool {
        self.passes.iter().any(|pass| pass.required())
    }

    /// Run every pushed (read-only) pass over one function, threading the original
    /// verified module straight through — no mutation, no re-verification (D8).
    pub fn run<F>(
        &mut self,
        module: Module<B, Verified>,
        function: F,
        analyses: &mut Analyses<'ctx, B>,
    ) -> IrResult<Module<B, Verified>>
    where
        F: IntoFunctionId<B>,
    {
        let function = function.into_function_id();
        // Downgrade only to satisfy the erased signature: every member is
        // `Inspect`, so `ProvidesToken` projects the token to `()` and it never
        // reaches a mutator. Nothing was mutated, so the token is re-stamped
        // `Verified` on the way out with no re-verification (D8).
        let mut unverified = module.into_pass_token();
        let mut token = unverified.layout_token();
        let view = view_in(token.module(), function)?;
        let fam = analyses.function_manager_mut();
        for pass in &mut self.passes {
            pass.run_erased(token.reborrow(), view, fam)?;
        }
        Ok(unverified.assume_verified())
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Default for DynReadOnlyFunctionPipeline<'ctx, B> {
    fn default() -> Self {
        Self::new()
    }
}

// -------------------------------------------------------------------------
// Module Dyn pipelines
// -------------------------------------------------------------------------

/// Runtime-assembled **transform** module pipeline — the module-level mirror of
/// [`DynFunctionPipeline`]. `push` any [`ModulePass`], `run` over the whole module;
/// always yields `Module<Unverified>` (D8). Invalidates both managers after each
/// member (mirrors [`ModulePassList`]).
pub struct DynModulePipeline<'ctx, B: ModuleBrand + 'ctx> {
    passes: Vec<ModuleMember<'ctx, B>>,
    /// How many pipelines deep its members nest, counting a function
    /// adaptor as one (0 when none is a pipeline), at most
    /// [`MAX_COMPOSED_PASS_PIPELINE_NESTING`].
    nesting: usize,
}

/// Prints the member count, not the members: an erased pipeline holds
/// `Box<dyn Erased…Pass>`, which carries no `Debug`. Hand-written also
/// because a `derive` would put a spurious `B: Debug` bound on the brand.
impl<B: ModuleBrand> core::fmt::Debug for DynModulePipeline<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DynModulePipeline")
            .field("passes", &self.passes.len())
            .finish()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DynModulePipeline<'ctx, B> {
    /// A new, empty transform module pipeline. Add passes with [`Self::push`].
    pub fn new() -> Self {
        Self {
            passes: Vec::new(),
            nesting: 0,
        }
    }

    /// Append a pass to the end of the pipeline (usable in a loop).
    pub fn push<P>(&mut self, pass: P)
    where
        P: ModulePass<B> + 'ctx,
        P::Requires: ModuleAnalysisList<'ctx, B>,
        P::Access: ModMemberExec,
        <P::Access as ModAccess>::Verdict: VerdictCarry,
        Downgrades: ProvidesToken<<P::Access as ModAccess>::Verdict>,
    {
        self.passes.push(ModuleMember::Pass(Box::new(pass)));
    }

    /// Append `nested` as one member: upstream's `MPM.addPass(NestedMPM)`, a
    /// `module(…)` element. The nested pipeline runs its members in order,
    /// invalidating both managers from each member's report, and reports what
    /// `PassManager::run` does: the intersection of its members' reports, with
    /// every module analysis preserved, since its members did that
    /// invalidation. Its name is `module`, and it is required, as upstream's
    /// pass managers are.
    ///
    /// Refused with [`IrError::PassPipelineTooDeep`] when `nested` already
    /// nests [`MAX_COMPOSED_PASS_PIPELINE_NESTING`] pipelines deep.
    pub fn push_pipeline(&mut self, nested: DynModulePipeline<'ctx, B>) -> IrResult<()> {
        let nesting = nested_depth(nested.nesting)?;
        self.nesting = self.nesting.max(nesting);
        self.passes.push(ModuleMember::Pipeline(nested));
        Ok(())
    }

    /// The members as a tree: each pass by its `NAME`, each nested pipeline
    /// or function adaptor by its name with its own members. What upstream's
    /// `-debug-pass-manager` trace names, without running anything.
    pub fn outline(&self) -> Vec<PipelineOutline<'_>> {
        self.passes.iter().map(ModuleMember::outline).collect()
    }

    /// Append `pipeline` run over every function definition: upstream's
    /// `createModuleToFunctionPassAdaptor` (`ModuleToFunctionPassAdaptor::run`,
    /// PassManager.cpp), a `function(…)` element of a module pipeline.
    /// Declarations are skipped, each function's analyses are invalidated as
    /// `invalidation` says, and the adaptor reports the intersection of the
    /// functions' reports with every function analysis and the
    /// function-analysis proxy preserved. Its name is `function`, or
    /// `function<eager-inv>` when invalidation is eager, and it is required,
    /// as upstream's adaptor is.
    ///
    /// Refused with [`IrError::PassPipelineTooDeep`] when `pipeline` already
    /// nests [`MAX_COMPOSED_PASS_PIPELINE_NESTING`] pipelines deep.
    pub fn push_function_pipeline(
        &mut self,
        pipeline: DynFunctionPipeline<'ctx, B>,
        invalidation: FunctionAdaptorInvalidation,
    ) -> IrResult<()> {
        let nesting = nested_depth(pipeline.nesting)?;
        self.nesting = self.nesting.max(nesting);
        self.passes.push(ModuleMember::FunctionAdaptor {
            pipeline,
            invalidation,
        });
        Ok(())
    }

    /// Number of passes queued.
    pub fn len(&self) -> usize {
        self.passes.len()
    }

    /// Whether the pipeline has no passes.
    pub fn is_empty(&self) -> bool {
        self.passes.is_empty()
    }

    /// Names of the queued passes, in push order (instrumentation-facing).
    pub fn pass_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.passes.iter().map(|pass| pass.name())
    }

    /// Whether any member is required: a pass marked `REQUIRED`, or a nested
    /// pipeline or function adaptor, which are required as upstream's
    /// `PassManager::isRequired` and `ModuleToFunctionPassAdaptor::isRequired`
    /// say. So a textual pipeline that names any function pass, which
    /// resolves through an adaptor, has a required member.
    pub fn has_required_pass(&self) -> bool {
        self.passes.iter().any(|pass| pass.required())
    }

    /// Run every pushed pass over the whole module, in push order, invalidating
    /// both managers from each member's report before the next runs. Always returns
    /// `Module<Unverified>` (D8).
    pub fn run(
        &mut self,
        module: Module<B, Verified>,
        analyses: &mut Analyses<'ctx, B>,
    ) -> IrResult<Module<B, Unverified>> {
        let mut unverified = module.into_pass_token();
        let token = unverified.layout_token();
        let view = token.module().as_view();
        let (mam, fam) = analyses.managers_mut();
        // Each member's report invalidates both managers; the pipeline's
        // report has no caller to hand it to.
        self.run_members(token, view, mam, fam)?;
        Ok(unverified)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Default for DynModulePipeline<'ctx, B> {
    fn default() -> Self {
        Self::new()
    }
}

/// Runtime-assembled **read-only** module pipeline — the module-level mirror of
/// [`DynReadOnlyFunctionPipeline`]. `push` is bounded to [`ReadOnlyMod`] (only
/// [`Inspect`] passes), and `run` threads the original `Module<Verified>` through
/// untouched (D8).
pub struct DynReadOnlyModulePipeline<'ctx, B: ModuleBrand + 'ctx> {
    passes: Vec<Box<dyn ErasedModulePass<'ctx, B> + 'ctx>>,
}

/// Prints the member count, not the members: an erased pipeline holds
/// `Box<dyn Erased…Pass>`, which carries no `Debug`. Hand-written also
/// because a `derive` would put a spurious `B: Debug` bound on the brand.
impl<B: ModuleBrand> core::fmt::Debug for DynReadOnlyModulePipeline<'_, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DynReadOnlyModulePipeline")
            .field("passes", &self.passes.len())
            .finish()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DynReadOnlyModulePipeline<'ctx, B> {
    /// A new, empty read-only module pipeline. Add passes with [`Self::push`].
    pub fn new() -> Self {
        Self { passes: Vec::new() }
    }

    /// Append a READ-ONLY module pass. The `P::Access: ReadOnlyMod` bound admits
    /// only [`Inspect`] passes; a mutating pass fails to compile here.
    pub fn push<P>(&mut self, pass: P)
    where
        P: ModulePass<B> + 'ctx,
        P::Requires: ModuleAnalysisList<'ctx, B>,
        P::Access: ReadOnlyMod,
    {
        self.passes.push(Box::new(pass));
    }

    /// Number of passes queued.
    pub fn len(&self) -> usize {
        self.passes.len()
    }

    /// Whether the pipeline has no passes.
    pub fn is_empty(&self) -> bool {
        self.passes.is_empty()
    }

    /// Names of the queued passes, in push order (instrumentation-facing).
    pub fn pass_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.passes.iter().map(|pass| pass.name())
    }

    /// Whether any queued pass is marked `REQUIRED`.
    pub fn has_required_pass(&self) -> bool {
        self.passes.iter().any(|pass| pass.required())
    }

    /// Run every pushed (read-only) pass over the whole module, threading the
    /// original verified module through untouched — no mutation, no
    /// re-verification (D8).
    pub fn run(
        &mut self,
        module: Module<B, Verified>,
        analyses: &mut Analyses<'ctx, B>,
    ) -> IrResult<Module<B, Verified>> {
        // Downgrade only to satisfy the erased signature; every member is
        // `Inspect`, so the token projects to `()` and never reaches a mutator.
        // Nothing was mutated, so the token is re-stamped `Verified` on the way
        // out with no re-verification (D8).
        let mut unverified = module.into_pass_token();
        let mut token = unverified.layout_token();
        let view = token.module().as_view();
        let (mam, fam) = analyses.managers_mut();
        for pass in &mut self.passes {
            pass.run_erased(token.reborrow(), view, mam, fam)?;
        }
        Ok(unverified.assume_verified())
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Default for DynReadOnlyModulePipeline<'ctx, B> {
    fn default() -> Self {
        Self::new()
    }
}

// -------------------------------------------------------------------------
// Nested pipelines and the module-to-function adaptor
// -------------------------------------------------------------------------

/// How a module-to-function adaptor invalidates a function's analyses once
/// its pipeline has run over it: the `eager-inv` parameter of upstream's
/// `function<…>` adaptor (`ModuleToFunctionPassAdaptor::EagerlyInvalidate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FunctionAdaptorInvalidation {
    /// Drop what the function pipeline's report does not preserve: upstream's
    /// default, `FAM.invalidate(F, PassPA)`.
    FromReport,
    /// Drop every analysis of the function: `function<eager-inv>`,
    /// `FAM.invalidate(F, PreservedAnalyses::none())`.
    Eager,
}

/// The shape of a [`DynModulePipeline`] or [`DynFunctionPipeline`], member by
/// member ([`DynModulePipeline::outline`], [`DynFunctionPipeline::outline`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PipelineOutline<'a> {
    /// A pass, by its `NAME`.
    Pass(&'a str),
    /// A nested pipeline (`module`, `function`) or a function adaptor
    /// (`function`, `function<eager-inv>`), with its members in run order.
    Pipeline {
        /// The pipeline's or adaptor's name.
        name: &'a str,
        /// Its members.
        members: Vec<PipelineOutline<'a>>,
    },
}

/// The nesting of a pipeline that holds one nested `depth` deep, or the
/// refusal when that passes [`MAX_COMPOSED_PASS_PIPELINE_NESTING`].
fn nested_depth(depth: usize) -> IrResult<usize> {
    if depth >= MAX_COMPOSED_PASS_PIPELINE_NESTING {
        return Err(IrError::PassPipelineTooDeep {
            bound: PipelineNestingBound::Composed,
        });
    }
    Ok(depth + 1)
}

/// One member of a [`DynFunctionPipeline`]: a boxed pass, or a nested
/// function pipeline. The nested pipeline is a variant, not another
/// implementor of the erased trait, so the erased trait keeps its single
/// blanket impl.
enum FunctionMember<'ctx, B: ModuleBrand + 'ctx> {
    /// A pass, behind the erased trait.
    Pass(Box<dyn ErasedFunctionPass<'ctx, B> + 'ctx>),
    /// A nested function pipeline: upstream's `PassManager<Function>` added
    /// to another as a pass.
    Pipeline(DynFunctionPipeline<'ctx, B>),
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionMember<'ctx, B> {
    fn run<'m>(
        &mut self,
        token: LayoutToken<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
        optional_passes: OptionalPasses,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        match self {
            Self::Pass(pass) => pass.run_erased(token, function, fam),
            Self::Pipeline(pipeline) => {
                pipeline.run_members_with_optional_gate(token, function, fam, optional_passes)
            }
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Pass(pass) => pass.name(),
            Self::Pipeline(_) => "function",
        }
    }

    fn required(&self) -> bool {
        match self {
            Self::Pass(pass) => pass.required(),
            // `PassManager::isRequired`: a pass manager always runs.
            Self::Pipeline(_) => true,
        }
    }

    fn outline(&self) -> PipelineOutline<'_> {
        match self {
            Self::Pass(pass) => PipelineOutline::Pass(pass.name()),
            Self::Pipeline(pipeline) => PipelineOutline::Pipeline {
                name: self.name(),
                members: pipeline.outline(),
            },
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DynFunctionPipeline<'ctx, B> {
    /// Run the pipeline without a gate inherited from an outer pipeline.
    fn run_members<'m>(
        &mut self,
        token: LayoutToken<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        self.run_members_with_optional_gate(token, function, fam, OptionalPasses::Run)
    }

    /// Mirrors `PassManager<Function>::run` (PassManagerImpl.h): run members
    /// in order and intersect their preservation reports. The member driver
    /// handles invalidation and callbacks for passes that run.
    fn run_members_with_optional_gate<'m>(
        &mut self,
        mut token: LayoutToken<'m, B>,
        function: FunctionView<'m, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
        inherited: OptionalPasses,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        let optional_passes = match (&self.opt_none, inherited) {
            (_, OptionalPasses::Skip) => OptionalPasses::Skip,
            (OptNoneInstrumentation::Enabled, OptionalPasses::Run)
                if function
                    .as_function()
                    .has_fn_attribute(AttrKind::OptimizeNone) =>
            {
                OptionalPasses::Skip
            }
            (
                OptNoneInstrumentation::Enabled | OptNoneInstrumentation::Disabled,
                OptionalPasses::Run,
            ) => OptionalPasses::Run,
        };
        let mut preserved = PreservedAnalyses::all();
        for member in &mut self.passes {
            if optional_passes == OptionalPasses::Skip && !member.required() {
                continue;
            }
            preserved.intersect(member.run(token.reborrow(), function, fam, optional_passes)?);
        }
        preserved.preserve_set::<AllAnalysesOnFunction>();
        Ok(preserved)
    }
}

/// One member of a [`DynModulePipeline`]: a boxed pass, a nested module
/// pipeline, or a function pipeline run over every function. Variants, not
/// implementors of the erased trait, for the reason [`FunctionMember`] gives.
enum ModuleMember<'ctx, B: ModuleBrand + 'ctx> {
    /// A pass, behind the erased trait.
    Pass(Box<dyn ErasedModulePass<'ctx, B> + 'ctx>),
    /// A nested module pipeline: upstream's `PassManager<Module>` added to
    /// another as a pass.
    Pipeline(DynModulePipeline<'ctx, B>),
    /// Upstream's `ModuleToFunctionPassAdaptor` over a function pipeline.
    FunctionAdaptor {
        pipeline: DynFunctionPipeline<'ctx, B>,
        invalidation: FunctionAdaptorInvalidation,
    },
}

impl<'ctx, B: ModuleBrand + 'ctx> ModuleMember<'ctx, B> {
    fn run<'m>(
        &mut self,
        token: LayoutToken<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        match self {
            Self::Pass(pass) => pass.run_erased(token, module, mam, fam),
            Self::Pipeline(pipeline) => pipeline.run_members(token, module, mam, fam),
            Self::FunctionAdaptor {
                pipeline,
                invalidation,
            } => {
                let outcome = run_function_adaptor(pipeline, *invalidation, token, module, fam);
                finish_module_member(module, outcome, mam, fam)
            }
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Pass(pass) => pass.name(),
            Self::Pipeline(_) => "module",
            Self::FunctionAdaptor {
                invalidation: FunctionAdaptorInvalidation::FromReport,
                ..
            } => "function",
            Self::FunctionAdaptor {
                invalidation: FunctionAdaptorInvalidation::Eager,
                ..
            } => "function<eager-inv>",
        }
    }

    fn required(&self) -> bool {
        match self {
            Self::Pass(pass) => pass.required(),
            // `PassManager::isRequired` and
            // `ModuleToFunctionPassAdaptor::isRequired`: both always run.
            Self::Pipeline(_) | Self::FunctionAdaptor { .. } => true,
        }
    }

    fn outline(&self) -> PipelineOutline<'_> {
        match self {
            Self::Pass(pass) => PipelineOutline::Pass(pass.name()),
            Self::Pipeline(pipeline) => PipelineOutline::Pipeline {
                name: self.name(),
                members: pipeline.outline(),
            },
            Self::FunctionAdaptor { pipeline, .. } => PipelineOutline::Pipeline {
                name: self.name(),
                members: pipeline.outline(),
            },
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DynModulePipeline<'ctx, B> {
    /// Mirrors `PassManager<Module>::run` (PassManagerImpl.h), less the
    /// instrumentation callbacks: each member in order, invalidating both
    /// managers from its report, and a report that intersects theirs and
    /// preserves every module analysis, since that invalidation is done.
    fn run_members<'m>(
        &mut self,
        mut token: LayoutToken<'m, B>,
        module: ModuleView<'m, B>,
        mam: &mut ModuleAnalysisManager<'ctx, B>,
        fam: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>
    where
        'ctx: 'm,
    {
        let mut preserved = PreservedAnalyses::all();
        for member in &mut self.passes {
            let pa = member.run(token.reborrow(), module, mam, fam)?;
            preserved.intersect(pa);
        }
        preserved.preserve_set::<AllAnalysesOnModule>();
        Ok(preserved)
    }
}

/// Mirrors `ModuleToFunctionPassAdaptor::run` (PassManager.cpp), whose pass
/// is the function pass manager, less the instrumentation callbacks, which
/// llvmkit does not fire yet.
fn run_function_adaptor<'m, 'ctx, B: ModuleBrand + 'ctx>(
    pipeline: &mut DynFunctionPipeline<'ctx, B>,
    invalidation: FunctionAdaptorInvalidation,
    mut token: LayoutToken<'m, B>,
    module: ModuleView<'m, B>,
    fam: &mut FunctionAnalysisManager<'ctx, B>,
) -> IrResult<PreservedAnalyses>
where
    'ctx: 'm,
{
    for_each_definition(module, fam, invalidation, |function, fam| {
        pipeline.run_members(token.reborrow(), function, fam)
    })
}

/// The loop of `ModuleToFunctionPassAdaptor::run` (PassManager.cpp), less
/// the instrumentation callbacks, shared by the erased adaptor
/// ([`DynModulePipeline::push_function_pipeline`]) and the typed one
/// ([`ForEachFunction`]): `run` over each definition in module order, each
/// function's analyses invalidated as `invalidation` says, and the
/// intersection of the reports, with every function analysis and the
/// function-analysis proxy preserved.
fn for_each_definition<'m, 'ctx, B: ModuleBrand + 'ctx>(
    module: ModuleView<'m, B>,
    fam: &mut FunctionAnalysisManager<'ctx, B>,
    invalidation: FunctionAdaptorInvalidation,
    mut run: impl FnMut(
        FunctionView<'m, B>,
        &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<PreservedAnalyses>,
) -> IrResult<PreservedAnalyses>
where
    'ctx: 'm,
{
    let mut preserved = PreservedAnalyses::all();
    for function in module.functions()? {
        // `F.isDeclaration()`: only a definition has a body to run over.
        if function.entry_block().is_none() {
            continue;
        }
        let pass_pa = run(function, fam)?;
        // A function pass cannot have invalidated another function's
        // analyses, so this function's are invalidated here directly.
        match invalidation {
            FunctionAdaptorInvalidation::FromReport => fam.invalidate(function, &pass_pa)?,
            FunctionAdaptorInvalidation::Eager => {
                fam.invalidate(function, &PreservedAnalyses::none())?;
            }
        }
        // Intersect, so module analyses are invalidated once the adaptor
        // completes.
        preserved.intersect(pass_pa);
    }
    // The function passes added or removed no function, and every function's
    // analyses were invalidated above.
    preserved.preserve_set::<AllAnalysesOnFunction>();
    preserved.preserve::<FunctionAnalysisManagerModuleProxy>();
    Ok(preserved)
}
