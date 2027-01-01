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

## Where the dependencies are

Run `python3 navigation.py` with the [existing environment](../erasure/rules.md#reproduce-this-series).
See [provenance](UPSTREAM.md). The rust-analyzer 1.96.0 index reported 10
references to read_variable_in, two to emit_operandless_phi, two to
try_remove_trivial_phi, four to resolve and five to require_predecessors.
Definitions led to SsaCursor in ir_builder.rs, replacement in instruction.rs
and PHI head insertion in basic_block.rs. Hover resolved the forwarding
field to a slot-to-slot HashMap. Workspace watcher and dependency-cycle
warnings make counts navigational evidence only.

* [SsaBuilder](../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
  checks the label and filled state. [IrBuilder](../../../../../crates/llvmkit-ir/src/ir_builder.rs)
  resolves the live block and checks the end. The end means append to the
  current block. It is not a saved instruction number.
* Demanding an SSA value can create a PHI, memoize several bindings or
  finish pending inputs. The existing resolver compresses paths. None is
  a suitable implementation of an observational peek without a separate
  argument about its effects.
* A trivial PHI redirects registered uses and is retired. Only the SSA
  forwarding relation connects it to a new representative. The algorithm
  revisits tracked PHI users recursively. A change can cross a block
  boundary even when the destination's predecessor set was already closed.
* Acquiring an analysis revision in module.rs fences later writer reuse.
  Comparing an existing revision does not. A query advertised as pure must
  not acquire a new revision as a side effect. Explicit acquisition and
  independent verification have their own contracts.
