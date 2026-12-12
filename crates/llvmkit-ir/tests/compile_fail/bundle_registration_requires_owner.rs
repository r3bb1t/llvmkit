use llvmkit_ir::{Analyses, CallGraphAnalysis, DominatorTreeAnalysis, DynBrand};

fn main() {
    let mut analyses = Analyses::<DynBrand>::new();
    analyses
        .function_manager_mut()
        .register_pass(DominatorTreeAnalysis);
    analyses
        .module_manager_mut()
        .register_pass(CallGraphAnalysis);
}
