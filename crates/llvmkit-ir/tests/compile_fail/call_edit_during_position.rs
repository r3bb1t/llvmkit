//! llvmkit-specific. No second call-site edit during a builder loan.
use llvmkit_ir::{CallInst, Dyn, DynBrand, IrBuilder, LayoutToken, TailCallKind};
fn change<'ctx>(layout: &mut LayoutToken<'ctx, DynBrand>, call: CallInst<'ctx, Dyn, DynBrand>) {
    let builder = IrBuilder::new(layout);
    let _ = call.set_tail_call_kind(layout, TailCallKind::Tail);
    drop(builder);
}
fn main() {}
