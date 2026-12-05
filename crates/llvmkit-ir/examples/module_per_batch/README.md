# Build and hand off one module per batch

Compile and verify three modules in sequence, handing each one to a consumer by value.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

The output prints each batch's module and shows that a later module refuses an ID from an earlier batch, even when both use the same named brand.

[Example source](src/main.rs)
