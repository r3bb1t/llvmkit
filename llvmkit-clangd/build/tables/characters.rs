use std::fmt::Write as _;
use std::io;

use super::Tables;

const CHAR_INFO: &str = "clang/lib/Basic/CharInfo.cpp";
const UNICODE_RANGES: &str = "clang/lib/Lex/UnicodeCharSets.h";
const UNICODE_NAMES: &str = "llvm/lib/Support/UnicodeNameToCodepointGenerated.cpp";

pub(super) fn generate(tables: &Tables) -> io::Result<()> {
    tables.write(
        "character_classes.rs",
        character_classes(&tables.read(CHAR_INFO)?)?,
    )?;
    tables.write(
        "unicode_ranges.rs",
        unicode_ranges(&tables.read(UNICODE_RANGES)?)?,
    )?;
    unicode_names(tables, &tables.read(UNICODE_NAMES)?)
}

const DIGIT: u16 = 0x0008;
const HEX_LETTER: u16 = 0x0010;
const UPPER: u16 = 0x0020;
const LOWER: u16 = 0x0040;
const UNDERSCORE: u16 = 0x0080;

// clang/include/clang/Basic/CharInfo.h: charinfo's class flags.
const FLAGS: &[(&str, u16)] = &[
    ("CHAR_HORZ_WS", 0x0001),
    ("CHAR_VERT_WS", 0x0002),
    ("CHAR_SPACE", 0x0004),
    ("CHAR_DIGIT", DIGIT),
    ("CHAR_XLETTER", HEX_LETTER),
    ("CHAR_UPPER", UPPER),
    ("CHAR_LOWER", LOWER),
    ("CHAR_UNDER", UNDERSCORE),
    ("CHAR_PERIOD", 0x0100),
    ("CHAR_PUNCT", 0x0200),
];

fn character_classes(source: &str) -> io::Result<String> {
    let mut input = Input::new(CHAR_INFO, source);
    input.expect("# include \"clang/Basic/CharInfo.h\" using namespace clang :: charinfo ;")?;
    input.expect("const uint16_t clang :: charinfo :: InfoTable [ 256 ] = {")?;

    // InfoTable's aggregate initialization zero-fills the omitted entries.
    let mut classes = [0; 256];
    let mut remaining = classes.iter_mut();
    while input.peek()? != Some("}") {
        let token = input.take()?;
        let class = match token {
            "0" => 0,
            "CHAR_XUPPER" => HEX_LETTER | UPPER,
            "CHAR_XLOWER" => HEX_LETTER | LOWER,
            name => FLAGS
                .iter()
                .find_map(|&(flag, bits)| (name == flag).then_some(bits))
                .ok_or_else(|| input.invalid(format_args!("unknown InfoTable class {name:?}")))?,
        };
        *remaining.next().ok_or_else(|| {
            input.invalid(format_args!(
                "InfoTable exceeds its declared extent at {token:?}"
            ))
        })? = class;
        if input.peek()? != Some("}") {
            input.expect(",")?;
        }
    }
    input.expect("} ;")?;
    input.finish()?;

    let mut output = generated_header(CHAR_INFO);
    for (name, value) in FLAGS {
        // Hex-letter membership is preserved in the table; the reachable
        // predicates do not query that bit on its own.
        if *value != HEX_LETTER {
            writeln!(output, "const {name}: u16 = {value:#06x};").map_err(io::Error::other)?;
        }
    }
    writeln!(output, "const CHARACTER_CLASSES: [u16; 256] = {classes:?};")
        .map_err(io::Error::other)?;
    // CharInfo.h::isAsciiIdentifierContinue defines IDContinue as this mask.
    let continuations = classes.map(|class| class & (UPPER | LOWER | DIGIT | UNDERSCORE) != 0);
    writeln!(
        output,
        "const ID_CONTINUE: [bool; 256] = {continuations:?};"
    )
    .map_err(io::Error::other)?;
    Ok(output)
}

const RANGE_NAMES: &[(&str, &str)] = &[
    ("XIDStartRanges", "XID_START_RANGES"),
    ("XIDContinueRanges", "XID_CONTINUE_RANGES"),
    (
        "MathematicalNotationProfileIDStartRanges",
        "MATHEMATICAL_NOTATION_PROFILE_ID_START_RANGES",
    ),
    (
        "MathematicalNotationProfileIDContinueRanges",
        "MATHEMATICAL_NOTATION_PROFILE_ID_CONTINUE_RANGES",
    ),
    ("C11AllowedIDCharRanges", "C11_ALLOWED_ID_CHAR_RANGES"),
    ("C99AllowedIDCharRanges", "C99_ALLOWED_ID_CHAR_RANGES"),
    (
        "C11DisallowedInitialIDCharRanges",
        "C11_DISALLOWED_INITIAL_ID_CHAR_RANGES",
    ),
    (
        "C99DisallowedInitialIDCharRanges",
        "C99_DISALLOWED_INITIAL_ID_CHAR_RANGES",
    ),
    (
        "UnicodeWhitespaceCharRanges",
        "UNICODE_WHITESPACE_CHAR_RANGES",
    ),
];

fn unicode_ranges(source: &str) -> io::Result<String> {
    let mut input = Input::new(UNICODE_RANGES, source);
    input.expect("# ifndef LLVM_CLANG_LIB_LEX_UNICODECHARSETS_H")?;
    input.expect("# define LLVM_CLANG_LIB_LEX_UNICODECHARSETS_H")?;
    input.expect("# include \"llvm/Support/UnicodeCharRanges.h\"")?;
    let mut output = generated_header(UNICODE_RANGES);
    for &(upstream, rust) in RANGE_NAMES {
        input.expect("static const llvm :: sys :: UnicodeCharRange")?;
        input.expect(upstream)?;
        input.expect("[ ] = {")?;
        writeln!(output, "const {rust}: &[(u32, u32)] = &[").map_err(io::Error::other)?;
        let mut previous_end = None;
        while input.peek()? != Some("}") {
            input.expect("{")?;
            let start = input.hex(upstream)?;
            input.expect(",")?;
            let end = input.hex(upstream)?;
            input.expect("}")?;
            // llvm/Support/UnicodeCharRanges.h::UnicodeCharSet requires ordered,
            // nonoverlapping ranges; keep the declaration order, never sort.
            if start > end || end > 0x10_ffff || previous_end.is_some_and(|last| last >= start) {
                return Err(input.invalid(format_args!(
                    "invalid {upstream} range {start:#x}..={end:#x}"
                )));
            }
            previous_end = Some(end);
            writeln!(output, "    ({start:#x}, {end:#x}),").map_err(io::Error::other)?;
            if input.peek()? != Some("}") {
                input.expect(",")?;
            }
        }
        if previous_end.is_none() {
            return Err(input.invalid(format_args!("empty {upstream}")));
        }
        input.expect("} ;")?;
        output.push_str("];\n");
    }
    input.expect("# endif")?;
    input.finish()?;
    Ok(output)
}

fn unicode_names(tables: &Tables, source: &str) -> io::Result<()> {
    let mut input = Input::new(UNICODE_NAMES, source);
    input.expect(
        "# include \"llvm/Support/Compiler.h\" # include < cstddef > # include < cstdint >",
    )?;
    input.expect("namespace llvm { namespace sys { namespace unicode {")?;
    input.expect("extern const char * const UnicodeNameToCodepointDict ;")?;
    input.expect("extern const uint8_t * const UnicodeNameToCodepointIndex ;")?;
    input.expect("extern const std :: size_t UnicodeNameToCodepointIndexSize ;")?;
    input.expect("extern const std :: size_t UnicodeNameToCodepointLargestNameSize ;")?;
    input.expect("const char * const UnicodeNameToCodepointDict =")?;

    // UnicodeNameMappingGenerator emits the dictionary as a C string literal.
    // Adjacent literals preserve their interior spaces; the C terminator is
    // not part of Dict's payload (the reader takes explicitly sized slices).
    let mut dictionary = Vec::new();
    while input.peek()? != Some(";") {
        let token = input.take()?;
        let text = token
            .strip_prefix('"')
            .and_then(|text| text.strip_suffix('"'));
        let text = text.filter(|text| {
            text.bytes()
                .all(|byte| matches!(byte, b'A'..=b'Z' | b'0'..=b'9' | b' ' | b'_' | b'-'))
        });
        let text = text.ok_or_else(|| {
            input.invalid(format_args!(
                "invalid UnicodeNameToCodepointDict fragment {token:?}"
            ))
        })?;
        dictionary.extend_from_slice(text.as_bytes());
    }
    if dictionary.is_empty() {
        return Err(input.invalid("empty UnicodeNameToCodepointDict"));
    }
    input.expect("; const uint8_t UnicodeNameToCodepointIndex_ [")?;
    let extent = input.decimal("UnicodeNameToCodepointIndex_ extent")?;
    input.expect("] = {")?;
    let mut index = Vec::new();
    loop {
        let token = input.take()?;
        // UnicodeNameMappingGenerator writes the serialized bytes in hex,
        // then appends a decimal zero included in the declared size.
        if token == "0" {
            index.push(0);
            input.expect("} ;")?;
            break;
        }
        let byte = parse_hex(token)
            .and_then(|value| u8::try_from(value).ok())
            .ok_or_else(|| {
                input.invalid(format_args!(
                    "invalid UnicodeNameToCodepointIndex_ byte {token:?}"
                ))
            })?;
        index.push(byte);
        input.expect(",")?;
    }
    input.expect(
        "const uint8_t * const UnicodeNameToCodepointIndex = UnicodeNameToCodepointIndex_ ;",
    )?;
    input.expect("const std :: size_t UnicodeNameToCodepointIndexSize =")?;
    let size = input.decimal("UnicodeNameToCodepointIndexSize")?;
    if index.len() != extent || size != extent {
        return Err(input.invalid(format_args!(
            "UnicodeNameToCodepointIndexSize {size}, declaration extent {extent}, initializer length {}",
            index.len()
        )));
    }
    input.expect("; const std :: size_t UnicodeNameToCodepointLargestNameSize =")?;
    let largest_name = input.decimal("UnicodeNameToCodepointLargestNameSize")?;
    if largest_name == 0 {
        return Err(input.invalid("UnicodeNameToCodepointLargestNameSize cannot be zero"));
    }
    input.expect("; } } }")?;
    input.finish()?;

    let mut output = generated_header(UNICODE_NAMES);
    output
        .push_str("// Unicode terms and permission notice are preserved in the vendored input.\n");
    writeln!(output, "const UNICODE_INDEX_SIZE: usize = {size};").map_err(io::Error::other)?;
    writeln!(
        output,
        "const UNICODE_LARGEST_NAME_SIZE: usize = {largest_name};"
    )
    .map_err(io::Error::other)?;
    output.push_str(concat!(
        "const UNICODE_DICTIONARY: &[u8] = include_bytes!(\"unicode_dictionary.bin\");\n",
        "const UNICODE_INDEX: &[u8] = include_bytes!(\"unicode_index.bin\");\n",
    ));
    tables.write("unicode_dictionary.bin", dictionary)?;
    tables.write("unicode_index.bin", index)?;
    tables.write("unicode_names.rs", output)
}

fn generated_header(source: &str) -> String {
    format!("// Generated from {source} (LLVM 23.1.8). Do not edit.\n")
}

fn parse_hex(token: &str) -> Option<u32> {
    let digits = token.strip_prefix("0x")?;
    if digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        u32::from_str_radix(digits, 16).ok()
    } else {
        None
    }
}

// Tokenize only the declaration and initializer syntax these inputs use.
// Tokens borrow the source, including the contents of quoted fragments.
struct Input<'source> {
    path: &'static str,
    remaining: &'source str,
}

impl<'source> Input<'source> {
    fn new(path: &'static str, remaining: &'source str) -> Self {
        Self { path, remaining }
    }

    fn invalid(&self, detail: impl std::fmt::Display) -> io::Error {
        io::Error::other(format!("{}: {detail}", self.path))
    }

    fn peek(&mut self) -> io::Result<Option<&'source str>> {
        loop {
            self.remaining = self.remaining.trim_ascii_start();
            if self.remaining.starts_with("//") {
                self.remaining = self.remaining.split_once('\n').map_or("", |(_, rest)| rest);
            } else if let Some(comment) = self.remaining.strip_prefix("/*") {
                self.remaining = comment
                    .split_once("*/")
                    .map(|(_, rest)| rest)
                    .ok_or_else(|| self.invalid("unterminated block comment"))?;
            } else {
                break;
            }
        }
        let Some(first) = self.remaining.chars().next() else {
            return Ok(None);
        };
        let end = if let Some(quoted) = self.remaining.strip_prefix('"') {
            let end = quoted
                .find(['"', '\n', '\r', '\\'])
                .filter(|&end| quoted.as_bytes().get(end) == Some(&b'"'))
                .ok_or_else(|| {
                    self.invalid(format_args!(
                        "unsupported quoted token {:?}",
                        self.remaining.lines().next().unwrap_or_default()
                    ))
                })?;
            end + 2
        } else if self.remaining.starts_with("::") {
            2
        } else if first.is_ascii_alphanumeric() || first == '_' {
            self.remaining
                .find(|character: char| !character.is_ascii_alphanumeric() && character != '_')
                .unwrap_or(self.remaining.len())
        } else {
            first.len_utf8()
        };
        Ok(Some(&self.remaining[..end]))
    }

    fn take(&mut self) -> io::Result<&'source str> {
        let token = self
            .peek()?
            .ok_or_else(|| self.invalid("unexpected end of input"))?;
        self.remaining = &self.remaining[token.len()..];
        Ok(token)
    }

    fn expect(&mut self, sequence: &str) -> io::Result<()> {
        for expected in sequence.split_ascii_whitespace() {
            match self.peek()? {
                Some(actual) if actual == expected => {
                    self.remaining = &self.remaining[actual.len()..]
                }
                actual => {
                    return Err(self.invalid(format_args!(
                        "expected {expected:?} in {sequence:?}, found {actual:?}"
                    )));
                }
            }
        }
        Ok(())
    }

    fn hex(&mut self, construct: &str) -> io::Result<u32> {
        let token = self.take()?;
        parse_hex(token)
            .ok_or_else(|| self.invalid(format_args!("invalid {construct} endpoint {token:?}")))
    }

    fn decimal(&mut self, construct: &str) -> io::Result<usize> {
        let token = self.take()?;
        token
            .parse()
            .map_err(|error| self.invalid(format_args!("invalid {construct} {token:?}: {error}")))
    }

    fn finish(&mut self) -> io::Result<()> {
        match self.peek()? {
            None => Ok(()),
            Some(token) => Err(self.invalid(format_args!("unexpected trailing token {token:?}"))),
        }
    }
}
