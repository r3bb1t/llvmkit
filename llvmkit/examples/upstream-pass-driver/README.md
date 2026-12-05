# Run an upstream optimizer fixture

Run a textual pass pipeline against LLVM IR. The upstream fixture runner uses this adapter for its `opt` invocations.

From this directory, run:

```sh
printf 'define void @f() { ret void }\n' | cargo +1.96.0 run --locked -- -S -passes=no-op-module
```

The command reads IR from stdin and prints the verified result. The [transform crate README](../../../crates/llvmkit-transforms/README.md) shows how to run the original upstream FileCheck assertions against the adapter.

[Example source](src/main.rs)
