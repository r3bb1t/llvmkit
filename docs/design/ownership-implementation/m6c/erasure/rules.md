# D13 follow-up — how much can an operation definition own?

Baseline d812669b. Operation-driven construction and selective internal
generativity are approved. The [original recommendation](issuer-recommendation.md)
and [two open production defects](issuer.md#two-open-production-defects)
remain in force. Research only. D13 wording and implementation remain open.
[Reproduction prerequisites](issuer.md#final-reproduction) · [Provenance](UPSTREAM.md)

## Exact relationships inside the implementation

[Real consumer](examples/exact_rules.rs) · [Mutation driver](rules_exact.py)
· [LSP queries](rules_lsp.py). From the erasure lab run

```sh
python3 rules_exact.py
python3 rules_lsp.py
python3 rules_lsp.py lab
```

Two integer operations can both produce IntValueId<IntDyn, DynBrand>.
In the trial, an i37 parameter and the result of truncating it to i11
carry exactly that same Rust type. Each participates in a separate
three-add recurrence. The caller moves persistent groups across a branch
and reopens them with another writer. The output passed llvm-as and
opt verification under LLVM 22.1.4.

```text
owner + live ID → exact type from its row
                      │
           compare independent inputs once
                      │
          matched group [initial, step]
             │                    │
         open as 'a           save as a unit
             │                    │
        add → add → add       open later as 'b
```

* The owner domain, current availability, exact type and particular
  definition are separate. The comparison concerns canonical type identity
  in an admitted owner. Rust marker equality is insufficient. The actual
  controls distinguish fixed/scalable, four/eight lanes, AS3/AS5 and two
  identified records with identical fields. For interpreted opaque
  pointers keep the view as separate evidence. For a mutable schema
  preserve only the facts whose premises cannot change.
* A private pair suffices for a local recurrence. When independent groups
  are manipulated in the same helper, give each opening a fresh invariant
  lifetime. Arithmetic preserves it. A comparison returns i1. A cast follows
  its destination. A result that changes shape needs the corresponding
  relation, such as preserved vector form and count with a new element.
  Never use the source's full equality witness for that result.
* On Rust 1.96.0 the compiler rejects crossing inputs, replacing a result,
  letting a term escape, opening a private field from a client, and a
  same-privacy transfer constrained to Self. Even two openings of the
  **same** package cannot exchange terms directly. The lifetime identifies
  the proof scope, not the runtime type. Joining independent groups asks
  for their missing equality once and returns a new matched package.
  Two copies of the same value can instead share the original evidence.
* Independent persistent IDs retain their actual types but do not carry
  arbitrary pairwise proofs. Save the matched fields as an opaque unit
  where equality must outlive a visit. Bind that package to the owner,
  keep raw fields private, and reacquire liveness and placement as needed.
  Reopening a valid package does not compare widths in this adapter.
  Avoid public lifetimes per operation and global registries of pairs.
* A deliberately modified issuer that accepts an unrelated lifetime and
  copies its private raw payload still compiles. Production caught this
  at the next add with OperandTypesDiffer. Retain checks until those raw
  paths are eliminated or independently justified. This external adapter
  pays existing production owner and dynamic operand checks. It models a
  straight-line entry and dominated continuation. It supplies no general
  dominance proof. The earlier [optimized model](issuer.md#fifth-checkpoint--independently-owned-and-discovered-inputs)
  separately demonstrates an admitted loop without repeated width tests.

[Vector case and same-type counterexample](catalog/relationships.md).
Sharing lane evidence across widths works. Even after static admission two
verified choices can compute different results for the same inputs.

## Production navigation

At the baseline rust-analyzer reported 1,804 references to
InstructionKindData across 37 files, 87 to the probed classify method,
254 to int_add, five to visit_operand_cells and four to block_operand_ids.
It found 19 implementations of IrBuilderFolder including test code, and
19 references to cast_is_valid. These counts locate consumers. They do
not establish that all users observe one contract. In particular,
ir_builder.rs int_binop_outcome still takes an opcode and kind constructor
separately. The verified same-space cast reproducer is a concrete reason
to test drift between instructions.rs, ir_builder.rs and verifier.rs.

## Folding

[Complete hook inventory, counterexamples and recommendation](fold-coverage.md).
The release has 15 Fold and two distinct pointer creation hooks.
The inverse-cast experiment exercises non-operand reuse against LLVMKit.

## Operation inventory and independent checks

[Closed catalog, client and twelve injected faults](catalog/README.md).
[Four source layouts, LSP, diagnostics and compilation measurements](catalog/layouts.md).
[Irregular structural walks, LLVM verifier controls and independent dispatch tests](catalog/structure.md).
