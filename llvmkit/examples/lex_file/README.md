# Lex textual LLVM IR

Read a `.ll` file and print tokens with source positions.

From this directory, run:

```sh
cargo +1.96.0 run --locked -- fixtures/demo.ll
```

The sample input is in `fixtures/demo.ll`. Supply a different path to lex your own IR. Lexing errors print a location and a caret.

[Example source](src/main.rs)
