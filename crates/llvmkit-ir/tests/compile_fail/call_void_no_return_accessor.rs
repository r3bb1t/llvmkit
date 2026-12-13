//! llvmkit typestate compile-fail (Doctrine D4).
//!
//! `CallInst<'ctx, R>`'s typed-return accessors (`return_int_value`,
//! `return_float_value`, `return_pointer_value`) are gated to the
//! corresponding marker; a void call (`R = ()`) exposes none of them.
//! Closest upstream behaviour: LLVM's `CallInst::getType()` returns
//! `Type::getVoidTy()` and any caller that asks for an integer/float/
//! pointer must downcast at runtime.

use llvmkit_ir::{IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("c").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let callee = key
        .globals()
        .add_typed_function::<(), (), _>("sink", Linkage::External)
        .unwrap()
        .as_function();
    let caller_ty = m
        .function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<_>>::new())
        .expect("valid function type");
    let caller = key
        .globals()
        .add_function_dyn("c", caller_ty, Linkage::External)
        .unwrap();
    let entry = m
        .resolve(caller)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let inst = b
        .call_dyn(callee, Vec::<llvmkit_ir::Value<_>>::new(), "")
        .unwrap();
    // `return_int_value` is not in scope for `CallInst<'_, ()>`.
    let _ = b.resolve(inst).expect("live ID").return_int_value();
}
