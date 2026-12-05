# Query global memory effects

Parse a bundled module and query global memory effects across direct and indirect calls.

From this directory, run:

```sh
cargo +1.96.0 run --locked
```

Compare the results for `@counter`, `@untouched`, and `@published`. The example also checks one concrete load against a call's memory effects.

[Example source](src/main.rs)
