//! No upstream counterpart. LLVM splits an edge by successor index.

use llvmkit_ir::{BrEdit, DynBrand, IntValue, SwitchEdit};

fn split(
    branch: &BrEdit<'_, '_, '_, '_, DynBrand, ()>,
    switch: &SwitchEdit<'_, '_, '_, '_, DynBrand, ()>,
    value: IntValue<'_, i32, DynBrand>,
) {
    let _ = branch.split_then("forward");
    let _ = switch.split_case(value, "forward");
}

fn main() {}
