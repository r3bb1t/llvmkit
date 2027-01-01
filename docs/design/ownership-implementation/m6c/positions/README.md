# Retained append positions across automatic SSA changes

Research after `f7ede016`. [Multi-function ownership](../functions/decision.md)
is approved. Keep exclusive module publication internal. Parallel graph
mutation, M7 and production work are deferred. The exact API stays open.
The [observation purity rule](../doctrine-drafts.md#observation-purity)
is required for this study.

## Starting evidence and plan

The [plain window](../functions/window.rs) avoided repeated positioning.
The [combined caller](../functions/combined.rs) survived SSA retirement and
publication faults with checked re-entry. Neither proved the combination.

1. Trace position, binding, replacement and observation paths with LSP.
2. Combine retained positions with real automatic SSA in a disposable copy.
   Compare conservative re-entry with preserving only justified facts.
3. Exercise private PHIs, later predecessors, sealing, cascaded retirement,
   stable instructions and alternating functions. Inspect construction
   state as well as output and execution.
4. Test direct arithmetic, origin separation, terminating authority and
   the smallest syntax cost of sharing a publisher.
5. Audit the combined result against the complete architectural proposal
   and separate actual blockers from implementation and coverage work.
