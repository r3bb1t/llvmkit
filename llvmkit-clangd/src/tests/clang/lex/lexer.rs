use crate::TokenKind::{
    AtSign, CaretCaret, CharacterConstant, ColonColon, Comment, EndOfFile, Equal, EqualEqual,
    Greater, GreaterGreater, GreaterGreaterGreater, Hash, HashAt, HashHash, Identifier, LeftBrace,
    LeftSquareBracket, Less, LessLess, LessLessLess, NumericConstant, Period, Plus, QuestionMark,
    RawIdentifier, RightBrace, RightSquareBracket, Semicolon, Star, StringLiteral, Unknown,
    Utf8CharacterConstant, Utf16CharacterConstant, WideStringLiteral,
};
use crate::{
    CStandard, CppStandard, HlslStandard, Language, LanguageFeature, LanguageOptions, LexError,
    OpenClStandard, Span, TokenKind, TokenStream, cook, lex, strip_comments,
};

type ExpectedToken<'source> = (TokenKind, u32, &'source [u8], bool);

fn fragment<'source>(fixture: &'source [u8], expected: &[u8]) -> &'source [u8] {
    fixture
        .windows(expected.len())
        .find(|window| *window == expected)
        .expect("verbatim input substring from upstream fixture")
}

fn tail<'source>(fixture: &'source [u8], expected: &[u8]) -> &'source [u8] {
    let prefix = fixture
        .strip_suffix(expected)
        .expect("verbatim fixture tail");
    &fixture[prefix.len()..]
}

fn assert_eof<Stage>(stream: &TokenStream<'_, Stage>) {
    let eof = stream.tokens().next_back().map_or_else(
        || stream.front(),
        |last| last.next_token().expect("end EOF after the final token"),
    );
    assert_eq!(eof.kind(), EndOfFile);
    assert_eq!(eof.text(), b"");
    assert_eq!(eof.span(), None);
}

fn assert_tokens<Stage>(stream: &TokenStream<'_, Stage>, expected: &[ExpectedToken<'_>]) {
    assert_eq!(stream.len(), expected.len());
    for (token, &(kind, start, text, needs_cleaning)) in stream.tokens().zip(expected) {
        let end = start + u32::try_from(text.len()).expect("short test spelling");
        assert_eq!(token.span(), Some(Span::new(start, end)), "{text:?}");
        assert_eq!(token.kind(), kind, "at byte {start}");
        assert_eq!(token.text(), text, "at byte {start}");
        assert_eq!(token.needs_cleaning(), needs_cleaning, "at byte {start}");
    }
    assert_eof(stream);
}

fn assert_raw(source: &[u8], options: &LanguageOptions, expected: &[ExpectedToken<'_>]) {
    assert_tokens(&lex(source, options).expect("raw lexing"), expected);
}

fn assert_cooked_spellings(raw: &TokenStream<'_, crate::Raw>, expected: &[(TokenKind, &[u8])]) {
    let cooked = cook(raw);
    assert_eq!(cooked.len(), expected.len());
    assert_eq!(cooked.len(), raw.len());
    for ((before, after), &(kind, spelling)) in raw.tokens().zip(&cooked).zip(expected) {
        assert_eq!(after.kind(), kind, "original bytes {:?}", before.text());
        assert_eq!(after.text(), spelling, "original bytes {:?}", before.text());
        assert_eq!(after.span(), before.span());
        assert_eq!(after.original_index(), before.original_index());
        assert_eq!(after.line(), before.line());
        assert_eq!(
            after.starts_preprocessor_line(),
            before.starts_preprocessor_line()
        );
        assert!(!after.needs_cleaning());
    }
    assert_eof(&cooked);
}

fn c(standard: CStandard) -> LanguageOptions {
    LanguageOptions::new(Language::C(standard))
}

fn cpp(standard: CppStandard) -> LanguageOptions {
    LanguageOptions::new(Language::Cpp(standard))
}

/// `clang/test/Lexer/Inputs/bom-directives.c`; raw projection of
/// `clang/lib/Lex/Lexer.cpp::Lexer::InitLexer` and `Lexer::LexTokenInternal`.
/// The BOM occupies physical bytes and directives remain lexical tokens.
#[test]
fn initial_bom_preserves_directive_offsets() {
    let source = include_bytes!("../../fixtures/upstream/clang/test/Lexer/Inputs/bom-directives.c");
    let raw = lex(source, &c(CStandard::C17)).unwrap();
    assert_tokens(
        &raw,
        &[
            (Hash, 3, b"#", false),
            (RawIdentifier, 4, b"ifdef", false),
            (RawIdentifier, 10, b"TEST", false),
            (Unknown, 14, b"\\", false),
            (RawIdentifier, 15, b"n", false),
            (Hash, 17, b"#", false),
            (RawIdentifier, 18, b"include", false),
            (Less, 26, b"<", false),
            (RawIdentifier, 27, b"string", false),
            (Greater, 33, b">", false),
            (Hash, 35, b"#", false),
            (RawIdentifier, 36, b"endif", false),
        ],
    );
    assert_eq!(
        raw.tokens()
            .filter(|token| token.starts_preprocessor_line())
            .map(|token| (token.kind(), token.line()))
            .collect::<Vec<_>>(),
        [(Hash, 0), (Hash, 1), (Hash, 2)]
    );
}

/// `clang/test/Lexer/newline-nul.c`; raw projection of `Lexer::LexTokenInternal`
/// in `clang/lib/Lex/Lexer.cpp`: after the splice the NUL is skipped, not EOF,
/// and the next hash continues the logical line. No directive evaluation.
#[test]
fn nul_after_splice_does_not_end_input_or_start_directive() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/newline-nul.c");
    let source = fragment(fixture, b"# if 1 \\\n\0#if something_else");
    let raw = lex(source, &c(CStandard::C17)).unwrap();
    assert_tokens(
        &raw,
        &[
            (Hash, 0, b"#", false),
            (RawIdentifier, 2, b"if", false),
            (NumericConstant, 5, b"1", false),
            (Hash, 10, b"#", false),
            (RawIdentifier, 11, b"if", false),
            (RawIdentifier, 14, b"something_else", false),
        ],
    );
    assert!(raw.front().starts_preprocessor_line());
    let hash_after_nul = raw.token(3).unwrap();
    assert_eq!(hash_after_nul.line(), 1);
    assert!(!hash_after_nul.starts_preprocessor_line());
}

/// `clang/test/Lexer/msdos-cpm-eof.c`; raw projection of the Microsoft and
/// fallback Ctrl-Z arms in `clang/lib/Lex/Lexer.cpp::Lexer::LexTokenInternal`.
#[test]
fn ctrl_z_is_eof_only_with_microsoft_extensions() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/msdos-cpm-eof.c");
    let source = fragment(fixture, b"\x1a\n\nI am random garbage after ^Z");
    let mut options = c(CStandard::C17);
    assert_raw(
        source,
        &options,
        &[
            (Unknown, 0, b"\x1a", false),
            (RawIdentifier, 3, b"I", false),
            (RawIdentifier, 5, b"am", false),
            (RawIdentifier, 8, b"random", false),
            (RawIdentifier, 15, b"garbage", false),
            (RawIdentifier, 23, b"after", false),
            (TokenKind::Caret, 29, b"^", false),
            (RawIdentifier, 30, b"Z", false),
        ],
    );
    options.set_feature(LanguageFeature::MicrosoftExtensions, true);
    assert_raw(source, &options, &[]);
}

/// `clang/test/Lexer/utf8-invalid.c`; raw projection of the strict UTF-8
/// failure in `clang/lib/Lex/Lexer.cpp::Lexer::LexTokenInternal`, not its PP diagnostic.
#[test]
fn invalid_utf8_preserves_the_following_identifier() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/utf8-invalid.c");
    assert_raw(
        fragment(fixture, b"\x82x;"),
        &c(CStandard::C17),
        &[
            (Unknown, 0, b"\x82", false),
            (RawIdentifier, 1, b"x", false),
            (Semicolon, 2, b";", false),
        ],
    );
}

/// `clang/test/Lexer/escape_newline_unicode.c` (`ス`); derived truncated case
/// from the strict UTF-8 failure in `clang/lib/Lex/Lexer.cpp::Lexer::LexTokenInternal`.
#[test]
fn truncated_utf8_recovers_one_byte_at_a_time() {
    let fixture =
        include_bytes!("../../fixtures/upstream/clang/test/Lexer/escape_newline_unicode.c");
    let scalar = fragment(fixture, "ス".as_bytes());
    assert_raw(
        &scalar[..scalar.len() - 1],
        &c(CStandard::C17),
        &[(Unknown, 0, b"\xe3", false), (Unknown, 1, b"\x82", false)],
    );
}

/// `clang/test/Lexer/comment-invalid-utf8.c`; raw token boundaries of
/// `clang/lib/Lex/Lexer.cpp::Lexer::SkipLineComment` and `Lexer::SkipBlockComment`,
/// not the upstream invalid-UTF-8 warnings.
#[test]
fn invalid_utf8_is_retained_in_comments() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/comment-invalid-utf8.c");
    let options = c(CStandard::C17);
    for spelling in [b"//\x80\n".as_slice(), b"/*\x80*/", b"/*\n\x80\n*/"] {
        let source = fragment(fixture, spelling);
        let comment = spelling.strip_suffix(b"\n").unwrap_or(spelling);
        assert_raw(source, &options, &[(Comment, 0, comment, false)]);
    }
}

/// `clang/unittests/Lex/LexerTest.cpp::LexerTest::RawAndNormalLexSameForLineComments`;
/// clangd retention and filtering of the same input, rather than a comparison
/// to `Preprocessor::LexTokensUntilEOF` with comments disabled.
#[test]
fn first_line_comment_enables_ambiguous_second_comment() {
    let source = b"\n  // First line comment.\n  //* Second line comment which is ambigious.\n  ; // Have a non-comment token to make sure something is lexed.\n  ";
    let mut options = c(CStandard::C17);
    options.set_feature(LanguageFeature::LineComments, false);
    let raw = lex(source, &options).unwrap();
    assert_tokens(
        &raw,
        &[
            (Comment, 3, b"// First line comment.", false),
            (
                Comment,
                28,
                b"//* Second line comment which is ambigious.",
                false,
            ),
            (Semicolon, 74, b";", false),
            (
                Comment,
                76,
                b"// Have a non-comment token to make sure something is lexed.",
                false,
            ),
        ],
    );
    assert_tokens(&strip_comments(&raw), &[(Semicolon, 74, b";", false)]);
}

/// `clang/test/Lexer/block_cmt_end.c` (`int i`, `bar`, `foo`, `PR50456`);
/// raw spelling and closing boundaries from `clang/lib/Lex/Lexer.cpp::Lexer::SkipBlockComment`,
/// not the warnings or preprocessed output.
#[test]
fn block_comment_closers_keep_their_physical_bytes() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/block_cmt_end.c");
    let mut options = c(CStandard::C17);
    options.set_feature(LanguageFeature::Trigraphs, true);
    assert_raw(
        fragment(fixture, b"/*/ */ 1;"),
        &options,
        &[
            (Comment, 0, b"/*/ */", false),
            (NumericConstant, 7, b"1", false),
            (Semicolon, 8, b";", false),
        ],
    );

    let backslash = b"/* expected-warning {{escaped newline}} expected-warning {{backslash and newline}}  *\\  \n/";
    let trigraph = b"/* expected-warning {{escaped newline between}}   expected-warning {{backslash and newline separated by space}}    expected-warning {{trigraph ends block comment}}   *??/    \n/";
    let chained = b"/*\n *\\\n??/\n??/  \n\\  \n/";
    for comment in [backslash.as_slice(), trigraph, chained] {
        assert_raw(
            fragment(fixture, comment),
            &options,
            &[(Comment, 0, comment, false)],
        );
    }
    options.set_feature(LanguageFeature::Trigraphs, false);
    assert_raw(fragment(fixture, trigraph), &options, &[]);
}

/// `clang/test/Lexer/block_cmt_end.c` (`int i`); derived EOF cuts of its
/// degenerate opener, covering the early and late EOF exits in
/// `clang/lib/Lex/Lexer.cpp::Lexer::SkipBlockComment` with comment retention.
#[test]
fn unterminated_block_comment_consumes_the_tail() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/block_cmt_end.c");
    let options = c(CStandard::C17);
    let source = fragment(fixture, b"int i = /*/ ");
    assert_raw(&source[8..10], &options, &[]);
    assert_raw(
        source,
        &options,
        &[
            (RawIdentifier, 0, b"int", false),
            (RawIdentifier, 4, b"i", false),
            (Equal, 6, b"=", false),
        ],
    );
}

/// `clang/test/Lexer/digraph.c` (`copy`); raw projection of lexer spellings,
/// not the fixture's parser diagnostics or `#include` handling.
#[test]
fn digraph_spellings_depend_on_the_feature() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/digraph.c");
    let mut options = c(CStandard::C17);
    let brackets = fragment(fixture, b"d<::>");
    let braces = fragment(fixture, b"<% %>");
    assert_raw(
        brackets,
        &options,
        &[
            (RawIdentifier, 0, b"d", false),
            (LeftSquareBracket, 1, b"<:", false),
            (RightSquareBracket, 3, b":>", false),
        ],
    );
    assert_raw(
        braces,
        &options,
        &[(LeftBrace, 0, b"<%", false), (RightBrace, 3, b"%>", false)],
    );
    options.set_feature(LanguageFeature::Digraphs, false);
    assert_raw(
        brackets,
        &options,
        &[
            (RawIdentifier, 0, b"d", false),
            (Less, 1, b"<", false),
            (ColonColon, 2, b"::", false),
            (Greater, 4, b">", false),
        ],
    );
}

/// `clang/lib/Lex/Lexer.cpp::Lexer::LexTokenInternal` (`%`, `<`, `#`, `@`);
/// derived lexical checks for digraph token pasting, the C++ `<::` exception,
/// and the Microsoft charize guard. Does not preprocess the tokens.
#[test]
fn digraph_pasting_and_charize_obey_their_guards() {
    let source = b"%:%: <::x #@ %:@";
    let mut options = cpp(CppStandard::Cpp17);
    options.set_feature(LanguageFeature::MicrosoftExtensions, true);
    assert_raw(
        source,
        &options,
        &[
            (HashHash, 0, b"%:%:", false),
            (Less, 5, b"<", false),
            (ColonColon, 6, b"::", false),
            (RawIdentifier, 8, b"x", false),
            (HashAt, 10, b"#@", false),
            (HashAt, 13, b"%:@", false),
        ],
    );
    options.set_feature(LanguageFeature::MicrosoftExtensions, false);
    assert_raw(
        &source[10..],
        &options,
        &[
            (Hash, 0, b"#", false),
            (Unknown, 1, b"@", false),
            (Hash, 3, b"%:", false),
            (Unknown, 5, b"@", false),
        ],
    );
}

/// `clang/test/Lexer/cxx1z-trigraphs.cpp` (`??= define`, `// ??/`);
/// raw/cooked projection of conversion and continued comment extent, without
/// evaluating directives or C++ assertions.
#[test]
fn trigraph_token_and_line_comment_change_only_when_enabled() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/cxx1z-trigraphs.cpp");
    let hash = fragment(fixture, b"??= define foo ;");
    let line = fragment(fixture, b"// ??/  \nerror here;");
    let mut options = cpp(CppStandard::Cpp17);
    assert_raw(
        hash,
        &options,
        &[
            (QuestionMark, 0, b"?", false),
            (QuestionMark, 1, b"?", false),
            (Equal, 2, b"=", false),
            (RawIdentifier, 4, b"define", false),
            (RawIdentifier, 11, b"foo", false),
            (Semicolon, 15, b";", false),
        ],
    );
    assert_raw(
        line,
        &options,
        &[
            (Comment, 0, b"// ??/  ", false),
            (RawIdentifier, 9, b"error", false),
            (RawIdentifier, 15, b"here", false),
            (Semicolon, 19, b";", false),
        ],
    );
    options.set_feature(LanguageFeature::Trigraphs, true);
    let raw = lex(hash, &options).unwrap();
    assert_tokens(
        &raw,
        &[
            (Hash, 0, b"??=", true),
            (RawIdentifier, 4, b"define", false),
            (RawIdentifier, 11, b"foo", false),
            (Semicolon, 15, b";", false),
        ],
    );
    assert_cooked_spellings(
        &raw,
        &[
            (Hash, b"#"),
            (Identifier, b"define"),
            (Identifier, b"foo"),
            (Semicolon, b";"),
        ],
    );
    let raw = lex(line, &options).unwrap();
    assert_tokens(&raw, &[(Comment, 0, b"// ??/  \nerror here;", true)]);
    assert_cooked_spellings(&raw, &[(Comment, b"// error here;")]);
}

/// `clang/test/Lexer/c2x_digit_separators.c` (`_Static_assert`, `h0`, `i0`);
/// projects raw pp-number boundaries, not numeric values or suffix diagnostics.
#[test]
fn digit_separators_change_pp_number_boundaries() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/c2x_digit_separators.c");
    let digits = fragment(fixture, b"1'2'3");
    let c23 = c(CStandard::C23);
    assert_raw(digits, &c23, &[(NumericConstant, 0, b"1'2'3", false)]);
    assert_raw(
        digits,
        &c(CStandard::C17),
        &[
            (NumericConstant, 0, b"1", false),
            (CharacterConstant, 1, b"'2'", false),
            (NumericConstant, 4, b"3", false),
        ],
    );
    assert_raw(
        fragment(fixture, b"0x1e+1"),
        &c23,
        &[(NumericConstant, 0, b"0x1e+1", false)],
    );
    assert_raw(
        fragment(fixture, b"0x1'e+1"),
        &c23,
        &[
            (NumericConstant, 0, b"0x1'e", false),
            (Plus, 5, b"+", false),
            (NumericConstant, 6, b"1", false),
        ],
    );
}

/// `clang/test/Lexer/hexfloat.cpp` (`f`, `i`, `k`) and
/// `clang/lib/Lex/Lexer.cpp::Lexer::LexNumericConstant` (Microsoft hex example).
/// Tests raw exponent-sign boundaries rather than literal parsing or operators.
#[test]
fn hex_exponent_signs_follow_the_standard_and_microsoft_guards() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/hexfloat.cpp");
    let cpp11 = cpp(CppStandard::Cpp11);
    let cpp17 = cpp(CppStandard::Cpp17);
    assert_raw(
        fragment(fixture, b"0x1p+1"),
        &cpp11,
        &[(NumericConstant, 0, b"0x1p+1", false)],
    );
    assert_raw(
        fragment(fixture, b"0p+3"),
        &cpp17,
        &[
            (NumericConstant, 0, b"0p", false),
            (Plus, 2, b"+", false),
            (NumericConstant, 3, b"3", false),
        ],
    );
    let suffix = fragment(fixture, b"0x42_amp+3");
    assert_raw(
        suffix,
        &cpp17,
        &[(NumericConstant, 0, b"0x42_amp+3", false)],
    );
    assert_raw(
        suffix,
        &cpp11,
        &[
            (NumericConstant, 0, b"0x42_amp", false),
            (Plus, 8, b"+", false),
            (NumericConstant, 9, b"3", false),
        ],
    );
    let mut options = c(CStandard::C17);
    let ms_example = b"0x1234567e+1";
    assert_raw(
        ms_example,
        &options,
        &[(NumericConstant, 0, b"0x1234567e+1", false)],
    );
    options.set_feature(LanguageFeature::MicrosoftExtensions, true);
    assert_raw(
        ms_example,
        &options,
        &[
            (NumericConstant, 0, b"0x1234567e", false),
            (Plus, 10, b"+", false),
            (NumericConstant, 11, b"1", false),
        ],
    );
}

/// `clang/test/Lexer/utf8-char-literal.cpp` (`array0`, `a`);
/// raw projection of `clang/lib/Lex/Lexer.cpp::Lexer::LexTokenInternal`,
/// not character-value, `char8_t`, or diagnostic assertions.
#[test]
fn utf8_character_prefix_has_its_own_standard_gate() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/utf8-char-literal.cpp");
    let utf8 = fragment(fixture, "u8'ñ'".as_bytes());
    let utf16 = fragment(fixture, "u'ñ'".as_bytes());
    for options in [c(CStandard::C23), cpp(CppStandard::Cpp17)] {
        assert_raw(
            utf8,
            &options,
            &[(Utf8CharacterConstant, 0, "u8'ñ'".as_bytes(), false)],
        );
    }
    for options in [c(CStandard::C11), cpp(CppStandard::Cpp11)] {
        assert_raw(
            utf8,
            &options,
            &[
                (RawIdentifier, 0, b"u8", false),
                (CharacterConstant, 2, "'ñ'".as_bytes(), false),
            ],
        );
        assert_raw(
            utf16,
            &options,
            &[(Utf16CharacterConstant, 0, "u'ñ'".as_bytes(), false)],
        );
    }
}

/// `clang/test/Lexer/cxx0x_raw_string_delim_length.cpp` (`str1`–`str4`);
/// derived boundary for the maximum valid delimiter in
/// `clang/lib/Lex/Lexer.cpp::Lexer::LexRawStringLiteral` and raw recovery of `str4`.
#[test]
fn raw_string_delimiter_length_controls_recovery() {
    let fixture = include_bytes!(
        "../../fixtures/upstream/clang/test/Lexer/cxx0x_raw_string_delim_length.cpp"
    );
    let options = cpp(CppStandard::Cpp11);
    for spelling in [br#"R"(abcdef)""#.as_slice(), br#"R"foo()foo""#, br#"R"()""#] {
        let literal = fragment(fixture, spelling);
        assert_raw(literal, &options, &[(StringLiteral, 0, spelling, false)]);
    }
    let maximum = br#"R"abcdefghijkmnopq(abcdef)abcdefghijkmnopq""#;
    assert_raw(maximum, &options, &[(StringLiteral, 0, maximum, false)]);
    let overlong = br#"R"abcdefghijkmnopqrstuvwxyz(abcdef)abcdefghijkmnopqrstuvwxyz";"#;
    assert_raw(
        fragment(fixture, overlong),
        &options,
        &[
            (Unknown, 0, &overlong[..overlong.len() - 1], false),
            (
                Semicolon,
                u32::try_from(overlong.len() - 1).unwrap(),
                b";",
                false,
            ),
        ],
    );
}

/// `clang/test/Lexer/raw-string-dlim-invalid.cpp` (`str1`, `str2`);
/// raw recovery at the next quote in `clang/lib/Lex/Lexer.cpp::Lexer::LexRawStringLiteral`.
#[test]
fn invalid_raw_delimiter_recovers_at_the_next_quote() {
    let fixture =
        include_bytes!("../../fixtures/upstream/clang/test/Lexer/raw-string-dlim-invalid.cpp");
    let options = cpp(CppStandard::Cpp17);
    assert_raw(
        fragment(fixture, b"R\")\";"),
        &options,
        &[(Unknown, 0, b"R\")\"", false), (Semicolon, 4, b";", false)],
    );
    assert_raw(
        fragment(fixture, b"R\"\";\n"),
        &options,
        &[(Unknown, 0, b"R\"\"", false), (Semicolon, 3, b";", false)],
    );
}

/// `clang/test/Lexer/cxx0x_raw_string_unterminated.cpp` (`str`);
/// raw EOF extent from `clang/lib/Lex/Lexer.cpp::Lexer::LexRawStringLiteral`,
/// not the missing-terminator diagnostic.
#[test]
fn unterminated_raw_string_includes_mismatched_closer_and_final_lf() {
    let fixture = include_bytes!(
        "../../fixtures/upstream/clang/test/Lexer/cxx0x_raw_string_unterminated.cpp"
    );
    let literal = b"R\"foo(abc\ndef)bar\";\n";
    assert_raw(
        tail(fixture, literal),
        &cpp(CppStandard::Cpp11),
        &[(Unknown, 0, literal, false)],
    );
}

/// `clang/test/Lexer/eof-char.c` and `clang/test/Lexer/eof-string.c`; raw
/// projection of `clang/lib/Lex/Lexer.cpp::Lexer::LexCharConstant` and
/// `Lexer::LexStringLiteral` at a final backslash, not the PP/parser diagnostics.
#[test]
fn final_backslash_in_quoted_token_is_retained_in_unknown() {
    let character = include_bytes!("../../fixtures/upstream/clang/test/Lexer/eof-char.c");
    let string = include_bytes!("../../fixtures/upstream/clang/test/Lexer/eof-string.c");
    let options = c(CStandard::C17);
    for (fixture, ending) in [
        (character.as_slice(), b"char c = '\\"),
        (string.as_slice(), b"char c = \"\\"),
    ] {
        assert_raw(
            tail(fixture, ending),
            &options,
            &[
                (RawIdentifier, 0, b"char", false),
                (RawIdentifier, 5, b"c", false),
                (Equal, 7, b"=", false),
                (Unknown, 9, &ending[9..], false),
            ],
        );
    }
}

/// `clang/lib/Lex/Lexer.cpp::Lexer::LexNumericConstant` (`LangOpts.HLSL`);
/// derived x/r swizzle rollback and a non-swizzle that stays a pp-number.
#[test]
fn hlsl_numeric_token_stops_before_x_or_r_swizzle() {
    let source = b"1.x 2.r 3.y";
    assert_raw(
        source,
        &LanguageOptions::new(Language::Hlsl(HlslStandard::Hlsl202x)),
        &[
            (NumericConstant, 0, b"1", false),
            (Period, 1, b".", false),
            (RawIdentifier, 2, b"x", false),
            (NumericConstant, 4, b"2", false),
            (Period, 5, b".", false),
            (RawIdentifier, 6, b"r", false),
            (NumericConstant, 8, b"3.y", false),
        ],
    );
    assert_raw(
        source,
        &c(CStandard::C17),
        &[
            (NumericConstant, 0, b"1.x", false),
            (NumericConstant, 4, b"2.r", false),
            (NumericConstant, 8, b"3.y", false),
        ],
    );
}

/// `clang/lib/Lex/Lexer.cpp::Lexer::LexTokenInternal` (`LangOpts.CUDA`);
/// derived raw triple-angle guard on both sides. No launch parsing or cooking.
#[test]
fn cuda_recognizes_triple_angles_as_single_raw_tokens() {
    let source = b"<<< >>>";
    assert_raw(
        source,
        &LanguageOptions::new(Language::Cuda(CppStandard::Cpp17)),
        &[
            (LessLessLess, 0, b"<<<", false),
            (GreaterGreaterGreater, 4, b">>>", false),
        ],
    );
    assert_raw(
        source,
        &cpp(CppStandard::Cpp17),
        &[
            (LessLess, 0, b"<<", false),
            (Less, 2, b"<", false),
            (GreaterGreater, 4, b">>", false),
            (Greater, 6, b">", false),
        ],
    );
}

/// `clang/test/Lexer/minimize_source_to_dependency_directives_at_import_extra_tokens.m`;
/// raw projection of `clang/lib/Lex/Lexer.cpp::Lexer::LexTokenInternal`'s `@`
/// arm, without handling the Objective-C preprocessing directive.
#[test]
fn objective_c_at_sign_token_does_not_dispatch_import() {
    let fixture = include_bytes!(
        "../../fixtures/upstream/clang/test/Lexer/minimize_source_to_dependency_directives_at_import_extra_tokens.m"
    );
    let source = fragment(fixture, b"@import x;");
    for (options, at) in [
        (
            LanguageOptions::new(Language::ObjectiveC(CStandard::C17)),
            AtSign,
        ),
        (c(CStandard::C17), Unknown),
    ] {
        assert_raw(
            source,
            &options,
            &[
                (at, 0, b"@", false),
                (RawIdentifier, 1, b"import", false),
                (RawIdentifier, 8, b"x", false),
                (Semicolon, 9, b";", false),
            ],
        );
    }
}

/// `clang/test/Lexer/conflict-marker.c` (normal style);
/// `clang/lib/Lex/Lexer.cpp::Lexer::IsStartOfConflictMarker` and
/// `Lexer::HandleEndOfConflictMarker` do not discard this input in raw mode.
#[test]
fn raw_lexer_does_not_recover_past_conflict_markers() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/conflict-marker.c");
    let source = fragment(
        fixture,
        b"<<<<<<< .mine\ntypedef int y;\n=======\ntypedef struct foo *y;\n>>>>>>> .r91107",
    );
    assert_raw(
        source,
        &c(CStandard::C17),
        &[
            (LessLess, 0, b"<<", false),
            (LessLess, 2, b"<<", false),
            (LessLess, 4, b"<<", false),
            (Less, 6, b"<", false),
            (Period, 8, b".", false),
            (RawIdentifier, 9, b"mine", false),
            (RawIdentifier, 14, b"typedef", false),
            (RawIdentifier, 22, b"int", false),
            (RawIdentifier, 26, b"y", false),
            (Semicolon, 27, b";", false),
            (EqualEqual, 29, b"==", false),
            (EqualEqual, 31, b"==", false),
            (EqualEqual, 33, b"==", false),
            (Equal, 35, b"=", false),
            (RawIdentifier, 37, b"typedef", false),
            (RawIdentifier, 45, b"struct", false),
            (RawIdentifier, 52, b"foo", false),
            (Star, 56, b"*", false),
            (RawIdentifier, 57, b"y", false),
            (Semicolon, 58, b";", false),
            (GreaterGreater, 60, b">>", false),
            (GreaterGreater, 62, b">>", false),
            (GreaterGreater, 64, b">>", false),
            (Greater, 66, b">", false),
            (Period, 68, b".", false),
            (RawIdentifier, 69, b"r91107", false),
        ],
    );
}

/// `clang/test/Lexer/token-concat.cpp` (`id("s"_x)`), plus derived `sv` checks
/// from `clang/lib/Lex/Lexer.cpp::Lexer::LexUDSuffix` and
/// `clang/lib/Lex/LiteralSupport.cpp::StringLiteralParser::isValidUDSuffix`.
/// This checks suffix boundaries, not expansion of `id` or concatenation.
#[test]
fn literal_suffixes_respect_underscore_standard_and_lookahead() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/token-concat.cpp");
    let underscore = fragment(fixture, b"\"s\"_x");
    assert_raw(
        underscore,
        &cpp(CppStandard::Cpp11),
        &[(StringLiteral, 0, b"\"s\"_x", false)],
    );
    assert_raw(
        underscore,
        &cpp(CppStandard::Cpp98),
        &[
            (StringLiteral, 0, b"\"s\"", false),
            (RawIdentifier, 3, b"_x", false),
        ],
    );

    let standard = b"\"s\"sv \"s\"sv_more 's'sv";
    assert_raw(
        standard,
        &cpp(CppStandard::Cpp14),
        &[
            (StringLiteral, 0, b"\"s\"sv", false),
            (StringLiteral, 6, b"\"s\"", false),
            (RawIdentifier, 9, b"sv_more", false),
            (CharacterConstant, 17, b"'s'", false),
            (RawIdentifier, 20, b"sv", false),
        ],
    );
    assert_raw(
        &standard[..5],
        &cpp(CppStandard::Cpp11),
        &[
            (StringLiteral, 0, b"\"s\"", false),
            (RawIdentifier, 3, b"sv", false),
        ],
    );
}

/// `clang/test/SemaOpenCL/unsupported.cl::no_logxor`,
/// `clang/include/clang/Basic/DiagnosticLexKinds.td::err_opencl_logical_exclusive_or`,
/// and `clang/lib/Lex/Lexer.cpp::Lexer::LexTokenInternal` (`^`). Rust safety
/// hardening for the diagnostic call without a PP. The derived splice case
/// pins Clang's untranslated lookahead anchor; reflection takes precedence.
#[test]
fn opencl_logxor_anchors_unconsumed_spelling_unless_reflection_wins() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/SemaOpenCL/unsupported.cl");
    let source = fragment(fixture, b"n ^^ n;");
    let mut options = LanguageOptions::new(Language::OpenCl(OpenClStandard::OpenCl12));
    let error = lex(source, &options).expect_err("OpenCL reserves ^^ without reflection");
    assert_eq!(
        error,
        LexError::OpenClLogicalExclusiveOr {
            span: Span::single(3)
        }
    );
    assert_eq!(error.to_string(), "^^ is a reserved operator in OpenCL");

    let spliced = b"^\\\n^";
    assert_eq!(
        lex(spliced, &options).unwrap_err(),
        LexError::OpenClLogicalExclusiveOr {
            span: Span::single(1)
        }
    );

    options.set_feature(LanguageFeature::Reflection, true);
    assert_raw(spliced, &options, &[(CaretCaret, 0, spliced, true)]);
    assert_raw(
        source,
        &options,
        &[
            (RawIdentifier, 0, b"n", false),
            (CaretCaret, 2, b"^^", false),
            (RawIdentifier, 5, b"n", false),
            (Semicolon, 6, b";", false),
        ],
    );
}

/// `clang/unittests/Lex/LexerTest.cpp::LexerTest::GetBeginningOfTokenWithEscapedNewLine`;
/// raw identifier extent for the original CR/LF permutations, rather than
/// `Preprocessor::LexTokensUntilEOF` or SourceManager location lookup.
#[test]
fn escaped_newline_pairs_preserve_identifier_extent() {
    let source = b"rabarbar\nfoo\\\nbar\nfoo\\\rbar\nfo\\\r\nbar\nfoo\\\n\rba\n";
    let raw = lex(source, &c(CStandard::C17)).unwrap();
    assert_tokens(
        &raw,
        &[
            (RawIdentifier, 0, b"rabarbar", false),
            (RawIdentifier, 9, b"foo\\\nbar", true),
            (RawIdentifier, 18, b"foo\\\rbar", true),
            (RawIdentifier, 27, b"fo\\\r\nbar", true),
            (RawIdentifier, 36, b"foo\\\n\rba", true),
        ],
    );
    assert_eq!(
        raw.tokens().map(|token| token.line()).collect::<Vec<_>>(),
        [0, 1, 3, 4, 6]
    );
    assert_cooked_spellings(
        &raw,
        &[
            (Identifier, b"rabarbar"),
            (Identifier, b"foobar"),
            (Identifier, b"foobar"),
            (Identifier, b"fobar"),
            (Identifier, b"fooba"),
        ],
    );
}

/// `clang/test/Lexer/escape_newline_unicode.c::gh65156`; raw/cooked spelling
/// of `a` followed by a splice and `ス`, not the unused-variable diagnostic.
#[test]
fn unicode_identifier_continuation_after_splice_keeps_origin() {
    let fixture =
        include_bytes!("../../fixtures/upstream/clang/test/Lexer/escape_newline_unicode.c");
    let identifier = "a\\\nス".as_bytes();
    let source = fragment(fixture, identifier);
    for options in [c(CStandard::C17), cpp(CppStandard::Cpp17)] {
        let raw = lex(source, &options).unwrap();
        assert_tokens(&raw, &[(RawIdentifier, 0, identifier, true)]);
        assert_cooked_spellings(&raw, &[(Identifier, "aス".as_bytes())]);
    }
}

/// `clang/test/Lexer/unicode.c` (Unicode identifier declarations);
/// fixed, delimited, and named UCN spellings as raw identifiers, then
/// `clang-tools-extra/clangd/support/Lex.cpp::clangd::cook` expands them.
#[test]
fn fixed_delimited_and_named_ucns_cook_to_utf8() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/unicode.c");
    let options = c(CStandard::C23);
    let cases: &[(&[u8], &str)] = &[
        (br"\u1B4C", "\u{1B4C}"),
        (br"\U00016AA2", "\u{16AA2}"),
        (br"\u{2EBF0}", "\u{2EBF0}"),
        (br"a\N{TANGSA LETTER GA}", "a\u{16AA2}"),
    ];
    for &(spelling, expanded) in cases {
        let raw = lex(fragment(fixture, spelling), &options).unwrap();
        assert_tokens(&raw, &[(RawIdentifier, 0, spelling, true)]);
        assert_cooked_spellings(&raw, &[(Identifier, expanded.as_bytes())]);
    }
}

/// `clang/test/Lexer/unicode.c` (`a\N{TANGSALETTERGA}`); raw no-diagnostic
/// arm of `clang/lib/Lex/Lexer.cpp::Lexer::tryReadNamedUCN`: a loose match
/// commits the attempted escape as unknown rather than joining the identifier.
#[test]
fn loose_only_named_escape_is_not_an_identifier_in_raw_mode() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/unicode.c");
    let source = fragment(fixture, br"a\N{TANGSALETTERGA}");
    let raw = lex(source, &c(CStandard::C23)).unwrap();
    assert_tokens(
        &raw,
        &[
            (RawIdentifier, 0, b"a", false),
            (Unknown, 1, br"\N{TANGSALETTERGA}", true),
        ],
    );
    assert_cooked_spellings(
        &raw,
        &[(Identifier, b"a"), (Unknown, br"\N{TANGSALETTERGA}")],
    );
}

/// `clang/test/Preprocessor/ucn-pp-identifier.c`; derived raw spans from
/// `clang/lib/Lex/Lexer.cpp::Lexer::tryReadNumericUCN`, `Lexer::tryReadNamedUCN`,
/// and `Lexer::tryReadUCN`, excluding directive evaluation and diagnostics.
#[test]
fn malformed_ucns_distinguish_rollback_from_committed_rejection() {
    let fixture =
        include_bytes!("../../fixtures/upstream/clang/test/Preprocessor/ucn-pp-identifier.c");
    let options = c(CStandard::C23);
    for (source, identifier) in [
        (br"\uarecool".as_slice(), b"uarecool".as_slice()),
        (br"\uwerecool", b"uwerecool"),
        (br"\U0001000", b"U0001000"),
    ] {
        assert_raw(
            fragment(fixture, source),
            &options,
            &[
                (Unknown, 0, b"\\", false),
                (RawIdentifier, 1, identifier, false),
            ],
        );
    }
    assert_raw(
        fragment(fixture, br"\u{}"),
        &options,
        &[
            (Unknown, 0, b"\\", false),
            (RawIdentifier, 1, b"u", false),
            (LeftBrace, 2, b"{", false),
            (RightBrace, 3, b"}", false),
        ],
    );
    assert_raw(
        fragment(fixture, br"\u{123456789}"),
        &options,
        &[
            (Unknown, 0, b"\\", false),
            (RawIdentifier, 1, b"u", false),
            (LeftBrace, 2, b"{", false),
            (NumericConstant, 3, b"123456789", false),
            (RightBrace, 12, b"}", false),
        ],
    );
    for spelling in [br"\u0061".as_slice(), br"\N{ALERT}", br"\N{NOTATHING}"] {
        assert_raw(
            fragment(fixture, spelling),
            &options,
            &[(Unknown, 0, spelling, true)],
        );
    }
}

/// `clang/test/Lexer/c90.c` (`L"\u1234"`) and
/// `clang/test/Preprocessor/assembler-with-cpp.c` (`CHECK-Identifiers-False: 12`);
/// derived splices force `clang-tools-extra/clangd/support/Lex.cpp::clangd::cook`
/// to clean the spellings without expanding UCNs in a literal or comment.
#[test]
fn cooking_a_spliced_literal_and_comment_does_not_expand_ucns() {
    let literal_fixture = include_bytes!("../../fixtures/upstream/clang/test/Lexer/c90.c");
    let comment_fixture =
        include_bytes!("../../fixtures/upstream/clang/test/Preprocessor/assembler-with-cpp.c");
    let literal = fragment(literal_fixture, br#"L"\u1234""#);
    let comment = fragment(
        comment_fixture,
        br"// CHECK-Identifiers-False: 12: \u0020\u0030",
    );
    let spliced_literal = [&literal[..1], b"\\\n", &literal[1..]].concat();
    let spliced_comment = [&comment[..3], b"\\\n", &comment[3..]].concat();
    let source = [spliced_literal.as_slice(), b" ", spliced_comment.as_slice()].concat();
    let raw = lex(&source, &c(CStandard::C17)).unwrap();
    assert_tokens(
        &raw,
        &[
            (WideStringLiteral, 0, &spliced_literal, true),
            (Comment, 12, &spliced_comment, true),
        ],
    );
    assert_cooked_spellings(&raw, &[(WideStringLiteral, literal), (Comment, comment)]);
}
