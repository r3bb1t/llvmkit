//! llvmkit-specific D7/D8 restriction on function pass entry in
//! llvm/lib/IR/PassManager.cpp, ModuleToFunctionPassAdaptor::run.
//! Rung, member and tuple dispatch cannot pair an arbitrary module with a function.

use llvmkit_ir::pass_manager::{FnMemberExec, LeafMember};
use llvmkit_ir::{
    DynBrand, FunctionAnalysisManager, FunctionPass, FunctionPassList, FunctionPipelineMember,
    FunctionView, Module, PatchBody,
};

fn dispatch<'m, 'ctx: 'm, P>(
    mut pass: P,
    token: &'m Module<DynBrand>,
    function: FunctionView<'m, DynBrand>,
    fam: &mut FunctionAnalysisManager<'ctx, DynBrand>,
) where
    P: FunctionPass<DynBrand, Access = PatchBody, Requires = ()> + 'ctx,
{
    let _ =
        <PatchBody as FnMemberExec>::run_member::<DynBrand, (), P>(&mut pass, token, function, fam);
    let _ =
        FunctionPipelineMember::<DynBrand, LeafMember>::run_member(&mut pass, token, function, fam);
    let _ =
        FunctionPassList::<DynBrand, (LeafMember,)>::run_all(&mut (pass,), token, function, fam);
}

fn main() {}
