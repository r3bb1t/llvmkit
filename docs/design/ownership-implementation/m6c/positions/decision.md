# What a retained position actually proves

[Experiment, counters and reproduction](README.md) · [Consumer](client.rs)
· [Provenance](UPSTREAM.md) · [Architecture](../architecture.md)
· [Remaining blockers](review.md)

**Recommendation for review.** Retain the right to append at this
particular open block end. Keep the identity of a read separate from
the current LLVM value that supplies it. Resolve only the relation that
can change. Every path to actual publication still needs the one
exclusive module writer and a coherent graph. Manage both inside the
library. No user-maintained epochs, lists of invalidated values or
publisher parameters.

```text
join stays open            before upstream seal      after equal inputs
  earlier add                      n + 4                   n + 4
  exact instruction I              X + 2                   n + 2
  saved SSA operand                X                       X → n
  other SSA operand                Z                       Z
  next append                      here                    here
```

Here “here” means after the last current instruction. A PHI can enter
at the front and disappear again. Offsets, neighbors and the old operand
of I changed. Its identity, result type and availability for the next
add did not. The [two-link case](README.md#when-the-replacement-can-itself-retire)
also eliminates the **replacement** of a saved read.

## Evidence by transition

These rules are for an append-only construction domain with private,
maintained simplification. They are requirements on each operation.
The [measured subset](README.md#combined-experiment) covers two i32
functions, a self-contained late source and fixed end points. It does
not establish these rules for other writers.

| Event | Persists | Resolve, update or give up |
|---|---|---|
| Append or reborrow this end | Module and function incarnation, block, open end, local operands, admitted immutable shapes | Current tail and adjacency. Borrow the publisher briefly. Register the actual operand occurrences. |
| Demand an automatic PHI | End, earlier non-PHI identities and availability, type of the read | Head order, adjacency, pending inputs and the binding. No stable exact object is promised for the private PHI. |
| Add one legal late edge | Previously registered edge occurrences, their source-specific operands and closed unrelated paths | Extend the actual destination's edge multiset and its records together. Revisit dependent open-path assumptions downstream. A formerly rejected use may now be admissible. |
| Seal incoming edges | Structural closure when recorded by the graph | Check pending inputs separately. A failed completion can leave obligations. The final representative and runtime bits can still depend on upstream blocks. |
| Fill or simplify | Original SSA capture, declared type, maintained meaning and already justified use sites | Update every affected occurrence and reverse use. Revisit dependent PHIs, including users in other blocks. Retire only erased exact identities and follow their SSA successors. |
| Replace one operand of an existing add | Identity, opcode and result type of the surviving add in this grammar | The old operand match, use counts, inferred constant and computations derived from that occurrence may change. |
| Rebind a variable | Variable identity, earlier read and its forwarding history | Only subsequent reads use the new binding. Copying application state changes no graph fact. |
| Fold | An independent constant remains constant. A reused operand inherits its origin and provisional status. | A non-direct substitution needs its own availability and stability proof. Neither a name nor an instruction is guaranteed to have been created. |
| Select the other function | Each retained end, private operand origins, declaration identity and ABI under this vocabulary | Only the short active writer changes. Shared use lists, interning, names, verification and publication health can change. |
| Terminate, abandon or move | Durable owner and typed identities, graph obligations, explicitly retained SSA definitions within their domain | Termination consumes local append authority. Ending a visit ends its local evidence. Recover the actual current position on a later visit. Drop and forget cannot certify completion. |
| Publication interruption | The owner can still report interruption | Stop graph-dependent use everywhere, including through a sibling or a cache. Never infer a usable prefix from an uncommitted rewrite. |

A position contains no blanket dominance claim. A PHI input needs
availability on **its incoming edge**. A local ordinary operand needs
availability at **this use** under every continuation. A reached block
with open predecessors may later admit a bypass. Reuse an independent
proof over closed paths or a maintained SSA relation. Reassess a new
source, target or independent ID at its own boundary. Never revoke a
positive closed-path proof just because there was an unrelated write.
See [cross-block admission](../growth/lineage/paths/README.md#cross-block-admission-under-growth).
The new test keeps its two ends fixed. It does not extend the earlier
finite dominance result to arbitrary CFGs.

Exact runtime equality is a relation between its admitted endpoints.
Rewriting a private PHI must preserve the exact LLVM type, including
nominal identity and every known dimension. A type equality transported
by that operation does not transport object equality, an operand match
or a memory interpretation inferred from a different pointer. Private
typed proofs for non-i32 operations remain to be demonstrated.

## Smallest useful public surface

For one block keep ordinary methods and consuming terminators. For two
open ends offer short selections on the owner of the disjoint positions.
This is the tested shape with names from the [compiling client](client.rs).

```rust
let n = p.first().argument();
let pre = charge(&mut p.first(), n, 4)?;
let x = p.first().use_var(v.x)?;
let first = p.first().int_add(x, 2)?;
// Other instructions and legal work in the sibling can intervene.
let argc = p.second().argument();
let input = charge(&mut p.second(), argc, -1)?;
let reply = p.call_compute(input)?;
let mut compute = p.first();
let twice = compute.int_add(first, x)?;
```

This excerpt illustrates selection. The complete caller also drives
the seals and late source. The helper sees one emitter. Operations
inside a run need no new selection. The cost of returning to a previous
run is one reborrow. The local word's invariant lifetime describes its
origin and outlives that reborrow. Both the lexical binder and scoped
entry reach the same body. A permanently borrowed pair of independent
writers containing the same exclusive publisher was rejected by Rust.
See the [accepted and rejected spellings](README.md#two-positions-and-one-publisher).
Independent unfinished functions need no simultaneous API at all.

Keep plain arithmetic direct when its entire path earns that signature.
The example uses `?` because the existing backend still has genuine
effects. Neither reuse of the end position nor a witness of type equality
certifies publication, naming, interning, literal materialization or a
user callback. A cached operand cannot grant coherence after interruption.
The study does not justify removing errors by inserting assertions. See
the [effects contract](../architecture.md#effect-and-error-contract).

## Private contract for the implementation

1. **Admit once.** Bind the owner and live function, origin, exact block
   end, local state and permitted operation set together. A position is
   neither an arbitrary label nor a free-standing promise about a slot.
   Exclude retargeting, detach, edits, another terminator and reclamation.
   Preserve graph-owned closure even if the caller loses its loan.
2. **Reborrow.** Select an actual still-owned point. Establish publication
   health before touching the graph. Use the fixed end, independently
   maintain the recorded and actual predecessor multisets, and ensure
   every permitted edge writer enforces closure. The cache for these
   checks proves agreement. An incoming list can still grow legally.
3. **Use.** Keep exact local results direct. For automatic operands use
   the particular original read. Retain its origin, established shape
   and availability. Consult forwarding only where replacement can occur.
   The empty-map shortcut requires complete retained history. On a
   changed winner, maintain the original availability guarantee or
   establish the replacement at each affected use before committing.
   Do not substitute the variable's latest binding, an equal-typed object
   or an arbitrary value obtained from the graph.
4. **Publish.** The operation owns the result and all structural uses.
   A simplifier preserves types and dominance, rewrites existing
   occurrences, retires the old exact key and records the successor.
   Keep the barrier until the graph and bookkeeping agree. Recursive
   simplification can change further relations. With several legal
   publications, record each coherent prefix and outstanding work.
   End or consume only the relevant position upon successful termination.
5. **Observe.** An existing-binding query reports current storage.
   Missing need not mean undefined on every path. A demand can create
   a value and complete inputs. Explicitly distinguish the two.
   [Purity](../doctrine-drafts.md#observation-purity) covers refusal as
   well as success. The snapshot compares both SSA records, graph seals,
   selected clock and verification state, point identities and declaration
   scopes, the memo and IR. It omits arbitrary caches and does not
   establish purity merely by printing equal snapshots. The [changed
   continuation controls](README.md#a-cache-hit-cannot-outrank-interruption)
   and [incorrect source controls](README.md#why-compare-all-three-outputs)
   test separate failure modes.

**Trusted seams in this experiment.** The temporary lab_resume accepts
a label and uses a trusted primitive. Its safety here rests on the closed
call sites and private fixed grammar. Production must narrow this to an
unforgeable admitted point. Likewise, the adapter's Fixed and Automatic
distinction is by inspection of these few operations, with default folding
and no arbitrary custom result. The production issuer must carry actual
result provenance, including non-direct reuse. No public raw identity
or unchecked re-entry follows from this experiment. No forwarding count
may stand in for liveness across history release, ID recycling, arbitrary
editing or an interrupted write.

**Cost recommendation.** Keep the no-SSA path free of history and memo
storage. Start with the authoritative forwarding map on the optional
component. There is no reason to revoke a whole position or add a new
observer list per relation. The more precise optional memo demonstrated
which lookups are avoidable. The operation counts do not justify adding
that field to every point.
