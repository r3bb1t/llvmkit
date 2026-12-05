# Build a function over Rust struct schemas

Use `#[derive(IrStruct)]` to build LLVM structs and a typed function from nested Rust structs.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The emitted `@normalize_window_placement` reads nested fields and rebuilds the aggregate. Follow the Rust field names into the emitted `extractvalue` and `insertvalue` instructions.

[Example source](src/main.rs)
