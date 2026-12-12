//! llvmkit-specific. MDNode replacement requires exclusive authority.
//! A declaration loan permits appending forward references only. A live
//! AnalysisManager read excludes replacement through the full writer too.

use llvmkit_ir::{DynBrand, IrResult, LayoutToken, MetadataId, MetadataKind};

fn during_declarations(layout: &mut LayoutToken<'_, DynBrand>) -> IrResult<()> {
    let mut declarations = layout.metadata_declarations();
    let node = declarations.metadata_reserve()?;
    declarations.metadata_set(node, MetadataKind::Null)
}

fn during_observation(
    layout: &mut LayoutToken<'_, DynBrand>,
    node: MetadataId<DynBrand>,
) -> IrResult<()> {
    let read = layout.analysis_read();
    layout.metadata_set(node, MetadataKind::Null)?;
    std::hint::black_box(read);
    Ok(())
}

fn main() {}
