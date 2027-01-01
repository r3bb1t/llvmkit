//! Capture an SSA operand independently of the current application binding.
use super::*;
use llvmkit_ir::ssa_builder::{LabPlace, LabTerm};

#[derive(Clone, Copy)]
pub struct Definition {
    saved: LabTerm,
    original: Id, // diagnostic control only
}

/// The same capture admitted to the append-only end of one destination.
/// No right to add edges, reopen it or observe a retired LLVM object.
#[derive(Clone, Copy)]
pub struct AtBlock(LabPlace);

pub(super) fn retain(b: &mut Builder<'_, '_>, _: Label, original: Id) -> IrResult<Definition> {
    Ok(Definition {
        saved: b.lab_term(original)?,
        original,
    })
}

pub(super) fn resolve(b: &mut Builder<'_, '_>, _: Label, d: Definition) -> IrResult<(Id, bool)> {
    let (id, _) = b.lab_prove(d.saved)?;
    Ok((id, check_original(b, d.original, id)?))
}

impl<'p, 'r> Block<'p, '_, 'r> {
    pub fn admit(&mut self, d: Definition) -> IrResult<(Word<'p, 'r>, AtBlock)> {
        let (id, proof) = self.b.lab_prove(d.saved)?;
        Ok((self.local(id), AtBlock(proof)))
    }

    pub fn reuse(&mut self, proof: AtBlock) -> IrResult<Word<'p, 'r>> {
        let id = self.b.lab_reuse(proof.0)?;
        Ok(self.local(id))
    }
}
