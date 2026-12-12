//! llvmkit-specific lifetime check for PassManager.h AnalysisManager::getResult.

use llvmkit_ir::{DominatorTreeAnalysis, Dyn, DynBrand, FunctionAnalysisManager, FunctionId, Module, Verified};

fn stale(
    module: Module<DynBrand, Verified>,
    function: FunctionId<Dyn, DynBrand>,
    fam: &mut FunctionAnalysisManager<'_, DynBrand>,
) {
    let result = fam.result::<DominatorTreeAnalysis, _>(module.analysis_read(), function).unwrap();
    let _edit = module.unverify();
    let _ = result.clone();
}

fn main() {}
