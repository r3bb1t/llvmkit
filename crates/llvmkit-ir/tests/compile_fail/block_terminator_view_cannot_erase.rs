//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! `BasicBlock::terminator` returns an `InstructionView`. Read-only block
//! rediscovery must not expose lifecycle erasure.

use llvmkit_ir::{IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("terminator-view").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m
        .function_type(void_ty, Vec::<llvmkit_ir::Type<_>>::new())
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
    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let (sealed, _ret) = b.ret_void().unwrap();
    let term = sealed.terminator().unwrap().unwrap();

    term.erase_from_parent(&mut key);
}
