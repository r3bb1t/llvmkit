//! Shared stack-slot promotion utilities for mem2reg and SROA.

use std::collections::HashSet;

use llvmkit_ir::CastKind::{AddrSpaceCast, BitCast};
use llvmkit_ir::Classified::Inst;
use llvmkit_ir::InstructionKind::{Call, Cast, Gep, Load, Store};
use llvmkit_ir::{
    AllocaInst, BlockError, BlockId, Capability, Dyn, ForwardIdfCalculator, FunctionCfg,
    FunctionValue, IntrinsicId, IntrinsicInst, IrError, IrResult, ModuleBrand, ReadOnly,
    only_used_by_lifetime_markers, only_used_by_lifetime_markers_or_droppable_instructions,
};

/// Whether the allocation's current uses permit promotion to SSA values.
///
/// Mirrors `llvm::isAllocaPromotable` in `PromoteMemoryToRegister.cpp`.
/// The answer describes the current use list and should be recomputed after
/// changing it.
///
/// # Errors
///
/// Refuses a retired allocation or an interrupted owner.
pub fn is_alloca_promotable<B: ModuleBrand, C: Capability>(
    allocation: AllocaInst<'_, B, C>,
) -> IrResult<bool> {
    let pointer = allocation.to_erased();
    let users = pointer.users()?;
    let allocated_type = allocation.allocated_type();
    // An alloca is a local instruction value. Its LLVM users are instructions.
    // Metadata and debug records are tracked separately from LLVM operand uses.
    for user in users {
        match user.classify() {
            Inst(Load(load)) => {
                if load.is_volatile() || user.ty() != allocated_type {
                    return Ok(false);
                }
            }
            Inst(Store(store)) => {
                let stored_value = store.value_operand();
                if stored_value.id() == pointer.id() || stored_value.ty() != allocated_type {
                    return Ok(false);
                }
                if store.is_volatile() {
                    return Ok(false);
                }
            }
            Inst(Call(call)) => {
                let Some(intrinsic) = IntrinsicInst::from_call(call) else {
                    return Ok(false);
                };
                if !intrinsic.is_lifetime_start_or_end()
                    && !intrinsic.is_droppable()
                    && intrinsic.intrinsic_id() != IntrinsicId::FAKE_USE
                {
                    return Ok(false);
                }
            }
            Inst(Cast(BitCast(cast))) => {
                if !only_used_by_lifetime_markers_or_droppable_instructions(cast.to_erased()) {
                    return Ok(false);
                }
            }
            Inst(Gep(gep)) => {
                if !gep.has_all_zero_indices() {
                    return Ok(false);
                }
                if !only_used_by_lifetime_markers_or_droppable_instructions(gep.to_erased()) {
                    return Ok(false);
                }
            }
            Inst(Cast(AddrSpaceCast(cast))) => {
                if !only_used_by_lifetime_markers(cast.to_erased()) {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// Find the pruned phi placement for a promotable allocation from the current
/// verified read. `None` means the uses prevent promotion. An empty list of
/// placements means the allocation is eligible and the frontier adds no phis.
///
/// This computes the general SSA placement step of `PromoteMem2Reg::run`
/// after `ComputeLiveInBlocks`. It returns blocks in frontier order. The
/// single-store and single-block rewrites run before this step in LLVM.
///
/// # Errors
///
/// Refuses allocations outside the calculator's function, including detached
/// allocations and allocations from another module.
pub fn alloca_phi_blocks<'read, B: ModuleBrand>(
    allocation: AllocaInst<'read, B, ReadOnly>,
    frontier: &ForwardIdfCalculator<'read, B>,
) -> IrResult<Option<Vec<BlockId<Dyn, B>>>> {
    let cfg = frontier.cfg();
    let module = allocation.as_view().module();
    let function = module
        .try_view(cfg.function())
        .ok_or(IrError::ForeignValueId)?;
    let label = allocation
        .as_view()
        .parent()?
        .and_then(|block| module.try_view(block))
        .ok_or(IrError::InstructionHasNoParent)?;
    function
        .basic_block(label.to_erased())
        .ok_or(BlockError::BlockNotInFunction)?;

    if !is_alloca_promotable(allocation)? {
        return Ok(None);
    }

    let mut definitions = HashSet::new();
    let mut uses = Vec::new();
    for user in allocation.to_erased().users()? {
        // AllocaInfo::AnalyzeAlloca sees this list after removeIntrinsicUsers.
        // The read phase can omit those uses without editing the IR.
        match user.classify() {
            Inst(Store(_)) => {
                definitions.insert(user.parent()?.ok_or(IrError::InstructionHasNoParent)?);
            }
            Inst(Load(_)) => {
                uses.push(user.parent()?.ok_or(IrError::InstructionHasNoParent)?);
            }
            _ => {}
        }
    }

    let live_in = compute_live_in_blocks(allocation, function, cfg, &definitions, uses)?;
    frontier.calculate_pruned(&definitions, &live_in).map(Some)
}

// PromoteMem2Reg::ComputeLiveInBlocks in PromoteMemoryToRegister.cpp.
fn compute_live_in_blocks<'read, B: ModuleBrand>(
    allocation: AllocaInst<'read, B, ReadOnly>,
    function: FunctionValue<'read, Dyn, B, ReadOnly>,
    cfg: &FunctionCfg<'read, B>,
    definitions: &HashSet<BlockId<Dyn, B>>,
    mut worklist: Vec<BlockId<Dyn, B>>,
) -> IrResult<HashSet<BlockId<Dyn, B>>> {
    let pointer = allocation.to_erased().id();
    let module = function.module();
    let mut index = 0;
    'using_blocks: while let Some(&block) = worklist.get(index) {
        if definitions.contains(&block) {
            let label = module.try_view(block).ok_or(IrError::ForeignValueId)?;
            let block = function
                .basic_block(label.to_erased())
                .ok_or(BlockError::BlockNotInFunction)?;
            for instruction in block.instructions()? {
                match instruction.classify() {
                    Inst(Store(store)) if store.pointer().as_erased().id() == pointer => {
                        // LLVM swaps in the last entry and rechecks this index.
                        worklist.swap_remove(index);
                        continue 'using_blocks;
                    }
                    Inst(Load(load)) if load.pointer().as_erased().id() == pointer => break,
                    _ => {}
                }
            }
        }
        index += 1;
    }

    let mut live_in = HashSet::new();
    while let Some(block) = worklist.pop() {
        if !live_in.insert(block) {
            continue;
        }
        for predecessor in cfg.predecessors(block) {
            if definitions.contains(&predecessor) {
                continue;
            }
            worklist.push(predecessor);
        }
    }
    Ok(live_in)
}
