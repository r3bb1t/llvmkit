//! llvmkit-specific D7 lock for independently extracted analysis inputs.
use llvmkit_ir::{Dominators, DynBrand, InFunction, MemorySsaRead};

fn foreign<'module, 'left, 'right>(
    dom: Dominators<'_, DynBrand, InFunction<'module, 'left>>,
    memory: MemorySsaRead<'_, DynBrand, InFunction<'module, 'right>>,
) {
    for block in dom.reachable_blocks() {
        let _ = memory.accesses(block);
    }
}

fn main() {}
