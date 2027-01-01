# A direct builder without a fresh macro at every definition

[Ordinary and scoped caller](examples/identity.rs) · [Weakened designs](weak.rs) ·
[Compiler controls](controls/owner.rs)

Move module completion and operand freshness onto different inputs.
The surrounding module is moved into the body. Freshness comes from a
short, exclusive borrow of a context that remains in the application.

```rust
let mut cx = Context::try_current()?;
for _ in 0..3 {
    m = body(m.open(&mut cx));
}
m = m.define(|block| body(block));
```

The first trial fixes the declaration and signature. See the current
caller for the refined spelling. The body returns the actual module.
It **never** returns a reference through which the caller can reborrow
the context while preserving the old point. The caller has to use its
original place again. This is the crucial difference from the previous
[returned-loan failure](../../validity/construction/loans.rs).

## What enforces the separation?

- `Point<'v, R>` is invariant in the exclusive loan and the context
  identity. While an ordinary value can still be used, opening the
  same or a different owner through that context fails with E0499.
  Dropping and reacquiring fails with E0505. A [retained ID](session.md) requires a separate admission at the next visit.
- One ordinary `Local` claim per thread is checked on acquisition,
  outside all emission. All live evidence is confined to that thread.
  The ordinary model uses only safe Rust. Forgetting a context leaves
  that claim busy. No release on a forgotten value is assumed. TLS
  access failure also refuses acquisition. An application requiring
  unlimited ordinary roots cannot assume a free unique claim.
- `Context::scope` introduces a fresh invariant root without acquisition.
  Several owners can be live at once. A [borrowed pair](session.md)
  also permits two ordinary contexts without another claim. Bind it around an entire driver
  when desirable. `with_entry` introduces the shorter function identity
  itself. The callback returns the actual parent marked with that
  origin. The two entry modes share instruction code.
- This minimal combination revealed another counterexample. Let both
  entry modes issue the same lifetime-only brand. Inside a scoped call,
  a sufficiently long-lived ordinary context can be reborrowed at the
  scoped lifetime. The weak caller compiles and combines different
  owners. Keep ordinary points and scoped visits in distinct types.
- The owner marks the body started **before** handing out the writer.
  Losing even an empty writer leaves incomplete work. It cannot expose
  a completed parent. A caller can forget or abandon an ordinary value,
  so completion cannot depend on a destructor.

## Alternatives

| Candidate | Actual limitation |
| --- | --- |
| Fresh `impl Trait` from a factory | Same defining item, same opaque type on repeated calls. |
| Closure expression as unique type | Repeated execution of the same site gives the same type. |
| Two unrelated mutable anchors | Rust can choose the same lifetime for both. Invariance alone permits equality. |
| Independent checked IDs | Honest for import. A per-operation comparison on already proved local operands is unnecessary. |
| HRTB only | Excellent scoped option. A generic function item `m.define(body)` failed to implement a sufficiently general FnOnce in this trial. The inline adapter instantiates body inside the binder. |
| Guard macro | Previously established unrestricted lexical freshness. Still useful for arbitrary independent roots without TLS or a callback. No longer mandatory. |

This is evidence for specific limitations, not a language impossibility
theorem. Rust's ordinary return type does not by itself quantify a
fresh type per dynamic invocation. A macro-free direct interface needs
a source of uniqueness. This version pays one explicit claim, or one
outer binder for a whole group of ordinary calls. The tradeoff belongs
at the root. A production design must also consider duplicate library
instances, TLS teardown and possible cross-thread transports before
adopting a worker-specific claim.

Run `python3 check.py 1.96.0` and `python3 check.py stable`. The
weak designs report actual cross-owner acceptance with no unsafe code.
The real downstream controls compile the valid source first, then
require the failing variant to produce the expected diagnostic.
