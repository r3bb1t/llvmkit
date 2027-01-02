# Pass performance and storage decision

**Recommendation.** Keep the 48-byte stamped instruction as the leading common-case candidate. Keep physical order private. Change how readers traverse pages, how analyses address data, and how the pass driver proves its input is current **before committing to a storage ABI**. None of the measurements establishes general pass or memory leadership. The clearest opportunity is to eliminate repeated computation that the graph owner can prove unnecessary.

[Interactive review](index.html) · [PDF](summary.pdf) · [Reproduction and raw schema](REPLAY.md) · [Sources](UPSTREAM.md) · [All estimates](evidence/summary.json)

## Read the numbers

26,688 pairs, 481 cells, 216 independent process pairs. Each timed cell has six sessions. Lower time ratios favor the second worker. Ratios are medians of paired observations. Brackets give hierarchical 95% bootstrap intervals. Guest steal p05 / median / p95 was **12.74 / 23.14 / 43.02%**. The slow tail stays in the data. Use the paired thread CPU, order, session and placement diagnostics before treating small gaps as engineering priorities. A pair of standalone medians need not divide to the paired estimate. Results are exploratory across many hypotheses.

* **Current** runs actual production pass APIs. **Combined** runs the same source with an alternative dominator algorithm and DCE scratch in a disposable copy. **Local check** additionally changes exit verification on one closed program family. These three can be compared on that corpus. No source was changed in the subject checkout.
* **Reader, maintenance and update models** test achievable costs on narrower contracts. They cannot establish production performance. A restricted computation can answer the same question on the fixture while providing much less generality.
* The baseline measures the action after input verification and manager setup, including required per-pass checks. A separate lifetime spans input processing through explicit destruction. One process pair handles many inputs but managers and graphs are new each time. Stock LLVM libraries are optimized release builds. Native adds GCC native LTO for the driver. Six comparisons additionally rebuild genuine LLVMCore with native LTO and RTTI. Analysis, ScalarOpts, Passes and other libraries remain packaged. Rust release uses the repository's opt-level 1, native uses opt-level 3, fat LTO, one codegen unit. There is no claim of matched whole-program LTO.

## 1 · What is competitive today?

Wall ratios to 22.1.4 on identical textual inputs. Native action, except the release column. Lifetime is native.

| Case and size | Release | Native [95%] | Lifetime |
|---|---:|---:|---:|
| Module no-op, 32 functions | 1.05 | 0.60 [0.51, 0.81] | 1.26 |
| Function no-op, 32 functions | 1.59 | 0.89 [0.64, 1.03] | 1.17 |
| Compiler output, simplify then DCE | 1.48 | 1.17 [1.05, 1.36] | 1.12 |
| Dead chain, 128 | 7.98 | 5.02 [4.79, 5.34] | 1.84 |
| Fold seed plus dead and live code, 128 | 6.18 | 5.32 [4.80, 6.34] | 1.94 |
| Dominance, 512 forward edges | 135.71 | 87.47 [67.39, 93.97] | 12.36 |
| Two mutating passes, 16 functions | 32.14 | 22.49 [18.48, 29.82] | 4.50 |

Cheap callbacks and no-ops can compete. The compiler-generated shift/XOR function is a **low-change** case. The combined overlay scored 1.14 [1.02, 1.21] on that fixture. Do not extrapolate to arbitrary Rust input. The first attempted intrinsic-heavy compiler module was refused by the production parser. The successful compiler fixture was unedited. One module still differed textually in attributes and declaration order. Normalizing attribute-group references and sorting declarations and definitions produced identical function records. See [audit](evidence/audit.txt) and [additional controls](evidence/probes.txt).

Rebuilding Core leaves the main conclusion intact. Current native / native Core measured 29.59× for 128-edge dominance, 4.94× for dead-chain DCE, 4.96× for the mixed pipeline and 22.98× for a warm tree lookup. The no-op adapter measured 0.87×. Prefer these comparisons over speculation about the driver compiler.

### Inventory and limits of equivalence

| Area at 1c80ea14 | Actual test or limit |
|---|---|
| Forward dominators, instruction and edge dominance, FunctionCfg, forward IDF | Chain, backedge, nested loop, switch DAG and diamond tests. LLVM uses its generic dominator implementation. Algorithms and materialized state differ. IDF and edge repair have integration controls. No comparable shipped post-dominator or general LoopInfo pass was found. Exercising loops does not benchmark loop discovery. |
| Basic AA, evaluator, locations, GlobalsModRef, call graph, assumptions and library info | Pairwise nonalias answers for distinct allocations. LLVM's default AA pipeline and the explicit Rust basic-AA evaluator differ in setup and queries. No blanket AA timing, no interprocedural speed claim. |
| MemorySSA, clobber and redundant load machinery | Build, warm, expire, verify, checked load clobbers and repair tests on the supported subset. MemorySSA depends on AA and dominance. LLVM's walker and maintenance scope are broader. |
| DemandedBits, known bits, value tracking, folding, vector and FP helpers | Compare demanded and known-zero masks on admitted scalar operands. No full vector, poison or FP transfer-function coverage. The historical foreign-owner finding OWN-1 remains open. |
| DCE, InstSimplify, redundant loads, debugify, promotion helpers | Real DCE and simplification, including constant propagation along chains. Redundant-load proofs and stale targets tested. Current promotion helpers cover eligibility and PHI placement. No claim for general mem2reg, SCCP, InstCombine, SimplifyCFG or block merging. The x + 0 screen exposed differing simplification coverage. |
| Function and module managers, typed tuples, dynamic parsed pipelines, adapters, instrumentation, preservation, error recovery | Measure no-op, eight members, nested, instrumented, required dominance, changes, cache reuse, stale edit and recovery. No complete optimizer-level, CGSCC or loop pass stack comparison. |

Paths and upstream equivalents are indexed in [UPSTREAM](UPSTREAM.md). Direct comparisons always concern a **specified output on a fixture**. For example, LLVM traverses intrinsic CFG links while Rust builds a FunctionCfg snapshot. LLVM resolving an instruction in the traversal takes its address. Rust also proves owner and liveness. The difference is an engineering budget, never a lower bound imposed by Rust.

## 2 · The large-module cliff

Each function in many has eight instructions at entry and four after simplification and DCE. The module adapter runs the two members in function order. Changing one body makes the next ordinary pass verify the module again. See `pass_manager.rs` at 817 and 1230, `module.rs::verify_for_pass` and `verifier.rs::run`. Each walk visits all functions and rebuilds per-function structures. The final explicit output verification is timed separately.

| N | Full walks inside pipeline | Function visits | DT builds | Instruction refreshes |
|---:|---:|---:|---:|---:|
| 4 | 7 | 28 | 32 | 12 |
| 16 | 31 | 496 | 512 | 48 |
| 64 | 127 | 8,128 | 8,192 | 192 |

These are measured [counters](evidence/walks.jsonl). Here the visits are N(2N−1). At 64 the verifier accounted for about 93% of instrumented elapsed time. The no-op pipelines did zero such walks. On 256 functions current requested **390 MB** across **4.93 million** allocations during the action, yet only 286 KB net remained. The combined overlay requested **398 MB**. Faster dominance on a chain cannot fix the number of times a tiny CFG gets reconstructed.

At 128 functions current took 77.3 ms vs 0.295 ms, paired 266×. At 512 the **combined** copy took 1.68 s vs 2.61 ms, 662× [548, 897], lifetime 95×. These cells have limited repetitions. The independently counted visits and simulated instruction events explain the scaling even in this guest.

### Controlled repair

[window.py](window.py) hardwires exact generated bytes and the two pipelines. Only these independent, single-block, integer bodies are admitted. There are no calls, globals, block addresses, shared metadata or externally selected callbacks. The two transformations change only the visited body and reference immutable scalar constants. Run the existing independent verifier on that function immediately after a dirty member. Still do full input and explicit full output verification. This extra last local check is included. All compared output bodies matched through 512 functions, including the static route. The experiment is **not a generally sound module verifier**. Its special closure argument lives in the driver. Never reuse this overlay as a general library.

| Independently rerun pair | Left | Right | Right / left [95%] |
|---|---:|---:|---:|
| Combined → local, 64 | 21.63 ms | 1.18 ms | 0.0528 [0.0447, 0.0613] |
| Combined → local, 128 | 91.58 ms | 2.88 ms | 0.0253 [0.0245, 0.0344] |
| LLVM → local, 64 | 159 µs | 975 µs | 5.67 [5.34, 6.42] |
| LLVM → local, 512 | 1.35 ms | 10.61 ms | 8.01 [6.59, 9.41] |
| LLVM → local, 1,024 | 2.81 ms | 27.86 ms | 9.81 [6.91, 10.58] |

The independent-build repeat is labeled quiet. The original, overlapping a diagnostic build on other CPUs, remains in the data. The local treatment also improved lifetime at 128 functions to 0.072× combined. The remaining 8–10× gap at large N defeats a claim of parity. Avoid multiplying results from independently paired runs.

**Production requirement.** The verifier owns its proof and dependencies separately from analysis caches and the pass's preservation report. Record affected domains during structural publication. Invalidate before any observable edit. Rerun the affected independent checks before a consumer can rely on them. A body-only capability can restrict the affected region only if its effects are closed over use lists, shared constants, declarations, CFG edges, metadata and global constraints. For example, eliminating a use of a global can change a module-level predicate, and changing a callee attribute can affect unrelated callers. Revisit all dependents or require a full walk on uncertainty. Retain the full-module differential oracle. An interrupted or unclassified edit cannot mint a current verdict.

## 3 · Dominance and analysis cost

Current `dominators.rs::compute_block_dominance` builds a reachable set, initializes sets per block and repeatedly clones and intersects predecessor sets. A chain stores Θ(N²) ancestor memberships. [rpo.rs](rpo.rs) instead computes immediate parents by iterative reverse-postorder intersection and uses iteratively numbered tree intervals. It keeps existing instruction and PHI edge data. Parent traversal replaces unordered set iteration internally. Interval containment has constant-time query work after map lookups. Convergence work can still grow on irreducible graphs.

* 512-edge native, combined/current 0.100 [0.086, 0.132]. In a separately paired comparison combined still costs 9.34× LLVM. Dense switch DAG at 32, current 13.83× and combined 4.34×. Nested-loop dominance at 128 arithmetic operations costs current 19.40×. A 16,384-edge chain in combined still takes 60.35 ms vs 1.67 ms. The production set algorithm was not run at that size.
* Cold 1,024-edge tree, requested bytes 35,666,972 → 963,336. Net region bytes 8,211,152 → 279,172. Median process high-water KiB 36,696 → 10,396 vs LLVM 16,860. This includes runtime and executable pages. It cannot prove the graph alone is smaller than LLVM. No comparable per-request C++ counter in this study.
* At 128 edges, simulated instructions 3.28 M → 0.92 M vs 0.126 M. Keep one local numbering over the admitted immutable function for CFG, DFS, IDF, instruction positions and other analyses. Dense tables can remove remaining hash traffic. Retain exact edge multiplicity and identities. Benchmark an iterative Semi-NCA alternative before choosing a general algorithm. Independent [vertex-removal oracle](oracle.rs) covered 509,361 ordered pairs on 800 graphs including unreachable nodes.

| Native analysis case | Current / LLVM | Reason to investigate |
|---|---:|---|
| CFG both directions, 32 diamonds | 21.95 | Rust materializes a CFG. LLVM iterates existing edges. |
| Reachability / PHI edges, 32 | 9.47 / 9.95 | Snapshot, visited set, borrow and projection costs. |
| AA, 32 pointers | 4.67 | 256-pointer diagnostic recorded 65,292 allocations. Pairwise work alone is 32,640 queries. |
| MemorySSA build / verify pipeline, 64 rounds | 1.80 / 2.43 | Cold construction includes dependencies. LLVM and Rust differ in supported effects. |
| Known-zero / demand, 256 independent masks | 11.85 / 2.06 | Most results unused. The second fixture is crucial. |
| Known-zero / demand, 256 live XOR-and-mask rounds | 5.42 / 18.40 | 5,143 / 38,913 Rust allocations, respectively. All 257 masks independently checked. |

The initial demand digest canceled to zero for repeated all-ones answers. [Per-result checks](answers.py) and the [second fixture](masked.py) remove that ambiguity. In the chain every earlier AND needs low mask 7, and the returned AND needs all bits. At 64 rounds the Rust demand pass accounts for 7.16 M simulated instructions vs 0.333 M. The Rust implementation materializes operand masks and dead uses, clones APInt answers, maintains multiple keyed sets and invokes known-bits transfer functions. Measurements constrain aggregate cost. They do not assign an exact fraction to each line. Measure compact exact masks with inline common widths, dense per-occurrence results and a query-local memo keyed by relevant semantic context. Never collapse APInt widths or conflate poison, metadata or different assumptions.

Read [memory probes](evidence/mem.jsonl), [live-mask probes](evidence/extra.jsonl), [Callgrind](evidence/events.jsonl) and [additional events](evidence/trace.jsonl) separately from timing. Simulated events and cache estimates use instrumentable builds and a modeled hierarchy. The guest lacks usable host counters. The dump boundaries include clock overhead. Annotation of partial stacks produced impossible 200% root attribution, so use event totals only.

## 4 · Cache, dependencies and pass dispatch

The real function manager keys the provider and owned function and checks the current analysis revision. The cache isolates functions, analyses and modules logically. A module revision can still make other entries unusable. MemorySSA invalidation depends on AA and DT. Required queries run after the pass-input verification guard. Each member reports preservation, flushes updates, invalidates and clears the affected cache on error. Keep these obligations even in a fused implementation.

| Probe | Measurement | Implication |
|---|---|---|
| Cold tree, 32 edges | 34.3 vs 3.56 µs | Algorithm dominates. |
| Warm tree on same graph | 94.2 vs 4.4 ns, paired 20.52× | Admission, keyed lookup and revision checks remain on hits. |
| Preserve all, query and invalidate | 101 vs 8.8 ns | Whole-set early return still has a cost. |
| Expire every time | 35.0 vs 2.0 µs | Recompute overwhelms dispatch. |
| Warm MemorySSA | 85.9 vs 5.7 ns | Same issue across providers. |
| Reuse one real borrowed result, 1,024 uses | 0.9 vs 91.6 ns per sink, release | A lower bound for repeated access within one read. It gets **one** manager result. |
| Static tuple vs parsed no-op, 32 functions | 0.847 [0.762, 0.885] | Useful on the cheapest path. |
| Static vs parsed two real members, 16 functions | 0.989 [0.925, 1.063] | Dispatch is a small target here. |
| Cheap callback vs none, 32 functions | 0.997 [0.960, 1.090] | No separable gain for this callback at this resolution. |
| Eight no-ops vs one per function, 32 functions | 3.96 [3.59, 4.37] | Repeating the member boundary adds work. |

LLVM uses registered PassBuilder proxies. Instrumentation counts matching no-op invocations in both drivers. Rust and C++ expose different callback scopes. The dynamic no-op function adapter versus one no-op module cost 7.06× inside LLVMKit at 32 functions. Nested and eight-member native pipelines cost 1.53× and 2.96× LLVM. The baselines are observable no-ops, not a pure vtable microbenchmark. Pipeline parsing is charged to preparation. Use direct typed pipelines where known and retain ordinary dynamic adapters. Optimize the borrowing boundary first. Hide unused analysis-specific storage behind registration and demand. Existing experiments do not establish literally zero idle bytes or dispatch instructions.

### Actual edits vs a counterfactual cache

Prime both f0 and f1. After changing only f0, query each cache before a new verification, compare any hit with a freshly built tree on every ordered block pair, reverify and query both again. [Observed](evidence/edits.txt) pre-verification masks are 01 for single, repeated, bulk, insertion and splitting, 00 for custom metadata and refusal after a valid prefix. The unchanged f1 misses in every case. Provider starts were two before and four after. Body preservation may refresh instruction maps. A CFG update can recalculate the tree without starting the provider. Provider counters alone would overstate preserved work. Metadata used an explicit unverify route. These results cannot isolate the cost of the attachment from that transition.

[Tracked](cache.rs) is a separate exclusive eight-body model. After each controlled RHS rewrite, query the exact number of occurrences of the first formal in every body. The next count is prepared privately from outgoing and incoming definitions, invalidated before mutation, then installed after success. Pending graphs reject queries. Verified final counts and per-step rescan controls guard against a stale answer. With 63 rounds the work is 512 / 71 / 8 complete computations for global discard, local discard and maintained deltas, including eight primes. At 512 additions per body, hot edits, local/global measured 0.109 [0.101, 0.119] and delta/local 0.0165 [0.0161, 0.0171].

LLVM can do the same maintenance. Against [LLVM counting locally](cache.cpp), the delta model at 512 measured 0.023×. Against **LLVM maintaining the same delta** it lost, 1.895× [1.810, 1.949]. At 4,096 the hot same-delta case favored the model, 0.627 [0.526, 0.775], thread CPU ratio 0.847. These tiny timings are sensitive to working set and scheduling. The model uses separate bodies, LLVM one module. This is a feasibility demonstration for exact local maintenance. There is no general LLVM manager win.

**Contract to implement.** Borrow once through a read epoch. Key persistent caches by exact owner, provider, object incarnation and relevant dependency versions. Seal what the capability can change. Initially track CFG, local ordering, uses, memory effects, metadata semantics, symbols and shared context dependencies separately where justified. A local edit can alter a remote use count. Record both endpoints and dependent providers. Preserve only when supported by an actual noninterference proof or a checked updater. Never infer freshness solely from an unchanged CFG or from a pass's assertion. Keep edit-target validity separate from analysis results. A no-op or a compatible append must not require re-resolving established operands within an immutable read. An interrupted update must make a partially maintained entry unavailable. Compare with full recomputation after every prefix in tests.

## 5 · Transformation mechanics

* [Actual checked replacement](edit.rs) of an add input currently constructs a fresh dominance tree in `pass_context.rs` for each call. A same-function formal already dominates a placed ordinary add. [proof.py](proof.py) narrows this case with actual argument owner, exact user, role, placement and function membership after the regular target checks. Other cases still invoke full dominance, including any PHI edge. No layout or input changes. **1,024 individual replacements, 100.40 → 1.12 ms**, paired 0.0107 [0.0070, 0.0133]. One replacement 0.636×. Bulk RAUW 1.125 [0.695, 1.296], no reliable benefit. The seven cases produced [byte-identical results](evidence/proof.txt) at both control sizes. This proves neither general dominance reuse nor equivalence on arbitrary graphs.
* Rust release bulk replacement still took 297 µs vs 4.51 µs for the LLVM primitive at 1,024 users. The [primitive reference](change.cpp) uses real links but omits the Rust pass protocol, checked authorities and preservation. Split includes a tree recalculation. All six compared kinds [canonicalized identically](evidence/change.txt) at size 16. The gap cannot be charged to safety as a unit. Prefer occurrence coordinates and stable direct unlink, grouped checks for a genuinely simultaneous operation, and one affected-set refresh where the contract permits. Preserve sequential observation, callback ordering and successful prefixes everywhere else.
* [Motion](motion.rs) moves every independent add after the first to just before the first, in original order. Each attached capability is consumed once. At 4,096 instructions release took 1.04 ms vs 31.84 µs for LLVM, action ratio 32.45 [28.57, 34.30]. This tests movement in an open layout, with verification at exit. Controller setup is outside the action. Cross-block dominance and debug movement need separate tests.
* DCE chains exercise deletion cascades. Stars exercise repeated unlink from shared values. The overlay retains a scratch packet and deduplicates tiny packets linearly in reverse order. At 1,024, combined/current star 0.875 [0.796, 0.948], chain 0.926 [0.856, 1.027]. At 4,096 the diagnostic allocation count fell from 20,504 to 12,313. Combined chain still took 9.46× LLVM at that size. Preserve salvage, droppability, debug and ordering rules.
* Checked stale rejection kept the first replacement and returned a recoverable modified graph. The original tests exercise PHI, IDF, redirect and analysis dependency failures. No timing here certifies arbitrary downstream unwind paths. Keep interruption quarantine, fallible preparation, publication order and recovery from the earlier labs.

## 6 · Storage through a reader's eyes

Current at 512 adds, paired native / LLVM. Opcode walk 3.70×, classified 8.36×, named fixed projection 7.49×, general occurrence walk 26.70×, reverse consumers 6.32×, exact resolution 6.15×. These tasks have different payloads. LLVM consumes the opcode or operand pointer and has no Rust identity-admission API. In particular, current consumes a role while LLVM consumes a pointer. The ordinary Rust snapshot in `instruction.rs` already holds three occurrences inline. Four walks of 4,096 adds recorded only **nine allocations** each for both the roles and fixed benchmarks over the entire repeated region. The distinguishing cost is not a heap allocation per binary operand. Simulated events on 256 adds × 3 were 734,002 for general roles and 202,522 for fixed projections, vs about 22k for each in the LLVM driver.

A [closed private walk](meter.py) takes the original storage borrow once. Across 4,096 adds its roles cost 0.178× current release, still 8.35× the reference. Its opcode scan cost 0.80× current. It changes what is materialized. It cannot run arbitrary callbacks under interior borrows. Provide immutable typed visits with sealed named projections, semantic-role traversal and a separately requested owned snapshot for work spanning edits. The legacy erased calls in the drivers probe current costs only. None become new public APIs.

### Stamped rows

[Prior measurements](../dense-lab/RESULTS.md) at 4,096 adds found 234.69 / 135.29 / 133.34 ns for current / indexed / tiled in the anchor trial. Earlier release tile classified observation cost 112.47 vs 3.87 ns per add. Range compression lost badly on middle removal. Reusing the stamped design gives a stronger starting point. The earlier confirmed 15.05 ns/add is a restricted construction slice.

* [Reader](reader.rs) compares one 48 B stamped slot with a 44 B row plus directory, native-width 80 B plus directory, and page storage with 4,096 stamped rows. At 65,536, directory / stamp for ordered scan, fixed and random lookup was 1.79 / 1.71 / 1.74. Wide / stamp was 1.81 / 1.71 / 1.88. Page / flat initially measured 1.82 / 1.76 / 1.34. Flat sequential raw storage alone was about 0.71 ns/row vs 2.56 ns following logical links in that cohort. Never substitute physical order across retirement and reuse.
* Stamped vs LLVM on the 4,096 slice measured 0.394 for scanning, 0.669 for fixed operands, 0.724 for simple role pairs and 0.611 for reverse count. Restricted dead chains and stars at 1,024 measured 0.179 and 0.157. These models handle a tiny opcode set, omit real pass machinery and have simpler answers. Reverse counting does less work than classifying users. **Do not call these production wins.**
* [Worklists](reader.rs) walk reachable inputs backward including duplicate encounters. Dense visitation on 65,536 adds took 0.487 ms with a bitset, 0.593 ms with sparse/dense indexing and 3.72 ms with a HashSet. These are descriptive medians across cells. Bitset scratch uses 1,025 u64 words for the 65,539 slots, excluding pending work. Scope every bit to an immutable numbering. Physical churn can make a slot-indexed bitset wasteful. Use compact active numbering then. A generation-free number cannot escape that scope.
* [Parallel control](probes.py) rejected Sync for today's verified module (E0277). Two private scoped readers over the stamped Body did a reverse count and fixed-role walk together with checked outputs. No timed speedup claim. A frozen representation with no interior mutation could support independent read-only work and separate scratch. Join before the next write, and keep publication exclusive.

### Recovering page traversal

[runs.rs](runs.rs) takes a checked suffix of a page and follows it **only while every logical next link agrees**. Start at the pinned first add in these fixtures. A general reader must start from the actual block head. No mutation builds a second order array. A control checks the exact row reference against the independent linked traversal including across page ends and recycled slots.

| 65,536 rows, right relative to original paged links | Opcode walk | Typed inputs | After alternate erase/reuse |
|---|---:|---:|---:|
| Restart a slice on each break | 0.189 | 0.272 | **1.275** |
| Continue via links after first break | 0.215 [0.169, 0.261] | 0.309 [0.264, 0.367] | **0.997 [0.901, 1.170]** |

The initial approach repeatedly paid for a new slice under severe fragmentation. The second version also handles pages crossed sequentially, then stays on direct links after the first broken run. At 4,096 after churn the second estimate was 1.056 [0.995, 1.253]. Residual harm is possible. The new data favor **page-aware readers with an adaptive path**, not a universal page size. Preserve flat storage as the comparison for small functions and benchmark transitions, partly fragmented bodies and insertions near the start. Never impose the model's compact-index ceiling on LLVM inputs.

## 7 · What to authorize next

1. **Independent checks and metering first.** Enforce D1–D18 including the production defect register. Count visits, fresh provider starts, incremental updates, touched occurrences, bytes, drops and interrupted edits. Require full verifier and fresh-answer differentials, execution and order checks, including invalid, deeply nested and externally supplied IR. A timing result never grants semantic permission.
2. **Private per-function common rows plus cold payloads.** Keep one graph and one structural registration path. Use stamped stable locations, typed local coordinates, compact reverse links, a lossless wider path and sufficient space for uncommon operands. No wrapping, panics, detached authority or session-visible layout protocol. Use contiguous small bodies and evaluate segmented growth on larger ones. Keep persistent owner/incarnation identity distinct from analysis numbering.
3. **Borrowed observations and analysis tables.** Build from the same structural schema. Preserve classified facts and PHI occurrence order. Provide fixed roles, scoped semantic iterators, explicit snapshots and analysis-specific dense numbering. Implement iterative tree construction and measure actual exit checks in the same graph.
4. **Effect-scoped verification and cache coherence.** Introduce structural dependency tests before any relaxation in recomputation. Prove locality for closed capabilities, track affected remote facts and fall back to complete independent checks when evidence is insufficient. Support typed and dynamic pipelines through one driver. No TLS or mandatory sharing.
5. **Transform primitives.** Reuse parameter availability for eligible roles. Optimize unlink, movement, DCE scratch, mask transfer and checked patches. Keep clean refusal distinct from modified recovery. Validate interleaved add, read, RAUW, CFG repair, monitor, retirement and repeated resumption. Never defer required work outside the clock.
6. **Acceptance proposal only.** Require zero answer, identity, occurrence, execution and recovery discrepancies. On the independent corpus require linear verification visits, no renewed DT per admitted formal replacement, no per-fixed-operand allocation and no measurable fragmentation cliff on either placement. For genuinely matched complete pipelines, track upper confidence bounds at 2×, 1.25×, parity and below 0.8×. Require phase and lifetime, p95 and retained and peak memory, on more than one host. Compare against LLVM with equivalent maintenance. Treat regressions and noise as unresolved until replicated.

### Remaining uncertainty

The 48 B model has no complete opcode catalog, widening protocol, cross-owner publication layer, fully independent verifier or production D18 proof. Its inherited issuer and capacity limits remain experimental. In the tree variant, ranks come from the enumerated reachable order, parents from earlier initialized ranks, DFS frames from those same indexes. The first entry exists on the nonempty path. This bounds indexing in the tested computation. Fallible layout and resource policy, transitive guards and adversarial graph termination still need production evidence. The test oracles deliberately assert, the diagnostic copies inherit existing hazards, and no new unsafe Rust is used.

There is no integrated run yet combining the 48 B representation, general verified publication, all pass obligations, full symbol effects, incremental analyses and the complete verifier. Some workloads lack a shipped pass, some are too narrow for optimizer claims. Mixed-language large real applications, full interprocedural pipelines, deep destructive editing with debug records, repeated builder-to-pass transitions on that graph, separate unwind injection at every pass boundary and matched allocator instrumentation remain gates. Timing a reduced graph or fully cached reader cannot answer what all stronger guarantees cost. The credible opportunity is to make them **sources of reusable proof**. The highest-return results came from ending repeated whole-graph work, then from improving locality.
