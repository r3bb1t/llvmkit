# Build an add function

Build a small function with a typed signature and emit its LLVM IR.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The output defines `@add(i32, i32)`. Its entry block adds the two parameters and returns the sum.

[Example source](src/main.rs)
