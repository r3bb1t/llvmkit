# Drive function and module passes

Build a diamond-shaped function, run instruction simplification and dead-code elimination, then query dominators and run read-only passes.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The output shows the IR and analysis reports. The source shows how mutating a verified module requires verification again before the next verified-only pass.

[Example source](src/main.rs)
