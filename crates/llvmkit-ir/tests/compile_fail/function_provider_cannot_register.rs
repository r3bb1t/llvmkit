use llvmkit_ir::{
    DynBrand, FunctionAnalysis, FunctionAnalysisQueries, FunctionAnalysisResult, FunctionView,
    IrResult,
};

struct Provider;

impl<'context> FunctionAnalysisResult<'context, DynBrand> for Provider {}

impl<'context> FunctionAnalysis<'context, DynBrand> for Provider {
    type Result = Provider;

    fn run<'read>(
        &self,
        _: FunctionView<'read, DynBrand>,
        mut queries: FunctionAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Self::Result>
    where
        'context: 'read,
    {
        queries.register_pass(Provider);
        Ok(Provider)
    }
}

fn main() {}
