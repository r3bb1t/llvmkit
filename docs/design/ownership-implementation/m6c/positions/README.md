# Retained append positions across automatic SSA changes

Research after `f7ede016`. [Multi-function ownership](../functions/decision.md)
is approved. Keep exclusive module publication internal. Parallel graph
mutation, M7 and production work are deferred. The exact API stays open.
The [observation purity rule](../doctrine-drafts.md#observation-purity)
is required for this study.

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

Run `python3 navigation.py` with the [existing environment](../erasure/rules.md#reproduce-this-series).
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

From this directory run `python3 exercise.py` with Rust 1.96.0,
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
