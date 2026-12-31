# Keeping a queued block with its value

[Decision log](../../decisions.md#internal-acceptance-test) ·
[Caller](caller.rs) · [Earlier counterexample](../d13-probe/README.md#borrowed-access)

The application has a queue of blocks. Each carries a running total.
Both totals are `i64`. Only the left branch computed `x`.

```text
                  input
                  /   \
      left computes x  right keeps input
              |             |
              v             v
          [left, x]   [right, input]     same Rust type in the queue

    reorder whole items                 allowed
    exchange only their saved values    rejected in the queue implementation
```

In the earlier model the module storing a block could exchange the saved
fields of two unrelated items. A caller could not express that operation.
This trial keeps a common Rust type in the queue and gives each opening a
distinct lifetime inside the queue implementation. An ordinary writer and
a scoped call use the same helper.

```rust
let saved = {
    let (mut ir, mut field) = a.builder(&mut f);
    double(&mut ir, &mut field)?
};
assert!(matches!(f.observe(saved), Some(Event::Add { .. })));
// The queue can move a between these visits.
a.with_builder(&mut f, |(mut ir, mut field)| {
    assert_eq!(field.get().id(), saved);
    double(&mut ir, &mut field)
})?;
```

The result ID survives for observation. The field stores the current
operand. Neither visit needs to search the graph to decide whether that
operand may be used. The `?` in this older trace model includes fallible
allocation. It says nothing about the proposed arithmetic API.

## What protects the pair

* The [queue](queue.rs) requires the block and the input to agree on a
  site at construction. An ancestor value can be projected to a child
  using the earlier model's checked type relation. Each fork consumes
  the old item and returns children of the same queue type. Runtime
  depth does not build up a longer Rust type.
* The [generic storage crate](package.rs) knows only a type family. It
  stores one opaque item inline. The internal storage parameter is
  `'static` for every instance. That parameter establishes no uniqueness.
  Construction, borrowing and consumption all require a callback valid
  for any site lifetime. The queue's block and value are invariant in
  that lifetime. Opening a second item cannot unify their sites. The
  caller borrowing an ordinary writer needs no callback.
* The [graph adapter](bridge.rs) consumes a key to stamp a matched
  pair together. The types for a stored site and a writer visit are
  distinct. Lending borrows the same function exclusively and projects
  the block and field together. Matching lifetime spellings alone would
  be insufficient for independent owners. This model starts with a
  fresh function identity.

## Evidence and limits

Run from this directory with these files against
[bed26189](https://github.com/r3bb1t/llvmkit/commit/bed26189a4bdf30771c024080637ec6495650e82).
The [driver](check.py) compiles the earlier graph in memory with its
operand projection and the new adapter, leaving out its earlier queue.
It uses the locked `generativity` dependency for the function guard.
The experimental Rust crates forbid unsafe code. The guard dependency
uses unsafe internally.

```sh
for v in 1.96.0 stable
do
    rustfmt +"$v" --edition=2024 --check ./*.rs
    python3 check.py "$v" --clippy
    python3 check.py "$v"
done
```

Rust 1.96.0 and 1.101.0 accepted the ordinary and scoped caller at
depths 0 and 128. The graph's explicit availability check counter
remained zero. A separate trace audit checks the definition and source
of each operand after construction. This is a correctness experiment,
with no wall time or memory performance claim.

| Deliberate change in the driver | Outcome |
| --- | --- |
| Move the complete items | Runs and passes the trace audit |
| Queue the left result with the right block | Rust rejects the mismatched sites |
| Pass a bare ID into the typed field or terminate twice | Rust rejects the call |
| Read IDs from nested openings | Compiles |
| Swap the values or blocks across nested openings | Rust rejects the lifetimes, even with a static function parameter |
| Return the other item's value when consuming both | Rust rejects the lifetimes |
| Borrow another writer to exchange live fields | Rust rejects the overlapping mutable loans |
| Access the value by field name inside generic storage | Rust cannot name that field on the abstract type |
| Expose the common storage lifetime in the loan | The swap compiles and the trace audit detects the wrong path |
| Inject a raw ID setter inside the graph adapter | The setter compiles and the trace audit detects the wrong path |

**D13 remains open at the representation.** In the graph crate,
swapping values with distinct stored sites fails. Swapping their raw
ID fields compiles. The adapter projects a mutable ID internally and
relies on its typed setter. The caller has no raw setter in the
unmodified trial. A production design must address that remaining
authority before adopting this representation.

The trial covers a scalar field and fresh successors with fixed incoming
edges. It does not demonstrate arbitrary application records, shared joins,
late predecessors, an open loop, edits, folder substitution or publication
into LLVMKit. See the [open loop](../availability-under-growth/loop.md)
for the separate question of when a path may bypass a definition.
