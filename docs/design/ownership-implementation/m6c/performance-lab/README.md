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
