//! llvmkit-specific compile-fail (Doctrine D7/D4), not a 1:1 LLVM test port.
//!
//! Closest upstream behaviour: `CallInst::init`'s "Calling a function with a
//! bad signature!" assertion (`lib/IR/Instructions.cpp`) and
//! `Verifier::visitCallBase`'s per-argument type check reject a
//! wrong-typed call argument *at runtime*. llvmkit's typed `call`
//! pushes that same invariant into the Rust type system: an `f64` value
//! does not satisfy `IntoCallArg<'_, i32, _>`, so filling an `i32` call-
//! argument slot with it is a compile error, not a build-time `IrError`.
//!
//! This fixture locks the realistic "wrong lifted type" mistake: `f64`
//! *does* have an `IntoCallArg` candidate impl in scope (the int blanket,
//! via `V: IntoIntValue<'ctx, i32, B>`), so rustc's root-bound reporting
//! surfaces the unsatisfied `IntoIntValue<'_, i32, _>` bound one level
//! *below* `IntoCallArg` -- not `IntoCallArg`'s own
//! `#[diagnostic::on_unimplemented]` message. That message only fires
//! when `IntoCallArg` itself has zero candidate impls for the argument
//! type (see `typed_call_wrong_arg_type.rs` for that lock).

use llvmkit_ir::{IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("c").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("callee", Linkage::External)
        .unwrap();
    let caller = key
        .globals()
        .add_typed_function::<i32, (f64,), _>("caller", Linkage::External)
        .unwrap();
    let entry = m
        .resolve(caller)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::new_for::<i32>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let (x,) = m.resolve(caller).expect("live ID").params();
    // `x` is `FloatValue<f64>`; `callee`'s single parameter schema is
    // `i32`. `FloatValue<f64>` does not implement
    // `IntoCallArg<'_, i32, _>` -- but rustc reports the *root*
    // unsatisfied bound, `IntoIntValue<'_, i32, _>`, not
    // `IntoCallArg` itself.
    let _ = b.call(callee, (x,), "bad");
}
