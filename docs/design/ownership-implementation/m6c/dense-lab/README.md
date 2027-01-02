# Dense integration lab · research index

Starting tree [9a66f315](https://github.com/r3bb1t/llvmkit/commit/9a66f315), [accepted constraints](../architecture.md), [consumer review](../consumer-review/REVIEW.md) and [first lab](../performance-lab/README.md). Nothing here changes production or approves a port.

## Final evidence index

**[Findings](RESULTS.md)** · **[Architecture, missing proofs and gates](DECISION.md)** · [Rebuild and audit](REPLAY.md) · [D11 provenance](UPSTREAM.md) · [Executive PDF](summary.pdf) · [Offline package](dense-review.zip)

Download the ZIP and open `index.html` locally. GitHub raw HTML may display source on a phone. The dashboard includes an interactive stage comparison, growth points, memory and event profiles, and a filterable browser for all 479 comparisons, including unfavorable outcomes. Each row expands to show both clocks through the metric selector, phase medians, tails, placement and paired intervals.

These milestones are chronological. For the final state use the links above. The old lab remains unchanged.

## Protocol frozen before measurement

* A extends the small graph. Measure layout separately from semantics and charge for the actual responsibilities present. An omitted feature is an open cost. Include the old restricted build in the same process protocol.
* B changes physical storage in a disposable copy of LLVMKit. Measure against unchanged production, indexed control and pinned LLVM. Keep all inherited limitations visible, including D18 debt. No public compatibility work.
* Preserve adverse runs. Use paired fresh owners, both clocks, six process sessions across CPUs 1 and 3, randomized direction and reversal, and session then order-block resampling from the first lab. Record guest steal and order effects. No PMU inference from time alone.
* Primary endpoints are 4096 high-fan-out adds and full lifetime including auditing. Secondary endpoints include bounded fan-out, cliff crossings, incremental schedules, inspecting, editing, verification, memory and compilation. Require independent correctness checks before interpreting a speedup. Any candidate missing a guarantee is experimental.
* Use a separate executable tmpfs for builds, retain prior caches. Start with the previous lab's locked setup, pinned 22.1.4 reference, native Core and timers. Set `N=$W/deep`. Run commands here. Paths and evidence will be indexed as each stage lands.

Status at protocol checkpoint — prior archive audit passed for 78,918 pairs. Next, isolate real storage changes and reproduce the restricted graph.

## B · real-crate checkpoints

From the first lab's environment run `python3 nav.py` then `python3 overlay.py range release layout native` and `python3 overlay.py tile release layout native val` with a fresh `N`. Set `LK_ABLATION=55` for these binaries. See [origins](UPSTREAM.md), [references](evidence/nav.txt), [range](evidence/range.txt) and [tile](evidence/tile.txt).

The first overlay replaces reverse storage in the indexed real crate. A run is exactly one occurrence per consecutive instruction. Duplicate, metadata, irregular or reordered occurrences can require the general list. The first middle removal costs O(run length) and allocates. The second also replaces the value arena with dense 64-row tiles, retaining boxcar only at directory granularity. Single writer, pointer-stable references, no callback inside push. A fresh row is selected by the private prefix count. An index modulo 64 always fits. Count cannot exhaust usize with physically present 272-byte payloads. Allocator behavior, the existing crate's panic paths and the cost of materializing an irregular list remain open. No D18 certification. Both shrink ValueData to 272 bytes, including a 24-byte UseList. These sizes exclude the directory, tile tags, slack and heap spill.

## A · staged graph

Build `python3 make.py {slim,word,loc,order,math,full,block,direct,large,cache}-native full-release full-checked`. Run `python3 audit.py controls models`. [Checked tests, rejected programs and execution](evidence/controls.txt), [model layouts](evidence/models.txt), [initial tiled integration tests](evidence/tests.txt). See [consumer generator](consumers.py) and [acquisition plan](trials.py).

Stages use common source. Slim has small slots and inline occurrence links. Word is native. Loc adds a separate monotonic ID directory and a physical free list. Order adds bidirectional order. Math records the admitted integer width. Full enables optional custom dispatch. Block and cache segment the 44-byte full payload at 256 and 4096 rows. Direct drops the directory and loses payload reuse. Large uses native indices. No consumer reservation.

This is a vertical slice. There is one function per Body, one entry per function and independent bodies per module workload. No module-level interning in A. A supports a single admitted integer width per body from 1 to 64 and fixed record access in i64 probes. A models extra operand rows using the third argument of a direct call. It does not implement all call arities or CFG edges. Notes model sparse source annotations, not LLVM names or all debug records. Bind models retained assignments, not SSA sealing. B retains actual naming, multiple blocks, calls, switches, PHIs, supported math, analysis invalidation, metadata and SSA. The two tracks cannot be added to estimate the intersection.

Compact variants refuse coordinates outside their encodable range before publication. Native builds are separate controls. A production port needs lossless widening. Inherited scope limitations include the test harness, analysis stamped at function granularity and exposure of a failed writer as interrupted, without in-place rollback. No candidate is a replacement for the independent LLVM verifier.

## Evidence ledger

* [Actual emitted-body hashes](evidence/actual.txt). `python3 consumers.py lift scan wide-release wide-native tests` and `python3 audit.py actual`. Verify the whole generated module including named types. Body comparison starts at the first define, execution includes all declarations. The first attempt dropped the named GEP types from the verification input and was corrected. Scalar Add requires the scalar arm of ScalarOrVector. The compiler rejected calling operands on the unconstrained sum. The second consumer `python3 apps.py analysis loops` uses a branded module for typed builders, as required by the production API.
* [Allocation samples](evidence/alloc.jsonl). `python3 profile.py build_probes` then `python3 profile.py memory`. Same locked stats_alloc and four process handshakes as in the original pulse.py. Three fresh workers per size. Each record contains method, shape, n, four [RSS, private dirty, peak RSS] KiB snapshots and optional per-region [end,time,alloc,free,realloc,bytes allocated,bytes freed,bytes reallocated]. Use live less initialized private dirty for physical footprint. Reallocated delta is already included. The timer fields on probes are not timing evidence.
* [Deterministic profiles](evidence/counters.jsonl). `python3 profile.py counters`. Same pinned Callgrind, 32 KiB 8-way D1/I1, 32 MiB 16-way LL, 64 byte lines. Release opt1 Rust with libc clock, upstream O3 and retained tick boundaries. Instruction events, simulated demand and branches are predictive diagnostics, not retired PMU observations or native time.
* [Alternatives](evidence/alternatives.jsonl). `python3 compilation.py alternatives`. Explicit train workload. High and bounded transfer across shapes and sizes. Repeat and fold are held out. Commands assume the matching first lab setup.
* First paired runs using `python3 trials.py stages build apps crate size`. [Phase protocol](../performance-lab/measure.py), [initial raw rows](data). The summary and noise logs follow after acquisition.

## Round one · measured

20,088 pairs, 292 cells including native Core, release, actual tiled crate, incremental resumption, 100k-step application and million-add restricted graph. [Raw pairs](data) · [bootstrap](evidence/summary.json) · [placement](evidence/placement.jsonl) · [sensitivity](evidence/noise.json). Generate with `python3 ../performance-lab/summarize.py` and `python3 ../performance-lab/noise.py >evidence/noise.json`. These cumulative files expand in later checkpoints. No exclusions.

The directory variant is much slower than direct slots. Restoring order links unexpectedly speeds up the directory implementation on this build. Treat these as matched implementation contrasts rather than isolated prices of semantic requirements. Next test fused pair insertion, constant lookup and generation-bearing physical slots, then reassess.

## Round two · challenge the winners

* `python3 fast.py` exercises pair fusion and nearby constants independently, then together. [Controls](evidence/fast.txt). `python3 reuse.py` exercises stamped physical rows including allocation into an earlier hole and replacement that would create a cycle. [Controls](evidence/reuse.txt). `python3 promote.py` forces a between-visit promotion at tiny and large sizes. [Transition log](evidence/widen.txt).
* `python3 overlay.py visit release` then `python3 consumers.py visit` for a crate-private traversal loop with no external callback. `python3 audit.py last` for [independent execution](evidence/checklast.txt). `python3 next.py` collects the second set of pairs. For additional diagnostics run `python3 profile.py collect2 | grep '^\[' >evidence/more.jsonl`, `python3 profile.py census >evidence/code.jsonl` and `python3 metrics.py`.
* [Code census](evidence/code.jsonl), [additional profiles](evidence/more.jsonl), [derived cost table](evidence/costs.json). Current cumulative total 29,820 pairs in 405 configurations. `python3 audit_data.py` checks all rows, order, counts, session logs and the declared run plan.

## Round three · independent challenges

[Replay](REPLAY.md) · [sparse, negative and hot constants plus per-step allocations](evidence/outliers.txt) · [100k loop and million-step application](evidence/sustain.txt) · [C++ and real Rust indirect calls and deletion](evidence/editcheck.txt) · [direct unlink controls](evidence/unlink.txt) · [checked-base and forced specialization](evidence/special.txt) · [compile costs](evidence/build.jsonl) · [rust-analyzer](evidence/latency.txt).

The 479-cell cumulative index covers 36,516 pairs in 510 session groups. All 85 raw files are covered by `python3 audit_data.py`. The interval representation fails the middle edit screen. The explicit local occurrence candidate avoids this expansion. Full conclusions follow after cross-checking the graphs.

## Final independent assessment

The later deletion probes use matched upstream and Rust edit phases. When erasing alternate rows from a 32,768-add function, directly linked occurrences avoid the measured interval expansion. [Specialization](evidence/special.txt) retains failed attempts to reduce checked arithmetic and force inlining. A smaller source-level check count does not guarantee faster machine code. A full, semantically conformant implementation has yet to be demonstrated. Start with the one-slice gate in [DECISION.md](DECISION.md).

The final [summary](evidence/summary.json), [noise analysis](evidence/noise.json), [clock samples](data), [visual source](review.js) and [audit](audit_data.py) correspond to the same 36,516 pairs. No published doctrine, production, M7 or CI change.
