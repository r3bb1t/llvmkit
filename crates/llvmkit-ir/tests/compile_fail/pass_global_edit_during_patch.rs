//! llvmkit-specific. A module rewrite can declare globals between function
//! patches. Retaining a live patch excludes that declaration.
use llvmkit_ir::{IrResult, ModuleBrand, ModuleEditor};

fn declare<B: ModuleBrand>(mut rewrite: ModuleEditor<'_, B>) -> IrResult<()> {
    let mut functions = rewrite.patch_functions().expect("coherent function list");
    if let Some(patch) = functions.step().expect("coherent function cursor") {
        functions.globals().add_global("overlap", 0i32)?;
        let _ = patch.done();
    }
    Ok(())
}

fn main() {}
