use std::any::type_name;
use std::cell::Cell;
use std::rc::Rc;

use llvmkit_ir::{
    Analyses, DominatorTreeAnalysis, DynBrand, FunctionAnalysis, FunctionAnalysisQueries,
    FunctionAnalysisResult, FunctionView, IrError, IrResult, Linkage, Module, ModuleAnalysis,
    ModuleAnalysisQueries, ModuleAnalysisResult, ModuleView, PassInstrumentationCallbacks,
};

#[derive(Debug, PartialEq, Eq)]
struct Setting(u32);
struct Dependent;

impl<'context> FunctionAnalysisResult<'context, DynBrand> for Setting {}
impl<'context> ModuleAnalysisResult<'context, DynBrand> for Setting {}

impl<'context> FunctionAnalysis<'context, DynBrand> for Setting {
    type Result = Setting;

    fn run<'read>(
        &self,
        _: FunctionView<'read, DynBrand>,
        _: FunctionAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Setting>
    where
        'context: 'read,
    {
        Ok(Setting(self.0))
    }
}

impl<'context> ModuleAnalysis<'context, DynBrand> for Setting {
    type Result = Setting;

    fn run<'read>(
        &self,
        _: ModuleView<'read, DynBrand>,
        _: ModuleAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Setting>
    where
        'context: 'read,
    {
        Ok(Setting(self.0))
    }
}

impl<'context> FunctionAnalysis<'context, DynBrand> for Dependent {
    type Result = Setting;

    fn run<'read>(
        &self,
        _: FunctionView<'read, DynBrand>,
        mut queries: FunctionAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Setting>
    where
        'context: 'read,
    {
        let value = queries.result::<Setting>()?.0;
        assert_eq!(queries.cached_result::<Setting>(), Some(&Setting(value)));
        Ok(Setting(value))
    }
}

impl<'context> ModuleAnalysis<'context, DynBrand> for Dependent {
    type Result = Setting;

    fn run<'read>(
        &self,
        _: ModuleView<'read, DynBrand>,
        mut queries: ModuleAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Setting>
    where
        'context: 'read,
    {
        let value = queries.result::<Setting>()?.0;
        assert_eq!(queries.cached_result::<Setting>(), Some(&Setting(value)));
        Ok(Setting(value))
    }
}

/// llvmkit-specific provider replacement has no upstream equivalent. The
/// nested queries correspond to `AnalysisManager::getResult` and
/// `getCachedResult` in `llvm/include/llvm/IR/PassManager.h`.
#[test]
fn replacement_expires_dependents_in_the_configured_bundle() -> IrResult<()> {
    let mut module_owner = Module::dynamic("dependencies")?;
    let mut module_layout = module_owner.layout_token();
    let module = module_layout.module();
    let function = module_layout.globals().add_function_dyn(
        "declaration",
        module.function_type_no_parameters(module.i32_type())?,
        Linkage::External,
    )?;
    let module = module_owner.verify()?;
    let function = module.resolve(function)?;
    let function_setting = |bundle: &mut Analyses<'_, DynBrand>| {
        bundle
            .function_result::<Dependent, _>(module.analysis_read(), function)
            .map(|result| result.0)
    };
    let module_setting = |bundle: &mut Analyses<'_, DynBrand>| {
        bundle
            .module_result::<Dependent>(&module)
            .map(|result| result.0)
    };
    let mut first = Analyses::new();
    let mut second = Analyses::new();
    let queries = Rc::new(Cell::new(0));
    let observed = Rc::clone(&queries);
    let callbacks = PassInstrumentationCallbacks::new();
    callbacks.register_before_analysis_callback(move |analysis| {
        if analysis == type_name::<Setting>() {
            observed.set(observed.get() + 1);
        }
    });
    first.set_function_instrumentation(callbacks.clone());
    first.set_module_instrumentation(callbacks);
    for (bundle, value) in [(&mut first, 1), (&mut second, 2)] {
        bundle.register_function_analysis(Setting(value));
        bundle.register_function_analysis(Dependent);
        bundle.register_module_analysis(Setting(value));
        bundle.register_module_analysis(Dependent);
        assert_eq!(function_setting(bundle)?, value);
        assert_eq!(module_setting(bundle)?, value);
    }
    assert_eq!(queries.get(), 2);
    assert_eq!(function_setting(&mut first)?, 1);
    assert_eq!(module_setting(&mut first)?, 1);
    assert_eq!(queries.get(), 2);

    first.register_function_analysis(Setting(3));
    let modules = first.module_manager();
    assert_eq!(
        modules.cached_result::<Dependent>(module.analysis_read()),
        None
    );
    assert_eq!(function_setting(&mut first)?, 3);
    assert_eq!(module_setting(&mut first)?, 1);
    first.register_module_analysis(Setting(4));
    let functions = first.function_manager();
    assert_eq!(
        functions.cached_result::<Dependent, _>(module.analysis_read(), function),
        None
    );
    assert_eq!(module_setting(&mut first)?, 4);
    assert_eq!(queries.get(), 5);
    first.register_cfg_analysis(DominatorTreeAnalysis);
    let modules = first.module_manager();
    assert_eq!(
        modules.cached_result::<Dependent>(module.analysis_read()),
        None
    );
    assert_eq!(
        second
            .function_manager()
            .cached_result::<Dependent, _>(module.analysis_read(), function),
        Some(&Setting(2))
    );
    assert_eq!(
        second
            .module_manager()
            .cached_result::<Dependent>(module.analysis_read()),
        Some(&Setting(2))
    );
    Ok(())
}

// Bound recursion so a missing cycle check fails an assertion even on a
// small test-thread stack. The next acquisition tests recovery after refusal.
struct RequestSelfOnce(Cell<bool>);

impl<'context> FunctionAnalysis<'context, DynBrand> for RequestSelfOnce {
    type Result = Setting;

    fn run<'read>(
        &self,
        _: FunctionView<'read, DynBrand>,
        mut queries: FunctionAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Setting>
    where
        'context: 'read,
    {
        if self.0.replace(false) {
            queries.result::<Self>()?;
        }
        Ok(Setting(1))
    }
}

impl<'context> ModuleAnalysis<'context, DynBrand> for RequestSelfOnce {
    type Result = Setting;

    fn run<'read>(
        &self,
        _: ModuleView<'read, DynBrand>,
        mut queries: ModuleAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Setting>
    where
        'context: 'read,
    {
        if self.0.replace(false) {
            queries.result::<Self>()?;
        }
        Ok(Setting(2))
    }
}

/// llvmkit-specific refusal of a recursive lookup. The nearest upstream
/// API is `AnalysisManager::getResult` in `llvm/include/llvm/IR/PassManager.h`.
#[test]
fn recursive_dependency_does_not_publish_a_result() -> IrResult<()> {
    let mut module_owner = Module::dynamic("recursive")?;
    let mut module_layout = module_owner.layout_token();
    let module = module_layout.module();
    let function = module_layout.globals().add_function_dyn(
        "declaration",
        module.function_type_no_parameters(module.i32_type())?,
        Linkage::External,
    )?;
    let module = module_owner.verify()?;
    let function = module.resolve(function)?;
    let mut bundle = Analyses::new();
    bundle.register_function_analysis(RequestSelfOnce(Cell::new(true)));
    bundle.register_module_analysis(RequestSelfOnce(Cell::new(true)));
    assert!(matches!(
        bundle.function_result::<RequestSelfOnce, _>(module.analysis_read(), function),
        Err(IrError::AnalysisDependencyCycle { .. })
    ));
    assert!(matches!(
        bundle.module_result::<RequestSelfOnce>(&module),
        Err(IrError::AnalysisDependencyCycle { .. })
    ));
    let functions = bundle.function_manager();
    let modules = bundle.module_manager();
    assert_eq!(
        functions.cached_result::<RequestSelfOnce, _>(module.analysis_read(), function),
        None
    );
    assert_eq!(
        modules.cached_result::<RequestSelfOnce>(module.analysis_read()),
        None
    );
    assert_eq!(
        bundle
            .function_result::<RequestSelfOnce, _>(module.analysis_read(), function)?
            .0,
        1
    );
    assert_eq!(bundle.module_result::<RequestSelfOnce>(&module)?.0, 2);
    Ok(())
}
