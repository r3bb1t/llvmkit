# Reproduce the additional rounds

Use the [baseline setup](README.md) with an empty temporary W, the locked
compiler and dedicated Cargo target. Run inside performance-lab at this
research revision. All paths refer to a checkout including prior research.
Requirements include Bash, Python 3.12 with NumPy, Linux /proc, the same
two available CPU IDs, Rust, GCC, binutils, LLVM archives, Debian Valgrind,
jemalloc, curl, zstd, tar and the project build dependencies. Tool downloads
and all disposable trees stay under W. For local tests use the downloaded
LLVM tools on PATH. The research archive contains this directory, not
the workspace, external libraries, raw profiling databases or binaries.

```sh
# After README and COSTS build instructions for baseline and copies
# Run these instead of duplicating variants.sh and integration.sh runs.
export PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1
bash variants.sh
bash integration.sh >"$W/int" 2>&1
bash indexed.sh build
bash indexed.sh
python3 combined.py tests >"$W/itests" 2>&1
python3 combined.py lift >"$W/liftlog" 2>&1
python3 kernels.py build >"$W/kbuild" 2>&1
python3 kernels.py check >"$W/kval" 2>&1
python3 kernels.py measure
python3 wide.py build >"$W/widecheck"
python3 wide.py measure
python3 traverse.py build >"$W/tcheck"
(cd "$(cat "$W/ipath")" && cargo build --locked --release --bin speed --features rustix/use-libc)
cp "$CARGO_TARGET_DIR/release/speed" "$W/index-val"
python3 other.py instrument >"$W/counts"
python3 other.py kit >"$W/cverify"
python3 host.py code >"$W/asm"
python3 host.py ir >"$W/ir"
LK_ABLATION=55 python3 validate.py llvm-native index-native quiet >"$W/qcheck"
python3 validate.py llvm-native rust-native quiet >>"$W/qcheck"
python3 capture.py
# Wait until other builds, validation and profiling have stopped.
bash repeat.sh
python3 summarize.py
```

Run growth diagnostics separately as described in COSTS.
A failure of versions, file checks, assertions, body identity or subprocess
status stops that script. Logs report test exits and emission hashes.
Compile.py intentionally requires unique matching rlibs in the dedicated
Cargo target, including different path dependencies for each copy.
Use the release copy of proptest from integration.sh for the second
test run. The two storage transforms in fork.py are contextual patches
against this exact base. Do not apply to a production checkout.

## What is timed

* [Arithmetic drivers](README.md), ablations and [kernel](MODELS.md)
  share the seven-region protocol. Trial labels disambiguate reruns.
  `abN` and `ixN` select independent copies and bit masks. `reference`
  in quiet denotes native vs prebuilt LLVM, `core` uses the recompiled
  LLVMCore. Pair by side, never by the apparent order of reported medians.
* [Wider drivers](wide.py) compare wrust (unchanged) and iwide (55)
  separately against wide (LLVM). Each row measures **one iteration**
  at the indicated count. fp has one double fadd. cmp has integer
  equality and zext. cast is trunc to i32 and zext. memory is a typed
  store/load pair. gep adds two nested struct projections per such pair.
  All three memory workloads include one alloca. Aggregate initializes
  a 256×i64 array to zero then repeatedly loads and stores the whole
  aggregate. Call passes both arguments to a defined sum helper. Switch
  adds n cases, all targeting the default block, to **one** terminator.
  cfg makes n branches to n successive typed i64 block parameters, each
  represented by one PHI. Edit builds n disposable adds and n dependent
  adds. Finish includes replacing all uses with the parameter, erasing
  the first n definitions in creation order, inserting ret and, on Rust,
  explicitly checking that each dead ID refuses resolution. Rust uses two
  cursor walks. C++ holds the instruction pointers. Audit includes
  instruction and reverse enumeration in edit, with different checks.
  Compare full phase costs before drawing end-to-end conclusions.
* [Wider verification](evidence/wide.txt) uses the implementation
  verifiers, llvm-as on all three, exact definition text, opt and
  verify-uselistorder on the common function, then raw and O2 execution
  through 512 iterations. x=3 and y=7. fp, call and edited add chain
  must return 3n+7. Equality chain returns zero. All other cases return
  7. Check the printed counts against loop definitions. The zero-array
  traffic is real construction work even if eliminated by O2.
* [Traversal](traverse.py) moves actual construction and ret into init.
  Emit is one complete traversal. Counts include ret. On Rust visit and
  classify instructions, enumerate data roles, or enumerate and classify
  x's users. On LLVM read opcodes, operand indices or user opcodes.
  The latter are narrower operations. Count and final IR must agree.
  Traversal uses black_box vs volatile sinks. Differences in snapshot
  creation, liveness checks, visitor representation and output work
  prevent a literal cycle-by-cycle equivalence claim.
* [Lifter](combined.py) reuses the actual example with a new harness
  entry point. One sample is a complete program with seven lifted
  steps and nine emitted instructions. No logging or worker handoff
  in timing. Emit calls drive, finish includes verification, audit
  obtains the instruction count, verify is timer overhead. Compare
  the previously executed lifted.ll byte for byte. Interruption and
  worker transfer are replayed separately in integration.sh.
* [Other](other.py) compares the same restricted graph with either
  Cranelift PrimaryMap backing or a non-inlined publication boundary.
  The latter still checks all storage. Both are paired against the
  dense graph. No Cranelift-vs-LLVM builder ratio. [Cranelift references](UPSTREAM.md).
  The diagnostic PrimaryMap wrapper checks layout and calls reserve.
  PrimaryMap's public reserve lacks fallible allocation and cannot
  establish D18. Do not adopt it as-is.

## Diagnostics

[evidence/phase-counts.jsonl](evidence/phase-counts.jsonl) splits
Callgrind at each transition into tick. The C++ clock shim alone
is marked noinline to expose these hooks. A phase includes one stamp.
Each row has binary, shape, n, events and phase counts. Single instrumented
process per cell, all other activities separated. Read alongside
[the original profiles](COSTS.md), which use unmodified release C++.

[Assembly](evidence/assembly.jsonl) from nm and objdump records executable,
text/data/bss, number of distinct demangled function stems, total text
symbols and matching functions. Per function fields are name, byte size,
static instructions, conditional jumps, calls, indirect calls,
recognizable direct panic targets, lines with memory-like addressing,
compares and ten control-flow examples. Addresses are link-specific.
These are static indicators, including cold code. Indirect also covers
GOT calls. Memory-like operands can be nops. Monomorphs can be merged,
duplicated or inlined. [Host LLVM IR](evidence/host-ir.txt) from rustc
with the same native libraries counts selected instructions in emitted
consumer functions, before final executable linking. Neither grep nor
dynamic success proves absence of panics.

Early screens used separate cores for overlapping jobs. The final
repeat.sh round excludes concurrent research builds and profiling.
It records system CPU pressure, per-CPU /proc/stat and cgroup cpu.stat
at both ends of each session. Wall, thread CPU and measured session
effects remain the primary controls. Guest clocks cannot reliably
identify all virtual CPU scheduling or interference in shared caches.

## Additional tests and session controls

```sh
# After repeat.sh, no concurrent builds during timing
python3 extras.py save_mem
python3 extras.py build_stride >"$W/extrabuild" 2>&1
python3 extras.py timing
python3 growth.py >evidence/growth.json
python3 noise.py >evidence/noise.json
python3 summarize.py
python3 visual.py generate
python3 visual.py check
python3 visual.py archive
```

Run each acquisition once in a new lab output area. repeat.sh and
extras.py timing guard against appending to an existing placement log.
If rerunning in a disposable checkout, move the tracked stress-placement
log aside there first. Never concatenate unpaired sessions or delete
an unfavorable trial. Python Playwright, system Chromium, installed
fonts and standard ZIP tools are only for offline rendering. Open
index.html locally after extraction. No network resources.

The placement log fields are series name, session, pinned CPU,
start/end, monotonic timestamp, cgroup cpu.stat, CPU pressure if available
and the selected /proc/stat line. CPU pressure was absent. [noise.py](noise.py)
uses delta steal divided by the sum of the first eight time-field
deltas, excluding guest double counting. These figures span preheating,
both workers and IPC. They do not assign lost time to an individual
pair. CPU1/CPU3 and AB/BA values are split median ratios (wall, CPU).
cycle takes the median of geometric means of the two ratios in each
complete AB/BA cycle. The odd-length allocator study omits that field.
large_gap counts requests whose measured emission wall exceeds thread
CPU by more than 10 percent. No observation is dropped.

The later memory probes reuse the first handshake with LK_ABLATION=55
or the standalone dense, paged and split workers. Ignore the synthetic
1 ns placeholder in their allocator-only log. Only the counts and bytes
are measured by that probe. Growth rates are stored to seven decimals.
The compact worker includes a checked graph preflight and observes the
same clock boundaries. Do not equate any diagnostic worker's throughput
to an uninstrumented worker.

In [extras.py](extras.py), the same n i64 adds use x exactly n/k times.
All other steps add the two prior values. Burst puts the x users first.
Stride interleaves them every k operations. k=1 is the original high
chain. Inputs, counts, final text and LLVM verification agree across
three processes. At 4096 the separate recurrence is also executed.
Stress builds 262144 requests per graph and uses the same restricted
and indexed oracles. No claim to have executed those deep cases.

Run the following before final noise.py, summarize.py and visual.py.
Preserve existing placement files separately when reproducing in a
disposable checkout. Wait for validation and all other processes to exit
before collecting the timed rounds. This run overlapped the capacity
validation with part of the checked build, never with the capacity timing.

```sh
python3 -u controls.py >evidence/controls.txt
python3 capacity.py build >evidence/capacity.txt 2>&1
bash checked.sh
python3 capacity.py measure
```

Checked.sh uses a dedicated target and the same opt-level, native, fat LTO
and one codegen unit with overflow checks enabled across rebuilt packages.
The joint trial compares against the unchanged native worker. Controls.py
keeps the first comparison on an unoptimized, overflow-checked test binary,
then inspects checked optimized IR for the non-inlined model publication
body. No allowlisting of upstream guards.

Capacity compares exactly the same high sequence in ordinary dense,
paged and planned dense models. The planned control exploits the known
batch length only and includes additional try_reserve_exact(n+1) inside
emit. The two parameters already occupy rows. n=2^k−3 leaves room
for the return in the last power-of-two capacity, n=2^k requires growth
during the last two adds. No public reserve is proposed. All outputs
compared and verified. Input sizes in this test exceed the execution
oracle limit. Use exact request counts in the review for the points
that are very close together.

For the final in-memory evidence run `python3 audit.py >evidence/edges.txt`.
Use the same Cargo artifacts as compiled previously. This control uses
existing public legacy observations only to read independent evidence.
It does not propose keeping erased handles. The driver deliberately
alternates two uses from the same user with single occurrences after
a dense prefix and checks both positions through erasure. See the
[measured findings](RESULTS.md).

Final evidence audit after visual generation

```sh
python3 audit_data.py
pdfinfo summary.pdf
python3 visual.py archive
```

The data audit checks side order, counts, uses, case coverage,
placement, unique pair IDs, summary and embedded graph consistency.
The renderer exercises all case and size selectors at 340, 390 and
1440 pixels with networking disabled. The PDF is a curated two-page
snapshot of this acquisition. If repeating measurements, revise its
source text before issuing a replacement. The report archive includes
a SHA256SUMS list of all contents except the list itself.
