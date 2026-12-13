//! llvmkit typestate compile-fail (Doctrine D1 / slice 7 "the break").
//!
//! Block arguments are the public way to author a phi: a branch carries its
//! successor's parameter values, so on the paths that use them the edge and its
//! incomings move together and cannot drift apart. That is a property of *those
//! paths*, not of the whole surface — `br` does not check arity against a
//! parameterised target, and whole-graph phi coherence stays `Module::verify()`'s
//! job. See `docs/type-safety-vs-llvm.md` §9 for the honest limit.
//!
//! What this fixture pins is narrower and absolute: the three marker-form raw
//! phi builders are not callable from another crate. They are `pub(crate)`
//! *and*, since the 0.0.4 freeze, `#[cfg(test)]` — their only callers were ever
//! the in-crate `phi_raw_tests` module, so in a dependent crate's build of
//! `llvmkit-ir` they do not exist at all. The error is `E0599` "no method
//! named", not the `E0624` "private method" this fixture asserted while they
//! were merely private.
//!
//! That is the stronger of the two claims. A private method still exists and a
//! later `pub` slip would silently expose it; a method compiled out cannot be
//! reached by any visibility mistake.

use llvmkit_ir::{Dyn, IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("c").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m
        .function_type(i32_ty, [i32_ty.as_type()])
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)
        .unwrap();
    let bb = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "bb")
        .expect("append block");
    let b = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(bb)
        .unwrap();
    // None of the three exist in a non-test build of the crate. The public path
    // is `append_block_with_params` for the block, then `br_with_args` /
    // `cond_br_with_args` to carry the incomings along each edge.
    let _int = b.int_phi::<i32, _>("p");
    let _fp = b.fp_phi::<f64, _>("q");
    let _ptr = b.pointer_phi("r");
}
