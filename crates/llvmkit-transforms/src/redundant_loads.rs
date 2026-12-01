//! Same-block load elimination using MemorySSA clobber queries.

use std::collections::{HashMap, HashSet};

use llvmkit_ir::atomic_ordering::AtomicOrdering::NotAtomic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::instruction::{Classified::Inst, InstructionKind::Load};
use llvmkit_ir::pass_handler::{BodyEditor, inspect_then_patch};
use llvmkit_ir::{
    FunctionPass, InstructionView, IrError, IrResult, MemorySsaRead, ModuleBrand, PatchBody,
    ValueCategory, ValueId,
};

struct LoadReplacement<B: ModuleBrand> {
    redundant: ValueId<B>,
    previous: ValueId<B>,
}

/// Eliminate a repeated ordinary load within a block when both loads read
/// the same memory version at the same allocation or global address and have
/// the same IR type. Loads with attachments are left for a pass that combines
/// metadata.
pub fn eliminate_redundant_loads<B: ModuleBrand>()
-> impl FunctionPass<B, Access = PatchBody, Requires = ()> {
    inspect_then_patch(plan::<B>, apply::<B>)
}

fn plan<B: ModuleBrand>(memory: MemorySsaRead<'_, B>) -> IrResult<Option<Vec<LoadReplacement<B>>>> {
    let mut replacements = Vec::new();
    for block in memory.function().basic_blocks() {
        if !memory.is_reachable_from_entry(block) {
            continue;
        }
        let mut available = HashMap::new();
        for instruction in block.instructions() {
            let Inst(Load(load)) = instruction.classify() else {
                continue;
            };
            if load.is_volatile()
                || load.ordering() != NotAtomic
                || !instruction.metadata().is_empty()
            {
                continue;
            }
            let pointer = load.pointer().as_erased().resolve_global_reference();
            if pointer.category() != ValueCategory::GlobalVariable
                && !InstructionView::try_from(pointer)
                    .is_ok_and(|definition| definition.opcode() == Opcode::Alloca)
            {
                continue;
            }
            let Some(clobber) = memory.load_clobber(instruction)? else {
                continue;
            };
            let loaded_type = load.loaded_ty();
            let current = instruction.to_erased().id();
            // Mirrors the available-load lookup in EarlyCSE::processNode for
            // this subset. Retain the first load while its clobber matches.
            let loads = available.entry(pointer.id()).or_insert_with(Vec::new);
            match loads.iter_mut().find(|(ty, _, _)| *ty == loaded_type) {
                Some((_, previous, earlier_clobber)) if *earlier_clobber == clobber => {
                    replacements.push(LoadReplacement {
                        redundant: current,
                        previous: *previous,
                    });
                }
                Some(entry) => *entry = (loaded_type, current, clobber),
                None => loads.push((loaded_type, current, clobber)),
            }
        }
    }
    Ok((!replacements.is_empty()).then_some(replacements))
}

fn apply<B: ModuleBrand>(
    editor: &mut BodyEditor<'_, B>,
    replacements: Vec<LoadReplacement<B>>,
) -> IrResult<()> {
    let targets: HashSet<_> = replacements.iter().map(|edit| edit.redundant).collect();
    let instructions: HashMap<_, _> = editor
        .body_instructions()
        .map(|instruction| (instruction.as_view().to_erased().id(), instruction))
        .filter(|(id, _)| targets.contains(id))
        .collect();
    for replacement in replacements {
        let target = instructions
            .get(&replacement.redundant)
            .ok_or(IrError::InstructionHasNoParent)?;
        editor.replace_all_uses(&target.as_view(), replacement.previous)?;
        editor.erase(target)?;
    }
    Ok(())
}
