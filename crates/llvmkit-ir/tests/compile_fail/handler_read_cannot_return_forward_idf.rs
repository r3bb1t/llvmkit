//! llvmkit-specific lifetime check for PassManager.h pass invocation.

use llvmkit_ir::{DynBrand, ForwardIdfCalculator, FunctionPhases};

fn escape(phases: &mut FunctionPhases<'_, '_, '_, DynBrand>) {
    fn retain(frontier: ForwardIdfCalculator<'_, DynBrand>) -> ForwardIdfCalculator<'_, DynBrand> {
        frontier
    }

    let _ = phases.read(retain);
}

fn main() {}
