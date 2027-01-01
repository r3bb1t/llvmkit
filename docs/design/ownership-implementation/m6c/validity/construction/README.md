# D17 construction research index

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
- [ ] Compare costs, no-panic obligations, public examples and alternatives.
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
`python3 trial.py sum stable` here. Next test runtime-sized construction.

## Dynamic discovery

[Graph traversal and mutual calls](discover.md) shows how the ordinary
next-block decision can return a complete view. Run `python3 trial.py discover`
and `python3 trial.py discover stable`. Open arbitrary input still needs a
real end signal. The probe checks independent loans interleaved over time.
Simultaneous disjoint writers and owner identity need separate treatment.

## Storage and simultaneous writes

[Typed split and imported identities](storage.md) demonstrate disjoint
loans and immutable opening. A constructor that accepts raw fields can
still forge equality. Run `python3 trial.py split` and `python3 trial.py sealed`
with and without `stable`. D13 remains an acceptance condition.

## Publication and freshness

[Authority audit](publication.md) and [source inventory](sites.md) cover
write guards, edit matches, analysis reuse and recovery. Reproduce with
`python3 gates.py` and `python3 trial.py publication` on both compilers
as documented. Keep M5 protection. Next determine where a smaller
construction grammar can discharge real verifier predicates.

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
