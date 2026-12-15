//! llvmkit-specific. A vector GEP result retains its vector-of-pointers
//! shape. LLVM's ordinary load takes a scalar pointer as its address.

use llvmkit_ir::{
    GepInst, GepPointer, IrBuilder, IrBuilderFolder, ModuleBrand, OrdinaryPosition, ReadOnly,
    ReturnMarker,
};

fn load_from_vector_gep<'ctx, B, F, S, R>(
    builder: &IrBuilder<'_, 'ctx, B, F, S, R>,
    instruction: GepInst<'ctx, B, ReadOnly>,
) where
    B: ModuleBrand,
    F: IrBuilderFolder<'ctx, B>,
    S: OrdinaryPosition,
    R: ReturnMarker,
{
    let GepPointer::Vector(result) = instruction.result() else {
        return;
    };
    let _ = builder.int_load::<i32, _, _>(result, "");
}

fn main() {}
