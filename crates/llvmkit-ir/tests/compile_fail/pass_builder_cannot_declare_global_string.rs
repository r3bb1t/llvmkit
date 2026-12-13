//! llvmkit-specific. A function pass cannot insert a module declaration
//! through IRBuilderBase::CreateGlobalString and claim body-only edits.
use llvmkit_ir::{AddressSpace, FnReshape, IrResult, ModuleBrand};

fn insert<B: ModuleBrand>(mut reshape: FnReshape<'_, '_, '_, B, ()>) -> IrResult<()> {
    let anchor = reshape
        .function()
        .entry_block()
        .expect("coherent function body")
        .expect("definition")
        .placed_instructions()?
        .last()
        .expect("terminator");
    reshape
        .builder_before(anchor)?
        .global_string("text", "g", AddressSpace::DEFAULT)?;
    Ok(())
}

fn main() {}
