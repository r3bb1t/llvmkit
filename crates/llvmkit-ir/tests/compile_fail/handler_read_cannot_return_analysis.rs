//! llvmkit-specific lifetime check for PassManager.h AnalysisManager::getResult.

use llvmkit_ir::{Dominators, DynBrand, FunctionPhases, IrResult};

fn escape(phases: &mut FunctionPhases<'_, '_, '_, DynBrand>) {
    fn retain(dom: Dominators<'_, DynBrand>) -> IrResult<Dominators<'_, DynBrand>> {
        Ok(dom)
    }
    let _ = phases.read(retain);
}

fn main() {}
