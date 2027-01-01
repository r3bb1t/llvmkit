//! External fallback. One private, write-once variable per retained read.
//! Resolution is restricted to that same still-open block.
use super::*;

#[derive(Clone, Copy)]
pub struct Definition {
    at: Label,
    original: Id,
    saved: Var,
}

pub(super) fn retain(b: &mut Builder<'_, '_>, at: Label, original: Id) -> IrResult<Definition> {
    let saved = b.declare_int_var::<i32, _>("snapshot");
    b.def_int_var(saved, original)?;
    Ok(Definition {
        at,
        original,
        saved,
    })
}

pub(super) fn resolve(b: &mut Builder<'_, '_>, at: Label, d: Definition) -> IrResult<(Id, bool)> {
    if at.id() != d.at.id() {
        return Err(IrError::SsaForeignBlock);
    }
    let id = b.use_int_var(d.saved)?.id();
    Ok((id, check_original(b, d.original, id)?))
}
