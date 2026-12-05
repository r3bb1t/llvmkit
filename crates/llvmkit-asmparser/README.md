# llvmkit-asmparser

[![crates.io](https://img.shields.io/crates/v/llvmkit-asmparser.svg)](https://crates.io/crates/llvmkit-asmparser)
[![docs.rs](https://docs.rs/llvmkit-asmparser/badge.svg)](https://docs.rs/llvmkit-asmparser)
[![License](https://img.shields.io/crates/l/llvmkit-asmparser.svg)](https://github.com/r3bb1t/llvmkit#license)

Lexer and parser for LLVM textual IR (`.ll`).

The Rust files mirror `llvm/lib/AsmParser/` and `llvm/include/llvm/AsmParser/`
file-for-file: `LLLexer.{h,cpp}` → `ll_lexer.rs`, `LLToken.h` → `ll_token.rs`.
Tracking **LLVM 22.1.4**.

## What's implemented

- **`.ll` lexer** — borrows from a pre-loaded `&[u8]`; tokens carry `Cow<[u8]>`
  payloads that allocate only when an escape sequence actually changes bytes.
- **`.ll` parser** — recursive-descent, one-token lookahead. Produces a
  `Module<_, Unverified>` from `llvmkit-ir`; the module's brand *type* prevents
  cross-module mixing at compile time. Covers `target datalayout` /
  `target triple`, `source_filename`, `module asm`, type definitions, globals,
  declarations, definitions, function attributes/comdats/header operands,
  metadata and debug records, use-list directives, summaries, every shipped
  opcode, and represented `ConstantExpr` forms needed by upstream fixtures,
  including folded vector GEP, bitcast, cast, and select cases. Remaining parser
  work is tracked by the workspace roadmap rather than by empty parser stubs.

Bitcode is out of scope for this crate today; see the workspace
[`README`](https://github.com/r3bb1t/llvmkit#readme) for the roadmap.

## Parser usage

Reach for the closure-free entry points. `parse_dynamic` mints the module for
you and hands back the owned `Module<DynBrand, Unverified>`; `parse_into`
parses into a module you already own — a branded one included
(`Module::branded::<B, _>(name)?`) — and returns it. On failure the module is
dropped along with whatever was parsed into it, so a half-built module never
escapes. The parser takes `&[u8]`, not a path: reading a file is the caller's
job, the same split upstream draws between `lib/AsmParser` and Support's
`MemoryBuffer::getFileOrSTDIN`.

```rust
use llvmkit_asmparser::parse_dynamic;

let m = parse_dynamic("define void @f() {\nentry:\n  ret void\n}\n")?;
let m = m.verify()?;
assert!(m.to_string().contains("define void @f()"));
```

The `parse_assembly` / `parse_assembly_with_name` / `parse_assembly_with_context`
family still takes a closure. That is not a brand restriction: the
`ParsedModule` by-product holds borrowing handles into the module (slot
mapping, summary index), so returning both would be a self-reference. Use these
when you need the slot mapping; use the closure-free forms otherwise.
`parse_assembly` takes `impl AsRef<[u8]>`, so a `&str` source goes straight in —
the separate `parse_assembly_string` it used to need is gone.
`parse_assembly_with_name` is the same closure form under a caller-supplied
module name, in place of `parse_assembly`'s fixed `"<string>"`.

Also public: `parse_type` / `parse_type_at_beginning` / `parse_constant_value`
for single fragments (each with a `_with_slots` twin that threads a
`SlotMapping`), and `parse_summary_index_assembly` for a standalone summary
index.

Every form that reads a whole module has a `_with_config` twin taking a
`ParserConfig` — upstream's `LLParser::Run(UpgradeDebugInfo,
DataLayoutCallback)` parameters plus its `-allow-incomplete-ir` option. The
plain forms run under `ParserConfig::DEFAULT`, which is what `parseAssembly`
passes, so nothing changes unless you ask.

```rust
use llvmkit_asmparser::{ParserConfig, parse_dynamic_with_config};

let config = ParserConfig { allow_incomplete_ir: true, ..ParserConfig::DEFAULT };
let m = parse_dynamic_with_config(
    "define void @f() {\nentry:\n  call void @undefined()\n  ret void\n}\n",
    &config,
)?;
assert!(m.to_string().contains("declare void @undefined()"));
```

What each setting actually selects — and what two of them do not yet — is in
[`docs/divergences.md`](../../docs/divergences.md), entries D11 and D13.

## Lexer usage

```rust
use llvmkit_asmparser::ll_lexer::Lexer;

let mut lex = Lexer::from("@x = i32 42");
while let Some(tok) = lex.next() {
    println!("{:?}", tok.expect("lex error"));
}
```

From a `Read` source, drain it yourself — this crate performs no I/O and ships
no helper for it, matching upstream, where the parser takes a `MemoryBufferRef`
and the file read lives in Support:

```rust
use llvmkit_asmparser::ll_lexer::Lexer;
use std::io::Read;

let mut bytes = Vec::new();
std::fs::File::open("foo.ll")?.read_to_end(&mut bytes)?;
let lex = Lexer::new(&bytes);

// From a path, that whole dance is one call:
let bytes = std::fs::read("foo.ll")?;
let lex   = Lexer::new(&bytes);
```

Run these projects from the workspace root:

- `cargo +1.96.0 run --locked -p lex_file -- crates/llvmkit-asmparser/examples/lex_file/fixtures/demo.ll`
- `cargo +1.96.0 run --locked -p parse_file -- crates/llvmkit-asmparser/examples/parse_file/fixtures/parser_demo.ll`

The parser example prints the round-tripped module via the AsmWriter on
success and a `(line:col)` diagnostic with a caret underline on failure.


## Parser corpus

`tests/parser_corpus.rs` reads `tests/fixtures/parser_corpus_manifest.txt`.
Each row names a fixture — most are byte-for-byte copies of
`llvm/test/Assembler/*.ll`, or one part of a `split-file` container — and the
upstream file it came from, then a status:

- `status=pass` — upstream's `RUN` line accepts it, so the fixture must parse,
  verify, and print, re-parse and print to the same bytes; `expect=<file>`
  also pins the canonical AsmWriter output.
- `status=reject` — upstream runs `not llvm-as` over it, so the parse must
  fail; `error=<text>` pins upstream's `FileCheck` diagnostic, matched as
  `FileCheck` matches it, by containment, and `loc=<line>:<col>` pins where it
  is reported.

The manifest's own header is the full reference, including `config=` and the
two `xfail-*` statuses, which no row uses. A fixture the parser cannot handle
yet gets no row at all: it is classified `blocked-model` in
[`docs/fixture-coverage.md`](../../docs/fixture-coverage.md), which accounts
for every `llvm/test/Assembler` fixture and names the gap each blocked one is
waiting on.

## License

Apache-2.0 WITH LLVM-exception (same as upstream LLVM). See
[`LICENSE`](LICENSE).
