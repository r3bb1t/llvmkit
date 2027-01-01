use crate::{LanguageFeature, LanguageOptions, TokenKind, cook, lex, strip_comments};
use std::ops::Range;

/// `clang-tools-extra/clangd/support/Token.h::TokenStream` uses `int main();`.
/// The half-open range and optional sentinel indexing are Rust safety locks.
#[test]
fn navigation_and_ranges_use_full_stream_ordinals() {
    use TokenKind::*;
    let raw = lex(b"int main();", &LanguageOptions::default()).unwrap();
    let stream = cook(&raw);
    let first = stream.front();
    assert_eq!(first.kind(), KeywordInt);
    assert_eq!(first.index(), Some(0));
    let start = first.previous_token().unwrap();
    assert_eq!(start.kind(), EndOfFile);
    assert_eq!(start.span(), None);
    assert_eq!(start.index(), None);
    assert_eq!(start.original_index(), None);
    assert!(start.previous_token().is_none());
    assert!(start.next_token().is_none());
    let last = stream.tokens().next_back().unwrap();
    assert_eq!(last.kind(), Semicolon);
    let end = last.next_token().unwrap();
    assert_eq!(end.kind(), EndOfFile);
    assert_eq!(end.index(), Some(stream.len()));
    assert_eq!(end.line(), 1);
    assert!(stream.token(stream.len()).is_none());
    assert!(end.previous_token().is_none());
    assert!(end.next_non_comment().is_none());
    assert_eq!(
        stream
            .tokens()
            .rev()
            .map(|token| token.kind())
            .collect::<Vec<_>>(),
        [
            Semicolon,
            RightParenthesis,
            LeftParenthesis,
            Identifier,
            KeywordInt
        ]
    );
    let range = stream.range(1..3).unwrap();
    assert_eq!(range.to_string(), "[1,3)");
    assert_eq!(range.len(), 2);
    let mut view = range.into_iter();
    let right = view.next_back().unwrap();
    assert_eq!(right.index(), Some(2));
    assert_eq!(right.next_token().unwrap().kind(), RightParenthesis);
    let left = view.next().unwrap();
    assert_eq!(left.previous_token().unwrap().kind(), KeywordInt);
    assert!(view.next().is_none());
    assert!(view.next_back().is_none());
    assert!(stream.range(5..5).unwrap().is_empty());
    assert!(stream.range(6..6).is_none());
    assert!(stream.range(Range { start: 4, end: 3 }).is_none());
}

/// `clang-tools-extra/clangd/support/Token.cpp::{TokenStream::finalize,stripComments}`:
/// filtering resets the end sentinel to one line after the last stored record.
#[test]
fn eof_only_and_comment_skipping() {
    let options = LanguageOptions::default();
    let empty = lex(b"", &options).unwrap();
    let comment_only = lex(b"\n/* foo */", &options).unwrap();
    let stripped = strip_comments(&comment_only);
    for stream in [&empty, &stripped] {
        assert!(stream.is_empty());
        assert!(stream.range(0..0).unwrap().is_empty());
        let end = stream.front();
        assert_eq!(end.kind(), TokenKind::EndOfFile);
        assert_eq!(end.index(), Some(0));
        assert_eq!(end.line(), 1);
        assert!(end.next_token().is_none());
        let mut bytes = Vec::new();
        stream.print(&mut bytes).unwrap();
        assert_eq!(bytes, b"");
        assert_eq!(
            stream.to_string(),
            "Index               Kind    Line  Text\n"
        );
    }
    let raw = lex(b"/* foo */int a; // more comments", &options).unwrap();
    let semicolon = raw.token(3).unwrap();
    let end = semicolon.next_non_comment().unwrap();
    assert_eq!(end.kind(), TokenKind::EndOfFile);
    assert_eq!(raw.front().next_non_comment().unwrap().text(), b"int");
}

/// Derived print layout cases for `clang-tools-extra/clangd/support/Token.cpp::TokenStream::print`
/// and `support/Lex.cpp::lex`: indent narrowing, LF gaps and spaces where a
/// filtered token used to separate adjacent spelling regions.
#[test]
fn print_normalizes_gaps_but_preserves_byte_spelling() {
    let options = LanguageOptions::default();
    let source = b"  int\tmain();\n\n\tint/**/a;\n    int b;";
    let stream = strip_comments(&cook(&lex(source, &options).unwrap()));
    let mut output = Vec::new();
    stream.print(&mut output).unwrap();
    assert_eq!(output, b"int main();\n        int a;\n    int b;\n");
    let mut source = b"int;\n".to_vec();
    source.extend([b' '; 257]);
    source.push(b'x');
    let stream = lex(&source, &options).unwrap();
    assert_eq!(stream.tokens().next_back().unwrap().indent(), 1);
    output.clear();
    stream.print(&mut output).unwrap();
    assert_eq!(output, b"int;\n x\n");
}

/// Derived from `llvm/include/llvm/Support/Allocator.h::BumpPtrAllocatorImpl::Allocate`
/// and `clang-tools-extra/clangd/support/Token.cpp::TokenStream::print`:
/// separate cleaned spellings are adjacent only if no alignment padding intervenes.
#[test]
fn cleaned_spellings_obey_slab_alignment() {
    let mut options = LanguageOptions::default();
    options.set_feature(LanguageFeature::Trigraphs, true);
    for (source, expected) in [
        (b"??(??)".as_slice(), b"[ ]\n".as_slice()),
        (b"\"??!aaaaa\"??)", b"\"|aaaaa\"]\n"),
    ] {
        let raw = lex(source, &options).unwrap();
        assert!(raw.tokens().all(|token| token.needs_cleaning()));
        let stream = strip_comments(&cook(&raw));
        let mut output = Vec::new();
        stream.print(&mut output).unwrap();
        assert_eq!(output, expected);
    }
}

/// Derived from `clang-tools-extra/clangd/support/Token.cpp::operator<<` and
/// `llvm/lib/Support/StringExtras.cpp::printEscapedString`, with Lexer `utf8-invalid.c`'s bad lead.
#[test]
fn display_escapes_bytes_in_the_upstream_columns() {
    let options = LanguageOptions::default();
    let raw = lex(b"\x82x", &options).unwrap();
    assert_eq!(raw.front().to_string(), "unknown 0:0 \"\\82\" flags=1");
    assert_eq!(
        raw.to_string(),
        concat!(
            "Index               Kind    Line  Text\n",
            "    0:           unknown    0:0   \"\\82\"  flags=1\n",
            "    1:    raw_identifier    0:0   \"x\"\n",
        )
    );
    let string = lex(b"\"\\z\"", &options).unwrap();
    assert_eq!(
        string.front().to_string(),
        "string_literal 0:0 \"\\22\\\\z\\22\" flags=1"
    );
    let mut output = Vec::new();
    raw.print(&mut output).unwrap();
    assert_eq!(output, b"\x82x\n");
}
