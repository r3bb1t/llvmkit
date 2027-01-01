// Appendix to the disposable SSA builder only. No raw fields escape this module.
// The client has a single attachment, append-at-end and i32 add, PHI and compare.
// A saved proof is relational. A redirect never caches a retired operand.
#[derive(Clone, Copy)]
pub struct LabPlace {
    term: LabTerm,
    target: ValueSlot,
}

type LabInt = crate::IntValueId<i32, crate::DynBrand>;

impl SsaBuilder<'_, '_, crate::DynBrand, ConstantFolder, i32> {
    pub fn lab_prove(&mut self, term: LabTerm) -> IrResult<(LabInt, LabPlace)> {
        let winner = self.lab_follow(term)?;
        let target = self.current_block_id()?;
        let proof = LabPlace { term, target };
        let m = self.module_ref();
        let slot = self
            .positioned()?
            .resolve(winner)?
            .as_erased()
            .slot_trusting_same_module();
        let anchor = match &m.live_value_data(slot)?.kind {
            crate::value::ValueKindData::Argument { .. }
            | crate::value::ValueKindData::Constant(_) => {
                eprintln!("proof universal");
                return Ok((winner, proof));
            }
            crate::value::ValueKindData::Instruction(inst) if !inst.kind.is_terminator() => {
                inst.parent.get().ok_or(IrError::InstructionHasNoParent)?
            }
            _ => return Err(crate::BuilderError::OperandUnavailable.into()),
        };
        // Winner already admitted by lab_follow. No detach, splice, edits or
        // arbitrary folders in this grammar. Local insertion is at the live end.
        if anchor == target || self.state.block_order.first() == Some(&anchor) {
            eprintln!("proof local-or-entry");
            return Ok((winner, proof));
        }
        let mut todo = vec![target];
        let mut seen = SlotSet::default();
        let mut anchored = false;
        eprintln!("proof walk");
        while let Some(node) = todo.pop() {
            if node == anchor {
                anchored = true;
                continue;
            }
            if !seen.insert(node) {
                continue;
            }
            eprintln!("visit");
            // Child slots are from the exclusive owner's admitted predecessor list.
            if !crate::basic_block::block_data(m, node)
                .incoming_closed
                .get()
            {
                eprintln!("refused open");
                return Err(crate::BuilderError::OperandUnavailable.into());
            }
            let preds = self
                .state
                .preds
                .get(&node)
                .ok_or(IrError::SsaForeignBlock)?;
            // A closed empty predecessor list outside the real entry
            // cannot introduce a reachable bypass.
            if self.state.block_order.first() == Some(&node) {
                eprintln!("refused other-root");
                return Err(crate::BuilderError::OperandUnavailable.into());
            }
            for pred in preds {
                eprintln!("edge");
                todo.push(*pred);
            }
        }
        if !anchored {
            eprintln!("refused no-anchor");
            return Err(crate::BuilderError::OperandUnavailable.into());
        }
        Ok((winner, proof))
    }

    pub fn lab_reuse(&mut self, proof: LabPlace) -> IrResult<LabInt> {
        if proof.term.owner != self.id() {
            return Err(IrError::SsaForeignFunction);
        }
        if proof.target != self.current_block_id()? {
            return Err(crate::BuilderError::OperandUnavailable.into());
        }
        eprintln!("reuse");
        self.lab_follow(proof.term)
    }
}
