//! Shared phi/predecessor coherence core.
//!
//! [`check_phi_incoming`] is the single authoritative per-phi coherence
//! algorithm, factored out of the verifier so the parser can run the
//! *identical* check at end-of-function-parse without the two ever
//! drifting. It mirrors the phi checks in `Verifier::visitPHINode`
//! (`llvm/lib/IR/Verifier.cpp`): entry-count vs predecessor-count (with
//! multiplicity), predecessor membership, per-block multiplicity,
//! same-block/differing-value rejection, then incoming/result type
//! equality — **in that order**, so both callers report the same first
//! failure.
//!
//! The core is deliberately `self`-free and diagnostic-free: it returns a
//! [`PhiViolation`] carrying the raw `ValueSlot`/`TypeSlot` at fault, and each
//! caller maps the variant to its own rendered message (the verifier back
//! to its byte-identical `VerifierRule` diagnostics, the parser to a
//! source-located parse error).

use std::collections::HashMap;

use crate::Branded;
use crate::asm_writer::block_slot_label;
use crate::capability::Capability;
use crate::dominators::DominatorTree;
use crate::error::{BlockError, IrError, IrResult, PhiCoherenceViolation};
use crate::function::FunctionValue;
use crate::instruction::{InstructionKindData, InstructionView};
use crate::marker::Dyn;
use crate::module::{Module, ModuleBrand, ModuleRef, Unverified};
use crate::r#type::{Type, TypeSlot, TypeSlotAccess};
use crate::value::{IsValue, Value, ValueKindData, ValueSlot, ValueSlotAccess};
use crate::value_id::ValueId;

/// A single coherence violation for one phi, identified by the raw
/// `ValueSlot`/`TypeSlot` at fault. The verifier maps each variant back to
/// its existing `VerifierRule` diagnostic; the parser renders its own
/// source-located message. Check order (and therefore which variant a
/// malformed phi yields first) is fixed by [`check_phi_incoming`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PhiViolation {
    /// Incoming-entry count differs from the block's predecessor count
    /// (both counted with edge multiplicity).
    CountMismatch { entries: usize, preds: usize },
    /// An incoming entry names a block that is not a predecessor at all.
    NotAPredecessor { block: ValueSlot },
    /// More incoming entries claim `block` than there are CFG edges from
    /// it into the phi's block.
    TooManyFromBlock { block: ValueSlot },
    /// Two incoming entries for the same `block` carry different values.
    AmbiguousValues { block: ValueSlot },
    /// An incoming value's type differs from the phi's result type.
    IncomingTypeMismatch {
        block: ValueSlot,
        value_ty: TypeSlot,
    },
}

/// One phi's coherence against its block's predecessor multiset.
///
/// Single source of truth shared by the verifier (mapped to
/// `VerifierRule`) and the parser (mapped to a source-located parse
/// error) — the two cannot drift. `incoming` is `(value, predecessor
/// block)`; `preds` is the predecessor multiset (duplicate CFG edges
/// preserved); `value_ty_of` resolves an operand's type on demand.
///
/// Checks run in a fixed order — count, then predecessor membership,
/// then per-block multiplicity, then same-block/differing-value, then
/// incoming/result type — and the first failure is returned, so every
/// caller reports the same first violation.
pub(crate) fn check_phi_incoming<Incoming: Copy + Eq>(
    result_ty: TypeSlot,
    incoming: &[(Incoming, ValueSlot)],
    preds: &[ValueSlot],
    value_ty_of: &dyn Fn(Incoming) -> TypeSlot,
) -> Result<(), PhiViolation> {
    // Entry-count must equal predecessor-count (with multiplicity).
    if incoming.len() != preds.len() {
        return Err(PhiViolation::CountMismatch {
            entries: incoming.len(),
            preds: preds.len(),
        });
    }
    // Every incoming block must be a real predecessor of the phi's block
    // (with multiplicity).
    let mut pred_counts: HashMap<ValueSlot, u32> = HashMap::new();
    for p in preds {
        *pred_counts.entry(*p).or_insert(0) += 1;
    }
    let mut seen: HashMap<ValueSlot, Incoming> = HashMap::new();
    for &(val_id, block_id) in incoming {
        let Some(slot) = pred_counts.get_mut(&block_id) else {
            return Err(PhiViolation::NotAPredecessor { block: block_id });
        };
        if *slot == 0 {
            // Already exhausted -- more incoming than CFG edges from this
            // block.
            return Err(PhiViolation::TooManyFromBlock { block: block_id });
        }
        *slot -= 1;
        // Duplicate predecessor with differing values.
        if let Some(prev) = seen.insert(block_id, val_id)
            && prev != val_id
        {
            return Err(PhiViolation::AmbiguousValues { block: block_id });
        }
        // Incoming-value type must match phi result type.
        let val_ty = value_ty_of(val_id);
        if val_ty != result_ty {
            return Err(PhiViolation::IncomingTypeMismatch {
                block: block_id,
                value_ty: val_ty,
            });
        }
    }
    Ok(())
}

pub(super) fn valid_phi_result_type<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
    ty.is_integer()
        || ty.is_floating_point()
        || ty.is_pointer()
        || ty.is_vector()
        || ty.is_array()
        || (ty.is_struct() && ty.is_first_class())
}

/// The inline assembly arm of `Verifier::visitInstruction` (Verifier.cpp).
/// A phi's operands can only be used as values, never as a call target.
pub(super) fn check_phi_operand_kind<B: ModuleBrand, C: Capability>(
    module: ModuleRef<'_, B, C>,
    operand: ValueSlot,
) -> Result<(), PhiCoherenceViolation> {
    if matches!(module.value_data(operand).kind, ValueKindData::InlineAsm(_)) {
        return Err(PhiCoherenceViolation::InlineAssemblyOperand);
    }
    Ok(())
}

/// Validate an existing value at a PHI incoming edge before editing IR.
pub(super) fn check_incoming_availability<B: ModuleBrand, C: Capability>(
    dominators: &DominatorTree,
    function: ValueSlot,
    value: Value<'_, B, C>,
    predecessor: ValueSlot,
    target: ValueSlot,
) -> IrResult<()> {
    let slot = value.slot_trusting_same_module();
    check_phi_operand_kind(value.module, slot)?;
    if value
        .local_parent_function_id()
        .is_some_and(|owner| owner != function)
    {
        return Err(BlockError::BlockNotInFunction.into());
    }
    if let Ok(instruction) = InstructionView::try_from(value) {
        let block = instruction
            .parent_slot()
            .ok_or(IrError::InstructionHasNoParent)?;
        check_incoming_dominance(dominators, value.module, slot, block, predecessor, target)?;
    }
    Ok(())
}

/// Check the availability of an already admitted instruction.
pub(super) fn check_incoming_dominance<B: ModuleBrand, C: Capability>(
    dominators: &DominatorTree,
    module: ModuleRef<'_, B, C>,
    instruction: ValueSlot,
    definition: ValueSlot,
    predecessor: ValueSlot,
    target: ValueSlot,
) -> IrResult<()> {
    if dominators.dominates_phi_incoming(instruction, definition, predecessor, target) {
        return Ok(());
    }
    Err(IrError::PhiIncomingNotDominating {
        value_block: block_slot_label(module, definition),
        pred_block: block_slot_label(module, predecessor),
    })
}

/// A phi-coherence failure surfaced across the crate boundary.
///
/// Internal contract for llvmkit-asmparser; not public API, may change
/// without notice.
#[doc(hidden)]
#[derive(Branded)]
#[branded(Debug, Clone)]
pub struct PhiCoherenceError<B: ModuleBrand> {
    /// Storable, module-tagged id of the offending phi instruction, so the
    /// caller can anchor a diagnostic at that phi regardless of whether it is
    /// named or numbered. Tagged rather than a bare slot, so a phi of another
    /// module can never match the caller's.
    pub phi: ValueId<B>,
    /// The coherence rule that failed.
    pub violation: PhiCoherenceViolation,
}

/// Describe an internal violation using labels and types from its module.
/// The parser and pass editors use the same error text.
pub(crate) fn describe_phi_violation<B: ModuleBrand>(
    violation: PhiViolation,
    result_ty: TypeSlot,
    module: &Module<B, Unverified>,
) -> PhiCoherenceViolation {
    let module_ref = module.module_ref();
    match violation {
        PhiViolation::CountMismatch { entries, preds } => PhiCoherenceViolation::CountMismatch {
            entries,
            predecessors: preds,
        },
        PhiViolation::NotAPredecessor { block } => PhiCoherenceViolation::NotAPredecessor {
            block: block_slot_label(module_ref, block),
        },
        PhiViolation::TooManyFromBlock { block } => PhiCoherenceViolation::TooManyFromBlock {
            block: block_slot_label(module_ref, block),
        },
        PhiViolation::AmbiguousValues { block } => PhiCoherenceViolation::AmbiguousValues {
            block: block_slot_label(module_ref, block),
        },
        PhiViolation::IncomingTypeMismatch { block, value_ty } => {
            PhiCoherenceViolation::IncomingTypeMismatch {
                block: block_slot_label(module_ref, block),
                expected: Type::new(result_ty, module_ref).rendered(),
                found: Type::new(value_ty, module_ref).rendered(),
            }
        }
    }
}

/// Run the shared phi-coherence check over every phi in `function`,
/// recomputing the CFG predecessor multiset from the current
/// terminators.
///
/// Internal contract for llvmkit-asmparser; not public API, may change
/// without notice. The parser calls this at end-of-function-parse so it
/// applies the exact same coherence algorithm as the verifier. Returns
/// the first violation encountered (block order, then phi order).
#[doc(hidden)]
pub fn check_function_phi_coherence<'ctx, B: ModuleBrand, C: Capability>(
    module: &'ctx Module<B, Unverified>,
    function: FunctionValue<'ctx, Dyn, B, C>,
) -> Result<(), PhiCoherenceError<B>> {
    let ctx = module.core_ref().context();

    // Predecessor multiset per block: walk every block's terminator
    // successors and invert the edges (duplicate CFG edges preserved so
    // multiplicity matches the verifier's map).
    let mut predecessors: HashMap<ValueSlot, Vec<ValueSlot>> = HashMap::new();
    for block in function.basic_blocks() {
        let block_id = block.to_erased().slot_trusting_same_module();
        for succ in crate::cfg::successor_ids(&block) {
            predecessors.entry(succ).or_default().push(block_id);
        }
    }

    let value_ty_of = |id: ValueSlot| ctx.value_data(id).ty;

    for block in function.basic_blocks() {
        let block_id = block.to_erased().slot_trusting_same_module();
        let preds: &[ValueSlot] = predecessors
            .get(&block_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        for inst in block.instructions() {
            // Phi nodes are grouped at the top of the block; stop at the
            // first non-phi.
            let phi = match &inst.as_erased().data().kind {
                ValueKindData::Instruction(i) => match &i.kind {
                    InstructionKindData::Phi(p) => p,
                    _ => break,
                },
                _ => break,
            };
            // boundary (F2): Task 27
            // `function`'s type slot is read against `module`'s arena below
            // (`value_ty_of`, the renderer); nothing proves the two agree.
            let result_ty = inst.ty().slot_trusting_same_module();
            let incoming: Vec<(ValueSlot, ValueSlot)> = phi
                .incoming
                .borrow()
                .iter()
                .map(|(v, b)| (v.get(), *b))
                .collect();
            if let Err(violation) = check_phi_incoming(result_ty, &incoming, preds, &value_ty_of) {
                return Err(PhiCoherenceError {
                    phi: inst.to_erased().id(),
                    violation: describe_phi_violation(violation, result_ty, module),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{PhiViolation, check_phi_incoming};
    use crate::r#type::TypeSlot;
    use crate::value::ValueSlot;

    fn vid(n: usize) -> ValueSlot {
        ValueSlot::from_index(n)
    }

    fn tid(n: usize) -> TypeSlot {
        TypeSlot::from_index(n)
    }

    #[test]
    fn count_mismatch_reported_first() {
        let a = vid(1);
        let v = vid(2);
        let ty = tid(1);
        let ty_of = |_id: ValueSlot| ty;
        // One incoming entry, two predecessors.
        let r = check_phi_incoming(ty, &[(v, a)], &[a, a], &ty_of);
        assert!(matches!(
            r,
            Err(PhiViolation::CountMismatch {
                entries: 1,
                preds: 2
            })
        ));
    }

    #[test]
    fn incoming_block_not_a_predecessor() {
        let a = vid(1);
        let b = vid(3);
        let v = vid(2);
        let ty = tid(1);
        let ty_of = |_id: ValueSlot| ty;
        // Incoming claims block B, but only A is a predecessor.
        let r = check_phi_incoming(ty, &[(v, b)], &[a], &ty_of);
        assert!(matches!(r, Err(PhiViolation::NotAPredecessor { block }) if block == b));
    }

    #[test]
    fn too_many_incoming_from_one_block() {
        let a = vid(1);
        let b = vid(2);
        let v = vid(3);
        let ty = tid(1);
        let ty_of = |_id: ValueSlot| ty;
        // Preds [A, B] (count 2); both incoming entries claim A, so the
        // second exhausts A's slot -> too-many. (The count check passes:
        // 2 == 2, so this genuinely reaches the multiplicity check. Note
        // the brief's literal example preds=[A,A]/incoming=[(v,A)x3] would
        // trip the count check first, per the fixed check order.)
        let r = check_phi_incoming(ty, &[(v, a), (v, a)], &[a, b], &ty_of);
        assert!(matches!(r, Err(PhiViolation::TooManyFromBlock { block }) if block == a));
    }

    #[test]
    fn ambiguous_values_for_same_block() {
        let a = vid(1);
        let v1 = vid(2);
        let v2 = vid(3);
        let ty = tid(1);
        let ty_of = |_id: ValueSlot| ty;
        // Preds [A, A]; two entries from A carrying different values.
        let r = check_phi_incoming(ty, &[(v1, a), (v2, a)], &[a, a], &ty_of);
        assert!(matches!(r, Err(PhiViolation::AmbiguousValues { block }) if block == a));
    }

    #[test]
    fn incoming_type_mismatch() {
        let a = vid(1);
        let v = vid(2);
        let result_ty = tid(1);
        let value_ty = tid(2);
        // The incoming value has a different type from the phi result.
        let ty_of = |_id: ValueSlot| value_ty;
        let r = check_phi_incoming(result_ty, &[(v, a)], &[a], &ty_of);
        assert!(matches!(
            r,
            Err(PhiViolation::IncomingTypeMismatch { block, value_ty: got })
                if block == a && got == value_ty
        ));
    }

    #[test]
    fn valid_including_same_value_duplicate_over_multi_edge() {
        let a = vid(1);
        let v = vid(2);
        let ty = tid(1);
        let ty_of = |_id: ValueSlot| ty;
        // Preds [A, A] (a legal multi-edge, e.g. a switch with two cases
        // to the phi's block); a single value repeated once per edge is
        // well-formed.
        let r = check_phi_incoming(ty, &[(v, a), (v, a)], &[a, a], &ty_of);
        assert!(r.is_ok());
    }
}
