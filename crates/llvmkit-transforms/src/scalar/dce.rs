//! Local dead-code elimination.
//!
//! Uses the scan and deferred worklist from
//! `llvm/lib/Transforms/Scalar/DCE.cpp::eliminateDeadCode`.

use std::collections::HashSet;
use std::iter::from_fn;

use llvmkit_ir::pass_handler::{BodyEditor, FunctionPhases, HandlerName, named_iterative_patch};
use llvmkit_ir::passes::pass_pipeline::DCE;
use llvmkit_ir::{
    FunctionPass, InstructionView, IrResult, ModuleBrand, PatchBody, User,
    is_trivially_dead_after_debug_salvage,
};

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
    let module = patch.module();
    let attached = |id| {
        let definition = InstructionView::try_from(module.try_view(id)?).ok()?;
        definition.parent()?;
        definition.as_non_terminator()
    };
    let mut pending = Vec::new();
    let mut queued = HashSet::new();

    // DCE.cpp::eliminateDeadCode visits the original instructions in order
    // and drains the newly dead definitions afterwards, in LIFO order.
    let mut original = patch.body_instructions()?;
    while let Some(instruction) = original
        .find(|instruction| !queued.contains(&instruction.to_erased().id()))
        .or_else(|| {
            from_fn(|| pending.pop()).find_map(|id| {
                queued.remove(&id);
                attached(id)
            })
        })
    {
        let view = instruction.as_view();
        if !is_trivially_dead_after_debug_salvage(&view) {
            continue;
        }
        let mut previously_seen = HashSet::new();
        let operands: Vec<_> = (0..view.operand_count())
            .rev()
            .filter_map(|index| {
                view.operand(index)
                    .map(|operand| operand.resolve_global_reference().id())
            })
            .filter(|operand| previously_seen.insert(*operand))
            .collect();
        if !patch.erase_trivially_dead(&instruction)? {
            continue;
        }
        // The last occurrence of an operand is where LLVM's setOperand loop
        // can make it use-empty. Visit those occurrences in original order.
        for operand in operands.into_iter().rev() {
            if let Some(definition) = attached(operand)
                && is_trivially_dead_after_debug_salvage(&definition.as_view())
                && queued.insert(operand)
            {
                pending.push(operand);
            }
        }
    }
    Ok(())
}
