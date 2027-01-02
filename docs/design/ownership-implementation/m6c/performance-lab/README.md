# Construction performance investigation

Research only, from [6fa05cc5](../consumer-review/REVIEW.md) on feature-71/m6-in-progress.
The production crates, lock and manifest are identical at 3f43565b and
6fa05cc5. [D1–D18](../architecture.md) and its production gates govern this
work. The external C++ harness is a separate measurement process. It is
never linked into Rust. Keep original sources and existing caches intact.

## Starting evidence and plan

The supplied EPYC 9V74 data are independent observations. We lack the
source, raw timings and precise lifetimes of the original timed regions.

| ns/request reported | 256 | 4096 |
|---|---:|---:|
| LLVM | 45.0 | 43.3 |
| Ordinary | 204.8 | 464.4 |
| Protected | 202.5 | 424.0 |
| Retained dynamic | 188.7 | 394.1 |
| LLVM named | 188.3 | 275.0 |
| Rust named | 399.5 | 916.9 |

The [earlier paired study](../../../ownership-feasibility/handoff.md)
compared two LLVMKit builds. The [name ablations](../../../ownership-feasibility/naming-attribution/README.md)
already avoided a second suffix probe and formatting allocations. Those
results and [static marker sizes](../consumer-review/evidence/costs.txt)
do not measure marginal cost relative to LLVM.

Plan and reproducibility index, updated at each checkpoint

1. Pin sources, tools, placement, protocol and independent verifiers.
2. Run unchanged builders before controls. Vary sharing, graph size,
   block boundaries, publication visits and lifetime of the graph.
3. Isolate causes with allocation, instruction and representation evidence.
4. Test storage alternatives and integrate the strongest controls with
   retained contracts. Include editing, interruption and varied consumers.
5. Review the release gates and publish the data, charts and limitations.

Use a separate executable temporary filesystem. This session starts with
about 67 MiB free on the workspace volume and 8.8 GiB on tmpfs. Set W
to a fresh directory there, TMPDIR=$W and CARGO_TARGET_DIR=$W/cargo.
Use the workspace Rust 1.96.0 environment and unmodified source tree.
Set LLVM_SOURCE to the pinned llvm directory in orig_cpp. Run
`bash reference.sh` from this directory. Put $W/ref/bin on PATH and
$W/ref/lib on LD_LIBRARY_PATH. Preserve Cargo incremental settings.

## Reference and matched harnesses

[Production Rust driver](src/main.rs) · [independent C++ driver](llvm.cpp)
· [environment, sizes, build observations](evidence/environment.txt) ·
[production LSP](evidence/production-lsp.txt) · [driver](measure.py).

```sh
# from performance-lab, after reference.sh
export RUSTUP_TOOLCHAIN=1.96.0 PYTHONDONTWRITEBYTECODE=1
export PATH="$W/ref/bin:$PATH" LD_LIBRARY_PATH="$W/ref/lib"
bash build.sh
python3 navigate.py
python3 validate.py llvm-release rust-release main
bash baseline.sh
```

Rust standard release uses the repository's opt-level 1. Native uses 3,
target-cpu=native, fat LTO and one codegen unit. The ordinary C++ release
caller uses GCC 14.2 -O3 -DNDEBUG, the native caller adds -march=native
and -flto=3. Both use the same prebuilt static release libraries. The
third C++ configuration uses the native caller with **all 80 LLVMCore
objects** rebuilt by [core.sh](core.sh) from the pinned LLVM tree with
native LTO and the distribution's generated headers. Check the link
map for the actual members selected. Support and other auxiliary libraries
stay prebuilt. Initial core build took 153.374 seconds elapsed under
concurrent build load. The Rust host compiler uses its own LLVM 22.1.2.
Only the independent C++ IR implementation and external oracles use
22.1.4. No compiler throughput conclusion from those concurrent builds.

[Smoke check](evidence/smoke.txt) compares everything from the first
definition onward, including names. Each measured request prints into
memory, checks the implementation's verifier and exposes counts, text
length and seven pairs of nanosecond clocks. Disk writes only in the
separate validator. Initialization includes module, signature, input
parameters and first blocks. Emission includes positioning, all adds,
folding, publication and between-block branches. Finish is return insertion,
audit is count plus x fan-out, then verification, printing and destruction
including output storage. Total covers the seven regions, excluding
IPC. A Rust fast count and a C++ traversal need not have identical cost.

The [suite](baseline.sh) starts six pairs of persistent workers per row
family, on CPUs 1 and 3 alternately. Each request creates a fresh graph
in its worker. Warm up 6 times through 4096 requests and twice for larger
cases. Randomize case order per session and reverse each random order
within each successive two pairs. No filtering. Sample units are whole
function groups, never individual dependent instructions. Perturbation
from timers and per-request setup matters most on tiny cases. The
same input order is deliberate across implementations.
