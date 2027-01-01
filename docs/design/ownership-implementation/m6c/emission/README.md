# Instruction emission · research index

Start at LLVMKit `038fed9e` on `feature-71/m6-in-progress`. The
[stronger D17 objective](../doctrine-drafts.md#d17-validity-by-construction)
is approved. Exact signatures, amendments to the published doctrines and
production changes still need review. All code here is experimental.
M7 remains paused.

## Questions for this round

- [ ] Can repeated functions use a stable module type with no growing
  history? Compare ordinary, scoped and context-based identity.
- [ ] Can a helper end the sole block, an arm and a discovered block
  without understanding how their parents are stored?
- [ ] Establish arithmetic, comparisons, vector shapes, conversions and
  precise literals. Separate an existing value from an inserted operation.
- [ ] Exercise memory, nested schemas, aggregates, explicit pointer
  interpretation, atomics and independently retained identities.
- [ ] Exercise PHIs, branches, switches, calls and required suffixes.
- [ ] Inspect completion, inference, hover and diagnostics in an external
  consumer with rust-analyzer.
- [ ] Consolidate the reference, consumer examples, actual limits and
  implementation order. Compare alternative names and property surfaces.

Read [previous trials](../validity/construction/README.md),
[the M6 checklist](../../../ownership-implementation.md#m6--semantic-api-and-analysis-guarantees),
[semantic instruction design](../../../semantic-instructions.md) and
[working decisions](../decisions.md). Retain the existing D8 and M5
boundaries. This round covers them only when an emission depends on them.
General editing, passes, analysis, parsing, storage tuning, intrinsics
and optimizer investigations are outside this round.
