# M6C construction and ownership research

**Start with the [authoritative proposed D1–D18 specification](architecture.md).**
D18 is approved and mandatory. The consolidated architecture awaits
final approval. Do not start production implementation or M7.

The entries below are dated experiments and decision records. Follow
the specification when an older spelling, working choice, open question,
coverage claim or milestone recommendation conflicts. Keep original
prototypes and their failing controls available for replay. See the
[production findings](production-findings.md) before interpreting a
passing experiment.

## Research chronology

At 036b399c the D18 investigation concluded. Its adoption and the
consolidation are recorded in the [mandatory panic rule](architecture.md#d18-panic-freedom-across-safe-calls)
and [migration gates](architecture.md#before-implementation).

After 23ae5804 · [Panic freedom](panic-freedom/README.md)
· [D18](architecture.md#d18-panic-freedom-across-safe-calls)
· [Enforcement experiments](panic-freedom/enforcement.md)
· [Open mask failures](panic-freedom/capacity.md).

After bc72da1c · [Infallible publication investigation](publication/README.md)
· [Recommendation for consolidation](publication/decision.md)
· [Operation-by-operation signatures](publication/matrix.md)
· [Approved mixed PHI contract](mixed/decision.md).

After 9247ef3b · [Declared arguments and automatic SSA](mixed/README.md).
See the [recommended contract](mixed/decision.md), [competing initial claims](mixed/README.md#two-first-writers-and-heterogeneous-arguments)
and [structural reassessment](mixed/decision.md#reassessment-before-the-publication-investigation).

After f7ede016 · [Retained positions and automatic SSA](positions/README.md)
· [Which facts survive each operation](positions/decision.md)
· [Observation purity](doctrine-drafts.md#observation-purity)
· [Architectural review and remaining blockers](positions/review.md).

After 8d8d7715 · [Multiple active functions](functions/README.md)
· [Recommendation for review](functions/decision.md)
· [Combined SSA and interruption controls](functions/README.md#two-live-functions-and-one-interrupted-publication)
· [Open production findings, including br_call](production-findings.md).

After f3dce339 · [Application paths and cross-block retention](growth/lineage/paths/README.md).
See the [placement recommendation and remaining work](growth/lineage/paths/README.md#decision-for-review).

After d606d50c · [SSA definition identity and sealing](growth/lineage/README.md)
· [Recommendation for review](growth/lineage/README.md#recommendation).

Follow the [combined experiment and stability review](growth/README.md)
after the D7, D10 and D12/D13 decisions at the review of 31f5d754.

The following notes preserve the earlier review sequence.

The [typed value boundary](erasure/README.md) and optional equality and
hash key are approved. Follow the [remaining precision research](erasure/precision.md).
The [D13 typed result recommendation](erasure/issuer-recommendation.md)
and [experiments and open defects](erasure/issuer.md) continue that work.
See the [D13 operation authority recommendation](erasure/operation-authority.md)
and [runtime, folding and operation catalog experiments](erasure/rules.md).
The [folding trust boundary and handwritten dispatch](erasure/trust.md)
record the evidence for the approved [D13 additions](doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation).
The API migration and production work remain pending.

Continue at [independent root identity](emission/refine/roots/recommendation.md)
and [the verification record](emission/refine/roots/README.md).
The stronger D17 objective and [instruction-emission experience](emission/refine/recommendation.md)
are approved. The precise root API and production work remain under review.

Start with the [D17 recommendation](validity/construction/recommendation.md)
and [construction research index](validity/construction/README.md).
They supersede the earlier universal completion step, including older
examples and diagrams that require `finish()` for ordinary construction.
External parsing can produce an unverified module independently.

The [original design review](review.md) records decisions, then-open
choices and verification results. The [decision log](decisions.md)
contains the research and the limits of the isolated experiments.

The [whole-module investigation](validity/README.md) follows the D17
proposal through the builder API and [all local verifier categories](validity/rules.md).
These are research notes. Later published D3, D4, D6 and D7 requirements
apply even where an archived experiment still uses the former API.

This checkpoint preserves a design discussion against
[`34be0f7a`](https://github.com/r3bb1t/llvmkit/commit/34be0f7a5faaa1a5d71c8257061cc349b2adb2e6).
Read the [auxiliary doctrine drafts](doctrine-drafts.md) alongside the
[construction safety investigation](../../m6c-construction-safety.md).
The [implementation checklist](../../ownership-implementation.md) stays in
force. The examples below explore possible contracts. The [milestone boundaries](architecture.md#milestone-boundaries)
now separate safety requirements in M6 from persistent SSA migration in M7.

## What we want to keep

An application should be able to own its state, store typed definitions
and pending blocks, release a writer, and resume with ordinary mutable
references. A pass should be able to borrow a protected position or a
classified instruction for a bounded scope. Either caller should be able
to use the same helper. Existing signatures carry no compatibility weight.

| Topic | Working direction |
| --- | --- |
| Graph access | Prefer exclusive ownership. Keep observations short while editing. An immutable source can stay borrowed while a separate destination is built. Keep exact typed IDs across loans. |
| Construction | Separate append-only authority from general editing. Bind a writer to an open block. Give it a fixed insertion point that advances through its own emissions. |
| Termination | Consume the unique open builder on success. A copyable label identifies a destination and cannot reopen it. The function signature determines the return type. |
| Control flow | Support typed block parameters when the shape is known. Allow discovery of blocks and incoming edges at runtime. Closing the outgoing instruction stream and sealing incoming edges are independent events. |
| Conditional branches | Keep `cond_br` and [choose each destination independently](#conditional-branch-destinations). A fresh sealed successor inherits availability from the branch. |
| Completion | [Finish the function](#finishing-a-function) to close remaining predecessor lists. Seal an individual block early when its predecessors are known. Reject incomplete construction. |
| Analysis | [Read the optimized source](#read-only-analysis-and-reconstruction) and accumulate or return application-defined facts. Reconstruct in an independently owned module. |
| Results | Return the typed value actually produced. Folding can produce a constant or reuse a definition. Callers needing an instruction can inspect the graph. |
| Application state | [Keep a block and its available operands together](#application-state-across-builder-loans) when queuing work. The consumer defines the data structure and its meaning. |
| Publication | Share authoritative storage, operand registration, folding and immediate publication. Prepare fallible work before committing. Retain the M5 interruption guards while recovery remains necessary. |
| Admission | Preserve evidence that survives a loan. Report unresolved conditions where they enter. Use [direct returns](decisions.md#consequence-for-rust-results) when ordinary allocation is the only concern. Never silently narrow, replace or reinterpret an operand. |

### Several builders, one active module writer

The [D16 working draft](doctrine-drafts.md#d16-identity-ownership-and-authority-are-independent)
separates the lifetime of a builder from the duration of a graph write.
Keep dedicated builders for unfinished functions and blocks. An application
can own builders for mutually recursive functions at the same time and
move work between helpers or a queue. End the temporary loan before
switching blocks. This requires no public suspend or resume operation.

The working choice is one active writer per module. For example, emitting
a call from `foo` to `bar` adds an instruction to `foo`, registers a use
of `bar` and updates module change tracking. Publish those effects together
through the same authoritative storage in both APIs. A short loan may
cover a sequence of instructions. Independent modules can be written
concurrently.

```text
time             ------------------------------------------->
foo builder      [ emit call to bar ]              [ emit ... ]
bar builder                           [ emit ... ]
module writer    [       foo        ] [   bar    ] [   foo    ]
```

An ordinary helper can borrow a writer for a fixed position. A scoped
helper can use the same emission operations. Reserve terminators for a
builder that owns the open body. A successful terminator consumes that
authority. A caller retaining a label can still target that block while
its predecessor list is open.

**Still under review.** The [same-brand experiment](decisions.md#same-brand-writers)
tests replacement and admission together. The public spelling remains
open. A callable identity must preserve its
agreed signature across loans. It cannot grant a second definition.
The [first attached block](decisions.md#starting-a-function-body)
starts a definition. Before then, LLVM's declaration rules apply at
module completion. Once a body begins, dropping its builder leaves
the [completion rules](#finishing-a-function) in force. The proposed
module contract needs a separate demonstration.

### One helper, ordinary and scoped calls

This excerpt uses the isolated [operand experiment](experiments/operand-probe/src/main.rs).
The function owner lasts for `'f`. The position lasts for `'p`. The mutable
borrow of the helper's writer lasts for the call, so the caller can keep
appending with the result.

```rust
fn bump<'p, 'f, S: AvailableAt<'p>>(
    w: &mut Writer<'p, 'f, S>,
    x: Int<'f, i64, AllBlocks>,
    step: Int<'f, i64, Constant>,
) -> Result<Int<'f, i64, S>> {
    w.int_add(x, step)
}
```

```rust
let mut start = entry.writer(&mut f);
let base = start.int_add(arg, four)?;
let common = start.with_position(|s| bump(s, base, four))?;
let another = start.int_add(common, arg)?;
```

In this model, `common` retains entry availability when the scope ends.
Inside a branch the same helper can produce a local definition. Its ID can
leave the scope. Using that ID at a new position needs evidence. The
[position example](experiments/position-probe/src/main.rs) shows checked
map lookup, ordinary helpers, loan renewal and a join in `Lifter::ordinary`,
`scoped` and `diamond`.

The `?` on addition records the earlier model's choice of fallible trace
storage. The [updated context experiment](experiments/context-probe/README.md)
returns typed values directly in both APIs under the standard allocation
policy. The [publication discussion](decisions.md#consequence-for-rust-results)
lists the remaining production constraints.

### Which facts survive?

| Fact | Established by | What can change it |
| --- | --- | --- |
| Exact owner and type | A constructor or a checked classification | Explicit erasure can lose evidence. A shared Rust brand alone cannot distinguish owners. |
| Exact identity | Publication of a definition | An editor may retire the definition. A saved ID must never silently name its replacement. |
| Availability across ordinary blocks | An argument, a suitable constant or an ordinary result in a fixed, predecessor-free entry | Changes to the graph or insertion point outside the construction contract require reconsideration. |
| Availability later in one block | A previous ordinary definition and an append-only position after it | Inserting earlier, moving a definition or using a sibling block changes the justification. Ending the loan can lose the Rust proof even when the fact holds. |
| Current observations | A shared graph borrow | Release the borrow before incompatible mutation. Reacquire the observation afterwards. |

An add in a branch can be local even when its operands are available
everywhere. Two known constants produce a constant under the model's
trusted folding policy. Disabling folding can emit a local instruction.
When a runtime identity fold returns an existing argument, a query can
recover its wider availability. The current model deliberately weakens a
value on `.id()`. The [inferred types](experiments/operand-probe/results/hover.txt)
show where that happens.

Static schemas, physical LLVM layouts, printed names and external bindings
also require separate evidence. An opaque pointer alone cannot certify a
pointee schema. Preserve classified operand relationships through helper
calls, including dynamic equality learned from imported IR. See the
[classification record](../../classified-instruction-operands.md) and
[schema experiment](schema-variance.md).

## Trace construction and shared blocks

A frontend can visit the same source address repeatedly and emit a
different sequence of IR blocks for each visit. It owns the worklist,
the meaning of each variable and its current typed value ID. It can fold
an operation immediately, save the result and continue after releasing
the writer. The source address alone cannot establish IR block identity.

For example, the [Mergen walkthrough](https://nac-l.github.io/2025/01/25/lifting_0.html)
shows how repeated visits to a dispatcher become a sequence of operations.
The [unrolled example](https://nac-l.github.io/assets/img/test_vm_cfg_unrolled.svg)
can carry a result directly to its next use. If a frontend instead shares
one block across paths, a value that differs by path may need a block
parameter. Both workflows are first-class. Automatic SSA variable management
is optional. Registers, path selection and decisions to share code belong
to the application.

## Application state across builder loans

**Working direction.** Borrow the instruction writer from the open block
builder and the exclusive graph writer. Keep its destination fixed. Let the
application own the block between loans. Queueing a block should preserve
the evidence for its saved operands without requiring `into_dynamic()`,
a graph walk on each visit or a public suspend operation.

Consider a frontend tracking a running total. An argument is available in
either fresh child. The left child emits an addition that produces a local
definition. The right child continues with the original input.

```text
                  input
                    |
                 branch
                /      \
      left                right
      x = add input, step
      total = x           total = input
          |                 |
          v                 v
      [left, x]        [right, input]   application worklist
```

The worklist is a Rust collection. It creates no control-flow join. Its
items can share a Rust type if each item keeps the relationship between
the particular block and its operands. Reject pairing `right` with `x` at
construction. On a later visit, lend access to the matching operands and
writer together. A helper must also be unable to transfer a local operand
into the other block during a visit. A separately stored typed ID still
identifies the definition for observation. Reusing that ID as an operand
requires evidence at the new use.

An application might choose a struct with a running total and a boolean
condition, a map of locals, or a register file. It decides when to copy
state, how to update fields and which available definition represents a
variable. Using the original input on the left can be valid LLVM IR and
still compute the wrong total. LLVMKit can enforce availability and type
compatibility. The application defines the intended computation.

**Evidence and limits.** In an isolated append-only Rust model, an
ordinary helper and a scoped call updated the same typed fields across
visits. The compiler rejected a sibling's local result and a flag used
as an integer. The application had to specify the field types at
construction. Repeating an unconstrained type parameter only established
equality. This model used a fresh function identity and permanently fixed
incoming edges. It did not establish the contract for shared destinations,
backedges, editing or owners sharing a brand.

**Downstream design test.** The [separate crate experiment](experiments/d13-probe/README.md)
implements named, nested state with public primitives in safe Rust.
The model library retains the relationship between a block and typed
operands. The [internal acceptance test](decisions.md#internal-acceptance-test)
explains why this still leaves an open D13 problem. Field syntax and
container policy belong to the consumer.

## Conditional branch destinations

**Decision.** Keep a single consuming `cond_br`. Each arm can target an
existing destination whose incoming edges are still open, or request a
fresh block sealed to the edge being created. This covers a branch to
existing labels, a fork into fresh blocks and a mixture of the two.
The caller makes the choice explicitly. Creating an ordinary block does
not seal it.

The mixed case arises at the end of a loop. The header accepts the edge
back into the loop. The exit only needs the edge that leaves it.

```text
           entry
             |
    +----> header
    |        |
    |       body     x = a + b
    |        |
    +--yes-- again? --no--> exit     return x
```

In this Rust sketch, `body` owns the open instruction stream and
`header` is a destination without block parameters. The spelling
`NewBlock::sealed()` and the result fields are provisional.

```rust
let x = body.int_add(a, b)?;
let branch = body.cond_br(again, &header, NewBlock::sealed())?;
let exit = branch.else_block;
exit.ret(x)?;
```

The exit has an open body and a closed predecessor list. An ordinary
definition available before the branch, such as `x`, remains available
there. The same rule applies to an ordinary writer and a scoped loan.
An independent ID still needs evidence at its use. A definition made
inside one child cannot be used in its sibling on the strength of the
fork alone.

The guarantee depends on excluding later incoming edges throughout
append-only construction. A saved block ID, a pending switch case or
an internal helper must never provide another way into the sealed exit.
Choose an open destination when more paths may arrive. If an editor
later changes the graph, it must invalidate or reestablish affected
availability proofs.

[Mergen's `solvePath`](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/analysis/PathSolver.ipp)
resolves the arms independently.
[LLVM's `ForExprAST::codegen`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/examples/Kaleidoscope/Chapter5/toy.cpp)
uses an existing loop header and a fresh exit. The sealing guarantee is
an llvmkit design choice. An isolated Rust model accepted mixed targets
and parent values. It rejected a sibling's local value and a branch back
into a sealed child. The model covered type relationships only. Graph
publication, error recovery, dynamic worklists and owners sharing a Rust
brand remain open for this API.

## Incoming values and the lifetime of a PHI

```text
         entry
         /   \
      left   right
       x       y
         \   /
       join(p)
         use p
```

Continuing to append to `left` can preserve the availability of `x`.
Entering `join` requires a separate argument. The left edge can supply
`x`, the right edge can supply `y`, and the block can use its own parameter
`p`. Even when the widths agree, neither branch-local definition is
automatically available as an ordinary operand at the join.

The application owns the meaning of its variables, its worklist and its
saved state. The IR layer owns the relationship between a source edge, a
typed incoming value and a destination parameter. The library should keep
this relationship usable even when the caller discovers a predecessor
after it has begun building the destination. The precise interface remains
open. Keeping application state inside a block builder is outside the
requirements.

The [existing typed call example](../../../../crates/llvmkit-ir/tests/block_call_typed.rs)
uses `BasicBlock::call` and `br_call` for a known signature. The
[SSA publication tests](../../../../crates/llvmkit-ir/tests/ssa_publication.rs)
show why dynamic cases need care. In
`resumed_predecessors_keep_duplicate_branch_edges` the saved information
preserves repeated edges. In `restored_state_rejects_a_retired_incomplete_phi`
sealing retires a provisional definition.

**Working direction for exact IDs.** Preserve published definitions
through append-only construction, including sealing and completion.
Reserve retirement for an explicit edit. An exact ID must never silently
follow a replacement. The [later proposal](growth/lineage/README.md#recommendation)
keeps automatic placeholders private and offers a separate typed SSA
capture for callers that need an earlier operand. This changes the proposed
contract relative to the test above. The
[interactive PHI example](experiments/rax-through-a-phi.html) compares
the choices with the current behavior. Open a local copy in a browser.
Its register map is an application example.

## Switches across separate builder loans

The [switch experiment](experiments/switch-probe/README.md) explores the
next step against [`83d7b0c0`](https://github.com/r3bb1t/llvmkit/commit/83d7b0c0a7b8554265d5ed3bfcd6861bfdc604d9).
The [PHI walkthrough](experiments/one-phi-two-paths.html) shows the
difference between choosing a value on an executed path and supplying a
missing value during construction. Open a local copy in a browser.

The proposed construction API separates three decisions.

| Transition | What remains possible |
| --- | --- |
| Terminate the body with `switch` | Add cases through the owned `SwitchInst` while the graph is free between calls. |
| Finish a switch | Use its ID for queries. Other sources can still branch to open destinations. |
| Seal a destination | Preserve earlier edges. A still-open switch can grow towards other destinations. |

Use the LLVM names `BasicBlock`, `SwitchInst`, `ConstantInt` and
`add_case` where their meaning fits. Case numbers discovered at runtime
can be concrete integer constants. A nonconstant integer of the same
width is unsuitable as a case number. A plain destination can be passed
as `&block`. A parameterized one takes `block.incoming(values)`.

The [switch example](experiments/switch-probe/examples/switch.rs) keeps
the destination and body separate. The [block experiment](experiments/block-probe/README.md)
starts with a single `BasicBlock`. In its [loop](experiments/block-probe/examples/loop.rs),
`ThisBlock` targets the source of a consuming branch without borrowing the
block being moved. A terminated block can still receive incoming edges.
When a worklist needs a uniform map, `split()` separates a stable destination
from the unique authority to finish the body. These spellings are provisional.

## Finishing a function

The [interactive example](experiments/when-to-seal-a-block.html) follows
construction of `max(a, b)`. Open a local copy in a browser. The left path
passes `a` into an exit block. Its body already returns the PHI result when
the right path arrives with `b`.

| Action | Agreed construction contract |
| --- | --- |
| `exit.ret(x)` | Consume the authority to append instructions. Further branches may still target the exit if its predecessor list is open. |
| `exit.seal()` | Explicitly close the exit to new incoming edges. Check outstanding incoming values. A body that was still open can continue emitting instructions. |
| `function.finish()` | Consume construction authority on success. Close the remaining predecessor lists without requiring a separate call for each block. Reject unfinished bodies, unfinished switches and missing PHI inputs. |

Use the same completion rules for ordinary construction and scoped helpers.
A successful return ends one instruction stream. It cannot establish that
the caller has discovered the last predecessor. A dropped builder cannot
stand in for a terminator. Completion must account for obligations left
behind by abandoned handles, without inventing branches or incoming values.

**Evidence boundary.** The earlier [probe](experiments/block-probe/src/lib.rs)
requires explicit sealing. The [completion experiment](decisions.md#function-completion)
exercises automatic closure, refusal and repair, including an omitted late
input. The wider verification question in [D8](doctrine-drafts.md#related-question-for-d8)
is separate.

## Read-only analysis and reconstruction

The application can optimize a module containing code lifted from multiple
entry points, read it across analyses and construct a fresh output module.
The source can remain available throughout reconstruction.

```text
   start    export A    export B
      └─────────┼──────────┘
                ▼
        lift and optimize
                ▼
         immutable source ──────────┐
                ▼                   │
             analyses               │
                ▼                   ▼
         application facts ──► reconstruction ──► new module
```

For example, one export writes a location and another reads it. Together
they suggest shared storage. An application can record a candidate global
and investigate aliases, external observers and access semantics before
eliminating memory operations. Seeing the known entry points alone cannot
prove that a store is dead.

In this Rust sketch the application defines the helpers and their results.
Read-only access constrains mutation of the source IR. An ordinary helper
or a scoped inspection can mutate a caller-owned accumulator, return a
domain-specific result, or do both.

```rust
let optimized = optimize(lifted)?;
let mut knowledge = Knowledge::default();
discover_globals(&optimized, &mut knowledge)?;
let signatures = infer_signatures(&optimized, &knowledge)?;
reconstruct(&optimized, &knowledge, &signatures, &mut output)?;
```

The scoped form should let the same helper consume a borrowed source view
and return owned findings. A borrow tied to a temporary inspection must
stay within that loan. Classifying an instruction can help an analysis,
but the application chooses what it remembers. A finding can outlive a
loan without remaining true after an incompatible edit.

The function being built has a definite signature even while the original
program's calling convention is unknown. A lifter may choose CPU state as
input and return the value of RAX or a new CPU state. Each return must
match that choice. A recovered signature belongs to a new function with
its own identity. Rewriting callers or retiring the original requires
an explicit edit. CPU state, addresses and recovery policy stay in the
application.

Source and destination values obey D7 even when the Rust brand types
coincide. Rebuild definitions in the destination and map the identities
explicitly. Independent module ownership suffices for this workflow.
Shared type storage, partitioning access inside one module and analysis
cache policy remain separate questions.

## Evidence and limits

The isolated models are independent Cargo workspaces. Their small traces
test Rust ownership contracts. They do not model a complete LLVM verifier,
arbitrary editing, the production folder or interruption-safe publication.
The guards use `generativity` in the experiments. The [root decision](architecture.md#ownership-and-identity)
subsequently ruled out a mandatory consumer guard.

| Experiment | Observation | Boundary exposed |
| --- | --- | --- |
| [Owner](experiments/owner-probe/README.md) | A caller-created guard separates functions and supports ordinary owned state. | A function identity cannot prove dominance. Different fresh owners cannot share a homogeneous map of those branded values. |
| [Position](experiments/position-probe/README.md) | An exclusive loan of the whole function can tie an operand to one append point. | [Independent sub-borrows](experiments/position-probe/weak.rs) can unify and admit a sibling operand. Invariance alone cannot establish freshness. |
| [Operand](experiments/operand-probe/README.md) | Inferred result types preserve constant, function-wide or writer-local evidence. | A mixed collection of IDs loses position evidence. Rust also controls how lifetime failures are reported. |
| [Switch](experiments/switch-probe/README.md) | A switch and its targets can outlive a writer. Borrowing a destination through attachment prevents stale use after sealing. | Duplicate runtime cases and late missing inputs still require checks. A [copied destination](experiments/switch-probe/weak.rs) alone can authorize a stale edge in the weaker model. |
| [Block](experiments/block-probe/README.md) | A block can remain a destination after its body ends. A self-edge can use the current source. | A map holding a single Rust type cannot mix open and terminated blocks directly. The probe requires explicit sealing. |

To reproduce the captured results from this directory, use Python 3,
rustup and the corresponding toolchains. The locked dependency must be
cached or available from the registry.

```sh
(cd experiments/owner-probe && python3 check.py)
(cd experiments/position-probe && python3 check.py 1.96.0 && python3 check.py 1.101.0)
(cd experiments/operand-probe && python3 check.py 1.96.0 && python3 check.py 1.101.0)
(cd experiments/switch-probe && python3 check.py 1.96.0 && python3 check.py 1.101.0)
(cd experiments/block-probe && python3 check.py 1.96.0 && python3 check.py 1.101.0)
```

The [earlier clean-build evidence](experiments/README.md) separately covers
the production library. Nominal schema substitution and physical layout
substitution had different compiler diagnostics. The isolated probes do
not supersede those results or establish production costs.
