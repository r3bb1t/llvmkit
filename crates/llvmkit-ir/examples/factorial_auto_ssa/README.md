# Build factorial with automatic SSA

Use `SsaBuilder` to define and read loop variables. Sealing the blocks completes their PHIs.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The output matches the [block-parameter factorial](../factorial/README.md). The existing byte-for-byte test checks that agreement.

[Example source](src/main.rs)
