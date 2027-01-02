# Reproducing the transformation study

Use this folder in a **fresh research checkout**. The archive is self-contained for reading. Rebuilding the experiments also requires the repository, earlier labs and toolchains. Use a separate scratch root and generated destinations. Lab scripts intentionally regenerate designated output files. Preserve the committed data for comparison.

## Reading existing evidence

* Open `index.html` locally in a browser with JavaScript enabled. It has no network dependencies. `brief.pdf` and `summary.png` are static alternatives. Opening raw HTML as text on GitHub will display source.
* In the repository, from this directory, `P=/dev/null python3 ../pass-lab/stats.py finalfixed finalflat gap` audits the raw clocks with NumPy and regenerates `evidence/summary.json` and `evidence/steal.json`. `python3 report.py` additionally needs Pygments 2.21. `python3 check_report.py` and `python3 brief.py` use Python Playwright with Chromium. The visual probes write screenshots to X.
* Start with [the consumer contract](CONTRACT.md), [guard and maintenance review](INVARIANTS.md), [results](RESULTS.md), [primary sources](SOURCES.md) and [test provenance](UPSTREAM.md). The subject is e16d353f. This folder contains no library change.

## Environment and small controls

Linux KVM AMD EPYC 9V74, vCPUs 1 and 3 pinned individually on the same guest. See [the environment manifest](../performance-lab/evidence/environment.txt) and [native pass setup](../pass-lab/REPLAY.md). Rust 1.96.0, GNU C++ 14.2, LLVM 22.1.4. Recreate tool and library paths using the previous lab. The following values are from this session. Use appropriate scratch directories locally.

```bash
export W=/dev/shm/lk-speed
export N=$W/deep P=$W/passes U=$W/rewrite X=$W/transforms TMPDIR=$W
export PATH=$W/ref/bin:$W/bin:$HOME/.cargo/bin:$PATH LD_LIBRARY_PATH=$W/ref/lib
export LLVM_SOURCE=/workspace/llvmkit/orig_cpp/llvm-project-llvmorg-22.1.4/llvm
export RUSTUP_TOOLCHAIN=1.96.0 CARGO_HOME=/workspace/.rust-dev/cargo CARGO_NET_OFFLINE=true
export CARGO_TARGET_DIR=$W/cargo PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1
mkdir -p "$X" data evidence
df -h . "$W"
python3 boundary.py
python3 control.py
python3 check.py
python3 interrupt.py
python3 ops.py
CARGO_TARGET_DIR="$X/probe" python3 lsp.py
```

Tests deliberately generate compile errors, a wrong rewrite and external or injected unwinds. Only the deliberately broken scratch builds in check.py and interrupt.py inject an internal fault. `control.py` explicitly builds the library after building the downstream client to avoid reading a stale Cargo artifact. Do not run these writes concurrently in one scratch root.

## Worker builds

Recreate prerequisite caches and workers with [pass-design/REPLAY.md](../pass-design/REPLAY.md) through `python3 bucket.py prepare build check` including the earlier `pass-lab` inputs, `kit-native`, `ref-core`, `ref-native`, native Core archive, `series.rs`, `narrow` and its native rlibs. Keep original toolchains, offline Cargo cache, rustix and the earlier stats_alloc rlib. Rebuilding old timings is optional. This lab reused those workers and caches. A new reconstruction requires substantial scratch space. During this session, old linker maps were compressed after verifying a byte-identical decompression. No checkout or Cargo cache was discarded.

```bash
bash reference.sh release
bash reference.sh core
sha256sum "$P/core/libLLVMCore.a" "$W/ref/lib/libLLVMCore.a"
for b in page flat wide linked tiny invalidate checked release profile alloc xonly \
         fixed splice reverse fixed-splice-reverse flat-splice-reverse \
         diagkey key-fixed-splice-reverse key-flat-splice-reverse \
         final-fixed-splice-reverse final-flat-splice-reverse
do
  python3 build.py "$b" || exit 1
  gzip -2 "$X/$b/bench.ll" "$X/$b/bench.s"
done
python3 wrong.py
python3 audit.py compare variants
python3 last.py check
python3 real.py build
python3 real.py check
python3 real.py instrument
python3 confirm.py check
python3 exact.py
```

**Historical sources matter.** Rebuilding every worker today includes the later shared projection and alternate consumer. To reconstruct the specific binaries in the archive, use the lab folder at these checkpoints for the corresponding build steps while retaining the same toolchains and paths. For example, use `git archive COMMIT docs/design/ownership-implementation/m6c/transform-lab` extracted under a fresh directory, with adjacent lab dependencies available by their original relative paths. Revert to the latest scripts for final scheduling and external checks.

| Commit | Executables and build record |
|---|---|
| 38f2d3b5 | C++ references. [Link selection](evidence/link.txt) |
| 9f466079 | page through xonly. [Cost](evidence/build.txt) |
| 235b133d | fixed through flat-splice-reverse. [Cost](evidence/build2.txt) |
| fc8b8f29 | diagkey and both key- variants. [Cost](evidence/build3.txt) |
| af2b9e0e | actual downstream overlay on the earlier narrow libraries. [Cost](evidence/actual-build.txt) |
| 3ab75a9c | final fixed and flat, including opclient. [Cost](evidence/build4.txt) |

The two final builds are the appropriate comparisons for the API as delivered. They are freshly measured. Raw compilation records use seconds for front and downstream steps, max child RSS in KiB, library and executable bytes, then size(1) text/data/bss. The separate real overlay records compile seconds, peak KiB and binary bytes. These are isolated driver builds, neither clean workspace costs nor compilation confidence intervals.

## Timing and diagnostics

Run without competing work of your own. The pass-lab runner provides six fresh process pairs per trial and records pinned CPU, order and the actual worker paths. Execute in order. The first schedule provides symlinks needed later.

```bash
python3 trials.py
python3 extra.py
python3 last.py measure_all
python3 real.py timeall
python3 confirm.py timeall
python3 ../pass-lab/stats.py
python3 profile.py diagrun
python3 profile.py inspect
python3 profile.py massif
python3 profile.py code
python3 report.py
python3 check_report.py
python3 brief.py
```

The final stock and operation controls were added at the end and can be run separately as `python3 trials.py stock operation`. Diagnostic modes correspond to alloc.txt, counts.jsonl, heap.txt and host.txt respectively. The host script reads compressed compiler IR and demangled nm symbols. The timing worker itself is not instrumented. `profile.py` reads the independent Valgrind 3.24 tools installed in W/diag. For the [dump validation](evidence/ticks.txt), call the tool once on input `run_chain 256 1 0` with the script's exact dump-before settings and inspect the trigger and summary fields in every numbered file. Valgrind could not execute a native narrow binary on this machine. A 0x62 EVEX instruction was unsupported at std::rt::lang_start_internal. No counts attributed to that binary.

## Raw records

`data/TRIAL.gz` contains newline JSON arrays [session, cpu, key, n, rounds, within-session index, right-first, left output, right output]. Outputs contain count, digest, auxiliary bytes and seven wall/thread-clock pairs in nanoseconds. Phases are generation or parse, independent verification, setup, action, independent final check, print and consume, destruction. Exclude process startup and file IO. No meaningful phase comparison across different input methods. `.host` records the clocks, /proc/stat deltas' endpoints and cgroup snapshots. A cell gives a/b and ratio distributions [p5, median, p95, p99], interval, session medians, CPU medians and order medians. `steps` is the resampled block length. Guest steal is coarse per session. Both clocks are virtualized.

* `trials.py` groups the real workers, simple physical controls, initial matched workloads, stress and invalidation policy. `extra.py` defines ordered moves, fixed pages, reverse DCE, combined designs and API paths. In `api` the left side always runs the ordinary pipeline and the right side is the same executable with another mode.
* `last.py` compares immediate identification by exact constant IDs, components of the real pipeline and static versus parsed drivers. `real.py` compares against a static control inside the same native binary and independently against LLVM. `confirm.py` compares each final build against LLVM, flat directly against fixed, then a user-defined binary match against the add cursor. Inspect the worker remappings to see the actual task names.
* Clock order, output counts, masks and complete opposite-order cycles are checked by the runner and stats reader. Digest zero does not establish semantic equality. The independent oracles are separate. `audit.py` checks canonical text, sample execution and LLVM use-list stability. `exact.py` compares every returned bit against a separately written guest oracle. Timing does not include execution of the guest.
