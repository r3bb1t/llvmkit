//! llvmkit-specific. A pass has one active instruction worklist, as in
//! llvm/lib/Transforms/Scalar/InstSimplifyPass.cpp. Reentering it would
//! discard the first traversal's pending users.

use llvmkit_ir::{BodyEditor, DynBrand};

fn nested(editor: &mut BodyEditor<'_, DynBrand>) {
    let mut first = editor.worklist().unwrap();
    let _second = editor.worklist();
    let _ = first.step();
}

fn main() {}
