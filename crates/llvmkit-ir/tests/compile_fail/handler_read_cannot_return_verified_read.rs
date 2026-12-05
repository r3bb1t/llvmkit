//! llvmkit-specific lifetime check for PassManager.h pass invocation.

use llvmkit_ir::{DynBrand, ModulePhases, VerifiedRead};

fn escape(phases: &mut ModulePhases<'_, '_, '_, DynBrand>) {
    fn retain(read: VerifiedRead<'_, DynBrand>) -> VerifiedRead<'_, DynBrand> {
        read
    }

    let _ = phases.read(retain);
}

fn main() {}
