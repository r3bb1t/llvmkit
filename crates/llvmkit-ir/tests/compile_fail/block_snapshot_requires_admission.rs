//! llvmkit-specific. LLVM BasicBlock::iterator assumes coherent storage.
//! An ordinary read-only block view can outlive a compatible writer loan.

use llvmkit_ir::{BasicBlockView, DynBrand};

fn iterate(block: BasicBlockView<'_, DynBrand>) {
    for instruction in block {
        let _ = instruction.opcode();
    }
}

fn main() {}
