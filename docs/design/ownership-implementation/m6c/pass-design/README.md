# Validity-preserving passes · investigation index

Research against [2e9f1245](https://github.com/r3bb1t/llvmkit/commit/2e9f12457f9dcd0e75ce3babb3ec89808fee7529), after the [pass laboratory](../pass-lab/RESULTS.md), [storage](../dense-lab/RESULTS.md), [construction](../performance-lab/RESULTS.md), [consumer review](../consumer-review/REVIEW.md) and [consolidation](../architecture.md). Research code only. No authorization to change production, CI, D1–D18 or M7.

**Start here** · [Two-page decision brief](brief.pdf) · [Visual report](index.html) (download and open locally) · [Design](DESIGN.md) · [Evidence and limitations](RESULTS.md) · [Sources](SOURCES.md) · [Run it](REPLAY.md)

**Recommendation.** Carry verified state only through a restricted set of operations with complete coverage. Derive analysis effects from publication. Separate block dominance from changing instruction positions. Avoid a global cache scan on every edit. Keep the current D8 contract until a distinct, audited authority has earned approval.

**Status.** Research complete. The [measured summary](evidence/summary.json) contains 151 cells from 7,188 paired measurements. The ordinary pass pipeline still trails LLVM. The much smaller analysis model both wins and loses depending on workload. No full coverage theorem, no production D18 certification, no permission to begin migration.

## Protocol

Test four independent claims on each transition.

1. Can the resulting graph still satisfy the structural verifier?
2. Which input/output behavior is the rewrite allowed to change?
3. Which individual analysis answers and captured edit targets still apply?
4. Is publication coherent, even during failure?

Published D8 explicitly returns unverified authority after mutation. First test how much work can go away **inside** that contract. A new restricted public endomorphism requires an explicit future D8 amendment and coverage. Measure the input and final verification separately. No automatic exemption based on a pass name, an unchanged instruction count or a user's preservation report.

Compare real LLVMKit, the previous combined and closed verification copies, LLVM 22.1.4 and a separate isolated copy. Add an independent editor with private effects for shared state, real typed downstream functions, exact identity controls and an execution oracle. Keep restricted models separate from released-library performance. Use the paired clocks, order blocks, process restarts and guest steal accounting from [the prior protocol](../pass-lab/REPLAY.md). Record failures and costs shifted across phases.

## Checkpoints

1. [Operation bridge](bridge.py). Copy the previous combined Rust sources to fresh scratch. Restrict this binary to numeric drivers with ordinary calls, no metadata or externally supplied passes. Admit the arithmetic erasure and constant-replacement fast paths only from current verification, the operation's own evidence and successful completion. Never alter the driver guard or turn off the verifier. Count walks, visits, erasures and replacements. Always audit the output independently. No arbitrary input should be entrusted to this research copy. The harness syntax screen narrows a closed experiment and is not an LLVM parser or general proof.

2. [Paired trials](trials.py) and [raw records](data). The first four comparisons measure an existing verified parser → actual LLVMKit FunctionPassManager → independently reverified IR. [Production consumer](lifter.rs) uses all seven real LifterSession steps, a worker handoff, two production pipelines and [execution](evidence/lifter.txt). No claims about removing verification in that consumer. The optimization is tested separately in closed workers.

3. [Action-only diagnostics](diagnostics.py) and [stamped dataflow](flow.rs) against [rebuilt LLVMCore](flow.cpp). Retain raw allocations, RSS, Callgrind events, paired clocks and 36 differential cases. The full cascade is a negative result for early stopping. The [flow driver](flow.py) tests the two strategies independently on each representation.

4. [Adaptive replay](flow.py) retains the loss on a full cascade. Testing equality for 16 steps then falling through to a straight scan helped on long cascades but hurt short ones. Neither 16 nor a compulsory updater is an architecture constant.

5. [Restricted editor](lib.rs), [external program](consumer.rs), [independent oracle](oracle.rs), [compiler and execution evidence](evidence/controls.txt), [LLVM counterexamples](evidence/limits.txt) and [external rust-analyzer session](evidence/editor.txt). This separate executable model tests shared, retargetable block addresses, occurrence freshness, repeated incoming PHI edges, private compound rewrites, checked publication and dynamic analysis dependencies. It is not the measured production copy.

6. [Repeated pass drivers](repeat.py) move fixture screening outside timing and run whole sequences of one and eight function adapters. Real analysis instrumentation is separate from measurement. [Evidence](evidence/series.txt) shows redundant dominance computation even without intermediate verifier visits.

7. [Block dominance ablation](block.rs) on the real isolated LLVMKit types. Ask every ordered block pair before and after each round, compare with a fresh tree on each diagnostic step, admit only the block projection, never reuse instruction snapshots. [Architecture proposal](DESIGN.md) covers the independent obligations and migration gates.

8. [Exclusive instruction totals](evidence/self.jsonl) across three module sizes identify rising per-instruction work in vector collection and hash table filtering after intermediate verification is removed. Reproduce with [selfcost.py](selfcost.py). The case deserves an isolated lookup experiment.

9. [Provider lookup experiment](bucket.py) changes one invalidation scan in a second isolated build. At 1,024 functions the paired ratio was .682 [.666, .730]. Matching outcomes and analysis counts preserved. No gain established on 64. [Measurements and limitations](RESULTS.md), [complete replay](REPLAY.md), [external sources](SOURCES.md) and [D11 register](UPSTREAM.md).

10. [Offline visual](index.html), [phone-friendly PDF](brief.pdf), [presentation checks](evidence/render.txt) and [package checksum tool](package.py). 604 metric combinations exercised at each of three widths without network access. The files are ready for discussion. No remaining timed workers.
