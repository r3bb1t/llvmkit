//! llvmkit-specific. IRBuilderBase::CreateIntrinsic can insert a declaration,
//! which exceeds a function pass's authority.
use llvmkit_ir::{FnReshape, IntrinsicDescriptor, IntrinsicId, IrResult, ModuleBrand};

fn insert<B: ModuleBrand>(mut reshape: FnReshape<'_, '_, '_, B, ()>) -> IrResult<()> {
    let anchor = reshape
        .function()
        .entry_block()
        .expect("coherent function body")
        .expect("definition")
        .placed_instructions()?
        .last()
        .expect("terminator");
    let descriptor = IntrinsicDescriptor::<B>::new(IntrinsicId::DONOTHING, [])?;
    reshape
        .builder_before(anchor)?
        .intrinsic_call(&descriptor, &[], "")?;
    Ok(())
}

fn main() {}
