# M6C construction and ownership discussion

This checkpoint preserves a design discussion against
[`34be0f7a`](https://github.com/r3bb1t/llvmkit/commit/34be0f7a5faaa1a5d71c8257061cc349b2adb2e6).
Read the [auxiliary doctrine drafts](doctrine-drafts.md) alongside the
[construction safety investigation](../../m6c-construction-safety.md).
The [implementation checklist](../../ownership-implementation.md) stays in
force. The examples below explore possible contracts. M6 is open and the
persistent SSA design remains a separate decision.

## What we want to keep

An application should be able to own its state, store typed definitions
and pending blocks, release a writer, and resume with ordinary mutable
references. A pass should be able to borrow a protected position or a
classified instruction for a bounded scope. Either caller should be able
to use the same helper. Existing signatures carry no compatibility weight.

| Topic | Working direction |
| --- | --- |
| Graph access | Prefer exclusive ownership with short shared observations. Keep exact typed IDs across loans. Reacquire current operands, layout and use lists when needed. |
| Construction | Separate append-only authority from general editing. Bind a writer to an open block. Give it a fixed insertion point that advances through its own emissions. |
| Termination | Consume the unique open builder on success. A copyable label identifies a destination and cannot reopen it. The function signature determines the return type. |
| Control flow | Support typed block parameters when the shape is known. Allow discovery of blocks and incoming edges at runtime. Closing the outgoing instruction stream and sealing incoming edges are independent events. |
| Results | Return the typed value actually produced. Folding can produce a constant or reuse a definition. Callers needing an instruction can inspect the graph. |
| Publication | Share authoritative storage, operand registration, folding and immediate publication. Prepare fallible work before committing. Retain the M5 interruption guards while recovery remains necessary. |
| Admission | Preserve evidence that survives a loan. Report only unresolved conditions, including resource failures. Never silently narrow, replace or reinterpret an operand. |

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

The `?` on addition accounts for the model's fallible trace storage. Static
width equality rules out a width error. A finite reservation cannot promise
unbounded writes in a runtime loop. A direct return still needs a resource
contract and a publication argument.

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

## Open question about incoming values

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

One candidate would preserve published definitions through append-only
construction and leave deletion to an editor. A separate tracking handle
could instead follow replacements explicitly. The
[interactive PHI example](experiments/rax-through-a-phi.html) compares
these choices with the current behavior. Open a local copy in a browser.
Its register map is an application example. Neither tracking policy is
settled here.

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

The [compiled example](experiments/switch-probe/examples/switch.rs) keeps
the destination and body separate. The provisional preference is to start
with a single `BasicBlock` and allow explicit splitting when needed. The
single-object design still needs compiler evidence for self-branches,
retained destinations, worklists and consuming transitions. The split
experiment alone does not settle those questions.

## Evidence and limits

The isolated models are independent Cargo workspaces. Their small traces
test Rust ownership contracts. They do not model a complete LLVM verifier,
arbitrary editing, the production folder or interruption-safe publication.
The guards use `generativity` in the experiments. Adopting that dependency
or a mandatory guard in the library remains undecided.

| Experiment | Observation | Boundary exposed |
| --- | --- | --- |
| [Owner](experiments/owner-probe/README.md) | A caller-created guard separates functions and supports ordinary owned state. | A function identity cannot prove dominance. Different fresh owners cannot share a homogeneous map of those branded values. |
| [Position](experiments/position-probe/README.md) | An exclusive loan of the whole function can tie an operand to one append point. | [Independent sub-borrows](experiments/position-probe/weak.rs) can unify and admit a sibling operand. Invariance alone cannot establish freshness. |
| [Operand](experiments/operand-probe/README.md) | Inferred result types preserve constant, function-wide or writer-local evidence. | A mixed collection of IDs loses position evidence. Rust also controls how lifetime failures are reported. |
| [Switch](experiments/switch-probe/README.md) | A switch and its targets can outlive a writer. Borrowing a destination through attachment prevents stale use after sealing. | Duplicate runtime cases and late missing inputs still require checks. A [copied destination](experiments/switch-probe/weak.rs) alone can authorize a stale edge in the weaker model. |

To reproduce the captured results from this directory, use Python 3,
rustup and the corresponding toolchains. The locked dependency must be
cached or available from the registry.

```sh
(cd experiments/owner-probe && python3 check.py)
(cd experiments/position-probe && python3 check.py 1.96.0 && python3 check.py 1.101.0)
(cd experiments/operand-probe && python3 check.py 1.96.0 && python3 check.py 1.101.0)
(cd experiments/switch-probe && python3 check.py 1.96.0 && python3 check.py 1.101.0)
```

The [earlier clean-build evidence](experiments/README.md) separately covers
the production library. Nominal schema substitution and physical layout
substitution had different compiler diagnostics. The isolated probes do
not supersede those results or establish production costs.
