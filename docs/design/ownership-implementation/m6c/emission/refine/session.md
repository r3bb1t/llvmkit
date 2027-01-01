# Two ordinary builders and one saved result

[Complete downstream example](examples/session.rs) · [Refusals](controls/split.rs)

The application owns a context, ordinary module storage and a small
`State` containing an `Option<Id<i64>>`. None of these types carries a
temporary builder lifetime. In the common sequential case pass
`&mut cx` directly. For two simultaneous builders, the same application
can borrow two distinct contexts with **no additional claim**, callback
or caller macro.

```rust
let (mut a, mut b) = cx.split();
let mut left = first.module()?.add_function::<Pair>("mix")?.entry(&mut a);
let mut right = second.module()?.add_function::<Pair>("mix")?.entry(&mut b);
let (x, y) = left.params();
let sum = left.int_add(x, y);
state.record(left.id(sum));
```

The borrowed pair has disjoint invariant types `Left` and `Right`.
They carry the lifetime and identity of the parent. Splitting takes
an exclusive loan of the original context, and the parent cannot be
borrowed again while an old child is still usable. Children cannot
release the thread claim. Their methods are identical. The simultaneous
case does make hover longer. It also requires an enclosing owner.
This is useful for a statically structured pair, not a way to generate
infinitely many distinct Rust types in a runtime loop.

## What crosses the boundary?

```text
first module, mix       sum ── id ──► Id<i64> stored by application
                                        │
second module, mix                      ├── refuse foreign owner
first module, mix on a new visit        ├── admit once ──► use normally
first module, different function        └── refuse local from mix
```

* Direct cross-use of operands fails with E0277 despite equal types,
  equal names and equal SSA ordinals. Repeated splitting with a
  live child fails with E0499. Passing an ID directly to arithmetic
  fails at the operand bound. The diagnostic now mentions availability.
* The fixture uses retained allocation identity for the owner and
  the single-block body. An ID copies these handles and the scalar
  identity. This models a shared brand such as DynBrand. Preserve the
  invariant brand on statically distinct production IDs as required by
  D7. No graph access or publication is needed to retain one.
  Reopening validates the owner and, for local values, the defining
  function. Append-only storage keeps the prefix available in that
  same body. Rust does not establish those relationships for arbitrary
  persistent handles, hence the checked `admit`.
* The ordinary caller intentionally loses a block handle. A new
  scoped visit checks the saved sum once and multiplies it. A folded
  constant, 42, remains legal in another function of the same owner.
  Checking that value in another owner still fails. The caller can
  explicitly materialize a new literal there if desired.
* This tests scalar IDs and one open body. It does not issue IDs for
  arbitrary exact-width binders. A complete implementation must keep
  immutable width facts while separately checking availability at the
  destination. Retaining the identity never confers mutation authority.

The [Mergen expression helpers](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/Semantics_Arithmetic.ipp)
in `lift_add_sub` extend operands explicitly, use `createAddFolder`
and capture operands and results for later work. This design keeps that
ability without requiring an instruction to survive folding.
[bin_lift's iadd](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/src/builder.rs)
used a dynamic call followed by `expect`. Use [the exact shape
binding](exact.md) at admission instead. No backend-specific application
state or architecture convention is required by the library.

Reproduce with `python3 check.py 1.96.0`, `python3 check.py stable`
and `python3 editor_probe.py`. The runner verifies output from each
owner independently.
