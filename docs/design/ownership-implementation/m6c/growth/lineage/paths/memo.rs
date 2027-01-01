// Alternate private policy in the disposable SSA component. Cache successful
// relations only, never raw winners, failed queries, or graph snapshots.
impl SsaBuilder<'_, '_, crate::DynBrand, ConstantFolder, i32> {
    pub fn lab_cached(&mut self, term: LabTerm) -> IrResult<(LabInt, LabPlace)> {
        if let Some(last) = self.state.last_place
            && last.term.owner == term.owner
            && last.term.start == term.start
            && last.target == self.current_block_id()?
        {
            // Still admits the actual owner and observes the current representative.
            return Ok((self.lab_reuse(last)?, last));
        }
        let (id, place) = self.lab_prove(term)?;
        self.state.last_place = Some(place);
        Ok((id, place))
    }
}
