use llvmkit_ir::{
    DynBrand, IrResult, ModuleAnalysis, ModuleAnalysisQueries, ModuleAnalysisResult, ModuleView,
};

struct Provider;

impl<'context> ModuleAnalysisResult<'context, DynBrand> for Provider {}

impl<'context> ModuleAnalysis<'context, DynBrand> for Provider {
    type Result = Provider;

    fn run<'read>(
        &self,
        _: ModuleView<'read, DynBrand>,
        mut queries: ModuleAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<Self::Result>
    where
        'context: 'read,
    {
        queries.register_pass(Provider);
        Ok(Provider)
    }
}

fn main() {}
