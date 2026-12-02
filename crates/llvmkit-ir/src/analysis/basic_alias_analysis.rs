//! Initial, non-recursive guards of LLVM's `BasicAAResult::aliasCheck`.

use crate::analysis::alias_analysis::AliasResult;
use crate::analysis::memory_location::{LocationExtent, LocationSize, MemoryLocation};
use crate::analysis::value_tracking::pointer_analysis::{
    GepOperator, MAX_LOOKUP_SEARCH_DEPTH, decompose_constant_gep, is_argument_or_argument_like,
    is_identified_function_local, is_identified_object, strip_pointer_casts_for_alias_analysis,
    underlying_object,
};
use crate::attributes::AttrKind;
use crate::constant::{Constant, is_undef_or_poison, null_pointer_address_space};
use crate::module::ModuleBrand;
use crate::pass_context::FunctionView;
use crate::{AddrSpace, AddressSpace, IrError, IrResult, ReadOnly, Value};

// The caller has admitted both locations to the same verified function.
// This query has the initial SimpleAAQueryInfo policy: no cross-iteration
// comparison and no recursive queries.
pub(crate) fn alias<A: AddrSpace, Other: AddrSpace, B: ModuleBrand>(
    function: FunctionView<'_, B>,
    left: &MemoryLocation<'_, A, B>,
    right: &MemoryLocation<'_, Other, B>,
) -> IrResult<AliasResult> {
    if left.size().is_zero() || right.size().is_zero() {
        return Ok(AliasResult::No);
    }

    let left_size = left.size();
    let right_size = right.size();
    let module = function.module();
    let left = module
        .try_view(left.pointer())
        .ok_or(IrError::ForeignValueId)?;
    let right = module
        .try_view(right.pointer())
        .ok_or(IrError::ForeignValueId)?;
    let address_space = left.ty().address_space();
    let same_address_space = address_space == right.ty().address_space();
    let left = strip_pointer_casts_for_alias_analysis(left.as_erased());
    let right = strip_pointer_casts_for_alias_analysis(right.as_erased());

    // In LLVM isa<UndefValue> includes PoisonValue.
    if Constant::try_from(left).is_ok_and(is_undef_or_poison)
        || Constant::try_from(right).is_ok_and(is_undef_or_poison)
    {
        return Ok(AliasResult::No);
    }
    // isValueEqualInPotentialCycles stops at identity for the root query.
    if left.id() == right.id() {
        return Ok(AliasResult::Must);
    }

    let left_object = underlying_object(left, MAX_LOOKUP_SEARCH_DEPTH);
    let right_object = underlying_object(right, MAX_LOOKUP_SEARCH_DEPTH);
    // NullPointerIsDefined treats null as potentially valid outside AS0 or
    // when the function declares null_pointer_is_valid.
    for object in [left_object, right_object] {
        if null_pointer_address_space(object) == Some(AddressSpace::DEFAULT)
            && !function
                .as_function()
                .has_fn_attribute(AttrKind::NullPointerIsValid)
        {
            return Ok(AliasResult::No);
        }
    }

    if left_object.id() != right_object.id() {
        if is_identified_object(left_object) && is_identified_object(right_object) {
            return Ok(AliasResult::No);
        }
        if (is_argument_or_argument_like(left_object) && is_identified_function_local(right_object))
            || (is_argument_or_argument_like(right_object)
                && is_identified_function_local(left_object))
        {
            return Ok(AliasResult::No);
        }
    }
    if same_address_space {
        return Ok(alias_constant_gep(
            function,
            address_space,
            left,
            left_size,
            right,
            right_size,
        ));
    }
    Ok(AliasResult::May)
}

// BasicAAResult::aliasGEP, limited to fixed extents and an identical
// decomposed base. Keep the subtraction at the DataLayout index width.
fn alias_constant_gep<B: ModuleBrand>(
    function: FunctionView<'_, B>,
    address_space: AddressSpace,
    left: Value<'_, B, ReadOnly>,
    left_size: LocationSize,
    right: Value<'_, B, ReadOnly>,
    right_size: LocationSize,
) -> AliasResult {
    if GepOperator::of(left).is_none() && GepOperator::of(right).is_none() {
        return AliasResult::May;
    }
    let (LocationExtent::Exact(left_extent), LocationExtent::Exact(right_extent)) =
        (left_size.extent(), right_size.extent())
    else {
        return AliasResult::May;
    };
    let (Some(left_bytes), Some(right_bytes)) =
        (left_extent.fixed_value(), right_extent.fixed_value())
    else {
        return AliasResult::May;
    };
    let layout = function.module().data_layout();
    if layout.has_unstable_representation(address_space) || layout.has_external_state(address_space)
    {
        return AliasResult::May;
    }
    let (Some(left), Some(right)) = (
        decompose_constant_gep(left, address_space, &layout),
        decompose_constant_gep(right, address_space, &layout),
    ) else {
        return AliasResult::May;
    };
    if left.base != right.base {
        return AliasResult::May;
    }

    // Measure the shift from left to right. Equal modular offsets name the
    // same start even on a target with narrower pointer indices.
    let difference = right.offset.wrapping_sub(&left.offset);
    if difference.is_zero() {
        return AliasResult::Must;
    }
    let reversed = difference.is_negative();
    let (distance, first_bytes, second_bytes) = if reversed {
        (difference.negate(), right_bytes, left_bytes)
    } else {
        (difference, left_bytes, right_bytes)
    };

    // To rule out overlap, the second extent must also fit before the
    // modular distance in the other direction.
    if distance.negate().unsigned_cmp_u64(second_bytes).is_lt() {
        return AliasResult::May;
    }
    if !distance.unsigned_cmp_u64(first_bytes).is_lt() {
        return AliasResult::No;
    }
    if distance.bit_width() != layout.pointer_size_in_bits(address_space) {
        return AliasResult::May;
    }

    // LLVM only reports the displacement when the later extent is nested.
    // Both signs must fit AliasResult::OffsetBits so reversing a Rust query
    // never retains an offset with the wrong sign.
    const MAX_REVERSIBLE_OFFSET: u64 = (1 << 22) - 1;
    let offset = distance.try_zext_u64().and_then(|bytes| {
        if bytes <= MAX_REVERSIBLE_OFFSET && second_bytes <= first_bytes - bytes {
            i32::try_from(bytes)
                .ok()
                .map(|shift| if reversed { -shift } else { shift })
        } else {
            None
        }
    });
    AliasResult::Partial { offset }
}
