# Root identity and independent construction

Base [b60fe720](https://github.com/r3bb1t/llvmkit/commit/b60fe720).
The emission experience, shared emitter, field paths, consuming
terminators, helpers and dynamic equality admission are approved.
Reopen only the source and visibility of construction identity.
No production changes or M7.

## Questions

- [x] Test whether an independent ordinary owner can give unchecked
  local evidence just by borrowing, pinning or checking an ID once.
- [x] Try an outer generative scope with ordinary construction inside.
- [x] Test fresh lexical binding once per root, including repeated sites.
- [x] Hide the context and compare temporary visit scopes with ordinary
  writers. Keep typed IDs in movable application state.
- [x] Locate the exact dynamic checks needed by independent owners.
- [ ] Exercise nested and simultaneous libraries, abandonment, repeated
  visits, equality and nominal invariance. Run the earlier controls.
- [ ] Compare the working caller surfaces and recommend a default.

## First counterexample

Run from here with a disposable output directory.

```sh
for v in 1.96.0 stable; do
    rustc +"$v" --edition 2024 -Dwarnings independent.rs -o "$TMPDIR/independent"
    "$TMPDIR/independent"
done
```

[The weak program](independent.rs) deliberately accepts foreign live
operands. Both owners have a noncopyable session, distinct retained
allocation identities and a nominally invariant shape. The saved ID is
checked against the correct owner. A foreign ID is refused. Yet a value
returned by successful admission in one session can be passed to the
other session's local method. Rust can infer equal borrow lifetimes
for different places. This also compiles when both owners are pinned
and !Unpin. Pinning restricts relocation. It does not make a fresh
Rust type for each address.

The final case shows why even a correct batch check needs a boundary
that ties the issued operands to the consumer. Two successful admissions
do not establish that their results can be combined. There is no unsafe
Rust here. A runtime assertion compares the hidden owners to expose the
mistake that a slot-only implementation would miss.

Keep the [old counterexamples](../weak.rs), [returned alias](../../../validity/construction/loans.rs),
[previous holder experiment](../../../experiments/owner-loan-probe/README.md)
and [compiler controls](../controls). This is evidence against specific
encodings. It is not a universal impossibility proof.

## Scoped module

[Bind the owner outside the loop](outer.md). No public context
parameter is required. The lab uses the existing emission fixture with
its historical thread claim disabled. See [check.py](check.py) for
downstream compilation, feature checks and the LLVM oracle.

## Lexical binding

[One binding for many imperative calls](lexical.md) uses the same
view as the scoped form and requires no ambient state.

## Returning a session from a factory

[Movable ownership and short visits](visits.md) includes nonterminating
loans, error recovery, retained IDs and a consuming entry.

## Separate library and owner admission

[Compare external IDs, batched admission and live reborrows](boundary.md).
The separately compiled [peer](peer/src/lib.rs) requires no context
provided by the application.

## Editor and macro-free configuration

[Editor findings](editor.md) explain how the context parameter disappeared
from ordinary method completion. The check driver has an additional
`--no-macro` configuration that excludes the lexical guard dependency.

## Retaining established facts

[One width proof, fresh authorization on each visit](relation.md).
An immutable relation can travel with the actual two identities and
become local evidence again without another width comparison.
