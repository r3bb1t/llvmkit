# Recommended instruction builder

**Keep the function signature on the open block. Give the caller back
the same module type after every completed definition.** A value carries
its exact shape and the place it is available. Its lifetime is independent
of the individual call to `&mut self`. Use a consuming terminator and
one implementation of each instruction for direct and scoped code.

[Proposed reference](reference.md) · [Runnable examples](lab/examples) ·
[Editor results](editor.md) · [Research index](README.md)

## The ordinary experience

This is the direct path from the [mixed-signature caller](lab/examples/signatures.rs)
with the final helper inlined. The declaration supplies the actual Rust
signature. In production the signature should already be on a typed
declaration and can disappear from the function body.

```rust
fn build_function(module: ModuleBuilder<'_>, d: Declaration) -> ModuleBuilder<'_> {
    make_guard!(identity);
    let function = module.add_function(d.typed::<fn(i64, i64) -> i64>(), identity);
    let mut entry = function.append_block();
    let (x, y) = entry.params();
    let sum = entry.int_add(x, y);
    entry.ret(sum)
}

for declaration in declarations {
    module = build_function(module, declaration);
}
```

The corresponding scoped body needs no caller macro.

```rust
let module = module.define(d.typed::<fn(i64, i64) -> i64>(), |f| {
    let mut entry = f.append_block();
    let (x, y) = entry.params();
    let sum = entry.int_add(x, y);
    entry.ret(sum)
});
```

```text
  ModuleBuilder     ─────── add_function or define ───────┐
        ▲                                                ▼
        │                                          FunctionBuilder
        │                                                │
        │                                           append_block
        │                                                ▼
        └── ret(sum) consumes the sole open block ──── Block
                                                        │
                        x, y ── int_add ── sum ◄─────────┘
```

Use `entry.ret(sum)` as the tail expression when returning the parent.
A trailing semicolon discards that return value. A borrowed visit where
the surrounding function is still held elsewhere can end with a
statement. The compiler rejects either kind of use after termination.
For the sole block, no separate `finish()`, completion token, recheck
or automatic terminator is justified.

### Reuse in ordinary helpers

```rust
fn increment<'v, C, S>(b: &mut Block<'v, C, S>, p: Address<'v, i64>) -> Int<'v> {
    let old = b.load(p);
    let next = b.int_add(old, 4i64);
    b.store(next, p);
    next
}

fn twice<'v, C, S>(b: &mut Block<'v, C, S>, x: Int<'v>) -> Int<'v> {
    b.int_mul(x, 2i64)
}

let a = increment(&mut entry, offset);
let b = twice(&mut entry, a);
let c = entry.int_add(a, b);
```

C and S in a reusable helper simply let the block come from any
parent and signature. The local `'v` ties the operands together. The
signature never says `&'v mut Block<'v, ...>`, which would keep the
borrow alive for the entire visit. [The backend-independent application](lab/examples/application.rs)
needs no LLVM lifetime in its algorithm. Its adapter chooses a word type.
[The memory example](lab/examples/memory.rs) shows how to keep a result
in a struct across a genuinely independent visit.

### How much typestate is visible?

| Caller | Required knowledge |
| --- | --- |
| Loop or ordinary application state | A single module lifetime if stored by reference. No function count or successor type. |
| Inline function body | The declaration's signature. All operation and continuation types inferred. |
| Writer helper | One shared visit lifetime when passing values in or out. Generic C and S only when the helper accepts arbitrary environments. |
| Terminator helper | Return C. For an arbitrary value-returning signature use `Value<'v, S::Ret>`. Only constrain the return category needed. |
| Scoped function | A temporary invariant origin can appear in hover. It prevents returning an unrelated completed module. |
| Saved ID | Owner-bearing identity and exact type. A new writer must establish availability here. |

The [same end helper](lab/examples/completion.rs) works as a function's
only return, the return of an arm and the end of a discovered block.
The [generic return helper](lab/examples/signatures.rs) also works
across integer and floating return types. The default S in the lab
is shorthand for a fixed fixture. Avoid a public default that silently
chooses a user's signature.

## Decisions for review

### Use one terminal word, with a destination fixed at opening

| Design tried or considered | Consequence | Recommendation |
| --- | --- | --- |
| `ret(self, value) -> C` | C is fixed by the writer. The caller can infer it or forward it from a helper. | Use. |
| Always return unit | Fine for a visit whose caller keeps the owner. Loses constructive return of the parent from an owning body. | Allow unit as a destination where appropriate. |
| `ret_block` and `ret_function` | User must decide which proof is available. Generic helpers need separate paths. | Omit. |
| Associated continuation trait | A generic helper must name a projection or associated equality. | Reserve for interfaces with multiple implementations. |
| First arm returns the next open arm | Works at a fixed split. Its hover grows with static nesting and fixes the order. | Keep as experiment only. Prefer independent visits for general graphs. |

A dynamic collection admits a block ID once per visit. A local return
can close that block without proving a sibling complete. If a sibling
is abandoned, nothing about the last visible `ret` distinguishes that
from a finished sibling. Only the owner can answer a later query about
whole-function readiness. When the builder has constructive knowledge
of the last block, return its actual parent immediately, even for a
dynamically sized chain. See [the earlier chain](../validity/construction/chain.md).

### Preserve independent identity

Use a fresh invariant identity at each genuinely independent opening.
A scoped constructor introduces it internally. The ordinary path takes
an explicit guard. No macros inside arithmetic or helper functions.
A pre-existing uniquely claimed application context can sometimes supply
the identity without either spelling. It has acquisition and confinement
costs and cannot stand for arbitrarily many independent same-type roots.

The minimal counterexample to a naked loan as identity is two open
builders of the same Rust type. The borrower can choose overlapping
lifetimes for both. Or retain a local from one completed definition
and open another through the same long-lived parent. A shared type
cannot distinguish the origins. The experiments reject both cases
with independent guards. An ordinary constructor accepting plain IDs
instead must compare owners when admitting those IDs. See
[controls and earlier failed designs](ownership.md#identity-choices).

Keep long-lived application data outside the temporary builder.
Function arguments are available throughout their function. Local
results stay available under compatible appends in the same block.
When switching writers, restore a known same-body relationship through
the owner or admit an independently stored ID once. Keep whole groups
together when their relation matters. A new bypass edge is sufficient
to invalidate a speculative dominance assumption. See
[the earlier consumer comparison](../validity/construction/client.md)
for bin_lift and Mergen. No register model, lifting session or special
state derive belongs in the instruction builder.

### Separate admission, computation and publication

```text
 external ID or unknown shape ── admit missing fact once ───┐
 local result, parameter or exact literal ──────────────────┤
                                                           ▼
                                             typed opcode and operands
                                                           │
                                     ┌─────────────────────┴──────────────────┐
                             compatible replacement                     insert now
                            constant effects if any             instruction + uses + name
                                     └─────────────────────┬──────────────────┘
                                                           ▼
                                                   typed result
```

- Keep `int_add`, `int_add_named` and one `int_add_with` for options
  and detailed outcomes. Keep the ordinary result precise. Static
  operands and successfully related dynamic operands share the operation.
  [The width experiment](width.md) shows how.
- Separate append-only access from authority that could invalidate its
  evidence. The open block owns placement. There is no mutable global
  insertion cursor to reset behind a helper's back.
- Use one authoritative typed instruction representation. Make
  operation records consume their own exact roles, including repeated
  uses. Derive results from that record. Keep raw issuance private.
  Share opcode-specific constraints among spelling, folding, storage
  and observation. [The small issuer](internal.md) demonstrates this
  boundary for a narrow grammar. The broad trace lab's strings and
  unrestricted internal result marker are unacceptable production
  implementations.
- Fold before insertion. Prepare name, use, constant and edge effects
  before changing the graph. Retain today's interruption barrier until
  every write in a claimed total path is proved unable to unwind, or
  rollback is itself total. No unchecked recovery. Independent reading
  of a finished graph remains useful evidence.

### Which errors stay?

| Situation | Strongest honest return |
| --- | --- |
| Projection of an established field or parameter | Direct typed result. |
| `int_add`, `load`, `store` with admitted inputs and a proven total implementation | Direct T-shaped value, loaded value, or unit respectively. |
| The same operations on today's protected LLVMKit writer | Preserve the real `PublicationError` or other remaining error of the selected path. The actual Record caller uses `?`. |
| Runtime width mismatch, foreign ID, bad switch table, unknown ABI | Narrow rejection at the first boundary where that information arrives. Preserve the admitted prefix. |
| Incomplete independently owned siblings | Local closure can succeed. A general request for the whole graph still needs an owner observation. |

For fresh creation, hand back the initial module builder directly
where its premises are established. The lab uses `Storage::module()`
also for recovery after abandonment. That explains its initial check.
No mandatory new failure on every fresh constructor follows from it.
A no-panic guarantee cannot be inferred from an example lacking `?`.
See [the production comparison](memory.md) and [prior publication
evidence](../validity/construction/publication.md).

## What the experiments establish

| Evidence | Limit |
| --- | --- |
| [Caller controls](controls) reject moved writers, unrelated owners, wrong operand shapes, missing admission, incorrect roles and incompatible signatures. | The grammar is deliberately bounded. It is possible to generate a semantically wrong program with perfectly compatible types. |
| [Typed record issuer](internal.md) prevents operation code from choosing a contradictory result type. | An authentic production implementation still has to account for every stored occurrence, side effect and trusted boundary. |
| [Flow example](flow.md) admits a predecessor after the join's terminator. | The positions are fixed. The [earlier discovery trial](../validity/construction/discover.md) tests variable size separately. There is no claim of a complete general SSA algorithm. |
| [Independent reader](../validity/read.rs) parses and verifies emitted fixture text. | This is LLVMKit's existing reader. It does not run the generated program or establish upstream behavioral equivalence. |
| [Inventory](reference.md#tracking-main) covers the release and pinned main instruction names. | Most advanced rows are contracts for review. They still need positive and negative programs. |

## Proposed doctrine wording for review

Keep these as additions to the working discussion. The approved D17
objective stands. No change to the published doctrines is implied.

- **D12.** Admit an uncertain fact when its inputs meet. Retain it
  through exact literals, helpers, emission, folding and identity
  extraction for as long as the fact's premises hold.
- **D13.** An implementation choosing an instruction must also inherit
  its operand roles, result projection and legal properties. Require
  the same evidence at storage and use registration.
- **D14 and D15.** A receiver exposes the legal construction region.
  Scope introduction can differ between direct and closure code. Share
  instruction names, argument order, type relations and error policy.
- **D16.** An ID preserves identity and stable facts. Resolving it
  neither grants mutation authority nor supplies arbitrary dominance.
- **D17.** A terminator consumes the current writer. Return exactly
  the enclosing authority established by that transition. Require no
  completion ceremony for an already complete definition. Preserve
  the actual prefix of an abandoned definition. Reject known
  contradictions at the earliest boundary that can know them.
- **No-panic and verification.** Remove an error only with evidence
  covering every remaining effect. Retain independent verification
  until coverage, preservation and adversarial evidence justify a
  separate decision. External unverified input remains independent.

## Suggested implementation order after approval

1. Freeze a small public contract with external callers, compiler
   controls and LSP probes. Resolve direct guard spelling and whether
   to expose the `_named` shortcut alongside `_with`. Keep the existing
   verified reference cases as comparison oracles.
2. Introduce durable construction ownership and the signature-bearing
   block. Exercise typed parameters, void and value returns, forgotten
   handles, early exits, owner substitution and mixed loops first.
3. Implement a typed insertion path for integer addition, return and
   the Record load/update/store slice. Reuse real schema, type and
   publication machinery. Keep genuine errors. Before removing one,
   test every effect including folds, newly registered constant uses,
   names, limits, caught unwinds and recovery.
4. Generalize the same relations to arithmetic, comparisons, conversions,
   vector lengths, aggregate paths and exact runtime matching. Enforce
   property eligibility and check emitted semantics against the selected
   LLVM revision. Pin caller diagnostics where practical.
5. Extend memory and GEP evidence, then typed atomic operations.
   Test packed fields, dynamic indices, vector addresses, alignment,
   byte extents, ordering domains and the array-of-records limitation.
6. Add independent visits, PHI prefix and edge construction, late
   predecessors, switch admission and explicit loop inputs. Keep
   unsupported control-flow cases unavailable until their constraints
   and publication are sound. Avoid an implicit global completion step.
7. Integrate typed declarations, direct and indirect calls, variadic
   arguments, ABI attributes and required suffixes. Add specialist EH
   receivers only with their own evidence. Keep intrinsics deferred.
8. Re-run external callers, compare actual LLVM behavior, review
   discoverability and audit panics and publication per method. Record
   what is still checked and why. Leave independent verifier removal
   and M7 as separate decisions.

The highest-value next implementation test, once authorized, is the
same ordinary helper doing a load, integer add and store under both
access styles in the real graph. It simultaneously tests ownership,
shape preservation, availability, folding and the real error boundary.
