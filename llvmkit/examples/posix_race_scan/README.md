# Scan LLVM IR for possible POSIX data races

This example reads and verifies one text IR module through llvmkit. It reports
conflicting worker accesses and gaps in its analysis. From this directory, run:

```sh
cargo +1.96.0 run --locked -- fixtures/workers.ll
cargo +1.96.0 run --locked -- --entry locked fixtures/workers.ll
```

The first run reports a possible race on `@total`. It identifies the launches
in `@main`, the store in `@update` reached through `@writer`, and the load
in `@reader`. Positions are zero-based instruction indexes. The `locked`
entry protects both accesses with the same mutex, so the pair is filtered.
The `atomic` entry shows two atomic accesses to the same global, which also
produce no finding. The fixture is analyzed as IR.

The scanner models launches through direct `pthread_create` calls before
the first `pthread_join` in a single-block coordinator. It assumes these
symbols resolve to POSIX functions and that thread and mutex operations
succeed. It follows exact, single-block worker definitions and their direct
helpers. It compares direct loads and stores of whole local `i32` globals
and tracks direct `pthread_mutex_lock` and `pthread_mutex_unlock` calls on
the same global mutex. A possible race means two modeled workers access the
same object, at least one access writes, at least one is non-atomic, and
the accesses have no known common mutex.

Launches after a join, calls without a modeled body, recursion,
branching worker bodies, and unresolved addresses appear as unassessed.
The scanner has no model for coordinator accesses, other POSIX
synchronization, or input-dependent control flow. A report with zero
findings applies only to the accesses covered by this model.
