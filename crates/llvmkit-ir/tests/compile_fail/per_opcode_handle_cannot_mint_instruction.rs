//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! Copyable per-opcode handles are read-only views. They must not mint a fresh
//! linear `Instruction<Attached>` lifecycle handle.

use llvmkit_ir::{Dyn, InstructionKind, InstructionView, IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("per-opcode-remint").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m
        .function_type(i32_ty, Vec::<llvmkit_ir::Type<_>>::new())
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
    let b = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let add_value = b
        .int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "sum")
        .unwrap();
    let view =
        InstructionView::try_from(b.resolve(add_value).expect("live ID").as_erased()).unwrap();

    if let Some(InstructionKind::Add(llvmkit_ir::ScalarOrVector::Scalar(add))) = view.kind() {
        let _inst = add.as_instruction();
    }
}
