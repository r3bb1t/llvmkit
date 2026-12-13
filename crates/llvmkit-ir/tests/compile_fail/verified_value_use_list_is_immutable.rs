//! llvmkit typestate compile-fail (D1, D8): reordering a value's use list is
//! a mutation, and a value a `Module<B, Verified>` mints is `ReadOnly`.
//!
//! Even a token from another module of this brand cannot turn a verified
//! value into a writable one. The capability is checked statically.
//!
//! No upstream counterpart: `Value::sortUseList` is a plain non-const method
//! and LLVM has no verified-module typestate.
use llvmkit_ir::{IrBuilder, Linkage, Module, NoFolder};

fn main() {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f = key
        .globals()
        .add_function_dyn(
            "f",
            m.function_type_no_parameters(i32_ty)
                .expect("valid function type"),
            Linkage::External,
        )
        .expect("f");
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::with_folder(&mut key, NoFolder)
        .try_position_at_end(entry)
        .expect("position");
    let one = i32_ty.const_int(1_i32);
    let sum = b.int_add::<i32, _, _, _>(one, one, "s").expect("add");
    b.ret(m.resolve(sum).expect("live ID")).expect("ret");
    let m = module.verify().expect("verifies");
    let mut other = Module::dynamic("other").expect("create test module");
    let _ = m
        .resolve(sum)
        .expect("live ID")
        .as_erased()
        .sort_use_list(&mut other.layout_token(), &[0]);
}
