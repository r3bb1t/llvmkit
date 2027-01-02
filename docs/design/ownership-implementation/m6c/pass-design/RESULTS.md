# Results · admission, repeated passes and maintenance

[Proposed contract](DESIGN.md) · [Raw clocks](data) · [Every interval](evidence/summary.json) · [Interactive comparison](index.html) · [Method](REPLAY.md) · [Sources](SOURCES.md)

**Decision.** Integrate operation-level evidence and effect publication at the same time as replacing storage. A fast instruction row under the current verifier schedule still pays for repeated unrelated functions. Keep the independent verifier and existing public D8 entry and exit contracts during migration. Do not copy the prototype’s token restoration hook into production.

## 1. Where the quadratic term went

The [earlier measurements](../pass-lab/evidence/walks.jsonl) isolated the cause. The pass adaptor processes functions in order. Each mutation can discard current verification, the next boundary requires it and a walk checks the entire module. For the two changing members here this produced `N × (2N − 1)` function visits. At 64 functions, roughly 93% of **instrumented action time on that shape** went to verification. It is not a property of all transformations or all workloads.

The [operation experiment](bridge.py) starts from the [combined prior copy](../pass-lab/overlay.py), including its dominance and DCE changes. Inside this closed harness only, capture current authority and operation premises at instruction admission. On successful complete publication carry them through use-free add/sub/mul erasure or replacement by an admitted integer constant in a restricted set of positions. Keep the ordinary coherence gate and existing verify-for-pass check including shared constant state. Leave unsupported effects on the original path. No inference from pass reports. The driver accepts **only the generated grammar by experimental convention**. Its whitespace screen is a diagnostic tripwire, emphatically insufficient to secure arbitrary input. The output is deliberately unverified again to force an independent audit.

| Functions | Prior full walks / visits inside | Current wall | Operation copy | Copy / current [95%] | All phases ratio |
|---:|---:|---:|---:|---:|---:|
| 4 | 7 / 28 | 92.2 µs | 44.3 µs | .469 [.416, .526] | .745 |
| 16 | 31 / 496 | 1.244 ms | .176 ms | .147 [.131, .159] | .358 |
| 64 | 127 / 8,128 | 19.053 ms | .685 ms | .0367 [.0328, .0436] | .108 |
| 128 | formula predicts 255 / 32,640 | 83.288 ms | 1.717 ms | .0217 [.0191, .0237] | .060 |

The first three sizes have separate prior visit counters. The new counter runs measured **zero** internal walks and visits for the covered cases at 1, 4, 16 and 64. At 64 straight-line functions the 320 covered edits were 256 erasures and 64 replacements. The static typed pipeline time ratio to current was .0394. Shared calls plus a loaded global ran at .0349, diamonds with PHIs at .0162. Those fixtures **contain** shared relationships. Only eligible arithmetic changes take the fast route. See [exact counts, digests and execution](evidence/bridge.txt). Replacing a foldable add with an uncovered XOR at 64 gave 64 full walks and 4,096 visits. Rejection of the exemption worked. The general quadratic hazard remains wherever comparable effects are uncovered.

The more useful ablation is against the prior independent-functions-only verifier. At 64 that copy took .915 ms vs .686 ms paired here, ratio .746 [.663, .800]. At 512 the ratio was .848 [.716, .953]. Going from global to per-function discharges most of the redundant work on this shape. Carrying verification through supported operations bought a further measurable improvement. This is not a comparison of verifier algorithms in isolation. The two closed workers have different screening and proof machinery.

## 2. LLVM still wins the general pipeline

Each pair uses equivalent initial IR and the same pass order on the supported cases. LLVMKit's passes have narrower semantic coverage. We compare outputs and the work requested, not all code paths of LLVM. The first four comparisons include the operation worker’s harness-only syntax screen inside the action, which biases that side against it. The later series driver places it before the first timestamp. Both sets are retained, including the adverse outcomes.

| Comparison, right side is the experimental copy | Right / LLVM action [95%] | All phases |
|---|---:|---:|
| Straight 64, screen included | 4.64 [4.20, 5.49] | 2.20 |
| Straight 64, rebuilt native Core, screen included | 5.00 [4.27, 5.83] | 2.25 |
| Straight 64, screen outside | 3.87 [2.75, 4.28] | 1.94 |
| Straight 512, screen outside | 7.40 [6.58, 8.57] | 3.03 |
| Calls and global 64, screen outside | 4.03 [3.38, 4.46] | 1.90 |
| Diamond PHIs 64, screen outside | 4.04 [3.25, 5.55] | 2.33 |
| Eight rounds, straight 64 | 4.72 [3.86, 5.23] | 2.36 |
| Eight rounds with dominance requests around each pair, diamonds 64 | 4.57 [3.53, 5.26] | 2.63 |

A narrow exemption does not cure all scaling. Resolve the residual work before claiming parity. GCC drivers use O3, native and LTO. Stock LLVM libraries are prebuilt. The Core rebuild optimizes only the relevant Core component, not all LLVM analyses. Native Rust uses opt-level 3, fat LTO, one codegen unit and native CPU. The repository release probes and Callgrind are diagnostic rather than native latency estimates.

### Where work remains

* [Action allocations](evidence/heap.jsonl) for 64 straight functions fell from 310,345 allocations and 24,685,084 requested bytes to 5,386 and 607,880. The previous combined worker still requested 25,177,628 bytes across 350,921 allocations. The three diagnostics for each reproduced these counts. Production and the operation copy both had median RSS close to 9 MiB just after action. Allocator traffic fell much more than process footprint. No symmetric C++ allocation interposer, so no heap leadership claim.
* [Callgrind](evidence/events.jsonl) measured 15.78 M guest instructions for the current 16-function action, 16.22 M for combined, 2.11 M for operation checks and .267 M for LLVM. Diamond results were 44.44 M, 38.00 M, 2.61 M and .320 M respectively. These include the diagnostic screening cost where present. Cache simulation is not measured silicon behavior.
* [Exclusive events](evidence/self.jsonl) grew from 132k to 167k per straight-line function between 16 and 512 on the operation worker. LLVM stayed near 16.7–16.8k. At 512 generic vector collection and hash table retain accounted for 12.6% and 8.5% of Rust’s guest instructions. Whitespace iteration alone took another 6.4%. These symbols have multiple callers. Only a source intervention can support stronger attribution.

### A second scaling problem inside analysis invalidation

Even after removing the verifier term, `FunctionAnalysisManager::invalidate_after_edit` in pass_manager/analysis_manager.rs retains entries across the entire result map, then searches it again to collect analyses belonging to just the edited function. If each function caches a tree, a full sweep can revisit unrelated results quadratically. That is a different mechanism from **rebuilding** the tree.

[Second isolated source change](bucket.py) keeps the existing key, owner admission, shared-state comparison, invalidator, dependency protocol and update decisions. It exploits the invariant that every installed result belongs to a registered provider. Registration changes already clear the cache. For a larger result map, look up each registered provider directly for the affected function and owner. For a small map or unavailable scratch reservation, use the original exact algorithm. This bounds enumeration by registered providers in this workload. That count can itself grow. A proper per-function index is preferable in a large extensible system. No alternate graph or parallel answer store was introduced.

| Straight functions | Scan | Lookup | Paired lookup / scan [95%] | Lookup / LLVM in separate pairs |
|---:|---:|---:|---:|---:|
| 16 | 155 µs | 154 µs | 1.037 [.890, 1.137] | 3.68 |
| 64 | .703 ms | .713 ms | .956 [.864, 1.100] | 4.53 |
| 128 | 1.333 ms | 1.270 ms | .943 [.897, .988] | 4.28 |
| 512 | 8.739 ms | 7.250 ms | .824 [.753, .957] | 5.47 |
| 1,024 | 22.222 ms | 15.378 ms | .682 [.666, .730] | 5.64 [5.32, 6.10] |

At 1,024 the all-phase ratios were .866 against scan and 2.71 against LLVM. At 512 the 8-round action ratio to scan was .848. Results support direct per-function indexing. Small workloads have no clear gain. The separate [callback and oracle tests](evidence/bucket.txt) for both builds at 64 compare accepted outputs, every calculation count by analysis, and complete verifier counts. The eight-round dominance requests still compute 127 times for 64 functions. This experiment shortens lookup without solving over-invalidation. It does not prove a specific fraction of the profiles belongs to these loops.

**Limit.** Changing iteration over an unordered result map to iteration over an unordered provider map can change incidental callback order. The closed worker has only the tested built-ins and no timing callbacks. The controls compare callback multisets. A public scheduler must retain any contractually observable order and define downstream callback/reentrancy rules. Do not copy this lookup shortcut unchanged. Use owner-held buckets with stable registered analysis identity, deterministic scheduling where required and lazy answer creation.

## 3. Keep the right answer, at the right granularity

The [repeated driver](repeat.py) moves fixture screening out of action. On 16 functions the real analysis callback announced 16 dominance builds in one round and **31** across eight. LLVM announced 16 in both. The eight-round run had no extra intermediate verifier visits on supported arithmetic. InstSimplify itself requests a tree. The current manager compares analysis revisions containing shared state. While it can refresh instruction maps for the current function on CFG preservation, editing later functions leaves earlier results with old revisions. The last function stays current. That accounts for the extra 15. An instrumentation callback counts provider acquisition, not hidden map refreshes. [Logs](evidence/series.txt)

[Block-only retention](block.rs) is a controlled comparison with forced reacquisition, **not** a claim that current LLVMKit rebuilds 576 times. Prime every tree, run real InstSimplify/DCE over admitted bodies, then query every ordered block pair. In the retained arm only block answers are accessible from the old snapshot. No CFG changes, reordering or block retirement are possible through those workers. Fresh recomputation checks every answer on each diagnostic step. Both arms re-admit through D8 at each step and independently audit at the end. [Counters and differential checks](evidence/block.txt)

| 64 functions × 8 rounds | Always rebuild | Retain block answers | Paired ratio [95%] | All phases |
|---|---:|---:|---:|---:|
| Straight | 2.56 ms | 1.95 ms | .801 [.707, .877] | .848 |
| Calls and global | 2.58 ms | 2.18 ms | .821 [.743, .902] | .911 |
| Diamond PHIs | 6.06 ms | 4.18 ms | .716 [.638, .760] | .780 |

Each comparison cut the driver’s explicit tree builds from 576 to 64. It does not remove any internal pass demand. Do not sum the savings with the earlier timings. One round with shared state had an interval crossing parity. Block topology and position evidence must be separately governed even when they share storage.

## 4. A real incremental transfer on stamped rows

Eight independent typed chains, two i64 formals each. A byte per add records the **set of transitively referenced formals**, independently of algebraic cancellation or influence at execution. Each step changes the second operand of one sum to a different parameter and asks about every function. It edits real use lists. Prior position order stays fixed. Dense coordinates are private for this epoch. The Rust [stamped model](flow.rs) uses a classified borrowed pair and checked replacement. The [LLVM version](flow.cpp) uses native instructions, an ordered side vector and the same recurrence. Both can exploit the known single-successor dataflow chain. An independent Rust rescan uses both actual operands. Tests also check the formal use counts, chains, statuses, digest and exact visits on both hosts. [Controls](evidence/flow.txt)

| 4,096 sums per function, 31 edits and 248 queries | Rescan / edit | Maintained / edit | Paired update / rescan | Stamped / same LLVM update [95%] |
|---|---:|---:|---:|---:|
| Last sum changes | 3.65 µs | 40 ns | .0104 | .470 [.385, .938] |
| No change to dependent answer | 3.62 µs | 38 ns | .0106 | .474 [.342, .832] |
| All answers change | 3.59 µs | 6.11 µs | 1.443 | .335 [.228, .483] |

One row vs 4,096 in the first two cases. All 4,096 must change in the third. Testing equality at every row lost materially. [Second experiment](flow.py) stopped looking for equality after 16 changes but still recomputed the entire remaining suffix. Against per-row testing it ran at .840 [.727, .859] on the full cascade. Against direct rescan it still took 1.240 [1.074, 1.319]. Early termination costs about 6–14% extra with the hybrid on the two short cases in these separate pairs. The update benefit shrank or vanished when initialization, graph creation and full independent audits dominated. At the last sum the update/rescan life ratio was 1.104. Do not mandate incremental updates for every analysis.

**The result reverses on smaller inputs.** At 32 sums the stamped model took 2.03× LLVM's early-stop time [1.94, 2.09] and 1.93× its last-sum time [1.83, 1.96]. At 512 the corresponding ratios were 1.90 and 1.52. Physical locality at size, differing query and admission overheads, and the short action interval are candidates, not an isolated explanation. The sensitivity is a reason to require size sweeps.

This demonstrates a possible **specific** win over an equally maintained LLVM graph. It does not isolate a language advantage. LLVM maintains a separate instruction vector in the driver. Rust has dense order and a deliberately smaller operation set. The eight functions are separate private owners, no variable arity, shared mutable module or general cyclic dataflow. No complete optimizer win has been demonstrated.

## 5. Safety and developer experience

* [Actual downstream adapter](lifter.rs) uses the real example with three initial steps, worker transfer and four resumed steps, nine resulting instructions, production verification and analysis, then separately a dynamic parse and verified pass route. The [four executions](evidence/lifter.txt) return 15 and the dynamic and ordinary optimized IR agree. It is a seven-step regression, not evidence about the performance of a complete binary lifter.
* [Separate program](consumer.rs) interleaves three functions, passes a persistent call result to a later loan, folds 1 + −1, rewrites repeated occurrences, simplifies a repeated-destination branch and PHI, runs function-major static and dynamic lists, changes a global, surveys a caller → callee → initializer chain and builds a new owner. A second query tracks only CFG state. A third intentionally depends on the entire module. A query during another incomplete function never confers whole-module validity. The 35-reader test changes shared initializer state 17 times. Each query recomputes 17 times despite twice as many reads.
* [Shared dependency](oracle.rs) puts two global blockaddress initializer references on a PHI block. After moving just one reference neither endpoint can be deleted. Retarget the other and only the old block becomes removable. Repeated incoming uses are rewritten together. The independent graph audit detects a deliberately lost pin. LLVM rejects textual IR with a stale block label. The three valid forms return 9.
* [Results](evidence/controls.txt) include debug and optimized tests with overflow checks enabled, 10 compiler refusals and a positive control. Eight different integer seeds across four IR states produce 32 independently assembled, verified, execution-checked outputs, including extreme i64 inputs. Execution observes the low eight exit bits. The original, transformed and rebuilt bodies have independently specified expectations. The oracle checks use membership and multiplicity. External verify-uselistorder exercises serialized IR, not Rust's private use order. Neither alone proves exact edit-order preservation for all production use lists.
* External callbacks may return errors or unwind after a coherent committed prefix. A separately injected private fault poisons observation, targeting and cached reads. Forgotten block authority cannot seal a block. Expired and foreign reuse, changed-then-restored target, late replacement, exhausted clock, forged order and lost registrations have negative controls. Restricted edits intentionally keep retired slots as tombstones. Slot reuse, generational exhaustion fallback and recovery to a fully usable owner remain integration obligations.
* [rust-analyzer 1.96](evidence/editor.txt) inferred `Int`, `Query<i64>`, `Left` and `Local<'_>`. The local editor offered replace_left, simplify and dce, while simplify_cfg appeared on the wider editor. Module changes are unavailable from either. Go-to-definition for run and replace_left and references for simplify resolved. The first in-tree probe also saw a private method because the same file was included in a unit test. The recorded session uses a genuinely separate Cargo root.

The Rust editor is an executable design test, not a production replacement. It preserves one representation within that subset, no universal value, no unsafe Rust and no hidden TLS. It approximates the proposed editor without implementing all sealed production capability boundaries. It uses coarse body dependencies, non-reused identities, checked refusals and a conservative quarantine for faults during publication. Some private fallible allocation/registration steps occur after marking pending. The recommended production kernel must prepare them first. There is no complete panic-freedom proof, general pass scheduler, shared LLVM constant graph, arbitrary custom analysis soundness, broad CFG repair, MemorySSA maintenance or verified general LLVM transformation theorem here. The full D1–D18 acceptance criteria remain mandatory.

## 6. Uncertainty

7,188 paired measurements across 151 cells and 84 fresh process pairs. Each cell has six sessions. Steal median 23.8% with 5th–95th percentiles 14.9–42.3%. No trimming. The per-trial summary includes CPU placement, order, thread time, process variability and 95% resampled intervals. On the main 64-function comparison wall and thread ratios both rounded to .0367. On the 1,024-function lookup ablation they were .6822 and .6823. A guest can charge both clocks unusually. Small differences and close ratios need dedicated-host replication. Ratios are medians of within-pair quotients, so dividing two displayed medians can give a different number. Separate trials must never be treated as one continuous speedup chain. The series and lookup studies have 24–48 pairs per cell and target substantial differences. The short dataflow cases have up to 84 pairs per cell.

**Open evidence.** The next integration gate is an instrumentation-free, general writer with exhaustive affected-rule coverage on real mixed inputs, independent verification and targeted failure injection. Evaluate both supported and unknown effects, many analyses, shared symbol churn, order-sensitive dependencies, pathological graphs, rare instructions, real external workloads and cache-empty overhead. The experiments do not establish that the remaining gap is a cost of safety, that per-function reuse beats LLVM's own preservation when equally applied, or that optimized native wall times generalize to dedicated hardware.
