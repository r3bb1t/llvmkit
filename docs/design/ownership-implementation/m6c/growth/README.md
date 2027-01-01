# Stability under incremental construction

The [follow-up investigation](lineage/README.md) tests exact identities,
SSA definitions and authoritative sealing under loops and repeated loans.
It adds [optional capture](lineage/README.md#recommendation) when the
caller needs an earlier binding after a reassignment.

Research baseline [31f5d754](../architecture.md). D7's identity
direction, D10's execution boundary and D12/D13's extension rule are
approved. No production authorization. Keep D8 verification, the
[open defects](../erasure/issuer.md#two-open-production-defects) and M7
status unchanged.

**Review status.** Combined caller, compiler controls, LSP and executable
counterexamples complete for the selected grammar. Start with the
[state fork](#a-stale-state-can-still-publish-an-edge), [combined example](#one-incremental-program)
and [recommendation](#recommendation).

## Investigation order

1. Follow existing sealing, incoming values, availability and folding
   through production and upstream. Separate immutable facts, current
   observations and conclusions stable under permitted extensions.
2. Combine the proposed capabilities in one external Rust program on
   actual LLVMKit. Include late edges, persistent state and reentry,
   independent origins, arithmetic, typed memory, ordinary and scoped
   emission, folding and interruption.
3. Check rejected combinations, deliberately weakened alternatives and
   actual execution independently of verifier acceptance. Record which
   guarantees are still assumptions and how to reproduce the results.

## What is established?

**The question is which claim a particular action needs.** For a prefix
G, an irreversible choice must refine the requested operation on every
reachable execution of every legal completed extension of G. Include
successors added by any writer the owner permits. Require a coherent
prefix and reject known contradictions independently. An impossible
completion cannot be used to justify arbitrary IR. When a premise can
change, retain the actual computation, restrict the allowed changes, or
maintain the affected computation explicitly. Cache invalidation only
changes what one can conclude next.

| Kind of fact | Safe use | Tempting overclaim |
|---|---|---|
| Structural type | A PHI whose type is i32 can feed i32 add while its inputs are pending. A bound exact-width pair supports arithmetic. | The value is 42, or two arbitrary `IntDyn` values share a width. |
| Immutable identity | An issued ID denotes that owner and definition. A folded constant retains its bits. | A provisional PHI will survive simplification, or an ID grants use in a different block. |
| Construction-dependent | A fully admitted edge, local order under append-only authority, or a closed predecessor set under exclusive control supports its particular claim. | The body is terminated so no one can add predecessors, or all upstream definitions are settled. |
| Analysis-dependent | Observe a constant on current inputs, a current dominator or a memory inference. Use for inspection and reversible scheduling. | Freshness today licenses discarding work forever. |

These axes can overlap. A literal may be a permanent fact even when
found by analysis. The equality between that literal and an open PHI is
a separate claim. A stable identity does not imply a stable computation.
A frontend that skips a branch based on a provisional inference has the
same problem as an eager folder unless it retains a way to revisit it.

### The real sealing boundary

At `31f5d754` see [ssa_builder.rs](../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
and [position.rs](../../../../../crates/llvmkit-ir/src/ir_builder/position.rs).
Reproduce production navigation with `python3 navigation.py` from here
using rust-analyzer 1.96.0. It followed `add_phi_operands` to its definition,
found uses of sealing, target admission, predecessor checks and trivial
elimination, and located folder implementations. Hover shows `ins` borrows
the positioned builder. Treat results as navigation given watcher and
crate-cycle warnings.

* `admit_target` checks the current state's sealed set. `terminate` commits
  the terminator and predecessor occurrences together. `require_predecessors`
  checks resumed state against the graph. That check compares edges.
* `complete_block` marks the target sealed **before** draining pending PHIs.
  A failure can leave pending work. Do not equate the bit with successful
  resolution. `read_variable_in` can follow a sealed single predecessor
  to an unsealed block and create an operandless PHI there.
* `try_remove_trivial_phi` can replace registered users and retire a
  provisional ID. It cannot update arbitrary consumer copies. An operation
  that never existed in the graph cannot be reached through its use list.
  `admit_fold_availability` still allows Unknown in ordinary modes. The
  stronger proposal needs positive evidence.
* Compare LLVM 22.1.4 [PHINode::hasConstantValue](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Instructions.cpp#L200-L216).
  It reads incoming zero first and reasons over existing values. Do not
  apply that premise to a pending operandless node. The
  [ordinary constant folder](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ConstantFolder.h#L69-L85)
  can fold constant operands without inferring the eventual PHI.
  LLVM's [SSAUpdater](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Transforms/Utils/SSAUpdater.cpp)
  repairs recorded uses. The session protocol belongs to LLVMKit.

### A stale state can still publish an edge

[Compiling downstream example](../erasure/examples/seal_scope.rs).
Reproduce with `python3 replay.py` from here on the commit introducing
this example, using the [lab setup](../erasure/rules.md#reproduce-this-series),
Rust 1.96.0 and LLVM 22.1.4. Set `LLVM_LLI` to the matching lli executable
if needed. See [provenance](../erasure/UPSTREAM.md#incremental-construction).

```text
entry (42) ───────────────▶ join → return rate
   └────────▶ other (43) ────┘
```

Clone SSA state after returning the pending PHI. Seal join in the original.
The trivial PHI disappears and the return becomes literal 42. A branch
through that session refuses the sealed target. The **older clone** can
still successfully append the edge from other. Its recorded predecessor
list matches the graph before the append. It never learned about the seal.

| Construction | No extra argument | One extra argument |
|---|---:|---:|
| Single state, both edges before sealing | 42 | 43 |
| Older clone after sealing | 42 | 42 |

These were actual lli exit codes before and after O2. Both graphs passed
LLVMKit verification, LLVM assembly, use-list checks and opt verification.
The clone's SSA finish rejects `ErasedValueId` and the original's rejects
`SsaPredecessorsChanged`. The control deliberately examines the graph
despite those errors. This is **not** a successful SSA finish producing a
wrong answer. It is an accepted late mutation that violates the proposed
stronger construction boundary. Detecting it at finish is too late for D17.

**Recommendation.** Put the authoritative right to close or extend incoming
edges with the graph owner. Clone observations and application data freely.
Never clone independent authority to extend a closed target. A restored
snapshot must consult the owner before changing the graph. Append-only
issuers can transfer a unique capability instead of repeatedly scanning
the CFG. General edits remain outside that guarantee. Keep this finding
separate from the pre-existing [production defects](../erasure/issuer.md#two-open-production-defects).

## One incremental program

[Downstream caller](../erasure/examples/billing.rs) ·
[Restricted adapter](../erasure/examples/billing/engine.rs) ·
[Typed folder](../erasure/examples/billing/laws.rs) · [Execution driver](replay.py).
These files are part of the existing external research crate. They use
the actual SSA builder, types, declarations, graph, constant folder,
operands, typed memory, verification and printer. The wrapper has a
deliberately small grammar. It supplies neither a parallel graph nor a
new production API.

```text
entry (42) ───────────────▶ prices ──▶ bill
   └────────▶ discount ─────┘ open      sealed
                 (late rate)

bill computes (rate + 1) + 3 × argc + (rate + 1)
               └── before late edge     └── after sealing prices
```

The first line uses a pending rate through the already sealed bill block.
Its writer folds `40 + 2` at entry. The recognized `rate + 0` law is
valid for any eventual rate. The writer emits the dependent `+ 1`
immediately. A policy can explicitly substitute either operand under
its own responsibility. Request-specific private answers prevent a
policy from passing off its own choice as a library law. This test hook
is limited to plain i32 addition with an exact right-hand zero. The
wider [substitution contract](../erasure/fold-coverage.md) still applies.

The application stores the first amount through a nested typed field
of a four-record allocation indexed by `argc & 3`. It loads that amount,
extends it and the argument to runtime widths, admits equality, saves the
pair and continues the loop through independent scoped loans after a move.
The loop uses the same production operations as the ordinary path. The
adapter checks the packet's actual origin at each visit. A peer graph
cannot take the packet. A sibling function's parameter cannot define the
variable. At the final visit the caller supplies the late edge, obtains
the settled rate, computes the second line and returns via a consuming
handle. The distinct-input case checks classified incoming indices and
predecessors. It also checks the surviving definition's identity.

For the checkpoint adding `billing.rs`, run `python3 replay.py` from here.
To print the IR run
`(cd ../erasure && cargo +1.96.0 run --locked --example billing -- library 37 43)`.
Expected totals are hand-evaluated from the two line items and surcharges.
The driver checks unoptimized IR, use-list order and actual lli execution
before and after LLVM 22.1.4 O2. Exit codes stay within one byte.

| Mode | No extra argument | One extra argument | Observation |
|---|---:|---:|---|
| Recognized i37, late 43 | 89 | 94 | Live PHI. Both dependent additions remain. |
| Custom i137, late 43 | 89 | 94 | Same totals under the author's law. |
| Decline i37, late 43 | 89 | 94 | The identity instruction survives emission. |
| Recognized i37, late 42 | 89 | 92 | SSA replaces the provisional PHI in registered uses. The first addition now uses literal 42. The second addition folds directly. |
| Wrong custom rule, late 43 | 47 | 51 | Verified at both stages. Substituting zero for rate changed the answer. |

The equal-price case demonstrates **explicit maintenance** of a real
computation through registered users. No automatic refolding of the old
addition is required. The retired placeholder is held privately for a
liveness assertion. The caller retains the emitted amount and batch, never
a promise that the placeholder is permanent.

### What breaks when the parts meet

Run the following from this directory on the checkpoint introducing
[compiler controls](controls.py) and [consumer navigation](consumer_lsp.py).
Use the same tool versions as the state-fork case at `2323ca01`.

```sh
python3 replay.py
python3 controls.py
python3 consumer_lsp.py
(cd ../erasure && cargo +1.96.0 clippy --locked --example billing --example seal_scope -- -D warnings)
```

* An earlier draft of the experiment compared widths **after** emitting
  the extensions. Both destination descriptors were already present.
  Admission now rejects differing widths and non-extensions before
  the store and extensions. The driver checks the unchanged printed
  prefix. This is not a guarantee about internal interner effects.
* The compiler refused promotion from an observed edge to a settled
  definition (E0603), early use of the closed interface (E0599), a
  consumed return handle (E0382), cloning the writer owner (E0599),
  an i64 store through the i32 field (E0277), escaping or exchanging
  exact terms, replaying recognized answers and relabeling custom
  answers (E0308). Each control changes a temporary caller that also
  compiles and executes without the change.
* The LSP displayed `Word<'_>`, `Batch` and `Closed<'_>`. A loop writer
  offered add and delta, the closed receiver second_line and ret. The
  addition request offered recognized_add_zero and custom_substitution.
  The program owner itself still exposes checked operations independently
  of phase. A capability limits a particular loan. Dropping it cannot
  prove the caller returned or settled the graph.
* In interrupt mode the actual folder unwinds before choosing a result.
  The printed graph stays unchanged and retry succeeds. Later, the loop
  unwinds **after** a committed charge and after recording application
  progress. The saved batch and count allow resumption. The resulting
  invoice again gives 89 and 94. There is no implicit transaction between
  Rust application state and LLVM IR.

The last part of `controls.py` compiles mutations in temporary files and
executes each result through lli before and after O2. They pass verification.

| Change | Direct path | Late path | Lost guarantee |
|---|---:|---:|---|
| Original | 89 | 94 | Baseline |
| Believe the sole current input of the upstream PHI | 89 | 93 | The consumer block's predecessor list was already sealed. An upstream value still changed. |
| Remove the zero check inside the trusted law | 88 | 93 | Private construction and exact types cannot prove addition by one is an identity. |
| Forget the application increment after a successful charge, then retry | 90 | 96 | The prefix is intact. The driver repeats one step. |

The distinction is practical. Keep cheap structural and algebraic rules
available throughout construction. Deny an inference only when **its**
premise remains open. On the late path, price plus zero still equals
price. Price itself need not equal 42.

### Interruption inside publication

On top of `daad8f39`, run `python3 faults.py` from here with the same
tools and a writable executable temporary directory. The [driver](faults.py)
copies the relevant source, uses a disposable Cargo target and injects
one-shot unwinds. The original source and its build artifacts stay
separate. This is a fault-injected build under panic=unwind.

| Injection in the actual sealing path | Behaviour after catching the unwind | Independent peer, raw and O2 |
|---|---|---|
| After appending the first incoming, before completing the PHI | Verification, function resolution and another visit returned MutationInterrupted. | 89 and 94 |
| After replacing and unlinking the trivial PHI, before updating SSA state | Same refusals. | 89 and 92 |

The driver compares each healthy peer's IR with the corresponding
uninterrupted run, then executes it. Never try to print or run the
interrupted graph. The injected flag belongs solely to the test harness.
Keep the existing barrier until the implementation can demonstrate a
total commit or recovery for each such path. The earlier callback tests
exercise an entirely different situation, between accepted changes.

### Losing the return loan

The original caller at `483f64f2` returned a short closed view after
sealing. Losing that view left no convenient way to regain it. Replaying
the late branch would target an already terminated source. The revised
interrupt mode stores the settled definition with the program while return
remains open. It forgets the view after computing the second amount,
reacquires a fresh loan, then consumes it. Reentry before settlement and
after return yields no such loan. Reproduce with `python3 replay.py` and
`python3 controls.py` at the checkpoint adding this section. The
interrupted run kept the original totals and did not insert a duplicate
edge, charge or second line. This is a private receipt in the lab. In the
target architecture derive the loan from authoritative owner state.

## Recommendation

**Keep the ordinary emitter. Give each rule only the evidence it needs.**
The following is proposed design guidance from the experiments.

| Decision | Authoritative input | Work per ordinary emission |
|---|---|---|
| Add known constants | Actual literal operands, opcode and relevant properties | Ordinary constant folding. No dependency on block closure. |
| Return an operand by a law such as add-zero | A sealed request derives the answer from actual operands | Check the law's premise. Preserve any provisional identity restrictions on the answer. |
| Emit an operation using an open input | Type and availability at the use, plus a registered dependency if the input can be replaced | Insert immediately. Keep its uses visible to SSA maintenance. |
| Conclude that an incoming value is constant | Resolved bindings plus evidence covering every premise of this inference | Reuse the resolved constant. If evidence is insufficient, keep the computation. |
| Act on an analysis | An extension-stable certificate for the specific conclusion, frozen dependencies, or explicit maintenance | Without these, use the result for observations and reversible plans only. |

Use separate capabilities for an append point, the right to supply new
predecessors and access to resolved inputs. In a statically closed shape
a consuming transition can exchange one for another. In discovered flow
the owner admits the particular target at edge insertion and closes its
incoming set once. A successful local seal discharges a local premise.
It cannot turn an entire function, its memory or analyses into stable
facts. No per-instruction walk of the graph is justified. Existing
registered users suffice for the demonstrated PHI repair. If a desired
law needs a new proof, derive it once at the affected boundary, use a
simpler independent law, or emit. Do not retain an extra shadow graph
of every discarded request.

**Separate use from permanence.** An operand can be usable now and
have a precise type while the underlying definition is still provisional.
Preserve that status through identity folds. For general SSA either
retain the actual published definition or restrict extraction of a
permanent ID until settlement. A consumer that must carry unresolved
state between visits can keep the owner-bound variable or block input
and ask for its current definition. That handle has different semantics
from a durable ID to one exact object. Never silently redirect the ID.

### Remaining limitations

* The new [state-fork counterexample](#a-stale-state-can-still-publish-an-edge)
  makes owner-wide admission the first priority. A newtype around one
  session cannot constrain other writers outside that wrapper. Removing
  Clone alone cannot cover restored state and alternative mutation routes.
* This experiment uses an acyclic join. Loops need a sound inductive
  argument for a claimed invariant. Equal inputs seen so far, a cycle
  referring to itself or an analysis revision number are insufficient.
  Freeze only the necessary dependencies or retain the instruction.
* The adapter retains exact runtime equality and site across loans.
  Production still checks operands internally, and dynamic truncation
  still needs a compatibility narrowing. The memory case uses sequential
  allocation of records and nested selectors. It does not solve the
  [array marker restriction](../emission/refine/records.md). No general
  zero-check, panic-freedom or performance claim follows.
* A typed custom rule can still compute the wrong answer. Correct
  extension-sensitive refinement remains its author's responsibility.
  The lab's two candidate roles do not restrict the wider approved API.
  Effects, poison, flags and target-sensitive rules need independent tests.
* The phase types are a demonstration for the invoice grammar. The
  adapter retains fallible production calls and uses existing SSA finish
  and verification. It exercises selected unwind points. General recovery
  after partial multi-operation progress, verified publication and D17
  coverage remain open. No production migration or M7 work is authorized.
