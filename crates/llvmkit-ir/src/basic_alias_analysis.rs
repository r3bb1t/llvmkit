//! Initial, non-recursive guards of LLVM's `BasicAAResult::aliasCheck`.

use super::alias_analysis::AliasResult;
use super::constant::{Constant, is_undef_or_poison};
use super::memory_location::MemoryLocation;
use super::module::{ModuleBrand, ModuleView};
use super::pointer_analysis::strip_pointer_casts_for_alias_analysis;
use super::{AddrSpace, IrError, IrResult};

// The caller has admitted both locations to the same verified function.
// This query has the initial SimpleAAQueryInfo policy: no cross-iteration
// comparison and no recursive queries.
pub(super) fn alias<A: AddrSpace, Other: AddrSpace, B: ModuleBrand>(
    module: ModuleView<'_, B>,
    left: &MemoryLocation<'_, A, B>,
    right: &MemoryLocation<'_, Other, B>,
) -> IrResult<AliasResult> {
    if left.size().is_zero() || right.size().is_zero() {
        return Ok(AliasResult::No);
    }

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
    Ok(AliasResult::May)
}
