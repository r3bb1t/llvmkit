//! llvmkit-specific D1/D7 restriction on the pass entry in
//! llvm/include/llvm/IR/PassManagerImpl.h, PassManager::run.
//! A shared module and a view, possibly from another dynamic module,
//! cannot stand in for the driver's exclusive pass context.

use llvmkit_ir::{
    DynBrand, FunctionView, Module, MutatingFn, MutatingModule, PatchBody, ReshapeCfg,
    RewriteModule,
};

fn forge<'m>(token: &'m Module<DynBrand>, subject: FunctionView<'m, DynBrand>) {
    let _ = PatchBody::into_mutator::<DynBrand, ()>(token, subject, ());
    let _ = ReshapeCfg::into_mutator::<DynBrand, ()>(token, subject, ());
    let _ = RewriteModule::into_mutator(token);
}

fn main() {}
