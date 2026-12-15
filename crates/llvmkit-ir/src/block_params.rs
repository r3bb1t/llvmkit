//! Sealed marker types for a basic block's typed parameter list.
//!
//! The block analog of [`element`](crate::element): where that module
//! pins a typed vector/array element at the type level, this one pins the
//! parameter shape a basic-block handle carries. A block marked with a
//! typed parameter tuple is a different type from a block marked
//! [`BlockParamsDyn`], so mixing them at a branch/edge call site becomes
//! a compile error rather than a runtime shape mismatch.
//!
//! ## Inhabitants
//!
//! [`BlockParamsDyn`] — "the type system does not know this block's
//! parameter shape" — is the erased inhabitant and the default for every
//! handle's `Params` parameter, so the parameter-erased surface keeps
//! compiling unchanged. Typed inhabitants are the same
//! [`FunctionParamList`](crate::FunctionParamList) tuples that describe a
//! function's parameter list: a block marked `(i32, Ptr)` yields typed
//! head-phi parameter handles from
//! [`IrBuilder::append_block_typed`](crate::IrBuilder::append_block_typed).
//! `BlockParamsDyn` and a parameter tuple are distinct types, so there is
//! no coherence conflict with the `FunctionParamList` tuple impls. The
//! `BlockCall` edge that consumes typed block parameters — `head.call(args)`
//! seeding a `br_call` / `cond_br_call` branch — reuses these
//! same markers.
//!
//! A block keeps its identity when its original parameter prefix changes.
//! The existing typed IDs then refuse fresh resolution. Historical snapshots
//! can still identify the block. Resolve the ID with its parameter marker
//! explicitly erased to inspect or edit the current untyped prefix.
//!
//! The base trait is **sealed** — the set of parameter-shape markers is
//! closed, not an extension point.

/// Base marker trait — the bound a basic-block handle's `Params`
/// parameter carries. The block-parameter analog of
/// [`VecElem`](crate::VecElem).
///
/// Implemented by [`BlockParamsDyn`] and parameter tuples through arity
/// sixteen. Handles carry the schema as a type marker, independent of
/// their own formatting and copying contracts.
pub trait BlockParams: sealed::Sealed + 'static {}

impl<T: sealed::Sealed + 'static> BlockParams for T {}

/// Parameter-erased marker. The handle carries no static promise about
/// its block's parameter shape; this marker only signals "the type system
/// does not know the parameters." The default for a block handle's
/// `Params` parameter, and the block analog of [`ElemDyn`](crate::ElemDyn).
///
/// A block label recovered from an untyped [`Value`](crate::Value) always
/// lands here — an erased value legitimately carries no static parameter
/// promise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockParamsDyn;
impl sealed::Sealed for BlockParamsDyn {
    const TYPED_ARITY: Option<u8> = None;
}

// The unit tuple is the arity-0 typed inhabitant, mirroring
// `FunctionParamList for ()` — a block that statically promises *no*
// block-arguments, distinct from the erased `BlockParamsDyn`.
impl sealed::Sealed for () {
    const TYPED_ARITY: Option<u8> = Some(0);
}

pub(crate) fn typed_arity<Params: BlockParams>() -> Option<u8> {
    <Params as sealed::Sealed>::TYPED_ARITY
}

mod sealed {
    pub trait Sealed {
        const TYPED_ARITY: Option<u8>;
    }
}

// Nonempty tuple implementations accompany their FunctionParamList impls.
pub(super) use sealed::Sealed as BlockParamsSeal;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_params_dyn_is_copy_and_debug() {
        // The erased marker is a zero-size `Copy + Debug` tag, exactly as
        // the const-generic vector/array element markers are.
        let a = BlockParamsDyn;
        let b = a;
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
    }

    fn assert_block_params<P: BlockParams>() {}

    #[test]
    fn block_params_dyn_implements_the_bound() {
        assert_block_params::<BlockParamsDyn>();
    }

    #[test]
    fn param_tuples_and_unit_implement_the_bound() {
        // The arity-0 typed inhabitant and the `FunctionParamList` parameter
        // tuples are all `BlockParams`, distinct from the erased marker.
        assert_block_params::<()>();
        assert_block_params::<(i32,)>();
        assert_block_params::<(i32, crate::Ptr)>();
        assert_block_params::<(i32, i64, crate::Ptr, f32)>();
        assert_block_params::<(i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32, i32)>();
    }
}
