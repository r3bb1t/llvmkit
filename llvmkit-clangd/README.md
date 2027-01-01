# llvmkit-clangd

Lex C-family source in Rust, without a Clang executable or a native LLVM dependency. Use this crate to inspect token boundaries, classify keywords, retain or remove comments, and find the original bytes behind a token.

For LLVM IR (`.ll`), use `llvmkit::asmparser::parse_dynamic` instead. That API returns an IR module; `llvmkit-clangd` returns a token stream and does not parse declarations or expressions. It does not expand macros, resolve includes, or evaluate conditional directives. For example, `#include` remains a hash and a word in the stream rather than loading a header.

## Add the dependency

This guide describes the workspace checkout. If your project's `Cargo.toml` is in a directory next to the `llvmkit` checkout, add:

```toml
[dependencies]
llvmkit-clangd = { path = "../llvmkit/llvmkit-clangd" }
```

Adjust the path relative to your own manifest. Import the crate as `llvmkit_clangd`; it does not come through the `llvmkit` umbrella crate. To open the generated API reference, run this from the `llvmkit` repository root and open `target/doc/llvmkit_clangd/index.html`:

```sh
cargo +1.96.0 doc -p llvmkit-clangd --no-deps
```

## First tokens: read C and classify words

```rust
use llvmkit_clangd::{CStandard, Language, LanguageOptions, TokenKind, cook, lex};

fn main() -> Result<(), llvmkit_clangd::LexError> {
    let options = LanguageOptions::new(Language::C(CStandard::C17));
    let raw = lex("int count;", &options)?;
    assert_eq!(raw.front().kind(), TokenKind::RawIdentifier);

    let cooked = cook(&raw);
    let mut tokens = cooked.tokens();
    assert_eq!(tokens.next().unwrap().kind(), TokenKind::KeywordInt);
    let name = tokens.next().unwrap();
    assert_eq!(name.kind(), TokenKind::Identifier);
    assert_eq!(name.text(), b"count");
    assert_eq!(&cooked.source()[name.span().unwrap().as_range()], b"count");
    assert_eq!(tokens.next().unwrap().kind(), TokenKind::Semicolon);
    Ok(())
}
```

## Choose an input and a stage

| If you have… | Call | Result and lifetime |
|---|---|---|
| `&str`, `&[u8]`, or a buffer you want to keep | `lex(&source, &options)` | `TokenStream<'_, Raw>` borrows the source without copying it. |
| A `String` or `Vec<u8>` you can give up | `lex_owned(source, &options)` | `TokenStream<'static, Raw>` owns the moved buffer. |
| A `File`, `Cursor`, or another `Read` | `lex_reader(reader, &options)` | `TokenStream<'static, Raw>` owns the buffered input; this is not incremental lexing. |

- **Raw**: keeps source spelling and comments. Words are `TokenKind::RawIdentifier`, including words spelled like keywords. Use `source()` and `span()` to relate tokens to the exact input. Whitespace between tokens is not emitted as tokens.
- **Cooked**: `cook(&raw)` cleans flagged spellings, decodes universal character names in identifiers, and classifies keywords using the options captured when lexing. It does not evaluate or unescape literals. It also splits `>>` into `>` and `>` even in C mode; it leaves `<<` and `>>=` unsplit. Use the raw stream when you need the original operator token.
- **Filtered**: `strip_comments(&stream)` returns the same stage without comments. It does not change the surviving tokens' source spans or raw indices. You can filter before or after cooking.

`cook` and `strip_comments` leave their inputs usable. Their results share the backing source and can outlive the parent stream. A result from borrowed input still cannot outlive that input, and a `Token<'_>` cannot outlive the stream it was read from.

```rust
use llvmkit_clangd::{CStandard, Language, LanguageOptions, TokenKind, cook, lex};

let options = LanguageOptions::new(Language::C(CStandard::C17));
let raw = lex("x >> 1", &options).unwrap();
let shift = raw.token(1).unwrap();
assert_eq!(shift.kind(), TokenKind::GreaterGreater);

let cooked = cook(&raw);
for token in cooked.range(1..3).unwrap() {
    assert_eq!(token.kind(), TokenKind::Greater);
    assert_eq!(token.text(), b">");
    assert_eq!(token.span(), shift.span());
    assert_eq!(token.original_index(), shift.original_index());
}
```

## Read tokens and locations

| API | Meaning |
|---|---|
| `tokens()`, `for token in &stream` | Iterate in stream order, excluding EOF sentinels. Use `.rev()` for reverse order. |
| `token(index)`, `range(start..end)` | Zero-based token indices, not byte offsets. `range` is half-open and accepts in-bounds empty ranges. Bad indices, reversed ranges, and out-of-bounds ranges return `None`. |
| `text()`, `span()` | Current spelling bytes and the original half-open byte range, respectively. After cleaning or splitting, their lengths can differ. `span()` is `None` for a sentinel. |
| `index()`, `original_index()` | Position in this stream and position in the raw stream. Filtering can change the former; both halves of a split share the latter. |
| `line()`, `indent()` | Zero-based physical line, counted using LF bytes, and indentation of that line rather than the token's column. A tab adds eight spaces; the stored indent is an eight-bit value. |
| `starts_preprocessor_line()`, `needs_cleaning()` | Logical line-start and raw spelling flags. A leading comment can carry the start flag instead of the following `#`, and a line splice can keep the next physical line part of the same logical line. |
| `previous_token()`, `next_token()`, `next_non_comment()` | Navigate the full stream, even from a token obtained through a subrange. The last method skips comments. |

`front()` on an empty stream returns the end EOF sentinel. Navigation from a real token can reach a sentinel at either end; navigation from a sentinel returns `None`. The start sentinel has no index; the end sentinel's `index()` is `Some(stream.len())`. Neither is returned by normal iteration or indexing.

Input need not be UTF-8. Use `token.text()` for exact bytes and `String::from_utf8_lossy(token.text())` only when you want a human-readable preview. `format!("{token}")` and `format!("{stream}")` produce diagnostic views with escaped spellings, not source text.

## Select a dialect

Pass the language and standard explicitly when you know what the input was compiled as: `Language::C(CStandard::C17)` and `Language::Cpp(CppStandard::Cpp20)` are different modes. `LanguageOptions::default()` selects GNU C++17 lexical defaults, not C.

| Language family | Standard enum | `Unspecified` resolves to |
|---|---|---|
| `C`, `Assembly` | `CStandard` | GNU C17 |
| `ObjectiveC` | `CStandard` | GNU C11 |
| `Cpp`, `ObjectiveCpp`, `Cuda`, `Hip` | `CppStandard` | GNU C++17 |
| `OpenCl` | `OpenClStandard` | OpenCL 1.2 |
| `OpenClCpp` | `OpenClCppStandard` | C++ for OpenCL 1.0 |
| `Hlsl` | `HlslStandard` | HLSL 202x |

These are lexical defaults, not compiler-driver flags. Use `set_feature` before lexing to override an independent option, such as `Trigraphs`, `DollarIdentifiers`, or `MicrosoftExtensions`. Cooking uses the saved options, so changing the original options later does not change an existing stream.

```rust
use llvmkit_clangd::{CStandard, Language, LanguageFeature, LanguageOptions, TokenKind, lex};

let mut options = LanguageOptions::new(Language::C(CStandard::C17));
options.set_feature(LanguageFeature::DollarIdentifiers, false);
let raw = lex(b"$name", &options).unwrap();
assert_eq!(raw.front().kind(), TokenKind::Unknown);
assert_eq!(raw.token(1).unwrap().text(), b"name");
```

## Read, remove comments, and write

```rust
use std::io::Cursor;
use llvmkit_clangd::{CStandard, Language, LanguageOptions, ReadLexError, cook, lex_reader, strip_comments};

fn main() -> Result<(), ReadLexError> {
    let options = LanguageOptions::new(Language::C(CStandard::C17));
    let raw = lex_reader(Cursor::new(b"/* note */int count; // trailing"), &options)?;
    let clean = strip_comments(&cook(&raw));
    let mut output = Vec::new();
    clean.print(&mut output)?;
    assert_eq!(output, b"int count;\n");
    Ok(())
}
```

`print` writes the stream's current spelling bytes with normalized inter-token whitespace and a final LF for nonempty streams. It is not a source round-trip. Open paths yourself and pass the resulting `File` to `lex_reader` when reading from disk.

## Edit C without reformatting it

The crate does not generate C from an AST or from LLVM IR. Write new C as
text, or use token spans to edit an existing source buffer. For example,
replace the first identifier spelled `count` while preserving the original
comment, spaces and line ending:

```rust
use llvmkit_clangd::{CStandard, Language, LanguageOptions, TokenKind, lex};

let options = LanguageOptions::new(Language::C(CStandard::C17));
let mut source = b"int  /* keep */ count;\r\n".to_vec();
let span = {
    let raw = lex(&source, &options).unwrap();
    raw.tokens()
        .find(|token| token.kind() == TokenKind::RawIdentifier && token.text() == b"count")
        .and_then(|token| token.span())
        .unwrap()
};

source.splice(span.as_range(), b"total".iter().copied());
assert_eq!(source, b"int  /* keep */ total;\r\n");
```

For multiple edits, collect nonoverlapping spans before mutating the buffer
and apply them from highest to lowest offset. This is a spelling edit, not a
semantic rename: the lexer does not know which declaration a name refers to.
Use `std::fs::write` to save the edited bytes.

## Handle errors

- `lex` and `lex_owned` return `LexError`. `SourceTooLarge` reports the input byte limit. When reflection is off, reserved OpenCL `^^` produces `OpenClLogicalExclusiveOr`. Its span marks the start of the second caret's physical spelling; with an intervening line splice, that is the splice's backslash.
- `lex_reader` wraps lexer failures in `ReadLexError::Lex` and read failures in `ReadLexError::Io`. A read error after partial input still returns an error, not partial tokens.
- `print` returns `std::io::Result<()>`. A failed write can leave partial output in the writer.
- Unsupported bytes or malformed input can produce `TokenKind::Unknown` rather than an error. For example, an invalid UTF-8 byte is retained as an unknown token outside a comment. A successful lex is not a validity check for the source language.
