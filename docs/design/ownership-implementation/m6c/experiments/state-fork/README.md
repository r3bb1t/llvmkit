# Keeping a populated map across a branch

[Decision log](../../decisions.md#application-state-access) ·
[Compiled caller](caller.rs) · [Earlier visits](../state-access/README.md)

**Keep the parent's values available in each fresh child.** Let the
application choose how it shares or copies its state. Each child needs
its own permission to write and to use new definitions.

```text
                  parent saves x in slot 7
                     /              \
                    /                \
           left reads x            right reads x
           saves y = x + x         cannot use y
              /      \
             /        \
         a reads y   b reads y
         saves z     still reads y
```

All four children in this example have exactly one incoming edge, fixed
at creation. Every path to either grandchild passes through left. An
existing destination that could also be reached directly from right
would need separate evidence before using y.

## What the caller writes

An ordinary borrow can populate the map over multiple visits. To branch,
take ownership of the open block. The test is a value computed with its
writer. The terminator consumes that builder.

```rust
let mut builder = parent.into_builder(&mut owner);
let Visit { mut block, state } = builder.parts();
let cond = block.icmp_gt(state.get(7), 0)?;
state.flag = Some(cond);
let (mut left, mut right) = builder.cond_br_new(cond)?;
```

The [second branch](caller.rs#L145) uses a closure and the same terminator.
Both use the [same getter and setter](caller.rs#L46). A saved ID can
still be observed separately. Passing it to the setter fails. The older
trace backend reports allocation errors, hence the question marks.
Neither inheriting a value nor calling the setter adds a failure.

## Why this works

The function and exact IR type remain invariant. So do the builder and
keys identifying each branch. The [driver](check.py) changes the earlier
model so the lifetime representing **where an operand is available** can
shorten. The parent lifetime outlives either child lifetime. Neither child
is known to outlive the other. Rust can carry this one-way relationship
through a [covariant collection](https://doc.rust-lang.org/reference/subtyping.html#variance)
without visiting its elements.

The application implements [one split](caller.rs#L91) for its state.
Its body is `(state.clone(), state)`. The signature matters. The two
[child keys](children.rs) bind each output to its intended builder.
Without those parameters, Rust could infer the outputs in the opposite
order when a helper swapped the bindings. That alone would still give
both sides valid parent operands, but could reverse application choices.
The keys fix the order at this call. LLVMKit cannot check that an
application chose the intended available value for a branch.

The [work queue](work.rs) assembles the condition and block under one
site before handing them to storage. Storage sees one opaque associated
type. It cannot reach inside and swap the conditions. The [graph adapter](bridge.rs)
changes the markers of two fresh builders. It has no reason to access
the application's map. The experiment retains the earlier exclusive
owner loan and the opaque type that captures it.

## What gets copied

To reproduce the copy counts against [fd6d1b7f](https://github.com/r3bb1t/llvmkit/commit/fd6d1b7f914f13d1695d5ac1c9b8448941dd2ef1)
with this trial, run `python3 check.py stable` here. See the [caller](caller.rs#L111)
for the population loop and assertions before and after each split.

The trial fills 256 slots with distinct results. Both branches share
the existing storage initially. An ordinary Rust [copy on write](https://doc.rust-lang.org/std/rc/struct.Rc.html#method.make_mut)
separates a writer from other readers when needed.

| Application storage | At either fork | First write while shared | Total payload copies in this run |
| --- | --- | --- | --- |
| `Rc<HashMap<u8, V>>` | One extra root reference | Whole map | Two maps |
| Two levels of `Rc` with 16 pages of 16 entries | One extra root reference | 16 page references and the affected page | Two roots and two pages |

The table omits the instrumentation around the payloads. Counters track
clones of roots and pages. This is a count of copies for this sequence,
not a timing result. Updating a second slot on the same unique page
required no further copy. Plain `HashMap::clone` would copy at the fork.
A persistent map such as [rpds](https://docs.rs/rpds/latest/rpds/map/hash_trie_map/struct.HashTrieMap.html)
is another candidate. Its variance and costs have not been tested here.

[Mergen saves and restores application state](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L696-L731).
[LLVM's immutable map](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/ADT/ImmutableMap.h#L63-L106)
also represents updates with new roots. These are storage choices.
[LLVM's rules for uses](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Dominators.cpp#L284-L331)
are a separate issue. The example uses ordinary definitions before a
conditional branch. Instructions producing results only on particular
edges need their own rules.

## Checks and boundaries

Run from this directory against [fd6d1b7f](https://github.com/r3bb1t/llvmkit/commit/fd6d1b7f914f13d1695d5ac1c9b8448941dd2ef1)
with these files. The [driver](check.py) compiles separate crates in a
temporary directory. It combines the earlier graph and visit experiments
with these changes in memory.

```sh
for v in stable 1.96.0
do
    rustfmt +"$v" --check --edition 2024 ./*.rs
    python3 check.py "$v" --clippy
    python3 check.py "$v"
done
```

Rust 1.101.0 and 1.96.0 accepted both representations and both builder
styles. Each run recorded 272 events, with zero calls to the graph's
dynamic availability check. A separate audit followed the parent links
for every operand. Rust-analyzer resolved the ordinary condition to
`Value<'_, bool, impl Site>` and the scoped one to `Value<'_, bool, Tag<'_>>`
in the assembled caller. Its ordinary getter returned the corresponding
integer type.

For those LSP queries, put the driver's assembled sources in separate
Cargo crates with the dependencies shown in `build`. Use the default
paged layout and run these queries from that scratch workspace.

```sh
ra def caller/src/main.rs 128 41
ra types caller/src/main.rs 124
ra types caller/src/main.rs 126
ra types caller/src/main.rs 147
ra hover caller/src/main.rs 132 27
```

The driver tries 15 invalid variations per compiler. They include
reusing the consumed builder, moving a value between visits, using a
sibling's result inside the queue, exchanging the split outputs and
swapping the conditions inside storage. Rust rejected all 15.

Three deliberately weaker controls show why those checks matter.

* Store the condition separately under a common storage lifetime. An
  internal condition swap compiles.
* Give both children the parent's site during the split. An internal
  use of a newly created sibling value compiles.
* Under that same weakening, [Clone](https://doc.rust-lang.org/std/clone/trait.Clone.html)
  can preserve an `Rc<Cell<Option<V>>>` shared by both branches. A write
  on the left silently changes a getter on the right. The independent
  audit rejects the resulting trace. The distinct child types reject
  that split before execution. Shared counters containing no operands
  work in both versions.

This leaves real limits. Invariant storage containing operands needs an
explicit conversion or different layout. An application can always use
the wrong *available* operand. The trace model cannot certify program
semantics. The package still uses a common private storage lifetime and
a function pointer to prepare the selected item. Initial stamping, key
creation, graph storage, interruption recovery and the full D13 review
remain open. The new code forbids unsafe Rust through its enclosing
crates. The earlier guard dependency uses unsafe internally. This trial
does not address late predecessors, graph edits or general SSA joins.
