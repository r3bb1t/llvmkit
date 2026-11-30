//! llvmkit-specific scope check for PassManager.h function pass invocation.

use llvmkit_ir::{DynBrand, IrResult, ModuleView, inspect_function};

fn inspect(_: ModuleView<'_, DynBrand>) -> IrResult<()> {
    Ok(())
}

fn main() {
    let _ = inspect_function(inspect);
}
