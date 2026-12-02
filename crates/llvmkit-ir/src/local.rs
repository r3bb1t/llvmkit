//! Shared local transformation predicates.

use crate::attributes::AllocFnKind;
use crate::constant::{is_poison, is_undef_or_poison};
use crate::metadata::{MetadataId, StoredBrand};
use crate::pointer_analysis::strip_pointer_casts;
use crate::value::{Value, ValueKindData};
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
            Some(IntrinsicId::STACKSAVE | IntrinsicId::LAUNDER_INVARIANT_GROUP
                | IntrinsicId::ALLOW_RUNTIME_CHECK | IntrinsicId::ALLOW_UBSAN_CHECK) => true,
            Some(IntrinsicId::LIFETIME_START | IntrinsicId::LIFETIME_END) => {
                call.args().next().is_some_and(lifetime_marker_is_dead)
            }
            Some(IntrinsicId::ASSUME) if call.operand_bundles().all(|bundle| {
                matches!(bundle.tag(), OperandBundleTag::Custom(name) if name == "ignore")
            }) => condition().is_some_and(|value| !value.is_zero()),
            // ConstrainedOps.def names the constrained FP family. Read the
            // final argument as ConstrainedFPIntrinsic::getExceptionBehavior
            // (IntrinsicInst.cpp) does.
            Some(id) if id.base_name().starts_with("llvm.experimental.constrained.") => {
                call.args().next_back().is_some_and(permits_dead_fp_removal)
            }
            _ => allocation_kind.is_some_and(|kind| kind.contains(AllocFnKind::FREE))
                && call_parts
                    .and_then(|parts| parts.allocated_pointer(module))
                    .and_then(|value| Constant::try_from(value).ok())
                    .is_some_and(|constant| constant.is_null_value() || is_undef_or_poison(constant)),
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

fn lifetime_marker_is_dead<B: ModuleBrand, C: Capability>(pointer: Value<'_, B, C>) -> bool {
    if Constant::try_from(pointer).is_ok_and(is_poison) {
        return true;
    }

    // LifetimeIntrinsic::classof (IntrinsicInst.h) requires a CallInst.
    // Structural references that users() omits keep the marker live until
    // there is support for salvaging debug uses.
    let mut users = pointer.users();
    users.len() == pointer.num_uses()
        && users.all(|user| {
            matches!(user.classify(), Classified::Inst(InstructionKind::Call(_)))
                && matches!(
                    user.called_intrinsic(),
                    Some(IntrinsicId::LIFETIME_START | IntrinsicId::LIFETIME_END)
                )
        })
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
            .as_deref(),
        Some("fpexcept.ignore" | "fpexcept.maytrap")
    )
}
