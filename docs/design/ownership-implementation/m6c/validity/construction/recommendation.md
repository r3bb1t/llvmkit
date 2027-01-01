# D17 recommendation · Let the last operation return what it completes

**Proposed design for review.** Keep one graph under exclusive ownership.
An open block is a valid prefix. A completed block includes its real
terminator. A completed module must satisfy the supported LLVM structural
rules. There is no ordinary `finish()` in the target API. The existing
verifier stays in service until each production route earns that guarantee.

[Research index](README.md) · [Doctrine proposals](../../doctrine-drafts.md) ·
[Baseline rule inventory](../rules.md) · [Experiments](#evidence-and-reproduction)

**[Interactive walkthrough](last-block.html)** · Download and open locally.
Return from A, forget B's writer and then borrow B again. Try closing B
first. The local operation on A stays the same.

## Start here

```rust
let function = module.add_function::<i64, (i64, i64)>("sum");
let (x, y) = function.params();
let mut entry = function.append_block("entry");
let sum = entry.int_add(x, y);
let module = entry.ret(sum);
```

This body runs in [sum.rs](sum.rs). The last binding is the actual graph
access the caller needs next. In a helper, use `entry.ret(sum)` as the
tail expression. The caller can write `entry.ret(sum);` if it needs no
returned access. The owner retains the completed definition. An attempt
to append through `entry` afterwards fails with E0382.

```text
module ── add_function ──► function ── append_block ──► entry
   ▲                                                      │
   │                                                 int_add
   │                                                      │
   └─────────────────────── ret(sum) ◄────────────────────┘
```

The arrow at the bottom exists when **this writer has the whole remaining
construction**. It can also return the surrounding function builder when
another path still needs work. Select this by the construction authority
the writer received. Never let return type inference alone choose whether
a parent is complete. Ordinary method calls own the transition. A closure
can lend the same writer or take ownership of that same transition.

```rust
// Working scoped body from the repeated-function experiment, inlined here.
let module = module.define("sum", |f| {
    let (x, y) = f.params();
    let mut entry = f.append_block("entry");
    let sum = entry.with(|w| w.int_add(x, y));
    entry.ret(sum)
});
```

The exact `sum` trial fixes the signature, label grammar and valid names.
Its ordinary repeated-function caller uses a fresh guard per definition.
Its scoped caller receives the fresh identity automatically. The
[chain trial](chain.md) goes further and writes the final operand directly
into existing storage. It handles a runtime number of explicit loop
headers. Neither is a full production module implementation.

## Why the extra binding matters

```rust
let entry = borrow_entry(&mut module);
if emit { entry.ret(x); } else { std::mem::forget(entry); }
use_parent(module);
```

Rust must allow the same parent type to reach the last line in both
cases. In one history the graph lacks a terminator. A destructor does
not solve this. A closure returning `()` has the same problem. Even
returning a completed object can be wrong if the callback can substitute
another owner's object. See the [borrow control](sum.md) and
[wrong callback](chain.md#a-failed-scoped-design).

**Smallest tradeoff.** Move the exclusive access into the function and
get it back in the final expression. The underlying durable storage can
stay put. If the caller instead retains the same borrowed parent throughout,
that binding still denotes a builder. It may expose established facts.
Obtaining a stronger type from it alone needs a genuine observation of
runtime state. Never mask this check in a printer or pass entry point.

## The shape of the graph determines the interface

| What the application is doing | What ends the operation | Remaining uncertainty |
| --- | --- | --- |
| Single block or a chain with one current successor | The consuming terminator returns the parent directly. | None for the structural grammar proved by the writer. |
| Known split with distinct arms | Borrow disjoint block fields. A containing operation uses the actual terminated arms, or takes closures that return those arms. | Global resources still require one mutation authority. |
| Discovering blocks as work proceeds | Terminators close individual bodies. The natural next-block query can return a completed parent once no work remains. | There may be a real block or switch to visit. |
| Application decides arbitrary visitation order or streams unresolved input | Revisit an identified open block or supply a missing edge. If it requests publication at an arbitrary point, distinguish unfinished from complete. | The external producer alone knows whether it will supply more. |
| Arbitrary graph editing or external import | Explicit verification establishes the verified state. | Mutation and untrusted input can invalidate existing facts. |

A runtime block **count** is not the obstacle. See [the direct loop](chain.md).
A second independent unfinished path is. Consider finishing A with identical
local data in these histories.

```text
            entry                 entry
            /   \                 /   \
           A     B               A     B
        ret x   ret y         ret x   forgotten before ret
          │                     │
       complete               incomplete
```

A local transition on A alone cannot choose the right answer. Carry a
known relation in the enclosing type, or consult the owner for a dynamic
graph. The [split trial](storage.md) carries real disjoint bodies. The
[discovery trial](discover.md) handles the second case during traversal.

```rust
// Sketch for a consumer already visiting discovered blocks.
// The consumer chooses the order and can keep its own pending program data.
loop {
    match function.next_block() {
        Next::Block(block) => translate_block(block, &mut state)?,
        Next::Switch(switch) => supply_cases(switch, &mut state)?,
        Next::Complete(module) => return Ok(module),
    }
}
```

The state variants in [discover.rs](discover.rs) are concrete. The
sketch's application calls can fail for their own reasons. An input
stream that is allowed to stop with holes needs a way to communicate
that condition. An empty application queue does not establish graph
completeness. Do not impose this traversal on the ordinary sum caller.
If a free-order user explicitly asks to close an incomplete graph,
return the unchanged builder and precise outstanding locations. That
is the restricted use for a checked completion request. Renaming it
would save nothing.

## Maintain facts at the point that creates them

Use storage that distinguishes an open prefix, a growing terminator and
a terminated body. A branch target identifies a block independently of
whether its body has ended. Keep predecessor admission separate from
instruction emission. Persist accepted operations in the graph on each
call. An outgoing edge and its incoming occurrence are one relation.
Indexes for traversal and reverse uses describe that same relation.
There is no second body to replay or synchronize.

| Situation | Incomplete and still legitimate | Contradiction to prevent immediately |
| --- | --- | --- |
| Function | A legal declaration can stand by itself. A required internal body may still be pending. | Publish an internal declaration without its body, or change a relied-on signature behind callers. |
| Block | Its ordinary prefix has no terminator yet. | A second terminator or any instruction appended after one. |
| Edge | Destination exists and may receive more predecessors. | Target the entry, a closed predecessor list or an unrelated function. |
| PHI | The block's inputs for future predecessors are unknown. | Add a real edge without its required values on a complete-edge route, use the wrong type or disagree across duplicate edges. |
| Late schema | A forward reference can still acquire a compatible body. | A known conflicting definition, illegal attribute or impossible layout. |
| Observation | A PHI currently agrees on the inputs seen so far. | Permanently replacing it with that constant while another permitted input could disagree. |

An incomplete prefix need not be serializable as LLVM IR. A closed module
has no holes. D17 rules out admitting known contradictions even when the
caller might later delete them. It does not promise that every partial
program has a completion or that construction terminates.

### Late predecessors and SSA

```text
first call through the header       later iteration
       start ── 10 ──┐            ┌── next = value + 1
                     ▼            │
              value = phi(10 from start, next from backedge)
```

The loop body refers to one stable definition. At runtime it receives
the value associated with the actual incoming edge. For declared typed
block parameters, attach arguments with each edge. A repeated switch
destination keeps one occurrence per edge and the same incoming value
from that predecessor. Check runtime key uniqueness at case admission.
An explicit, incremental PHI interface can instead retain a pending row
in owner storage while the producer discovers inputs. A missing row can
never become visible as a completed PHI.

A known width proves neither provenance nor dominance. A newly allowed
bypass can make an older definition unavailable. Admit an ordinary use
only if every allowed continuation preserves that fact. Otherwise
restrict incoming paths explicitly, supply a block argument or wait
for stronger evidence. See [growth controls](../availability.md).
Keep persistent typed definitions and their edge relationships.
M7's full SSA algorithm, including general edge-defined results, stays
paused. The loop probe uses explicit inputs.

### Function identity and calls

Reserve the typed declaration once and share its identity with its
eventual definition. Legal externals require no artificial body. Register
mutually recursive signatures first. Their direct calls read the exact
signature, convention and ABI properties of the chosen function. Attach
the first block as a definition without changing that function's ID.
An unfinished required body stays in the owner even after an abandoned
loan. Changing a signature in place needs separate editing authority and
reconsideration of every dependent call. See [function controls](../functions.md)
and [call syntax](predicates.md).

### What persists between loans

* Caller state stores typed value identities, including instruction results,
  constants and existing operands returned by folding. Use the configured
  folder at emission. Keep normal naming and optional named calls. A fold
  need not create an instruction. Inspect instructions by traversal.
* Keep scope-independent facts that cannot change, such as the width of
  a surviving immutable typed definition. Keep graph observations and
  inferred facts within their validity period. A proof about current
  predecessors can expire even during append-only growth.
* Give unrelated owners distinct identities. A borrow lifetime alone
  [admits cross-function values](sum.md#a-runtime-number-of-functions).
  Ordinary callers can use an existing unique context or a fresh guard.
  Scoped callers can open a fresh invariant lifetime. The ordinary guard
  prototype uses an existing macro. There is no demonstrated freely
  repeatable zero-setup constructor that gives unrelated same-typed
  instances distinct static identities.
* For mixed persistent stores, check owner, continued existence, exact
  relation and availability when actually unknown. Preserve successful
  admission through helpers. Never add an ownership error to every add.
  Replacement of uses preserves the original identity. Erasure retires it.
  Re-resolve the current instruction or block after edits.
* Use the same constrained core inside the library. The [imported pair](storage.md)
  protects immutable fields, yet a raw constructor can still lie. Isolate
  evidence creation and remove generic restamping. Keep negative controls
  at those boundaries, including same-position substitutions.

### Downstream shape

```rust
app.step(Plus(A, B), &mut entry);
entry.with(|w| app.step(Plus(Address, Offset), w));
let mut next = entry.br();
app.step(Plus(A, Address), &mut next);
```

This is from the [consumer model](client.md). Its session type contains
no builder loan. Arithmetic helpers never manage a cursor or close a
block. The owner decides control flow. For a compiler, a symbol table
can store those same typed results. A read-only analysis of a verified
source may accumulate application facts and explicitly build a different
module. No implicit signature edits, automatic cross-owner mapping,
instruction decoder or CPU-state trait in LLVMKit.

## Publication, editing and verification

An append operation must settle all genuinely fallible inputs before
the first write. Classify exact types, choose the fold, prepare names,
admit targets and make storage available. Commit the instruction, its
uses, edges and invalidations in a closed interval. No user callback,
fallible second insertion or foreign destructor there. Ordinary Rust
allocation assumes representable storage and available host memory.
A fixed width counter, LLVM list bound, capacity overflow or interrupted
writer needs a separate answer. Reserve typed errors for actual unknowns.
An infallible signature obtained by an assertion would violate D17.

For general edits consume verified access first. A cached analysis of
a prior graph and a proposed edit matched against old operands are
different things. Invalidate the former according to its dependencies
and check the latter against the exact current target and premises.
Keep the [M5 interruption barrier](publication.md) until every relevant
commit has a total write path or safe recovery. A caller can catch an
unwind inside a callback. Forgetting an open handle never closes it.
Keep accepted prefixes reachable in owner storage, including on early
return. Incomplete work may be retried through owner admission where
supported. Abandonment never silently publishes a partial module.

```text
external text ── parse ──► unverified graph ── verify ──► verified access
builder prefix ── proven completion ──► structurally valid graph
arbitrary edit ──► changed graph ── verify ──► verified access
```

Today a production route still needs D8 verification before granting
verified access. Proven grammar alone cannot bypass unresolved metadata,
storage and emission paths. A promise of verifier-free construction is
conditional on [predicate coverage](predicates.md), including the exact
LLVM version. The measurement's corrupt-index case shows why empty
pending state alone is insufficient. An independent verifier remains
valuable in differential tests even for a future fully proved subset.
Execution semantics, poison, source traps and semantic promises on
attributes remain a separate D10 discussion.

## Evidence and reproduction

Use [the index](README.md) from this checkout. [Comparative timings](measure.md)
cover both caller styles and a corruption control. The [source
inventory](sites.md) and [rust-analyzer driver](lookups.py) trace LLVMKit.
[Positioning and folding](sum.md) compare LLVM 22.1.4 with pinned main.
[Cranelift and Mergen](discover.md) inform the treatment of late edges.
[Existing downstream calls](client.md) informed the application probe.
The experiments compile real Rust and use LLVMKit to parse and verify
emitted fixtures. They do not execute LLVM, implement the general
verifier, prove LLVM compatibility or change production behavior.

## Order of work if approved

1. **Fix evidence issuance first.** Address [schema invariance](../../review.md)
   and the [configuration discrepancies](../functions.md). Lock owner,
   function and position relations internally. Require the substitution
   and cross-owner controls to fail at the correct boundary.
2. **Define the storage and write boundary.** One authoritative graph,
   owner-held open prefixes, durable exact IDs and coherent use indexes.
   Require failpoint, unwind, forget, name and capacity tests before
   promising any direct return that currently depends on publication.
3. **Prove a narrow vertical slice.** Ordinary sum, scoped sum, constants,
   typed direct calls and independent application helpers. Require the
   same semantics in both styles, no artificial finish and correct
   diagnostics for stale handles. Keep D8 as the independent oracle.
4. **Extend the graph grammar.** Add fresh successors, fixed splits,
   arbitrary block visits, switches and late PHI inputs. Compare edge
   indexes and dominance against independent reconstruction. Exercise
   forward declarations, mutual recursion and abandoned writers.
5. **Audit every alternate writer and editor.** Include folders, SSA
   entry points already present, mutation passes, metadata, global flags,
   attributes, reverse uses and analysis invalidation. Recheck external
   parsing as an independent unverified route.
6. **Decide on D8 exemptions per supported route.** Require predicate
   evidence, serialized differential results and counterexamples on
   pinned release and main. Keep remaining verification wherever the
   proof is incomplete. Reassess the public spelling with real callers.
   This plan requires approval. M7 has no implementation step here.
