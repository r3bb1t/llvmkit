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
//! An operand occurrence captures its role and endpoints from an
//! instruction. An owned edit target also captures the user's
//! revision, which an earlier observation cannot reconstruct.

use super::instruction::InstructionView;
use super::marker::Dyn;
use super::module::ModuleBrand;
use super::value::{Value, ValueSlotAccess};
use super::value_id::{BlockId, ValueId};
use crate::Branded;
use crate::capability::{Capability, CapabilityOf, Mutable};
use crate::error::IrResult;

/// A data operand's role in an instruction. Ordinals describe
/// occurrences within their own list, including repeated uses of one value.
/// A PHI's role identifies the incoming CFG edge separately from its value.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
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
    BundleInput {
        bundle: usize,
        input: usize,
    },
    PhiIncoming {
        predecessor: Predecessor,
        index: usize,
    },
    SwitchCase(usize),
    LandingPadClause(usize),
    ParentPad,
    PadArgument(usize),
    ReturnValue,
}

/// A historical observation of a data operand and its semantic role.
///
/// Both endpoints retain the instruction's capability. Capture
/// an owned edit target from the current instruction when planning a change.
#[derive(Branded)]
pub struct Use<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    user: InstructionView<'ctx, B, C>,
    operand: Value<'ctx, B, C>,
    role: OperandRole<BlockId<Dyn, B>>,
    index: u32,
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
        index: u32,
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
    pub fn user(self) -> Value<'ctx, B, C> {
        self.user.to_erased()
    }

    /// Explicitly erase the operand's static category for heterogeneous use.
    #[inline]
    pub fn erased_operand(self) -> Value<'ctx, B, C> {
        self.operand
    }

    /// The operand's persistent identity for a heterogeneous worklist.
    #[inline]
    pub fn operand_id(self) -> ValueId<B> {
        self.operand.id()
    }

    /// The role and, where applicable, the ordinal within that role.
    #[inline]
    pub fn role(self) -> OperandRole<BlockId<Dyn, B>> {
        self.role
    }

    /// Admit the current role and endpoint for analysis queries.
    pub(crate) fn require_current(self) -> IrResult<()> {
        self.user.require_current_operand(
            self.role,
            self.index,
            self.operand.slot_trusting_same_module(),
        )
    }

    /// Structural position in registration order for internal algorithms.
    #[inline]
    pub(crate) fn index(self) -> u32 {
        self.index
    }
}
