# Build integer truncation and addition

Build a function that truncates 64-bit inputs to 32 bits and adds them, alongside a small `main` with a `noundef` return attribute.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The output shows `trunc i64 ... to i32` and the additions in `@add`. The separate `@main` returns a constant.

[Example source](src/main.rs)
