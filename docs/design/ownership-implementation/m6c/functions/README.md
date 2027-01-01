# Multiple active functions in one module

Research only, based on `8d8d7715`. The [previous placement decision](../growth/lineage/paths/README.md#decision-for-review)
is approved. [Production findings](../production-findings.md) remain open.
The [consolidated proposal](../architecture.md) governs this experiment.

[Recommendation](decision.md) · [ordinary frontend](examples/frontend.rs)
· [simultaneous local loans](examples/incremental.rs) ·
[layout and work counts](#cost-of-keeping-functions-open) ·
[position reuse](#can-the-alternating-path-avoid-those-repeated-position-checks)

The study separates three requirements.

1. Can an application leave many bodies unfinished, call forward declarations
   and resume in any order allowed by each body?
2. Which *simultaneous* loans can change disjoint state while keeping immediate
   publication and one authoritative graph?
3. What would actual parallel emission have to isolate or coordinate?

**Conclusion for review.** Schedule arbitrary unfinished bodies using short
exclusive visits. Two disjoint local points can retain separate operands
while sharing a single publisher by turns. Ordinary callers need no
explicit publisher. No same-module parallel IR mutation was implemented.
M7 remains paused.

### Reproduce this study

Use Rust and rust-analyzer 1.96.0 with the [existing environment](../erasure/rules.md#reproduce-this-series).
Set LLVM_AS, LLVM_OPT, LLVM_USELISTORDER and LLVM_LLI to the respective
22.1.4 binaries. Use a writable TMPDIR with room for an isolated build.
Run from this directory. The private builds use the repository-relative
paths and dispose of their own temporary copies.

```sh
cargo +1.96.0 check --locked --examples
cargo +1.96.0 run --locked --example layout
python3 navigation.py
python3 consumer_lsp.py
python3 replay_frontend.py
python3 controls.py
python3 measure.py
python3 window_check.py
python3 combined_check.py
```

The position and combined probes deliberately live outside examples/.
They depend on a private copy and are compiled by their respective
runners. The other Rust examples use the unmodified repository crates.

## Trace the actual boundary

Follow [LayoutToken](../../../../../crates/llvmkit-ir/src/layout_token.rs),
[SsaBuilder](../../../../../crates/llvmkit-ir/src/ssa_builder.rs),
[IrBuilder](../../../../../crates/llvmkit-ir/src/ir_builder.rs) and
[PublicationAuthority](../../../../../crates/llvmkit-ir/src/module/publication_authority.rs).
Run `python3 navigation.py` with the [existing environment](../erasure/rules.md#reproduce-this-series).
See [provenance](UPSTREAM.md).

rust-analyzer 1.96.0 found 1,901 references to layout_token, four to
with_folder_for_function, 39 to PublicationAuthority and ten to br_call.
Hover showed SsaState.function carries FunctionId<Dyn, B>. Following the
session ID allocator led to module.rs. Following the typed call's
publish_instruction led to ir_builder.rs.

```text
caller F                       module                          callee G
local name + position   ->     allocate slot
                               register each operand    ->     one more use
append to F's block     <-     commit under edit guard
```

The position and local name belong to F. The signature may be read from G
before G has a block. An ordinary call never needs G's body writer. However,
link_instruction pushes an instruction and registers uses before linking
the block. Named insertion also goes through the function's symbol table.
PublicationAuthority checks coherence and revision budget, including when
coalescing first-write charges. Even a resumed SSA writer allocates a
session ID. Two different states alone cannot split these effects.

LLVM's getOrInsertFunction illustrates the separation of declaration from
definition. Value::addUse illustrates why two different callers can touch
the same list. Its context isolation guidance is a comparison point, not
a claim that LLVMKit needs exactly that ownership model.

## A frontend that keeps two functions unfinished

Run here with Rust 1.96.0, offline dependencies as in the other M6C labs,
and LLVM_AS, LLVM_OPT, LLVM_USELISTORDER, LLVM_LLI pointing at llvm-as,
opt, verify-uselistorder and lli 22.1.4 respectively.

```sh
cargo +1.96.0 run --locked --example frontend -- ABABABABAB
python3 replay_frontend.py
```

[Frontend](examples/frontend.rs) · [adapter](src/lib.rs) · [oracle](replay_frontend.py)

A source tariff alternates two rates. The frontend declares even, odd and
an external hook. A loop generates three ordinary wrappers including main,
already calling even before either recursive definition exists. The
application then opts into SSA. Each function has its own identically named
result and partial variables, independent entry, stop, step and join blocks.

```text
             main → invoice → charge → even ⇄ odd
                                         ↘    ↙
                                          @rate

Within either definition, the five visits are

1   entry → stop or step
2   step  → call peer(n - 1), remember the result, leave step open
3   stop  → load rate, assign result, branch to join
4   join  → read result, return it with one predecessor still unknown
5   step  → resume, add fee, assign result, branch to join, seal join
```

The scheduler can run either next visit. The two joins can both be
waiting for their last incoming edge. The owner moves through a worker
after four visits. That worker adds another external declaration. All
durable application fields are lifetime-free. No graph snapshot is
copied back. The scoped batch instead admits two callees and one shared
address for all ten visits and omits the late external. The ordinary
lexical form and the scoped form share the same visit function.

```rust
bind_unit!(g = &mut self.ir);
let f = self.funcs[i];
let target = g.target(f.callee)?;
let rate = g.data(self.rate)?;
visit(&mut g, f, target, rate, self.progress[i])?;
```

The harness checks the same function type, different function identities,
two loads of the same address, two occurrences of the same -1 constant and
the real callee reverse counts. Duplicate attachment before block creation
and grafting onto an already defined wrapper both fail. The application's
obligation to define an attached function is stronger than LLVM's legal
empty external declaration. An empty attachment fails the lab audit.

| Experiment | Results for argc 1, 2, 3, 4, 9, 18, 40 |
|---|---|
| All 252 legal shuffles of these five visits per body | One byte-identical program. 16, 20, 23, 27, 44, 76, 153 |
| Scoped batch | 16, 20, 23, 27, 44, 76, 153 |
| Same ABI, substitute even for odd in even | 15, 17, 19, 21, 31, 49, 93 |

Each scheduled module passed native verification. The driver deduplicated
exact bytes before external assembly, use-list checks, verification and lli
execution, repeated after O2. The independent oracle charges 13 plus 7 per
pair plus 3 for the odd remainder. Both verifiers accept the wrong callee.
Choosing the intended declaration is a source-language responsibility.
No general guarantee of deterministic names or textual order follows.

**Limits.** This is an external i32(i32) grammar. It keeps existing checked
IR calls. The backend still converts a global reference through an erased
view privately. Reverse-count probes also use existing erased observations.
Neither is a proposed public escape. The adapter hides raw construction,
uses a linear attachment search and reuses a coarse error for conflicts.
It does not move production sealing into the graph. The read-only audit
checks for empty attachments and invokes independent structural verification.
It cannot certify every private SSA obligation. No production panic
guarantee follows.

### A failed observation can close a sibling

[Regression](examples/independence.rs) · `python3 replay_frontend.py`

The first research harness at `3652e7b8` called SsaBuilder::finish in
a loop over attachments when checking the module. That method deliberately
completes open inputs. Using it as an observer was a mistake in the
harness. Reproduce in a disposable copy using that revision's src/lib.rs
with the current independence example.

1. Give identity a returned join whose predecessor set remains open.
   The other function, main, still owes its first block.
2. Ask for the module audit. It refuses main. The IR prints exactly as
   before. The earlier helper has already sealed identity.
3. Under the old helper an explicit seal now fails with
   SsaBlockAlreadySealed. The operations were observably different even
   though the IR was identical.

The revised probe checks both failure and success. After the failed
observation, supply main and observe a structurally valid graph.
Explicitly sealing identity still succeeds, again without changing the
text. Execution gives 1, 2, 9, 38 at those argument counts. A structural
observation is neither an instruction to close another function nor proof
that all construction obligations are settled. The change is limited
to the lab. It is separate from the open production defects.

## Two simultaneous local loans

[Incremental source compiler](examples/incremental.rs) ·
[compiler and execution controls](controls.py) · [LSP](consumer_lsp.py)

```sh
python3 controls.py
python3 consumer_lsp.py
```

A shorter excerpt from the working split illustrates the key difference.
Each selected function keeps a unique borrow of its attachment. The
publisher is reborrowed for immediate operations.

```rust
let (p, [left, right]) = root.split([front.body, back.body])?;
left.at(front.entry, |mut x| {
    right.at(back.entry, |mut y| {
        let input = x.emit(p)?.argument();
        let start = y.emit(p)?.argument();
        let first = x.emit(p)?.add(input, 1)?;
        let second = y.emit(p)?.add(start, 2)?;
        let value = x.emit(p)?.call(target, first)?;
        x.ret(p, value)?;
        y.ret(p, second)
    })
})?;
```

Both local values outlive intervening emissions in the sibling. The fixed
point cannot be retargeted while they exist. A fresh invariant origin is
introduced by each at callback, independent of the shared root. The
shorter mutable publisher loan is deliberately absent from Word. The
ordinary block version can use the exclusive visit lifetime since it
already excludes another visit at that root. The shared emitter's
termination methods require the owned form. A temporary emission loan
cannot consume its parent. Avoid exposing this internal type machinery
on the common path.

The full version compiles two source plans on separate threads. It
alternates arithmetic and SSA writes, reads back both assignments and
**declares another function while both points are live**. It calls that
new declaration, then grows the binding table and defines it after the
two loans end. The previously admitted global still works. A module
declaration can use the publisher alone. Growing a borrowed Vec of states
must wait for those loans to end. Holding the outer owner hostage for an
entire function is unnecessary. A scheduler needing arbitrary growth
should keep typed keys between short visits.

### What the controls establish

* The append-only attachment key identifies an owner and a private
  never-reused ordinal. Check the owner **before** indexing, then use
  slice::get_disjoint_mut on the selected set. A prior prototype looked up
  an index and compared a symbol afterwards. The final gate moves instance
  admission ahead of the lookup. Removal or compaction requires a different
  identity policy. Candidate labels confer no operands before successful
  positioning.
* Rust 1.96.0 accepts sequential production SsaBuilder loans and rejects
  two simultaneous loans of the same LayoutToken even with different
  functions and separate states (E0499). It also refuses double publication,
  reborrowing the whole unit, growing the borrowed table and carrying an
  ordinary operand into another writer (E0499).
* Two sibling substitutions fail with E0521. A peer target and peer
  publisher fail with E0716. A scoped target cannot escape. A consumed
  point or local fails with E0382. A borrowed emitter has no ret (E0599).
  Neither owner nor attachment is cloneable or publicly replaceable.
  The module is movable but fails the Sync bound (E0277).
* Duplicate selections, foreign owners including matching ordinals,
  foreign data, wrong block, wrong variable and reopened terminated blocks
  are refused. Forgetting the unfinished writer leaves the original
  prefix unchanged and incomplete. The real client resumes it.
* With 0, 4 and 30 fees per stage the two execution modes agree with
  argc + 10 + 5 × fees at inputs 1, 2, 9 and 38. The largest result is
  198. No worker mutates the shared module.

A DerefMut-based wrapper broke `block.set(vb, block.argument())` with
E0502. controls.py keeps a minimal two-phase borrow comparison. Direct
inherent methods on the shared emitter accept it. rust-analyzer hovered
Target, Word and Local without explicit type arguments. The ordinary
receiver offers arithmetic, call, br and ret. The split point offers
emit and ret. The borrowed emitter offers arithmetic and call without
terminators. The split syntax is a feasibility probe, not a requirement
for ordinary consumers.

## Cost of keeping functions open

Run `cargo +1.96.0 run --locked --example layout` and
`python3 measure.py`. The latter needs space for a disposable copy and
a separate build in TMPDIR. Compare [layouts](examples/layout.rs),
[the same functions four ways](examples/rounds.rs) and [instrumentation](measure.py).

### Representation on x86-64, Rust 1.96.0

| Measured object | Bytes |
|---|---:|
| Backend Module / Unit without SSA | 32 / 32 |
| Unit with opt-in table / empty table header | 56 / 24 |
| Existing SsaState / one attached row including symbol | 336 / 352 |
| Symbol alone / with inline optional state / with optional boxed state | 16 / 352 / 24 |
| Persistent Body / admitted Target | 16 / 16 |
| Bound / Publisher / LayoutToken / Local | 16 / 8 / 8 / 8 |
| Point / open adapter Block | 40 / 160 |
| IntValueId / local Word | 16 / 16 |

The two per-symbol alternatives measure tuples, not changes to production
FunctionData. In a module with 256 declarations the opt-in table reserves
zero rows until the first attachment. One or two attachments reserved four
rows (1,408 bytes), five reserved eight (2,816), 64 reserved 64 (22,528)
and 256 reserved 256 (90,112). These are backing-array bytes only. They
exclude allocator costs, nested maps and the graph. The current backend
still stores its own sealing set. Compare the earlier
[disposable placement trial](../growth/lineage/paths/README.md#placement).
This lab deliberately retains its rows until the end. It demonstrates
zero extra **automatic SSA** storage in the ordinary owner and no slot
in every declaration. It does not establish a final release policy, a
zero-cost graph seal or a production layout.

### Work on a fixed program

The native typed control declares a chain and leaves **64 plain bodies**
open at once. It stores typed block and integer IDs, emits two rounds
in reverse function order, then links the calls in source order. No
automatic SSA state participates. LLVM gives 193, 194, 203, 230 for
argc 1, 2, 11, 38 before and after O2.

The four smaller variants compute the same two-stage chain with 32
additions each, a typed call and two returns. All four printed exactly
the same IR, giving 97, 98, 107, 134 on those inputs. The temporary
instrumented copy also matched the original bytes in all five cases.

| Inside BEGIN … END | Selected sets | SSA function admissions | SSA label admissions | Dynamic positions | Publication starts |
|---|---:|---:|---:|---:|---:|
| Plain IDs, reopen every round | 0 | 0 | 0 | 66 | 67 |
| Direct, one visit per function | 2 | 2 | 2 | 2 | 67 |
| Two locals, group arithmetic | 1 | 4 | 4 | 4 | 67 |
| Two locals, alternate each operation | 1 | 69 | 69 | 69 | 67 |
| 64 plain bodies | 0 | 0 | 0 | 192 | 255 |

A selected set can contain several keys. Each small SSA variant admits
one target at the adapter. Each publisher open also looks up the
argument. Grouping takes two arithmetic visits and two final returns.
Alternating takes two argument reads, 64 adds, a call and two returns.
Even a pure argument read in this prototype opens the backend. The
instrumentation counts calls to begin_publication, **not** distinct
revision increments or total runtime checks. The extra outer checks do
not buy new evidence on every append. The ordinary direct path is the
simplest baseline to beat.

The frontend trace covers the whole program including setup and audit.
The eager ten-visit driver requests 10 target and 10 global admissions,
including visits that do not use them. The scoped batch requests two
and one. Both have 28 selection calls, 28 SSA writer admissions, 22
predecessor comparisons, 24 label admissions and five direct calls.
The extra worker declaration accounts for 52 versus 51 publication
starts. This is a deliberately eager stress control. An application can
request independent operands only when needed. Holding a root saves
adapter work but leaves production's validation underneath intact.
The previous completing audit at `3652e7b8` made two additional writer
admissions and eight additional comparisons on both runs.

### Can the alternating path avoid those repeated position checks?

Yes in a restricted plain fragment. Run `python3 window_check.py`.
Only a [disposable copy](window_check.py) gets the [additional private
implementation](window.rs) and [external client](window_client.rs).
The repository production tree is unchanged.

```rust
pair(&mut key, (a, first), (b, second), |p, mut x, mut y| {
    let mut u = x.argument();
    let mut v = y.argument();
    for _ in 0..32 {
        u = x.add(p, u, 1)?;
        v = y.add(p, v, 2)?;
    }
    let answer = x.call(p, &y, u)?;
    x.ret(p, answer)?;
    y.ret(p, v)
})?;
```

The pair constructor checks distinct functions, resolves each typed
function, checks each live insertion position and compares its actual
parent. It keeps two private labels under one exclusive layout loan.
Each point has a fresh invariant origin. The only mutations available
through this window append arithmetic or a call at a fixed point, or
consume a point with ret. The callback has no access to the layout
token. The peer reference in call is just this lab's source for the
typed callee ID. Real calls use an independent declaration.

The narrow trusted seam is Point::open. It projects the already checked
label back into a short positioned builder using the existing internal
positioning primitive. It holds a real mutable borrow of the publisher.
There is no fabricated second layout token, stored raw builder, lifetime
cast, unsafe block or reentrancy flag. Privacy plus the closed operation
set justifies reusing the checked label. Rust alone cannot prove that
every future internal method preserves the premise. Re-audit this seam
before widening the operation set.

| Same alternating IR | Checked dynamic positions | Publication starts | Direct calls |
|---|---:|---:|---:|
| External SSA adapter | 69 | 67 | 1 |
| Private plain pair | 2 | 67 | 1 |

The emitted bytes match the unchanged alternating control. Both execution
modes returned 97, 98, 107, 134. A duplicate function, wrong parent and
reopening terminated blocks were refused. Forgetting the two positions
added nothing to the initial prefix. Rust rejected the opposite input,
escaping word, reuse after return (E0382), borrowing the original token
(E0502) and extracting a private label (E0616).

Only the **position** admission result transfers. The code still rebuilds
a short builder and goes through the backend's typed operand and callee
paths. It uses the default folder, fixed i32 entry points and no automatic
SSA rewriting. It does not show that arbitrary live SSA captures, custom
callbacks, other layout writers or damaged publication state can safely
skip checks. Changing that contract requires a new proof. A sealed
position capability must never be treated as evidence of general
availability or coherence.

## Two live functions and one interrupted publication

Run `python3 combined_check.py`. The [disposable integration](combined_check.py)
reuses the earlier [graph-owned seal](../growth/lineage/gate.py) and
[private forwarding probe](../growth/lineage/probe.rs) with the split
adapter. [Capture](capture.rs) keeps the diagnostic original ID private.
The [client](combined.rs) uses lexical and scoped construction on one
owner. Its two live points alternate turns **before** the late edge.

```text
compute(x)                                  main(argc)
  x == 0 ? left : right
  left sets out = x  ──┐
  right arrives later  │
                       ▼
  join reads out, saves it
                       ───────────────────► call compute(argc - 1)
                                            save answer, pause
  resume with the same local operand
  save out + 2
  release both points
  publish right → join, seal join
  explicitly resolve both captures
  return out + (out + 2)                   return answer + 3
```

The caller refuses to resolve the callee's capture. A sibling call
leaves the callee's current local usable. The callee's own later edge can
change the result of simplifying the join. In the equal case, the private
PHI retires, the old exact identity fails and the SSA capture follows one
link. The emitted addition remains the same instruction. In the unequal
case right assigns x + 1 and both identities survive. The client explicitly
resolves only at the original point. It does not infer general dominance.

| Late assignment | PHIs | SSA hops for read / addition | lli raw and O2 for argc 1, 2, 7, 30 |
|---|---:|---|---|
| x | 0 | 1 / 0 | 5, 7, 17, 63 |
| x + 1 | 1 | 0 / 0 | 5, 9, 19, 65 |

A separate run cuts each of three real writes by unwinding immediately
after the selected operation. The caller's call has registered uses
before block linkage. The unequal callee has registered its first PHI
input. The equal callee has replaced and erased the redundant PHI.
The incoming cut needs unequal values because the equal path skips
incoming publication. The harness requires an actual unwind at the site.

All three cuts blocked the sibling writer, subsequent owner audit,
callee-use query and resumed caller with MutationInterrupted. The call
cut tests the other point *inside* the live pair. The two PHI cuts test
re-entry after the pair ended. Interrupted modules never execute. This
tests containment at those sites only. It demonstrates neither recovery
nor general unwind safety.

One test leaves a third claimed function empty. The first read-only
harness reported the missing entry before asking about graph health,
masking interruption. Running the graph check first fixed the research
adapter. The required precedence is coherence before ordinary observation.
This does not require full verification at each emission. None of these
experiments remove the prior publication controls, optimize the private
SSA forwarding lookup or combine SSA with the separate low-level
position fast path.
