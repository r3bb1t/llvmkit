//! llvmkit-specific compile-fail (Doctrine D7/D4) for the typed block-argument
//! edge (`BlockCall`), not a 1:1 LLVM test port.
//!
//! Closest upstream behaviour: LLVM's verifier rejects a branch whose block-
//! argument count disagrees with the successor block's leading parameter phis
//! *at runtime*. llvmkit's typed `BlockCall` pushes that invariant into the Rust
//! type system: `BasicBlock::call` carries a `CallArgs<'ctx, Params, B>`
//! bound, and a 1-element tuple has no `CallArgs<'_, (i32, i32), _>` impl, so
//! seeding a two-parameter typed block with a single argument is a compile
//! error, not a build-time `IrError`.
//!
//! Locks `CallArgs`'s own `#[diagnostic::on_unimplemented]` message ("argument
//! tuple ... does not match the callee's parameter schema") — an llvmkit-authored
//! diagnostic that does not drift across rustc versions (unlike a native
//! `E0308`/`E0599`).

use llvmkit_ir::{IrBuilder, Linkage, Module, Type};

fn main() {
    let mut module = Module::dynamic("c").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m
        .function_type(i32_ty, Vec::<Type<_>>::new())
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)
        .unwrap();

    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key);
    // `head` carries a TWO-i32 typed parameter schema (arity 2).
    let (head, _params) = b
        .append_block_typed::<(i32, i32), _, _>(m.resolve(f).expect("live ID"), "head")
        .unwrap();

    // `(x,)` is a 1-tuple; there is no `CallArgs<'_, (i32, i32), _>` impl for
    // a 1-element tuple, so `.call` does not type-check — the arity mismatch
    // is caught here, not at a distant `verify()`.
    let x = i32_ty.const_int(0_i32);
    let _ = head.call((x,));
}
