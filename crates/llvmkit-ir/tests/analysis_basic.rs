//! Minimal new-pass-manager analysis substrate coverage.
//!
//! Every test cites its upstream source per Doctrine D11.

use std::any::type_name;
use std::cell::Cell;
use std::rc::Rc;

use llvmkit_ir::pass_manager::analysis_manager::{
    AnalysisKeyId, AnalysisSetKeyId, FunctionAnalysisInvalidator,
    FunctionAnalysisManagerModuleProxy, ModuleAnalysisInvalidator,
};
use llvmkit_ir::{
    AllAnalysesOnFunction, AllAnalysesOnModule, CfgAnalyses, DominatorTreeAnalysis,
    FunctionAnalysis, FunctionAnalysisManager, FunctionAnalysisQueries, FunctionAnalysisResult,
    FunctionView, IrBuilder, IrError, IrResult, Linkage, Module, ModuleAnalysis,
    ModuleAnalysisManager, ModuleAnalysisQueries, ModuleAnalysisResult, ModuleBrand, ModuleView,
    PreservedAnalyses, Value,
};
use llvmkit_ir::{DynBrand, Unverified};

#[derive(Clone)]
struct CountFunctionAnalysis {
    runs: Rc<Cell<u32>>,
}

#[derive(Debug)]
struct CountFunctionResult {
    instructions: usize,
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysis<'ctx, B> for CountFunctionAnalysis {
    type Result = CountFunctionResult;

    fn run<'v>(
        &self,
        function: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        self.runs.set(self.runs.get() + 1);
        let instructions = function
            .basic_blocks()
            .expect("coherent function body")
            .map(|bb| bb.instruction_count())
            .sum::<IrResult<usize>>()?;
        Ok(CountFunctionResult { instructions })
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysisResult<'ctx, B> for CountFunctionResult {
    fn invalidate<'v>(
        &mut self,
        _function: FunctionView<'v, B>,
        pa: &PreservedAnalyses,
        _inv: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        let checker = pa.checker::<CountFunctionAnalysis>();
        Ok(!(checker.preserved() || checker.preserved_set::<AllAnalysesOnFunction>()))
    }
}

#[derive(Clone)]
struct CountModuleAnalysis {
    runs: Rc<Cell<u32>>,
}

#[derive(Debug)]
struct CountModuleResult {
    functions: usize,
}

impl<'ctx, B: ModuleBrand + 'ctx> ModuleAnalysis<'ctx, B> for CountModuleAnalysis {
    type Result = CountModuleResult;

    fn run<'v>(
        &self,
        module: ModuleView<'v, B>,
        _: ModuleAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        self.runs.set(self.runs.get() + 1);
        Ok(CountModuleResult {
            functions: module.functions()?.len(),
        })
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> ModuleAnalysisResult<'ctx, B> for CountModuleResult {
    fn invalidate<'v>(
        &mut self,
        _module: ModuleView<'v, B>,
        pa: &PreservedAnalyses,
        _inv: &mut ModuleAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        let checker = pa.checker::<CountModuleAnalysis>();
        Ok(!(checker.preserved() || checker.preserved_set::<AllAnalysesOnModule>()))
    }
}

#[derive(Clone, Copy)]
struct DependsOnMissingFunctionAnalysis;

#[derive(Debug)]
struct DependsOnMissingFunctionResult;

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysis<'ctx, B> for DependsOnMissingFunctionAnalysis {
    type Result = DependsOnMissingFunctionResult;

    fn run<'v>(
        &self,
        _function: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(DependsOnMissingFunctionResult)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysisResult<'ctx, B>
    for DependsOnMissingFunctionResult
{
    fn invalidate<'v>(
        &mut self,
        _function: FunctionView<'v, B>,
        _pa: &PreservedAnalyses,
        inv: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        inv.invalidate::<CountFunctionAnalysis>()
    }
}

/// A function analysis whose result keeps the default `invalidate` hook,
/// which asks to be dropped whenever it is consulted.
#[derive(Clone, Copy)]
struct AlwaysStaleFunctionAnalysis;

#[derive(Debug)]
struct AlwaysStaleFunctionResult;

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysis<'ctx, B> for AlwaysStaleFunctionAnalysis {
    type Result = AlwaysStaleFunctionResult;

    fn run<'v>(
        &self,
        _function: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(AlwaysStaleFunctionResult)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysisResult<'ctx, B> for AlwaysStaleFunctionResult {
    fn invalidate<'v>(
        &mut self,
        _function: FunctionView<'v, B>,
        _pa: &PreservedAnalyses,
        _inv: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        Ok(true)
    }
}

/// The module-level twin of [`AlwaysStaleFunctionAnalysis`].
#[derive(Clone, Copy)]
struct AlwaysStaleModuleAnalysis;

#[derive(Debug)]
struct AlwaysStaleModuleResult;

impl<'ctx, B: ModuleBrand + 'ctx> ModuleAnalysis<'ctx, B> for AlwaysStaleModuleAnalysis {
    type Result = AlwaysStaleModuleResult;

    fn run<'v>(
        &self,
        _module: ModuleView<'v, B>,
        _: ModuleAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(AlwaysStaleModuleResult)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> ModuleAnalysisResult<'ctx, B> for AlwaysStaleModuleResult {
    fn invalidate<'v>(
        &mut self,
        _module: ModuleView<'v, B>,
        _pa: &PreservedAnalyses,
        _inv: &mut ModuleAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        Ok(true)
    }
}

/// A function analysis whose result keeps the default `invalidate` hook.
#[derive(Clone, Copy)]
struct DefaultHookFunctionAnalysis;

#[derive(Debug)]
struct DefaultHookFunctionResult;

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysis<'ctx, B> for DefaultHookFunctionAnalysis {
    type Result = DefaultHookFunctionResult;

    fn run<'v>(
        &self,
        _function: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(DefaultHookFunctionResult)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysisResult<'ctx, B> for DefaultHookFunctionResult {}

/// The module-level twin of [`DefaultHookFunctionAnalysis`].
#[derive(Clone, Copy)]
struct DefaultHookModuleAnalysis;

#[derive(Debug)]
struct DefaultHookModuleResult;

impl<'ctx, B: ModuleBrand + 'ctx> ModuleAnalysis<'ctx, B> for DefaultHookModuleAnalysis {
    type Result = DefaultHookModuleResult;

    fn run<'v>(
        &self,
        _module: ModuleView<'v, B>,
        _: ModuleAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(DefaultHookModuleResult)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> ModuleAnalysisResult<'ctx, B> for DefaultHookModuleResult {}

/// A function analysis whose result depends on `D`'s: its hook answers
/// whatever the invalidator says of `D`.
struct DependsOn<D> {
    _dependency: core::marker::PhantomData<fn() -> D>,
}

impl<D> Clone for DependsOn<D> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl<D> DependsOn<D> {
    fn new() -> Self {
        Self {
            _dependency: core::marker::PhantomData,
        }
    }
}

#[derive(Debug)]
struct DependsOnResult<D> {
    _dependency: core::marker::PhantomData<fn() -> D>,
}

impl<'ctx, B, D> FunctionAnalysis<'ctx, B> for DependsOn<D>
where
    B: ModuleBrand + 'ctx,
    D: FunctionAnalysis<'ctx, B>,
{
    type Result = DependsOnResult<D>;

    fn run<'v>(
        &self,
        _function: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(DependsOnResult {
            _dependency: core::marker::PhantomData,
        })
    }
}

impl<'ctx, B, D> FunctionAnalysisResult<'ctx, B> for DependsOnResult<D>
where
    B: ModuleBrand + 'ctx,
    D: FunctionAnalysis<'ctx, B>,
{
    fn invalidate<'v>(
        &mut self,
        _function: FunctionView<'v, B>,
        _pa: &PreservedAnalyses,
        inv: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        inv.invalidate::<D>()
    }
}

/// A function analysis whose result counts how often its hook is asked.
#[derive(Clone)]
struct CountedHookAnalysis {
    hooks: Rc<Cell<u32>>,
}

#[derive(Debug)]
struct CountedHookResult {
    hooks: Rc<Cell<u32>>,
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysis<'ctx, B> for CountedHookAnalysis {
    type Result = CountedHookResult;

    fn run<'v>(
        &self,
        _function: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(CountedHookResult {
            hooks: Rc::clone(&self.hooks),
        })
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysisResult<'ctx, B> for CountedHookResult {
    fn invalidate<'v>(
        &mut self,
        _function: FunctionView<'v, B>,
        _pa: &PreservedAnalyses,
        inv: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        self.hooks.set(self.hooks.get() + 1);
        Ok(!inv.consulted_result_preserved())
    }
}

/// One half of a dependency cycle: its result asks [`CycleB`]'s.
#[derive(Clone, Copy)]
struct CycleA;
/// The other half: its result asks [`CycleA`]'s.
#[derive(Clone, Copy)]
struct CycleB;
#[derive(Debug)]
struct CycleAResult;
#[derive(Debug)]
struct CycleBResult;

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysis<'ctx, B> for CycleA {
    type Result = CycleAResult;

    fn run<'v>(
        &self,
        _function: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(CycleAResult)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysis<'ctx, B> for CycleB {
    type Result = CycleBResult;

    fn run<'v>(
        &self,
        _function: FunctionView<'v, B>,
        _: FunctionAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'v,
    {
        Ok(CycleBResult)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysisResult<'ctx, B> for CycleAResult {
    fn invalidate<'v>(
        &mut self,
        _function: FunctionView<'v, B>,
        _pa: &PreservedAnalyses,
        inv: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        inv.invalidate::<CycleB>()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FunctionAnalysisResult<'ctx, B> for CycleBResult {
    fn invalidate<'v>(
        &mut self,
        _function: FunctionView<'v, B>,
        _pa: &PreservedAnalyses,
        inv: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'v,
    {
        inv.invalidate::<CycleA>()
    }
}

/// The shared fixture is a helper, not a `#[test]` body: the harness runs
/// tests in parallel, so a `module_new!` brand minted here would be claimed by
/// several threads at once. [`DynBrand`] is registry-exempt and admits any
/// number of live modules, which is exactly what a reusable fixture needs.
fn with_sample_module<R, F>(run: F) -> Result<R, IrError>
where
    F: FnOnce(Module<DynBrand, Unverified>) -> Result<R, IrError>,
{
    let mut module = Module::dynamic("analysis")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?
        .as_function();
    let g = key
        .globals()
        .add_typed_function::<(), (), _>("g", Linkage::External)?
        .as_function();
    let h = key
        .globals()
        .add_typed_function::<(), (), _>("h", Linkage::External)?
        .as_function();

    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<()>(&mut key).try_position_at_end(entry)?;
    b.call_dyn(g, Vec::<Value<'_, _>>::new(), "")?;
    b.call_dyn(h, Vec::<Value<'_, _>>::new(), "")?;
    b.ret_void()?;

    for function in [g, h] {
        let entry = m.resolve(function)?.append_basic_block(&mut key, "entry")?;
        IrBuilder::new_for::<()>(&mut key)
            .try_position_at_end(entry)?
            .ret_void()?;
    }
    run(module)
}

/// `llvmkit-specific subset`: ports the API-supported assertions from
/// `unittests/IR/PassManagerTest.cpp` `PreservedAnalysesTest` Basic,
/// Preserve, PreserveSets, Intersect, Abandon, and explicit-ID coverage.
#[test]
fn preserved_analyses_checker_behavior() {
    let default = PreservedAnalyses::default();
    assert!(!default.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !default
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!default.checker::<CountModuleAnalysis>().preserved());
    assert!(
        !default
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    let none = PreservedAnalyses::none();
    assert!(!none.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !none
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );

    let all = PreservedAnalyses::all();
    assert!(all.are_all_preserved());
    assert!(all.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        none.checker::<CountFunctionAnalysis>()
            .preserved_when_stateless()
    );
    assert!(
        all.checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );

    let function_set = PreservedAnalyses::all_in_set::<AllAnalysesOnFunction>();
    assert!(!function_set.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        function_set
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(
        !function_set
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    let cfg_set = PreservedAnalyses::all_in_set::<CfgAnalyses>();
    assert!(!cfg_set.checker::<DominatorTreeAnalysis>().preserved());
    assert!(
        cfg_set
            .checker::<DominatorTreeAnalysis>()
            .preserved_set::<CfgAnalyses>()
    );
    assert!(cfg_set.all_analyses_in_set_preserved::<CfgAnalyses>());

    let mut specific = PreservedAnalyses::none();
    specific.preserve::<CountFunctionAnalysis>();
    assert!(specific.checker::<CountFunctionAnalysis>().preserved());
    assert!(!specific.checker::<CountModuleAnalysis>().preserved());
    specific.preserve::<CountModuleAnalysis>();
    assert!(specific.checker::<CountFunctionAnalysis>().preserved());
    assert!(specific.checker::<CountModuleAnalysis>().preserved());
    specific.preserve::<CountFunctionAnalysis>();
    assert!(specific.checker::<CountFunctionAnalysis>().preserved());
    assert!(specific.checker::<CountModuleAnalysis>().preserved());

    let mut sets = PreservedAnalyses::none();
    sets.preserve_set::<AllAnalysesOnFunction>();
    assert!(
        sets.checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(
        !sets
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );
    sets.preserve_set::<AllAnalysesOnModule>();
    assert!(
        sets.checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(
        sets.checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );
    sets.preserve::<CountFunctionAnalysis>();
    assert!(
        sets.checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(
        sets.checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );
    sets.preserve_set::<AllAnalysesOnModule>();
    assert!(
        sets.checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(
        sets.checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    let mut pa1 = PreservedAnalyses::none();
    pa1.preserve::<CountFunctionAnalysis>();
    pa1.preserve_set::<AllAnalysesOnModule>();
    let mut pa2 = PreservedAnalyses::none();
    pa2.preserve::<CountFunctionAnalysis>();
    pa2.preserve_set::<AllAnalysesOnFunction>();
    pa2.preserve::<CountModuleAnalysis>();
    pa2.preserve_set::<AllAnalysesOnModule>();
    let mut pa3 = PreservedAnalyses::none();
    pa3.preserve::<CountModuleAnalysis>();
    pa3.preserve_set::<AllAnalysesOnFunction>();

    let mut intersection = pa1.clone();
    intersection.intersect(pa1.clone());
    assert!(intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    intersection.intersect(PreservedAnalyses::all());
    assert!(intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    intersection.intersect(pa2.clone());
    assert!(intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    intersection = pa2.clone();
    intersection.intersect(pa1.clone());
    assert!(intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    intersection.intersect(PreservedAnalyses::none());
    assert!(!intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    intersection = pa1.clone();
    intersection.intersect(pa3);
    assert!(!intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    intersection = pa1.clone();
    intersection.intersect(pa2.clone());
    assert!(intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    intersection.intersect(PreservedAnalyses::all());
    assert!(intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    intersection = PreservedAnalyses::all();
    intersection.intersect(pa1);
    assert!(intersection.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !intersection
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(!intersection.checker::<CountModuleAnalysis>().preserved());
    assert!(
        intersection
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );

    let mut abandoned = PreservedAnalyses::none();
    abandoned.preserve::<CountFunctionAnalysis>();
    abandoned.abandon::<CountFunctionAnalysis>();
    assert!(!abandoned.checker::<CountFunctionAnalysis>().preserved());
    assert!(
        !abandoned
            .checker::<CountFunctionAnalysis>()
            .preserved_when_stateless()
    );
    abandoned.abandon::<CountFunctionAnalysis>();
    assert!(!abandoned.checker::<CountFunctionAnalysis>().preserved());
    abandoned.abandon::<CountModuleAnalysis>();
    assert!(!abandoned.checker::<CountModuleAnalysis>().preserved());
    abandoned.preserve_set::<AllAnalysesOnFunction>();
    abandoned.preserve_set::<AllAnalysesOnModule>();
    assert!(
        !abandoned
            .checker::<CountFunctionAnalysis>()
            .preserved_set::<AllAnalysesOnFunction>()
    );
    assert!(
        !abandoned
            .checker::<CountModuleAnalysis>()
            .preserved_set::<AllAnalysesOnModule>()
    );
    assert!(!abandoned.all_analyses_in_set_preserved::<AllAnalysesOnFunction>());
}

/// Mirrors `llvm/include/llvm/IR/Analysis.h::PreservedAnalyses` explicit-key
/// APIs and abandoned-ID precedence.
#[test]
fn preserved_analyses_explicit_keys_intersect_and_abandon() {
    let key1 = AnalysisKeyId::new(1);
    let key2 = AnalysisKeyId::new(2);
    let set1 = AnalysisSetKeyId::new(10);
    let set2 = AnalysisSetKeyId::new(20);

    let mut keyed = PreservedAnalyses::all_in_set_key(set1);
    assert!(!keyed.checker_for_key(key1).preserved());
    assert!(keyed.checker_for_key(key1).preserved_set_key(set1));
    let none = PreservedAnalyses::none();
    assert!(none.checker_for_key(key1).preserved_when_stateless());

    assert!(keyed.all_analyses_in_set_key_preserved(set1));
    assert!(keyed.checker_for_key(key1).preserved_when_stateless());

    keyed.preserve_key(key1);
    assert!(keyed.checker_for_key(key1).preserved());
    keyed.preserve_set_key(set2);
    assert!(keyed.checker_for_key(key1).preserved_set_key(set2));

    keyed.abandon_key(key1);
    assert!(!keyed.checker_for_key(key1).preserved());
    assert!(!keyed.checker_for_key(key1).preserved_set_key(set1));
    assert!(!keyed.checker_for_key(key1).preserved_set_key(set2));
    assert!(!keyed.checker_for_key(key1).preserved_when_stateless());
    assert!(!keyed.all_analyses_in_set_key_preserved(set1));

    keyed.preserve_key(key1);
    assert!(keyed.checker_for_key(key1).preserved());

    let mut all = PreservedAnalyses::all();
    assert!(all.are_all_preserved());
    all.abandon_key(key1);
    assert!(!all.are_all_preserved());
    assert!(!all.checker_for_key(key1).preserved());
    assert!(all.checker_for_key(key2).preserved());
    assert!(!all.all_analyses_in_set_key_preserved(set1));

    let mut left = PreservedAnalyses::none();
    left.preserve_key(key1);
    left.preserve_key(key2);
    left.preserve_set_key(set1);
    left.preserve_set_key(set2);
    let mut right = PreservedAnalyses::none();
    right.abandon_key(key1);
    right.preserve_key(key2);
    right.preserve_set_key(set2);

    left.intersect(right);
    assert!(!left.checker_for_key(key1).preserved_when_stateless());
    assert!(!left.checker_for_key(key1).preserved());
    assert!(left.checker_for_key(key2).preserved());
    assert!(!left.checker_for_key(key2).preserved_set_key(set1));
    assert!(left.checker_for_key(key2).preserved_set_key(set2));
}

/// Ports `unittests/IR/PassManagerTest.cpp` local function-analysis cache and
/// invalidation behavior: `result` runs once, cached lookup does not run,
/// and unpreserved invalidation drops the cached result.
#[test]
fn function_analysis_runs_once_caches_and_invalidates() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let runs = Rc::new(Cell::new(0));
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(CountFunctionAnalysis { runs: runs.clone() });

        assert!(
            fam.cached_result::<CountFunctionAnalysis, _>(m.analysis_read(), f)
                .is_none()
        );
        assert_eq!(
            fam.result::<CountFunctionAnalysis, _>(m.analysis_read(), f)?
                .instructions,
            3
        );
        assert_eq!(
            fam.result::<CountFunctionAnalysis, _>(m.analysis_read(), f)?
                .instructions,
            3
        );
        assert_eq!(runs.get(), 1);

        fam.invalidate(f, &PreservedAnalyses::all())?;
        assert!(
            fam.cached_result::<CountFunctionAnalysis, _>(m.analysis_read(), f)
                .is_some()
        );
        fam.invalidate(f, &PreservedAnalyses::none())?;
        assert!(
            fam.cached_result::<CountFunctionAnalysis, _>(m.analysis_read(), f)
                .is_none()
        );
        assert_eq!(
            fam.result::<CountFunctionAnalysis, _>(m.analysis_read(), f)?
                .instructions,
            3
        );
        assert_eq!(runs.get(), 2);
        Ok(())
    })
}

/// When a report preserves every analysis of the unit, invalidation consults
/// no result: a result whose hook always asks to be dropped survives a report
/// that preserves the whole set, and is dropped by `none()`.
///
/// **No upstream test isolates it.** It pins the first statement of
/// `AnalysisManager::invalidate` (`llvm/include/llvm/IR/PassManagerImpl.h`),
/// `if (PA.allAnalysesInSetPreserved<AllAnalysesOn<IRUnitT>>()) return;`, for
/// the function and the module manager.
#[test]
fn invalidation_returns_early_when_the_whole_set_is_preserved() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(AlwaysStaleFunctionAnalysis);
        fam.result::<AlwaysStaleFunctionAnalysis, _>(m.analysis_read(), f)?;
        let mut whole_function_set = PreservedAnalyses::none();
        whole_function_set.preserve_set::<AllAnalysesOnFunction>();
        fam.invalidate(f, &PreservedAnalyses::all())?;
        fam.invalidate(f, &whole_function_set)?;
        assert!(
            fam.cached_result::<AlwaysStaleFunctionAnalysis, _>(m.analysis_read(), f)
                .is_some()
        );
        fam.invalidate(f, &PreservedAnalyses::none())?;
        assert!(
            fam.cached_result::<AlwaysStaleFunctionAnalysis, _>(m.analysis_read(), f)
                .is_none()
        );

        let mut mam = ModuleAnalysisManager::new();
        mam.register_pass(AlwaysStaleModuleAnalysis);
        let verified = m;
        mam.result::<AlwaysStaleModuleAnalysis>(&verified)?;
        let mut whole_module_set = PreservedAnalyses::none();
        whole_module_set.preserve_set::<AllAnalysesOnModule>();
        mam.invalidate(verified.as_view(), &PreservedAnalyses::all())?;
        mam.invalidate(verified.as_view(), &whole_module_set)?;
        assert!(
            mam.cached_result::<AlwaysStaleModuleAnalysis>(verified.analysis_read())
                .is_some()
        );
        mam.invalidate(verified.as_view(), &PreservedAnalyses::none())?;
        assert!(
            mam.cached_result::<AlwaysStaleModuleAnalysis>(verified.analysis_read())
                .is_none()
        );
        Ok(())
    })
}

/// A result that keeps the default `invalidate` hook survives a report that
/// preserves its analysis by name, or through the unit's whole set while
/// another analysis is abandoned (so the manager does not return early). It
/// is dropped when its own analysis is abandoned under the preserved set,
/// and by a report that preserves neither.
///
/// **No upstream test isolates it.** It pins the default hook,
/// `AnalysisResultModel::invalidate`
/// (`llvm/include/llvm/IR/PassManagerInternal.h`):
/// `!PAC.preserved() && !PAC.preservedSet<AllAnalysesOn<IRUnitT>>()`.
#[test]
fn the_default_result_hook_asks_whether_its_analysis_is_preserved() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(DefaultHookFunctionAnalysis);
        fam.result::<DefaultHookFunctionAnalysis, _>(m.analysis_read(), f)?;
        let mut by_name = PreservedAnalyses::none();
        by_name.preserve::<DefaultHookFunctionAnalysis>();
        fam.invalidate(f, &by_name)?;
        let mut by_set = PreservedAnalyses::none();
        by_set.preserve_set::<AllAnalysesOnFunction>();
        by_set.abandon::<CountFunctionAnalysis>();
        fam.invalidate(f, &by_set)?;
        assert!(
            fam.cached_result::<DefaultHookFunctionAnalysis, _>(m.analysis_read(), f)
                .is_some()
        );
        // Abandoning the analysis itself overrides the preserved set.
        let mut abandoned = PreservedAnalyses::none();
        abandoned.preserve_set::<AllAnalysesOnFunction>();
        abandoned.abandon::<DefaultHookFunctionAnalysis>();
        fam.invalidate(f, &abandoned)?;
        assert!(
            fam.cached_result::<DefaultHookFunctionAnalysis, _>(m.analysis_read(), f)
                .is_none()
        );
        fam.result::<DefaultHookFunctionAnalysis, _>(m.analysis_read(), f)?;
        let mut other = PreservedAnalyses::none();
        other.preserve::<CountFunctionAnalysis>();
        fam.invalidate(f, &other)?;
        assert!(
            fam.cached_result::<DefaultHookFunctionAnalysis, _>(m.analysis_read(), f)
                .is_none()
        );

        let verified = m;
        let mut mam = ModuleAnalysisManager::new();
        mam.register_pass(DefaultHookModuleAnalysis);
        mam.result::<DefaultHookModuleAnalysis>(&verified)?;
        let mut by_name = PreservedAnalyses::none();
        by_name.preserve::<DefaultHookModuleAnalysis>();
        mam.invalidate(verified.as_view(), &by_name)?;
        let mut by_set = PreservedAnalyses::none();
        by_set.preserve_set::<AllAnalysesOnModule>();
        by_set.abandon::<CountModuleAnalysis>();
        mam.invalidate(verified.as_view(), &by_set)?;
        assert!(
            mam.cached_result::<DefaultHookModuleAnalysis>(verified.analysis_read())
                .is_some()
        );
        let mut abandoned = PreservedAnalyses::none();
        abandoned.preserve_set::<AllAnalysesOnModule>();
        abandoned.abandon::<DefaultHookModuleAnalysis>();
        mam.invalidate(verified.as_view(), &abandoned)?;
        assert!(
            mam.cached_result::<DefaultHookModuleAnalysis>(verified.analysis_read())
                .is_none()
        );
        mam.result::<DefaultHookModuleAnalysis>(&verified)?;
        let mut other = PreservedAnalyses::none();
        other.preserve::<CountModuleAnalysis>();
        mam.invalidate(verified.as_view(), &other)?;
        assert!(
            mam.cached_result::<DefaultHookModuleAnalysis>(verified.analysis_read())
                .is_none()
        );
        Ok(())
    })
}

/// A result that asks the invalidator about its dependency gets the
/// dependency's own hook's answer: under a report that preserves only
/// `CfgAnalyses`, the dominator tree's hook keeps the tree, so a result
/// depending on it is kept too.
///
/// **No upstream test isolates it.** It pins `Invalidator::invalidateImpl`
/// (`llvm/include/llvm/IR/PassManager.h`), which answers with
/// `Result.invalidate(IR, PA, *this)` of the dependency's cached result,
/// not with the report's checker alone.
#[test]
fn a_dependency_is_asked_through_its_own_hook() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(DominatorTreeAnalysis);
        fam.register_pass(DependsOn::<DominatorTreeAnalysis>::new());
        fam.result::<DominatorTreeAnalysis, _>(m.analysis_read(), f)?;
        fam.result::<DependsOn<DominatorTreeAnalysis>, _>(m.analysis_read(), f)?;
        let mut cfg_only = PreservedAnalyses::none();
        cfg_only.preserve_set::<CfgAnalyses>();
        fam.invalidate(f, &cfg_only)?;
        assert!(
            fam.cached_result::<DominatorTreeAnalysis, _>(m.analysis_read(), f)
                .is_some(),
            "the tree's hook keeps it under CfgAnalyses"
        );
        assert!(
            fam.cached_result::<DependsOn<DominatorTreeAnalysis>, _>(m.analysis_read(), f)
                .is_some(),
            "a result depending on a kept tree is kept"
        );
        fam.invalidate(f, &PreservedAnalyses::none())?;
        assert!(
            fam.cached_result::<DependsOn<DominatorTreeAnalysis>, _>(m.analysis_read(), f)
                .is_none()
        );
        Ok(())
    })
}

/// One invalidation asks each result's hook once: a result asked by a
/// dependent and again for itself answers from the run's memo.
///
/// **No upstream test isolates it.** It pins `Invalidator::invalidateImpl`'s
/// `IsResultInvalidated` lookup and the manager loop's skip of an already
/// decided result (`llvm/include/llvm/IR/PassManagerImpl.h`,
/// `AnalysisManager::invalidate`).
#[test]
fn each_hook_is_asked_once_per_invalidation() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let hooks = Rc::new(Cell::new(0));
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(CountedHookAnalysis {
            hooks: Rc::clone(&hooks),
        });
        fam.register_pass(DependsOn::<CountedHookAnalysis>::new());
        fam.result::<CountedHookAnalysis, _>(m.analysis_read(), f)?;
        fam.result::<DependsOn<CountedHookAnalysis>, _>(m.analysis_read(), f)?;
        fam.invalidate(f, &PreservedAnalyses::none())?;
        assert_eq!(hooks.get(), 1);
        assert!(
            fam.cached_result::<CountedHookAnalysis, _>(m.analysis_read(), f)
                .is_none()
        );
        assert!(
            fam.cached_result::<DependsOn<CountedHookAnalysis>, _>(m.analysis_read(), f)
                .is_none()
        );
        Ok(())
    })
}

/// Results whose hooks ask for each other are refused as a cycle, where
/// upstream asserts.
///
/// **No upstream test isolates it.** It pins the assert in
/// `Invalidator::invalidateImpl` ("likely indicates a dependency cycle",
/// `llvm/include/llvm/IR/PassManager.h`) as
/// `IrError::AnalysisInvalidationCycle`.
#[test]
fn hooks_that_ask_for_each_other_are_a_cycle() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(CycleA);
        fam.register_pass(CycleB);
        fam.result::<CycleA, _>(m.analysis_read(), f)?;
        fam.result::<CycleB, _>(m.analysis_read(), f)?;
        match fam.invalidate(f, &PreservedAnalyses::none()) {
            Err(IrError::AnalysisInvalidationCycle { name }) => {
                assert!(
                    name.ends_with("CycleA") || name.ends_with("CycleB"),
                    "{name}"
                );
            }
            other => panic!("expected AnalysisInvalidationCycle, got {other:?}"),
        }
        Ok(())
    })
}

/// Ports `unittests/IR/PassManagerTest.cpp` local module-analysis cache and
/// invalidation behavior.
#[test]
fn module_analysis_runs_once_caches_and_invalidates() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let runs = Rc::new(Cell::new(0));
        let mut mam = ModuleAnalysisManager::new();
        mam.register_pass(CountModuleAnalysis { runs: runs.clone() });

        assert!(
            mam.cached_result::<CountModuleAnalysis>(m.analysis_read())
                .is_none()
        );
        assert_eq!(mam.result::<CountModuleAnalysis>(&m)?.functions, 3);
        assert_eq!(mam.result::<CountModuleAnalysis>(&m)?.functions, 3);
        assert_eq!(runs.get(), 1);

        mam.invalidate(m.as_view(), &PreservedAnalyses::all())?;
        assert!(
            mam.cached_result::<CountModuleAnalysis>(m.analysis_read())
                .is_some()
        );
        mam.invalidate(m.as_view(), &PreservedAnalyses::none())?;
        assert!(
            mam.cached_result::<CountModuleAnalysis>(m.analysis_read())
                .is_none()
        );
        assert_eq!(mam.result::<CountModuleAnalysis>(&m)?.functions, 3);
        assert_eq!(runs.get(), 2);
        Ok(())
    })
}

/// Mirrors LLVM invalidator behavior: dependent invalidation reports a missing
/// cached dependency instead of panicking.
#[test]
fn invalidator_reports_missing_cached_dependency() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(DependsOnMissingFunctionAnalysis);
        let _ = fam.result::<DependsOnMissingFunctionAnalysis, _>(m.analysis_read(), f)?;

        let error = fam
            .invalidate(f, &PreservedAnalyses::none())
            .expect_err("missing dependency should be reported");
        assert_eq!(
            error,
            IrError::AnalysisNotCached {
                name: type_name::<CountFunctionAnalysis>(),
            }
        );
        Ok(())
    })
}

/// Mirrors `FunctionAnalysisManagerModuleProxy::Result::invalidate`: module
/// invalidation clears function caches unless the proxy and function-analysis
/// set are preserved.
#[test]
fn module_level_invalidation_honors_fam_proxy_and_function_set() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let runs = Rc::new(Cell::new(0));
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(CountFunctionAnalysis { runs: runs.clone() });
        let _ = fam.result::<CountFunctionAnalysis, _>(m.analysis_read(), f)?;
        assert!(
            fam.cached_result::<CountFunctionAnalysis, _>(m.analysis_read(), f)
                .is_some()
        );

        fam.invalidate_module(f.module(), &PreservedAnalyses::none())?;
        assert!(
            fam.cached_result::<CountFunctionAnalysis, _>(m.analysis_read(), f)
                .is_none()
        );

        let _ = fam.result::<CountFunctionAnalysis, _>(m.analysis_read(), f)?;
        let mut pa = PreservedAnalyses::none();
        pa.preserve::<FunctionAnalysisManagerModuleProxy>();
        pa.preserve_set::<AllAnalysesOnFunction>();
        fam.invalidate_module(f.module(), &pa)?;
        assert!(
            fam.cached_result::<CountFunctionAnalysis, _>(m.analysis_read(), f)
                .is_some()
        );
        assert_eq!(runs.get(), 2);
        Ok(())
    })
}

/// Ports `llvm/lib/IR/Dominators.cpp::DominatorTreeAnalysis::run` and
/// `DominatorTree::invalidate`: the cached tree is preserved by `CfgAnalyses`.
#[test]
fn dominator_tree_analysis_caches_and_cfg_preserves() -> Result<(), IrError> {
    with_sample_module(|m| {
        let m = m.verify()?;
        let f = m
            .resolve(m.function_dyn("f").expect("sample has f"))
            .expect("live ID");
        let mut fam = FunctionAnalysisManager::new();
        fam.register_pass(DominatorTreeAnalysis);

        let dt = fam.result::<DominatorTreeAnalysis, _>(m.analysis_read(), f)?;
        assert!(
            dt.is_reachable_from_entry(
                f.entry_block()
                    .expect("coherent function body")
                    .expect("body")
            )
        );

        let mut pa = PreservedAnalyses::none();
        pa.preserve_set::<CfgAnalyses>();
        fam.invalidate(f, &pa)?;
        assert!(
            fam.cached_result::<DominatorTreeAnalysis, _>(m.analysis_read(), f)
                .is_some()
        );

        fam.invalidate(f, &PreservedAnalyses::none())?;
        assert!(
            fam.cached_result::<DominatorTreeAnalysis, _>(m.analysis_read(), f)
                .is_none()
        );
        Ok(())
    })
}
