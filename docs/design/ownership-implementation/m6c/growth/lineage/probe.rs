// Diagnostic appendix only for a disposable copy of ssa_builder.rs.
// No change to graph mutation, operand registration or SSA simplification.
#[derive(Clone, Copy)]
pub struct LabTerm {
    owner: SsaBuilderId,
    start: ValueSlot,
}

impl SsaBuilder<'_, '_, crate::DynBrand, ConstantFolder, i32> {
    pub fn lab_term(&self, x: crate::IntValueId<i32, crate::DynBrand>) -> IrResult<LabTerm> {
        let v = self.positioned()?.resolve(x)?;
        let start = v.as_erased().slot_trusting_same_module();
        self.admit_definition(start)?;
        Ok(LabTerm {
            owner: self.id(),
            start,
        })
    }
    pub fn lab_follow(
        &mut self,
        term: LabTerm,
    ) -> IrResult<crate::IntValueId<i32, crate::DynBrand>> {
        if term.owner != self.id() {
            return Err(IrError::SsaForeignFunction);
        }
        self.positioned()?;
        // Independent measurement only. Do not copy this walk into a real resolver.
        let mut cursor = term.start;
        let mut hops = 0;
        while let Some(&next) = self.state.resolved.get(&cursor) {
            cursor = next;
            hops += 1;
            assert!(hops <= self.state.resolved.len());
        }
        eprintln!("hops {hops}");
        let winner = self.resolve(term.start);
        assert_eq!(cursor, winner);
        self.admit_definition(winner)?;
        let m = self.module_ref();
        let data = m.live_value_data(winner)?;
        Ok(IntValue::<'_, i32, _>::try_from(Value::from_parts(winner, m, data.ty))?.id())
    }
}
