//! llvmkit-specific. BranchInst::setSuccessor in llvm/include/llvm/IR/Instructions.h
//! updates a current branch. A second editor cannot collapse that branch
//! while an earlier conditional edit still needs both arms.

use llvmkit_ir::{BlockId, CfgEditor, Dyn, DynBrand, IrResult};

fn overlap(editor: &mut CfgEditor<'_, DynBrand>, block: BlockId<Dyn, DynBrand>) -> IrResult<()> {
    let first = editor.edit_cond_br(block)?;
    editor.edit_cond_br(block)?.remove_else()?;
    first.remove_then()
}

fn main() {}
