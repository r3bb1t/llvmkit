//! llvmkit-specific lifetime check for PassManager.h pass invocation.

use llvmkit_ir::{DynBrand, FunctionPhases, MemorySsaRead};

fn escape(phases: &mut FunctionPhases<'_, '_, '_, DynBrand>) {
    fn retain(memory: MemorySsaRead<'_, DynBrand>) -> MemorySsaRead<'_, DynBrand> {
        memory
    }

    let _ = phases.read(retain);
}

fn main() {}
