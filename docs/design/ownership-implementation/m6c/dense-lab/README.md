# Dense integration lab · research index

Starting tree [9a66f315](https://github.com/r3bb1t/llvmkit/commit/9a66f315), [accepted constraints](../architecture.md), [consumer review](../consumer-review/REVIEW.md) and [first lab](../performance-lab/README.md). Nothing here changes production or approves a port.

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
