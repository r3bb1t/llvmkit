# Build an atomic counter and switch

Build two functions that demonstrate atomic operations and switch construction.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

Look for the release/acquire fences around `atomicrmw add` in `@atomic_inc`, and the three arithmetic cases in `@dispatch`.

[Example source](src/main.rs)
