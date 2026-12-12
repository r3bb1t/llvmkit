# M4 checked naming attribution

The controlled builds used the originally reviewed implementation at
`1f1e023532ca6c65421746fc0438d015e9928f94`, Rust 1.96.0, and the workspace
release optimization level of 1. The repository's
`docs/design/ownership-feasibility/measure.rs` and workload sizes were
identical for each build. Both sides of the scoped pair used the scoped
workload. Timing pairs alternated order on logical CPU 2. Use-list,
LLVM 22.1.4 verification, and exact emitted-text comparisons ran before
timing. Allocation counts came from GNU time with glibc's `libmemusage.so`
outside the timing samples.

| Candidate change | Comparison | Ordinary arithmetic ratio, upper bound | Scoped arithmetic ratio, upper bound | Scoped instrumentation ratio, upper bound |
|---|---|---:|---:|---:|
| Preallocated string and generic `write!` | Original checked implementation | 1.0402, 1.0562 | 1.0154, 1.0468 | 1.0101, 1.0248 |
| Keep a vacant symbol-table entry and construct the new value with the selected name | Original checked implementation | 0.8825, 0.8933 | 0.8720, 0.8907 | 0.9997, 1.0583 |
| Format into a stack ASCII array and copy with `String::extend` | Vacant-entry implementation | 1.1398, 1.1832 | 1.1614, 1.1949 | 1.0002, 1.0447 |
| Format in an `itoa::Buffer` and allocate the exact combined spelling | Vacant-entry implementation | 0.9056, 0.9278 | 0.9186, 0.9246 | 0.9962, 1.0346 |

The bounds are one-sided, paired bootstrap 95% upper bounds for the
median. The allocation-only changes all made the same reduction in
allocation calls, from 1,200,850 to 921,662 on arithmetic and from
1,261,508 to 1,060,034 on scoped instrumentation. The publication-only
change left the allocation counts intact. Different series ran under
different ambient load. The paired ratios from each series are the
comparison, and the absolute medians across rows are unsuitable for
inferring the combined result.

The public builder still validates the requested name and emits
immediately. The table loan keeps the selected vacancy until the same
write publishes its actual instruction slot. Successful publication
advances the shared suffix counter. A refused write leaves the table
unchanged. This eliminates the repeated probe for a selected suffix
and saves fetching the new arena slot again to update its name.
Formatting with `itoa` avoids a temporary digits allocation and growth
of a separately allocated prefix. The crate already appeared in the
workspace lockfile through test tooling.

GNU gprofng 2.44 provided a sparse profile of the original checked path.
In arithmetic, `prepare_local_name` accounted for 11 ms of a 90 ms
weighted sample total, of which 9 ms resolved to spelling generation
and its allocator children and 2 ms resolved to name lookup. Another
4 ms resolved to `FreshValueName::install`, split between insertion and
cloning. In scoped instrumentation, preparation and publication
accounted for 4 ms each out of a 77 ms weighted sample total. The
predecessor lookup used by insertion-geometry checking accounted for
another 3 ms. These are sample weights and include child time. The
paired runs isolate the write and formatting costs from the rest of the
profile. The original optimized `prepare_local_name` has a short byte
scan for the NUL check on the benchmark names. The controlled builds
kept that check.

```sh
taskset -c 2 gprofng collect app -p hi -a off -o arithmetic.er \
  ./original_checked arithmetic 2700
taskset -c 1 gprofng collect app -p hi -a off -o scoped-instrument.er \
  ./original_checked scoped-instrument 10000
gprofng display text -callers arithmetic.er
gprofng display text -callers scoped-instrument.er
```

The CSV files are the raw paired measurements. The variant runner
evaluates the repository's existing `measure.py` with each workload's
left case set to the same case as its right side. Both binaries are
built with support for scoped cases. Use the existing runner unchanged
for integrated feasibility comparisons against the pre-slice baseline.

```sh
LD_LIBRARY_PATH="$M4_LLVM_LIB" python3 -c '
import runpy
module = runpy.run_path("docs/design/ownership-feasibility/measure.py")
main = module["main"]
main.__globals__["WORKLOADS"] = tuple(
    (head, head, repeats) for _, head, repeats in module["WORKLOADS"]
)
main()
' "$LEFT_BINARY" "$RIGHT_BINARY" "$M4_LLVM_BIN" "$M4_RESULTS" \
  --cpu 2 --pairs 24 --time "$GNU_TIME" \
  --case arithmetic --case scoped --case scoped-instrument
```
