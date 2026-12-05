# Build typed vectors and arrays

Use Rust types to carry vector and array element types and lengths through the IR builder.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The emitted IR shows operations on fixed-size vectors and arrays. Read the builder calls to see how those shapes flow into their operands.

[Example source](src/main.rs)
