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
//! An operand occurrence captures its role and endpoints from a
//! classified instruction. An owned edit target also captures the user's
//! revision, which an earlier observation cannot reconstruct.

use super::instruction::InstructionView;
use super::marker::Dyn;
use super::module::ModuleBrand;
use super::value::Value;
use super::value_id::BlockId;
use crate::Branded;
use crate::capability::{Capability, CapabilityOf, Mutable};

/// A data operand's role in a classified instruction. Ordinals describe
/// occurrences within their own list, including repeated uses of one value.
/// A PHI's role identifies the incoming CFG edge separately from its value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperandRole<Predecessor> {
    Left,
    Right,
    Source,
    Condition,
    TrueValue,
    FalseValue,
    AllocationCount,
    Address,
    StoredValue,
    CompareValue,
    ReplacementValue,
    Aggregate,
    Vector,
    Element,
    ElementIndex,
    GepIndex(usize),
    Callee,
    CallArgument(usize),
    BundleInput { bundle: usize, input: usize },
    PhiIncoming { predecessor: Predecessor, index: usize },
    SwitchCase(usize),
    LandingPadClause(usize),
    ParentPad,
    PadArgument(usize),
    ReturnValue,
}

/// A historical observation of a data operand and its semantic role.
///
/// Both endpoints retain the classified instruction's capability. Capture
/// an owned edit target from the current instruction when planning a change.
#[derive(Branded)]
pub struct Use<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    user: InstructionView<'ctx, B, C>,
    operand: Value<'ctx, B, C>,
    role: OperandRole<BlockId<Dyn, B>>,
    index: usize,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for Use<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> Use<'ctx, B, C> {
    /// Crate-internal constructor.
    #[inline]
    pub(super) fn new(
        user: InstructionView<'ctx, B, C>,
        operand: Value<'ctx, B, C>,
        role: OperandRole<BlockId<Dyn, B>>,
        index: usize,
    ) -> Self {
        Self {
            user,
            operand,
            role,
            index,
        }
    }

    /// The using-side of the edge.
    #[inline]
    pub fn user(self) -> InstructionView<'ctx, B, C> {
        self.user
    }

    /// Project the operand as an erased value for a generic graph algorithm.
    #[inline]
    pub fn erased_operand(self) -> Value<'ctx, B, C> {
        self.operand
    }

    /// The role and, where applicable, the ordinal within that role.
    #[inline]
    pub fn role(self) -> OperandRole<BlockId<Dyn, B>> {
        self.role
    }

    /// Structural position for implementation paths that also use LLVM's
    /// operand order, including verification and use-list rewrites.
    #[inline]
    pub(super) fn index(self) -> usize {
        self.index
    }
}
