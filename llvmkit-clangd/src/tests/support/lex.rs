use crate::{
    CStandard, CppStandard, Language, LanguageOptions, Span, TokenKind, TokenStream, cook, lex,
    strip_comments,
};

fn kinds<Stage>(stream: &TokenStream<'_, Stage>) -> Vec<TokenKind> {
    stream.tokens().map(|token| token.kind()).collect()
}

/// `clang/unittests/Tooling/Syntax/TokensTest.cpp::TokenCollectorTest.RawMode`:
/// the whole-input kind sequence and identifier spelling, not Tooling's range cases.
#[test]
fn raw_mode_whole_inputs() {
    use TokenKind::*;
    let options = LanguageOptions::default();
    let raw = lex(b"int main() {}", &options).unwrap();
    assert_eq!(
        kinds(&raw),
        [
            RawIdentifier,
            RawIdentifier,
            LeftParenthesis,
            RightParenthesis,
            LeftBrace,
            RightBrace
        ]
    );
    let cooked = cook(&raw);
    assert_eq!(
        kinds(&cooked),
        [
            KeywordInt,
            Identifier,
            LeftParenthesis,
            RightParenthesis,
            LeftBrace,
            RightBrace
        ]
    );
    assert_eq!(cooked.token(1).unwrap().text(), b"main");
    let raw = lex(b"/* foo */int a; // more comments", &options).unwrap();
    assert_eq!(
        kinds(&raw),
        [Comment, RawIdentifier, RawIdentifier, Semicolon, Comment]
    );
    assert_eq!(raw.front().text(), b"/* foo */");
    assert_eq!(
        raw.tokens().next_back().unwrap().text(),
        b"// more comments"
    );
    let stripped = strip_comments(&cook(&raw));
    assert_eq!(kinds(&stripped), [KeywordInt, Identifier, Semicolon]);
    assert_eq!(stripped.token(1).unwrap().text(), b"a");
    assert_eq!(stripped.token(1).unwrap().original_index(), Some(2));
}

/// `clang/unittests/Tooling/Syntax/TokensTest.cpp::TokenCollectorTest.SpecialTokens`:
/// the multiline `int` spelling and kind, without the macro-concatenation case.
#[test]
fn special_token_cleaning_preserves_origin() {
    let source = b"i\\\nn\\\nt";
    let raw = lex(source, &LanguageOptions::default()).unwrap();
    let token = raw.front();
    assert_eq!(token.kind(), TokenKind::RawIdentifier);
    assert_eq!(token.text(), source);
    assert!(token.needs_cleaning());
    assert_eq!(token.span(), Some(Span::new(0, 7)));
    let cooked = cook(&raw);
    let cleaned = cooked.front();
    assert_eq!(cleaned.kind(), TokenKind::KeywordInt);
    assert_eq!(cleaned.text(), b"int");
    assert!(!cleaned.needs_cleaning());
    assert_eq!(cleaned.span(), token.span());
    assert_eq!(cleaned.original_index(), Some(0));
    assert_eq!(cleaned.line(), token.line());
    assert!(token.needs_cleaning());
}

/// `clang-tools-extra/clangd/support/Token.h::LexFlags::StartsPPLine`:
/// escaped directive and a directive preceded by a leading comment.
#[test]
fn preprocessor_line_flags_survive_cooking_and_filtering() {
    let source = b"#define X(error) \\\n#error // not a directive!\n/*comment*/ #include <foo.h>";
    let raw = lex(source, &LanguageOptions::default()).unwrap();
    let hash_flags = |raw_tokens: crate::Tokens<'_>| {
        raw_tokens
            .filter(|token| token.kind() == TokenKind::Hash)
            .map(|token| token.starts_preprocessor_line())
            .collect::<Vec<_>>()
    };
    assert_eq!(hash_flags(raw.tokens()), [true, false, false]);
    let leading_comment = raw
        .tokens()
        .find(|token| token.text() == b"/*comment*/")
        .unwrap();
    assert!(leading_comment.starts_preprocessor_line());
    let cooked = cook(&raw);
    assert_eq!(hash_flags(cooked.tokens()), [true, false, false]);
    assert_eq!(
        hash_flags(strip_comments(&cooked).tokens()),
        [true, false, false]
    );
}

/// `clang/test/Lexer/cxx2a-spaceship.cpp` (`preprocess5`, `preprocess6`):
/// compare only the raw operator spellings, not `ID` expansion. `support/Lex.cpp::cook`
/// specifies the Rust stage boundary and split origin; `<=>` follows `Lexer::LexTokenInternal`.
#[test]
fn split_right_shift_and_select_spaceship_by_mode() {
    use TokenKind::*;
    let fixture = include_bytes!("../fixtures/upstream/clang/test/Lexer/cxx2a-spaceship.cpp");
    let right_shift = fixture
        .windows(b"ID(>>)".len())
        .find(|window| *window == b"ID(>>)")
        .unwrap();
    let shift_assign = fixture
        .windows(b"ID(>>=)".len())
        .find(|window| *window == b"ID(>>=)")
        .unwrap();
    for language in [
        Language::C(CStandard::C17),
        Language::Cpp(CppStandard::Cpp17),
        Language::Cpp(CppStandard::Cpp20),
    ] {
        let options = LanguageOptions::new(language);
        let raw = lex(&right_shift[3..5], &options).unwrap();
        assert_eq!(kinds(&raw), [GreaterGreater]);
        let cooked = cook(&raw);
        assert_eq!(kinds(&cooked), [Greater, Greater]);
        for (index, token) in (&cooked).into_iter().enumerate() {
            assert_eq!(token.index(), Some(index));
            assert_eq!(token.original_index(), Some(0));
            assert_eq!(token.span(), raw.front().span());
            assert_eq!(token.text(), b">");
        }
        assert_eq!(
            kinds(&cook(&lex(&shift_assign[3..6], &options).unwrap())),
            [GreaterGreaterEqual]
        );
        assert_eq!(kinds(&cook(&lex(b"<<", &options).unwrap())), [LessLess]);
    }
    let cpp17 = LanguageOptions::new(Language::Cpp(CppStandard::Cpp17));
    let cpp20 = LanguageOptions::new(Language::Cpp(CppStandard::Cpp20));
    assert_eq!(kinds(&lex(b"<=>", &cpp17).unwrap()), [LessEqual, Greater]);
    assert_eq!(kinds(&lex(b"<=>", &cpp20).unwrap()), [Spaceship]);
}

/// Derived from `clang-tools-extra/clangd/support/Lex.cpp::cook`'s split after cleaning:
/// physical location and start flag stay copied to each split half.
#[test]
fn split_spliced_shift_keeps_shared_metadata() {
    let source = b"\t>\\\n>";
    let raw = lex(source, &LanguageOptions::new(Language::C(CStandard::C17))).unwrap();
    let origin = raw.front();
    assert_eq!(origin.kind(), TokenKind::GreaterGreater);
    assert_eq!(origin.text(), &source[1..]);
    assert!(origin.needs_cleaning());
    assert_eq!(origin.line(), 0);
    assert_eq!(origin.indent(), 8);
    assert!(origin.starts_preprocessor_line());
    let cooked = cook(&raw);
    for token in &cooked {
        assert_eq!(token.span(), Some(Span::new(1, 5)));
        assert_eq!(token.original_index(), Some(0));
        assert_eq!(token.kind(), TokenKind::Greater);
        assert_eq!(token.line(), origin.line());
        assert_eq!(token.indent(), origin.indent());
        assert!(token.starts_preprocessor_line());
        assert!(!token.needs_cleaning());
    }
    let mut output = Vec::new();
    cooked.print(&mut output).unwrap();
    assert_eq!(output, b">>\n");
}
