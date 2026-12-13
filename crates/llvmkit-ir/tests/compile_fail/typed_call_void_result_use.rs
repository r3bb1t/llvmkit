//! llvmkit-specific compile-fail (Doctrine D4), not a 1:1 LLVM test port.
//!
//! Closest upstream behaviour: LLVM's `CallInst::getType()` returns
//! `Type::getVoidTy()` for a void callee, and any caller that tries to use
//! the "result" as an operand fails a runtime type check (or UB in
//! optimized builds that skip verification). llvmkit's typed
//! `TypedCallInst::result()` narrows a void callee's result to an actual
//! `()` value via the `CallResult` GAT -- `()` does not implement
//! `IntoIntValue<'_, i32, _>`, so feeding it into `int_add` is a
//! compile error, not a runtime/UB path.

use llvmkit_ir::{IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("c").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let void_callee = key
        .globals()
        .add_typed_function::<(), (), _>("sink", Linkage::External)
        .unwrap();
    let caller = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("caller", Linkage::External)
        .unwrap();
    let entry = m
        .resolve(caller)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::new_for::<i32>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let (n,) = m.resolve(caller).expect("live ID").params();
    let void_call = b.call(void_callee, (), "").unwrap();
    // `b.resolve(void_call)?.result()` is `()`, not an `IntoIntValue<'_, i32, _>`.
    let _ = b.int_add::<i32, _, _, _>(b.resolve(void_call).expect("live ID").result(), n, "x");
}
