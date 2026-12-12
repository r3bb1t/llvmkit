//! llvmkit-specific compile-fail (Doctrine D7), not a 1:1 LLVM test port.
//!
//! Closest upstream behaviour: `Verifier::visitTerminator` / successor checks in
//! `lib/IR/Verifier.cpp` reject malformed cross-function or cross-module control
//! flow at runtime. llvmkit pushes the module-provenance part into the Rust type
//! system: a branch target carrying one [`Module`] brand cannot be used by an
//! `IrBuilder` positioned in another branded [`Module`].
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
    let mut left_owner = Module::branded::<Left, _>("left").unwrap();
    let mut left_layout = left_owner.layout_token();
    let left = left_layout.module();
    let f = left_layout
        .globals()
        .add_typed_function::<(), (), _>("left_f", Linkage::External)
        .unwrap()
        .as_function();
    let left_target = left
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut left_layout, "target")
        .expect("append block");

    let mut right_module = Module::branded::<Right, _>("right").unwrap();
    let mut right_key = right_module.layout_token();
    let right = right_key.module();
    let f = right_key
        .globals()
        .add_typed_function::<(), (), _>("right_f", Linkage::External)
        .unwrap()
        .as_function();
    let entry = right
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut right_key, "entry")
        .expect("append block");
    let builder = IrBuilder::new_for::<()>(&mut right_key)
        .try_position_at_end(entry)
        .unwrap();
    let _ = builder.br(left_target);
}
