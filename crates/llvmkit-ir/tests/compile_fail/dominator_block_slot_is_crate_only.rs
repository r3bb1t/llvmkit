//! Compile-fail lock (error-surface cleanup Task 24, D7): a
//! `DominatorTreeBlock` bound does not hand out a block's bare arena slot.
//! The trait is sealed, and the seal carries the method the tree reads a
//! block's slot through. Sealing alone did not hide it: a bound on the public
//! trait brings the seal's methods into scope even where the seal cannot be
//! named. Knowing a module tag should never be enough to extract the raw
//! slot. The snapshot method also needs a token only llvmkit can supply
//! (`E0061`).

use llvmkit_ir::{DominatorTreeBlock, ModuleId};

fn leak<'ctx, T: DominatorTreeBlock<'ctx>>(block: T, owner: ModuleId) {
    let _ = block.snapshot_block_slot(owner);
}

fn main() {}
