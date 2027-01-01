# Retained append positions across automatic SSA changes

[Recommendation and transition table](decision.md) · [Architecture review](review.md)
· [D11 record](UPSTREAM.md)

Research after `f7ede016`. [Multi-function ownership](../functions/decision.md)
is approved. Keep exclusive module publication internal. Parallel graph
mutation, M7 and production work are deferred. The exact API stays open.
The [observation purity rule](../doctrine-drafts.md#observation-purity)
is required for this study.

## Reproduce the results

From `docs/design/ownership-implementation/m6c/positions` run
`python3 -B suite.py` for one fresh temporary build of the combined
programs. Use Rust and rust-analyzer 1.96.0, installed offline Cargo
dependencies, an executable TMPDIR and the LLVM 22.1.4 tools below.
Run `python3 -B navigation.py` separately against the real workspace.
The [suite](suite.py) shares only the disposable build, starts separate
consumer processes and removes that build afterwards. On revision
`7e37e81a` the individual study commands below use the same code as
the suite. No production Rust changed since `f7ede016`.

## Starting evidence and plan

The [plain window](../functions/window.rs) avoided repeated positioning.
The [combined caller](../functions/combined.rs) survived SSA retirement and
publication faults with checked re-entry. Neither proved the combination.

1. Trace position, binding, replacement and observation paths with LSP.
2. Combine retained positions with real automatic SSA in a disposable copy.
   Compare conservative re-entry with preserving only justified facts.
3. Exercise private PHIs, later predecessors, sealing, cascaded retirement,
   stable instructions and alternating functions. Inspect construction
   state as well as output and execution.
4. Test direct arithmetic, origin separation, terminating authority and
   the smallest syntax cost of sharing a publisher.
5. Audit the combined result against the complete architectural proposal
   and separate actual blockers from implementation and coverage work.

## Where the dependencies are

Run `python3 navigation.py` at `2b7bffb6` with the [existing environment](../erasure/rules.md#reproduce-this-series).
See [provenance](UPSTREAM.md). The rust-analyzer 1.96.0 index reported 10
references to read_variable_in, two to emit_operandless_phi, two to
try_remove_trivial_phi, four to resolve and five to require_predecessors.
Definitions led to SsaCursor in ir_builder.rs, replacement in instruction.rs
and PHI head insertion in basic_block.rs. Hover resolved the forwarding
field to a slot-to-slot HashMap. Workspace watcher and dependency-cycle
warnings make counts navigational evidence only.

* [SsaBuilder](../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
  checks the label and filled state. [IrBuilder](../../../../../crates/llvmkit-ir/src/ir_builder.rs)
  resolves the live block and checks the end. The end means append to the
  current block. It is not a saved instruction number.
* Demanding an SSA value can create a PHI, memoize several bindings or
  finish pending inputs. The existing resolver compresses paths. None is
  a suitable implementation of an observational peek without a separate
  argument about its effects.
* A trivial PHI redirects registered uses and is retired. Only the SSA
  forwarding relation connects it to a new representative. The algorithm
  revisits tracked PHI users recursively. A change can cross a block
  boundary even when the destination's predecessor set was already closed.
* Acquiring an analysis revision in module.rs fences later writer reuse.
  Comparing an existing revision does not. A query advertised as pure must
  not acquire a new revision as a side effect. Explicit acquisition and
  independent verification have their own contracts.

## Combined experiment

[Real consumer](client.rs) · [private adapter](positions.rs) ·
[disposable setup](lab.py) · [differential driver](exercise.py)

From this directory run `python3 exercise.py` at `2cc03eb8` or `7e37e81a` with Rust 1.96.0,
offline dependencies and LLVM_AS, LLVM_OPT, LLVM_USELISTORDER, LLVM_LLI
set to llvm-as, opt, verify-uselistorder and lli 22.1.4.
Use a writable TMPDIR with space for a separate Cargo build. The pinned
source edits and instrumentation apply to a temporary copy only. The
test grammar has two distinct functions with the same i32(i32) ABI,
fixed end positions, automatic SSA and the default folder.

```text
compute(n)                                      main(argc)
   entry                                         call compute(argc - 1)
   /   \                                         add 3 and return
early  late (built later)
 x=n   x=n or n+1
   \   /
   middle    M = pending read of x
   /    \
 via     alt (when n == 2)
 x=M     x=n
 z=n+10  z=n+20
   \    /
    join     X chooses x, Z chooses z
             return (X+2) + X + Z + (n+4) + 5
```

Open join and the caller simultaneously. Append n + 4 **before** creating
X and Z. The pending PHIs enter at the head. Append X + 2. Seal join.
Call compute from the unfinished sibling. Add late → middle and seal
middle. Assign a new binding to x. Use both the old X operand and the
new binding in arithmetic. The addition retains its exact ID even when
its first operand changes. The literal 5 was folded from 2 + 3.

| Event | Tracked PHIs | Pending PHIs | Forwarding links | Terminated compute blocks |
|---|---:|---:|---:|---:|
| Initial open middle | 1 | 1 | 0 | 5 |
| Demands at join | 3 | 3 | 0 | 5 |
| Join sealed | 3 | 1 | 0 | 5 |
| Late branch registered | 3 | 1 | 0 | 6 |
| Middle sealed, equal | 1 | 0 | 2 | 6 |
| Middle sealed, unequal | 3 | 0 | 0 | 6 |

Equal values simplify M to n and then X to n. Z survives. The unequal
case keeps all three. No exact ID silently redirects. The old X identity
must fail resolution after retirement. Its local semantic operand can
still be used through explicitly maintained SSA forwarding inside the
implementation. Changing the variable's binding cannot change the old read.

### Conservative versus retained

Both policies first admit the two positions. Recheck then reopens the
function and block at each operation and deliberately resolves each
fixed operand at the adapter. Retain stores an admitted label, exclusive
body state, exact origin and the predecessor consistency cache. Every
operation still takes a genuine short exclusive layout loan. It repeats
the coherence barrier. Each policy must admit the independent late
source. No user sees a publisher. The retained cache attests agreement
of graph and recorded edges. This property is maintained by every
permitted edge writer. It does not say the edge list is unchanged.

| Count between BEGIN and END | Checked equal / unequal | Retained equal / unequal |
|---|---:|---:|
| Function admissions | 23 / 23 | 3 / 3 |
| Dynamic position checks | 23 / 23 | 3 / 3 |
| SSA label admissions including targets and sealing | 26 / 26 | 6 / 6 |
| Predecessor comparisons | 13 / 12 | 8 / 8 |
| Extra fixed operand resolutions at adapter | 14 / 14 | 0 / 0 |
| Publication starts | 20 / 20 | 20 / 20 |
| Tracked PHIs retired | 2 / 0 | 2 / 0 |

Counts exclude setup and verification. They measure selected event sites,
not CPU time, total validation, or unique revision increments. Backend
operand lowering still validates its own inputs. The instrumented path
preserves the existing PHI, call, folding, registration and publication
logic. It never gives a raw positioned builder to the consumer.

For argc 1, 2, 3, 4, 8, 19, 45, both styles and both policies yielded
byte-identical IR within each case. Each distinct module verified and
executed before and after O2.

| Late definition | Results in both execution modes |
|---|---|
| n | 24, 28, 42, 36, 52, 96, 200 |
| n + 1 | 24, 30, 42, 38, 54, 98, 202 |

The first PHI-input write at join, the caller's registered call and
middle's replacement were separately interrupted. Both policies barred
the sibling, verification and re-entry. No faulted program was executed.
These are three containment probes. They do not establish recovery or
universal panic freedom.

## Reusing an affected operand

Run `python3 stress.py` at `3ef2ecc3` or `7e37e81a`. A third policy, Selective, uses two facts about
the private forwarding map. Before the first retirement a saved automatic
read cannot have been redirected. After retirement, a single private
positive entry stores an exact original slot, the number of links and
its resolved typed representative. The point already binds the owner,
function, type and use. Keeping the same number of links is sufficient
**only** because a newly retired slot adds a key, keys are never removed
or reused during this loan and path compression preserves the winner.
Reclamation, restoration or replacing a winner without accounting for it
breaks this premise. A miss does not revoke the position.

With eight extra uses after sealing, all three policies produced identical
bytes per program, including code using the original read after a variable
assignment. All took 28 publication starts. Checked made 31 position
admissions and the two retained policies made three. For clarity,
a follow below counts an invocation of the diagnostic resolver with a
nonzero path. It performs independent checking inside the probe. It is
not the number of machine loads or all HashMap accesses.

| Pattern after retirement | Retain map probes / follows | Selective map probes / follows | Memo hits |
|---|---:|---:|---:|
| Eight extra uses of X | 11 / 9 | 2 / 1 | 8 |
| Four X and four Z | 11 / 5 | 6 / 1 | 4 |
| No retirement, either pattern | 11 / 0 | 0 / 0 | 0 |

Counts of map probes cover only the explicit contains_key guard on
automatic operands. Fixed values skip it. The diagnostic resolver still
uses the existing backend owner, forwarding and type paths. The equal
cases executed to 24, 36, 58, 60, 108 and 64, 76, 138, 100, 148.
The unequal cases gave 24, 46, 58, 70, 118 and 64, 82, 138, 106, 154.
Inputs were argc 1, 2, 3, 4, 8. Raw and O2 results agreed in every case.
All three fault cuts also blocked the selective path.

**Cost and decision.** On this x86-64 build the typed ID is 16 bytes.
The diagnostic Word carrying both an ID and a possible LabTerm is 40,
the local point at `3ef2ecc3` is 168 including a 32-byte optional memo field, and a
short emitter is 16. The same probe type carries the field even when
the policy ignores it. The measured savings concern repeated lookup
work only. Avoid imposing the 40-byte diagnostic representation on
ordinary arithmetic or a per-point memo on every consumer. Reuse an
existing maintained forwarding relation. Keep the empty-map fast path
where justified. Treat the positive entry as an optional specialization
for repeated redirected operands. A construction-wide revision is too
coarse for revoking local operands. Even a function-wide retirement
count here guards only a cache hit, never the validity of unrelated uses.

## Two positions and one publisher

Run `python3 controls.py` and `python3 consumer_lsp.py` at `7e37e81a` individually in the
same environment. The [external application](client.rs) binds a pair once
or receives it in a scoped call. Both run the same ordinary helper and use
direct methods. The following additional sequence compiled against the
same library.

```rust
let n = p.first().argument();
let mut a = p.first();
let intermediate = a.int_add(n, 1)?;
let mut b = p.second();
let input = b.argument();
let _ = b.int_add(input, 1)?;
let mut a = p.first();
let _ = a.int_add(intermediate, 2)?;
```

The two fixed local positions remain live. Each short reborrow brings
the single private publication authority to one of them. The last line
could use `p.first().int_add(intermediate, 2)?` directly. No explicit
publisher, TLS, lock, runtime borrow arbitration or second position
admission is needed. The question marks reflect actual backend errors
in this adapter. This test makes no new infallibility claim.

* Remove the second `let mut a` and rustc rejects the intervening
  borrow of b (E0499). Even two tiny writers containing just the same
  exclusive publisher fail when both captures remain live. Simultaneous
  exclusive **local** authority does not imply two independent captures
  of the **module** authority. The compiler result concerns this shared
  exclusive representation. It is not a general impossibility result for
  all Rust APIs.
* Nested `p.first().int_add(p.first().argument(), 1)` borrows the pair
  twice. Name the operand first. A shared, interior-mutable publisher
  would need its own proof against overlapping or reentrant publication.
  Neither this nor a queue is needed to preserve simple arithmetic.
* [Compiler controls](controls.py) accepted three programs and rejected
  sixteen. Other negatives cover overlapping work or sealing, private
  publisher and terminator access, sibling input and return, consumed
  owners, wrong width, cloning a session, scope escape, a second loan
  of one owner and mixed independent owners. Invariant origin failures
  yield lifetime diagnostics, sometimes E0716 at a macro expansion.
  The messages could explain the different origins better.
* [LSP probes](consumer_lsp.py) on rust-analyzer 1.96.0 showed
  `Word<'_>` for both the SSA read and addition, and
  `Emitter<'_, '_, '_>` for the short loan. Completion offered
  int_add, use_var, assign, argument, inspect and peek there. The pair
  exposed the two selectors and consuming ret_first. Only emitter and
  ret remained as domain methods on `Last<'_, '_>`. Watcher warnings
  occurred, but the requests succeeded.

Only the owning construction capability may terminate. The probe fixes
the order of two returns to test consumption. It does not propose
ret_first, Last or a fixed scheduling order for users. Preserve an
ordinary owning block's consuming ret and one reusable arithmetic helper
on a short emitter. Avoid a public type for every permutation of a set
of unfinished functions.

## Why compare all three outputs

Run [python3 mutants.py](mutants.py) at `7e37e81a` under the same conditions. The
first control deliberately assigns an unused variable between two
looks. The before/after status changes from Missing to Exact and the
private snapshot changes. The final IR is byte-identical in both
branches. This simulates a broken peek using a separate intentional
write. No observer was changed in the library.

Two more external consumers use the wrong i32 at a valid position.
Each still compiles, passes LLVMKit verification, assembles and passes
LLVM use-list order and verification. Each gives the wrong answer at
every sample. Raw and O2 execution agree.

| Incoming values | Second operand of first + … | Results for argc 1, 2, 3, 4, 8 |
|---|---|---|
| Equal | Original read X | 24, 28, 42, 36, 52 |
| Equal | Current binding n + 4 | 28, 32, 46, 40, 56 |
| Equal | Unrelated PHI Z | 34, 38, 62, 46, 62 |
| Unequal | Original read X | 24, 30, 42, 38, 54 |
| Unequal | Current binding n + 4 | 28, 33, 46, 41, 57 |
| Unequal | Unrelated PHI Z | 34, 39, 62, 47, 63 |

These are intentional errors in source selection. A local type proves
eligibility. Only the authoritative relation from that **particular**
read supplies its representative. Re-reading a variable or picking a
surviving PHI of matching type cannot implement resolution. Test the
relationship, resulting uses and results independently.

## When the replacement can itself retire

Run [python3 chain.py](chain.py) at `7e37e81a`. Add two uses of a captured definition S
to the base computation, one after each seal. One predecessor block
already has a provisional definition M for x. At middle, demand a second
variable before overwriting it. Its old definition will always simplify
to n. This guarantees an unrelated retirement even if M survives.
Give the second variable a **new** binding S will inherit on both paths,
either n or M. Force a pending read S at join.

```text
                               join closes    middle closes
S from n, any late input       S → n          n stays
S from M, late n + 1           S → M          M stays, another PHI retires
S from M, late n               S → M          M → n, X → n
```

The first use is already in the IR when middle closes. Registered uses
carry that change. The second use still starts from the original capture.
An implementation which caches the first answer unconditionally can use
an erased M. One which observes only S's liveness cannot distinguish the
last two rows. S is erased in both.

**Fourth policy, Endpoint.** At a miss the existing resolver compresses
the path. Record whether its exact winner is still an automatic PHI.
Keep the same cheap hit when there are no new retirements. After other
retirements reuse a permanent winner, or check only membership of the
saved provisional winner in the tracked set. Follow again only when
that particular winner has retired. This requires the exclusive
non-reclaiming domain described above. A real resolver should return its
winner and provenance together, avoiding the probe's extra map read
and dependency on compression. No dependent list was added to the graph.

| Late definition | S inherited | Selective follows | Endpoint follows | Extra winner checks on changed count | Raw and O2 results for argc 1, 2, 3, 4, 8 |
|---|---|---:|---:|---:|---|
| n | n | 3 | 2 | 0 | 24, 30, 46, 42, 66 |
| n | M | 3 | 3 | 1 | 24, 30, 46, 42, 66 |
| n + 1 | n | 2 | 1 | 0 | 24, 32, 46, 44, 68 |
| n + 1 | M | 2 | 1 | 1 | 24, 34, 48, 46, 70 |

The dependent equal case traversed two links. The dependent unequal
case checked membership once and avoided the second follow. Four
policies × two styles emitted identical bytes within each scenario.
There were 25 publication starts and 26 conservative versus 3 retained
position admissions. Counts include X's own follow where applicable.
No machine-speed claim follows. With the optional destination added
to the common diagnostic layout the point is now 176 bytes and its
memo field 40. An extra check can cost more than an occasional walk.
Prefer the existing forwarding relation as the implementation baseline.
The experiment establishes **which relationship** can expire. It does
not justify installing this cache by default.

## A cache hit cannot outrank interruption

Run `python3 chain.py`, `python3 mutants.py` and `python3 exercise.py` at
`7e37e81a`. The final chain driver warms S → M before interrupting M's replacement.
The hook in [lab.py](lab.py) requires a previous retirement, so the
first simplification can succeed. Stop **after** replacement and erasure
and **before** the next forwarding entry. At that instant the number of
links alone permits the old cached answer. Both ordinary and scoped
clients refused even inspecting S, attempted cached arithmetic, sibling
arithmetic, snapshot, verification and re-entry. No memo hit occurred
after the cut and neither emitted IR. The main and stress drivers now
cover all four policies. The three basic cuts passed under each policy.

[mutants.py](mutants.py) also inserts 32 successful pending queries and
32 foreign-variable refusals into each retained case before sealing.
Each has unchanged diagnostic snapshots. The same subsequent operations
succeed with identical event counts and final bytes compared with the
original client. This checks the selected legal continuation, with the
original client's execution oracle. It does not enumerate every possible
continuation or detect every private cache change.

## An open end and a declared parameter schema can diverge

Run [python3 prefix.py](prefix.py) at `1be5a46a`. [The external consumer](prefix.rs)
uses the current low-level manual PHI path in the disposable workspace.
It declares one i32 parameter, passes argc on an edge, emits an add and
successfully resolves the typed block ID. It creates a separate head
PHI. The same typed block lookup now returns RetiredBlockParameters.
The body can still emit another add with both the original parameter
and earlier instruction, and return normally. Both head PHIs precede
both adds. LLVMKit and LLVM 22.1.4 accept the result and argc 1, 2, 7
produce 3, 5, 15 before and after O2.

This is a deliberate current retirement rule, not an additional production
defect. The manual path uses an existing hidden incoming helper. This
is a characterization of the representation. It does not expose a
private SSA PHI, or prove that today's two frontends can attach to the
same block.

Source inspection explains the constraint. In
[basic_block.rs](../../../../../crates/llvmkit-ir/src/basic_block.rs),
block_parameter_phis enumerates leading PHIs. insert_instruction_at_phi_head
retires the declared schema. In
[ir_builder.rs](../../../../../crates/llvmkit-ir/src/ir_builder.rs),
admit_edge reads that prefix. The SsaCursor path through make_phi and
make_phi_in_block also inserts at the head. Treat the declared argument
list as a separate relationship when designing mixed construction.
