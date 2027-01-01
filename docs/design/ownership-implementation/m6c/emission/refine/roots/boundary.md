# Where owner admission is necessary

[Peer library](peer/src/lib.rs) · [Application](examples/boundary.rs) ·
[Same nominal brand](examples/nominal.rs) · [Subtyping controls](controls/nominal.rs)

A separate Cargo package imports the emission fixture under a different
crate name. It creates owners of its own and supplies an ordinary
arithmetic helper to its caller. The application and the peer need no
shared initialization or registration.

## Three equivalent caller paths

```rust
// Each external call can supply arbitrary stored IDs.
for _ in 0..5 {
    a = peer::checked_add(&mut left, &a, &x)?;
}

// Check the two supplied IDs at the boundary of one visit.
let summed = peer::batch(&mut right, &b, &y, 5)?;

// Stay at the original point through short emitter reborrows.
let mut local = Local { current, increment };
for _ in 0..5 {
    local.step(entry.emitter());
}
entry.ret(local.current);
```

These excerpts assume a caller propagating Admission. The executable
checks the concrete successful results and intentional refusals. All
paths produce identical IR. A failed attempt using the other owner's
operand contributes no extra instruction. The application also forgets
an owned function inside the loop and the boxed lexical root afterward.
A new unrelated owner works and the original completed module is readable.

The first path is a fully ordinary API even across a factory boundary.
Its public signatures can hide all generative scopes **if the public
currency is an ID**. The cost is real. On the very next call clients
can substitute any equal-typed ID from their collection. Prior checks
cannot justify skipping the next admission. Do not duplicate the
instruction set this way.

The second path implements the first and amortizes admission over an
arbitrary number of operations. The third exercises the strongest
local API. Borrowing a helper again neither changes the point nor
requires an ID. Both use the same `peer::add`. The shared emitter
stores rows, schema access and invariant type evidence. It has no
reference to an owner or function lookup table. Its binary path has
no owner comparison. Literal and folding behavior is unchanged.

## What lives where?

| Fact | Across a short emitter borrow | Across a fresh visit or move | Required on entry |
| --- | --- | --- | --- |
| Module brand B | Same | Same invariant type on owner, declaration and ID | Distinct brands rejected by rustc |
| Particular module | Same point | Retained allocation identity | Compare only for an external ID or declaration that might come from another owner |
| Exact defining function | Fixed by the block | Retained local origin | A parameter or instruction must belong to this body. An owner constant need not. |
| Signature | Already known | Stored on the typed function or declaration | Check a dynamically selected body. A visit on the typed function skips this. |
| Stable operand identity | Local result | Typed ID plus immutable semantic facts | Read the stored facts. Do not repeat type inference. |
| Availability | Same append-only point | Old point cannot be exported | Reacquire from the new authorized position and origin |
| Equality binder | Survives ordinary operations inside the binding | Its lifetime cannot be stored | Retain actual shape information. Re-establish a relation only when needed. |
| Mutation authority | Short exclusive reborrow | Ends with the loan | Borrow the current owner or start a new scoped visit |

Permanent owner and function identities are allocation-backed in this
trial. They follow moves. A retained ID keeps its private identity alive
and cannot alias a later owner at a recycled address. No retained ID
contains a reference granting graph mutation. The single-block grammar
justifies availability of a previously emitted local in the same prefix.
It makes no broader dominance claim. This example saves static scalars. A [separate pair experiment](relation.md)
retains the actual equality of two identities without keeping its local lifetime.

The production [ModuleBrand](../../../../../../../crates/llvmkit-ir/src/module.rs)
is a static marker. rust-analyzer resolves DynBrand's implementation to
that trait. The experiment uses the real trait and deliberately permits
equal marker types simultaneously. It imports no unique-brand registry
assumption. The nominal control first proves a covariant coercion from
`fn(&())` to `fn(&'static ())` via the marker. The same coercion on
a module, declaration or ID fails with E0308. Supplying the other
declaration or ID also fails. For two owners with exactly the same
marker, the executable checks foreign declarations, constants and
locals and differentiates a later function of the same module.

Run `python3 check.py 1.96.0` and `python3 check.py stable`. The
independent weak [counterexample](independent.rs) shows exactly why
checking both inputs in unrelated scopes and then freely passing them
to an ordinary unbranded writer would be insufficient.
