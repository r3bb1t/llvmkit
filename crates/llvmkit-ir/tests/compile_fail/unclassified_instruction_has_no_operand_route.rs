//! llvmkit-specific classification boundary. LLVM's User.h exposes
//! positional operand access without classifying the instruction.

use llvmkit_ir::instruction::state::Attached;
use llvmkit_ir::{
    DynBrand, Instruction, InstructionView, NonTerminator, OperandRole, Use, User, Value, user,
};

fn invalid(
    view: InstructionView<'_, DynBrand>,
    attached: Instruction<'_, Attached, DynBrand>,
    ordinary: NonTerminator<'_, DynBrand>,
    value: Value<'_, DynBrand>,
    occurrence: Use<'_, DynBrand>,
) {
    let _ = view.operand(0);
    let _ = view.operand_occurrences();
    let _ = attached.operand_use(0);
    let _ = ordinary.operand_target(OperandRole::Left);
    let _ = value.operand_occurrence(OperandRole::Left);
    let _ = value.users().unwrap().next().unwrap().operand(0);
    let _ = occurrence.index();
}

fn main() {}
