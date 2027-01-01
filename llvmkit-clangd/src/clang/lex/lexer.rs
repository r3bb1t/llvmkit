//! Raw-mode paths from `clang/Lex/Lexer.h` and `clang/lib/Lex/Lexer.cpp`.

mod literals;
mod trivia;
mod words;

use super::super::super::llvm::support::convert_utf::convert_utf8_sequence;
use super::super::super::llvm::support::unicode_name_to_codepoint::{
    name_to_codepoint_loose, name_to_codepoint_strict,
};
use super::super::super::{LanguageFeature, LanguageOptions, Span, TokenKind};
use super::super::basic::char_info::{
    is_ascii, is_ascii_code_point, is_horizontal_whitespace, is_vertical_whitespace, is_whitespace,
};
use super::super::basic::lang_standards::StandardFeature;
use super::token::{RawFlags, RawToken};
use super::unicode_char_sets::{
    C11_ALLOWED_ID_CHAR_RANGES, C11_DISALLOWED_INITIAL_ID_CHAR_RANGES, C99_ALLOWED_ID_CHAR_RANGES,
    C99_DISALLOWED_INITIAL_ID_CHAR_RANGES, MATHEMATICAL_NOTATION_PROFILE_ID_CONTINUE_RANGES,
    MATHEMATICAL_NOTATION_PROFILE_ID_START_RANGES, UNICODE_WHITESPACE_CHAR_RANGES,
    XID_CONTINUE_RANGES, XID_START_RANGES,
};
use std::borrow::Cow;

#[derive(Clone, Copy)]
struct SizedByte {
    byte: u8,
    width: usize,
}

/// The physical backing buffer is not NUL-terminated; `physical` provides
/// `BufferEnd[0]` virtually. EOF tests use the position, not the byte value.
struct ByteCursor<'source> {
    source: &'source [u8],
    options: &'source LanguageOptions,
}

// The warning path uses DecodeTrigraphChar even when trigraphs are disabled;
// the no-warning path guards on Trigraphs before reading the other bytes.
enum Translation<'token> {
    Raw(Option<&'token mut RawFlags>),
    NoWarnings,
}

fn is_obviously_simple_character(byte: u8) -> bool {
    byte != b'?' && byte != b'\\'
}

fn trigraph_for_letter(letter: u8) -> Option<u8> {
    Some(match letter {
        b'=' => b'#',
        b')' => b']',
        b'(' => b'[',
        b'!' => b'|',
        b'\'' => b'^',
        b'>' => b'}',
        b'/' => b'\\',
        b'<' => b'{',
        b'-' => b'~',
        _ => return None,
    })
}

fn decode_trigraph_char(letter: u8, trigraphs: bool) -> Option<u8> {
    let decoded = trigraph_for_letter(letter)?;
    // DecodeTrigraphChar warns about both recognized spellings only with a PP.
    trigraphs.then_some(decoded)
}

impl ByteCursor<'_> {
    fn physical(&self, position: usize) -> u8 {
        self.source.get(position).copied().unwrap_or(0)
    }

    fn get_escaped_new_line_size(&self, position: usize) -> Option<usize> {
        let mut size = 0;
        while is_whitespace(self.physical(position + size)) {
            size += 1;
            let byte = self.physical(position + size - 1);
            if byte != b'\n' && byte != b'\r' {
                continue;
            }
            let next = self.physical(position + size);
            if (next == b'\r' || next == b'\n') && byte != next {
                size += 1;
            }
            return Some(size);
        }
        None
    }

    fn get_char_and_size(&self, position: usize) -> SizedByte {
        let byte = self.physical(position);
        if is_obviously_simple_character(byte) {
            return SizedByte { byte, width: 1 };
        }
        self.slow_character(position, Translation::Raw(None))
    }

    fn get_and_advance_char(&self, position: &mut usize, flags: &mut RawFlags) -> u8 {
        let byte = self.physical(*position);
        if is_obviously_simple_character(byte) {
            *position += 1;
            return byte;
        }
        let sized = self.slow_character(*position, Translation::Raw(Some(flags)));
        *position += sized.width;
        sized.byte
    }

    fn consume_char(&self, position: usize, width: usize, flags: &mut RawFlags) -> usize {
        if width == 1 {
            return position + width;
        }
        position
            + self
                .slow_character(position, Translation::Raw(Some(flags)))
                .width
    }

    fn get_char_and_size_no_warn(&self, position: usize) -> SizedByte {
        let byte = self.physical(position);
        if is_obviously_simple_character(byte) {
            return SizedByte { byte, width: 1 };
        }
        self.slow_character(position, Translation::NoWarnings)
    }

    fn slow_character(&self, start: usize, mut translation: Translation<'_>) -> SizedByte {
        let mut position = start;
        let trigraphs = self.options.feature(LanguageFeature::Trigraphs);
        loop {
            let byte = self.physical(position);
            if byte == b'\\' {
                position += 1;
            } else {
                let decoded = match translation {
                    Translation::Raw(_) => {
                        if byte == b'?' && self.physical(position + 1) == b'?' {
                            decode_trigraph_char(self.physical(position + 2), trigraphs)
                        } else {
                            None
                        }
                    }
                    Translation::NoWarnings => {
                        if trigraphs && byte == b'?' && self.physical(position + 1) == b'?' {
                            trigraph_for_letter(self.physical(position + 2))
                        } else {
                            None
                        }
                    }
                };
                let Some(decoded) = decoded else {
                    return SizedByte {
                        byte,
                        width: position - start + 1,
                    };
                };
                if let Translation::Raw(Some(flags)) = &mut translation {
                    flags.needs_cleaning = true;
                }
                position += 3;
                if decoded != b'\\' {
                    return SizedByte {
                        byte: decoded,
                        width: position - start,
                    };
                }
            }

            // The Slash label is entered both by a literal backslash and a
            // backslash produced by trigraph translation.
            if !is_whitespace(self.physical(position)) {
                return SizedByte {
                    byte: b'\\',
                    width: position - start,
                };
            }
            let Some(size) = self.get_escaped_new_line_size(position) else {
                return SizedByte {
                    byte: b'\\',
                    width: position - start,
                };
            };
            if let Translation::Raw(Some(flags)) = &mut translation {
                flags.needs_cleaning = true;
            }
            // Tail calls in getCharAndSizeSlow and getCharAndSizeSlowNoWarn.
            position += size;
        }
    }

    fn try_read_numeric_ucn(&self, start: &mut usize, flags: Option<&mut RawFlags>) -> Option<u32> {
        let kind = self.get_char_and_size(*start);
        let digits = match kind.byte {
            b'u' => 4,
            b'U' => 8,
            _ => return None,
        };
        if !self.options.standard(StandardFeature::Cpp)
            && !self.options.standard(StandardFeature::C99)
        {
            return None;
        }
        let mut position = *start + kind.width;
        let mut delimited = false;
        let mut count = 0;
        let mut value = 0;
        while count != digits || delimited {
            let sized = self.get_char_and_size(position);
            if !delimited && count == 0 && sized.byte == b'{' {
                delimited = true;
                position += sized.width;
                continue;
            }
            if delimited && sized.byte == b'}' {
                position += sized.width;
                break;
            }
            let Some(digit) = char::from(sized.byte).to_digit(16) else {
                if !delimited {
                    break;
                }
                return None;
            };
            if value & 0xF000_0000 != 0 {
                return None;
            }
            value = (value << 4) | digit;
            position += sized.width;
            count += 1;
        }
        if count == 0 || (delimited && kind.byte == b'U') || (!delimited && count != digits) {
            return None;
        }
        self.commit_ucn(
            start,
            position,
            count + 1 + if delimited { 2 } else { 0 },
            flags,
        );
        Some(value)
    }

    fn try_read_named_ucn(&self, start: &mut usize, flags: Option<&mut RawFlags>) -> Option<u32> {
        let kind = self.get_char_and_size(*start);
        let mut position = *start + kind.width;
        let opener = self.get_char_and_size(position);
        if opener.byte != b'{' {
            return None;
        }
        position += opener.width;
        let name_start = position;
        let mut translated_name = None::<Vec<u8>>;
        let mut byte = opener.byte;
        let mut name_end = None;
        while byte != 0 {
            let physical_start = position;
            let sized = self.get_char_and_size(position);
            byte = sized.byte;
            position += sized.width;
            if byte == b'}' {
                name_end = Some(physical_start);
                break;
            }
            if is_vertical_whitespace(byte) {
                break;
            }
            if let Some(name) = &mut translated_name {
                name.push(byte);
            } else if sized.width != 1 {
                let mut name = self.source[name_start..physical_start].to_vec();
                name.push(byte);
                translated_name = Some(name);
            }
        }
        let name_end = name_end?;
        let name = match translated_name {
            Some(name) => Cow::Owned(name),
            None => Cow::Borrowed(&self.source[name_start..name_end]),
        };
        if name.is_empty() {
            return None;
        }
        let matched = name_to_codepoint_strict(&name);
        if matched.is_none() {
            // tryReadNamedUCN looks for a loose match on a miss, but only
            // accepts it with Diagnose, which is false in the raw lexer.
            let _loose_match = name_to_codepoint_loose(&name);
        }
        self.commit_ucn(start, position, name.len() + 3, flags);
        matched
    }

    fn commit_ucn(
        &self,
        start: &mut usize,
        end: usize,
        simple_width: usize,
        flags: Option<&mut RawFlags>,
    ) {
        if let Some(flags) = flags {
            flags.has_universal_character_name = true;
            if end - *start != simple_width {
                while *start < end {
                    self.get_and_advance_char(start, flags);
                }
                return;
            }
        }
        *start = end;
    }

    fn try_read_ucn(&self, start: &mut usize, flags: Option<&mut RawFlags>) -> Option<u32> {
        let kind = self.get_char_and_size(*start);
        let code_point = match kind.byte {
            b'u' | b'U' => self.try_read_numeric_ucn(start, flags),
            b'N' => self.try_read_named_ucn(start, flags),
            _ => None,
        }?;
        if self.options.assembly() {
            return (code_point != 0).then_some(code_point);
        }
        if code_point < 0xA0 || (0xD800..=0xDFFF).contains(&code_point) {
            return None;
        }
        Some(code_point)
    }

    fn try_consume_identifier_ucn(
        &self,
        position: &mut usize,
        width: usize,
        flags: &mut RawFlags,
    ) -> bool {
        let mut end = *position + width;
        let Some(code_point) = self.try_read_ucn(&mut end, None) else {
            return false;
        };
        if !is_allowed_id_char(code_point, self.options, &mut false) {
            if is_ascii_code_point(code_point) || is_unicode_whitespace(code_point) {
                return false;
            }
            if !check_code_point_valid_in_identifier(
                code_point,
                self.options,
                IdentifierPosition::Continuation,
            ) {
                return false;
            }
        }
        flags.has_universal_character_name = true;
        if (end - *position == 6 && self.physical(*position + 1) == b'u')
            || (end - *position == 10 && self.physical(*position + 1) == b'U')
        {
            *position = end;
        } else {
            while *position < end {
                self.get_and_advance_char(position, flags);
            }
        }
        true
    }

    fn try_consume_identifier_utf8_char(&self, position: &mut usize, flags: &mut RawFlags) -> bool {
        let first = self.get_char_and_size(*position);
        // A spliced first code unit is at the end of the translated span.
        let start = *position + first.width - 1;
        let Some(input) = self.source.get(start..) else {
            return false;
        };
        let Ok((code_point, width)) = convert_utf8_sequence(input) else {
            return false;
        };
        if !is_allowed_id_char(code_point, self.options, &mut false) {
            if is_ascii_code_point(code_point) || is_unicode_whitespace(code_point) {
                return false;
            }
            if !check_code_point_valid_in_identifier(
                code_point,
                self.options,
                IdentifierPosition::Continuation,
            ) {
                return false;
            }
        }
        self.consume_char(*position, first.width, flags);
        *position = start + width;
        true
    }
}

pub(crate) fn get_char_and_size_no_warn(
    source: &[u8],
    position: usize,
    options: &LanguageOptions,
) -> (u8, usize) {
    let sized = ByteCursor { source, options }.get_char_and_size_no_warn(position);
    (sized.byte, sized.width)
}

fn is_unicode_whitespace(code_point: u32) -> bool {
    UNICODE_WHITESPACE_CHAR_RANGES.contains(code_point)
}

enum IdentifierPosition {
    Initial,
    Continuation,
}

fn is_mathematical_extension_id(
    code_point: u32,
    position: IdentifierPosition,
    extension: &mut bool,
) -> bool {
    if MATHEMATICAL_NOTATION_PROFILE_ID_START_RANGES.contains(code_point)
        || (matches!(position, IdentifierPosition::Continuation)
            && MATHEMATICAL_NOTATION_PROFILE_ID_CONTINUE_RANGES.contains(code_point))
    {
        *extension = true;
        return true;
    }
    false
}

fn is_allowed_id_char(code_point: u32, options: &LanguageOptions, extension: &mut bool) -> bool {
    if options.assembly() {
        false
    } else if options.feature(LanguageFeature::DollarIdentifiers) && u32::from(b'$') == code_point {
        true
    } else if options.standard(StandardFeature::Cpp) || options.standard(StandardFeature::C23) {
        if code_point == u32::from(b'_')
            || XID_START_RANGES.contains(code_point)
            || XID_CONTINUE_RANGES.contains(code_point)
        {
            return true;
        }
        is_mathematical_extension_id(code_point, IdentifierPosition::Continuation, extension)
    } else if options.standard(StandardFeature::C11) {
        C11_ALLOWED_ID_CHAR_RANGES.contains(code_point)
    } else {
        C99_ALLOWED_ID_CHAR_RANGES.contains(code_point)
    }
}

fn is_allowed_initially_id_char(
    code_point: u32,
    options: &LanguageOptions,
    extension: &mut bool,
) -> bool {
    *extension = false;
    if options.assembly() {
        return false;
    }
    if options.standard(StandardFeature::Cpp) || options.standard(StandardFeature::C23) {
        if XID_START_RANGES.contains(code_point) {
            return true;
        }
        return is_mathematical_extension_id(code_point, IdentifierPosition::Initial, extension);
    }
    if !is_allowed_id_char(code_point, options, extension) {
        return false;
    }
    if options.standard(StandardFeature::C11) {
        return !C11_DISALLOWED_INITIAL_ID_CHAR_RANGES.contains(code_point);
    }
    !C99_DISALLOWED_INITIAL_ID_CHAR_RANGES.contains(code_point)
}

fn check_code_point_valid_in_identifier(
    code_point: u32,
    options: &LanguageOptions,
    position: IdentifierPosition,
) -> bool {
    if is_ascii_code_point(code_point) {
        return true;
    }
    let mut extension = false;
    let start = is_allowed_initially_id_char(code_point, options, &mut extension);
    let continuation = start || is_allowed_id_char(code_point, options, &mut extension);
    match position {
        IdentifierPosition::Initial => start,
        IdentifierPosition::Continuation => continuation,
    }
}

// The first guard in Lexer::CheckUnicodeWhitespace excludes raw mode before
// querying the preprocessor or checking the Unicode whitespace table.
const fn check_unicode_whitespace(_code_point: u32) -> bool {
    false
}

/// The raw source-location domain reserves `SourceLocation::MacroIDBit`.
pub(crate) const SOURCE_BYTE_LIMIT: u32 = i32::MAX.cast_unsigned();

/// A failure that prevents constructing a raw token stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum LexError {
    /// The input exceeds the supported physical source size.
    #[error("source exceeds {limit} bytes")]
    SourceTooLarge {
        /// The maximum permitted input length in bytes.
        limit: u32,
    },
    /// OpenCL reserves `^^` when reflection is disabled.
    #[error("^^ is a reserved operator in OpenCL")]
    OpenClLogicalExclusiveOr {
        /// A one-byte range at the physical start of the second caret's
        /// lookahead, before translating any splice or trigraph.
        span: Span,
    },
}

pub(crate) fn validate_source_length(length: usize) -> Result<(), LexError> {
    if u32::try_from(length).is_ok_and(|length| length <= SOURCE_BYTE_LIMIT) {
        Ok(())
    } else {
        Err(LexError::SourceTooLarge {
            limit: SOURCE_BYTE_LIMIT,
        })
    }
}

fn source_offset(position: usize) -> u32 {
    let Ok(position) = u32::try_from(position) else {
        unreachable!("token offsets are within a buffer admitted by the source length check");
    };
    position
}

// MultipleIncludeOpt's reachable pairs (ReadAnyTokens,
// ImmediatelyAfterTopLevelIfndef). The raw constructor never enters an ifndef.
enum MultipleIncludeState {
    Initial,
    HasReadToken,
}

impl MultipleIncludeState {
    fn read_token(&mut self) {
        *self = Self::HasReadToken;
    }
}

pub(crate) struct RawLexer<'source> {
    input: ByteCursor<'source>,
    position: usize,
    start_of_line: bool,
    physical_start_of_line: bool,
    leading_space: bool,
    new_line: Option<usize>,
    line_comment: bool,
    include_state: MultipleIncludeState,
}

impl<'source> RawLexer<'source> {
    pub(crate) fn new(
        source: &'source [u8],
        options: &'source LanguageOptions,
    ) -> Result<Self, LexError> {
        validate_source_length(source.len())?;
        // InitLexer in the source-location constructor. clangd immediately
        // selects comment retention, never whitespace retention.
        let position = if source.starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        };
        Ok(Self {
            input: ByteCursor { source, options },
            position,
            start_of_line: true,
            physical_start_of_line: true,
            leading_space: false,
            new_line: None,
            line_comment: options.feature(LanguageFeature::LineComments),
            include_state: MultipleIncludeState::Initial,
        })
    }

    /// The out-token from `LexFromRawLexer`, not its `BufferPtr == BufferEnd`
    /// boolean. A real token can end exactly at the end of the buffer.
    pub(crate) fn lex_from_raw_lexer(&mut self) -> Result<RawToken, LexError> {
        let flags = RawFlags {
            start_of_line: std::mem::take(&mut self.start_of_line),
            physical_start_of_line: std::mem::take(&mut self.physical_start_of_line),
            leading_space: std::mem::take(&mut self.leading_space),
            ..RawFlags::default()
        };
        self.lex_token_internal(flags)
    }

    fn form_token_with_chars(&mut self, end: usize, kind: TokenKind, flags: RawFlags) -> RawToken {
        let span = Span::new(source_offset(self.position), source_offset(end));
        self.position = end;
        RawToken::new(kind, span, flags)
    }

    fn lex_unicode_identifier_start(
        &mut self,
        code_point: u32,
        position: usize,
        flags: RawFlags,
    ) -> RawToken {
        if is_allowed_initially_id_char(code_point, self.input.options, &mut false) {
            self.include_state.read_token();
            return self.lex_identifier_continue(position, flags);
        }
        // The PP-only diagnostic recovery drops the byte sequence; raw mode
        // instead returns the original spelling as an unknown token.
        self.include_state.read_token();
        self.form_token_with_chars(position, TokenKind::Unknown, flags)
    }

    fn skip_horizontal_whitespace(&mut self, mut position: usize, flags: &mut RawFlags) {
        loop {
            flags.leading_space = true;
            self.skip_whitespace(position, flags);
            // SkipIgnoredUnits's comment shortcuts require !inKeepCommentMode.
            position = self.position;
            if !is_horizontal_whitespace(self.input.physical(position)) {
                break;
            }
        }
    }

    fn lex_token_internal(&mut self, mut flags: RawFlags) -> Result<RawToken, LexError> {
        use LanguageFeature as Feature;
        use StandardFeature as Standard;
        use TokenKind::*;

        // LexStart and LexNextToken share Result. Only the cleaning flag is
        // cleared on restart; resetting the token here would lose line flags.
        loop {
            let options = self.input.options;
            let mut position = self.position;
            let mut physical = self.input.physical(position);
            if physical == b' ' || is_horizontal_whitespace(physical) {
                loop {
                    position += 1;
                    physical = self.input.physical(position);
                    if physical != b' ' && !is_horizontal_whitespace(physical) {
                        break;
                    }
                }
                self.position = position;
                flags.leading_space = true;
            }

            let byte = self.input.get_and_advance_char(&mut position, &mut flags);
            if !is_vertical_whitespace(byte) {
                self.new_line = None;
            }

            let kind = match byte {
                0 => {
                    if position - 1 == self.input.source.len() {
                        return Ok(self.lex_end_of_file());
                    }
                    // No code-completion point exists in this constructor.
                    flags.leading_space = true;
                    self.skip_whitespace(position, &mut flags);
                    flags.needs_cleaning = false;
                    continue;
                }
                26 => {
                    if options.feature(Feature::MicrosoftExtensions) {
                        return Ok(self.lex_end_of_file());
                    }
                    Unknown
                }
                b'\r' | b'\n' => {
                    if byte == b'\r' && self.input.physical(position) == b'\n' {
                        self.input.get_and_advance_char(&mut position, &mut flags);
                    }
                    // ParsingPreprocessorDirective is false in the raw lexer.
                    flags.leading_space = false;
                    self.skip_whitespace(position, &mut flags);
                    flags.needs_cleaning = false;
                    continue;
                }
                b' ' | b'\t' | b'\x0C' | b'\x0B' => {
                    self.skip_horizontal_whitespace(position, &mut flags);
                    flags.needs_cleaning = false;
                    continue;
                }
                b'0'..=b'9' => {
                    self.include_state.read_token();
                    return Ok(self.lex_numeric_constant(position, flags));
                }
                b'u' => {
                    self.include_state.read_token();
                    if options.standard(Standard::Cpp11) || options.standard(Standard::C11) {
                        let next = self.input.get_char_and_size(position);
                        if next.byte == b'"' {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            return Ok(self.lex_string_literal(
                                position,
                                flags,
                                Utf16StringLiteral,
                            ));
                        }
                        if next.byte == b'\'' {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            return Ok(self.lex_char_constant(
                                position,
                                flags,
                                Utf16CharacterConstant,
                            ));
                        }
                        if next.byte == b'R' && options.feature(Feature::RawStringLiterals) {
                            let after = self.input.get_char_and_size(position + next.width);
                            if after.byte == b'"' {
                                position =
                                    self.input.consume_pair(position, next, after, &mut flags);
                                return Ok(self.lex_raw_string_literal(
                                    position,
                                    flags,
                                    Utf16StringLiteral,
                                ));
                            }
                        }
                        if next.byte == b'8' {
                            let after = self.input.get_char_and_size(position + next.width);
                            if after.byte == b'"' {
                                position =
                                    self.input.consume_pair(position, next, after, &mut flags);
                                return Ok(self.lex_string_literal(
                                    position,
                                    flags,
                                    Utf8StringLiteral,
                                ));
                            }
                            if after.byte == b'\''
                                && (options.standard(Standard::Cpp17)
                                    || options.standard(Standard::C23))
                            {
                                position =
                                    self.input.consume_pair(position, next, after, &mut flags);
                                return Ok(self.lex_char_constant(
                                    position,
                                    flags,
                                    Utf8CharacterConstant,
                                ));
                            }
                            if after.byte == b'R' && options.feature(Feature::RawStringLiterals) {
                                let quote = self
                                    .input
                                    .get_char_and_size(position + next.width + after.width);
                                if quote.byte == b'"' {
                                    position =
                                        self.input.consume_pair(position, next, after, &mut flags);
                                    position =
                                        self.input.consume_char(position, quote.width, &mut flags);
                                    return Ok(self.lex_raw_string_literal(
                                        position,
                                        flags,
                                        Utf8StringLiteral,
                                    ));
                                }
                            }
                        }
                    }
                    return Ok(self.lex_identifier_continue(position, flags));
                }
                b'U' => {
                    self.include_state.read_token();
                    if options.standard(Standard::Cpp11) || options.standard(Standard::C11) {
                        let next = self.input.get_char_and_size(position);
                        if next.byte == b'"' {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            return Ok(self.lex_string_literal(
                                position,
                                flags,
                                Utf32StringLiteral,
                            ));
                        }
                        if next.byte == b'\'' {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            return Ok(self.lex_char_constant(
                                position,
                                flags,
                                Utf32CharacterConstant,
                            ));
                        }
                        if next.byte == b'R' && options.feature(Feature::RawStringLiterals) {
                            let quote = self.input.get_char_and_size(position + next.width);
                            if quote.byte == b'"' {
                                position =
                                    self.input.consume_pair(position, next, quote, &mut flags);
                                return Ok(self.lex_raw_string_literal(
                                    position,
                                    flags,
                                    Utf32StringLiteral,
                                ));
                            }
                        }
                    }
                    return Ok(self.lex_identifier_continue(position, flags));
                }
                b'R' => {
                    self.include_state.read_token();
                    if options.feature(Feature::RawStringLiterals) {
                        let next = self.input.get_char_and_size(position);
                        if next.byte == b'"' {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            return Ok(self.lex_raw_string_literal(position, flags, StringLiteral));
                        }
                    }
                    return Ok(self.lex_identifier_continue(position, flags));
                }
                b'L' => {
                    self.include_state.read_token();
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'"' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        return Ok(self.lex_string_literal(position, flags, WideStringLiteral));
                    }
                    if options.feature(Feature::RawStringLiterals) && next.byte == b'R' {
                        let quote = self.input.get_char_and_size(position + next.width);
                        if quote.byte == b'"' {
                            position = self.input.consume_pair(position, next, quote, &mut flags);
                            return Ok(self.lex_raw_string_literal(
                                position,
                                flags,
                                WideStringLiteral,
                            ));
                        }
                    }
                    if next.byte == b'\'' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        return Ok(self.lex_char_constant(position, flags, WideCharacterConstant));
                    }
                    // The L arm falls through to the ordinary identifier arm.
                    self.include_state.read_token();
                    return Ok(self.lex_identifier_continue(position, flags));
                }
                b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
                    self.include_state.read_token();
                    return Ok(self.lex_identifier_continue(position, flags));
                }
                b'$' => {
                    if options.feature(Feature::DollarIdentifiers) {
                        self.include_state.read_token();
                        return Ok(self.lex_identifier_continue(position, flags));
                    }
                    Unknown
                }
                b'\'' => {
                    self.include_state.read_token();
                    return Ok(self.lex_char_constant(position, flags, CharacterConstant));
                }
                b'"' => {
                    self.include_state.read_token();
                    return Ok(self.lex_string_literal(position, flags, StringLiteral));
                }
                b'?' => QuestionMark,
                b'[' => LeftSquareBracket,
                b']' => RightSquareBracket,
                b'(' => LeftParenthesis,
                b')' => RightParenthesis,
                b'{' => LeftBrace,
                b'}' => RightBrace,
                b'.' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte.is_ascii_digit() {
                        self.include_state.read_token();
                        position = self.input.consume_char(position, next.width, &mut flags);
                        return Ok(self.lex_numeric_constant(position, flags));
                    }
                    if options.standard(Standard::Cpp) && next.byte == b'*' {
                        // LexTokenInternal advances directly in the .* arm.
                        position += next.width;
                        PeriodStar
                    } else if next.byte == b'.' {
                        let after = self.input.get_char_and_size(position + next.width);
                        if after.byte == b'.' {
                            position = self.input.consume_pair(position, next, after, &mut flags);
                            Ellipsis
                        } else {
                            Period
                        }
                    } else {
                        Period
                    }
                }
                b'&' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'&' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        AmpersandAmpersand
                    } else if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        AmpersandEqual
                    } else {
                        Ampersand
                    }
                }
                b'*' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        StarEqual
                    } else {
                        Star
                    }
                }
                b'+' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'+' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        PlusPlus
                    } else if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        PlusEqual
                    } else {
                        Plus
                    }
                }
                b'-' => 'minus: {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'-' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        MinusMinus
                    } else if next.byte == b'>' {
                        if options.standard(Standard::Cpp) {
                            let after = self.input.get_char_and_size(position + next.width);
                            if after.byte == b'*' {
                                position =
                                    self.input.consume_pair(position, next, after, &mut flags);
                                break 'minus ArrowStar;
                            }
                        }
                        position = self.input.consume_char(position, next.width, &mut flags);
                        Arrow
                    } else if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        MinusEqual
                    } else {
                        Minus
                    }
                }
                b'~' => Tilde,
                b'!' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        ExclamationEqual
                    } else {
                        Exclamation
                    }
                }
                b'/' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'/' {
                        let mut treat_as_comment = self.line_comment
                            && (options.standard(Standard::Cpp)
                                || !options.feature(Feature::TraditionalPreprocessor));
                        if !treat_as_comment {
                            treat_as_comment =
                                self.input.get_char_and_size(position + next.width).byte != b'*';
                        }
                        if treat_as_comment {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            return Ok(self.skip_line_comment(position, flags));
                        }
                    }
                    if next.byte == b'*' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        if let Some(comment) = self.skip_block_comment(position, &mut flags) {
                            return Ok(comment);
                        }
                        flags.needs_cleaning = false;
                        continue;
                    }
                    if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        SlashEqual
                    } else {
                        Slash
                    }
                }
                b'%' => 'percent: {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        PercentEqual
                    } else if options.feature(Feature::Digraphs) && next.byte == b'>' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        RightBrace
                    } else if options.feature(Feature::Digraphs) && next.byte == b':' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        let next = self.input.get_char_and_size(position);
                        if next.byte == b'%' {
                            let after = self.input.get_char_and_size(position + next.width);
                            if after.byte == b':' {
                                position =
                                    self.input.consume_pair(position, next, after, &mut flags);
                                break 'percent HashHash;
                            }
                        }
                        if next.byte == b'@' && options.feature(Feature::MicrosoftExtensions) {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            HashAt
                        } else {
                            Hash
                        }
                    } else {
                        Percent
                    }
                }
                b'<' => 'less: {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'<' {
                        let after = self.input.get_char_and_size(position + next.width);
                        if after.byte == b'=' {
                            position = self.input.consume_pair(position, next, after, &mut flags);
                            LessLessEqual
                        // IsStartOfConflictMarker and HandleEndOfConflictMarker
                        // cannot recover a marker in raw mode.
                        } else if options.cuda() && after.byte == b'<' {
                            position = self.input.consume_pair(position, next, after, &mut flags);
                            LessLessLess
                        } else {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            LessLess
                        }
                    } else if next.byte == b'=' {
                        let after = self.input.get_char_and_size(position + next.width);
                        if after.byte == b'>' && options.standard(Standard::Cpp20) {
                            position = self.input.consume_pair(position, next, after, &mut flags);
                            Spaceship
                        } else {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            LessEqual
                        }
                    } else if options.feature(Feature::Digraphs) && next.byte == b':' {
                        if options.standard(Standard::Cpp11) {
                            let after = self.input.get_char_and_size(position + next.width);
                            if after.byte == b':' {
                                let following = self
                                    .input
                                    .get_char_and_size(position + next.width + after.width);
                                if following.byte != b':' && following.byte != b'>' {
                                    break 'less Less;
                                }
                            }
                        }
                        position = self.input.consume_char(position, next.width, &mut flags);
                        LeftSquareBracket
                    } else if options.feature(Feature::Digraphs) && next.byte == b'%' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        LeftBrace
                    } else {
                        // No PP in lexEditorPlaceholder; '<#' begins with '<'.
                        Less
                    }
                }
                b'>' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        GreaterEqual
                    } else if next.byte == b'>' {
                        let after = self.input.get_char_and_size(position + next.width);
                        if after.byte == b'=' {
                            position = self.input.consume_pair(position, next, after, &mut flags);
                            GreaterGreaterEqual
                        } else if options.cuda() && after.byte == b'>' {
                            position = self.input.consume_pair(position, next, after, &mut flags);
                            GreaterGreaterGreater
                        } else {
                            position = self.input.consume_char(position, next.width, &mut flags);
                            GreaterGreater
                        }
                    } else {
                        Greater
                    }
                }
                b'^' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        CaretEqual
                    } else if options.feature(Feature::Reflection) && next.byte == b'^' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        CaretCaret
                    } else {
                        if options.open_cl() && next.byte == b'^' {
                            // Lexer::Diag would dereference the absent PP here.
                            return Err(LexError::OpenClLogicalExclusiveOr {
                                span: Span::single(source_offset(position)),
                            });
                        }
                        Caret
                    }
                }
                b'|' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        PipeEqual
                    } else if next.byte == b'|' {
                        // HandleEndOfConflictMarker has no active raw marker.
                        position = self.input.consume_char(position, next.width, &mut flags);
                        PipePipe
                    } else {
                        Pipe
                    }
                }
                b':' => {
                    let next = self.input.get_char_and_size(position);
                    if options.feature(Feature::Digraphs) && next.byte == b'>' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        RightSquareBracket
                    } else if next.byte == b':' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        ColonColon
                    } else {
                        Colon
                    }
                }
                b';' => Semicolon,
                b'=' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'=' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        EqualEqual
                    } else {
                        Equal
                    }
                }
                b',' => Comma,
                b'#' => {
                    let next = self.input.get_char_and_size(position);
                    if next.byte == b'#' {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        HashHash
                    } else if next.byte == b'@' && options.feature(Feature::MicrosoftExtensions) {
                        position = self.input.consume_char(position, next.width, &mut flags);
                        HashAt
                    } else {
                        // Raw '#' is not a request to handle a directive.
                        Hash
                    }
                }
                b'@' => {
                    if self.input.physical(position - 1) == b'@' && options.objective_c() {
                        return Ok(self.form_token_with_chars(position, AtSign, flags));
                    }
                    Unknown
                }
                b'\\' => {
                    if !options.assembly()
                        && let Some(code_point) =
                            self.input.try_read_ucn(&mut position, Some(&mut flags))
                    {
                        if check_unicode_whitespace(code_point) {
                            self.skip_whitespace(position, &mut flags);
                            flags.needs_cleaning = false;
                            continue;
                        }
                        return Ok(self.lex_unicode_identifier_start(code_point, position, flags));
                    }
                    Unknown
                }
                _ => {
                    if !is_ascii(byte) {
                        // The attempted first UTF-8 byte is after any splices.
                        let lead = position - 1;
                        if let Ok((code_point, width)) =
                            convert_utf8_sequence(&self.input.source[lead..])
                        {
                            position = lead + width;
                            if check_unicode_whitespace(code_point) {
                                self.skip_whitespace(position, &mut flags);
                                flags.needs_cleaning = false;
                                continue;
                            }
                            return Ok(
                                self.lex_unicode_identifier_start(code_point, position, flags)
                            );
                        }
                        // Strict decode does not advance on error. Raw mode
                        // consumes exactly the attempted lead byte.
                        position = lead + 1;
                    }
                    Unknown
                }
            };
            self.include_state.read_token();
            return Ok(self.form_token_with_chars(position, kind, flags));
        }
    }
}

impl ByteCursor<'_> {
    fn consume_pair(
        &self,
        position: usize,
        first: SizedByte,
        second: SizedByte,
        flags: &mut RawFlags,
    ) -> usize {
        let position = self.consume_char(position, first.width, flags);
        self.consume_char(position, second.width, flags)
    }
}
