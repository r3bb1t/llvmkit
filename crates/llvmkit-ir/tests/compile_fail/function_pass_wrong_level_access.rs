//! llvmkit-specific capability-graded pass API lock (Doctrine D1/D8), not a 1:1 LLVM port.
//!
//! The capability rungs are split across two levels: `FnAccess` names the rungs
//! usable over a single function body (`Inspect`/`PatchBody`/`ReshapeCfg`), while
//! `RewriteModule` is a module-only rung implementing `ModAccess`, NOT `FnAccess`
//! (`pass_access.rs`). A `FunctionPass` declaring `type Access = RewriteModule`
//! therefore fails the `FunctionPass::Access: FnAccess` bound: you cannot smuggle
//! a whole-module capability onto a function pass. Upstream LLVM has no such
//! level/capability distinction on its pass types.
//!
use llvmkit_ir::{DynBrand, FnCx, FnReport, FunctionPass, IrResult, RewriteModule};

struct WrongLevel;

impl FunctionPass<DynBrand> for WrongLevel {
    type Access = RewriteModule;
    type Requires = ();
    const NAME: &'static str = "wrong-level";

    fn run<'edit, 'context>(
        &mut self,
        context: FnCx<'edit, '_, 'context, DynBrand, RewriteModule, ()>,
    ) -> IrResult<FnReport<DynBrand>>
    where
        'context: 'edit,
        Self: 'context,
    {
        Ok(context.done())
    }
}

fn main() {}
