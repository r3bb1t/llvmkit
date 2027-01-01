use llvmkit_clangd::{
    CStandard, Language, LanguageOptions, TokenKind, cook, lex_reader, strip_comments,
};
use std::io::Cursor;

/// `clang/unittests/Tooling/Syntax/TokensTest.cpp::TokenCollectorTest.RawMode`:
/// the whole commented input and its kind sequence, through the Rust reader,
/// iterator and writer rather than Tooling's token-range API.
#[test]
fn reader_to_tokens_to_writer() {
    let options = LanguageOptions::new(Language::C(CStandard::C17));
    let raw = lex_reader(Cursor::new(b"/* foo */int a; // more comments"), &options).unwrap();
    let stream = strip_comments(&cook(&raw));
    let mut tokens = (&stream).into_iter();
    assert_eq!(tokens.next().unwrap().kind(), TokenKind::KeywordInt);
    let identifier = tokens.next().unwrap();
    assert_eq!(identifier.kind(), TokenKind::Identifier);
    assert_eq!(identifier.text(), b"a");
    assert_eq!(tokens.next().unwrap().kind(), TokenKind::Semicolon);
    assert!(tokens.next().is_none());
    let mut output = Vec::new();
    stream.print(&mut output).unwrap();
    assert_eq!(output, b"int a;\n");
}
