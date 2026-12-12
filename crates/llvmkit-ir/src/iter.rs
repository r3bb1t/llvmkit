//! Iteration helpers for IR data structures. Mirrors the pieces of
//! `llvm/include/llvm/IR/BasicBlock.h` that walk an instruction list
//! while permitting in-place mutation (erase, detach, splice).
//!
//! The canonical upstream pattern is the "advance-then-mutate" loop:
//!
//! ```cpp
//! for (auto I = BB->begin(); I != BB->end();) {
//!     auto Next = std::next(I);
//!     if (shouldErase(*I)) I->eraseFromParent();
//!     I = Next;
//! }
//! ```
//!
//! [`BlockCursor`] encodes that protocol in the type system: each step
//! consumes the cursor and returns a fresh one positioned at the next
//! instruction, so the caller cannot accidentally observe iterator
//! state that has been invalidated by a mutation. This is Doctrine D9
//! (iteration safety is structural).

use super::basic_block::BasicBlock;
use super::block_params::BlockParamsDyn;
use super::block_state::{BlockTerminationState, Unterminated};
use super::capability::Mutable;
use super::instruction::{Instruction, state};
use super::marker::ReturnMarker;
use super::module::ModuleBrand;
use super::value::{ValueKindData, ValueSlot};
use crate::Branded;

/// Single-pass cursor over an instruction list. Each [`Self::step`]
/// call yields the instruction at the current position together with a
/// fresh cursor pointing at what was the *next* instruction *at the
/// time of the call*. The split happens before the caller has a chance
/// to mutate, so erasing or detaching the yielded instruction does not
/// invalidate the cursor.
///
/// Mirrors LLVM's `auto Next = std::next(I);` idiom.
#[derive(Branded)]
#[branded(Debug)]
pub struct BlockCursor<'ctx, R: ReturnMarker, S: BlockTerminationState, B: ModuleBrand> {
    block: BasicBlock<'ctx, R, S, B>,
    /// Snapshot of the block's instruction list at cursor creation.
    /// We snapshot once and walk by index so subsequent mutations to
    /// the *underlying* list (insertions before us, splices, etc.) do
    /// not perturb the iteration order. A retained block ID can admit
    /// another cursor, so each step also checks current membership.
    snapshot: Vec<ValueSlot>,
    next_index: usize,
}

/// Result item yielded by [`BlockCursor::step`].
pub type BlockCursorStep<'ctx, R, S, B> = (
    Instruction<'ctx, state::Attached, B>,
    BlockCursor<'ctx, R, S, B>,
);

impl<'ctx, R, B> BlockCursor<'ctx, R, Unterminated, B>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
{
    /// Create a lifecycle-producing cursor at the start of an unterminated block.
    /// Mirrors `BB->begin()` in C++ while keeping terminated/read-only block
    /// rediscovery from minting mutation capabilities.
    ///
    /// Only a [`Mutable`] block is accepted: each step mints the linear
    /// [`Instruction`] lifecycle handle, which is `Mutable` by construction
    /// (D8), so a [`ReadOnly`](crate::ReadOnly) block — one a verified module
    /// or a read-only pass context hands out — cannot start a cursor.
    pub fn at_start(block: BasicBlock<'ctx, R, Unterminated, B, BlockParamsDyn, Mutable>) -> Self {
        let snapshot = block.instruction_ids();
        Self {
            block,
            snapshot,
            next_index: 0,
        }
    }
}

impl<'ctx, R, S, B> BlockCursor<'ctx, R, S, B>
where
    R: ReturnMarker,
    S: BlockTerminationState,
    B: ModuleBrand + 'ctx,
{
    /// Recover the block carried by this cursor.
    pub fn into_block(self) -> BasicBlock<'ctx, R, S, B> {
        self.block
    }

    /// Yield the next instruction still attached to this open block.
    /// Erased, detached or moved entries are skipped. The walk ends if
    /// another writer has closed the block or interrupted the owner.
    pub fn step(mut self) -> Option<BlockCursorStep<'ctx, R, S, B>> {
        let module = self.block.module_ref();
        let parent = self.block.slot_trusting_same_module();
        module.require_live(parent).ok()?;
        if self.block.terminator_slot().is_some() {
            return None;
        }
        while let Some(&id) = self.snapshot.get(self.next_index) {
            self.next_index += 1;
            if let ValueKindData::Instruction(data) = &module.value_data(id).kind
                && data.parent.get() == Some(parent)
                && !data.kind.is_terminator()
                && self.block.holds_instruction(id)
            {
                return Some((Instruction::from_parts(id, module), self));
            }
        }
        None
    }
}
