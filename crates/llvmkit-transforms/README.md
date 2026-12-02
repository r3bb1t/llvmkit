# llvmkit-transforms

Scalar transformations and the built-in textual pipeline registry for
[llvmkit](https://github.com/r3bb1t/llvmkit), an independent Rust implementation
of LLVM. The crate uses the typed runners, analysis managers and capability
editors from `llvmkit-ir`.

Use `llvmkit_transforms::dce()` with `llvmkit_ir::run_function_pass` when you
already have the function's branded ID. Use
`llvmkit_transforms::parse_module_pass_pipeline("function(dce)")` to build a
pipeline from text. The umbrella crate exposes both under
`llvmkit::transforms`.

The behavioral reference is LLVM 22.1.4. The
[DCE completion plan](https://github.com/r3bb1t/llvmkit/blob/feature-71/memory-alias-architecture/docs/design/dce-port-completion.md)
records the remaining parity work.

## Source layout

The source folders follow LLVM's library groups, using Rust filenames for
the corresponding header and implementation. Place new ports in the matching
group.

| LLVM source group | Rust source folder | Example |
|---|---|---|
| `llvm/lib/Transforms/Scalar` | `src/scalar/` | `DCE.cpp` → `dce.rs` |
| `llvm/lib/Transforms/Utils` | `src/utils/` | `PromoteMemoryToRegister.cpp` → `promote_memory_to_register.rs` |
| `llvm/lib/Passes` | `src/passes/` | `PassBuilder.cpp` → `pass_builder.rs` |

The mem2reg pass entry belongs in `src/utils/mem2reg.rs`, matching
`Transforms/Utils/Mem2Reg.cpp`. SROA belongs in `src/scalar/sroa.rs`.

## Strict upstream tests

From the workspace root, with LLVM FileCheck installed:

```sh
cargo +1.96.0 build --release -p llvmkit-transforms --example upstream-pass-driver
python3 crates/llvmkit-transforms/tests/upstream_pass_parity.py \
  --optimizer target/release/examples/upstream-pass-driver \
  --filecheck FileCheck
```

The runner executes the unmodified LLVM 22.1.4 fixtures in `tests/upstream/`.
It uses the original optimizer arguments, redirections, and FileCheck
prefixes. Missing passes, unsupported options, and output mismatches fail
the run. Paths relative to `tests/upstream/` may be supplied to run selected
fixtures. To check the reference, pass the path to LLVM 22.1.4 `opt` as
`--optimizer`. CI runs the same command in the **Strict upstream optimizer
tests** job. Cargo unit and integration tests run separately.
