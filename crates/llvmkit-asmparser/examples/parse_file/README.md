# Parse and print textual LLVM IR

Read a `.ll` file, parse it, and print the module with llvmkit's assembly writer.

From this directory, run:

```sh
cargo +1.96.0 run --locked -- fixtures/parser_demo.ll
```

The sample input is in `fixtures/parser_demo.ll`. Supply a different path to parse your own IR. Parse errors print a location and a caret.

[Example source](src/main.rs)
