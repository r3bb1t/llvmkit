//! Shared local transformation predicates.

mod debug_salvage;

pub(crate) use debug_salvage::salvage_debug_info;

use crate::analysis::value_tracking::pointer_analysis::strip_pointer_casts;
use crate::attributes::AllocFnKind;
use crate::constant::{is_poison, is_undef_or_poison};
use crate::metadata::{MetadataId, StoredBrand};
use crate::value::{Value, ValueKindData, ValueSlotAccess, ValueUse};
use crate::{
    AttrKind, Capability, Classified, Constant, ConstantIntValue, GlobalVariable, InstructionKind,
    InstructionView, IntDyn, IntrinsicId, ModRefInfo, ModuleBrand, OperandBundleTag,
};

/// Whether an unused instruction can be removed by local cleanup.
pub fn is_trivially_dead<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    view: &InstructionView<'ctx, B, C>,
) -> bool {
    if view.to_erased().has_uses() {
        return false;
    }
    would_be_trivially_dead(view, DebugUses::Keep)
}

/// Whether DCE can erase this instruction after salvaging its debug records.
pub fn is_trivially_dead_after_debug_salvage<B: ModuleBrand, C: Capability>(
    instruction: &InstructionView<'_, B, C>,
) -> bool {
    let value = instruction.to_erased();
    let uses = value
        .module
        .context()
        .use_list_of(value.slot_trusting_same_module())
        .borrow();
    if uses
        .iter()
        .any(|edge| !matches!(edge, ValueUse::DebugRecord { .. }))
    {
        return false;
    }
    would_be_trivially_dead(instruction, DebugUses::Salvage)
        && (uses.is_empty() || debug_salvage::can_salvage(instruction))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DebugUses {
    Keep,
    Salvage,
}

fn would_be_trivially_dead<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    view: &InstructionView<'ctx, B, C>,
    debug_uses: DebugUses,
) -> bool {
    // Local.cpp::wouldInstructionBeTriviallyDead keeps every EH pad.
    let Classified::Inst(kind) = view.classify() else {
        return false;
    };
    if matches!(
        kind,
        InstructionKind::LandingPad(_)
            | InstructionKind::CleanupPad(_)
            | InstructionKind::CatchPad(_)
    ) {
        return false;
    }

    let writes = matches!(view.memory_mod_ref(), ModRefInfo::Mod | ModRefInfo::ModRef);
    if let InstructionKind::Call(call) = kind {
        let intrinsic = view.called_intrinsic();
        // Local.cpp::wouldInstructionBeTriviallyDead retains DbgLabelInst
        // when getLabel() returns its DILabel. Keep legacy labels until they
        // are upgraded to records, including unmodeled metadata operands.
        if intrinsic == Some(IntrinsicId::DBG_LABEL) {
            return false;
        }
        let call_parts = view.call_parts();
        let module = view.to_erased().module;
        let allocation_kind = call_parts.and_then(|parts| parts.allocation_kind(module));
        if allocation_kind.is_some_and(|kind| kind.contains(AllocFnKind::ALLOC)) {
            return true;
        }
        let condition = || {
            let argument = call.args().next()?;
            ConstantIntValue::<IntDyn, B, C>::try_from(Constant::try_from(argument).ok()?)
                .ok()
                .map(|integer| integer.ap_int())
        };
        if !call.has_fn_attr(AttrKind::WillReturn) {
            return match intrinsic {
                Some(IntrinsicId::EXPERIMENTAL_GUARD) => {
                    condition().is_some_and(|value| value.is_one())
                }
                Some(
                    IntrinsicId::WASM_TRUNC_SIGNED
                    | IntrinsicId::WASM_TRUNC_UNSIGNED
                    | IntrinsicId::PTRAUTH_AUTH
                    | IntrinsicId::PTRAUTH_RESIGN,
                ) => true,
                _ => false,
            };
        }
        if !writes && call.has_fn_attr(AttrKind::NoUnwind) {
            return true;
        }
        return match intrinsic {
            Some(
                IntrinsicId::STACKSAVE
                | IntrinsicId::LAUNDER_INVARIANT_GROUP
                | IntrinsicId::ALLOW_RUNTIME_CHECK
                | IntrinsicId::ALLOW_UBSAN_CHECK,
            ) => true,
            Some(IntrinsicId::LIFETIME_START | IntrinsicId::LIFETIME_END) => call
                .args()
                .next()
                .is_some_and(|pointer| lifetime_marker_is_dead(pointer, debug_uses)),
            Some(IntrinsicId::ASSUME)
                if call
                    .operand_bundles()
                    .all(|bundle| matches!(bundle.tag(), OperandBundleTag::Ignore)) =>
            {
                condition().is_some_and(|value| !value.is_zero())
            }
            // ConstrainedOps.def names the constrained FP family. Read the
            // final argument as ConstrainedFPIntrinsic::getExceptionBehavior
            // (IntrinsicInst.cpp) does.
            Some(id) if id.is_constrained_floating_point() => {
                call.args().next_back().is_some_and(permits_dead_fp_removal)
            }
            _ => {
                allocation_kind.is_some_and(|kind| kind.contains(AllocFnKind::FREE))
                    && call_parts
                        .and_then(|parts| parts.allocated_pointer(module))
                        .and_then(|value| Constant::try_from(value).ok())
                        .is_some_and(|constant| {
                            constant.is_null_value() || is_undef_or_poison(constant)
                        })
            }
        };
    }

    if !writes {
        return true;
    }
    // Unused, non-volatile ordered loads from immutable globals can also go.
    matches!(kind, InstructionKind::Load(load) if !load.is_volatile()
        && GlobalVariable::try_from(strip_pointer_casts(load.pointer().as_erased()))
            .is_ok_and(GlobalVariable::is_constant))
}

fn lifetime_marker_is_dead<B: ModuleBrand, C: Capability>(
    pointer: Value<'_, B, C>,
    debug_uses: DebugUses,
) -> bool {
    if Constant::try_from(pointer).is_ok_and(is_poison) {
        return true;
    }

    // LifetimeIntrinsic::classof (IntrinsicInst.h) requires a CallInst.
    // LifetimeIntrinsic::classof only sees LLVM Use edges. DCE can salvage
    // direct debug-record references when it deletes the referenced pointer.
    let use_count = pointer
        .module
        .context()
        .use_list_of(pointer.slot_trusting_same_module())
        .borrow()
        .iter()
        .filter(|edge| {
            debug_uses == DebugUses::Keep || !matches!(edge, ValueUse::DebugRecord { .. })
        })
        .count();
    let mut users = pointer.users();
    users.len() == use_count
        && users.all(|user| {
            matches!(user.classify(), Classified::Inst(InstructionKind::Call(_)))
                && matches!(
                    user.called_intrinsic(),
                    Some(IntrinsicId::LIFETIME_START | IntrinsicId::LIFETIME_END)
                )
        })
}

#[derive(Clone, Copy)]
enum FloatingPointExceptionBehavior {
    Ignore,
    MayTrap,
    Strict,
}

impl FloatingPointExceptionBehavior {
    // FPEnv.cpp::convertStrToExceptionBehavior decodes the metadata spelling.
    fn from_metadata(spelling: &str) -> Option<Self> {
        match spelling {
            "fpexcept.ignore" => Some(Self::Ignore),
            "fpexcept.maytrap" => Some(Self::MayTrap),
            "fpexcept.strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

fn permits_dead_fp_removal<B: ModuleBrand, C: Capability>(operand: Value<'_, B, C>) -> bool {
    let ValueKindData::MetadataAsValue(slot) = operand.data().kind else {
        return false;
    };
    let metadata = MetadataId::<StoredBrand>::from_raw(operand.module.id(), slot);
    matches!(
        operand
            .module
            .module()
            .metadata_string_value(metadata)
            .as_deref()
            .and_then(FloatingPointExceptionBehavior::from_metadata),
        Some(FloatingPointExceptionBehavior::Ignore | FloatingPointExceptionBehavior::MayTrap)
    )
}
