# Ordinary Rust state during a builder visit

[Decision log](../../decisions.md#application-state-access) ·
[Consumer](caller.rs) · [Earlier field adapter](../queued-pair/README.md)

**Recommendation.** Borrow the application's state alongside the writer.
Let the application choose between direct assignment, a typed map and
accessors. Keep the results of its getters as strongly typed as its fields.

```text
   queue owned by the application
     [left  | total, locals, flag, metadata]
     [right | total, locals, flag, metadata]
          │
          └── open one item with the function
                        │
               writer + &mut State
                        │
                  update in place
```

In the [compiled caller](caller.rs#L97), a getter can look up an existing
value or explicitly take the writer to compute a new one. The same helper
uses ordinary assignment and calls a setter.

```rust
let derived = state.read_adjusted(block, step)?;
state.total = block.int_add(state.total, derived)?;
state.set("last", state.total);
```

Writing the emitting getter inside the `int_add` call borrows the same
writer mutably twice and fails with E0499. The local above ends the
first reborrow. The value survives. The older trace backend propagates
allocation errors, hence the question marks. Assignment adds no failure.

The [map helper](caller.rs#L84) uses consumer traits. Its lookup returns
`Option` because the key can be absent. Its arithmetic uses the backend's
exact integer type. The same helper runs with ordinary `u64` wrapping
arithmetic and the typed graph. A concrete backend cannot accept the
graph's map. No LLVMKit state trait is required by that helper.

This distinction matters to other frontends.
[Mergen reads some values by computing them](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp#L1253-L1280)
and [its setters can update only part of a larger value](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp#L1376-L1405).
[bin_lift delegates to a backend](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs#L68-L76).
The trial specializes [that associated type idea](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/ir.rs#L36-L45)
to a particular integer shape. LLVMKit's own [SSA variable read](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1291)
can [emit an incomplete PHI](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1673).
An ordinary map lookup should never do that implicitly.

## How an ordinary borrow works

The [package](package.rs) stores a complete item under a private field.
Its representation uses a common storage lifetime. That lifetime proves
no identity. Returning a normal mutable reference to that common type
would expose interchangeable operands. Rust also makes
[`&mut T` invariant in `T`](https://doc.rust-lang.org/reference/subtyping.html#variance).
The trial leaves the state in place and hides the site type behind
[return-position `impl Trait`](https://doc.rust-lang.org/reference/types/impl-trait.html#capturing).

* The [ordinary entry](work.rs#L47) returns a writer and a mutable
  reference using the same opaque site. The opaque type captures the
  visit lifetime. The builder reborrows the current function. Its owner
  also holds an exclusive token borrowed for the full visit. That token
  prevents independently opening sibling items with the same lifetime.
  The token stays internal. The loan never hands it back to the caller.
* The [scoped entry](work.rs#L59) requires a helper valid for any stored
  site. The same typed arithmetic and field methods work in either form.
  A fixed entry argument remains usable in both.
* The [initial transfer](bridge.rs#L39) still establishes a matched block
  and value. Later visits never expose an `&mut ValueId`. There is no
  copying of the map on entry or deferred write on drop. A caller may
  retain an exact ID for observation after a visit.

The new cost is the state layout. The application supplies a
[generic associated type](work.rs#L10) describing how its fields depend
on the site. Its [actual record](caller.rs#L6) is generic over integer
and flag types and also borrows ordinary non-static metadata. No
application derive or per-visit guard macro is used. A fixed path whose
type the caller already knows does not require the queue packaging.

## Checks and boundaries

Run from this directory against [96da64ac](https://github.com/r3bb1t/llvmkit/commit/96da64ac31f021f91bb34c563606ce3dc6f94102)
with these files. The [driver](check.py) compiles separate crates in a
temporary directory and reuses the earlier graph and trace audit.

```sh
for v in stable 1.96.0
do
    rustfmt +"$v" --check --edition 2024 ./*.rs
    python3 check.py "$v" --clippy
    python3 check.py "$v"
done
```

Rust 1.101.0 and 1.96.0 accepted both call styles. The graph's explicit
availability counter stayed at zero. The state survived a missing-key
early return, moving the item through a queue, and a user panic after a
completed update. This last case says nothing about unwinding in the
middle of graph publication. Retain the M5 recovery rules.

| Deliberate misuse | Observed result |
| --- | --- |
| Queue the other branch's seed or assign an integer to the flag | Type mismatch |
| Store an ID in the typed map or pass the concrete backend to it | Type or trait mismatch |
| Transfer an operand to the next visit by assignment or setter | Owner borrow conflicts |
| Keep a scoped operand after the callback | Escaping borrow rejected |
| Exchange state or blocks inside the queue | Exclusive token or scoped lifetime prevents it |
| Remove the visit lifetime from both opaque types | A stale setter input compiles and the independent trace audit detects the wrong path |
| Shorten only the token borrow inside the package | An internal exchange compiles and the same audit detects the wrong path |

The last controls separate lifetime capture from exclusivity. An opaque
type alone is not fresh on each call. Rust-analyzer resolved the ordinary
state in [the caller](caller.rs#L137) to a mutable reference with `impl Site`
on its integer and flag fields. Its scoped counterpart used `Tag<'_>`.
The shared helper inferred `Value<'f, i64, P>` for the computed value.

This experiment uses a fresh function guard from `generativity`. The
model forbids unsafe code. That dependency uses unsafe internally. The
trace has fixed sibling paths and initializes each item with a single
integer. It does not show how to transport a previously populated map
into new children, attach late edges to a shared destination, or preserve
evidence across edits. Initial stamping, token issuance and graph storage
remain trusted operations to examine under D13. The trial removes the
earlier writable ID from the visit interface. It does not prove that the
graph's representation cannot be corrupted by changes inside its own code.
