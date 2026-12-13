//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! `InstructionView::terminator_kind` is a read-only discriminator. Re-discovering
//! a finished switch through it must not mint a fresh `Open` switch handle.

use llvmkit_ir::{IrBuilder, Linkage, Module, TerminatorKind};

fn main() {
    let mut module = Module::dynamic("switch-kind").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let void_ty = m.void_type();
    let fn_ty = m
        .function_type(void_ty, [i32_ty.as_type()])
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)
        .unwrap();
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let dest = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "dest")
        .expect("append block");
    let dest_label = dest.id();
    let cond = m.resolve(f).expect("live ID").param(0).unwrap();
    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let (sealed, switch) = b.switch_dyn(cond, dest_label, "").unwrap();
    let _closed = switch.finish();

    if let Some(TerminatorKind::Switch(reopened)) =
        sealed.terminator().unwrap().unwrap().terminator_kind()
    {
        let _ = reopened.add_case(i32_ty.const_int(1_i32), dest_label);
    }
}
