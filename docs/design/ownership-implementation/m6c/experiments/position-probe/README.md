# Can Rust distinguish two insertion positions without a fresh guard per block?

An isolated Rust 2024 experiment for llvmkit. No llvmkit dependency, backend, production patch or verifier.

## Result

In this model a writer borrows the entire function exclusively, binds one append-only target, and cannot move its cursor. Each function has a unique, invariant identity obtained from a caller-owned generativity guard. Each available value carries that identity and an invariant lifetime tied to the writer's exclusive loan. This lifetime is independent of the short borrow used by an individual call to int_add.

1. Save a typed ID with value.id() before switching writers. The ID carries the function identity but has no position lifetime.
2. On another writer, available(id) checks whether the definition is usable there. A function argument, a literal, a preceding local definition or an ordinary result in the fixed entry block is admitted. A block input is accepted only in its own block. The test deliberately rejects other cross-block uses for lack of evidence, even where a general dominator analysis could allow them.
3. Reuse an admitted value and its results directly until the writer loan ends. int_add appends immediately and only returns an allocation error in this model. Branches and returns consume the owning builder. On trace allocation failure they return the open block with the error.
4. A scoped helper on the same writer can return an ID through with_value, or a proven result through with_result. The latter requires an available result from the scoped writer and internally projects it back to the same append point. Arbitrary IDs cannot take this route.

Keeping a proof and trying to use it after borrowing the same function again fails with E0499, even if the second writer is for the same block. In contrast, the separate weak.rs model accepts an invalid use. When writers borrow different fields of a single function, Rust can choose the same lifetime for both. Invariance by itself does not give each block a unique identity. Do not generalize this result to multiple simultaneous block writers, mutable insertion points or an independently replaceable backing graph.

## Evidence

- src/lib.rs holds the small trace model. It has only i32 and i64 value constructors and fixes the function return and block input types to i64.
- src/main.rs exercises runtime discovery, a register map, a two-path join, repeated ordinary loans, nested helpers and scoped projections. It counts explicit availability checks and append events. Assertions are test-only.
- check.py generates 28 pairs of near-neighbors, tests each acceptance and checks the diagnostic class for each refusal. It runs the positive scenarios and the counterexample in weak.rs. To see the generated files, inspect target/<toolchain>/fixtures after running.
- results/ contains output from the two compilers and selected diagnostics. The byte counts apply to these builds on x86_64 Linux. They are not measurements of llvmkit.

## Reproduce

Run these commands from the extracted directory with Python 3 and rustup. The recorded stable release was Rust 1.101.0. Using stable on a later date can change the diagnostics. Cargo needs access to the locked generativity 1.2.1 package on its first run.

    python3 check.py 1.96.0
    python3 check.py 1.101.0

## Boundaries

The safe Rust probe forbids unsafe code. It uses the same generativity 1.2.1 dependency as the preceding owner experiment. Its external macro uses unsafe internally. The caller mints one guard per function outside the lifting loop. There is no guard per block, writer or instruction. The function, its IDs and their maps stay inside that owner's scope. The caller may use normal functions and move the state inside that scope.

These are compilation controls and an append-only simulation. The model omits general dominance, edge-defined results, arbitrary mutation, full SSA and PHI semantics, folding, publishing a completed function, interruption handling and general resource guarantees. Split records a two-way fork with identical initial arguments, without a branch condition. Tests do not establish soundness of any production API.
