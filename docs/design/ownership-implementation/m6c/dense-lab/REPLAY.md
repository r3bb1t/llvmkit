# Replay and audit

All experiments live under docs/design/ownership-implementation/m6c/dense-lab. Use a checkout of the **research head**, including adjacent labs. The downloadable archive is self-contained for reading and exploring the measured data. Rebuilding requires the repository and external tools. Rebuild in a disposable copy because generation writes evidence. Do not mix existing rows with new placement logs.

## Environment

The [previous machine manifest](../performance-lab/evidence/environment.txt) applies to these retained binaries. Same production files at 6fa05cc5, 9a66f3152d93be2644de07a4d0f32c174487b8d4 and this documentation branch. Linux x86_64, EPYC 9V74, five visible CPUs, four-CPU quota. Rust 1.96.0 (LLVM 22.1.2 backend), GCC 14.2.0, libLLVM 22.1.4 for references. System allocator. CPU 1 then 3 alternating. No hardware counters. The VM's topology is virtual. Host activity is unobservable. Prior builds and tool caches retained. This run used executable scratch under /dev/shm/lk-speed with TMPDIR there and external Cargo cache. Use enough space for both labs. All build, analysis and valgrind outputs belong under W, never in production.

Use the [previous setup](../performance-lab/README.md) and [build transcript](../performance-lab/REPLAY.md). Required fixtures include reference.sh, build.sh, core.sh, indexed.sh build, kernels.py build, wide.py build, combined.py lift, traverse.py build, pulse.py (including probes), other.py kit and instrument, Rust libc clock builds, the earlier test dependency cache under W/gtest and Valgrind. Reuse unchanged workers if already built. The codegen variants use the exact same Rust dependency rlibs where possible. If relocating, regenerate the probe sources containing absolute timer paths. Keep the environment of the previous scripts. From this directory set

```sh
export RUSTUP_TOOLCHAIN=1.96.0 PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1
export N="$W/deep" TMPDIR="$W" CARGO_TARGET_DIR="$W/cargo"
export PATH="$W/ref/bin:$PATH" LD_LIBRARY_PATH="$W/ref/lib"
mkdir -p "$N" evidence data
```

W/deep must start empty, and both data and evidence must start empty in the measurement copy. Preserve the committed data elsewhere. Use cp or copytree, never a hardlinked production tree for edits. The isolated generators assert the expected source patterns. From a checkout that already contains the data, just run `python3 audit_data.py --report` and `python3 visual.py check`. The latter requires Python Playwright and local Chromium.

## Build and independent controls

```sh
python3 nav.py >evidence/nav.txt
python3 overlay.py range release layout native
python3 overlay.py tile release layout native val
python3 consumers.py lift scan wide-release wide-native tests
python3 apps.py analysis loops
python3 make.py {slim,word,loc,order,math,full,block,direct,large,cache}-native full-release full-checked
python3 audit.py controls models actual
python3 compilation.py alternatives
python3 overlay.py visit release
python3 consumers.py visit
python3 fast.py
python3 reuse.py
python3 promote.py
python3 audit.py last
python3 edit.py build check
here=$PWD
(cd "$W" && bash "$here/../performance-lab/cpp.sh" native late)
python3 unlink.py build
python3 outliers.py alloc gen
python3 specialize.py build
```

Use output names in the [index](README.md) to retain local control logs. PGO uses instrumented high, bounded, literal and mixed input before llvm-profdata-22 merge. Compilation measurements use `python3 compilation.py build_times` in a fresh N after the binaries are prepared. Times in [build.jsonl](evidence/build.jsonl) are seconds wall, child CPU seconds, wait4 peak KiB, exit status. The historical default linker wrapper name ld.py caused a GNU ld argument list to be sent to cc. Exit 1 is retained. The corrected command explicitly selects gcc and measured the baseline relink alone (`retry`) before continuing with tile. No relink inferred from incremental wall time. See [cc elapsed](evidence/link.txt). Metadata is cargo check --release --locked, then a first release binary build with the already checked dependency tree and a no-op rebuild. The two clean targets share no compiled crate outputs. Downstream rustc runs use fresh incremental directories then unchanged, edited and emit-only modes. A single build per profile is diagnostic. Some diagnostic compilation overlapped other check processes. Do not infer a regression from one wall duration. For LSP run `python3 latency.py baseline` then `python3 latency.py tile`, retaining the warmed shared cache.

## Diagnostics and measurement

```sh
python3 profile.py build_probes
python3 profile.py memory >evidence/alloc.jsonl
python3 profile.py counters >evidence/counters.jsonl
python3 profile.py collect2 | grep '^\[' >evidence/more.jsonl
python3 profile.py census >evidence/code.jsonl
python3 metrics.py
# Stop all competing builds, profilers and tests before timing.
python3 trials.py stages build apps crate size
python3 next.py
python3 edit.py time
python3 outliers.py get
python3 outliers.py sustained
python3 unlink.py time
python3 specialize.py time
python3 ../performance-lab/summarize.py
python3 ../performance-lab/noise.py >evidence/noise.json
python3 audit_data.py
python3 visual.py generate
python3 visual.py check
python3 audit_data.py --report
python3 visual.py archive
```

Timing order above reflects acquisition rounds, with other non-timing work between rounds. All ordinary workers receive shape, n, groups and visit length. They return count, observable uses, byte count and seven pairs of raw nanoseconds. The request creates and destroys a new graph. CPU affinity applies to both workers on the same logical core. Six independent process sessions, case shuffling, six warmups for small inputs and two for larger ones. Reverse each randomly ordered pair immediately on the next repetition. Seeds are fixed. No post hoc rejection. For inexpensive confirmation, 360 pairs per reference. Deep screens use 12 pairs plus the same number of warmups. Interpret those as stress evidence, not precise tail estimates.

Summary fields a/b/ratio contain p05, p50, p95 and p99. Ratios divide candidate by reference for each pair before summarizing. CI is two-sided 95% from 2,000 hierarchical bootstrap draws resampling six sessions and consecutive complete AB/BA cycles within session. Block size is recorded. Upper is a one-sided 95% bound. Totals sum each sample's seven phases before computing ratios. The summaries divide each raw time by n × groups by default. Multiply middle by n to recover time for **one** deletion, prune by 2 for one erased instruction, step is the full seven-step program. Mixed is one store/load/call iteration plus its apportioned setup. App analysis counts queries. CFG counts expansion iterations. Lifter finish includes verification. Legacy edit puts replacement and removal in finish. Modify and unlink move deletion alone into emit and preparation into init. Million-step linear and 100k loop in sustain.txt are single-process diagnostics with input generation outside the timer. Both workers retain and clone the guest program inside initialization. The first six columns after the hash start with counts and byte size then init wall, init CPU, emit wall. See the [clock protocol](../performance-lab/src/timer.rs).

[Placement](evidence/placement.jsonl) records CPU and cgroup counters at both endpoints. [Noise](evidence/noise.json) includes raw placement and order splits, AB/BA cycle medians and large wall/CPU gaps. Delta steal is field eight divided by the sum of the first eight CPU time fields. It is coarse on short intervals. The guest can undercount contention even when the thread clock follows wall time. No subtraction of estimated interference. Avoid ranking tiny differences when intervals or order splits disagree.
