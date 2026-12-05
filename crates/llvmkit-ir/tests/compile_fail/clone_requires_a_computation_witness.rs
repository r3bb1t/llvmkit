//! No upstream counterpart. LLVM's Instruction::clone has no computation witness.

use llvmkit_ir::{DynBrand, FnPatch, InstructionView, PlacedInstruction};

fn clone<'m>(
    editor: &mut FnPatch<'m, '_, '_, DynBrand, ()>,
    instruction: InstructionView<'m, DynBrand>,
    anchor: PlacedInstruction<'m, DynBrand>,
) {
    let _ = editor.clone_computation_before(instruction, anchor, "copy");
}

fn main() {}
