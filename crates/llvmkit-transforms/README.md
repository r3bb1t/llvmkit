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
