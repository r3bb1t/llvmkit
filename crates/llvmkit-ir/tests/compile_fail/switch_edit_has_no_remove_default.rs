//! llvmkit typestate compile-fail (Doctrine D1 — make invalid states
//! unrepresentable).
//!
//! A `switch` must keep its default edge, so [`SwitchEdit`] offers
//! `remove_successor` (a case edge) but NO `remove_default`. Calling
//! `remove_default` is therefore an `E0599 no method` — a stable diagnostic on
//! OUR method name.

use llvmkit_ir::{FnCx, FnReport, FunctionPass, IrResult, ModuleBrand, ReshapeCfg};

struct SwitchNoRemoveDefault;

impl<B: ModuleBrand> FunctionPass<B> for SwitchNoRemoveDefault {
    type Access = ReshapeCfg;
    type Requires = ();
    const NAME: &'static str = "switch-no-remove-default";

    fn run<'m, 'ctx>(&mut self, cx: FnCx<'m, '_, 'ctx, B, ReshapeCfg, ()>) -> IrResult<FnReport<B>>
    where
        'ctx: 'm,
        Self: 'ctx,
    {
        let mut reshape = cx.mutate();
        let bb = reshape
            .function()
            .entry_block()
            .expect("coherent function body")
            .expect("entry");
        // `SwitchEdit` has no `remove_default`: a switch must keep its default.
        reshape.edit_switch(bb.id())?.remove_default();
        Ok(reshape.done())
    }
}

fn main() {}
