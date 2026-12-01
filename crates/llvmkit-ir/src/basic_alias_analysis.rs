//! Initial, non-recursive guards of LLVM's `BasicAAResult::aliasCheck`.

use super::alias_analysis::AliasResult;
use super::attributes::AttrKind;
use super::constant::{Constant, is_undef_or_poison, null_pointer_address_space};
use super::memory_location::MemoryLocation;
use super::module::ModuleBrand;
use super::pass_context::FunctionView;
use super::pointer_analysis::{
    MAX_LOOKUP_SEARCH_DEPTH, is_argument_or_argument_like, is_identified_function_local,
    is_identified_object, strip_pointer_casts_for_alias_analysis, underlying_object,
};
use super::{AddrSpace, AddressSpace, IrError, IrResult};

// The caller has admitted both locations to the same verified function.
// This query has the initial SimpleAAQueryInfo policy: no cross-iteration
// comparison and no recursive queries.
pub(super) fn alias<A: AddrSpace, Other: AddrSpace, B: ModuleBrand>(
    function: FunctionView<'_, B>,
    left: &MemoryLocation<'_, A, B>,
    right: &MemoryLocation<'_, Other, B>,
) -> IrResult<AliasResult> {
    if left.size().is_zero() || right.size().is_zero() {
        return Ok(AliasResult::No);
    }

    let module = function.module();
    let left = module
        .try_view(left.pointer())
        .ok_or(IrError::ForeignValueId)?;
    let right = module
        .try_view(right.pointer())
        .ok_or(IrError::ForeignValueId)?;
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
    Ok(AliasResult::May)
}
