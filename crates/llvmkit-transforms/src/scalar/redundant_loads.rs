//! Same-block load elimination using MemorySSA clobber queries.
//!
//! An llvmkit example transform based on the available-load lookup in
//! `llvm/lib/Transforms/Scalar/EarlyCSE.cpp::EarlyCSE::processNode`.

use llvmkit_ir::pass_handler::{BodyEditor, inspect_then_patch};
use llvmkit_ir::{FunctionPass, MemorySsaRead, ModuleBrand, PatchBody};

/// Eliminate a repeated ordinary load within a block when both loads read
/// the same memory version at the same allocation or global address and have
/// the same IR type. Loads with attachments are left for a pass that combines
/// metadata.
pub fn eliminate_redundant_loads<B: ModuleBrand>()
-> impl FunctionPass<B, Access = PatchBody, Requires = ()> {
    inspect_then_patch(
        |memory: MemorySsaRead<'_, B>| memory.redundant_loads(),
        |editor: &mut BodyEditor<'_, B>, plan| editor.eliminate_redundant_loads(plan),
    )
}
