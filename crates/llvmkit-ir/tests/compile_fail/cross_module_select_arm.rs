//! llvmkit-specific compile-fail (Doctrine D7), not a 1:1 LLVM test port.
//!
//! Closest upstream behaviour: `Verifier::visitSelectInst` in
//! `lib/IR/Verifier.cpp` checks select operand type consistency at runtime, and
//! `Verifier::visitGlobalValue` rejects values referenced from a different module.
//! llvmkit pushes the module-provenance part into the Rust type system: both
//! select arms must carry the builder module's brand.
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
    let mut left_module = Module::branded::<Left, _>("left").unwrap();
    let mut left_key = left_module.layout_token();
    let left = left_key.module();
    let i32_ty = left.i32_type();
    let f = left_key
        .globals()
        .add_typed_function::<i32, (), _>("left_f", Linkage::External)
        .unwrap()
        .as_function();
    let entry = left
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut left_key, "entry")
        .expect("append block");
    let left_builder = IrBuilder::new_for::<i32>(&mut left_key)
        .try_position_at_end(entry)
        .unwrap();
    let left_arm = left_builder
        .resolve(
            left_builder
                .int_add(i32_ty.const_int(1_i32), i32_ty.const_int(2_i32), "left")
                .unwrap(),
        )
        .expect("live ID");

    let mut right_module = Module::branded::<Right, _>("right").unwrap();
    let mut right_key = right_module.layout_token();
    let right = right_key.module();
    let i1_ty = right.bool_type();
    let i32_ty = right.i32_type();
    let cond = i1_ty.const_int(true);
    let f = right_key
        .globals()
        .add_typed_function::<i32, (), _>("f", Linkage::External)
        .unwrap()
        .as_function();
    let entry = right
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut right_key, "entry")
        .expect("append block");
    let builder = IrBuilder::new_for::<i32>(&mut right_key)
        .try_position_at_end(entry)
        .unwrap();
    let right_arm = builder
        .int_add(i32_ty.const_int(3_i32), i32_ty.const_int(4_i32), "right")
        .unwrap();
    let right_arm = builder.resolve(right_arm).expect("live ID");
    let _ = builder.select(cond, left_arm, right_arm, "bad");
}
