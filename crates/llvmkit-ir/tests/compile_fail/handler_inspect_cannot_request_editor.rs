//! llvmkit-specific capability check for PassManager.h pass invocation.

use llvmkit_ir::{BodyEditor, DynBrand, IrResult, inspect_function};

fn inspect(_: &mut BodyEditor<'_, DynBrand>) -> IrResult<()> {
    Ok(())
}

fn main() {
    let _ = inspect_function(inspect);
}
