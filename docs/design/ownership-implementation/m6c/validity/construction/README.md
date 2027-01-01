# D17 construction research index

The stronger objective is now approved. Continue with the focused
[emission investigation](../../emission/README.md). The public API,
implementation and removal of independent verification remain open.

**Read the [consolidated recommendation](recommendation.md) first.**
Return the actual parent at the last irreversible transition when the
writer owns the remaining work. Runtime size alone does not require a
fallible finish. A separately abandoned sibling can still prevent completion.

[Try the two paths](last-block.html) by opening a downloaded copy.
Run `node walkthrough.mjs` here to check the button transitions without
a browser. This tests the illustration, independently of the Rust trials.

Work on `feature-71/m6-in-progress`, starting at `e9b0f0af`. Research
and isolated compiler experiments only. M7 stays paused. Production
changes and adoption of [doctrine drafts](../../doctrine-drafts.md)
require a separate decision.

**Question.** Can the caller end an ordinary function with `entry.ret(sum);`
and immediately have a valid module? Can Rust enforce the same guarantee
for an unknown number of unfinished blocks? Keep immediate folding, one
graph, stable typed identities and both exclusive and scoped writers.
An application owns its state. It should never inventory the builder's
missing pieces. Keep unverified parsing available separately.

## Resume here

Start with [the decision log](../../decisions.md), [review](../../review.md),
[previous prototypes](../../experiments/README.md), [rule map](../rules.md),
[graph](../graph.md), [functions](../functions.md) and [availability](../availability.md).
Consult repository AGENTS.md. Use Rust 1.96.0 and current stable. Compare
LLVM 22.1.4 with pinned main, Mergen and other frontends. Keep negative
controls beside the successful experiments.

## Investigation checklist

- [x] Narrow D17 to builder output. Keep exact saved identities through
  edits. Erasure retires an ID. Replacement of uses never silently redirects it.
- [x] Compare borrowing, moving the owner and scoped construction. Exercise
  ordinary sum, consumption, early return, forgotten handles and panic.
- [x] Try multiple live blocks, late edges, PHI completeness, loops,
  persistent definitions, declarations and mutual calls. Probe which
  facts can become permanent at the last instruction.
- [x] Test independent owners of the same Rust type inside storage.
  Preserve direct helpers, imported type equality and normal folding.
- [x] Trace interrupted publication, write authority, edit target freshness
  and invalidation of analyses. Audit ordinary, scoped and alternative writes.
- [x] Classify which verifier predicates can be discharged constructively.
  Keep independent verification under D8 until the full route is justified.
- [x] Compare costs, no-panic obligations, public examples and alternatives.
  Consolidate decisions, open risks, doctrine language and implementation order.

## Reproduction

From the repository root, `cd docs/design/ownership-implementation/m6c/validity`.
At the baseline run `python3 check.py`, `python3 graph.py`,
`python3 functions.py`, `python3 availability.py`, `python3 switch.py`
and `python3 roots.py`. Append `stable` for the second compiler.
For later checkpoints use the commands linked below. Each push uses
the current branch and is checked against the remote head.

## Ordinary completion

[Sum and the borrowed-parent counterexample](sum.md) compare a final
statement with a returned module. Run `python3 trial.py sum` and
`python3 trial.py sum stable` here. Compare the runtime-sized chain below.

## Dynamic discovery

[Graph traversal and mutual calls](discover.md) shows how the ordinary
next-block decision can return a complete view. Run `python3 trial.py discover`
and `python3 trial.py discover stable`. Open arbitrary input still needs a
real end signal. The probe checks independent loans interleaved over time.
See the split trial below for simultaneous writers.

## Storage and simultaneous writes

[Typed split and imported identities](storage.md) demonstrate disjoint
loans and immutable opening. A constructor that accepts raw fields can
still forge equality. Run `python3 trial.py split` and `python3 trial.py sealed`
with and without `stable`. D13 remains an acceptance condition.

## Publication and freshness

[Authority audit](publication.md) and [source inventory](sites.md) cover
write guards, edit matches, analysis reuse and recovery. Reproduce with
`python3 gates.py` and `python3 trial.py publication` on both compilers
as documented. Keep M5 protection. See the verifier controls below.

## Repeated functions

[Returning the same mutable borrow is insufficient](sum.md#a-runtime-number-of-functions).
Run `python3 trial.py sum` or add `stable`. Fresh-function entry allows
one module type across a runtime loop. A raw loan can mix function locals.

## Verifier evidence

[Rule mechanisms and mutated controls](predicates.md) distinguish parser
checks, verifier checks and preservation of meaning. Run `python3 mutants.py`
on both compilers. Use the direct callee's signature. Retain D8.

## Comparative timings

[Measured callers and incoming-index control](measure.md). Run
`python3 measure.py` and `python3 measure.py stable`. A corrupted index
passed an empty-frontier test and failed the independent reconstruction.

## Dynamic size with a sole remaining block

[Loop construction ending at ret](chain.md) has an allocation-free final
write. A callback can substitute an unrelated completed module unless its
result preserves the fresh identity. Run `python3 trial.py chain` on both
compilers for the failing design and the stronger alternative.

## Downstream composition

[Application-owned results](client.md) compare a concrete backend and
a symbolic one with a per-step loan. Run `python3 trial.py client` with
and without `stable`. The arithmetic trait stays outside LLVMKit.

## Source navigation

Run `python3 lookups.py` here with the repository's `ra` rust-analyzer
helper on PATH. It finds each call from its enclosing method and expression.
The inventory uses file and symbol names, including separate dispatch
and test implementations. See [publication sites](sites.md).

## Checkpoint trail

The branch is `feature-71/m6-in-progress`. The production source throughout
these trials is `e9b0f0af`. For the research itself use the final checkout,
which also contains corrections to earlier trials. Run
`git log --reverse --oneline e9b0f0af..HEAD -- docs/design/ownership-implementation/m6c`
from the root to include the consolidation and any later corrections.

| Commit | Reason to revisit |
| --- | --- |
| `e354cb8d` | Initial clarification and open investigations |
| `c8faa860` | Sum and borrowed-parent counterexample |
| `dda693d1` | Discovery, forward calls and growing switch |
| `66f0f682` | Disjoint arms and imported owner experiment |
| `82fbb720` | Interrupted publication, analysis and edit identity |
| `290e585c` | Repeated-function lifetime counterexample |
| `49ede698` | Verifier predicate controls |
| `a32387c6` | Comparative caller and index measurements |
| `984dabf1` | Dynamic chain, no allocation at ret, substituted callback |
| `ee6c229f` | Backend-independent session with persistent typed results |
| `a050da99` | Symbol lookup driver and warnings-denied timing rerun |
| `c65815b4` | Consolidated recommendation, proposed doctrine changes and research handoff |

## Reproduce together

Run from this directory. The scripts assume the checkout's pinned Cargo
dependencies and the guard experiment under `../../experiments/d13-probe`.
No LLVM binary is necessary. For upstream inspection use the source tag
`llvmorg-22.1.4` and main `37a0e59ee72492276934be3e9fa1963fff570b6f`.
The repository commit does not pin the local vendored LLVM source.

```sh
set -e
for compiler in 1.96.0 stable
do
    for caller in sum discover split sealed publication chain client
    do
        python3 trial.py "$caller" "$compiler"
    done
    python3 mutants.py "$compiler"
    python3 measure.py "$compiler"
done
python3 gates.py
python3 lookups.py
```

At `a050da99` these caller commands exercise the same source tree as
`e9b0f0af`. Inspect expected diagnostics in [trial.py](trial.py).
The client run also invokes the chain controls. Do not add its module
total to the chain total as independent evidence. The stored numbers in
[measure.md](measure.md) are observations of the model under load.

## What the next session should pick up

* **Storage and owner issuance.** Cross-owner and imported mismatches
  are rejected in the restricted interfaces. Raw reconstruction and
  unrestricted implementation access remain risks. Require proof of
  issuance for the general operand families and revisit schema invariance.
* **Interrupted publication.** Keep the existing M5 barrier. Independently
  reconstructed uses, edges and names must agree after every reachable
  successful transition. Exercise recovery and callback unwinds across
  the alternate write paths in [the inventory](sites.md).
* **Edit premises and analysis freshness.** Keep the check of the exact
  edit target separate from cache invalidation. Continue with retained
  matches, constant uses and existing SSA writers. See the
  [publication trial](publication.md) and [implementation order](recommendation.md#order-of-work-if-approved).
* **Beyond the three tracks.** Keep D8, resolve the declaration and
  parameter discrepancies, and require revision-specific evidence for
  alternative writer paths before claiming a verified production result.
  Production work and adoption of doctrine changes await review. M7 stays paused.

## Verification record

At `c65815b4`, the `trial.py` loop above on Rust 1.96.0 and 1.101.0
exercised 33 compiler rejections per compiler. Count the lines matching
`^[a-z_]+ (E0|lifetime|not general enough)` in the combined caller output
for one compiler. The intentionally rejected direct function item in the
sum experiment needs a forwarding closure. See [sum](sum.md).
The parser/verifier inputs comprise 24 module cases per compiler when
the repeated chain run is excluded. Sum the reported module totals from
`sum`, `discover`, `split` and `client` only. Some cases deliberately
produce identical text. The negative mutations have a [separate tally](predicates.md).

The following checks passed against the unchanged production tree at
`e9b0f0af` from the repository root. The last command reported 84
passes when summing the passed column of its `test result: ok` lines.

```sh
cargo +1.96.0 fmt --all -- --check
cargo +1.96.0 check --locked --workspace --bins
cargo +1.96.0 clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo +1.96.0 test --locked --workspace --doc --all-features
```

See [the production selections](publication.md#production-rerun) for the
targeted tests. This is not a full all-target workspace test run.
`RUSTDOCFLAGS="-D warnings" cargo +1.96.0 doc --workspace --no-deps --all-features`
hits the existing redundant explicit `SpaceDyn` link on `PointerPhiInst`
in `crates/llvmkit-ir/src/instructions.rs`. Production files were left
alone. Cargo audit and LLVM FileCheck were unavailable. LLVM comparisons
are source comparisons. No upstream binary was linked or executed.
