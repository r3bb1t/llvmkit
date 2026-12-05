# Generate a replay wrapper with global reset

This example reads one self-contained textual IR module, verifies it, and
generates a wrapper around a defined C-ABI `i32 @step(i32)`. It queries
`GlobalsModRefAnalysis` for the effects of the entry point and its callees.
The report goes to standard error. The verified IR goes to standard output.

Choose the wrapper that matches your test driver.

| Mode | Generated function | Result |
|---|---|---|
| `replay` | `i32 @reset_replay(i32)` | Returns the output of `step`. |
| `check` | `i32 @reset_replay(i32, i32)` | Returns zero when the output matches the second argument and one otherwise. |

Both wrappers restore selected globals to their IR initializers immediately
before calling `step`. The report lists each global and the reason it is
reset or skipped. The example restores ordinary local `i32` globals with a
literal initializer and a reported write effect. Unknown writes, thread-local
storage, and other unsupported globals may retain state. The reset uses the
IR initializer as its baseline. Use a single-threaded test driver and inputs
with no external state dependencies when checking repeatability.

From this directory, generate the wrapper and compile the result with Clang:

```sh
cargo +1.96.0 run --locked -- --wrapper replay fixtures/state.ll > /tmp/reset-replay.ll
clang /tmp/reset-replay.ll fixtures/driver.c -o /tmp/reset-replay
/tmp/reset-replay
/tmp/reset-replay repeated
```

Both runs print `24`. The second calls the wrapper with input `1` before
replaying input `4` in the same process. For check mode, change `replay` to
`check` and add `-DCHECK` to the Clang command. The driver then checks both
a matching and a mismatching result.

To supply a Clang-generated module, export a compatible `int step(int)`
entry point without special ABI attributes. Emit textual IR for the
self-contained source with
`clang -S -emit-llvm -O0 -Xclang -disable-O0-optnone source.c -o source.ll`
and pass `source.ll` in place of the fixture. The disabled `optnone`
attribute lets the example obtain body summaries at `-O0`.
Clang handles compilation and linking.

## Trace memory accesses from an input entry

```sh
cargo +1.96.0 run --locked -- --report-only --entry receive fixtures/access_report.ll
```

The report walks exact, direct definitions reachable from the selected
function. It prints call edges and memory operations with zero-based block
and instruction positions. A named global means the IR gives the access a
recognizable base object. An indirect call, a declaration, or an access
whose base pointer cannot be identified stays visible as unresolved or
opaque. Each function is visited once, so recursion does not repeat rows.

The traversal starts at the function you name. It follows control flow
and calls, with branch decisions treated as possible. It does not track
which instructions depend on individual input bytes. Callback graph edges
without a call-site location appear as evidence gaps. Race status is
unassessed. A POSIX race analysis needs worker lifetimes from
`pthread_create` and `pthread_join`, mutex identity and lock ordering,
and evidence that conflicting accesses can reach the same byte range
without a happens-before ordering.
