//! llvmkit-specific compile-fail (Doctrine D7), not a 1:1 LLVM test port.
//!
//! Closest upstream behaviour: `Verifier::visitGlobalValue` in
//! `lib/IR/Verifier.cpp` rejects a global value referenced from a different
//! module at runtime. llvmkit pushes the same cross-module provenance
//! invariant into the Rust type system: a value produced by one branded
//! [`Module`] cannot be passed as a typed call argument to a builder
//! positioned in a differently branded [`Module`]. Mirrors the shape of
//! `cross_module_value_brand.rs` / `cross_module_select_arm.rs`, applied to
//! `call`'s `CallArgs` argument slot instead of `int_add` /
//! `select`.

use llvmkit_ir::{IrBuilder, Linkage, Module, ModuleBrand};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Left;
impl ModuleBrand for Left {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Right;
impl ModuleBrand for Right {}

fn main() {
    let left = Module::branded::<Left, _>("left").unwrap();
    let i32_ty = left.i32_type();
    let left_value = i32_ty.const_int(1_i32);

    let mut right_module = Module::branded::<Right, _>("right").unwrap();
    let mut right_key = right_module.layout_token();
    let right = right_key.module();
    let callee = right
        .resolve(
            right_key
                .globals()
                .add_typed_function::<i32, (i32,), _>("callee", Linkage::External)
                .unwrap(),
        )
        .expect("live ID");
    let caller = right_key
        .globals()
        .add_typed_function::<i32, (), _>("caller", Linkage::External)
        .unwrap();
    let entry = right
        .resolve(caller)
        .expect("live ID")
        .append_basic_block(&mut right_key, "entry")
        .expect("append block");
    let builder = IrBuilder::new_for::<i32>(&mut right_key)
        .try_position_at_end(entry)
        .unwrap();
    // `left_value` carries brand `Left`; `builder` is positioned in the
    // `Right`-branded module. Filling `callee`'s call-argument slot with a
    // foreign-module value is rejected.
    let _ = builder.call(callee, (left_value,), "bad");
}
