//! llvmkit-specific D7/D8 restriction on module pass entry in
//! llvm/include/llvm/IR/PassManagerImpl.h, PassManager::run.
//! Rung, member and tuple dispatch require the driver even with a layout loan.

use llvmkit_ir::pass_manager::{LeafMember, ModMemberExec};
use llvmkit_ir::{
    DynBrand, FunctionAnalysisManager, LayoutToken, ModuleAnalysisManager, ModulePass,
    ModulePassList, ModulePipelineMember, ModuleView, RewriteModule,
};

fn dispatch<'m, 'ctx: 'm, P>(
    mut pass: P,
    tokens: [LayoutToken<'m, DynBrand>; 3],
    module: ModuleView<'m, DynBrand>,
    mam: &mut ModuleAnalysisManager<'ctx, DynBrand>,
    fam: &mut FunctionAnalysisManager<'ctx, DynBrand>,
) where
    P: ModulePass<DynBrand, Access = RewriteModule, Requires = ()> + 'ctx,
{
    let [access, member, list] = tokens;
    let _ = <RewriteModule as ModMemberExec>::run_member::<DynBrand, (), P>(
        &mut pass, access, module, mam, fam,
    );
    let _ = ModulePipelineMember::<DynBrand, LeafMember>::run_member(
        &mut pass, member, module, mam, fam,
    );
    let _ =
        ModulePassList::<DynBrand, (LeafMember,)>::run_all(&mut (pass,), list, module, mam, fam);
}

fn main() {}
