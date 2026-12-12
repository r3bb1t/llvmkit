//! Transient view of a single use-edge. Mirrors
//! `llvm/include/llvm/IR/Use.h`.
//!
//! ## Why a transient view, not an intrusive list
//!
//! Upstream LLVM links `Use` nodes into an intrusive doubly-linked use
//! list rooted at each `Value`. The list is updated under
//! `setOperand`, dropped on `eraseFromParent`, and walked by every
//! analysis. The shape requires hung-off operands and a small graveyard
//! of pointer-tagging tricks (see `User.h` and `Use.cpp`).
//!
//! llvmkit stores operands in the instruction payload. A
//! [`Use`] materialized by [`User::operand_use`](crate::user::User::operand_use)
//! records the endpoints at observation time. An owned edit target also
//! observes the user's revision, which an old use cannot reconstruct.

use super::module::ModuleBrand;
use super::value::Value;
use crate::Branded;
use crate::capability::{Capability, CapabilityOf, Mutable};

/// A read-only view of one operand-edge: "user `U` references value
/// `V` at operand index `i`".
///
/// Lifetimes match the originating [`User`](crate::user::User) borrow.
/// The view is `Copy` and both ends carry the capability `C` of the
/// user the edge was read from. This is a historical read, with no revision.
/// For an edit, capture [`crate::NonTerminator::operand_target`] or
/// [`crate::PhiKind::incoming_target`] at the point of observation.
#[derive(Branded)]
pub struct Use<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    user: Value<'ctx, B, C>,
    operand: Value<'ctx, B, C>,
    index: u32,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for Use<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> Use<'ctx, B, C> {
    /// Crate-internal constructor.
    #[inline]
    pub(super) fn new(user: Value<'ctx, B, C>, operand: Value<'ctx, B, C>, index: u32) -> Self {
        Self {
            user,
            operand,
            index,
        }
    }

    /// The using-side of the edge.
    #[inline]
    pub fn user(self) -> Value<'ctx, B, C> {
        self.user
    }

    /// The operand value.
    #[inline]
    pub fn operand(self) -> Value<'ctx, B, C> {
        self.operand
    }

    /// 0-based operand index within the user.
    #[inline]
    pub fn index(self) -> u32 {
        self.index
    }
}
