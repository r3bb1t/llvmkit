//! Adapter for the earlier lineage probe. Appended only to the disposable lab.
use super::*;
use llvmkit_ir::ssa_builder::LabTerm;

#[derive(Clone, Copy)]
pub struct Saved {
    at: Label,
    original: Id,
    term: LabTerm,
}
impl<'r, 'd, M> Emit<'_, '_, 'r, 'd, M> {
    pub fn save(&mut self, value: Word<'d, 'r>) -> IrResult<Saved> {
        Ok(Saved {
            at: self.b.current_block()?,
            original: value.0,
            term: self.b.lab_term(value.0)?,
        })
    }
    pub fn follow(&mut self, saved: Saved) -> IrResult<(Word<'d, 'r>, bool)> {
        if saved.at != self.b.current_block()? {
            return Err(IrError::SsaForeignBlock);
        }
        let now = self.b.lab_follow(saved.term)?;
        let retired = match self.b.ins()?.resolve(saved.original) {
            Ok(x) => {
                assert_eq!(x.id(), now);
                false
            }
            Err(IrError::ErasedValueId) => {
                assert_ne!(now, saved.original);
                true
            }
            Err(e) => return Err(e),
        };
        Ok((self.local(now), retired))
    }
}
