//! llvmkit typestate compile-fail (D1, D8) — Task 25's stop condition.
//!
//! Under `DynBrand`, a second unverified module's token used to unlock a
//! verified module: `a.resolve(g)?.set_linkage(&b, …)` changed `a` while its type
//! still said `Verified`. A `Module<B, Verified>` now mints `ReadOnly` handles,
//! and a `ReadOnly` handle has no mutators.
use llvmkit_ir::{Linkage, Module};

fn main() {
    let mut a = Module::dynamic("a").expect("create test module");
    let global = a
        .layout_token()
        .globals()
        .add_global("g", 0i32)
        .expect("global");
    let a = a.verify().expect("verifies");
    a.resolve(global)
        .expect("live ID")
        .set_linkage(Linkage::Internal);
}
