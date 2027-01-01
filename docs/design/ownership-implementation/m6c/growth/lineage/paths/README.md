# Forking the application while keeping one construction owner

Research after [f3dce339](../README.md). Only the research crate and
disposable experiments belong to this study. No production or M7 work.

**Approved.** Three identity roles, private provisional PHIs, explicit
typed SSA retention, construction-limited history and authoritative
sealing. After 8d8d7715 the attachment, snapshot and source-specific
reuse directions below were approved. Continue with the
[multiple functions study](../../../functions/README.md).

**Accepted direction.** Keep closure authoritative on the graph.
Let a function opt into a private, uniquely owned SSA component. Keep
application snapshots independently cloneable. [Why](#decision-for-review)
· [Worker example](examples/fork.rs) · [Ordinary reuse](examples/saved.rs)
· [Sizes](#placement) · [Loop and cost](#reuse-cost)
· [Finite comparison](#independent-finite-check) · [Reproduce](#reproduction).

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

## Can the library remember the proof?

Yes for this grammar. [Run the alternative](memo.py) with
`python3 memo.py` from the revision adding the script. It builds a
fresh disposable copy with [one successful relation](memo.rs) stored
privately in the active SSA component. The carried caller uses ordinary
`resolve_ssa` at each visit. The driver asserts that it never calls
`admit` or `reuse` itself. The public AtBlock in the preceding experiment
is a comparison point, with no proposed requirement to name it.

The last accepted source key and destination suffice for a repeated
pair. Admit the actual owner before interpreting the local identity.
On a hit, follow the **current** SSA representative. A target change
requires its own proof. A failed request never becomes a stored
negative answer. The next accepted pair can evict the previous pair.
The component owns the cache across visits. Releasing history releases
its proofs. Arbitrary editing cannot retain them under this contract.

On the same eight uses the private alternative took one walk, four
visited blocks, five incoming occurrences and seven hits. It still
looked up the representative eight times. The attached state grew from
304 to 336 bytes on this build. The bare owner stayed at 48. Execution
and the finite check agreed with the uncached version. The cache
stores no duplicate predecessor lists. Its size bounds memory, not
the number of misses for an alternating working set.

The [ordinary saved example](examples/saved.rs) exercises the critical
difference between an operand and a proof. A successful cross-block
admission precedes simplification. After the PHI disappears the same
destination still has the relation, but its operand must now be the
argument. The first branch computes (n + 1) + n. Another block cannot
use that branch's n + 1 and can use the independently resolved original
n. This checks both dimensions of the cache key.
Both policies gave 3, 2 and 3 for argc 1 through 3, raw and after O2.
The memo trace shows a hit following one forwarding link after the
seal. At the sibling the earlier branch-local result was refused.

The experiment still includes diagnostic owner and liveness checks,
an original ID for assertions and the existing typed conversion in the
probe. The cold walk allocates temporary work space. A production path
can reuse private scratch storage and immutable type evidence. Do not
infer a zero-allocation implementation or dispense with original checks
until all alternate writers obey the ownership contract. Clippy flags
the size of the owner-preserving error in the layout control. The local
expectation keeps that value inline specifically to measure the
unboxed representation. No public error ABI is proposed.

## Decision for review

Use the approved three identities. No fourth public identity is required
for the experiments. Keep the public model small.

```text
application   cloned facts + variable IDs + optional retained operands
                       ↓  explicit assignments on a path
owner         graph, block identity, edge occurrences and closure
              └── automatic SSA only when selected
                  current bindings per (block, variable), incomplete PHIs,
                  forwarding and optional private availability evidence
```

1. **Keep one publication authority.** A logical part of the graph
   owner need not be a field of every function. Use an exclusively
   attached component for the active construction lifetime. Move the
   owner and component together. The public session holds no borrowed
   writer, and scheduling it on a worker adds no global Send or Sync
   requirement to applications that stay local. Keep a direct ordinary
   builder for consumers that know their merge signatures.
2. **Make the application independent.** A saved operand captures
   one term. A variable names the declaration read at a chosen point.
   A queued path is an application decision. Revisiting an earlier
   application snapshot can lead to explicit assignments in another
   block. To keep two alternative writes alive, use distinct paths and
   merge them. Two writes to the very same point are sequential. No
   implicit graph rollback, metadata copy or branch creation occurs.
3. **Prove the use where it happens.** Grant ordinary local arithmetic
   directly on admitted operands. A persistent capture can be resolved
   at another position when the owner establishes a stable route. A
   value available only on one arm belongs on that incoming edge. If
   the owner lacks the proof, allow an explicit merge or a subsequent
   retry when the evidence improves. Never silently create a repair PHI
   for an arbitrary invalid direct use. Explicit variable reads select
   the automatic SSA construction mechanism.
4. **Preserve the proof separately from the operand.** Within a visit,
   reuse the local. Across visits, keep positive evidence privately
   where useful. A one-entry cache demonstrates feasibility with no
   per-value public protocol. It does not establish a universal cache
   policy. Keep the simplest private representation that retains the
   desired relations. Reserve mandatory dynamic work for facts that
   are actually missing. Keep D8 verification independent.
5. **Complete construction.** Keep closure effective for the lifetime
   of the construction promise. Resolve any desired historical terms
   to surviving exact IDs at [settlement](../README.md#releasing-ssa-history).
   Release automatic state, including caches. Losing an application
   snapshot must never release edge restrictions.

**Limits and next evidence.** The current harness is a single-function,
append-at-end i32 grammar. No claim covers arbitrary edits, reentrant
callbacks, non-ordinary edge definitions, slot recycling, all producers
of new edges, exceptional successors or static elimination of all
admission. Worker transfer is exclusive and sequential. Future work
should first close the ordinary wrong-source gap at registration and
ensure every writer honors the graph closure decision. Then test
multiple active functions under a module owner, including failure
during attach, replacement and release. A boxed optional state could
be appropriate inside a heterogeneous queue. The measurements do not
justify making that cost mandatory. Existing production issues and
M7 remain outside this investigation.

## Reproduction

Run in this directory at 0c25f357 or its documentation follow-up. Use Rust and
rust-analyzer 1.96.0 and set LLVM_AS, LLVM_OPT, LLVM_USELISTORDER and
LLVM_LLI to LLVM 22.1.4 tools. Use a writable executable temporary
directory with room for a clean build. Keep Python assertions enabled.

```sh
python3 navigation.py
python3 original.py
CHECK_EDITOR=1 python3 study.py
python3 memo.py
```

The first probe navigates the original workspace. The second runs
the ordinary caller against the unmodified crate. The last two build
private research copies and remove them on exit. The accepted
instruction semantics, simplifier and operand registrar come from the
existing engine. The provisional admission and storage queries, wrapper
and counters are experimental. Rustfmt and Clippy apply to the consumer
files, independently of the source instrumentation. See the [D11 record](UPSTREAM.md).
