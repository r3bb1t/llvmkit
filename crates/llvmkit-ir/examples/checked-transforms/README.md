# Checked IR transformations

This Cargo project builds sample LLVM IR with `llvmkit-ir`, verifies it,
runs a function pass, then verifies and prints the result. It depends only
on the public `llvmkit-ir` crate.

Run from the repository root with Rust 1.96.0.

```sh
cargo +1.96.0 run --locked -p checked-transforms -- spill-invoke
cargo +1.96.0 run --locked -p checked-transforms -- clone-loop
cargo +1.96.0 test --locked -p checked-transforms
```

Add `--before` after the demo name to print the verified input module. Each
command writes LLVM IR to stdout, so you can redirect it to a file or pipe
it to `llvm-as`.

| Demo | What to look for |
|---|---|
| [`spill-invoke`](src/spill_invoke.rs) | The pass inserts a block on the normal edge, spills and reloads the result there, and updates one incoming value of the join PHI. The bypass still supplies 7, and the unwind edge still reaches the landing pad. |
| [`clone-loop`](src/clone_loop.rs) | The pass uses a defined `i1` condition to select between identical computations. The clone has its own loop-carried PHI and debug value, and the exit PHI gains a cloned incoming edge. |

## Coming from LLVM

Each pass implements `FunctionPass::run`, the entry point corresponding
to LLVM's `run(Function &, FunctionAnalysisManager &)`. The pass declares
`ReshapeCfg` to obtain a checked CFG editor. `editor.done()` returns the
framework's report for the edits it observed.

Use `basic_blocks()` to traverse the blocks and `instructions()?` to
admit each block and walk its instructions. `iterative_function` is a separate llvmkit adapter for passes
that need to alternate analysis reads and edits. The two examples each
make one edit phase through `FunctionPass::run`.
