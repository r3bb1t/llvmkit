# Performance review of LLVMKit construction

**Decision.** Pursue a dense, exclusively owned common instruction store
with stable logical IDs, direct operand occurrences and explicit order
links. Keep compact segmentation available where contiguous storage
cannot meet the lifetime, growth or capacity contract. Test this in
a real vertical slice after approval. Keep the semantic architecture.
Do not freeze the physical layout, ship the indexed overlay or claim
parity.

[Visual report](index.html) · [Raw pairs](data) · [Statistical estimates](evidence/summary.json)
· [Noise sensitivity](evidence/noise.json) · [Build and run](REPLAY.md)
· [Proposed architecture and gates](DESIGN.md) · [Attribution](COSTS.md)
· [What the experimental code actually implements](MODELS.md).

## 1. Independent baseline and interference

Research base 6fa05cc5 has the same production sources as 3f43565b.
Ephemeral modules use two i64 arguments, a loop adding the first to
the accumulator starting at the second, and a return. The [first
screen](README.md) measured **4.92×** at 256 and **7.65×** at 4096
with 600 native pairs per cell. The independent figures were 4.57×
and 8.30×. Both show a growing gap. The external absolute Rust times
204.8 → 464.4 ns did not recur here at those two lengths. In our main
trial the values were 226.6 → 305.6. No attribution of that difference
to a specific external setup is justified without its archive.

The following series was repeated without concurrent research builds,
profiling or validation. Six independently restarted sessions, alternating
CPUs 1 and 3. Each pair uses the same logical CPU for both processes.
Pairs per row are 240 through 4096 and 24 at larger sizes. Reference
is native caller with precompiled LLVM 22.1.4 libraries. Unit is
median wall ns per add. Ratio is median of paired ratios with the
session and order-block 95% interval. Each row is a separate comparison.

| Candidate | n | LLVM | Candidate | Wall ratio | Thread CPU ratio | Total wall ratio |
|---|---:|---:|---:|---:|---:|---:|
| Unchanged | 256 | 48.51 | 216.90 | 4.55 [3.86, 5.15] | 4.61 | 1.29 |
| Unchanged | 4096 | 36.16 | 261.03 | 6.56 [5.83, 7.52] | 6.57 | 1.63 |
| Unchanged | 32768 | 43.71 | 336.58 | 8.09 [6.21, 8.31] | 8.07 | 3.53 |
| Unchanged | 100000 | 42.77 | 468.39 | 11.16 [9.74, 11.75] | 11.18 | 3.15 |
| Indexed | 256 | 65.66 | 147.74 | 2.37 [2.27, 2.97] | 2.37 | 0.96 |
| Indexed | 4096 | 35.12 | 140.10 | 3.80 [3.68, 3.96] | 3.80 | 1.11 |
| Indexed | 32768 | 39.11 | 178.15 | 4.37 [3.88, 4.97] | 4.37 | 1.69 |
| Indexed | 100000 | 41.86 | 234.35 | 5.53 [5.17, 5.94] | 5.52 | 1.71 |

Indexed here means the second disposable copy, policy 55. Do not divide
medians taken from different trials to estimate the benefit.

**The neighbors matter.** The 72 session windows in repeat.sh had
9.36% to 35.80% guest steal, median 17.97%, on the pinned CPU. No
increase in cgroup throttled microseconds in those windows. The pressure
file was unavailable. Guest CPU time tracks wall time closely even
when the physical CPU is contested. Shared cache, frequency, throttling
outside the guest and scheduling all remain possible. A confidence
interval describes this protocol on this host. It cannot remove a
systematic host bias.

At 4096 unchanged vs LLVM the six session ratios were 7.57, 7.49,
7.79, 5.75, 5.66, 6.28. Within that series the production p05/50/95/99
times were 185/261/612/980 ns. The effect exceeds the observed
between-session spread. The exact percentage is less portable.
In the **direct** indexed vs unchanged comparison the session ratios
were 0.627, 0.610, 0.629, 0.613, 0.647, 0.665. Placement medians
were 0.636 and 0.631. Order medians were 0.743 and 0.552. Equal-weight
AB/BA geometric cycles yielded 0.636, near the primary 0.63 [0.60, 0.67].
A fixed-order benchmark would misstate the gain. No tails, sessions or
unfavorable implementations were removed.

The reference is sensitive to build and allocator. Native LTO applied
to every LLVMCore source object reduced the high 4096 reference to
27.53 ns in its paired indexed run. The indexed ratio increased to
**5.06 [4.39, 6.33]**. Support and other auxiliary libraries remain
precompiled. GCC and Rust have different optimization pipelines. In
a separate jemalloc placement-matched series the indexed ratio reached
6.53 [5.81, 7.51] at 4096 and 2.19 [1.91, 2.49] at 100k. At the latter
size LLVM itself took 133 ns. A ratio improved by slowing the reference
is not evidence of faster LLVMKit. Glibc remains the primary result.

## 2. Why it is slower

[Callgrind phase evidence](evidence/phase-counts.jsonl), release with
diagnostic clock shims. Dynamic guest operations per high 4096 add.

| Builder | Instructions | Data reads | Data writes | Conditional branches | Indirect branches | Simulated L1D misses |
|---|---:|---:|---:|---:|---:|---:|
| LLVM | 628 | 154 | 114 | 71 | 3 | 2.26 |
| LLVMKit | 2925 | 739 | 613 | 362 | 52.6 | 19.90 |
| Indexed copy | 1921 | 547 | 461 | 255 | 36.0 | 7.73 |

The original emits about 4.7 times as many guest instructions. The
indexed copy removes about a third, leaving about three times LLVM.
These are independent diagnostic comparisons. No simulated count is
a real hardware miss or a specific number of cycles. Indirect branches
include calls through linkage tables. They cannot be attributed wholesale
to the folder or generic traits.

Using the separate inclusive symbols from [COSTS](COSTS.md), roughly
961 of the 2900 instructions inside int_add lie outside link_instruction.
This includes operation preparation, input resolution and conversion,
fold handling, checks, result conversion and surrounding code. About
912 are reverse insertion, 438 block append, 226 context push and 363
other publication work by subtraction. Counts are approximate because
symbols can be shared or inlined. The publication entry alone is about
25 instructions. A linear subtraction of times between unrelated controls
would be misleading. The paired interventions below test the attribution.

The [object measurements](evidence/layout-production.txt) show 320 B
for ValueData, with 184 B of instruction data, a 96 B payload union and
24 B in the ordinary binary payload. Metadata and debug storage, name,
type, reverse state, identity and rare variants carry different costs.
By comparison, LLVM directly allocates a 72 B binary object next to
two 32 B uses. Forward registration, reverse links and order share
physical storage. LLVMKit's ValueSlot is already compact. Additional
work is dominated by graph layout and lookups rather than by a public
type parameter taking up bytes in every operand.

At 100k high, the median **live private dirty increase** was 146 B/add
for LLVM, 619 B for production, 458 B for the first combination, 402 B
for indexed and about 73 B for the restricted dense graph. Indexed
requested about 524 B net per add during emission, dense 94 B and
paged 72 B. The gap between requested and committed memory is partly
capacity slack. [Memory logs](evidence/extra-memory.jsonl) distinguish
actual allocations, growth reallocations, peak process RSS and retained
pages. The models lack general-purpose payloads.

## 3. Why the slope changes

* At 100k, bounded reuse cost 294 ns, repeated inputs 324, one hot
  input 468 and two hot inputs 995 in the repeated baseline. Each has
  two operand registrations per add. High fan-out is a major amplifier.
  It cannot explain the bounded curve by itself.
* Source and [position traces](evidence/growth.json) identify index
  construction at 32 users, multiple tables growing at 57, and repeated
  geometric capacity changes. Each indexed distinct user gets a separate
  positions vector. A single-use chain also allocates a use buffer on
  almost every result. The block maintains a second hash-backed order.
  Head insertion does not shift all existing users. No evidence of
  quadratic append on this chain. Worst-case mutation, alias-heavy
  replacement and verification have different complexity.
* At 32768, the burst2 and stride2 programs both used x 16384 times,
  respectively consecutively and on alternate adds. The indexed copy's
  paired ratios to production were 0.63 [0.58, 0.73] and 0.70
  [0.67, 0.87]. The algorithm can exploit consecutiveness in the former.
  At 128 uses the ratios were 0.66 and 0.72. The intervals overlap.
  Distribution sensitivity is plausible, its exact magnitude remains
  unresolved. All x users consecutive gave 0.48 [0.40, 0.60].
* Similar dynamic instruction counts at 4096 and 16384, alongside
  rising marginal costs even for small-allocation windows, point to
  working-set and access behavior. Unknowns include page faults, TLB
  pressure, physical caches, allocator reuse and contention. No claim
  of an exact cache size transition.
* Holding total operations at 16384 in the scheduler study, changing
  from continuous to one-operation interleaving across 64 functions
  moved production from 434 to 579 ns and the indexed copy from 221
  to 515. Serial small functions took 348 and 219. Reopening the same
  function every time took 464 and 324. Splitting at 256 operations
  took 427 and 356 including branch work. Distinct visits, active sets
  and block boundaries matter separately from total module size.
  Interleaving also breaks the consecutive IDs used by the overlay.
  These experiments do not orthogonalize every identity or cache effect.

## 4. What changing the representation actually bought

Controls are compared directly with unchanged Rust. At 4096 high
the first inline combination reached 0.81. Its indexed-copy control
reached 0.80. Recognizing dense use positions reached 0.69, dense
ordered links 0.76, combining both 0.63. These are interacting
interventions. Do not add their percentage gains. Removing the removal
index altogether helped some cases but loses an editing complexity
guarantee. Fresh-only insertion alone provided no reliable speedup.

At 100k in the repeated direct comparison, indexed / unchanged was
0.47 [0.36, 0.57] high, 0.27 [0.19, 0.32] independent, 0.71
[0.67, 0.75] bounded and 0.63 [0.58, 0.65] repeated. Total high
time including verification, formatting and drop was about half
the original. Some work **did** move. At 4096 finishing the indexed
chain costs 2.63 ns per add normalized over the function, compared
with 0.81, consistent with inserting the return across an order-table
capacity boundary. Destruction fell from 125 to 19 ns/add. Whole-request
ratio 0.73 [0.70, 0.76]. Against LLVM in its own run the indexed
end-to-end ratio is 1.11 [1.09, 1.14]. Formatting dominates some
totals and cannot substitute for an emission target.

In the 262144 high stress case, indexed took 274 ns vs 47 ns for LLVM,
5.81 [5.31, 6.36]. The compact model took 37 vs 44 in another matched
run, 0.85 [0.82, 0.91]. The latter was unexpectedly expensive relative
to the model at 100k. See the capacity investigation below.

## 5. Beyond the integer loop

Median emission ratios to LLVM, native wide screen. Different trial
pairs for each column. The denominator is a whole iteration of the
listed operation. See [work definitions](REPLAY.md) and [actual
hashes and execution](evidence/wide.txt).

| Work, 4096 except where marked | Unchanged | Indexed | Indexed total |
|---|---:|---:|---:|
| Double addition | 4.58 | 3.02 | 1.07 |
| Truncation then extension | 3.40 | 3.54 | 1.21 |
| Equality then extension | 5.03 | 5.25 | 1.38 |
| Typed store/load | 5.49 | 3.76 | 1.13 |
| Nested field addresses plus store/load | 8.30 | 9.11 | 1.79 |
| 256-element aggregate traffic | 4.50 | 4.25 | 1.16 |
| Direct two-argument call | 9.32 | 6.57 | 1.19 |
| Cases of one switch | 3.14 | 2.63 | 1.50 |
| Branch plus single-incoming PHI, 512 | 3.77 | 4.64 | 4.88 |
| Two adds, then rewrite and erase in finish | 5.14 | 4.65 | 2.53 |

These columns cannot establish small regressions between Rust copies.
There are clear remaining bottlenecks. In the indexed comparison,
processing edits in finish took 893 ns per pair vs 43 for LLVM,
including two cursor walks and explicit stale-ID assertions on Rust.
For the 512-block chain, the verifier alone took 6789 ns per step vs
217. These workloads include extra work for LLVMKit. They warrant
separate engineering and profiling, not skipping the checks.

Release traversal per source instruction at 4096 high cost 33.15 ns
in Rust vs 3.07 LLVM, 19.82 vs 3.04 in the indexed comparison. Reverse
walks were 18.76 vs 2.98 and 16.26 vs 2.94. Classified operands were
126.15 vs 3.95 and 118.02 vs 3.89. The data-role snapshot includes
three inline occurrences with spill after that. This binary case
does not justify attributing the gap to a per-instruction spill
allocation. These are production classification and snapshot operations
vs opcode and operand-number iteration. Explore a borrowed, verified
role iterator under an immutable observation while retaining the
separate snapshot contract wherever mutation or callbacks demand it.

In joint at 4096 the indexed copy still took 4.63× on folding and
3.31× on literal-heavy construction. For constant pairs the indexed
copy executed about 10386 guest instructions per request vs 10337
production and 1326 upstream. Even a perfect instruction arena cannot
explain or eliminate a gap when the result is a constant. Prioritize
constant materialization, uniquing, publication and interner lookups
independently. Named production executed 4899 guest instructions per
request vs 2925 unnamed, indexed 3928 vs 1921. Preserve exact suffix
and symbol-table behavior. The previous naming experiments remain
relevant.

**Real consumer.** 600 paired complete runs of LifterSession's
seven steps measured a release median of 19.91 µs in drive for
production versus 20.24 µs indexed. Ratio 1.02 [0.99, 1.05],
whole request 1.02 [1.00, 1.07]. The one-sided upper bound for
the total was 1.0622. This fails the automatic 1.05 screen. With a
tiny graph, the larger optional map representation, fixed costs and
measurement variance are all possible explanations. No demonstrated
improvement here. Retain the workload and require a resolution before
promotion.

## 6. What the fast model proves

The [one-block graph](MODELS.md) really publishes every add including both
occurrences and supports exact retained IDs, re-entry, literal folding,
target freshness, rewiring, erasure and interruption containment in its
subset. In the repeated native high 4096 trial it measured 5.24 ns vs
34.09, ratio 0.14 [0.13, 0.15]. Against rebuilt Core, 5.54 vs 27.29,
0.19 [0.18, 0.20]. A static i64 operation and a local proof can
compile down to very little work. It also measured 5.03 ns at 100k in
the repeat against prebuilt libraries. This is a feasibility result
for mechanics. The small printer and verifier, absence of general
operation families and different lifetimes of observations materially
change what the compiler can see.

Putting the same publish algorithm behind a non-inlined function
raised high 4096 from 5.07 to 6.49 ns, 1.28 [1.26, 1.30]. Exchanging
the table for Cranelift PrimaryMap gave 0.92 [0.90, 0.94] at that
size but 0.94 [0.83, 1.06] at 100k and no clear total win. Its reserve
API does not meet the production contract. No inference about
Cranelift frontend throughput follows.

### Host code and D18

[Machine census](evidence/assembly.jsonl) reports 4,089,713 text bytes
for native Rust, 4,099,697 indexed, 5,690,394 LLVM with precompiled
libraries, 3,837,918 rebuilt Core and 342,320 for the limited model.
The production int_add symbol spans 538 bytes. Its int_binop_values
spans 4367 bytes, 89 conditional branches statically, and
push_instruction 4644 bytes with 68. Multiple link_instruction
specializations remain. The LLVM caller includes an 8972-byte bench
covering many workloads. Inlining moves work across symbols. Counting
every static instruction as executed or attributing every indirect
branch to virtual dispatch would mislead.

The explicitly non-inlined model publish occupies 474 bytes, 130
static instructions, 11 conditional jumps and one call. In a separate
[checked IR extraction](evidence/controls.txt), the real out-of-line
allocation call is finish_grow. Bounds and capacity tests remain.
They return explicit errors where necessary. No direct panic target was
recognized in the isolated body. This leaves transitive allocator,
unwinding, cleanup and guard proofs open. The entire harness includes
panicking test oracles. [Consumer IR counts](evidence/host-ir.txt)
must never be used to approve the whole implementation. The model
with overflow checks on vs off had 0.99 [0.96, 1.03] at high 4096.
There is no measurement that justifies removing overflow protection.

The isolated Rust release and native builds took about 168 and 145 s
on this host. The rebuilt LLVMCore took about 153 s in the recorded
build. Rust timing includes differing dependency/cache histories,
C++ timing excludes its prebuilt dependencies. The very small model
took about 0.8 s release and 5.8 s native to compile against cached
dependencies. These are engineering cost observations, not clean-build
comparisons. Code-size and monomorphization gates require fresh
controlled builds of the prospective public API.

## 7. Correctness evidence and its limits

* [The first overlay](evidence/overlay.txt) passed 387 library tests
  and 151 selected integration tests. These include real emission
  fault-injection, caught unwinding, analysis and edit freshness,
  SSA and typed-memory tests. The prior consumer runner checked
  the original migrated session and an interrupted step that resumes
  without re-emitting a committed prefix. Verified text matched,
  raw and optimized execution returned 15.
* [The second overlay](evidence/indexed.txt) passed 158 selected
  downstream tests, including lifetime-free state, typed operations,
  SSA, declarations and edits. It did not repeat all 387 internal
  fault tests. [Wide](evidence/wide.txt), [traversal](evidence/traverse.txt),
  [sharing](evidence/stride.txt) and [rerun](evidence/quiet.txt) oracles
  check the workloads independently. Membership, multiplicity, role
  order and registration require dedicated checks. Re-parsing printed
  IR cannot by itself prove in-memory reverse lists.
* Restricted model tests inspect each incoming registration, predecessor
  link, duplicate and role. [Compiler controls](evidence/controls.txt)
  accept retention and reject cross-visit substitution, use after
  return, escape and simultaneous conflicting access. Debug assertions
  and overflow checks are enabled in the unoptimized control.
* Validation executes representative subsets under LLVM 22.1.4 before
  and after optimization. The deep and large cases are structurally
  checked without interpreting every graph. No evidence here certifies
  a release implementation against all D1–D18 obligations.

The added [live graph audit](audit.rs) independently constructs a
user sequence before reading anything back. It checks every role and
defining operand and compares newest-first reverse order, including
duplicate appearances of one user. Then it deletes three quarters of
the instructions in forward order, checks stale IDs and repeats the
comparison through compaction. Nine sizes from 2 through 32768,
both regular and irregular sequences, cross the 32-user threshold and
force the dense-to-sparse fallback. [All 108 cases passed](evidence/edges.txt)
on unchanged, inline and four indexed policies. This is additional
evidence for the measured use relation. It does not cover every role
or transformation.

## 8. Capacity and checked build follow-up

The same model at n=262141 leaves room for two parameters and a return.
Three more adds force growth inside emission. Compare the same graph
with one explicit, timed try_reserve_exact for the known remaining
length. [Verification](evidence/capacity.txt) and [raw timings](data).

| n | Dense ns/add | Planned ns/add | Planned / dense | Total ratio |
|---|---:|---:|---:|---:|
| 65533 | 5.34 | 5.72 | 1.06 [0.87, 1.27] | 0.95 |
| 65536 | 5.07 | 5.54 | 1.01 [0.86, 1.26] | 1.01 |
| 131069 | 6.57 | 5.04 | 0.80 [0.67, 0.93] | 0.98 |
| 131072 | 5.08 | 5.08 | 1.02 [0.92, 1.13] | 1.06 |
| 262141 | 5.70 | 5.33 | 0.97 [0.81, 1.16] | 0.97 |
| 262144 | 38.14 | 5.85 | 0.15 [0.14, 0.16] | 0.75 |

Capacity and allocator behavior can dominate the marginal result. The
smaller transitions did not reproduce the same cliff. This experiment
cannot separate copying, virtual-memory remapping and page faults.
The 256-row paged model was 3.29× dense at 262141 and 0.70× at
262144 with a total ratio of 1.04 there. Prefer automatic internal
planning when a batch length already exists. Neither requiring users
to predict arbitrary schedules nor allocating a worst-case graph is
justified. Test more than one growth policy and actual allocator in
the general implementation.

The [fully rebuilt native Rust overflow study](evidence/overflow.txt)
turned on integer overflow checking across Cargo packages. It retained
the same toolchain standard library. The high 4096 ratio to normal
native Rust was 0.97 [0.89, 1.03], bounded 0.97 [0.90, 1.05], named
1.04 [0.98, 1.12], fold 1.02 [0.96, 1.07]. No broad speedup or
systematic penalty follows. Keep checked coverage, preflight capacities
and review the residual failure conditions. A checked compiler option
cannot establish panic freedom. Further [acceptance gates](DESIGN.md)
apply.

## Final assessment

**Which costs are unavoidable?** At minimum publish a fresh identity,
two actual occurrences, the affected reverse links, parent and order,
fold disposition and applicable freshness changes. Persist enough state
to observe and later edit them. A constant, dynamic pair, new schema,
unresolved name or arbitrary custom folder costs real work when invoked.
In the model two doubly linked occurrences occupy 48 bytes and an
incoming head another eight. Those particular sizes are choices.
The production publication-entry symbol used about 25 guest instructions
per add, already a small share. There is no identified universal time
tax of Rust types or D18, and no experimental lower bound that assigns
a specific number of nanoseconds to each guarantee. Every comparison
that changes the semantic scope is labelled.

**Fastest demonstrated.** The indexed copy is the strongest high-chain
result integrated with the general crate. It retains production's
limitations. The smaller dense model wins the tested arithmetic
mechanics and cannot substitute for general IR. **No measured
implementation yet meets all approved future requirements.** Initial
2× was missed on ordinary high 4096, even with the integrated changes.
The named joint sample reached 1.78 [1.66, 1.96] on its particular
reference. An end-to-end ratio close to one does not confer emission
parity.

**Outlook.** Leadership on some common paths is technically credible.
A broad win is unproven, especially for dynamic interning, edits,
classified snapshots and verification. The physical experiment worth
funding is a single authoritative dense row and occurrence implementation
inside the approved exclusive architecture. Direct dense installation
is preferable to hardwiring the indexed overlay's assumption of
sequential IDs. Retain the latter as a comparator. Review capacity
tails and a segmented alternative before fixing the final layout.

**Missing evidence.** One compliant integrated implementation including
the outstanding D18 and identity fixes, full arbitrary-arity and
metadata churn, long-lived retained sessions, mixed explicit and
automatic PHIs, complete frontend and analysis workloads, full custom
folder regression coverage, controlled compilation/monomorphization
cost, a whole-stack native LLVM rebuild, real hardware counters,
isolated multi-host replication and more independent restarts for
tail claims. No performance target or correctness gate is waived.
