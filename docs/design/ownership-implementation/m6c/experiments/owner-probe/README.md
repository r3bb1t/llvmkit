# Function identity and independent builders

An isolated Rust 1.96 experiment for the llvmkit M6C design discussion. The library stores a tiny event trace. No repository sources or LLVM runtime are involved.

## Reproduce

Use Python 3 and rustup with Rust 1.96.0. Run `python3 check.py` from this folder. Cargo uses the pinned dependency in Cargo.lock. It needs registry access on the first run unless already cached. The test writes generated Rust cases and their diagnostics to `target/fixtures/`. No code changes are required.

## Read the evidence

- `src/lib.rs` contains the owner model. A caller supplies a single-use `Guard<'f>`. A function, value, open block and destination share an invariant `Id<'f>`. There is no runtime comparison, registry or numeric owner ID. The trace uses ordinary indices within each function.
- `src/main.rs` exercises two simultaneously live owner values from one factory, runtime discovery, checked map lookup, repeated loans, ordinary helpers and local scoped access. A separate control uses an i64 helper, an i32 branch input and a bool return in the same function.
- `check.py` pairs each rejected case with a compiling case and checks the rustc diagnostic category. Inspect `results.txt` and `diagnostics/` for the recorded results.
- The writer projection cannot fail. The trace explicitly uses `Vec::try_reserve` on append. Only the test driver uses assertions. The sizes are static observations for one target, not a performance benchmark.
- `Arithmetic` knows the function identity and its short borrow. `int_add` requires one integer type shared by both operands. `Branch::to` takes its argument type from a one-input label. Only `Return` retains the function's return type. Both ways to terminate consume the unique open block, returning it with the allocation error on failure. Dropping an open block without finishing is possible. No function finalization is modeled.

## Limits

A fresh guard created in the caller allows an ordinary helper to return an owned lifter. A guard created inside the helper cannot escape it. A single map can hold arbitrarily many blocks of one such function. Different functions' branded blocks cannot share a homogeneous map of that type. Errors for cross-owner uses can refer to the guard declaration.

The model and harness use `#![forbid(unsafe_code)]` in the Rust fixtures. The external generativity 1.2.1 macro relies on unsafe operations and drop timing internally. No dependency was added to llvmkit. These tests are evidence for the explored cases, not a proof of the dependency or an endorsement for production.

The explicit missing-dominance control **compiles**. A block parameter typed for this function can still be unavailable where it is used. Cargo and rustc here test only parent identity, borrowing, local operation constraints and selected authority transitions. This model does not implement dominance, verification, folding, liveness under arbitrary edits, interruption recovery or a complete allocator policy.
