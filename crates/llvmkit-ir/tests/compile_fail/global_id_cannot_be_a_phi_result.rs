//! No upstream counterpart. LLVM's PHI API has no type-marked result IDs.

use llvmkit_ir::{BlockId, DominatorTreeAnalysis, Dyn, DynBrand, FnReshape, GlobalId};

fn insert(
    editor: &mut FnReshape<'_, '_, '_, DynBrand, (DominatorTreeAnalysis,)>,
    block: BlockId<Dyn, DynBrand>,
    global: GlobalId<DynBrand>,
) {
    let _ = editor.insert_phi(block, &[(global, block)]);
}

fn main() {}
