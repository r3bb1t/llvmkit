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
