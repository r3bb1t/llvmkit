//! No upstream counterpart. LLVM has no CFG edit plan or terminator witness.

use llvmkit_ir::{CfgEditPlan, CfgTerminator, DynBrand, InstructionView};

fn replace(
    plan: &mut CfgEditPlan<DynBrand>,
    instruction: InstructionView<'_, DynBrand>,
    replacement: CfgTerminator<DynBrand>,
) {
    plan.replace_terminator(instruction, replacement);
}

fn main() {}
