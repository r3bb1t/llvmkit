//! Shared stack-slot promotion utilities for mem2reg and SROA.

use llvmkit_ir::CastKind::{AddrSpaceCast, BitCast};
use llvmkit_ir::Classified::Inst;
use llvmkit_ir::InstructionKind::{Call, Cast, Gep, Load, Store};
use llvmkit_ir::{
    AllocaInst, Capability, IntrinsicId, IntrinsicInst, ModuleBrand, only_used_by_lifetime_markers,
    only_used_by_lifetime_markers_or_droppable_instructions,
};

/// Whether the allocation's current uses permit promotion to SSA values.
///
/// Mirrors `llvm::isAllocaPromotable` in `PromoteMemoryToRegister.cpp`.
/// The answer describes the current use list and should be recomputed after
/// changing it.
pub fn is_alloca_promotable<B: ModuleBrand, C: Capability>(
    allocation: AllocaInst<'_, B, C>,
) -> bool {
    let pointer = allocation.to_erased();
    let allocated_type = allocation.allocated_type();
    // An alloca is a local instruction value. Its LLVM users are instructions.
    // Metadata and debug records are tracked separately from LLVM operand uses.
    for user in pointer.users() {
        match user.classify() {
            Inst(Load(load)) => {
                if load.is_volatile() || user.ty() != allocated_type {
                    return false;
                }
            }
            Inst(Store(store)) => {
                let stored_value = store.value_operand();
                if stored_value.id() == pointer.id() || stored_value.ty() != allocated_type {
                    return false;
                }
                if store.is_volatile() {
                    return false;
                }
            }
            Inst(Call(call)) => {
                let Some(intrinsic) = IntrinsicInst::from_call(call) else {
                    return false;
                };
                if !intrinsic.is_lifetime_start_or_end()
                    && !intrinsic.is_droppable()
                    && intrinsic.intrinsic_id() != IntrinsicId::FAKE_USE
                {
                    return false;
                }
            }
            Inst(Cast(BitCast(cast))) => {
                if !only_used_by_lifetime_markers_or_droppable_instructions(cast.to_erased()) {
                    return false;
                }
            }
            Inst(Gep(gep)) => {
                if !gep.has_all_zero_indices() {
                    return false;
                }
                if !only_used_by_lifetime_markers_or_droppable_instructions(gep.to_erased()) {
                    return false;
                }
            }
            Inst(Cast(AddrSpaceCast(cast))) => {
                if !only_used_by_lifetime_markers(cast.to_erased()) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}
