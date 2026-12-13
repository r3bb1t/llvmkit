//! llvmkit-specific D7/D8 restriction on function pass entry in
//! llvm/lib/IR/PassManager.cpp, ModuleToFunctionPassAdaptor::run.
//! Even with a layout loan, dispatch requires the driver to pair the function and owner.

use llvmkit_ir::pass_manager::{FnMemberExec, LeafMember};
use llvmkit_ir::{
    DynBrand, FunctionAnalysisManager, FunctionPass, FunctionPassList, FunctionPipelineMember,
    FunctionView, LayoutToken, PatchBody,
};

fn dispatch<'m, 'ctx: 'm, P>(
    mut pass: P,
    tokens: [LayoutToken<'m, DynBrand>; 3],
    function: FunctionView<'m, DynBrand>,
    fam: &mut FunctionAnalysisManager<'ctx, DynBrand>,
) where
    P: FunctionPass<DynBrand, Access = PatchBody, Requires = ()> + 'ctx,
{
    let [access, member, list] = tokens;
    let _ = <PatchBody as FnMemberExec>::run_member::<DynBrand, (), P>(
        &mut pass, access, function, fam,
    );
    let _ = FunctionPipelineMember::<DynBrand, LeafMember>::run_member(
        &mut pass, member, function, fam,
    );
    let _ = FunctionPassList::<DynBrand, (LeafMember,)>::run_all(&mut (pass,), list, function, fam);
}

fn main() {}
