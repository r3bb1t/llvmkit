//! Conservative dead-code elimination transform.
//!
//! Mirrors the first scalar-cleanup slice of
//! `llvm/lib/Transforms/Scalar/DCE.cpp::eliminateDeadCode`: erase unused
//! instructions that are trivially side-effect-free, repeating until cascaded
//! dead operands are removed.

use super::IrResult;
use super::capability::Capability;
use super::instruction::{InstructionKind, InstructionView};
use super::module::ModuleBrand;
use super::pass_access::PatchBody;
use super::pass_handler::{BodyEditor, FunctionPhases, HandlerName, named_iterative_patch};
use super::pass_manager::FunctionPass;
use super::pass_pipeline::DCE;

struct DceName;

impl HandlerName for DceName {
    const NAME: &'static str = DCE.as_str();
}

/// Function transform that erases unused side-effect-free instructions.
pub fn dce<B: ModuleBrand>() -> impl FunctionPass<B, Access = PatchBody, Requires = ()> {
    named_iterative_patch::<B, _, DceName>(
        |phases: &mut FunctionPhases<'_, '_, '_, B, PatchBody>| phases.edit(erase_dead),
    )
}

fn erase_dead<B: ModuleBrand>(patch: &mut BodyEditor<'_, B>) -> IrResult<()> {
    let scope = patch.worklist();
    while let Some(inst) = scope.step() {
        if is_trivially_dead(&inst.as_view()) {
            patch.erase(&inst)?; // auto-pushes operand definitions and self-removes
        }
    }
    Ok(())
}

pub(crate) fn is_trivially_dead<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    view: &InstructionView<'ctx, B, C>,
) -> bool {
    if view.to_erased().has_uses() || view.is_terminator() {
        return false;
    }

    match view.kind() {
        // An unordered (non-volatile, NotAtomic-or-Unordered) load has no
        // memory-ordering side effects, so it is trivially dead — matches
        // `wouldInstructionBeTriviallyDead` via `LoadInst::isUnordered`
        // (an ordered atomic or volatile load is kept).
        Some(InstructionKind::Load(load)) => load.is_unordered(),
        Some(
            InstructionKind::Store(_)
            | InstructionKind::Fence(_)
            | InstructionKind::AtomicCmpXchg(_)
            | InstructionKind::AtomicRmw(_)
            | InstructionKind::Call(_)
            | InstructionKind::VaArg(_)
            | InstructionKind::LandingPad(_)
            | InstructionKind::CleanupPad(_)
            | InstructionKind::CatchPad(_),
        ) => false,
        Some(_) => true,
        None => false,
    }
}
