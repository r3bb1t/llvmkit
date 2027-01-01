# Who decides which value an instruction produces?

[D13 experiments, commands and open defects](issuer.md) ·
[Initial substitution](retention.md) · [Earlier typed emitter](../emission/internal.md)
· [Instruction contracts](results.md)

**Recommendation for discussion.** Give the emitter one admitted operation.
The operation determines its result type. The path that actually supplies
the result determines its identity. Keep these decisions together until
the caller asks for just the typed value. Research only, starting at
c236372d. The implementation and exact API remain open.

## Two decisions, one call

```text
input of runtime width → truncate to i8
                 check only the missing width premise
                               │
                  operation fixes the result to i8
                               │
          ┌────────────────────┴────────────────────┐
      valid fold                                decline
          │                                         │
use actual replacement                   publish one instruction
retain its identity                       and all operand uses
          │                                         │
          │                               derive ID from its row
          └────────────────────┬────────────────────┘
                     typed i8 result
                               │
                   save → resolve → reuse
```

Neither caller nor folder supplies a predicted slot, output marker,
independent opcode or free list of operands. A legitimate fold may intern
a previously absent constant. It may also return a value defined by an
older instruction. Neither outcome inserted the requested instruction.
A store has an instruction and no data projection. A comparison produces
the mask of its input shape. A requested name belongs only on insertion.

## What ordinary code should look like

The following is **target syntax** on an admitted writer. The experiments
use private names for the components and exercise existing production
emission separately. The ordinary and scoped writer share one path.

```rust
let low = entry.trunc(input, byte_type)?;
let old = entry.load(offset);
let next = entry.int_add(old, low);
entry.store(next, offset);
entry.ret(next);
```

Here input is an admitted integer of runtime width. The destination,
address view and function result are i8. The conditional error is the
strict width relation. Use the static relation for known legal widths.
The direct signatures still depend on the approved [effect conditions](../emission/refine/effects.md).
A pending publication error cannot vanish because a type projects cleanly.
Consumer code needs no issuance proof or new closure per instruction.
Use the existing outcome facility when an instruction identity is needed.

Working code is in the [production caller](examples/issuer_oracle.rs),
[shared writer](examples/issuance/main.rs), [ordinary and scoped
consumers](examples/issuance/discovery.rs) and [fold trial](examples/issuance/fold.rs).
The lab deliberately exposes some low-level methods to test insertion
separately from folding. It does not propose bypassing the folder in the
ordinary API.

## Narrowest useful internal boundary

1. **Admit facts where learned.** Separate static equality, dynamic
   equality proved for these inputs, and mere category membership.
   Preserve element, form, count and destination independently. Bind
   operands to the available domain. A typed address view specifies the
   access. An LLVM pointer alone cannot prove its interpretation or the
   memory's validity.
2. **Keep the operation concrete.** A closed rule owns its inputs and
   output projection. Use `Inserted<'g, O>` internally with an O::Out
   data projection where legal. Keeping O catches a different operation
   of the same result type. Erase it from the ordinary return type.
   Use a common schema for operation, operand roles, projection and final
   variant selection. The tested internal macros reduce transcription,
   but the guarantee is the restricted input, not a requirement for a
   particular macro system.
3. **Restrict the folder.** Prefer answers relative to the current
   operation, such as an eligible input or a typed constant recipe. Use a
   fresh invariant request only when distinct live proofs can otherwise
   be spliced. Keep arbitrary independently sourced candidates behind
   admission. Never reinterpret an invalid answer as decline. Let the
   default folder and custom policies use the same typed operations.
4. **Lower once.** Prepare the row from that exact operation. Derive
   reverse occurrences, ordinal and multiplicity from the same operand
   schema. Reserve or protect all affected structures before irreversible
   writes. Publish the ID after the write set is coherent. For insertions
   derive instruction and value from one committed key. Retain the
   independent verifier and production interruption protection.
5. **Resolve narrowly.** Check the owner before any local lookup. Check
   liveness and the required function or site when those facts are
   missing. Carry an admitted row or typed view for repeated access.
   Never choose a new result marker at lookup. The identity-only
   comparison key has no inverse. An immutable exact type can survive a
   writer loan even though operand availability at a different site must
   be obtained again. Do not assume a fresh use at another site is legal.

## Where to stop adding types

| Risk | Structural protection tested | Residual obligation |
| --- | --- | --- |
| Wrong result family or destination | Associated projection, typed address and field, data-only projection | Check rule definitions and any genuinely dynamic premises |
| Switching the operation under an inserted result | Preserve the concrete O until projection | Correct request dispatch and last physical encoding |
| Wrong operand, same type | Typed roles before the final positional conversion | Index, order, occurrence and arithmetic tests |
| Two different additions with identical Rust types | [Local generativity experiment](examples/issuance/origin.rs) | After projection or inside the representation a wrong selection can compile |
| Replacement from a different call | Relative selection or invariant answer | Correct equivalence for this request, flags, poison, FP and effects |
| Wrong owner or retired slot | Invariant local domain and persistent owner admission | Trust the owner and storage primitives, test movement and retirement |
| Interrupted publication | Private write guard in a two-vector model | Prove coverage of the entire real write set before removing recovery |

A helper receiving two values of the same Rust type can legally return
either. A fresh invariant lifetime can distinguish two still-wrapped
objects at a particular boundary. It cannot decide which operand the
programmer intended, validate a wrong mathematical rule, or repair an
incorrect association made before the brand was issued. Do not introduce
a per-instruction protocol to solve those problems.

## What remains trusted

Keep the small role-to-storage conversion, the exact-type rule definitions,
the interner hit, the association between the new row and its key, and
live lookup under explicit review. Separately test semantic choices in
folders and the writer's dispatch. The Rust trial puts these operations in
small files for mutation testing. The files are not a proof that production
has isolated those privileges. A generic crate-wide “slot plus marker”
constructor would invalidate the argument.

The highest-value next proof, once production changes are authorized,
is a single real path from a dynamic integer to a known byte, with both
folded and inserted results, named publication, repeated operands, saved
identity and a later loan. Require the same-privacy mutation tests and
the independent LLVM checks. Preserve and fix the [two tracked production
issues](issuer.md#two-open-production-defects) under separate regression
tests. Expand along the opcode matrix only after that proof. No change to
D17, public API approval, or M7 follows from this recommendation.

**Proposed D13 clarification for discussion.** A construction operation
determines the strongest justified result representation. Derive the
identity from the actual admitted replacement or the actual publication.
Preserve the link between opcode, input roles, exact result, registration
and identity through the last trusted conversion. Test deliberately
incorrect substitutions on both sides of that conversion. A well-typed
result alone establishes neither the requested computation nor which
same-typed object was selected.
