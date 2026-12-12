//! llvmkit-specific compile-fail (Doctrine D7), not a 1:1 LLVM test port.
//!
//! Closest upstream behaviour: `Verifier::visitGlobalValue` in
//! `lib/IR/Verifier.cpp` rejects a global value referenced from a different
//! module at runtime. llvmkit pushes the same cross-module provenance invariant
//! into the Rust type system: values carrying one [`Module`] brand cannot be
//! used as operands by an `IrBuilder` positioned in another branded module.
//!
//! The two modules are separated by *named brand types*, so the rejection is a
//! plain type mismatch (`Left` vs `Right`) rather than a region error.

use llvmkit_ir::{IrBuilder, Linkage, Module, ModuleBrand};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Left;
impl ModuleBrand for Left {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Right;
impl ModuleBrand for Right {}

fn main() {
    let left = Module::branded::<Left, _>("left").unwrap();
    let left_value = left.i64_type().const_int(1_i64);

    let mut right_module = Module::branded::<Right, _>("right").unwrap();
    let mut right_key = right_module.layout_token();
    let right = right_key.module();
    let function = right_key
        .globals()
        .add_typed_function::<i64, (), _>("f", Linkage::External)
        .unwrap()
        .as_function();
    let entry = right
        .resolve(function)
        .expect("live ID")
        .append_basic_block(&mut right_key, "entry")
        .expect("append block");
    let builder = IrBuilder::new_for::<i64>(&mut right_key)
        .try_position_at_end(entry)
        .unwrap();
    let _ = builder.int_add(left_value, left_value, "bad");
}
