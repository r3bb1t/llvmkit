# Which SSA definition did I keep?

**Approved after f3dce339.** The three identity roles, private automatic
PHIs, explicit SSA retention, construction-limited simplification history
and authoritative sealing are accepted. The [application path study](paths/README.md)
compares cross-block admission and [placement of the exclusive bindings](paths/README.md#decision-for-review).

Research starting at `d606d50c` on feature-71/m6-in-progress. The
[previous caller](../README.md) already distinguishes the uses repaired
by SSA from guesses that have no entry in the graph. The [state fork](../README.md#a-stale-state-can-still-publish-an-edge)
is the regression to beat. Production and M7 remain paused.

**Review checkpoint.** Start with the [recommendation](#recommendation)
and [what a seal must protect](#where-the-seal-must-live). The
[receipt](examples/receipt.rs) keeps an earlier operand. The
[loop](examples/nested.rs) uses only current variables. See
[D12, D13 and D16](../../doctrine-drafts.md) for proposed amendments.
No replacement of a published doctrine is implied.

| What to reproduce | Run here with Rust and rust-analyzer 1.96.0 and LLVM 22.1.4 |
|---|---|
| Current SSA definitions, references and editor navigation | `python3 navigation.py` |
| Emitter hovers and completions | `python3 editor_check.py` |
| Loops, late edges, retained operands, rejection and execution | `python3 cases.py` |
| Downstream compiler and wrong-answer controls | `python3 controls.py` |
| Forwarding links and comparison counts in a disposable copy | `python3 forward.py` |
| Closure, alternate writers and forwarding in the same disposable build | `python3 gate.py` |
| Exact LLVM IDs after releasing SSA history | `python3 settle.py` |
| External crate quality checks | `cargo +1.96.0 fmt -- --check` and `cargo +1.96.0 clippy --locked --all-targets -- -D warnings` |

Use the checkout at `6530abf8` for the integrated gate experiment.
The settlement control and extended LSP queries follow `6d7e42b7`.
Set `LLVM_AS`, `LLVM_OPT`, `LLVM_USELISTORDER` and `LLVM_LLI` to
llvm-as, opt, verify-uselistorder and lli if the defaults differ.
Set `TMPDIR` to a writable executable filesystem with space for a clean
build. The most recent editor runs reported watcher warnings and the
production workspace also reported dependency cycles. Navigation
returned the referenced definitions. Do not treat reference counts
as an exhaustive inventory.

## Questions to test

* Does keeping just a variable or a block and variable identify the
  operand read before a later write? Can local arithmetic avoid exposing
  provisional identity? Compare keeping the actual instruction alive,
  a separate binding, and following simplification explicitly.
* Can an exclusive graph owner reject a late edge submitted from an
  otherwise valid snapshot after another visit closed the target?
* Does successful sealing settle identity, incoming values, both or
  neither when the inputs are cyclic? Exercise nested loops and revisit
  the same saved definition after several simplifications.
* Which checks are still necessary, and what can be settled once per
  origin, visit or edge? Compare execution as well as structural IR.

## Source boundaries

In [ssa_builder.rs](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
the owner of a variable declaration matters independently of the function.
`write_variable` updates the current binding. `read_variable_in` first
checks the admitted block, then uses that binding, creates a pending
PHI or chases predecessors. `try_remove_trivial_phi` can replace users,
retire an identity and revisit dependent PHIs recursively. `resolve`
follows a separate forwarding map and compresses the traversed path.
`Module::resolve` must continue to identify the original object only.
Use `python3 navigation.py` here with rust-analyzer 1.96.0. Compare with
[production admission](../navigation.py).

LLVM 22.1.4 [WeakTrackingVH](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ValueHandle.h#L198-L209)
can follow replacement and is unsuitable as a mutable map key.
[SSAUpdater](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Transforms/Utils/SSAUpdater.cpp)
distinguishes availability at a position from the definition at block
end. The [PHI query](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Instructions.cpp#L200-L216)
reasons about materialized incoming values. None of these gives a
cloned construction session the right to add a predecessor. The Rust
research narrows forwarding to authorized SSA simplification.

## Retaining an earlier read

[Actual consumer](examples/receipt.rs) · [Graph owner](src/lib.rs) ·
[Write-once fallback](src/history.rs) · [Driver](cases.py) · [Provenance](UPSTREAM.md).

```text
entry (42) ──────────▶ prices (P) ─────▶ bill (Q)
   └── late (42 or 43) ───┘                 │
                                      save Q and Q+1
                                      write rate = argc
```

The same `rate` and `bill` identify two reads with different meanings.
The original operand is needed after the write. Keeping only the variable
or even the pair (block, variable) cannot recover it.

```rust
let price = b.read(rate)?;
let old = b.retain(price)?;
let plus_one = b.increment(price)?;
let charged = b.retain(plus_one)?;
b.set(rate, b.argument())?;
// After the queue moves and another writer visits the graph
let previous = b.resolve_ssa(old)?.value;
let current = b.read(rate)?;
```

The example keeps provisional LLVM IDs private. A local word passes
straight to arithmetic. Its exact earlier SSA meaning can be retained
explicitly. A private write-once variable in the original block makes
this possible with production APIs today. It never writes a hidden IR
instruction. The cost is another variable declaration and binding per
retention. The first experiment limits resumed use to the same open
block. A later use elsewhere needs its own availability evidence.

One non-cloneable owner encapsulates the actual module and its sole
`SsaState`. The latter's sealed set is authoritative inside this surface.
The consumer can copy its entire job. Both lexical and scoped loans
consult the same state on a new branch. After sealing bill a copied job
attempts a new branch there. It fails before changing the printed prefix.
The legal late branch to prices still succeeds. The test also rejects
a foreign variable and definition and checks the exact argument ID
through movement. This restricts the writer set by construction. The
raw production clone problem remains outside this surface.

Run from this directory on the commit introducing `examples/receipt.rs`.
Use Rust 1.96.0 and set LLVM_AS, LLVM_OPT, LLVM_USELISTORDER and LLVM_LLI
to matching LLVM 22.1.4 tools if needed. The Python drivers use a writable
executable temporary directory.

```sh
cargo +1.96.0 clippy --locked --all-targets -- -D warnings
python3 cases.py
cargo +1.96.0 run --locked --example receipt -- distinct
```

For argc 1 and 2, the receipt returns old price + (old price + 1) + argc.
Raw and O2 execution gave 86 and 87 with equal prices, 86 and 89 with
different prices. Both variants retire Q when bill is sealed. P can
still change after that event. Equal incoming prices later retire P as
well. In each visit the lab separately checks the original LLVM ID for
the expected live object or `ErasedValueId`. The retained addition stays
the exact same object even as its operand changes. An immutable result
identity guarantees neither an immutable operand list nor constant bits.

## Reusing the existing forwarding map

Run `python3 forward.py` from here using the same tools. The experiment
compares the unchanged receipt at `9b1326e6` with a disposable copy.
[The script](forward.py) adds a [query and diagnostic counter](probe.rs)
to the temporary SSA module and selects [an alternate adapter](direct.rs).
It keeps the actual production simplifier, graph and use registration.
Only explicit SSA resolution follows a link. The probe checks the session
and the actual endpoint. The adapter additionally restricts reentry to
the original point. The wide internal observation in the diagnostic
checks the current concrete i32 type. It is not a proposed public escape.

| `forward.py` on the receipt from 9b1326e6 | Initial | Bill sealed | Prices sealed | Repeat lookup |
|---|---:|---:|---:|---:|
| Original Q, late 42 | 0 | 1 | 2 | 1 |
| Original Q, late 43 | 0 | 1 | 1 | 1 |
| Registered addition, either case | 0 | 0 | 0 | 0 |

Counts are forwarding links before the actual lookup. The diagnostic
walk and its bound serve measurement only. Q initially denotes itself.
It then forwards to P. P forwards to 42 only in the equal case. Looking
up Q compresses the chain, so the next lookup traverses one link.
`SsaState::variable_count` fell from 3 to 1 because both private saved
bindings disappeared. IR was byte-identical in each pair and execution
matched before and after O2.

**Prefer the direct solution for optional retention.** Store an immutable
source key in the SSA handle. Never hash the changing winner. Reuse the
owner's simplification map. The experiment still carries an extra exact
ID for its assertion. That assertion and the write-once fallback are
experiment machinery. The existing map is also used by ordinary variable
lookup, so an absence of public retention would not on its own remove
the map. No claim about total allocations or lookup latency follows.

## Sealed here, simplified later

[Counterexample](examples/cascade.rs) · [Nested loops](examples/nested.rs) ·
[Missing seed](examples/unseeded.rs)

```text
prices P = phi(42, ?)       bill Q = phi(P, 42)
     │                           │
     │                      seal bill    Q complete, unequal inputs
     ├─ late 42, seal prices   → P becomes 42 → Q becomes 42
     └─ late 43, seal prices   → P survives   → Q survives
```

Bill has every incoming edge and a genuinely distinct pair of operands
at the time of its seal. The saved definition still resolves to its
original object then. Another block's seal later retires **both** objects
on the equal path. On the other path the same program point observes
different prices depending on the path taken at execution. Closing an
incoming set, completing its PHIs, surviving simplification and knowing a
constant are separate claims.

The nested caller needs only variables. Its helper reads, adds and
writes without capturing a definition. The outer loop swaps two values
through mutually dependent PHIs. The inner loop carries a sum and an
index. An invariant unit with a redundant backedge simplifies to 1.
Both counters and the swap remain. The late order constructs the exit
return before adding another outer predecessor, across writer visits.

Reproduce with `python3 cases.py` at the commit adding this section
(`git log -1 --diff-filter=A --format=%H -- examples/cascade.rs`).
Inspect with `cargo +1.96.0 run --locked --example nested -- late`.
The driver checks the indicated PHI links and executes the emitted
modules before and after O2 with LLVM 22.1.4.

| Case | argc in order | Both executions |
|---|---|---|
| Cascade, late 42 | 1, 2, 3 | 42, 42, 42 |
| Cascade, late 43 | 1, 2, 3 | 42, 43, 42 |
| Nested, early or late | 1, 2, 3, 4, 5 | 3, 22, 48, 88, 135 |
| Unseeded dead cycle | 1, 2 | 1, 2 from the independent entry |

For n = argc each outer iteration adds n copies of (reward + 1).
Reward alternates between the initial 2 (n = 1) or 4 (otherwise)
and 5. In the dead cycle the important result is the construction
error `SsaUseOfUndefinedVariable` for a strict read after sealing.
The caller supplies an independent return. Executing entry cannot
prove anything about unreachable computations.

## What crosses a visit

Run `python3 controls.py` and `python3 editor_check.py` on the revision
introducing [the mutations](controls.py). The driver compiles the actual
downstream source first. All edits are temporary. Rust 1.96.0 accepted
simultaneous independent writers and forgetting a block visit before
resuming the graph. The original, simultaneous and forgotten-visit
callers all produced 86 and 89 before and after O2 for distinct prices.

| Attempt | Rust 1.96.0 |
|---|---|
| Clone graph or ask a local word for an ID | E0599 |
| Copy private state or extract the original PHI key | E0616 |
| Use a variable, retained definition or exact argument ID as a local word | E0308 |
| Use the block after its branch | E0382 |
| Reopen the same point while carrying a local into it | E0499 |
| Return a local word from a scoped visit | Lifetime error |
| Feed a local word into a simultaneously open peer | E0716 |

[Editor probes](editor_check.py) on the receipt using rust-analyzer
1.96.0 showed `Word<'_, '_>`, `IntVariable<i32, DynBrand>`, `Definition`
and `Resolution<'_, '_>` at the respective bindings. Block completion
offered arithmetic, read, retain, resolve_ssa and ret. The graph offered
scope and argument. Neither exposed state cloning or a seal shortcut.
The lexical cross-root diagnostic mentions a dropped temporary from
the guard. The rejection works, but the message poorly explains why.

Two well-typed mutants passed the independent verifier and produced
the **wrong answers** in both execution modes. Reading the variable
again instead of resolving the earlier operand gave 45 and 48 (argc +
old price + 1 + argc). Assigning both swap destinations from the second
source first diverged at argc 3, giving 51 instead of 48. A copied job
may contain stale application intent. The graph protects IR invariants,
not the caller's choice between two valid variables of the same type.

## What reopening costs today

[Warm caller](examples/visits.rs) · `python3 forward.py` at the commit
adding that caller. In the disposable source the counter sits immediately
before the real `predecessors_match` call inside `require_predecessors`.
Only the delimited reads are counted, after preloading x and before
returning it. Compare the same eight reads in each case.

| Reader | Calls to compare recorded and actual incoming edges |
|---|---:|
| One block visit | 1 |
| Reopen block within one lexical root each time | 8 |
| Reopen block through a fresh scope each time | 8 |

All emitted identical IR. The driver also executes it on argc 1 and 2.
The cache belongs to the underlying writer. Reopening constructs a new
writer in this adapter. Scope syntax alone does not explain the extra
work. These are comparison calls, **not** per-edge counts or timings.

The production check guards a genuine threat from independently writable
state. Only after every edge writer and incoming query shares one
authoritative graph can a new visit trust that source directly. Preserve
admission of foreign labels, missing variables, completed bodies, closed
destinations and interrupted state where still possible. Do not remove
the existing check in isolation. No new predecessor comparison is
intrinsic to arithmetic between already admitted local words.

## Preserving real PHIs and refusing completion

These controls run in `python3 cases.py` from the revision adding
[keep](examples/keep.rs) and [refusal](examples/refusal.rs).

* **Explicit PHI.** A typed block parameter supplies an exact i32 ID
  before its incoming values arrive. Both parallel edges carry 42.
  LLVMKit retains the PHI with both occurrences, the same ID resolves
  through verification and LLVM returns 42 on either path. This is a
  viable contract for a deliberately requested IR object. It requires
  keeping a redundant node and its uses until editing is allowed. It
  does not demonstrate automatic SSA simplifying a pinned placeholder.
* **A whole redundant cycle.** In `nested same`, both swap variables
  start at 2 on every entry. The current simplifier retains both cyclic
  PHIs. Each has a constant and a different PHI as inputs. Algebraically
  the pair always holds (2, 2). Execution gives 3n², or 3, 12, 27, 48, 75
  on argc 1 through 5, before and after O2. Completing SSA requires no
  proof of minimality. Avoid a new strongly connected component analysis
  just to publish a permanent ID. If future construction simplifies
  whole cycles, stability promises must cover that additional operation.
* **Refused seal.** The join is already terminated. The first strict
  variable simplifies to 42 and its registered use changes. Completing
  the next fails for a missing definition. A second attempt retains
  the same progress. An old label can neither reopen the terminated
  body nor add a predecessor. The independent late body can still be
  completed, but the join still prevents completion. The test deliberately
  sends no failed graph to LLVM. An error here does not imply rollback
  or a promise that this particular graph can be repaired.

## Where the seal must live

[Three edge attempts](examples/authority.rs) · [A function without any
edges](examples/binding.rs) · [Disposable source experiment](gate.py)

```text
entry ── argc = 1 ──▶ join reads price → returns 42
  │                     ▲
  └─ otherwise ─▶ other ┘   proposed edge AFTER join was closed
                  price 43
```

The actual SSA simplifier has already replaced the join's only input
by 42. A new edge here must be refused **before** it becomes visible.
Merely comparing predecessor lists misses the problem. Right before the
attempt, the list still matches.

Run `python3 gate.py` from the revision adding that script. It removes
the seal set from the temporary copy of `SsaState`. A single publication
cell on each graph block records closure. Entry is closed on creation.
Explicit closure is published before completing pending inputs, so an
ordinary refusal keeps incoming edges closed. The selected SSA target,
ordinary plain branch and later switch case paths consult this bit.
The experiment deliberately leaves raw state cloning available to test
what the guard alone can achieve.

| Route to the closed join | Original, argc 1 and 2 | Graph guard and explicit caller alternative |
|---|---|---|
| SSA writer with pre-seal snapshot | 42, 42 | 42, 43 |
| New ordinary writer using just block IDs | 42, 42 | 42, 43 |
| Case added to an already published switch | 42, 42 | 42, 43 |

The guarded calls actually return `SsaBranchToSealedBlock` and leave
the immediately preceding IR text intact. For the first two, the caller
then returns 43 from other. For switch, its existing default explicitly
returns 43. No implicit repair or fallback is part of the guard.
Both columns pass raw module verification and execute as shown before
and after O2. Plain edges carry no implicit variable assignment. The
value 43 is the example application's requirement. As in the original
[state fork](../README.md#a-stale-state-can-still-publish-an-edge), raw
verification does not imply successful SSA completion.

**The seal alone is insufficient.** In `binding`, clone a variable map
after setting x to 42. Update x to 43 without changing any printed IR.
In separate runs resume either copy at the same entry and return its x.
Each chosen writer can finish successfully. The answers are 42 and 43.
This happens even with graph-local closure. A restore operation might
intentionally request the earlier binding, but it cannot count as
resuming the latest one. A CFG revision by itself cannot distinguish
them. The restricted graph facade prevents restoring writable copies.
The job may still request an earlier operand *explicitly*.

The experiment is a witness for particular paths. Production needs a
shared edge admission rule covering every permitted entrance, including
typed edges, batches and late additions. A seal bit on only some paths
cannot establish that invariant. The disposable build leaves the other
low-level paths outside the test and cannot safely serve as a patch.

The extended LSP trace follows `plain_edge_target` and `admit_edge`
separately in ir_builder.rs. The latter handles seeded arguments.
`push_case_checked` in instructions.rs reaches
`require_no_block_parameters` in basic_block.rs. A parameter check
is also used by unrelated code. Keep edge admission distinct and
require it even on routes that do not run that parameter check.

**Composition control.** The same temporary build includes the direct
SSA resolution probe. Compared with the checked-in wrapper, emitted
IR was byte-identical for the late nested loop, both cascades and both
receipts. The refusal still prevented publication of a completed result.
The one-variable receipt gave 86 and 87 or 86 and 89 as before in both
execution modes. The protected caller combines the non-cloneable owner,
graph-local closure and explicit forwarding. The raw controls intentionally
bypass the first of these to show why the others alone cannot suffice.

## Recommendation

Make local arithmetic the default. Keep the LLVM identities of automatic
placeholders private. Expose a distinct optional **typed SSA definition**
for a caller that wants to keep an earlier operand. Neither a fresh guard
nor a capture belongs on each arithmetic operation. The names below are
illustrative. The receipt and loop links above are compiling Rust.

| Caller wants | Keep | On return |
|---|---|---|
| The exact function parameter, instruction result or explicitly published PHI | The corresponding typed LLVM ID | Resolve that object only. If retired, fail. Check availability separately. |
| Whatever value a source variable currently has at this point | Typed SSA variable | Read the current binding. Missing strict inputs can still be an error. |
| The operand obtained before a write | Optional typed SSA definition | Explicitly resolve the capture, following only its authorized simplifications. Admit it at the intended use. |
| The same temporary result in the next helper | Local typed operand | Pass it directly inside the same admitted visit. |

The SSA definition identifies the captured operand. Its runtime bits may
differ from one execution to the next. Saving the same underlying term twice
need not create distinct identities. If a frontend distinguishes writes
of the very same value, it can record that source event itself. Keep
the original capture key stable when two distinct terms later converge.
Compare resolved representatives explicitly for current object equality.
No claim of mathematical equality follows from different keys.

### Alternatives

* **Only variables and locals** cover the entire nested example and
  avoid provisional public handles. The receipt refutes the stronger
  claim that the current binding recovers every earlier operand. Users
  can introduce a distinct variable for every chosen read. The fallback
  implements exactly this and measures its cost.
* **Keep all published PHIs** works for deliberate block parameters.
  Use this where the consumer asks for an actual LLVM object. Applying
  it automatically forces the graph to keep redundant PHIs or defer
  their removal to an edit. Simply asking for a handle must never
  change which simplifications run.
* **Exact ID or retirement error** preserves identity. It leaves no way
  to find the equivalent operand after retirement. Redirecting the
  ordinary key silently would also change worklist and equality semantics.
* **Private placeholders plus optional explicit SSA resolution** support
  both clients. Reuse existing links instead of allocating an application
  callback, shadow IR or permanent alias variable per captured use.
  Do not offer general tracking of arbitrary replacements.

### Freeze only the fact needed

1. A graph owns the sole mutable function state. Keep predecessor
   occurrences, pending input work, bindings and forwarding under that
   owner. Private indexes must agree with the structural registrar.
   Reentry borrows this state. A move keeps the owner. An independent
   copy has a different identity. No stale snapshot installation.
2. Ending an instruction stream and closing incoming edges are
   independent. Admit each whole edge operation against its source,
   target, occurrence constraints and current closure. Statically scoped
   rights may discharge this once if they really exclude closure until
   used. Persistent labels alone require admission. After closure,
   pending inputs can still exist and retries must respect prior progress.
3. Before a provisional operand can be retired, end any loan carrying
   its raw local identity or explicitly maintain that local interpretation.
   Do not allow a helper, implicit completion or callback to bypass this
   rule. During simplification, resolve incoming operands again after
   recursive reads. Redirect registered uses and retire the original
   coherently with the owner's same-type SSA link. Revisit affected PHIs.
   A link goes from a newly retired incarnation to a different live
   representative under one owner. Only live endpoints can retire next.
   That order rules out redirect cycles even for cyclic PHIs. Do not
   reuse retired keys while retained definitions can resolve them.
4. Save opaque typed source keys only on request. Admit independent
   captures against owner, function, incarnation, type relationship,
   liveness of the winner and availability at the use. Preserve established
   facts and amortize lookup across local reuse. Store no stale writer.
   Repeated lookups may use path compression. No TLS or global lease.
5. Give a permanent typed LLVM ID as soon as construction guarantees
   that object's survival. Known permanent parameters and actual
   non-retirable emitted instructions can qualify immediately.
   A fold that selects an operand inherits its status. A provisional
   automatic PHI generally needs settlement of the relevant simplifier,
   conservatively the end of SSA construction. At that point resolve
   to the surviving exact object [before releasing history](#releasing-ssa-history). If handles
   must outlive construction, keep owner history or provide an explicit
   conversion boundary. No hidden finalization step for ordinary IR.

### Evidence limits

This study establishes the distinction for a movable i32 caller on the
existing engine. The adapter limits retained use to the same still-open
block. A general use in another block needs separate dominance or edge
evidence. The experiment does not prove arbitrary call reentrancy, slot
reuse, dynamic shape preservation through every replacement, or coverage
of all edge writers. The diagnostic ID checks, hop count, current
fallible backend, and verification harness belong to this experiment.
Production panic freedom, verifier removal and universal zero-cost
admission do not follow. Preserve the [interruption controls](../README.md)
and [other open defects](../../erasure/issuer.md#two-open-production-defects).

**Proposed policy for review.** Start with SSA capture only for callers
that need history. Keep direct exact IDs for permanent objects. Scope
explicit SSA resolution to the owning construction lifetime initially.
Choose a longer history lifetime only if a real consumer needs it.
Keep D8 and production unchanged.

## Releasing SSA history

[Experiment](settle.py) · [Restricted read-only surface](settled.rs).
Run `python3 settle.py` at the commit introducing the script.
A different disposable build uses the same direct forwarding query for
identity after normal SSA completion. It drops the query's requirement
for an insertion point. No local operand or authority at a use is issued.
The production checkout is unchanged. The test substitutes this code at the end of the receipt.

```rust
let mut done = owner.checked_graph().map_err(|(_, e)| e)?;
let price = done.exact(job.old)?;
let billed = done.exact(job.charged)?;
let graph = done.release_history();
assert_eq!(graph.observe(price)?, price);
assert_eq!(graph.observe(billed)?, billed);
```

The driver also moves the owner through a queue, checks the argument's
unchanged ID, refuses a peer capture and checks the same saved definition
twice. The original captured price PHI has retired in both variants.
The representative is a constant on the equal path and a surviving PHI
on the other. The addition retains its original ID. The resulting IR is
byte-identical to the ordinary receipt. Execution again gave 86 and 87
or 86 and 89 before and after O2.

The former construction owner cannot be reused. After releasing history,
the settled resolver is moved and the graph accepts only exact typed IDs.
The script checks those diagnostics and deliberately offers no conversion
from a definition key alone. Copies can still sit in application state.
They cannot force the graph to recreate the discarded map.

`checked_graph` here consumes the lab owner on success and returns the
actual owner with the error on refusal. A separate unfinished graph tests
that path. It stands in for a boundary where completion is already
required. This experiment adds no reason to require a second finish
operation on ordinary construction. If an application needs no captured
history it needs no such export protocol.

**Cost and limits.** The disposable code retains the entire SSA state
until release. It borrows an unpositioned writer for path compression,
including today's fallible declaration-scope ID reservation in
`SsaBuilder::with_folder_for_function`. That is unnecessary authority
for a settled query. Prefer a private lookup on the owning state, isolated
from instruction insertion. The production resolver's temporary path
vector can allocate on forwarding. Do not infer allocation freedom.
The strongest permanent-ID guarantee here comes from the restricted
owner excluding every subsequent simplification. Verification alone
would not exclude one.
