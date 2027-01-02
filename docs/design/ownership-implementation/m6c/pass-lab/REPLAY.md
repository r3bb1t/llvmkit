# Reproduce the pass study

The full pass-review.zip archive is sufficient to read the study and reprocess its paired samples. Compiling the experiments requires a **checkout of the research commit** with this folder in place. The subject code is unchanged from 1c80ea14. Check out a disposable copy for a new run. Some scripts overwrite named evidence files and the overlay builders intentionally refuse an existing destination. No installed pass library or production sources are changed by these scripts.

## Machine and build

Use the [machine and dependency manifest](../performance-lab/evidence/environment.txt) and the [dense lab setup](../dense-lab/REPLAY.md). Same Linux KVM guest, AMD EPYC 9V74, five visible CPUs, four-CPU quota. Rust 1.96.0, GCC 14.2, pinned LLVM 22.1.4 libraries and external tools, system allocator, Python 3.12 and NumPy. File IO for the primary corpus precedes the first tick. Use executable scratch with space for the prior labs, target directories, LLVM rebuild and Valgrind. Keep the upstream tree read-only.

From this directory, the archived clocks alone can be audited with `P=/dev/null python3 stats.py native deep`. To rebuild use the earlier lab's prepared W, stats_alloc standalone rlib, Valgrind, LLVM_SOURCE, matching llvm-config on PATH, lib directory and Cargo dependency cache. Configure the external Cargo target and select a fresh P before any script importing run.py. Example environment in this session follows.

```bash
export W=/dev/shm/lk-speed
export N=$W/deep P=$W/passes TMPDIR=$W CARGO_TARGET_DIR=$W/cargo
export PATH=$W/ref/bin:$W/bin:$HOME/.cargo/bin:$PATH LD_LIBRARY_PATH=$W/ref/lib
export LLVM_SOURCE=/workspace/llvmkit/orig_cpp/llvm-project-llvmorg-22.1.4/llvm
export RUSTUP_TOOLCHAIN=1.96.0 CARGO_HOME=/workspace/.rust-dev/cargo CARGO_NET_OFFLINE=true
export PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1
mkdir -p "$P" evidence data
python3 inputs.py
python3 nav.py
bash core.sh
for mode in release native core; do bash ref.sh "$mode"; done
bash kit.sh kit release val native
python3 overlay.py all
bash kit.sh all release val native
rustc --edition 2024 -O -C overflow-checks=yes oracle.rs -o "$P/oracle"
"$P/oracle"
python3 tests.py
python3 run.py screen
python3 audit.py
python3 profile.py cpp build
python3 profile.py mem
python3 profile.py counters
python3 run.py release native train scale integrated reference rebuild deep
python3 reader.py build_readers readers
python3 edit.py prepare audit timing
python3 meter.py prepare build audit timing
python3 proof.py fork compile check compare
python3 change.py build audit time_edits
python3 cache.py build timing
for w in clear local delta; do
  printf 'hot 512 63 8\nround 512 63 8\n' | "$P/$w" check
done
python3 window.py prepare build check timing quiet
python3 probes.py moves cppmove sharing same timing
python3 answers.py build cpp check
python3 framework.py
python3 masked.py inputs check timing
python3 profile.py extra
python3 profile.py trace
python3 runs.py build timing adaptive last
python3 stats.py
python3 report.py generate
python3 report.py check
python3 report.py archive
```

See the README for the mapping from stdout to evidence. Keep diagnostic logs separate. The audit intentionally exercises parser refusal. The .gz under evidence records a missing input in the first interrupted deep launch. The complete restart is in data. Use the same tool versions and an otherwise isolated build target. The diagnostic probes resolve matching path-specific release rlibs via their .d files. If lib sets are ambiguous, rebuild into fresh scratch. The only required earlier source generators are under dense-lab and performance-lab, including the timer. Prior benchmark cohorts need no remeasurement.

## Decoding

Each gzip in data is newline JSON. Each row has session, CPU, case, input size, repetitions, cycle index within the case, order (0 for left first), left record and right record. Each record holds output count, task-specific checksum, size and seven pairs of wall and calling-thread CPU ns. Framework pairs validate the expected callbacks before recording their number in the size field. Cache cases put recomputations there. For edits the Rust checksum combines provider starts and two hit flags. Only count is paired for the LLVM primitive control. See [run.py](run.py), [bench.rs](bench.rs) and [ref.cpp](ref.cpp) for the exact timed work.

For the pass drivers the seven intervals are parse, verify input, set up and prime, run, verify output, print/consume, destroy. Destruction includes the objects explicitly dropped there. It excludes process teardown, untracked small locals and driver IPC. An unchanged Rust verification witness can make a verification interval a cache hit. The models generate inputs in interval one. Edits include file IO in that interval. Motion builds and positions before moving, then verifies on exit. No cross-model lifetime should be interpreted as matched parse or teardown work. Repetitions apply inside the action, never divide lifetime by the repetition count to estimate the cost of a new application.

Each .host line records session, CPU, binaries and before/after monotonic time, eight /proc/stat counters for the selected CPU and cgroup cpu.stat. Timings use six fresh process pairs on CPUs 1 and 3 alternating. Case shuffle and initial order are seeded per session. A complete cycle reverses order, two or five warm-ups per worker precede each case. The primary statistic is the median of right/left paired ratios. Resample sessions then contiguous two- or four-pair blocks 2,000 times for percentile 95% intervals. No clock outlier cuts. [summary.json](evidence/summary.json) includes p05, median, p95 and p99 for both sides and ratios, separate order and placement medians and session medians for four clocks. The two clock families are action and lifetime. Phases are unpaired medians. Small cohorts down to twelve pairs and only two placements limit inference. Intervals describe this run, not cross-machine prediction. [Steal](evidence/steal.json) measures CPU windows, never use it to divide individual sample times.

The first local verification trial overlapped the answers diagnostic compilation pinned to CPUs 0 and 2. Both the original and a separate repeat without that build are retained. The prefix quiet identifies the latter. It still has neighbors. Do not pool the two.

The compact offline.zip contains the two visuals, RESULTS.md and their checksums. The full archive additionally contains the scripts, raw samples and evidence. All source and raw inputs needed alongside the earlier labs are versioned here. Generate both under a separate destination with `DEST="$P" python3 report.py archive`. The report requires Python Playwright and local Chromium for tests and PDF only. The reader needs no server, libraries or network. Open index.html from the extracted archive. Use `sha256sum -c SHA256SUMS` inside the extracted pass-lab directory.
