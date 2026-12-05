//! llvmkit-specific lifetime check for PassManager.h pass invocation.

use llvmkit_ir::{AAResults, DynBrand, FunctionPhases};

fn escape(phases: &mut FunctionPhases<'_, '_, '_, DynBrand>) {
    fn retain(alias: AAResults<'_, DynBrand>) -> AAResults<'_, DynBrand> {
        alias
    }

    let _ = phases.read(retain);
}

fn main() {}
