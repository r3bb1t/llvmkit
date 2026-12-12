//! llvmkit-specific D8. A verified owner cannot edit instruction attachments.
use llvmkit_ir::{DynBrand, MetadataAttachmentKind, MetadataId, Module, ValueId, Verified};

fn edit(
    module: &mut Module<DynBrand, Verified>,
    instruction: ValueId<DynBrand>,
    node: MetadataId<DynBrand>,
) {
    module.set_instruction_metadata(instruction, MetadataAttachmentKind::Dbg, node).unwrap();
}

fn main() {}
