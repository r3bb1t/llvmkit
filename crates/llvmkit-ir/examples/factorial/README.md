# Build factorial with block parameters

Build a factorial loop whose header receives the accumulator and counter as block arguments.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The emitted loop header has a PHI for each block parameter. Compare the output with the [automatic SSA version](../factorial_auto_ssa/README.md).

[Example source](src/main.rs)
