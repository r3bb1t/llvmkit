//! Compile-fail lock (error-surface cleanup Task 24, D1): the entries that
//! insert or move relative to an instruction take a `PlacedInstruction`, so an
//! instruction that was never in a block cannot reach them at all. A plain
//! `InstructionView` does not compile (`E0308`). Mint the witness with
//! `InstructionView::placed` or `Instruction::placed`. Both return
//! `Option` because another cursor can detach an instruction.

use llvmkit_ir::{Dyn, IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("lock").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m
        .function_type_no_parameters(i32_ty)
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)
        .expect("function");
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let builder = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)
        .expect("position");
    let (_block, ret) = builder.ret(i32_ty.const_zero()).expect("ret");
    let view = ret.as_view();
    let _ = IrBuilder::new_for::<Dyn>(&mut key).position_before(&view);
}
