# A closed installation for binary instructions

[closed.rs](closed.rs) is a safe Rust counterexample to the claim that
append, reverse registration and result issuance always need either a
fallible return or a rollback guard. It models a narrow, ordinary
unflagged i32 addition and return in one append-only definition. The
[external caller](exercise.rs) also exercises folding, nested reborrows,
unwinding, forgetting, migration and later resumption.

```rust
fn twice<'p>(b: &mut Block<'p>, x: Int<'p>) -> Int<'p> {
    b.int_add(x, x)
}

body.visit(|mut b| {
    let x = b.argument();
    let c = b.int_add(b.literal(40), b.literal(2));
    let sum = b.int_add(x, c);
    let d = b.scoped(|e| twice(e, sum));
    b.ret(d);
})?;
```

`visit` can encounter an already terminated body. A fresh entry with
that state excluded would not need this error. The scope supplies only
the invariant loan. Helpers take normal exclusive borrows. No check on
each arithmetic operand, new public token, TLS or finalization call.
The existing independent session research remains necessary.

## What changed and why

1. Fold two constant inputs modulo 2³² or reuse x for x + 0 before
   storage. That wrapping arithmetic implements LLVM. Layouts, counts
   and owner IDs have no such license. A materialized constant's bits
   identify its uses in a bounded 32-step directory. At most one input
   needs that directory after these folds. An empty directory path has
   no semantic effect. In this experiment only fixed-size allocation
   intervenes between creating it and committing.
2. Allocate one fixed-size row **before** constructing its recursive
   fields. Safe `Box::write(Box::<Row>::new_uninit(), Row { ... })`
   consumes uninitialized storage and supplies a complete value. There
   is no unsafe block, unchecked extraction or uninitialized read.
   A simple `Box::new(Row { ... })` trial kept a cleanup edge in
   optimized add. It would take an unwind from `handle_alloc_error`
   followed by an unwind while dropping that brand new empty row.
3. Derive a body-local line label from this nonzero live allocation,
   never dereference a numeric address, and keep it owned until body
   destruction. The test observer renumbers labels in program order.
   These labels are private-storage diagnostics exposed to the harness
   only. They are **unsuitable as public persistent IDs**. Allocation
   reuse, cross-owner comparisons and arbitrary editing require D7/D16.
   The latest line plus return state distinguishes append prefixes here.
   This does not substitute for module-wide revision identity.
4. The first design moved boxes into each use head. Even after removing
   map insertion, [the reduced variation](owned_links.rs) retained three
   optimized cleanup references. Replacing the next field could drop an
   old list as far as the independent callee could tell. Instead each
   operation owns both predecessor links. Each head holds a copyable
   occurrence. Replace left then right. For x + x the second previous
   link is the first occurrence of this very row. Return records its own
   link. No fresh allocation, callback, user destructor, comparison,
   container growth, arithmetic or map insertion in the joint write.
5. The single-threaded `OnceCell` chain only grows. The cursor starts
   empty or on the last row. Walk through an occupied slot, then install
   using `set`. There is no initializer closure. On occupancy the exact
   pending box is retained and the algorithm advances past the occupied
   slot. Between get and set there is no competing writer or reentry.
   An unchanged empty cell must accept the box by the standard library
   contract. At most one hop per append after initial positioning.
   The last action updates the cursor evidence. There is no observable
   prefix between these stores. This is exclusive Rust execution, not
   hardware atomicity. Injecting arbitrary new failure points inside
   this interval would change its contract and require another design.
6. Teardown takes the next row out before dropping the current one.
   Each nested empty slot terminates immediately. Directory recursion
   is bounded by the i32 representation, independent of graph depth.
   A chain of normal recursive `Box` destructors would risk stack loss.

## What ran

`python3 trial.py` built a separate rlib and external client in debug
and release with overflow checks enabled. E0382 rejected use after
return, E0521 foreign inputs, E0499 a competing reborrow and E0308 a
diagnostic source used as an operand. Both profiles processed 100,000
dependent instructions with a high fan-out argument and dropped the
body on a requested 256 KiB worker stack. A second example checked
MAX + 1 and literal return. The main example verified unchanged
state on a user unwind before issuance, a committed prefix on a user
destructor unwind, forgotten loan, migration, resumed code, refusal
after return and pure repeated observation. It reconstructs the
reverse chains independently from forward order, checking occurrences,
heads and exhaustion of links. LLVM 22.1.4 assembled, checked use-list
order, verified and executed both versions. Raw and O2 returned
86, 88, 102, 118 for argc 1, 2, 9, 17.

The external sample times creation, 30,000 dependent emissions and
teardown, alternating order for 11 measured pairs after warmup. One
shared-host run, checked opt 3, in milliseconds (median and range) follows.

| Shape | Prior B-tree model | Closed model |
|---|---|---|
| v + v | 26.71 (10.43–45.49) | 8.14 (2.72–15.78) |
| v + argument | 27.02 (8.94–68.93) | 8.02 (4.88–15.28) |

No performance acceptance claim follows. The models differ in layout,
revision policy and return registration. Timing excludes frequent
visits, name handling and heavy literal use. The directory can cost up
to 32 extra small nodes on a new path. Visits scan to the end and
reverse queries in the test observer build temporary maps. A production
representation must provide efficient indexed resolution, cheap resume,
stable owner IDs, arbitrary-width interning and independent observation
without this harness. Preserve the separation of preparation and a
closed write. Do not select this particular spine on this evidence.

## Bounded enumeration on the actual writer

[bounded.rs](bounded.rs), invoked by the external exercise, enumerates
all sequences of zero through four operations over ten choices, each
with a return or an open prefix. This gives
2 × (1 + 10 + 100 + 1,000 + 10,000) = 22,222 histories in each profile.
The alphabet covers left and right literals, signed boundaries, a
repeated parameter, a repeated previous result, zero and both-constant
folds. The oracle computes constant addition in i64 and truncates to
the low word. It compares immediately observed results and latest
line, all forward operands, every reverse occurrence and repeated
observation, then explicitly drops each body. A release-only mutation
registering the right use as another left use failed the oracle. A
second mutation folding with subtraction failed independently.
Enumeration covers the stated finite domain only. There is no induction
over arbitrary programs or all LLVM instructions here.
