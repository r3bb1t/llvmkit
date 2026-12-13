//! llvmkit-specific compile-fail (Doctrine D7/D4), not a 1:1 LLVM test port.
//!
//! Closest upstream behaviour: `CallInst::init`'s "Calling a function with a
//! bad signature!" assertion (`lib/IR/Instructions.cpp`) and
//! `Verifier::visitCallBase`'s authoritative arity check reject a wrong
//! argument count for a call site *at runtime*. llvmkit's typed `call`
//! pushes that same invariant into the Rust type system for statically-known
//! callee schemas: passing a 1-element tuple against a 2-parameter typed
//! callee has no `CallArgs<'ctx, (i32, i32), _>` impl, so it is a compile
//! error, not a build-time `IrError`.

use llvmkit_ir::{IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("c").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function::<i32, (i32, i32), _>("callee", Linkage::External)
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
    let (x,) = m.resolve(caller).expect("live ID").params();
    // `(x,)` is a 1-tuple; `callee`'s schema is `(i32, i32)` (arity 2).
    // There is no `CallArgs<'_, (i32, i32), _>` impl for `(IntValue<i32>,)`.
    let _ = b.call(callee, (x,), "bad");
}
