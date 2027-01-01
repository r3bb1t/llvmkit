# How many functions can I build at once?

Proposed architecture after the [experiments](README.md). The optional
SSA attachment, graph-owned seals, independent application knowledge and
source-specific availability decisions are approved. This extension and
its spellings remain for review.

**Make the scheduler choose the next function. Give the graph one
publisher.** The application may keep any number of unfinished definitions.
The ordinary way to switch is to end a short borrow and select another
block. A separate suspension API adds nothing. Allow optional simultaneous
local borrows when an algorithm really benefits from retaining two insertion
points and their current operands. Keep the ability to write shared graph
state exclusive.

```text
 Long lived                             Brief
                                        ┌──────────────────────────┐
 even   entry ✓   step …   join … ─────►│ append a call to odd     │
 odd    entry ✓   step …   join …       │ register the callee use  │
                                        │ link it in even          │
 module   types  constants  @rate       └──────────────────────────┘
                                           one publication at a time

 Next turn   odd may append, even stays open, @rate keeps its identity.
```

| Request | Proposed answer | What the experiments actually show |
|---|---|---|
| Keep a large set of incomplete functions | Yes, bounded by resources and local IR preconditions | 64 unfinished ordinary functions and an exhaustive two-function scheduling test |
| Two independent local borrows | Yes, with disjoint selection and distinct fixed origins | Two simultaneous locals, their operands crossing sibling turns, no runtime borrow flag introduced |
| Two independent fully empowered writers on one module | Exclude for this architecture | Raw and adapted overlap fail to compile. Real calls reach shared mutable state. This is a design constraint, not a general impossibility theorem about Rust. |
| Parallel work | Keep compatible | Worker handoff and concurrent application work run. Same-module concurrent IR mutation is unproven and outside this proposal. |

## Ordinary use first

The [plain example](examples/rounds.rs) is a real loop using today's
typed IDs with no attached state. The [frontend](examples/frontend.rs)
shows how the same scheduler can retain typed functions, variables and
labels over moves. Its shared visit function can run under a lexical
root or the scoped interface. For instance, this excerpt emits the
recursive call and leaves the block available for a later visit.

```rust
let mut step = g.block(f.body, f.step)?;
let n = step.argument();
let less = step.add(n, -1)?;
let recursive = step.call(callee, less)?;
step.set(f.partial, recursive)
```

The proposed production style below is illustrative. Keep the approved
inherent instruction methods. Only an independent key, an open position
or another actually missing premise should need admission. Publication
failure still has to be represented wherever the underlying path can
refuse. The runnable lab keeps the backend's Results.

```rust
// Illustrative ordinary code. Both functions can still be unfinished.
let peer = module.declare::<i32, (i32,)>("odd")?;
let this = module.declare::<i32, (i32,)>("even")?;
let mut even = module.start_body(this)?;
let mut entry = even.append_block("entry")?;
let n = entry.argument();
let next = entry.int_add(n, -1)?;
let answer = entry.call(peer, (next,))?;
entry.ret(answer)?;
// The same peer declaration can be defined on a later turn.
```

Do not conflate `declare` with claiming a body. A typed declaration
freezes the signature, calling convention and relevant ABI facts. Calling
it never borrows the definition. Adding a body preserves its identity.
A legitimate external declaration may remain empty. A claimed required
definition stays pending even if no block was ever appended. Starting a
second definition or adopting an already authored body into fresh SSA
must fail before mutation. Resume via the existing key. A variable,
retained SSA operand, local function parameter and exact LLVM result
continue to have different meanings. There is no module-wide SSA variable.

### What changes when visiting a sibling?

| Fact | Treatment |
|---|---|
| Same live declaration, exact type, interned constant or declared address | Reuse within the admitted module root. A shared address does not prove a load's contents. Imported keys still require instance admission. |
| Function-local append point held exclusively | Sibling appends cannot move it under the restricted vocabulary. Retain the argument and admitted local operands there. A newly selected point needs its own proof. |
| Function-specific SSA state | Keep one attachment with the owner. Never restore a copy. Edges and bindings belong to that function. Closing one function cannot close a peer. |
| Global reverse-use count, text order, complete body set | May change immediately on a sibling turn. A call adds a use even when the callee is unfinished. |
| Which function to call, which block to schedule | The application decides. The graph enforces owner, signature, availability and legality. |

A nonlocal write hidden behind a helper, inlining, a custom folder or an
alternate API cannot share a live-point proof unless it preserves the same
conditions. Newly created types can be shared once admitted. Completing
an opaque identified type does not justify assumptions about a previously
unknown layout. Fold only with previously established facts or maintain
the dependent computation explicitly. The study exercised a shared i32
function type and constants. It did not re-prove schema or folding coverage.

## How to divide authority

1. **Module.** Own the graph, identity domain, shared interning, declarations,
   global references, reverse uses, structural closure, obligations and
   publication health. Register uses through the existing structural path.
   A failed admission publishes nothing. An interrupted write must bar
   *all* affected access, including via another local, until coherence is
   restored. Keep independent verification.
2. **Function.** Keep local names, layout, insertion authority and
   pending blocks associated with their actual function. A private optional
   component owns the mutable SSA bookkeeping. The plain owner needs no
   automatic SSA table. Retain rows while needed. Before reclaiming an
   attachment, settle obligations and history and prevent stale keys from
   naming another attachment. The lab forbids reuse outright.
3. **Visit.** Check actual owner and incarnation before slot lookup.
   For simultaneous loans check disjointness once. Derive a separate
   invariant origin for each fixed point. Only the matching publisher
   may apply a change. Ordinary emitters bind both sides internally.
   New data can be declared with publication authority. End table borrows
   before adding another row to a movable table. Releasing a borrow can
   never count as completing a definition.
4. **Application.** Clone schedules, keys and path facts. Transfer the
   idle owner between workers when the chosen fields permit it. Do not
   require Send or Sync of every frontend or custom folder. Allow nested
   independent owners. No TLS, global active session, per-function macro
   or runtime borrow manager is needed for this division.

## What about parallelism?

A lock around whole-module emission serializes it and adds contention
and reentrancy concerns. A runtime borrow cell can reject a nested call
or panic. Neither supplies a proof that a stored operand belongs to this
function. A per-function mutex still misses the common use of a global,
a callee, a constant or an interned type. Independent scratch modules
need relocation of identities, uses, types and declarations on merge.
A command buffer delays visibility and folding. Neither model is an
equivalent implementation of this immediate construction interface.

Keep a narrow publisher internally. Parallel frontend discovery, decoding
or type inference can feed that owner in application-chosen order. A future
parallel graph would need a separate demonstration of disjoint local writes,
coherent shared identity allocation and uniquing, atomic visibility of
forward and reverse edges, conflicting names, observation order, interruption
and recovery. It must preserve happens-before relationships and avoid
publishing half an instruction through another worker. A future scheduler
can differ without changing the meaning of a typed ID. No new lock,
transaction object, Send bound or execution framework belongs in today's
ordinary API.

## Recommendation for review

Use short ordinary visits as the default. Keep split authority as an
internal design requirement. Defer a public split API until a consumer
actually needs multiple retained local operands while alternating. The
[fixed-point experiment](README.md#can-the-alternating-path-avoid-those-repeated-position-checks)
shows why the architecture should allow it. It retained two admitted
positions with normal publication and byte-identical results. The
[external split](examples/incremental.rs) supports independent automatic
SSA states but still pays the existing builder re-entry cost. The
[combined test](README.md#two-live-functions-and-one-interrupted-publication)
exercises the provisional case with that checked re-entry. These are
separate results. A function-wide lock is unnecessary for the sequential
publication contract.

### Remaining proof obligations in order

1. Close the [production findings](../production-findings.md) at their
   actual boundaries before relying on them. Keep the existing independent
   controls. No production fixes are part of this proposal.
2. Enforce one active attachment for a function's lifetime, including
   claim before its first block, interrupted attachment and any later
   reclamation. Preserve the distinction between an external declaration
   and a required definition. A read-only completeness query may neither
   seal a neighbor nor call a completing operation as a test.
3. Establish whether the cheaper private positioning path composes with
   maintained SSA evidence. Keep independent owner checks and interrupt
   barriers for every access that needs them. Changing the predecessor set
   of a point's own function or simplifying its operands requires a new
   proof. Do not extend the two-position count to these operations without
   measuring them in the same experiment.
4. Only then consider a public simultaneous-loan convenience. Keep a
   simple ordinary writer and closure-based construction on the same
   operations. Revisit parallel mutation only with a real workload and
   an independently justified publication protocol.
