//! Swapped into src/history.rs in the disposable study only.
use super::*;
use llvmkit_ir::ssa_builder::LabTerm;

#[derive(Clone, Copy)]
pub struct Definition {
    at: Label,
    original: Id, // diagnostic control for exact-ID retirement
    saved: LabTerm,
}

pub(super) fn retain(b: &mut Builder<'_, '_>, at: Label, original: Id) -> IrResult<Definition> {
    let saved = b.lab_term(original)?;
    Ok(Definition {
        at,
        original,
        saved,
    })
}

pub(super) fn resolve(b: &mut Builder<'_, '_>, at: Label, d: Definition) -> IrResult<(Id, bool)> {
    if at != d.at {
        return Err(IrError::SsaForeignBlock);
    }
    let id = b.lab_follow(d.saved)?;
    Ok((id, check_original(b, d.original, id)?))
}
