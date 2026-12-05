//! llvmkit-specific restriction: a module handler can request a function
//! analysis without acquiring a rewrite capability.

use llvmkit_ir::{DynBrand, Inspect, ModulePhases};

fn inspect(phases: &mut ModulePhases<'_, '_, '_, DynBrand, Inspect>) {
    let _ = phases.edit(|_| Ok(()));
}

fn main() {}
