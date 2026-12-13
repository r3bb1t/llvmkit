//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! A copyable `Value` must not convert into a fresh linear
//! `Instruction<Attached>` lifecycle handle.

use llvmkit_ir::{Dyn, IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("value-remint").expect("create test module");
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
    let add = b
        .int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "sum")
        .unwrap();

    let _inst: llvmkit_ir::Instruction<_, _> = b
        .resolve(add)
        .expect("live ID")
        .as_erased()
        .try_into()
        .unwrap();
}
