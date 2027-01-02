# Reproduce the pass design experiments

Use a checkout containing this directory, from here. Scripts are research drivers for isolated scratch roots. Do not copy an overlay into the source tree. No production source, CI or repository dependency edits. Timings are a snapshot. Replaying a timing command regenerates its trial files, so use a separate research checkout for a rerun.

## Quick audit

The review archive includes compressed paired clocks, host records, summaries, controls, visual, sources and scripts. In a checkout, reprocess without an LLVM build using `P=/dev/null python3 ../pass-lab/stats.py book prior series block matching` with NumPy. The script audits AB/BA cycles, counts, session boundaries, output checksums and clocks. Use `python3 report.py` to regenerate the single-file visual and test it separately with `python3 check_report.py` and a Playwright Chromium installation.

For the small standalone Rust client, use Rust 1.96 and LLVM 22.1.4 command-line tools on PATH as below. Choose new scratch paths. On other installations adjust only the absolute paths and LLVM tool suffixes. The editor uses the adjacent emission/editor.py stdio transport. The actual tests run twice with overflow checks enabled. The external program is deliberately also compiled as a separate crate. Never pass arbitrary IR to the bridge, model or execution oracle.

```bash
export W=/dev/shm/lk-speed
export N=$W/deep P=$W/passes U=$W/rewrite TMPDIR=$W CARGO_TARGET_DIR=$W/cargo
export PATH=$W/ref/bin:$W/bin:$HOME/.cargo/bin:$PATH LD_LIBRARY_PATH=$W/ref/lib
export LLVM_SOURCE=/workspace/llvmkit/orig_cpp/llvm-project-llvmorg-22.1.4/llvm
export RUSTUP_TOOLCHAIN=1.96.0 CARGO_HOME=/workspace/.rust-dev/cargo CARGO_NET_OFFLINE=true
export PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1
mkdir -p "$U" data evidence
python3 controls.py
CARGO_TARGET_DIR="$U/probe" python3 navigate.py
python3 limits.py
```

`controls.py` includes deliberate compiler failures, interrupted publication and pass callbacks. A test panic is injected only in the oracle. The public editor does not catch its own failures. The CLI outputs in this checkout are archived examples. Compilation does not imply the complete D18 transitive audit.

## Full reconstruction

Use the [previous machine manifest](../performance-lab/evidence/environment.txt) and [pass-lab preparation](../pass-lab/REPLAY.md). Same KVM guest, AMD EPYC 9V74, LLVM 22.1.4 release distribution, GCC 14.2, Rust 1.96.0. Use the same prepared offline dependencies, shell variables, LLVM source, alloc probe, Valgrind 3.24 and native Core as there. Keep build caches. A fresh replay needs substantial free disk and memory. No CPU-intensive build should share a timing run. The old timings do not have to be repeated. The prerequisite steps from pass-lab are:

```bash
(
 cd ../pass-lab
 mkdir -p "$P" evidence data
 python3 inputs.py
 bash core.sh
 for mode in release native core; do bash ref.sh "$mode"; done
 bash kit.sh kit release val native
 python3 overlay.py all
 bash kit.sh all release val native
 python3 profile.py cpp build
 python3 reader.py build_readers
 python3 window.py prepare build
)
python3 bridge.py prepare build
python3 trials.py generate check
python3 trials.py speed
python3 lifter.py build check
(
 cd "$U/proof/docs/design/ownership-implementation/m6c/pass-design"
 cargo build --release --features rustix/use-libc --locked -j2
 cp "$W/cargo/release/passlab" "$P/carry-val"
)
python3 diagnostics.py build run
python3 selfcost.py
python3 flow.py build check
python3 flow.py timeflow
python3 flow.py adapt
python3 repeat.py build cpp check
python3 repeat.py timing
python3 block.py build check
python3 block.py timing
python3 bucket.py prepare build check
python3 bucket.py timing
python3 ../pass-lab/stats.py book prior series matching block bucket fastref
```

Each prepare creates a fresh destination. The source copy in bucket.py shares immutable files by hard link inside scratch and independently copies the two edited files. Use the same filesystem for the two scratch roots. Only run with the pinned sibling sources. The profile helpers reuse those local scripts. The native repeat worker compiles the same Rust driver against the corresponding native rlibs via their Cargo dependency files. Use one matching set of dependency features per scratch root. The release diagnostic builds use the libc clock feature. Captures in evidence are stdout of check, diagnostics and LSP steps. Capture `selfcost.py` output as `evidence/self.jsonl`. The four lifter IR files are in U after its check. The original source adapter retains its @EXAMPLE@ placeholder in this repository. Only the generated scratch program substitutes the absolute path.

## Interpreting raw data

Each `data/NAME.gz` is newline JSON. Rows are session, pinned CPU, key, size, repeats, within-cell index, first side (zero for left), left record and right record. Each record contains count, checksum, auxiliary output and seven wall/thread-CPU pairs in **nanoseconds**. The host sidecar records the executable names, monotonic time, per-CPU /proc/stat counters and cgroup cpu.stat at each process boundary. A coarse steal share is stolen ticks divided by the first eight CPU fields' summed deltas. Wall/CPU clocks in a guest can both reflect preemption. No per-sample de-noising or outlier deletion.

* Pass intervals are parse, input verification, setup, action, output admission/audit, print and disposal. Every bridge output is independently reverified. Production can consume existing verifier evidence under current rules. External controls separately parse, verify and execute outputs. A series action includes all rounds. A block action includes requesting all pairs again after each round, initial priming belongs to setup. For this test the third output records tree builds.
* Flow intervals are construction, input audit, priming, all edits plus transfers plus eight queries per step, final audit, diagnostic slot and destruction. The third output counts changed-domain visits. Rust checks reverse occurrences and an independent two-role rescan, C++ checks its chain and formal use counts plus the LLVM verifier. These have different whole-lifetime boundaries from the textual drivers.
* Wall and CPU summaries have a, b and paired b/a in p05, median, p95 and p99 order. ci is the 95% interval on the paired median. life adds the seven phases per sample **before** computing the ratio. The stats script's printed a and b divide action by repetitions. summary.json retains full action times. Check full-sequence times when comparing 1 vs 8 pipeline rounds.
* On each trial six independent pairs restart on CPU 1 or 3 alternately. Five warmups per side (two for four-or-fewer rows per process), randomized case order and randomized first direction followed by its reverse. Within each of 2,000 bootstrap replicates draw six sessions with replacement and resample contiguous complete order pairs inside each session, doubling the block if there are at least six pairs and their count is even. This estimates observed guest variability, not cross-machine uncertainty. See prior stats.py, run.py and raw files.
* Heap probes in heap.jsonl contain action allocations, frees, reallocations, requested bytes, freed bytes and signed resize difference followed by [private dirty, RSS, HWM] KiB at synchronized phases. Reference allocation fields are empty. events.jsonl records Callgrind's fifth tick interval with branch/cache simulation. self.jsonl uses a separate invocation, sums exclusive instruction rows only, asserts the total equals the event header and keeps the top 45 symbol counts. Different builds and runs can give different totals. Inclusive tick-root annotations are unreliable. Hardware PMU data was unavailable. No estimate here uses those annotations as evidence.

The workspace began close to capacity. Local Git object repacking preserved history. Only generated research binaries/maps were relocated or compressed with content checks. Shared Cargo caches, the original inputs and working changes were retained.

## Version and resource notes

The original four bridge trials are checkpoint c415f51b. Original two-policy dataflow sources are at 94da7f82, the bounded alternative at 4f4e1f0f, series at a2626a04, block at ba126d1e and provider selection at 6ccd7fdb. Later shared scripts add branches for the new experiments. For exact pre-extension source, use each checkpoint and its recorded data. In particular repeat.py now separates build and cpp. In early versions build did both. The stats script from pass-lab is unchanged. For exact numeric replication the committed raw records are the source of truth.

The first second-copy native library build exhausted scratch space writing an archive. That failed attempt produced no timing samples. Only transient research maps and executables from completed runs were compressed and checked before retrying. The entire native library build and all comparisons then succeeded. Start with ample space, especially for peak rlib creation. No repository caches were purged.
