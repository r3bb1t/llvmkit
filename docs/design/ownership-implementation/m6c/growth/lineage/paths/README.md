# Forking the application while keeping one construction owner

Research after [f3dce339](../README.md). Only the research crate and
disposable experiments belong to this study. No production or M7 work.

**Approved.** Three identity roles, private provisional PHIs, explicit
typed SSA retention, construction-limited history and authoritative
sealing. The location of the mutable SSA bindings and the rules for
reusing a retained operand at another position are under review.

## Questions

* Can two independent jobs assign the same variable in different blocks,
  run in either order and merge without restoring writable SSA state?
  Compare the earlier [single-block fork](../examples/binding.rs).
* Which cross-block facts survive late edges and PHI replacement? Check
  a sibling, a loop and a value legal only on an incoming edge.
* What storage and checks does an ordinary caller pay with inline,
  lazy and structurally associated SSA state? Can an owning session move
  between workers while calls retain ordinary Rust borrowing?

## Source boundaries

[Mergen](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L698-L746)
copies registers, flags, buffered facts, assumptions, a counter and a
source block. It can replace an application snapshot from the same
source. That convention cannot determine LLVM edge multiplicity.
[bin_lift Session](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs)
owns the driver's policy. The [builder trait](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/ir.rs)
and its [backend](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/src/builder.rs)
motivate a consumer whose state outlives a writer. These are application
examples. They supply no library-level meaning for copying a binding.

In [ssa_builder.rs](../../../../../../../crates/llvmkit-ir/src/ssa_builder.rs),
`current_def` is already keyed by block and declaration. Different
destinations can retain distinct assignments. A restored copy for the
same block can lose an intervening assignment without any change to
the edge list. [Position checks](../../../../../../../crates/llvmkit-ir/src/ir_builder/position.rs)
can report unknown on open graphs. Unknown is insufficient for a new
direct use. The [LLVM 22.1.4 dominance rules](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Dominators.cpp)
place a PHI operand's use on the incoming edge. They also distinguish
special results such as invoke. The initial grammar is ordinary i32
computations and automatic SSA.

Run `python3 navigation.py` here for [LSP source navigation](navigation.py).
See [provenance](UPSTREAM.md).

## Placement

Use [Plain](attached.rs) until the caller wants automatic SSA. An
explicit transition consumes the bare owner and returns the earlier
exclusive [Graph](../src/lib.rs) with the same module and function.
The failure arm preserves the owner. The active component holds the
only writable bindings for that function. Its ordinary and scoped loans
use the same writer. Never expose a mutable module alongside it or allow
an application to reinstall the state. This is a containment guarantee
of the tested interface. The low-level production API remains unchanged.

[Layout caller](examples/layout.rs) · [copy preparation](prepare.py) ·
[driver](study.py). Run `python3 study.py` from here at the commit
adding layout.rs. Set up Rust and rust-analyzer 1.96.0, LLVM 22.1.4 and
an executable temporary directory as in [the previous study](../README.md).
The driver builds a disposable checkout, with changes only inside that
copy. The graph-owned closure study is reused. The production workspace
and its dependencies are untouched.

| Representation | Inline bytes | Direct box payload | SSA initializations |
|---|---:|---:|---:|
| Bare owner, or before opting in | 48 | 0 | 0 |
| State embedded eagerly | 352 | 0 | 1 |
| Lazy boxed state, unused | 56 | 0 | 0 |
| Lazy boxed state, active | 56 | 304 | 1 |
| Exclusively attached owner while building SSA | 352 | 0 | 1 |

These are x86_64 Rust sizes for a single module owner with a main
function ID. The first four rows run the same ordinary two-block caller.
The eager and boxed controls initialize otherwise unused state. The
last row uses the active Graph layout, with attachment exercised by the
path examples. The module handle alone is 32 bytes. The modified
`SsaState` is 304 bytes. No table backing stores, module arenas,
allocator metadata or stack frames are included. The 304-byte box is
the pointed-to Rust object. This is no ABI or whole-process memory claim.

The copied pre-experiment block payload and the guarded block payload
both measured 80 bytes in this build. The publication cell fit within
the layout here. All ordinary controls read the graph closure guard once
for the plain branch and performed zero SSA predecessor comparisons.
They emitted identical IR returning argc + 1 and gave 2 and 3 before
and after O2. This rules out claiming zero additional work on the
guarded edge. Do not elide the guard for an untrusted independent target.

A bare function inside a general module need not reserve space for
bindings. A private, owning construction component can keep the state
inline only while active. A lazy box is attractive for heterogeneous
collections of sessions. A single uniform owner type simplifies such
storage at the cost of the empty slot and one box per active state.
The experiments measure a single function. They do not prove a
multi-function registry or a zero-cost strategy for moving many sessions.

## Forks belong to the application

[Worker and queue](examples/fork.rs) · [Typed manual merge](examples/manual.rs)
· [Unmodified backend control](original.py)

```text
          quote captures n and n + 1
              /             \
        small               large
     set x = n + 2       set x = 2(n + 1)
        add saved n         add saved n
             \               /
              bill reads x
                 + 1
```

One driver holds a movable construction owner. The application clones
its quote and modifies each path's fee list independently. It can queue
and reorder both jobs. The first job writes its own block's binding and
admits the earlier operand there. A real spawned worker takes ownership
of the driver, closes quote, resolves the saved operand after its PHI
disappears, and emits the first incoming branch. The caller resumes
the driver on the original thread. The join emits a real add and return
before the other job supplies the other incoming edge. Only one writer
operates at a time. An unrelated driver remains live.

Replaying a completed job fails on the filled body. The second job
cannot use the first job's branch-local definition, nor its evidence
for another destination. The merge cannot consume that first operand
directly while open. A peer rejects both handles. These controls check
the unchanged prefix after the rejected operations. A saved SSA operand
can cross a visit even when its original PHI retires. Its replacement
is consulted explicitly. The saved operand still denotes n after
the application assigns a different value to x.

An explicit typed merge works too. Each `br_call` supplies the value
from its own source. A typed destination ID can be saved before
consuming its body and resolved to supply the late edge. In the actual
backend a wrong same-type operand from the opposite branch passes
`br_call` and is refused at module verification with `UseBeforeDef`.
LLVM 22.1.4 independently refuses the emitted text. Keep this as an
open production admission gap. No invalid graph is executed. A future
typed edge needs availability at its own source in addition to argument
shape. Preparing a target's argument tuple alone cannot prove this.

Run `python3 original.py` on the unmodified crate and `python3 study.py`
for both schedules at the commit adding fork.rs. With n = argc, the
small path applies at 1 and returns 2n + 3. Large returns 3n + 3.
Both schedules and the explicit merge returned 5, 9, 12, 15 for 1
through 4 before and after O2. The separate unmodified run checks the
first three inputs. Construction order can affect names and incoming
order. It must preserve the pairing between a source and its value.

## Cross-block admission under growth

[Admission query](availability.rs) · [Typed adapter](history.rs) ·
[Loop](examples/carried.rs) · [Late bypass](examples/bypass.rs)

```text
entry → pre (initial) → header (total) → exit
                          ↓        ↑
                        body → latch (next)
```

Preserve an admitted local through arithmetic. When reopening a saved
operand, resolve its authorized replacement and use the actual definition
site. A known constant or argument, a normal entry definition or an
earlier definition at the same live append end requires no predecessor
walk in this grammar. Otherwise walk backwards from the proposed use.
Stop each route when it meets the defining block. A visited open input
before reaching that block leaves room for a bypass. Reaching entry
without the definition disproves dominance. Visit each node once and
require a route to the definition. A cycle by itself supplies no proof.
An admitted route depends on the closed part only. The defining block
can still acquire a predecessor.

In the loop the body can use the header's total while the header is
open. The new value can supply the latch's edge. That value is refused
as a plain exit operand because entry can reach exit without the body.
The initial preheader instruction fails at the closed exit while the
header is open and succeeds once the header is closed. The separate
bypass example has a real path around the candidate definition. It
retains a registered SSA use instead of guessing. For argc 1, 2, 3,
the bypass returned 3, 41, 41 and the other continuation returned
3, 4, 6 both raw and after O2.

### Reuse cost

Run `python3 study.py` at the commit introducing carried.rs.
The region between BEGIN and END contains eight identical uses of
the preheader instruction, measured only after sealing. All schedules
emitted byte-identical IR and produced 3n + 2 for argc n from 1 to 5
(5, 8, 11, 14, 17), before and after O2.

| Method | Proof walks | Visited blocks | Incoming occurrences | Representative lookups |
|---|---:|---:|---:|---:|
| Eight uses in one visit | 1 | 4 | 5 | 1 |
| New admission on eight visits | 8 | 32 | 40 | 8 |
| Saved destination evidence across eight visits | 1 | 4 | 5 | 8 |

The saved relation carries the original capture and destination. It
confers no authority. Reuse checks the owner and destination and follows
the capture's current representative. A proof about a source and use
can survive an intervening replacement. Holding the old raw slot cannot.
The earlier fork exercises this through a real retirement. The count
excludes diagnostic assertions, unrelated owner checks and setup.
No claim about timings, arbitrary operands, editing, unregistered
changes or exceptional edges follows.

### Independent finite check

[Driver](examples/enumerate.rs) · [Oracle](oracle_paths.py)

Entry has a fixed edge to one of A, B and T and a second edge to a
pending block. A defines the saved operand. T is the use point. Each
of A and B returns, branches to one of the three nodes, or has one of
six destination pairs including duplicates. All eight subsets of A,
B and T can be closed. The pending block can return or branch to
any open destination. This gives 3 × 10 × 10 × 8 = 2,400 prefixes and
6,000 completions. The Rust probe tries admission before the late edge
and verifies the completed graph with LLVMKit, using an independent
argument on refusal. Python searches **forward** for an entry-to-T
path avoiding A, now or through any legal late destination. The
arbitrary cyclic programs are verification inputs only.

First version at the commit introducing enumerate.rs. Among the 1,632
currently reachable targets, trusting current dominance would break in
312 prefixes, including 56 with T already closed. No admitted use had
a bypass. But the first backward walk missed 18 provably legal reachable
uses. In the first such case A reaches T and a closed B with no incoming
edges also targets T. B cannot acquire an incoming edge. Treating every
empty predecessor list as a second entry needlessly rejects this case.
The result is a counterexample to that conservative rule.

### Corrected rule and boundary controls

At 818cbed9 the refusal was based on an empty list. Now the reverse
walk distinguishes the actual entry using the unique function owner's
first block. A closed, empty, non-entry predecessor cannot become
reachable during these appends. Its empty list terminates that route.
All ordinary uses still require a path back to the definition in this
experiment. No proof arises from a disconnected cycle alone.

Rerunning the same oracle at the commit introducing caller_controls.py
gave 248 admissions. Of 1,632 reachable targets, 200 admissions exactly
matched forward reachability under every permitted continuation in this
family. No admitted case had a bypass. All 18 needless reachable
refusals disappeared. The test still counts 312 conservatively refused
permanently unreachable uses. LLVM can accept those vacuously. This
grammar deliberately requires an actual route to the definition.
No implication for all graph sizes or exceptional definitions follows.

Run `CHECK_EDITOR=1 python3 study.py` for the integrated examples,
[mutations](caller_controls.py) and [editor checks](consumer_lsp.py).
Rust 1.96.0 accepted an owned, lifetime-free worker transfer. It rejected
cloning the owner (E0599), extracting its module or state (E0616),
attaching twice and reusing a terminated block (E0382), overlapping
writers (E0499), escaping a local, mixing roles (E0308), constructing
evidence directly (E0423) and i64 on an i32 edge (E0277). Rust-analyzer
1.96.0 displayed Word, Quote, AtBlock and Definition on the relevant
bindings. Completion exposed read, retain, resolve_ssa and arithmetic,
with no low-level resolver or state cloning. The server warned about
the workspace watcher and, on production navigation, dependency cycles.
Queries succeeded. Reference counts alone cannot prove coverage.

**Competing writes to one open path.** The final mutation dispatches
two different plans before the first block terminates. The second
explicit assignment is legal and replaces the first. LLVM returns
6 instead of 5 at argc 1, both before and after O2. A driver that
means “apply only if my task is still current” must own that policy,
for example by consuming its queued entry or comparing its own plan
version. No graph revision could infer that policy from two legal
assignments. This is separate from rejecting a stale copy of internal
SSA bookkeeping, using a retired exact object, or reopening a completed
block. A queue entry can be cloned without conferring any writer rights.
