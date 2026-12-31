# Can an ordinary block builder reject foreign operands without a macro?

Yes in this isolated model. The [caller](src/main.rs) owns a collection
of graphs of the same Rust type. It takes ordinary mutable references,
calls a helper inside and outside a closure, visits a different job,
and returns to the original job. The [library](src/lib.rs) uses safe
Rust and the standard library. The graph is an append-only trace of
integer additions at a single fixed entry. This is compiler evidence
for a proposal, separate from the production API.

## What supplies the identity?

```rust
enum Lift {}
enum Rebuild {}
let mut lift = BuilderContext::<Lift>::acquire()?;
let mut rebuild = BuilderContext::<Rebuild>::acquire()?;

let mut a = first.entry(&mut lift);
let mut b = second.entry(&mut rebuild);
let x = a.arg();
let y = b.arg();
let sum = b.int_add(y, y);
// b.int_add(y, x);   // expected Named<Rebuild>, found Named<Lift>
```

Only context acquisition in this excerpt returns a result.
The model checks for a duplicate context at acquisition. A context
can serve many jobs sequentially. Opening a known entry borrows
both graph and context for the same lifetime. The value carries that
lifetime and the context type invariantly. The exclusive borrow
keeps the context occupied while a value can still be used. The
shorter borrow of the helper's `&mut BlockBuilder` ends at each call.

```text
Lift context      [A, save x]   [B]   [A, recover x]
Rebuild context   [B, save y]
```

A different context type separates simultaneous builders. A second
live context with the same type is refused even on another thread.
The fixed-size registry is a test stand-in. It can fill, and leaking a
context leaves its claim occupied. This is a real cost for recursive
and parallel applications. No recommendation to add another process
registry follows from the experiment.

For an already unique, live, named module, try using the existing
exclusive module borrow directly. See `UniqueBrand` and `BrandGuard`
in [module.rs](../../../../../../crates/llvmkit-ir/src/module.rs).
That route is a design inference. The model tests the harder case
where graph types coincide. A permanent ID from an earlier use of a
reusable name still needs instance evidence.

The scoped `with_entry` route uses a higher-ranked callback and a
distinct `Scoped` marker. It needs no registry. A reborrow via
`with_position` stays at the same fixed position so its result
can be used by the original builder. Both paths use the same
`twice` helper and `int_add`. Both return typed values directly.

The [previous variant](https://github.com/r3bb1t/llvmkit/commit/e304ed51)
used `try_reserve`. This variant uses standard collection growth and
assumes representable capacities. It exercises the [updated return
policy](../../decisions.md#consequence-for-rust-results). It has no
custom folder, naming conflicts, revision counter or reverse-use
publication. It does not establish that production writes are total.

## What can survive a visit?

The caller owns a `Values<Reg>` between visits. `Reg` is defined in
the caller. The collection holds typed IDs privately and carries the
owner that minted it. Binding it to a writer checks that owner once.
A missing key still returns `None`. A successful lookup needs no
further owner comparison. Inserting a value obtained from the other
active builder is a type error. An arbitrary ID from a separate map
uses checked `admit` instead.

This relies on a single append-only entry with no alternate paths.
It establishes no general dominance rule. A module match cannot prove
that a definition from a sibling block is available. The private
representation still contains ordinary IDs. It does not settle
[D13](../../decisions.md#internal-acceptance-test) for internal helpers.
Deletion, folding, shared control flow, general typing, allocator policy,
performance and integration with llvmkit are outside this model.

## Why the context lives outside the writer

The [weak control](weak.rs) puts the exclusive claim inside a writer
whose values borrow only the graph. The caller saves a live value,
drops the writer and opens a different graph using the released name.
Rust accepts the foreign value. This control also demonstrates that
a factory returning `impl Trait` and a repeated closure expression
can produce identical types across calls.

In the stronger version, using the old value after releasing the
context requires the old borrow to remain live. Rust rejects the
release. Independently, the earlier [borrow control](../owner-loan-probe/weak.rs)
shows why plain invariant borrows of different graphs can coincide.

## Reproduce

From this directory, against the production baseline
[e304ed51](https://github.com/r3bb1t/llvmkit/commit/e304ed51),
run the following with rustup and Python. Stable was Rust 1.101.0.

```sh
set -e
for v in 1.96.0 stable
do
    cargo +"$v" fmt --all -- --check
    rustfmt +"$v" --check --edition 2024 weak.rs
    cargo +"$v" clippy --locked --offline --all-targets -- -D warnings
    python3 check.py "$v"
done
```

The [driver](check.py) runs the caller and weak control, then pairs
each invalid use with a valid counterpart. Both toolchains produced
E0308 at the mixed add, E0499 for overlapping context use and E0505
for releasing a context while its value was still needed. The nested
scope example failed with E0521. These checks cover specific callers. Soundness requires
a separate argument.

## Related designs

* [qcell's TCellOwner](https://docs.rs/qcell/latest/qcell/struct.TCellOwner.html#method.try_new)
  demonstrates a checked claim per marker type.
  [Rust's TypeId documentation](https://doc.rust-lang.org/std/any/struct.TypeId.html#danger-of-improper-variance)
  explains why type variance matters.
* [GhostToken](https://docs.rs/ghost-cell/latest/ghost_cell/ghost_cell/struct.GhostToken.html)
  scopes a fresh identity using a callback.
  [Generativity](https://docs.rs/generativity/latest/generativity/)
  provides the caller macro compared in the [earlier experiment](../owner-loan-probe/README.md).
* [Cranelift's FunctionBuilderContext](https://docs.rs/cranelift-frontend/latest/cranelift_frontend/struct.FunctionBuilderContext.html)
  reuses resources across functions. That is a precedent for the
  calling shape only. The identity rule here is our proposal.
