use crate::{
    CStandard, CppStandard, HlslStandard, Language, LanguageFeature as Feature, LanguageOptions,
    OpenClCppStandard, OpenClStandard, TokenKind, TokenStream, cook, lex, strip_comments,
};
use TokenKind::*;

const TOKEN_KINDS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tablegen/llvm-23.1.8/clang/include/clang/Basic/TokenKinds.def"
));

fn assert_tokens<Stage>(stream: &TokenStream<'_, Stage>, expected: &[(TokenKind, &[u8])]) {
    assert_eq!(stream.len(), expected.len());
    for (token, &(kind, spelling)) in stream.tokens().zip(expected) {
        assert_eq!((token.kind(), token.text()), (kind, spelling));
    }
}

fn assert_words(options: &LanguageOptions, source: &str, kinds: &[TokenKind]) {
    let raw = lex(source, options).unwrap();
    let cooked = cook(&raw);
    assert_eq!(raw.len(), kinds.len(), "{source:?} in {options:?}");
    assert_eq!(cooked.len(), kinds.len(), "{source:?} in {options:?}");
    assert_eq!(source.split_ascii_whitespace().count(), kinds.len());
    for (((raw, cooked), word), &kind) in raw
        .tokens()
        .zip(cooked.tokens())
        .zip(source.split_ascii_whitespace())
        .zip(kinds)
    {
        assert_eq!((raw.kind(), raw.text()), (RawIdentifier, word.as_bytes()));
        assert_eq!(
            (cooked.kind(), cooked.text()),
            (kind, word.as_bytes()),
            "{word:?} in {options:?}"
        );
    }
}

/// Derived from `clang/include/clang/Basic/TokenKinds.def` (`PUNCTUATOR`),
/// `clang/lib/Basic/TokenKinds.cpp` (`tok::getTokenName`,
/// `tok::getPunctuatorSpelling`, `tok::getKeywordSpelling`) and
/// `clang/lib/Lex/Lexer.cpp` (`Lexer::LexTokenInternal`). The declaration
/// spellings drive the actual raw scanner; the typed list pins its public kinds.
#[test]
fn raw_punctuators_match_upstream_declarations() {
    // Declaration order in TokenKinds.def; names and input bytes come from the file.
    let mut kinds = [
        LeftSquareBracket,
        RightSquareBracket,
        LeftParenthesis,
        RightParenthesis,
        LeftBrace,
        RightBrace,
        Period,
        Ellipsis,
        Ampersand,
        AmpersandAmpersand,
        AmpersandEqual,
        Star,
        StarEqual,
        Plus,
        PlusPlus,
        PlusEqual,
        Minus,
        Arrow,
        MinusMinus,
        MinusEqual,
        Tilde,
        Exclamation,
        ExclamationEqual,
        Slash,
        SlashEqual,
        Percent,
        PercentEqual,
        Less,
        LessLess,
        LessEqual,
        LessLessEqual,
        Spaceship,
        Greater,
        GreaterGreater,
        GreaterEqual,
        GreaterGreaterEqual,
        Caret,
        CaretCaret,
        CaretEqual,
        Pipe,
        PipePipe,
        PipeEqual,
        QuestionMark,
        Colon,
        Semicolon,
        Equal,
        EqualEqual,
        Comma,
        Hash,
        HashHash,
        HashAt,
        PeriodStar,
        ArrowStar,
        ColonColon,
        AtSign,
        LessLessLess,
        GreaterGreaterGreater,
    ]
    .into_iter();
    let mut cpp = LanguageOptions::new(Language::Cpp(CppStandard::Cpp20));
    cpp.set_feature(Feature::Reflection, true);
    let objective_cpp = LanguageOptions::new(Language::ObjectiveCpp(CppStandard::Cpp20));
    let cuda = LanguageOptions::new(Language::Cuda(CppStandard::Cpp20));
    for row in TOKEN_KINDS
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("PUNCTUATOR("))
    {
        let (name, literal) = row.split_once(',').expect("punctuator name and literal");
        let spelling = literal
            .trim()
            .strip_suffix(')')
            .and_then(|literal| literal.strip_prefix('"'))
            .and_then(|literal| literal.strip_suffix('"'))
            .expect("quoted spelling in PUNCTUATOR");
        let kind = kinds
            .next()
            .expect("typed kind for the upstream declaration");
        let options = match kind {
            AtSign => &objective_cpp,
            LessLessLess | GreaterGreaterGreater => &cuda,
            _ => &cpp,
        };
        let raw = lex(spelling, options).unwrap();
        assert_tokens(&raw, &[(kind, spelling.as_bytes())]);
        assert_eq!(kind.name(), name.trim());
        assert_eq!(kind.punctuator_spelling(), Some(spelling));
        assert_eq!(kind.keyword_spelling(), None);
    }
    assert_eq!(
        kinds.next(),
        None,
        "typed kind missing its upstream declaration"
    );
}

/// Derived from `clang/include/clang/Basic/TokenKinds.def` (`KEYWORD`) and
/// `clang/lib/Basic/IdentifierTable.cpp` (`getKeywordStatus`, `KEYALL` fast
/// return). The direct `KEYWORD(..., KEYALL)` declarations are an independent
/// input and spelling oracle for the raw-to-cooked classification.
#[test]
fn literal_keyall_declarations_are_cooked_keywords() {
    let mut source = String::new();
    for row in TOKEN_KINDS
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("KEYWORD("))
    {
        let (name, flags) = row.split_once(',').expect("keyword name and flags");
        if flags.trim() == "KEYALL)" {
            source.push_str(name.trim());
            source.push(' ');
        }
    }
    assert!(source.split_ascii_whitespace().any(|name| name == "int"));
    for options in [
        LanguageOptions::new(Language::C(CStandard::C17)),
        LanguageOptions::default(),
    ] {
        let raw = lex(&source, &options).unwrap();
        let cooked = cook(&raw);
        assert_eq!(raw.len(), source.split_ascii_whitespace().count());
        assert_eq!(cooked.len(), raw.len());
        for ((raw, cooked), name) in raw
            .tokens()
            .zip(cooked.tokens())
            .zip(source.split_ascii_whitespace())
        {
            assert_eq!((raw.kind(), raw.text()), (RawIdentifier, name.as_bytes()));
            assert_eq!(cooked.text(), name.as_bytes());
            assert_ne!(cooked.kind(), Identifier, "{name:?} in {options:?}");
            assert_eq!(cooked.kind().name(), name);
            assert_eq!(cooked.kind().keyword_spelling(), Some(name));
            assert_eq!(cooked.kind().punctuator_spelling(), None);
        }
    }
}

/// Classification projection of `clang/test/Lexer/keywords_test.c`
/// (`C99_KEYWORD(restrict)`, `C2x_KEYWORD(bool)`), without the fixture's
/// preprocessor or future-keyword diagnostics. The `_Bool`, `__restrict__`,
/// `wchar_t` and `and` cases are derived from `TokenKinds.def` and
/// `clang-tools-extra/clangd/support/Token.cpp` (`genericLangOpts`).
#[test]
fn c_standard_keywords_and_cpp_operator_names() {
    let source = "bool _Bool restrict __restrict__ wchar_t and";
    for (language, expected) in [
        (
            Language::C(CStandard::C89),
            [
                Identifier,
                KeywordUnderscoreBool,
                Identifier,
                KeywordRestrict,
                KeywordWcharT,
                Identifier,
            ],
        ),
        (
            Language::C(CStandard::C17),
            [
                Identifier,
                KeywordUnderscoreBool,
                KeywordRestrict,
                KeywordRestrict,
                KeywordWcharT,
                Identifier,
            ],
        ),
        (
            Language::C(CStandard::C23),
            [
                KeywordBool,
                KeywordUnderscoreBool,
                KeywordRestrict,
                KeywordRestrict,
                KeywordWcharT,
                Identifier,
            ],
        ),
        (
            Language::Cpp(CppStandard::Cpp17),
            [
                KeywordBool,
                Identifier,
                Identifier,
                KeywordRestrict,
                KeywordWcharT,
                AmpersandAmpersand,
            ],
        ),
    ] {
        assert_words(&LanguageOptions::new(language), source, &expected);
    }
    assert_eq!(KeywordUnderscoreBool.name(), "_Bool");
    assert_eq!(KeywordUnderscoreBool.keyword_spelling(), Some("_Bool"));
    assert_eq!(KeywordBool.keyword_spelling(), Some("bool"));
    assert_eq!(KeywordRestrict.keyword_spelling(), Some("restrict"));
}

/// Classification projection of `clang/test/Lexer/keywords_test.c`
/// (`CHECK-NONE`, `CHECK-GNU-KEYWORDS`, `CHECK-MS-KEYWORDS`,
/// `CHECK-DECLSPEC-KEYWORD`), excluding preprocessed output. Derived alias
/// and option interaction cases use `clang/include/clang/Basic/TokenKinds.def`
/// (`ALIAS("__asm__", asm, KEYALL)`) and `clang/lib/Basic/IdentifierTable.cpp`
/// (`IdentifierTable::AddKeywords`).
#[test]
fn gnu_alias_and_declspec_remain_independent() {
    let mut options = LanguageOptions::new(Language::C(CStandard::C99));
    let source = "asm __asm__ __declspec __wchar_t wchar_t";
    assert_words(
        &options,
        source,
        &[
            KeywordAsm,
            KeywordAsm,
            KeywordUnderscoreUnderscoreDeclspec,
            Identifier,
            KeywordWcharT,
        ],
    );
    options.set_feature(Feature::GnuKeywords, false);
    options.set_feature(Feature::DeclspecKeyword, false);
    options.set_feature(Feature::MicrosoftExtensions, true);
    options.set_feature(Feature::WideCharacter, false);
    assert_words(
        &options,
        source,
        &[
            Identifier,
            KeywordAsm,
            Identifier,
            KeywordWcharT,
            Identifier,
        ],
    );
    assert_eq!(KeywordAsm.name(), "asm");
    assert_eq!(KeywordAsm.keyword_spelling(), Some("asm"));
    assert_eq!(KeywordAsm.punctuator_spelling(), None);
}

/// Classification projection of `clang/test/Lexer/keywords_test.cpp`
/// (`CXX11_KEYWORD(char16_t)`) and `clang/test/Lexer/coroutines.cpp`
/// (`CORO_KEYWORD(co_await)`), excluding preprocessor and parsing assertions.
/// Derived overrides use `clang/include/clang/Basic/TokenKinds.def`
/// (`CHAR8SUPPORT`, `COROUTINES_KEYWORD`, `CXX_KEYWORD_OPERATOR`).
#[test]
fn cpp_keyword_defaults_and_overrides() {
    let source = "char16_t co_await char8_t and __try";
    assert_words(
        &LanguageOptions::new(Language::Cpp(CppStandard::Cpp98)),
        source,
        &[
            Identifier,
            Identifier,
            Identifier,
            AmpersandAmpersand,
            KeywordUnderscoreUnderscoreTry,
        ],
    );
    let mut cpp17 = LanguageOptions::new(Language::Cpp(CppStandard::Cpp17));
    assert_words(
        &cpp17,
        source,
        &[
            KeywordChar16T,
            Identifier,
            Identifier,
            AmpersandAmpersand,
            KeywordUnderscoreUnderscoreTry,
        ],
    );
    cpp17.set_feature(Feature::Coroutines, true);
    assert_words(
        &cpp17,
        source,
        &[
            KeywordChar16T,
            KeywordCoAwait,
            Identifier,
            AmpersandAmpersand,
            KeywordUnderscoreUnderscoreTry,
        ],
    );

    let mut cpp20 = LanguageOptions::new(Language::Cpp(CppStandard::Cpp20));
    assert_words(
        &cpp20,
        source,
        &[
            KeywordChar16T,
            KeywordCoAwait,
            Identifier,
            AmpersandAmpersand,
            KeywordUnderscoreUnderscoreTry,
        ],
    );
    cpp20.set_feature(Feature::Char8, true);
    cpp20.set_feature(Feature::Coroutines, false);
    cpp20.set_feature(Feature::CppOperatorNames, false);
    cpp20.set_feature(Feature::MicrosoftExtensions, false);
    assert_words(
        &cpp20,
        source,
        &[
            KeywordChar16T,
            KeywordCoAwait,
            KeywordChar8T,
            Identifier,
            Identifier,
        ],
    );
}

/// Derived from `clang/lib/Basic/IdentifierTable.cpp` (`getKeywordStatus`)
/// and `clang/include/clang/Basic/LangOptions.h`
/// (`LangOptions::isCompatibleWithMSVC`, `MSVC2015`): `KEYNOMS18` takes
/// precedence over `KEYCXX11` with old MSVC compatibility enabled.
#[test]
fn microsoft_compatibility_version_gates_canonical_spelling_not_alias() {
    let mut options = LanguageOptions::new(Language::Cpp(CppStandard::Cpp11));
    let source = "char16_t __char16_t";
    let msvc2015 = 1900 * 100_000;
    options.set_microsoft_compatibility_version(msvc2015 - 1);
    assert_words(&options, source, &[KeywordChar16T, KeywordChar16T]);
    options.set_feature(Feature::MicrosoftCompatibility, true);
    assert_words(&options, source, &[Identifier, KeywordChar16T]);
    options.set_microsoft_compatibility_version(msvc2015);
    assert_words(&options, source, &[KeywordChar16T, KeywordChar16T]);
}

/// Derived from `clang/include/clang/Basic/Attr.td` (`ArmStreaming`),
/// `clang/utils/TableGen/ClangAttrEmitter.cpp` (`isRegularKeywordAttribute`,
/// `EmitClangRegularKeywordAttributeInfo`) and
/// `clang/include/clang/Basic/TransformTypeTraits.def` (`RemoveReference`),
/// through `TokenKinds.def` (`KEYWORD_ATTRIBUTE`, `TRANSFORM_TYPE_TRAIT_DEF`).
/// This checks lexical registration, not target-specific attribute semantics.
#[test]
fn regular_attribute_and_transform_trait_register_as_keywords() {
    let source = "__arm_streaming __remove_reference_t";
    assert_words(
        &LanguageOptions::new(Language::C(CStandard::C17)),
        source,
        &[KeywordUnderscoreUnderscoreArmStreaming, Identifier],
    );
    assert_words(
        &LanguageOptions::new(Language::Cpp(CppStandard::Cpp17)),
        source,
        &[
            KeywordUnderscoreUnderscoreArmStreaming,
            KeywordUnderscoreUnderscoreRemoveReferenceT,
        ],
    );
}

/// Derived from `clang/include/clang/Basic/TokenKinds.def` (`__kernel`,
/// `addrspace_cast`, `private`, `_Atomic`, `GENERIC_IMAGE_TYPE`),
/// `clang/include/clang/Basic/OpenCLImageTypes.def` (`IMAGE_READ_TYPE`) and
/// `clang/lib/Basic/IdentifierTable.cpp` (`getKeywordStatus`): verify the
/// shared, profile-specific and excluded spellings at actual token lookup.
#[test]
fn opencl_profiles_enable_only_their_lexical_keywords() {
    let source = "kernel image2d_t image2d_array_t addrspace_cast private _Atomic bool half";
    for (language, expected) in [
        (
            Language::C(CStandard::C17),
            [
                Identifier,
                Identifier,
                Identifier,
                Identifier,
                Identifier,
                KeywordUnderscoreAtomic,
                Identifier,
                Identifier,
            ],
        ),
        (
            Language::OpenCl(OpenClStandard::OpenCl12),
            [
                KeywordUnderscoreUnderscoreKernel,
                KeywordImage2dT,
                KeywordImage2dArrayT,
                Identifier,
                KeywordUnderscoreUnderscorePrivate,
                Identifier,
                KeywordBool,
                KeywordHalf,
            ],
        ),
        (
            Language::OpenClCpp(OpenClCppStandard::OpenClCpp10),
            [
                KeywordUnderscoreUnderscoreKernel,
                KeywordImage2dT,
                KeywordImage2dArrayT,
                KeywordAddrspaceCast,
                KeywordPrivate,
                Identifier,
                KeywordBool,
                KeywordHalf,
            ],
        ),
    ] {
        assert_words(&LanguageOptions::new(language), source, &expected);
    }
}

/// Derived from `clang/include/clang/Basic/TokenKinds.def` (`KEYHLSL`,
/// `KEYNOHLSL`, `KEYCUDA`, `KEYOBJC`) and
/// `clang/include/clang/Basic/HLSLIntangibleTypes.def` (`HLSLResource`),
/// with `clang/lib/Basic/LangOptions.cpp` (`LangOptions::setLangDefaults`)
/// supplying the HIP-to-CUDA flag and the HLSL half keyword default.
#[test]
fn hlsl_objc_and_hip_have_distinct_keyword_profiles() {
    let source = "cbuffer __hlsl_resource_t volatile half __bridge __noinline__";
    for (language, expected) in [
        (
            Language::Cpp(CppStandard::Cpp17),
            [
                Identifier,
                Identifier,
                KeywordVolatile,
                Identifier,
                Identifier,
                Identifier,
            ],
        ),
        (
            Language::Hlsl(HlslStandard::Hlsl202x),
            [
                KeywordCbuffer,
                KeywordUnderscoreUnderscoreHlslResourceT,
                Identifier,
                KeywordHalf,
                Identifier,
                Identifier,
            ],
        ),
        (
            Language::ObjectiveC(CStandard::C17),
            [
                Identifier,
                Identifier,
                KeywordVolatile,
                Identifier,
                KeywordUnderscoreUnderscoreBridge,
                Identifier,
            ],
        ),
        (
            Language::Cuda(CppStandard::Cpp17),
            [
                Identifier,
                Identifier,
                KeywordVolatile,
                Identifier,
                Identifier,
                KeywordUnderscoreUnderscoreNoinline,
            ],
        ),
        (
            Language::Hip(CppStandard::Cpp17),
            [
                Identifier,
                Identifier,
                KeywordVolatile,
                Identifier,
                Identifier,
                KeywordUnderscoreUnderscoreNoinline,
            ],
        ),
    ] {
        assert_words(&LanguageOptions::new(language), source, &expected);
    }
}

/// Derived from `clang/include/clang/Basic/TokenKinds.def` (`PPKEYWORD`,
/// `MODULES_KEYWORD`, `NOTABLE_IDENTIFIER`, `OBJC_AT_KEYWORD`) and
/// `clang/lib/Basic/IdentifierTable.cpp` (`IdentifierTable::AddKeywords`):
/// clangd cooking uses the token ID, not preprocessor or contextual metadata.
#[test]
fn metadata_only_spellings_are_not_cooked_keywords() {
    assert_words(
        &LanguageOptions::new(Language::Cpp(CppStandard::Cpp20)),
        "include FILE import module __preprocessed_import __preprocessed_module",
        &[Identifier; 6],
    );
    let options = LanguageOptions::new(Language::ObjectiveCpp(CppStandard::Cpp20));
    let raw = lex(b"@interface class", &options).unwrap();
    assert_tokens(
        &raw,
        &[
            (AtSign, b"@"),
            (RawIdentifier, b"interface"),
            (RawIdentifier, b"class"),
        ],
    );
    assert_tokens(
        &cook(&raw),
        &[
            (AtSign, b"@"),
            (Identifier, b"interface"),
            (KeywordClass, b"class"),
        ],
    );
}

/// Derived from `clang/lib/Basic/IdentifierTable.cpp`
/// (`getKeywordStatusHelper`, `IdentifierTable::AddKeywords`) and
/// `clang/include/clang/Basic/TokenKinds.def` (`KEYWORD`, `ALIAS`,
/// `TESTING_KEYWORD`). The defer spelling also occurs in the parser-oriented
/// `clang/test/Lexer/defer-keyword.cpp` (`int _Defer;`).
#[test]
fn independent_extension_flags_change_cooked_kinds() {
    let defaults = LanguageOptions::new(Language::C(CStandard::C17));
    for (feature, spelling, kind) in [
        (Feature::Bool, "bool", KeywordBool),
        (Feature::Half, "half", KeywordHalf),
        (
            Feature::AltiVec,
            "__pixel",
            KeywordUnderscoreUnderscorePixel,
        ),
        (
            Feature::ZVector,
            "__vector",
            KeywordUnderscoreUnderscoreVector,
        ),
        (
            Feature::Borland,
            "_pascal",
            KeywordUnderscoreUnderscorePascal,
        ),
        (
            Feature::SyclHost,
            "__builtin_sycl_unique_stable_name",
            KeywordUnderscoreUnderscoreBuiltinSyclUniqueStableName,
        ),
        (
            Feature::SyclDevice,
            "__builtin_sycl_unique_stable_name",
            KeywordUnderscoreUnderscoreBuiltinSyclUniqueStableName,
        ),
        (
            Feature::ZosExtensions,
            "__ptr32",
            KeywordUnderscoreUnderscorePtr32,
        ),
        (Feature::FixedPoint, "_Accum", KeywordUnderscoreAccum),
        (
            Feature::DeferTechnicalSpecification,
            "_Defer",
            KeywordUnderscoreDefer,
        ),
        (
            Feature::ParseUnknownAnytype,
            "__unknown_anytype",
            KeywordUnderscoreUnderscoreUnknownAnytype,
        ),
        (
            Feature::Ieee128,
            "__ieee128",
            KeywordUnderscoreUnderscoreFloat128,
        ),
    ] {
        let mut options = defaults;
        assert!(!options.feature(feature), "{feature:?}");
        assert_words(&options, spelling, &[Identifier]);
        options.set_feature(feature, true);
        assert!(options.feature(feature), "{feature:?}");
        assert_words(&options, spelling, &[kind]);
    }
}

/// Derived from `clang/lib/Basic/LangStandards.cpp` (`getDefaultLanguageStandard`),
/// `clang/include/clang/Basic/LangOptions.def` and
/// `clang-tools-extra/clangd/support/Token.cpp` (`genericLangOpts`). These
/// compare the resolved lexical options, not frontend version macros.
#[test]
fn unspecified_modes_resolve_clangd_lexical_defaults() {
    for (unspecified, explicit) in [
        (
            Language::Assembly(CStandard::Unspecified),
            Language::Assembly(CStandard::Gnu17),
        ),
        (
            Language::C(CStandard::Unspecified),
            Language::C(CStandard::Gnu17),
        ),
        (
            Language::ObjectiveC(CStandard::Unspecified),
            Language::ObjectiveC(CStandard::Gnu11),
        ),
        (
            Language::Cpp(CppStandard::Unspecified),
            Language::Cpp(CppStandard::GnuCpp17),
        ),
        (
            Language::ObjectiveCpp(CppStandard::Unspecified),
            Language::ObjectiveCpp(CppStandard::GnuCpp17),
        ),
        (
            Language::Cuda(CppStandard::Unspecified),
            Language::Cuda(CppStandard::GnuCpp17),
        ),
        (
            Language::Hip(CppStandard::Unspecified),
            Language::Hip(CppStandard::GnuCpp17),
        ),
        (
            Language::OpenCl(OpenClStandard::Unspecified),
            Language::OpenCl(OpenClStandard::OpenCl12),
        ),
        (
            Language::OpenClCpp(OpenClCppStandard::Unspecified),
            Language::OpenClCpp(OpenClCppStandard::OpenClCpp10),
        ),
        (
            Language::Hlsl(HlslStandard::Unspecified),
            Language::Hlsl(HlslStandard::Hlsl202x),
        ),
    ] {
        assert_eq!(
            LanguageOptions::new(unspecified),
            LanguageOptions::new(explicit),
            "{unspecified:?}"
        );
    }
    let cpp = LanguageOptions::default();
    assert_eq!(
        cpp,
        LanguageOptions::new(Language::Cpp(CppStandard::GnuCpp17))
    );
    for feature in [
        Feature::LineComments,
        Feature::Digraphs,
        Feature::DollarIdentifiers,
        Feature::GnuKeywords,
        Feature::RawStringLiterals,
        Feature::LiteralDigitSeparators,
        Feature::CppOperatorNames,
        Feature::MicrosoftExtensions,
        Feature::DeclspecKeyword,
        Feature::WideCharacter,
        Feature::Bool,
    ] {
        assert!(cpp.feature(feature), "{feature:?}");
    }
    for feature in [
        Feature::Trigraphs,
        Feature::TraditionalPreprocessor,
        Feature::Coroutines,
        Feature::Char8,
        Feature::MicrosoftCompatibility,
        Feature::Half,
        Feature::Reflection,
    ] {
        assert!(!cpp.feature(feature), "{feature:?}");
    }
}

/// Derived from `clang/include/clang/Basic/LangStandard.h`
/// (`hasRawStringLiterals`, `allowLiteralDigitSeparator`) and
/// `clang/lib/Lex/Lexer.cpp` (`Lexer::LexTokenInternal`,
/// `Lexer::LexNumericConstant`). The spellings come from
/// `clang/test/Lexer/cxx0x_raw_string_delim_length.cpp` (`str1`) and
/// `clang/test/Lexer/c2x_digit_separators.c` (`1'2'3`); only lexing is tested.
#[test]
fn standards_select_raw_string_and_digit_separator_boundaries() {
    for (language, raw_strings, digit_separators) in [
        (Language::C(CStandard::C89), false, false),
        (Language::C(CStandard::Gnu89), false, false),
        (Language::C(CStandard::Gnu99), true, false),
        (Language::C(CStandard::C17), false, false),
        (Language::C(CStandard::C23), false, true),
        (Language::Cpp(CppStandard::GnuCpp98), false, false),
        (Language::Cpp(CppStandard::Cpp11), true, false),
        (Language::Cpp(CppStandard::Cpp14), true, true),
    ] {
        let options = LanguageOptions::new(language);
        assert_eq!(
            options.feature(Feature::RawStringLiterals),
            raw_strings,
            "{language:?}"
        );
        assert_eq!(
            options.feature(Feature::LiteralDigitSeparators),
            digit_separators,
            "{language:?}"
        );
        let string = lex(br#"R"(abcdef)""#, &options).unwrap();
        if raw_strings {
            assert_tokens(&string, &[(StringLiteral, br#"R"(abcdef)""#)]);
        } else {
            assert_tokens(
                &string,
                &[(RawIdentifier, b"R"), (StringLiteral, br#""(abcdef)""#)],
            );
        }
        let number = lex(b"1'2'3", &options).unwrap();
        if digit_separators {
            assert_tokens(&number, &[(NumericConstant, b"1'2'3")]);
        } else {
            assert_tokens(
                &number,
                &[
                    (NumericConstant, b"1"),
                    (CharacterConstant, b"'2'"),
                    (NumericConstant, b"3"),
                ],
            );
        }
    }
}

/// Kind/spelling projection of `clang/test/Lexer/dollar-idents.c` (`CHECK`,
/// `CHECK-ASM`). `clang/include/clang/Options/Options.td`
/// (`dollars_in_identifiers`) supplies the assembler override that clangd's
/// generic options do not set; the derived raw `Unknown` assertion follows
/// `clang/lib/Lex/Lexer.cpp` (`Lexer::LexTokenInternal`, `case '$'`).
#[test]
fn dollar_identifier_and_assembler_override() {
    let source = include_bytes!("../../fixtures/upstream/clang/test/Lexer/dollar-idents.c");
    let c = LanguageOptions::new(Language::C(CStandard::C17));
    let raw = lex(source, &c).unwrap();
    assert_tokens(&strip_comments(&raw), &[(RawIdentifier, b"$A")]);
    assert_tokens(&strip_comments(&cook(&raw)), &[(Identifier, b"$A")]);

    let mut assembly = LanguageOptions::new(Language::Assembly(CStandard::Unspecified));
    assembly.set_feature(Feature::DollarIdentifiers, false);
    let raw = lex(source, &assembly).unwrap();
    assert_tokens(
        &strip_comments(&raw),
        &[(Unknown, b"$"), (RawIdentifier, b"A")],
    );
    assert_tokens(
        &strip_comments(&cook(&raw)),
        &[(Unknown, b"$"), (Identifier, b"A")],
    );
}

/// `clang/test/Preprocessor/dump-tokens.cpp` (`CHECK`/`CHECK-NEXT`, ordinary
/// token kind and spelling fields). This is a raw-then-cooked projection of
/// the non-directive input blocks, without `#line` locations, whitespace
/// markers, pragma annotations, or preprocessor directive/EOF printing.
#[test]
fn dump_tokens_projects_ordinary_kinds_and_spellings() {
    let fixture = include_bytes!("../../fixtures/upstream/clang/test/Preprocessor/dump-tokens.cpp");
    let marker = |marker: &[u8]| {
        fixture
            .windows(marker.len())
            .position(|window| window == marker)
            .unwrap()
    };
    let start = marker(b"// Different kinds of identifiers with different spelling lengths.");
    let end = marker(b"// Tokens that require escaping & annotations.");
    let raw = lex(&fixture[start..end], &LanguageOptions::default()).unwrap();
    let cooked = strip_comments(&cook(&raw));
    assert_tokens(
        &cooked,
        &[
            (Arrow, b"->"),
            (NumericConstant, b"5"),
            (Identifier, b"id"),
            (Ampersand, b"&"),
            (RightParenthesis, b")"),
            (KeywordUnsigned, b"unsigned"),
            (Tilde, b"~"),
            (Identifier, b"long_variable_name_very_long"),
            (KeywordUnion, b"union"),
            (NumericConstant, b"42"),
            (Identifier, b"j"),
            (AmpersandEqual, b"&="),
            (NumericConstant, b"15"),
            (Identifier, b"at"),
            (Identifier, b"different"),
            (Identifier, b"locations"),
            (Equal, b"="),
            (Identifier, b"in"),
            (Identifier, b"line"),
        ],
    );
}
