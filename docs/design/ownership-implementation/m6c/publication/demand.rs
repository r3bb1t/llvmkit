// Method spliced into the disposable SsaBuilder implementation.
// Correctness oracle, deliberately recomputes demand, no retained second graph.
fn check_demand(
    &self,
    edge: Option<(ValueSlot, &[ValueSlot])>,
    read: Option<(ValueSlot, VarIndex)>,
) -> IrResult<()> {
    let mut work = Vec::new();
    for (&dst, pending) in &self.state.incomplete_phis {
        work.extend(pending.iter().map(|(var, _)| (dst, *var)));
    }
    work.extend(read);
    let mut seen = std::collections::HashSet::new();
    while let Some((dst, var)) = work.pop() {
        if !seen.insert((dst, var)) {
            continue;
        }
        let prior = self.state.preds.get(&dst).map_or(&[][..], Vec::as_slice);
        let added = edge.map_or(0, |(_, targets)| {
            targets.iter().filter(|&&id| id == dst).count()
        });
        crate::instr_types::HungOffOperands::Phi.require_room(prior.len(), added)?;
        // Current definitions of terminated predecessors are fixed. Any
        // earlier pending read in such a predecessor remains its own seed.
        let mut require = |src| {
            if !self.state.current_def.contains_key(&(src, var)) {
                work.push((src, var));
            }
        };
        for &src in prior {
            require(src);
        }
        if added != 0
            && let Some((src, _)) = edge
        {
            require(src);
        }
    }
    Ok(())
}
