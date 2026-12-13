//! llvmkit typestate compile-fail (D1, D8): a value minted from a
//! `Module<B, Verified>` is `ReadOnly`, and a `ReadOnly` handle has no setter —
//! even with another module's mutation token in hand.
//!
//! Before the capability parameter, `set_name` asked only for *a*
//! `&Module<B, Unverified>` token, and two modules that share a brand (every
//! `Module::dynamic` is `DynBrand`) type-check against each other's — so the
//! call below compiled, and only a run-time module-id assertion stood between
//! it and a verified module's IR. Now the handle's own capability decides:
//! `set_name` requires `C: CanMutate`, and a verified module's views are
//! `ReadOnly`.
//!
//! No upstream counterpart: `Value::setName` is a plain non-const method and
//! LLVM has no verified-module typestate.
use llvmkit_ir::{IrBuilder, Linkage, Module, NoFolder};

fn main() {
    let mut a_module = Module::dynamic("a").expect("create test module");
    let mut a_key = a_module.layout_token();
    let a = a_key.module();
    let i32_ty = a.i32_type();
    let f = a_key
        .globals()
        .add_function_dyn(
            "f",
            a.function_type_no_parameters(i32_ty)
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("f");
    let entry = a
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut a_key, "entry")
        .expect("append block");
    let b0 = IrBuilder::with_folder(&mut a_key, NoFolder)
        .try_position_at_end(entry)
        .expect("position");
    let sum = b0
        .int_add::<i32, _, _, _>(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "s")
        .expect("add");
    b0.ret(a.resolve(sum).expect("live ID")).expect("ret");
    let a = a_module.verify().expect("verifies");
    let mut b = Module::dynamic("b").expect("create test module");
    a.resolve(sum)
        .expect("live ID")
        .set_name(&mut b.layout_token(), "renamed");
}
