//! llvmkit-specific D8 borrow law. LLVM's AnalysisManager does not lend a Rust
//! borrow of the IR owner.
use llvmkit_ir::{
    CallGraphAnalysis, DominatorTreeAnalysis, Dyn, DynBrand, FunctionAnalysisManager, FunctionId,
    LayoutToken, MetadataAttachmentKind, MetadataId, Module, ModuleAnalysisManager, ValueId, Verified,
};

fn function_read(
    layout: &mut LayoutToken<'_, DynBrand>,
    manager: &mut FunctionAnalysisManager<'_, DynBrand>,
    function: FunctionId<Dyn, DynBrand>,
    instruction: ValueId<DynBrand>,
    node: MetadataId<DynBrand>,
) {
    let result = manager.result::<DominatorTreeAnalysis, _>(layout.analysis_read(), function).unwrap();
    layout.set_instruction_metadata(instruction, MetadataAttachmentKind::Dbg, node).unwrap();
    std::hint::black_box(result);
}

fn module_read(
    module: Module<DynBrand, Verified>,
    manager: &mut ModuleAnalysisManager<'_, DynBrand>,
    instruction: ValueId<DynBrand>,
    node: MetadataId<DynBrand>,
) {
    let result = manager.result::<CallGraphAnalysis>(&module).unwrap();
    module.unverify().set_instruction_metadata(instruction, MetadataAttachmentKind::Dbg, node).unwrap();
    std::hint::black_box(result);
}

fn main() {}
