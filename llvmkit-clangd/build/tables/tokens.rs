use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::io;

use super::Tables;

const TOKENS: &str = "clang/include/clang/Basic/TokenKinds.def";
const TOKEN_HEADER: &str = "clang/include/clang/Basic/TokenKinds.h";
const TRANSFORMS: &str = "clang/include/clang/Basic/TransformTypeTraits.def";
const IMAGES: &str = "clang/include/clang/Basic/OpenCLImageTypes.def";
const INTANGIBLES: &str = "clang/include/clang/Basic/HLSLIntangibleTypes.def";
const ATTRIBUTES: &str = "clang/include/clang/Basic/Attr.td";

pub(super) fn generate(tables: &Tables) -> io::Result<()> {
    let keys = token_keys(&tables.read(TOKEN_HEADER)?)?;
    let vocabulary = Vocabulary::read(tables, &keys)?;
    let variants = vocabulary.validate()?;
    let tokens = vocabulary.render_tokens().map_err(io::Error::other)?;
    let registrations = vocabulary
        .render_registrations(&keys, &variants)
        .map_err(io::Error::other)?;
    tables.write("token_kinds.rs", tokens)?;
    tables.write("keyword_registration.rs", registrations)
}

fn invalid(source: &str, construct: impl fmt::Display) -> io::Error {
    io::Error::other(format!("{source}: {construct}"))
}

#[derive(Clone, Copy)]
struct Lexeme<'input> {
    text: &'input str,
    line: usize,
}

fn lex<'input>(source: &str, input: &'input str) -> io::Result<Vec<Lexeme<'input>>> {
    let mut tokens = Vec::new();
    let mut remaining = input;
    let mut line = 1;
    while let Some(&first) = remaining.as_bytes().first() {
        let length = match first {
            b'\n' => {
                line += 1;
                remaining = &remaining[1..];
                continue;
            }
            byte if byte.is_ascii_whitespace() => {
                remaining = &remaining[1..];
                continue;
            }
            b'\\' if remaining.starts_with("\\\n") || remaining.starts_with("\\\r\n") => {
                remaining = &remaining[if remaining.starts_with("\\\n") { 2 } else { 3 }..];
                continue;
            }
            b'/' if remaining.starts_with("//") => {
                let end = if source == ATTRIBUTES {
                    // TGLexer::SkipBCPLComment has no line splicing.
                    remaining.find(['\r', '\n']).unwrap_or(remaining.len())
                } else {
                    line_comment_end(remaining)
                };
                remaining = &remaining[end..];
                continue;
            }
            b'/' if remaining.starts_with("/*") => {
                let end = block_comment_end(remaining, source == ATTRIBUTES).ok_or_else(|| {
                    invalid(source, format_args!("unterminated comment at line {line}"))
                })?;
                remaining = &remaining[end..];
                continue;
            }
            b'[' if source == ATTRIBUTES && remaining.starts_with("[{") => code_end(remaining)
                .ok_or_else(|| invalid(source, format_args!("unterminated code at line {line}")))?,
            b'"' | b'\'' => quoted_length(remaining.as_bytes(), first, source != ATTRIBUTES)
                .ok_or_else(|| {
                    invalid(source, format_args!("unterminated string at line {line}"))
                })?,
            b'#' if remaining.starts_with("##") => 2,
            byte if word_byte(byte) => remaining
                .bytes()
                .take_while(|byte| word_byte(*byte))
                .count(),
            _ => remaining.chars().next().map_or(0, char::len_utf8),
        };
        let (text, rest) = remaining.split_at(length);
        tokens.push(Lexeme { text, line });
        if source == ATTRIBUTES && text.starts_with("[{") {
            line += text.bytes().filter(|byte| *byte == b'\n').count();
        }
        remaining = rest;
    }
    Ok(tokens)
}

fn line_comment_end(input: &str) -> usize {
    input
        .match_indices('\n')
        .find_map(|(end, _)| {
            let before = &input[..end];
            let before = before.strip_suffix('\r').unwrap_or(before);
            (!before.ends_with('\\')).then_some(end)
        })
        .unwrap_or(input.len())
}

fn block_comment_end(input: &str, nested: bool) -> Option<usize> {
    if !nested {
        return input[2..].find("*/").map(|offset| offset + 4);
    }
    // TGLexer::SkipCComment accepts nested TableGen block comments.
    let mut depth = 1;
    let mut bytes = input.bytes().enumerate();
    bytes.nth(1)?;
    let mut bytes = bytes.peekable();
    while let Some((_, byte)) = bytes.next() {
        if byte == b'*' {
            if let Some((end, _)) = bytes.next_if(|(_, next)| *next == b'/') {
                depth -= 1;
                if depth == 0 {
                    return Some(end + 1);
                }
            }
        } else if byte == b'/' && bytes.next_if(|(_, next)| *next == b'*').is_some() {
            depth += 1;
        }
    }
    None
}

fn code_end(input: &str) -> Option<usize> {
    // TGLexer::LexBracket consumes the byte following each '}'.
    let mut bytes = input.bytes().enumerate();
    bytes.nth(1)?;
    while let Some((_, byte)) = bytes.next() {
        if byte == b'}' {
            let (end, next) = bytes.next()?;
            if next == b']' {
                return Some(end + 1);
            }
        }
    }
    None
}

fn quoted_length(bytes: &[u8], quote: u8, splices: bool) -> Option<usize> {
    let mut rest = bytes.iter().copied().enumerate().skip(1).peekable();
    while let Some((offset, byte)) = rest.next() {
        if byte == b'\\' {
            match rest.next()?.1 {
                b'\n' if splices => {}
                b'\r' if splices && rest.next_if(|(_, byte)| *byte == b'\n').is_some() => {}
                b'\n' | b'\r' => return None,
                _ => {}
            }
        } else if byte == quote {
            return Some(offset + 1);
        } else if matches!(byte, b'\n' | b'\r') {
            return None;
        }
    }
    None
}

fn word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn identifier(text: &str) -> bool {
    text.bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && text.bytes().all(word_byte)
}

fn string_literal(source: &str, text: &str) -> io::Result<String> {
    let contents = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .ok_or_else(|| {
            invalid(
                source,
                format_args!("expected string literal, found {text:?}"),
            )
        })?;
    let mut chars = contents.chars().peekable();
    let mut value = String::new();
    while let Some(character) = chars.next() {
        value.push(if character == '\\' {
            match chars.next() {
                Some('\n') => continue,
                Some('\r') if chars.next_if_eq(&'\n').is_some() => continue,
                Some('"') => '"',
                Some('\'') => '\'',
                Some('\\') => '\\',
                Some('n') => '\n',
                Some('t') => '\t',
                Some('?') if source != ATTRIBUTES => '?',
                Some('a') if source != ATTRIBUTES => '\x07',
                Some('b') if source != ATTRIBUTES => '\x08',
                Some('f') if source != ATTRIBUTES => '\x0c',
                Some('r') if source != ATTRIBUTES => '\r',
                Some('v') if source != ATTRIBUTES => '\x0b',
                _ => {
                    return Err(invalid(
                        source,
                        format_args!("unsupported string escape in {text}"),
                    ));
                }
            }
        } else {
            character
        });
    }
    Ok(value)
}

fn spelled(lexemes: &[Lexeme<'_>], pattern: &str) -> bool {
    lexemes
        .iter()
        .map(|lexeme| lexeme.text)
        .eq(pattern.split_ascii_whitespace())
}

#[derive(Clone, Copy)]
struct Reader<'lexemes, 'input> {
    source: &'static str,
    remaining: &'lexemes [Lexeme<'input>],
}

impl<'lexemes, 'input> Reader<'lexemes, 'input> {
    fn new(source: &'static str, remaining: &'lexemes [Lexeme<'input>]) -> Self {
        Self { source, remaining }
    }

    fn peek(self) -> Option<&'input str> {
        self.remaining.first().map(|lexeme| lexeme.text)
    }

    fn next(&mut self) -> Option<&'input str> {
        let (first, rest) = self.remaining.split_first()?;
        self.remaining = rest;
        Some(first.text)
    }

    fn take(&mut self, text: &str) -> bool {
        if self.peek() == Some(text) {
            self.next();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, pattern: &str) -> io::Result<()> {
        for text in pattern.split_ascii_whitespace() {
            if !self.take(text) {
                return Err(invalid(
                    self.source,
                    format_args!("expected {pattern:?}, found {:?}", self.peek()),
                ));
            }
        }
        Ok(())
    }

    fn directive(&mut self) -> io::Result<&'lexemes [Lexeme<'input>]> {
        let Some((hash, rest)) = self.remaining.split_first() else {
            return Err(invalid(
                self.source,
                "expected preprocessor directive at end of input",
            ));
        };
        if hash.text != "#" {
            return Err(invalid(
                self.source,
                format_args!("expected preprocessor directive, found {:?}", hash.text),
            ));
        }
        let end = rest.partition_point(|lexeme| lexeme.line == hash.line);
        let (directive, remaining) = rest.split_at(end);
        self.remaining = remaining;
        Ok(directive)
    }

    fn expect_directive(&mut self, pattern: &str) -> io::Result<()> {
        let actual = self.directive()?;
        if spelled(actual, pattern) {
            Ok(())
        } else {
            Err(invalid(
                self.source,
                format_args!("expected #{pattern}, found #{}", display_tokens(actual)),
            ))
        }
    }

    fn group(&mut self, opener: &str, closer: &str) -> io::Result<&'lexemes [Lexeme<'input>]> {
        self.expect(opener)?;
        let start = self.remaining;
        let mut depth = 1;
        while let Some(text) = self.next() {
            if text == opener {
                depth += 1;
            } else if text == closer {
                depth -= 1;
                if depth == 0 {
                    return Ok(&start[..start.len() - self.remaining.len() - 1]);
                }
            }
        }
        Err(invalid(
            self.source,
            format_args!("unterminated {opener}: {}", display_tokens(start)),
        ))
    }

    fn arguments(&mut self, name: &str) -> io::Result<Vec<&'lexemes [Lexeme<'input>]>> {
        let group = self
            .group("(", ")")
            .map_err(|error| invalid(self.source, format_args!("in {name}: {error}")))?;
        let mut depth = 0;
        Ok(group
            .split(|lexeme| match lexeme.text {
                "(" => {
                    depth += 1;
                    false
                }
                ")" => {
                    depth -= 1;
                    false
                }
                "," => depth == 0,
                _ => false,
            })
            .collect())
    }
}

fn display_tokens(lexemes: &[Lexeme<'_>]) -> String {
    lexemes
        .iter()
        .map(|lexeme| lexeme.text)
        .collect::<Vec<_>>()
        .join(" ")
}

fn single<'input>(lexemes: &[Lexeme<'input>]) -> Option<&'input str> {
    match lexemes {
        [lexeme] => Some(lexeme.text),
        _ => None,
    }
}

fn word<'input>(source: &str, lexemes: &[Lexeme<'input>]) -> io::Result<&'input str> {
    single(lexemes)
        .filter(|text| identifier(text))
        .ok_or_else(|| {
            invalid(
                source,
                format_args!("expected identifier, found {}", display_tokens(lexemes)),
            )
        })
}

// TokenKinds.h::TokenKey; the status helper is defined only for these bits.
const KEY_BITS: &[&str] = &[
    "KEYC99",
    "KEYCXX",
    "KEYCXX11",
    "KEYGNU",
    "KEYMS",
    "BOOLSUPPORT",
    "KEYALTIVEC",
    "KEYNOCXX",
    "KEYBORLAND",
    "KEYOPENCLC",
    "KEYC23",
    "KEYNOMS18",
    "KEYNOOPENCL",
    "WCHARSUPPORT",
    "HALFSUPPORT",
    "CHAR8SUPPORT",
    "KEYOBJC",
    "KEYZVECTOR",
    "KEYCOROUTINES",
    "KEYMODULES",
    "KEYCXX20",
    "KEYOPENCLCXX",
    "KEYMSCOMPAT",
    "KEYSYCL",
    "KEYCUDA",
    "KEYZOS",
    "KEYHLSL",
    "KEYFIXEDPOINT",
    "KEYDEFERTS",
    "KEYNOHLSL",
];

fn token_keys(input: &str) -> io::Result<BTreeMap<&'static str, u32>> {
    let lexemes = lex(TOKEN_HEADER, input)?;
    let start = lexemes
        .windows(5)
        .position(|window| spelled(window, "enum TokenKey : unsigned {"))
        .ok_or_else(|| invalid(TOKEN_HEADER, "missing TokenKey enum"))?;
    let mut reader = Reader::new(TOKEN_HEADER, &lexemes[start + 5..]);
    let mut keys = BTreeMap::new();
    let mut all_bits = 0;
    for &name in KEY_BITS {
        reader.expect(name)?;
        reader.expect("=")?;
        let literal = reader.next();
        let value = literal
            .and_then(|literal| literal.strip_prefix("0x"))
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .filter(|value| value.is_power_of_two() && all_bits & value == 0)
            .ok_or_else(|| {
                invalid(
                    TOKEN_HEADER,
                    format_args!("invalid TokenKey bit {name} = {literal:?}"),
                )
            })?;
        reader.expect(",")?;
        all_bits |= value;
        keys.insert(name, value);
    }
    reader.expect("KEYMAX = KEYNOHLSL , KEYALLCXX = KEYCXX | KEYCXX11 | KEYCXX20 ,")?;
    reader.expect(
        "KEYALL = ( KEYMAX | ( KEYMAX - 1 ) ) & ~ KEYNOMS18 & ~ KEYNOOPENCL & ~ KEYNOHLSL",
    )?;
    reader.expect("} ;")?;
    let key_max = keys["KEYNOHLSL"];
    if all_bits != key_max | (key_max - 1) {
        return Err(invalid(
            TOKEN_HEADER,
            "KEYMAX does not bound contiguous TokenKey bits",
        ));
    }
    keys.insert("KEYMAX", key_max);
    keys.insert(
        "KEYALLCXX",
        keys["KEYCXX"] | keys["KEYCXX11"] | keys["KEYCXX20"],
    );
    keys.insert(
        "KEYALL",
        all_bits & !keys["KEYNOMS18"] & !keys["KEYNOOPENCL"] & !keys["KEYNOHLSL"],
    );
    Ok(keys)
}

fn flag_mask(
    source: &'static str,
    lexemes: &[Lexeme<'_>],
    keys: &BTreeMap<&str, u32>,
) -> io::Result<u32> {
    fn operand(reader: &mut Reader<'_, '_>, keys: &BTreeMap<&str, u32>) -> io::Result<u32> {
        if reader.take("(") {
            let flags = union(reader, keys)?;
            reader.expect(")")?;
            return Ok(flags);
        }
        match reader.next() {
            Some("0") => Ok(0),
            Some(name) if keys.contains_key(name) => Ok(keys[name]),
            name => Err(invalid(
                reader.source,
                format_args!("unsupported TokenKey operand {name:?}"),
            )),
        }
    }
    fn union(reader: &mut Reader<'_, '_>, keys: &BTreeMap<&str, u32>) -> io::Result<u32> {
        let mut flags = operand(reader, keys)?;
        while reader.take("|") {
            flags |= operand(reader, keys)?;
        }
        Ok(flags)
    }
    let mut reader = Reader::new(source, lexemes);
    let flags = union(&mut reader, keys)?;
    if reader.peek().is_some() {
        return Err(invalid(
            source,
            format_args!(
                "unsupported TokenKey expression {}",
                display_tokens(lexemes)
            ),
        ));
    }
    Ok(flags)
}

// Exact supported defaults from TokenKinds.def. The projection below implements
// their effects separately for tok::TokenKind and IdentifierTable::AddKeywords.
const DEFAULTS: &[(&str, &str)] = &[
    ("TOK", "( X )"),
    ("PUNCTUATOR", "( X , Y ) TOK ( X )"),
    ("KEYWORD", "( X , Y ) TOK ( kw_ ## X )"),
    (
        "CXX11_KEYWORD",
        "( X , Y ) KEYWORD ( X , KEYCXX11 | ( Y ) )",
    ),
    (
        "CXX20_KEYWORD",
        "( X , Y ) KEYWORD ( X , KEYCXX20 | ( Y ) )",
    ),
    ("C99_KEYWORD", "( X , Y ) KEYWORD ( X , KEYC99 | ( Y ) )"),
    ("C23_KEYWORD", "( X , Y ) KEYWORD ( X , KEYC23 | ( Y ) )"),
    (
        "COROUTINES_KEYWORD",
        "( X ) CXX20_KEYWORD ( X , KEYCOROUTINES )",
    ),
    ("MODULES_KEYWORD", "( X ) KEYWORD ( X , KEYMODULES )"),
    ("TYPE_TRAIT", "( N , I , K ) KEYWORD ( I , K )"),
    ("TYPE_TRAIT_1", "( I , E , K ) TYPE_TRAIT ( 1 , I , K )"),
    ("TYPE_TRAIT_2", "( I , E , K ) TYPE_TRAIT ( 2 , I , K )"),
    ("TYPE_TRAIT_N", "( I , E , K ) TYPE_TRAIT ( 0 , I , K )"),
    ("ARRAY_TYPE_TRAIT", "( I , E , K ) KEYWORD ( I , K )"),
    (
        "UNARY_EXPR_OR_TYPE_TRAIT",
        "( I , E , K ) KEYWORD ( I , K )",
    ),
    (
        "CXX11_UNARY_EXPR_OR_TYPE_TRAIT",
        "( I , E , K ) CXX11_KEYWORD ( I , K )",
    ),
    ("EXPRESSION_TRAIT", "( I , E , K ) KEYWORD ( I , K )"),
    (
        "TRANSFORM_TYPE_TRAIT_DEF",
        "( K , Trait ) KEYWORD ( __ ## Trait , KEYCXX )",
    ),
    ("ALIAS", "( X , Y , Z )"),
    ("PPKEYWORD", "( X )"),
    ("CXX_KEYWORD_OPERATOR", "( X , Y )"),
    ("OBJC_AT_KEYWORD", "( X )"),
    ("TESTING_KEYWORD", "( X , L ) KEYWORD ( X , L )"),
    ("ANNOTATION", "( X ) TOK ( annot_ ## X )"),
    ("PRAGMA_ANNOTATION", "( X ) ANNOTATION ( X )"),
    ("NOTABLE_IDENTIFIER", "( X )"),
    (
        "KEYWORD_ATTRIBUTE",
        "( X , HASARG , EMPTY ) KEYWORD ( EMPTY ## X , KEYALL )",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Include {
    Transforms,
    Images,
    Intangibles,
    Attributes,
}

impl Include {
    fn from_directive(text: &str) -> Option<Self> {
        match text {
            "\"clang/Basic/TransformTypeTraits.def\"" => Some(Self::Transforms),
            "\"clang/Basic/OpenCLImageTypes.def\"" => Some(Self::Images),
            "\"clang/Basic/HLSLIntangibleTypes.def\"" => Some(Self::Intangibles),
            "\"clang/Basic/RegularKeywordAttrInfo.inc\"" => Some(Self::Attributes),
            _ => None,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Transforms => TRANSFORMS,
            Self::Images => IMAGES,
            Self::Intangibles => INTANGIBLES,
            Self::Attributes => ATTRIBUTES,
        }
    }

    fn macro_name(self) -> &'static str {
        match self {
            Self::Transforms => "TRANSFORM_TYPE_TRAIT_DEF",
            Self::Images => "GENERIC_IMAGE_TYPE",
            Self::Intangibles => "HLSL_INTANGIBLE_TYPE",
            Self::Attributes => "KEYWORD_ATTRIBUTE",
        }
    }
}

enum TokenForm {
    Ordinary,
    Punctuator(String),
    Keyword,
}

struct Token {
    source: &'static str,
    name: String,
    variant: String,
    form: TokenForm,
}

struct Registration {
    source: &'static str,
    spelling: String,
    action: Action,
}

enum Action {
    Keyword(u32),
    Alias { target: String, flags: u32 },
    Operator(String),
    ObjectiveC,
    Notable,
}

#[derive(Default)]
struct Vocabulary {
    tokens: Vec<Token>,
    registrations: Vec<Registration>,
    preprocessor_names: BTreeSet<String>,
}

impl Vocabulary {
    fn read(tables: &Tables, keys: &BTreeMap<&str, u32>) -> io::Result<Self> {
        let input = tables.read(TOKENS)?;
        let lexemes = lex(TOKENS, &input)?;
        let mut reader = Reader::new(TOKENS, &lexemes);
        let mut vocabulary = Self::default();
        let mut active = BTreeSet::new();
        let mut includes = Vec::new();
        while let Some(next) = reader.peek() {
            if next != "#" {
                let invocation = reader
                    .next()
                    .ok_or_else(|| invalid(TOKENS, "missing invocation"))?;
                let arguments = reader.arguments(invocation)?;
                if !active.contains(invocation) {
                    return Err(invalid(
                        TOKENS,
                        format_args!("undefined or unsupported invocation {invocation}"),
                    ));
                }
                vocabulary
                    .row(invocation, &arguments, &active, keys)
                    .map_err(|error| {
                        let arguments = arguments
                            .iter()
                            .map(|argument| display_tokens(argument))
                            .collect::<Vec<_>>();
                        invalid(
                            TOKENS,
                            format_args!("{invocation}({}): {error}", arguments.join(", ")),
                        )
                    })?;
                continue;
            }
            let directive = reader.directive()?;
            let unsupported = || {
                invalid(
                    TOKENS,
                    format_args!("unsupported #{}", display_tokens(directive)),
                )
            };
            match directive {
                [command, name] if command.text == "ifndef" => {
                    let name = name.text;
                    let (_, replacement) = DEFAULTS
                        .iter()
                        .find(|(macro_name, _)| *macro_name == name)
                        .ok_or_else(unsupported)?;
                    reader.expect_directive(&format!("define {name} {replacement}"))?;
                    reader.expect_directive("endif")?;
                    if !active.insert(name) {
                        return Err(invalid(
                            TOKENS,
                            format_args!("duplicate default for {name}"),
                        ));
                    }
                }
                [command, name, replacement @ ..] if command.text == "define" => {
                    let supported = match name.text {
                        "GENERIC_IMAGE_TYPE" => {
                            "( ImgType , Id ) KEYWORD ( ImgType ## _t , KEYOPENCLC | KEYOPENCLCXX )"
                        }
                        "HLSL_INTANGIBLE_TYPE" => {
                            "( Name , Id , SingletonId ) KEYWORD ( Name , KEYHLSL )"
                        }
                        _ => return Err(unsupported()),
                    };
                    if !spelled(replacement, supported) || !active.insert(name.text) {
                        return Err(unsupported());
                    }
                }
                [command, filename] if command.text == "include" => {
                    let include = Include::from_directive(filename.text).ok_or_else(unsupported)?;
                    if includes.contains(&include) || !active.remove(include.macro_name()) {
                        return Err(unsupported());
                    }
                    require_macros(&active, &["KEYWORD", "TOK"])?;
                    includes.push(include);
                    vocabulary.include(tables, include, keys)?;
                }
                [command, name] if command.text == "undef" && active.remove(name.text) => {}
                _ => return Err(unsupported()),
            }
        }
        for include in [
            Include::Transforms,
            Include::Images,
            Include::Intangibles,
            Include::Attributes,
        ] {
            if !includes.contains(&include) {
                return Err(invalid(
                    TOKENS,
                    format_args!("missing include for {}", include.source()),
                ));
            }
        }
        // TokenKinds.def leaves its COROUTINES_KEYWORD default defined.
        active.remove("COROUTINES_KEYWORD");
        if !active.is_empty() {
            return Err(invalid(
                TOKENS,
                format_args!("missing macro cleanup for {active:?}"),
            ));
        }
        Ok(vocabulary)
    }

    fn row(
        &mut self,
        invocation: &str,
        arguments: &[&[Lexeme<'_>]],
        active: &BTreeSet<&str>,
        keys: &BTreeMap<&str, u32>,
    ) -> io::Result<()> {
        let name = |argument| word(TOKENS, argument);
        let flags = |argument| flag_mask(TOKENS, argument, keys);
        match (invocation, arguments) {
            ("TOK", [spelling]) => {
                let spelling = name(spelling)?;
                self.token(
                    TOKENS,
                    spelling,
                    ordinary_variant(spelling),
                    TokenForm::Ordinary,
                );
            }
            ("PUNCTUATOR", [spelling, literal]) => {
                require_macros(active, &["TOK"])?;
                let spelling = name(spelling)?;
                let literal = single(literal)
                    .ok_or_else(|| invalid(TOKENS, "expected one punctuator literal"))?;
                self.token(
                    TOKENS,
                    spelling,
                    punctuator_variant(spelling)?,
                    TokenForm::Punctuator(string_literal(TOKENS, literal)?),
                );
            }
            ("ANNOTATION" | "PRAGMA_ANNOTATION", [spelling]) => {
                if invocation == "PRAGMA_ANNOTATION" {
                    require_macros(active, &["ANNOTATION"])?;
                }
                require_macros(active, &["TOK"])?;
                let spelling = name(spelling)?;
                self.token(
                    TOKENS,
                    &format!("annot_{spelling}"),
                    format!("Annotation{}", pascal_case(spelling)),
                    TokenForm::Ordinary,
                );
            }
            ("PPKEYWORD", [spelling]) => {
                let spelling = name(spelling)?;
                if !self.preprocessor_names.insert(spelling.to_owned()) {
                    return Err(invalid(
                        TOKENS,
                        format_args!("duplicate preprocessor keyword {spelling}"),
                    ));
                }
            }
            ("ALIAS", [spelling, target, mask]) => {
                let literal = single(spelling)
                    .ok_or_else(|| invalid(TOKENS, "expected one alias literal"))?;
                let spelling = string_literal(TOKENS, literal)?;
                if !identifier(&spelling) {
                    return Err(invalid(TOKENS, format_args!("invalid alias {spelling:?}")));
                }
                self.register(
                    TOKENS,
                    &spelling,
                    Action::Alias {
                        target: name(target)?.to_owned(),
                        flags: flags(mask)?,
                    },
                );
            }
            ("CXX_KEYWORD_OPERATOR", [spelling, target]) => self.register(
                TOKENS,
                name(spelling)?,
                Action::Operator(name(target)?.to_owned()),
            ),
            ("OBJC_AT_KEYWORD", [spelling]) => {
                self.register(TOKENS, name(spelling)?, Action::ObjectiveC)
            }
            ("NOTABLE_IDENTIFIER", [spelling]) => {
                self.register(TOKENS, name(spelling)?, Action::Notable)
            }
            ("TESTING_KEYWORD", [spelling, mask]) => {
                require_macros(active, &["KEYWORD", "TOK"])?;
                flags(mask)?;
                // AddKeywords suppresses this invocation and adds the option's
                // keyword after the expansion; tok::TokenKind still includes it.
                let spelling = name(spelling)?;
                if spelling != "__unknown_anytype" {
                    return Err(invalid(TOKENS, "unsupported testing keyword"));
                }
                self.token(
                    TOKENS,
                    spelling,
                    keyword_variant(spelling),
                    TokenForm::Keyword,
                );
            }
            _ => self.keyword_row(invocation, arguments, active, keys)?,
        }
        Ok(())
    }

    fn keyword_row(
        &mut self,
        invocation: &str,
        arguments: &[&[Lexeme<'_>]],
        active: &BTreeSet<&str>,
        keys: &BTreeMap<&str, u32>,
    ) -> io::Result<()> {
        let flags = |argument| flag_mask(TOKENS, argument, keys);
        let (spelling, mask) = match (invocation, arguments) {
            ("KEYWORD", [spelling, mask]) => (*spelling, flags(mask)?),
            ("C99_KEYWORD", [spelling, mask]) => (*spelling, keys["KEYC99"] | flags(mask)?),
            ("C23_KEYWORD", [spelling, mask]) => (*spelling, keys["KEYC23"] | flags(mask)?),
            ("CXX11_KEYWORD", [spelling, mask]) => (*spelling, keys["KEYCXX11"] | flags(mask)?),
            ("CXX20_KEYWORD", [spelling, mask]) => (*spelling, keys["KEYCXX20"] | flags(mask)?),
            ("COROUTINES_KEYWORD", [spelling]) => {
                require_macros(active, &["CXX20_KEYWORD"])?;
                (*spelling, keys["KEYCXX20"] | keys["KEYCOROUTINES"])
            }
            ("MODULES_KEYWORD", [spelling]) => (*spelling, keys["KEYMODULES"]),
            ("TYPE_TRAIT", [arity, spelling, mask])
                if matches!(single(arity), Some("0" | "1" | "2")) =>
            {
                (*spelling, flags(mask)?)
            }
            ("TYPE_TRAIT_1" | "TYPE_TRAIT_2" | "TYPE_TRAIT_N", [spelling, traits, mask]) => {
                require_macros(active, &["TYPE_TRAIT"])?;
                let trait_name = word(TOKENS, traits)?;
                if invocation == "TYPE_TRAIT_2"
                    && spelling.is_empty()
                    && trait_name == "IsDeducible"
                {
                    require_macros(active, &["KEYWORD", "TOK"])?;
                    // TokenKinds.def's internal CTAD trait expands to kw_ and "".
                    self.keyword(TOKENS, "", flags(mask)?);
                    return Ok(());
                }
                (*spelling, flags(mask)?)
            }
            (
                "ARRAY_TYPE_TRAIT" | "UNARY_EXPR_OR_TYPE_TRAIT" | "EXPRESSION_TRAIT",
                [spelling, traits, mask],
            ) => {
                word(TOKENS, traits)?;
                (*spelling, flags(mask)?)
            }
            ("CXX11_UNARY_EXPR_OR_TYPE_TRAIT", [spelling, traits, mask]) => {
                require_macros(active, &["CXX11_KEYWORD"])?;
                word(TOKENS, traits)?;
                (*spelling, keys["KEYCXX11"] | flags(mask)?)
            }
            _ => {
                return Err(invalid(
                    TOKENS,
                    "unsupported keyword expansion or arguments",
                ));
            }
        };
        require_macros(active, &["KEYWORD", "TOK"])?;
        self.keyword(TOKENS, word(TOKENS, spelling)?, mask);
        Ok(())
    }

    fn include(
        &mut self,
        tables: &Tables,
        include: Include,
        keys: &BTreeMap<&str, u32>,
    ) -> io::Result<()> {
        let source = include.source();
        let input = tables.read(source)?;
        let lexemes = lex(source, &input)?;
        if include == Include::Attributes {
            for names in regular_keyword_attributes(&lexemes)?.values() {
                for name in names {
                    self.keyword(source, name, keys["KEYALL"]);
                }
            }
            return Ok(());
        }
        let mut reader = Reader::new(source, &lexemes);
        if include == Include::Images {
            // OpenCLImageTypes.def selects the GENERIC_IMAGE_TYPE branch.
            // Check the branch structure instead of preprocessing other consumers.
            for directive in IMAGE_DIRECTIVES {
                reader.expect_directive(directive)?;
            }
        }
        let mut has_rows = false;
        while let Some(next) = reader.peek() {
            if next == "#" {
                break;
            }
            reader.next();
            let arguments = reader.arguments(next)?;
            has_rows = true;
            match (include, next, arguments.as_slice()) {
                (Include::Transforms, "TRANSFORM_TYPE_TRAIT_DEF", [kind, spelling]) => {
                    word(source, kind)?;
                    self.keyword(
                        source,
                        &format!("__{}", word(source, spelling)?),
                        keys["KEYCXX"],
                    );
                }
                (
                    Include::Images,
                    "IMAGE_READ_TYPE" | "IMAGE_WRITE_TYPE" | "IMAGE_READ_WRITE_TYPE",
                    [spelling, id, extension],
                ) => {
                    let spelling = word(source, spelling)?;
                    word(source, id)?;
                    let extension = single(extension).ok_or_else(|| {
                        invalid(source, format_args!("invalid extension in {next}"))
                    })?;
                    string_literal(source, extension)?;
                    if next == "IMAGE_READ_TYPE" {
                        self.keyword(
                            source,
                            &format!("{spelling}_t"),
                            keys["KEYOPENCLC"] | keys["KEYOPENCLCXX"],
                        );
                    }
                }
                (Include::Intangibles, "HLSL_INTANGIBLE_TYPE", [spelling, id, singleton]) => {
                    word(source, id)?;
                    word(source, singleton)?;
                    self.keyword(source, word(source, spelling)?, keys["KEYHLSL"]);
                }
                _ => {
                    return Err(invalid(
                        source,
                        format_args!("unsupported {next} invocation"),
                    ));
                }
            }
        }
        if !has_rows {
            return Err(invalid(source, "missing macro rows"));
        }
        if include == Include::Images {
            for name in [
                "IMAGE_TYPE",
                "GENERIC_IMAGE_TYPE",
                "IMAGE_READ_TYPE",
                "IMAGE_WRITE_TYPE",
                "IMAGE_READ_WRITE_TYPE",
            ] {
                reader.expect_directive(&format!("undef {name}"))?;
            }
        } else {
            reader.expect_directive(&format!("undef {}", include.macro_name()))?;
        }
        if let Some(next) = reader.peek() {
            return Err(invalid(
                source,
                format_args!("unsupported construct after macro cleanup: {next}"),
            ));
        }
        Ok(())
    }

    fn token(&mut self, source: &'static str, name: &str, variant: String, form: TokenForm) {
        self.tokens.push(Token {
            source,
            name: name.to_owned(),
            variant,
            form,
        });
    }

    fn register(&mut self, source: &'static str, spelling: &str, action: Action) {
        self.registrations.push(Registration {
            source,
            spelling: spelling.to_owned(),
            action,
        });
    }

    fn keyword(&mut self, source: &'static str, spelling: &str, flags: u32) {
        self.token(
            source,
            spelling,
            keyword_variant(spelling),
            TokenForm::Keyword,
        );
        self.register(source, spelling, Action::Keyword(flags));
    }
}

fn require_macros(active: &BTreeSet<&str>, dependencies: &[&str]) -> io::Result<()> {
    for dependency in dependencies {
        if !active.contains(dependency) {
            return Err(invalid(
                TOKENS,
                format_args!("missing expansion dependency {dependency}"),
            ));
        }
    }
    Ok(())
}

const IMAGE_DIRECTIVES: &[&str] = &[
    "ifdef GENERIC_IMAGE_TYPE",
    "define IMAGE_READ_TYPE ( Type , Id , Ext ) GENERIC_IMAGE_TYPE ( Type , Id )",
    "define IMAGE_WRITE_TYPE ( Type , Id , Ext )",
    "define IMAGE_READ_WRITE_TYPE ( Type , Id , Ext )",
    "elif defined ( GENERIC_IMAGE_TYPE_EXT )",
    "define IMAGE_READ_TYPE ( Type , Id , Ext ) GENERIC_IMAGE_TYPE_EXT ( Type , Id ## ROTy , Ext )",
    "define IMAGE_WRITE_TYPE ( Type , Id , Ext ) GENERIC_IMAGE_TYPE_EXT ( Type , Id ## WOTy , Ext )",
    "define IMAGE_READ_WRITE_TYPE ( Type , Id , Ext ) GENERIC_IMAGE_TYPE_EXT ( Type , Id ## RWTy , Ext )",
    "else",
    "ifndef IMAGE_READ_TYPE",
    "define IMAGE_READ_TYPE ( Type , Id , Ext ) IMAGE_TYPE ( Type , Id ## RO , Id ## ROTy , read_only , ro )",
    "endif",
    "ifndef IMAGE_WRITE_TYPE",
    "define IMAGE_WRITE_TYPE ( Type , Id , Ext ) IMAGE_TYPE ( Type , Id ## WO , Id ## WOTy , write_only , wo )",
    "endif",
    "ifndef IMAGE_READ_WRITE_TYPE",
    "define IMAGE_READ_WRITE_TYPE ( Type , Id , Ext ) IMAGE_TYPE ( Type , Id ## RW , Id ## RWTy , read_write , rw )",
    "endif",
    "endif",
];

// ClangAttrEmitter.cpp::EmitClangRegularKeywordAttributeInfo visits Attr
// definitions in record-name order, retaining the order within each Spellings
// list. The TokenKinds.def KEYWORD_ATTRIBUTE default does not read HASARG.
fn regular_keyword_attributes<'input>(
    lexemes: &[Lexeme<'input>],
) -> io::Result<BTreeMap<&'input str, Vec<String>>> {
    let mut reader = Reader::new(ATTRIBUTES, lexemes);
    let mut attribute_classes = BTreeSet::new();
    let mut definitions = BTreeMap::new();
    let mut saw_regular_class = false;
    while let Some(construct) = reader.next() {
        if construct == "include" {
            let filename = reader.next();
            if !matches!(
                filename,
                Some(
                    "\"clang/Basic/AttrDocs.td\""
                        | "\"clang/Basic/DeclNodes.td\""
                        | "\"clang/Basic/StmtNodes.td\""
                )
            ) {
                return Err(invalid(
                    ATTRIBUTES,
                    format_args!("unsupported include {filename:?}"),
                ));
            }
            continue;
        }
        if !matches!(construct, "class" | "def") {
            return Err(invalid(
                ATTRIBUTES,
                format_args!("unsupported top-level construct {construct}"),
            ));
        }
        let name = reader.peek().filter(|name| identifier(name));
        if name.is_some() {
            reader.next();
        }
        if construct == "class" && name == Some("RegularKeyword") {
            reader.expect("< string name > : Keyword < name , 0 > { }")?;
            if saw_regular_class {
                return Err(invalid(ATTRIBUTES, "duplicate class RegularKeyword"));
            }
            saw_regular_class = true;
            continue;
        }
        if construct == "class" && name == Some("Keyword") {
            reader.expect("< string name , bit hasOwnParseRules > : Spelling < name , \"Keyword\" > { bit HasOwnParseRules = hasOwnParseRules ; }")?;
            continue;
        }
        if construct == "class" && name == Some("CustomKeyword") {
            reader.expect("< string name > : Keyword < name , 1 > { }")?;
            continue;
        }
        if reader.peek() == Some("<") {
            let parameters = reader.group("<", ">")?;
            reject_indirect_keyword_spellings(parameters)?;
        }
        let mut is_attribute = name == Some("Attr");
        if reader.take(":") {
            loop {
                let base = reader
                    .next()
                    .filter(|base| identifier(base))
                    .ok_or_else(|| {
                        invalid(
                            ATTRIBUTES,
                            format_args!("expected base of {construct} {name:?}"),
                        )
                    })?;
                if matches!(base, "RegularKeyword" | "CustomKeyword" | "Keyword") {
                    return Err(invalid(
                        ATTRIBUTES,
                        format_args!("unsupported base {base} of {name:?}"),
                    ));
                }
                is_attribute |= attribute_classes.contains(base);
                if reader.peek() == Some("<") {
                    let arguments = reader.group("<", ">")?;
                    reject_indirect_keyword_spellings(arguments)?;
                }
                if !reader.take(",") {
                    break;
                }
            }
        }
        if construct == "class" && is_attribute {
            let name = name.ok_or_else(|| invalid(ATTRIBUTES, "unnamed attribute class"))?;
            attribute_classes.insert(name);
        }
        if reader.take(";") {
            continue;
        }
        let body = reader.group("{", "}")?;
        let spellings = record_regular_spellings(body)?;
        if !spellings.is_empty() {
            let name = name
                .filter(|_| construct == "def" && is_attribute && saw_regular_class)
                .ok_or_else(|| {
                    invalid(
                        ATTRIBUTES,
                        format_args!(
                            "unsupported RegularKeyword spellings in {construct} {name:?}"
                        ),
                    )
                })?;
            if definitions.insert(name, spellings).is_some() {
                return Err(invalid(
                    ATTRIBUTES,
                    format_args!("duplicate attribute definition {name}"),
                ));
            }
        }
    }
    if definitions.is_empty() {
        return Err(invalid(
            ATTRIBUTES,
            "no regular keyword attribute spellings",
        ));
    }
    Ok(definitions)
}

fn reject_indirect_keyword_spellings(lexemes: &[Lexeme<'_>]) -> io::Result<()> {
    if let Some(unhandled) = lexemes
        .iter()
        .map(|lexeme| lexeme.text)
        .find(|text| matches!(*text, "RegularKeyword" | "Keyword" | "\"Keyword\""))
    {
        return Err(invalid(
            ATTRIBUTES,
            format_args!(
                "unsupported {unhandled} spelling in {}",
                display_tokens(lexemes)
            ),
        ));
    }
    Ok(())
}

fn record_regular_spellings(body: &[Lexeme<'_>]) -> io::Result<Vec<String>> {
    let mut reader = Reader::new(ATTRIBUTES, body);
    let mut spellings = Vec::new();
    let mut depth = 0;
    let mut saw_spellings = false;
    while let Some(token) = reader.peek() {
        if depth == 0
            && reader
                .remaining
                .get(..3)
                .is_some_and(|prefix| spelled(prefix, "let Spellings ="))
        {
            if saw_spellings {
                return Err(invalid(ATTRIBUTES, "duplicate let Spellings in record"));
            }
            saw_spellings = true;
            reader.expect("let Spellings =")?;
            let entries = reader.group("[", "]")?;
            reader.expect(";")?;
            let mut list = Reader::new(ATTRIBUTES, entries);
            while let Some(form) = list.next() {
                let parameters = list.group("<", ">")?;
                if form == "RegularKeyword" {
                    let spelling = single(parameters).ok_or_else(|| {
                        invalid(ATTRIBUTES, "expected one RegularKeyword spelling")
                    })?;
                    let spelling = string_literal(ATTRIBUTES, spelling)?;
                    if !identifier(&spelling) {
                        return Err(invalid(
                            ATTRIBUTES,
                            format_args!("invalid RegularKeyword spelling {spelling:?}"),
                        ));
                    }
                    spellings.push(spelling);
                } else {
                    if matches!(form, "Keyword" | "\"Keyword\"") {
                        return Err(invalid(
                            ATTRIBUTES,
                            format_args!("unsupported spelling form {form}"),
                        ));
                    }
                    reject_indirect_keyword_spellings(parameters)?;
                }
                if list.peek().is_some() {
                    list.expect(",")?;
                }
            }
        } else {
            match token {
                "{" => depth += 1,
                "}" => depth -= 1,
                "RegularKeyword" | "Keyword" | "\"Keyword\"" => {
                    return Err(invalid(
                        ATTRIBUTES,
                        format_args!("unsupported spelling outside direct let Spellings: {token}"),
                    ));
                }
                _ => {}
            }
            reader.next();
        }
    }
    Ok(spellings)
}

fn pascal_case(spelling: &str) -> String {
    let mut name = String::new();
    for component in spelling.split('_') {
        let mut letters = component.chars();
        if let Some(first) = letters.next() {
            name.push(first.to_ascii_uppercase());
            if component.bytes().any(|byte| byte.is_ascii_lowercase()) {
                name.push_str(letters.as_str());
            } else {
                name.extend(letters.map(|letter| letter.to_ascii_lowercase()));
            }
        }
    }
    name
}

fn keyword_variant(spelling: &str) -> String {
    if spelling.is_empty() {
        return "KeywordEmptySpelling".to_owned();
    }
    let stem = spelling.trim_start_matches('_');
    let mut variant = String::from("Keyword");
    for _ in stem.len()..spelling.len() {
        variant.push_str("Underscore");
    }
    variant.push_str(&pascal_case(stem));
    variant
}

fn ordinary_variant(spelling: &str) -> String {
    match spelling {
        "eof" => "EndOfFile".to_owned(),
        "eod" => "EndOfDirective".to_owned(),
        "char_constant" => "CharacterConstant".to_owned(),
        "wide_char_constant" => "WideCharacterConstant".to_owned(),
        "utf8_char_constant" => "Utf8CharacterConstant".to_owned(),
        "utf16_char_constant" => "Utf16CharacterConstant".to_owned(),
        "utf32_char_constant" => "Utf32CharacterConstant".to_owned(),
        _ => pascal_case(spelling),
    }
}

fn punctuator_variant(spelling: &str) -> io::Result<String> {
    Ok(match spelling {
        "l_square" => "LeftSquareBracket",
        "r_square" => "RightSquareBracket",
        "l_paren" => "LeftParenthesis",
        "r_paren" => "RightParenthesis",
        "l_brace" => "LeftBrace",
        "r_brace" => "RightBrace",
        "period" => "Period",
        "ellipsis" => "Ellipsis",
        "amp" => "Ampersand",
        "ampamp" => "AmpersandAmpersand",
        "ampequal" => "AmpersandEqual",
        "star" => "Star",
        "starequal" => "StarEqual",
        "plus" => "Plus",
        "plusplus" => "PlusPlus",
        "plusequal" => "PlusEqual",
        "minus" => "Minus",
        "arrow" => "Arrow",
        "minusminus" => "MinusMinus",
        "minusequal" => "MinusEqual",
        "tilde" => "Tilde",
        "exclaim" => "Exclamation",
        "exclaimequal" => "ExclamationEqual",
        "slash" => "Slash",
        "slashequal" => "SlashEqual",
        "percent" => "Percent",
        "percentequal" => "PercentEqual",
        "less" => "Less",
        "lessless" => "LessLess",
        "lessequal" => "LessEqual",
        "lesslessequal" => "LessLessEqual",
        "spaceship" => "Spaceship",
        "greater" => "Greater",
        "greatergreater" => "GreaterGreater",
        "greaterequal" => "GreaterEqual",
        "greatergreaterequal" => "GreaterGreaterEqual",
        "caret" => "Caret",
        "caretcaret" => "CaretCaret",
        "caretequal" => "CaretEqual",
        "pipe" => "Pipe",
        "pipepipe" => "PipePipe",
        "pipeequal" => "PipeEqual",
        "question" => "QuestionMark",
        "colon" => "Colon",
        "semi" => "Semicolon",
        "equal" => "Equal",
        "equalequal" => "EqualEqual",
        "comma" => "Comma",
        "hash" => "Hash",
        "hashhash" => "HashHash",
        "hashat" => "HashAt",
        "periodstar" => "PeriodStar",
        "arrowstar" => "ArrowStar",
        "coloncolon" => "ColonColon",
        "at" => "AtSign",
        "lesslessless" => "LessLessLess",
        "greatergreatergreater" => "GreaterGreaterGreater",
        _ => {
            return Err(invalid(
                TOKENS,
                format_args!("unmapped punctuator {spelling}"),
            ));
        }
    }
    .to_owned())
}

#[derive(Default)]
struct Variants<'vocabulary> {
    keywords: BTreeMap<&'vocabulary str, &'vocabulary str>,
    punctuators: BTreeMap<&'vocabulary str, &'vocabulary str>,
}

impl Vocabulary {
    fn validate(&self) -> io::Result<Variants<'_>> {
        let mut variants = Variants::default();
        let mut rust_names = BTreeMap::new();
        let mut clang_names = BTreeSet::new();
        let mut literal_punctuators = BTreeSet::new();
        for token in &self.tokens {
            let name = token.name.as_str();
            let variant = token.variant.as_str();
            let clang_name = match &token.form {
                TokenForm::Ordinary => name.to_owned(),
                TokenForm::Punctuator(spelling) => {
                    variants.punctuators.insert(name, variant);
                    if spelling.is_empty() || !literal_punctuators.insert(spelling) {
                        return Err(invalid(
                            token.source,
                            format_args!(
                                "empty or duplicate punctuator spelling {spelling:?} for {name}"
                            ),
                        ));
                    }
                    name.to_owned()
                }
                TokenForm::Keyword => {
                    variants.keywords.insert(name, variant);
                    format!("kw_{name}")
                }
            };
            if !clang_names.insert(clang_name.clone()) {
                return Err(invalid(
                    token.source,
                    format_args!("duplicate token {clang_name}"),
                ));
            }
            if let Some(prior) = rust_names.insert(variant, clang_name.clone()) {
                return Err(invalid(
                    token.source,
                    format_args!(
                        "{prior} and {clang_name} collide on {variant}; supply an explicit spelling mapping"
                    ),
                ));
            }
        }

        let mut words = BTreeMap::new();
        let mut objective_c = BTreeSet::new();
        let mut notable = BTreeSet::new();
        for row in &self.registrations {
            let spelling = row.spelling.as_str();
            let (target, known) = match &row.action {
                Action::Keyword(_) => (spelling, variants.keywords.contains_key(spelling)),
                Action::Alias { target, .. } => (
                    target.as_str(),
                    variants.keywords.contains_key(target.as_str()),
                ),
                Action::Operator(target) => (
                    target.as_str(),
                    variants.punctuators.contains_key(target.as_str()),
                ),
                Action::ObjectiveC | Action::Notable => {
                    let ids = if matches!(row.action, Action::ObjectiveC) {
                        &mut objective_c
                    } else {
                        &mut notable
                    };
                    if !ids.insert(pascal_case(spelling)) {
                        return Err(invalid(
                            row.source,
                            format_args!("identifier ID collision for {spelling}"),
                        ));
                    }
                    continue;
                }
            };
            if !known {
                return Err(invalid(
                    row.source,
                    format_args!("unknown token target {target} for {spelling:?}"),
                ));
            }
            if let Some(prior) = words.insert(spelling, &row.action) {
                // TokenKinds.def intentionally registers C++ private before
                // the OpenCL C alias; AddKeywords may overwrite the token ID.
                if !matches!((spelling, prior, &row.action),
                    ("private", Action::Keyword(_), Action::Alias { target, .. }) if target == "__private")
                {
                    return Err(invalid(
                        row.source,
                        format_args!("colliding identifier registrations for {spelling:?}"),
                    ));
                }
            }
        }
        Ok(variants)
    }

    fn render_tokens(&self) -> Result<String, fmt::Error> {
        let mut output = String::from(
            "/// A C-family token kind from Clang's token database.\n\
             ///\n\
             /// Raw words are `RawIdentifier`. Cooking classifies them into keywords,\n\
             /// operator names, or `Identifier`. The enum also includes Clang vocabulary\n\
             /// used in phases outside this lexer, such as preprocessing and parsing.\n\
             #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]\n\
             pub enum TokenKind {\n",
        );
        for token in &self.tokens {
            let documentation = match &token.form {
                TokenForm::Keyword => format!("Keyword with canonical spelling `{}`.", token.name),
                TokenForm::Punctuator(spelling) => {
                    format!("Punctuator with canonical spelling `{spelling}`.")
                }
                TokenForm::Ordinary => match token.name.as_str() {
                    "unknown" => "A byte or sequence that did not form a recognized token.".to_owned(),
                    "eof" => "An end-of-file sentinel; excluded from normal stream iteration.".to_owned(),
                    "eod" => "Clang's end-of-directive marker; not emitted by this lexer.".to_owned(),
                    "code_completion" => "Clang's code-completion marker; not emitted by this lexer.".to_owned(),
                    "comment" => "A retained line or block comment.".to_owned(),
                    "identifier" => "An identifier that did not resolve to a keyword or operator name when cooked.".to_owned(),
                    "raw_identifier" => "An unclassified word in a raw token stream.".to_owned(),
                    "numeric_constant" => "A preprocessing number. Its value and validity are not checked.".to_owned(),
                    "binary_data" => "Data produced by Clang's `#embed`; not emitted by this lexer.".to_owned(),
                    "header_name" => "A header-name recognized during preprocessing; not emitted by this lexer.".to_owned(),
                    name if name.ends_with("char_constant") => "A character literal in the indicated encoding, without evaluation.".to_owned(),
                    name if name.ends_with("string_literal") => "A string literal in the indicated encoding, without unescaping or concatenation.".to_owned(),
                    name if name.starts_with("annot_") => format!("Clang annotation `{name}`; not emitted by this lexer."),
                    name => format!("Clang token `{name}`."),
                },
            };
            writeln!(
                output,
                "    #[doc = {documentation:?}]\n    {},",
                token.variant
            )?;
        }
        output.push_str(
            "}\n\nimpl TokenKind {\n\
             \x20   /// The Clang name used by the token dump, such as `l_paren` or `int`.\n\
             \x20   /// This is not the text of a particular token.\n\
             \x20   pub const fn name(self) -> &'static str {\n\
             \x20       match self {\n",
        );
        // TokenKinds.cpp::getTokenName / getPunctuatorSpelling / getKeywordSpelling.
        for token in &self.tokens {
            writeln!(
                output,
                "            Self::{} => {:?},",
                token.variant, token.name
            )?;
        }
        output.push_str(
            "        }\n    }\n\n\
             \x20   /// The canonical punctuation spelling, if any.\n\
             \x20   /// Alternate spellings share a kind: `<:` has canonical spelling `[`,\n\
             \x20   /// even though its actual text is `<:`.\n\
             \x20   pub const fn punctuator_spelling(self) -> Option<&'static str> {\n\
             \x20       match self {\n",
        );
        for token in &self.tokens {
            if let TokenForm::Punctuator(spelling) = &token.form {
                writeln!(
                    output,
                    "            Self::{} => Some({spelling:?}),",
                    token.variant
                )?;
            }
        }
        output.push_str(
            "            _ => None,\n        }\n    }\n\n\
             \x20   /// The canonical keyword spelling, if any.\n\
             \x20   /// Keyword aliases share the canonical kind; cooked operator names such\n\
             \x20   /// as `and` have punctuator kinds instead.\n\
             \x20   pub const fn keyword_spelling(self) -> Option<&'static str> {\n\
             \x20       match self {\n",
        );
        for token in &self.tokens {
            if matches!(token.form, TokenForm::Keyword) {
                writeln!(
                    output,
                    "            Self::{} => Some({:?}),",
                    token.variant, token.name
                )?;
            }
        }
        output.push_str("            _ => None,\n        }\n    }\n}\n");
        Ok(output)
    }

    fn render_registrations(
        &self,
        keys: &BTreeMap<&str, u32>,
        variants: &Variants<'_>,
    ) -> Result<String, fmt::Error> {
        let mut output = String::from("use super::token_kinds::TokenKind;\n\n");
        for &name in KEY_BITS.iter().chain(["KEYALL"].iter()) {
            writeln!(output, "pub(super) const {name}: u32 = {:#x};", keys[name])?;
        }
        for (name, select) in [
            ("ObjectiveCKeywordKind", Action::ObjectiveC),
            ("NotableIdentifierKind", Action::Notable),
        ] {
            writeln!(
                output,
                "\n#[derive(Clone, Copy, Debug, Eq, PartialEq)]\npub(super) enum {name} {{"
            )?;
            for row in &self.registrations {
                if matches!(
                    (&select, &row.action),
                    (Action::ObjectiveC, Action::ObjectiveC) | (Action::Notable, Action::Notable)
                ) {
                    writeln!(output, "    {},", pascal_case(&row.spelling))?;
                }
            }
            output.push_str("}\n");
        }
        output.push_str(
            "\n#[derive(Clone, Copy)]\n\
             pub(super) enum KeywordRegistration {\n\
             \x20   Keyword { spelling: &'static [u8], kind: TokenKind, flags: u32 },\n\
             \x20   Alias { spelling: &'static [u8], kind: TokenKind, flags: u32 },\n\
             \x20   Operator { spelling: &'static [u8], kind: TokenKind },\n\
             \x20   ObjectiveC { spelling: &'static [u8], kind: ObjectiveCKeywordKind },\n\
             \x20   Notable { spelling: &'static [u8], kind: NotableIdentifierKind },\n\
             }\n\n\
             pub(super) const KEYWORD_REGISTRATIONS: &[KeywordRegistration] = &[\n",
        );
        // IdentifierTable.cpp::AddKeywords uses the declaration expansion in
        // order, not an identifier-keyed set: registration can overwrite a kind.
        for row in &self.registrations {
            let spelling = row.spelling.as_str();
            let (action, kind, flags) = match &row.action {
                Action::Keyword(flags) => (
                    "Keyword",
                    format!("TokenKind::{}", variants.keywords[spelling]),
                    Some(flags),
                ),
                Action::Alias { target, flags } => (
                    "Alias",
                    format!("TokenKind::{}", variants.keywords[target.as_str()]),
                    Some(flags),
                ),
                Action::Operator(target) => (
                    "Operator",
                    format!("TokenKind::{}", variants.punctuators[target.as_str()]),
                    None,
                ),
                Action::ObjectiveC => (
                    "ObjectiveC",
                    format!("ObjectiveCKeywordKind::{}", pascal_case(spelling)),
                    None,
                ),
                Action::Notable => (
                    "Notable",
                    format!("NotableIdentifierKind::{}", pascal_case(spelling)),
                    None,
                ),
            };
            write!(
                output,
                "    KeywordRegistration::{action} {{ spelling: b{spelling:?}, kind: {kind}"
            )?;
            if let Some(flags) = flags {
                write!(output, ", flags: {flags:#x}")?;
            }
            output.push_str(" },\n");
        }
        output.push_str("];\n");
        Ok(output)
    }
}
