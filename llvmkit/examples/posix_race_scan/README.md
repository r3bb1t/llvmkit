# Scan LLVM IR for possible POSIX data races

The scanner checks worker-to-worker conflicts in a verified textual LLVM IR
module. From this directory, run

```sh
cargo +1.96.0 run --locked -- fixtures/workers.ll
cargo +1.96.0 run --locked -- --entry locked fixtures/workers.ll
cargo +1.96.0 run --locked -- --entry unresolved fixtures/workers.ll
```

The first command reports the store in `@update` reached through `@writer`
and the load in `@reader`. Both touch bytes `0..4` of `@total`. The report
identifies the launch, helper call sites and memory instruction for each
worker. Instruction indexes start at zero and byte ranges exclude the end.
The `locked` entry protects both accesses with the same global mutex and
reports zero possible races. The `unresolved` entry also reports zero, but
lists two unassessed observations. The worker reads through an argument
pointer and calls an opaque function.

To scan your own module, replace `fixtures/workers.ll` with the path to a
self-contained textual `.ll` file. The default entry is `main`. Pass
`--entry NAME` to select the function that launches the workers, using its
IR name without the leading `@`. The CLI writes findings and coverage gaps
to standard output. A completed scan exits successfully even when it reports
a possible race. Input, verification, missing-entry and output errors produce
a diagnostic on standard error and a nonzero exit status.

## What a finding means

The scanner treats distinct launches before the first recognized join as
potentially concurrent, including launches of the same callback. A finding
requires overlapping bytes in the same mutable local global, a possible
write, an ordinary access, and no known common mutex. Loads, stores,
`atomicrmw` and `cmpxchg` supply access evidence. A compare-exchange can
write if its comparison succeeds. The model accepts system-scope atomics.
It assumes that the recognized POSIX declarations resolve to the standard
functions and that their thread and mutex operations succeed.

Call admission checks the call-site and declaration signatures, calling
convention, operand bundles, and explicit argument or return passing
attributes. The worker must have C signature `ptr (ptr)` in the default
address space. The modeled `pthread_t` representations at a join are
`i32`, `i64` and default-address-space `ptr`.

## Where coverage ends

The coordinator and worker helpers are single-block functions. The scanner
follows direct calls to exact worker and helper definitions in instruction
order. It compares fixed, in-bounds byte ranges in initialized, default
address-space local globals using llvmkit's verified memory locations, target
data layout and constant-offset value tracking. It ignores stack slots whose
uses permit SSA promotion. It records unresolved addresses, calls and
synchronization as coverage gaps. If a gap invalidates mutex knowledge, a
subsequent finding identifies that site. A later successful acquisition can
establish protection again. Unassessed loads and fences preserve held mutexes.
A recursive edge in a straight-line call chain ends that path while preserving
accesses observed before the edge.

The model does not correlate thread handles with joins, bind pointer arguments
across calls, explore branches or recursive calls, or check coordinator-to-worker
conflicts. Post-join launches, coordinator memory effects after a known launch,
and nested thread operations are reported as unassessed. A zero count applies
to the modeled worker pairs. The gap count describes the unassessed observations.

## Implementation

`race::analyze` takes a verified read and returns branded launch, access and
gap evidence. Findings borrow the two witnesses and are enumerated on demand.
The text renderer resolves symbols and writes diagnostics separately. The
cross-worker comparison uses global identity and byte ranges because llvmkit's
alias queries are scoped to a single function. The walker resolves calls at
their instruction sites so each helper inherits the calling worker's current
mutex state. An opaque call remains a gap because a memory-effect summary
alone cannot establish which POSIX operations it performs.
