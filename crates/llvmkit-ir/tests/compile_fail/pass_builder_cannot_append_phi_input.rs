//! llvmkit-specific. PHINode::addIncoming operates on an arbitrary PHI.
//! A pass builder's checked insertion point does not authorize adding
//! an edge to a PHI in another function of the same module.
use llvmkit_ir::{BlockId, Dyn, FnPatch, IrResult, ModuleBrand, ValueId};

fn append<B: ModuleBrand>(
    mut patch: FnPatch<'_, '_, '_, B, ()>,
    phi: ValueId<B>,
    value: ValueId<B>,
    predecessor: BlockId<Dyn, B>,
) -> IrResult<()> {
    let anchor = patch
        .function()
        .entry_block()
        .expect("coherent function body")
        .expect("definition")
        .placed_instructions()?
        .last()
        .expect("terminator");
    patch
        .builder_before(anchor)?
        .phi_add_incoming_from_value(phi, value, predecessor)
}

fn main() {}
