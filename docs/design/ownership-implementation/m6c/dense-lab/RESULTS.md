# A fast publication path, and the gap to the full crate

**Recommendation. Authorize a narrow, reversible integration gate before committing to a storage rewrite.** The best tested *balance* is a 48-byte compact row with two embedded occurrences, a separate birth serial, exact local shape, bidirectional order and checked access. Keep the physical slot private. Use nonmoving pages for sustained growth, with a small first allocation. Preserve owner and incarnation at the boundary. Reject the interval-based real-crate design as a production layout.

**No measured implementation has both that cost and the complete approved behavior.** The 48-byte graph is an executable slice. The real Rust crate still costs several times LLVM. Adding the missing features to the model could consume all its margin. This is the question to settle before production rollout.

[Raw paired data](data) · [all distributions](evidence/summary.json) · [controls](evidence/controls.txt) · [real crate](evidence/actual.txt) · [design and gates](DECISION.md) · [replay](REPLAY.md). Names below are literal trial and worker keys. Ratios divide candidate time by reference time. Medians in different columns need not divide to the paired ratio.

## 1. What survived

Native, 4,096 dependent adds with x and y from parameters, same emitted function. Time per attempted add in ns. Last column includes setup through destruction. The small model has a simpler audit and printer, so **only compare its emission within this slice**. Full-life model numbers expose cost shifting.

| Trial / candidate | Reference | Ref | Candidate | Paired median [95%] | Lifetime ratio |
|---|---|---:|---:|---:|---:|
| match / original dense | LLVM | 35.52 | 6.11 | 0.16 [0.15, 0.18] | 0.15 |
| match / full directory | LLVM | 35.16 | 16.75 | 0.46 [0.43, 0.55] | 0.26 |
| confirm / stamped slots | LLVM | 35.23 | 15.05 | 0.385 [0.372, 0.410] | 0.24 |
| confirm / stamped slots | rebuilt Core | 27.27 | 14.91 | 0.503 [0.487, 0.540] | 0.25 |
| anchor / original crate | LLVM | 36.27 | 234.69 | 5.91 [5.51, 6.52] | 1.62 |
| anchor / indexed crate | LLVM | 35.43 | 135.29 | 3.74 [3.59, 3.87] | 1.11 |
| anchor / tiled crate | LLVM | 37.73 | 133.34 | 3.27 [3.00, 3.70] | 1.24 |
| nativecore / tiled crate | rebuilt Core | 29.05 | 159.21 | 4.71 [4.26, 5.23] | 1.31 |

The prior 5.24 ns was a favorable restricted result. At 15.05 ns about **35% of that throughput** remains, or 41% using this round's 6.11 ns as the reference. These are descriptive cross-run quotients. The stamped candidate also measured 12.41 ns in match and 10.69 in diff. Use 15.05 from the larger independent confirmation, with 360 pairs per LLVM reference. At Core the bounded/repeated ratios are 0.530 [0.468, 0.591] and 0.422 [0.390, 0.498]. This supports leadership on a narrow workload. The 0.5 target is unresolved for high fan-out against Core. The 0.8, parity, 1.25 and 2.0 thresholds are all below the real crate's native high-fan-out confidence interval.

The real comparison does not locate one magic threshold between 15 and 133. Its front end, arena, mutation model, payload, general registration, naming, runtime validation and verification regime differ simultaneously. These tracks bound different engineering questions. Subtracting them does not price the remaining guarantees.

## 2. Responsibility costs

In paired step runs on the same input, each arrow compares two independent executables. Use [the chart](index.html) for the corresponding bounded, repeated and CPU results. This sequence tests *marginal implementations*, including their code generation.

| Change | Baseline → candidate ns | Ratio [95%] | Interpretation |
|---|---:|---:|---|
| Restricted 72 B → compact 32 B | 4.87 → 4.21 | 0.86 [0.83, 0.87] | Also changes tag and constant representation |
| Same narrow kernel, native 64 B | 4.31 → 7.30 | 1.73 [1.64, 1.81] | Compact internal coordinates pay off |
| Add separate identity directory | 4.45 → 26.00 | 5.92 [5.40, 6.34] | Additional dependent lookups and growth |
| Add bidirectional order, 40 B | 23.88 → 13.95 | 0.60 [0.57, 0.62] | Unexpected speedup. Layout and optimizer interact |
| Add exact width, 44 B | 14.08 → 14.90 | 1.06 [1.04, 1.09] | One u32 field, not a generic tax on types |
| Enable optional folder | 15.15 → 15.36 | 1.02 [1.00, 1.05] | Empty extension hook |
| Native-width full payload | 15.31 → 17.23 | 1.12 [1.05, 1.18] | 80 B plus 8 B directory |
| Drop directory, lose reuse | 14.42 → 7.17 | 0.48 [0.45, 0.50] | Diagnostic only |
| Add 256-row pages | 16.08 → 19.73 | 1.23 [1.20, 1.26] | Directory still contiguous |
| Add 4096-row pages | 16.45 → 23.82 | 1.44 [1.41, 1.48] | Same limitation |
| Fuse pair alone, diff | 19.05 → 20.14 | 1.06 [1.03, 1.08] | Reject as an isolated speed trick |
| Fusion + prefix + stamped reuse, diff | 15.51 → 10.69 | 0.69 [0.41, 0.77] | Bundle of changes, wide interval |

Full includes the original kind of immediate registration, typed visit, edit freshness and pending-write flag from the start. There is no legitimate zero-registration control here. Owner allocation is paid at initialization. Stale checks occur on external resolution. A slot in features with a declining callback cost 15.05 ns, recording each variable assignment 23.80, attaching a generated string and source line 163.54, an i37 add 14.78, mixed field access with store/load/call 82.56 per iteration. These amounts include the operation. Neither string notes nor variable retention equals LLVM name uniquing or SSA construction. The real crate performs those separately. No independent per-guarantee nanosecond tax was established for aliasing, metadata, callbacks, freshness, general SSA or interruption.

## 3. Physical work and scalability

[Measured layouts](evidence/models.txt), [request and RSS probes](evidence/costs.json), [Callgrind](evidence/counters.jsonl), [extended probes](evidence/more.jsonl), [assembly census](evidence/code.jsonl).

| Worker | Live private B/add | Peak delta B/add | Allocations in emission | Net requested B/add |
|---|---:|---:|---:|---:|
| LLVM | 146.0 | 267.9 | see earlier heap study | — |
| Current | 618.7 | 755.9 | 200045 | 696.6 |
| Indexed | 402.4 | 507.9 | 14 | 524.1 |
| Range | 313.3 | 419.2 | 13 | 408.8 |
| Tiled | 296.9 | 404.4 | 1569 | 303.7 |
| Slim | 32.7 | 67.2 | 1 | 42.0 |
| Full | 49.4 | 81.0 | 1 | 62.9 |
| Stamped | 49.0 | 116.7 | 1 | 62.9 |
| Paged stamped | 48.9 | 118.5 | 25 | 47.2 |

100k adds, fresh workers, three samples each. Live reflects resident dirty pages, including allocator behavior. It excludes initialized memory already resident, hence a net request below 48 is possible with a first page allocated during initialization. One allocation can accompany many reallocations. Contiguous slot has 15 resizes here. The stamped oracle allocates chronological order arrays, reflected in peak. No production component should reconstruct order by sorting. Occupancy, requests and peak are different quantities. Realloc deltas and post-drop retention are preserved. OS page accounting cannot separate internal allocator fragmentation from caching.

At 262,141 → 262,144, the old dense array jumps **5.34 → 39.30 ns** in the block pairing. Two parameters and 262,141 adds still leave one slot for the return. At 262,142 the return would cross the capacity boundary. With 262,144 adds it is crossed during emission. Paging only payloads still costs 31.05 → 38.63 because the directory can grow. With 4096-row stamped pages the edges run measures 23.53 → 21.16. There is no comparable cliff in that cell. At one million, chunk measured 34.29 ns vs 45.40, paired 0.74 [0.58, 0.81], while block measured 44.06 vs 51.22, 0.86 [0.76, 0.90]. Twelve pairs per case make both coarse screens. Drop alone was 3.9–4.1 vs about 102–109 ns/add. These are deep use chains with iterative teardown, not deeply recursive type graphs. The tiled real crate is still 241.6 ns/add at 100k and 5.01× LLVM.

### Work on one admitted add

Prepare one cell, choose its incarnation, set the interrupted state, expire retained edit evidence and publish its result. For distinct definitions the 48-byte model records the opcode, exact width, birth, two list links, empty use head and two triples (definition, newer, older). In the high-fan-out steady state it reads two old heads, writes both heads, patches the older x occurrence and patches the previous tail. That is roughly **48 B of new row plus four 4 B patches** before cursor, counter and allocator traffic. The 8 B head reads are a logical minimum for this particular layout. Existing patches often hit the same hot lines. Repeated inputs require a local two-link chain. An identity proof, exact equality or owner check for every internal slot is unnecessary after admission in the tested exclusive lifetime. Removal still needs both directions and externally admitted IDs still need a live incarnation.

| Simulated event per high add, opt1 Rust | Instructions | Reads | Writes | Conditional branches | D1 read / write misses |
|---|---:|---:|---:|---:|---:|
| LLVM O3 | 628 | 154 | 114 | 71 | 1.01 / 1.25 |
| Current | 2925 | 739 | 613 | 362 | 4.45 / 15.44 |
| Indexed | 1921 | 547 | 461 | 255 | 0.67 / 7.07 |
| Tiled | 2421 | 1061 | 935 | 753 | 8.31 / 12.17 |
| Full | 341 | 99 | 66 | 80 | 0.39 / 1.19 |
| Slot | 264 | 71 | 65 | 55 | 0.39 / 1.13 |
| Chunk | 331 | 68 | 52 | 42 | 0.006 / 0.752 |

The tile's page initialization, repeated directory access and generation of cold payloads deserve scrutiny. A reduction in live bytes coexists with more executed work. A 64-byte line holds two 32 B headers or 4/3 stamped rows on average. A 48 B sequential scan touches roughly 0.75 new lines per row. A 4096-row page holds 192 KiB of payload. At 100k, 48-byte rows need about 4.8 MB and at one million 48 MB, exceeding the guest-reported 32 MiB L3. These footprints are compatible with working-set pressure. The simulation cannot establish TLB misses, DRAM traffic, hardware prefetch behavior, true branch prediction, instruction-level parallelism or why a particular order layout won. No PMU or bandwidth claim. The older split-head SoA and Cranelift PrimaryMap controls remain [documented](../performance-lab/MODELS.md). Repeating the latter gave 0.92× dense at high and 1.01× at bounded. This compares only entity storage.

## 4. Where the architectural gap remains

* **Identity and safety.** The slot variant keeps a birth serial on each row. Handles are authenticated with function owner, physical index and serial. A freed row can precede a still-live row physically. Explicit order and logical age remain distinct. [Controls](evidence/reuse.txt) reject a cycle and stale handles after reuse. [Promotion](evidence/widen.txt) copies the only live owner at an exclusive transition, staging the wider representation before committing. An injected refusal leaves the narrow graph usable. This probe handles default folding, cold annotations, assigned state, constants, retired slots, continued emission and exact reference links. It tests a manual transition between visits. A transparent transition inside a live loan with arbitrary callback state and truly exhausted serials remains unproved.
* **Reverse users.** Range works beautifully on consecutive users until an edit cuts a run. At 32,768 independent users one middle erase measured 1.379 ms in tile vs 4.49 µs in the release reference, paired 358.77 [161.69, 400.01]. Indexed was 16.32 µs in a separate pairing. The interval must expand both input lists. Stamped direct unlink at native measured 2.79 vs 7.21 µs. Single edits include timer and cold-cache latency. More robustly, alternating deletion cost 13.63 vs 35.81 ns per erase, 0.38 [0.36, 0.47]. Real-crate tile was 21.91× at release and indexed 14.95×. Only the model has O(1) neighbor repair without interval expansion. Change plus retirement churn in diff cost 29.42 vs 39.34 ns with slot vs full. This does not cover arbitrary motion, externally ordered use lists, metadata salvage or all RAUW effects.
* **Inspections.** At 4096 instructions real release tile took 18.74 vs 3.02 ns per instruction, reverse traversal 17.51 vs 2.85, classified operand snapshots 112.47 vs 3.87. The last is per add, including both roles. Existing short snapshots already inline three entries. Materialization and operand resolution still cost work. A closed internal borrowed visitor brought 146.82 → 42.73 in a separate comparison. Scalar Add's typed fixed projection plus fallback for the return brought 128.79 → 19.93, 0.16 [0.15, 0.18]. Callgrind counts for the original crate's snapshot/fixed comparison were 857 → 219 instructions per add. The sinks differ in exactly which descriptors are materialized. Keep snapshots when ownership or callback reentrancy needs them. Never expose a mutable operand-cell borrow.
* **Folding.** Treat prefix indexing as distribution-sensitive. Positive consecutive sums cost 20.84 vs 161.55 ns in match. The additional sparse/tiny/negative tests produced 0.97 [0.91, 1.07], 0.19 [0.17, 0.20] and 0.73 [0.68, 0.87] relative to LLVM. The plain two-map control took 1.62, 0.93 and 1.12×. Near constants use the dense prefix with zero as a private empty entry because params occupy 0 and 1. Far constants retain a sparse map. The bits occupy the inactive input fields on constant rows. Full APInt, FP, vectors, poison and context-wide uniquing remain missing. The real native tiled versus indexed fold ratio was 0.956 [0.88, 1.09].
* **Frontends.** Tiled native versus LLVM, at 512 iterations unless noted, gave FP 2.31×, compare 4.13×, casts 2.70×, memory 2.79×, aggregate 2.66×, nested GEP 7.21×, call 8.17×, switch 2.48× and CFG including PHIs 3.51× at 64. Typed indirect calls cost 16.04× at release, 4,096 calls. No optimized indirect parity claim. Construction before transformation was 5.08×, then 564 vs 26 ns per edit in finish. Actual symbol naming is 1.66× at 4096. Tiled repeated operands lost against indexed, 1.13 [0.91, 1.37]. Distinct user multiplicity matters.
* **Verification.** High native tile at 4096 spent 219.5 vs 73.8 ns/add verifying and 294 vs 363 printing. Indexed verification was 155.6. CFG verification alone was 2189 vs 257 ns/iteration. Whole-life ratios can flatter a slow constructor through faster formatting and teardown. Keep all phases visible. The example verifies in finish. No proposal to skip verification.
* **Analysis and state.** The actual instruction-count analysis with cached read, preservation or invalidation took 101, 135 or 700 ns/query in tile, paired against current 1.02, 0.99 or 0.98. All intervals cross 1. Execution counts are asserted. This is a cache probe, not general analysis or an upstream pass benchmark. Across 16 interleaved bodies slot took 32.04 vs 48.81 ns/add and tile 334.91 vs 43.60. Resuming every operation took 36.8 vs 49.11 in the model and 203.41 vs 43.50 in tile. Models use separate function owners and omit a general module publisher.
* **Seven-step regression.** The prior screen failed on an upper confidence bound, not a demonstrated systematic slowdown. The exact executable replay gave 1.02× and lifetime upper 1.033. The regenerated indexed seven-step replay gave lifetime upper 1.024. In contrast tile failed this screen with lifetime interval [1.034, 1.097] and emit 1.08 [1.05, 1.11]. These seven visits create nine instructions. Two moves allocate without publishing any instruction. The first conditional accounts for 38 allocation requests in production and 33 in indexed. The subsequent backedge, SSA state and final verification dominate what little emission can save. Indexed reduces total step allocations from 84 to 78, tile uses 82 warm. This is evidence against an allocation-count-only diagnosis. It does not isolate a unique cause of the historical 2% shift. At 10k loop steps tile took 1746 vs 1673 ns/step. At 100k straight steps its ratio was 1.07 [0.94, 1.10]. The [stress logs](evidence/sustain.txt) include an actual 100k loop with 100,002 instructions and one million linear steps with one instruction after folding. The two bodies match and verify. Do not equate guest steps and emitted instructions.

## 5. Compilation and code shape

See [builds](evidence/build.jsonl), [link](evidence/link.txt), [code](evidence/code.jsonl), [LSP](evidence/latency.txt), [profile variants](evidence/alternatives.jsonl) and [specialization](evidence/special.txt). First production / tile seconds were 65.6 / 69.2 checking, 76.4 / 93.3 building the first release binary after check, 0.047 / 0.081 no-op, 2.92 / 4.84 downstream initial, 0.39 / 0.55 unchanged, 1.18 / 1.85 edited. First binary build peak child RSS was about 1.68 GiB in both. The compiler-driver linker subprocess took 0.31 / 0.25 s. Quiescence took 12.55 / 16.15 s. Twelve warm-query medians were 1.64 / 0.79 ms for int_add hover, 0.41 / 0.62 for definition and 7.57 / 10.70 for add_use references. These are isolated samples, sensitive to cache state, contention and order. The first metadata windows overlapped other diagnostic processes. Do not ascribe the difference to the patch.

Native text grew only 4,089,713 → 4,092,057 bytes. Defined text symbols 1367 → 1381 are a post-link proxy, not a direct compiler monomorphization count. Slot's out-of-line emit symbol was 1,036 bytes / 254 static instructions, chunk 1,433 / 336. Forcing emit inline with a consolidated checked base grew whole text from 370,948 to 371,788 and took 2.17× vs slot at high. The checked base alone took 1.11×. Full's checked build cost 1.01× and slot's 1.16×. There is no justification to turn checks off. ThinLTO vs fat was 0.99 [0.97, 1.03] on full. Outlining alone was 0.98 [0.94, 1.03]. PGO on full gave 0.72 [0.67, 0.78] on high and 0.79 on held-out repeat. Training, profile use and ThinLTO builds took 11.4, 9.6 and 7.5 s respectively. Reassess with application training before adopting PGO.

## 6. Noise and falsifiability

No rows excluded. The confirmation against packaged LLVM had session medians 0.377–0.403. CPU placements gave 0.396 and 0.380. The two execution directions gave 0.442 and 0.358 and their balanced cycle estimate 0.386. The p99 pair reached 1.88. Core placement medians were 0.540 and 0.490, its cycle estimate 0.505. Large order effects survive affinity. The intervals estimate this experiment's median, not a production latency guarantee or a host-independent constant. Full raw percentile and per-session arrays are in the summary. No causal inference about other tenants from one missed deadline.
