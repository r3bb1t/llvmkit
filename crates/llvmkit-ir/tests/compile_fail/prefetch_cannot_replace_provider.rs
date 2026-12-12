use llvmkit_ir::{
    DominatorTreeAnalysis, DynBrand, FunctionAnalysis, FunctionAnalysisQueries,
    FunctionAnalysisResult, FunctionAnalysisVacancy, FunctionView, IrResult, PrefetchableAnalysis,
};

struct Provider;

impl<'context> FunctionAnalysisResult<'context, DynBrand> for Provider {}

impl<'context> FunctionAnalysis<'context, DynBrand> for Provider {
    type Result = Provider;

    fn run<'read>(
        &self,
        _: FunctionView<'read, DynBrand>,
        _: FunctionAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Self::Result>
    where
        'context: 'read,
    {
        Ok(Provider)
    }
}

impl<'context> PrefetchableAnalysis<'context, DynBrand> for Provider {
    fn register_default(vacancy: FunctionAnalysisVacancy<'_, 'context, DynBrand, Self>) {
        vacancy.insert(DominatorTreeAnalysis);
    }
}

fn main() {}
