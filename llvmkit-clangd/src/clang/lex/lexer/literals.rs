//! Raw-mode literal scanners from `clang/lib/Lex/Lexer.cpp`.

use super::super::super::basic::char_info::{
    is_ascii, is_ascii_identifier_continue, is_ascii_identifier_start, is_raw_string_delimiter_body,
};
use super::super::literal_support::is_valid_string_user_defined_suffix;
use super::{LanguageFeature, RawFlags, RawLexer, RawToken, StandardFeature, TokenKind};

#[derive(Clone, Copy)]
enum LiteralSuffixKind {
    Character,
    String,
}

impl RawLexer<'_> {
    // Lexer::LexUDSuffix. Only the C++ literal paths call this routine.
    fn lex_user_defined_suffix(
        &self,
        mut position: usize,
        flags: &mut RawFlags,
        literal: LiteralSuffixKind,
    ) -> usize {
        let first = self.input.get_char_and_size(position);
        let allow_dollar = self
            .input
            .options
            .feature(LanguageFeature::DollarIdentifiers);
        let mut consumed = false;
        if !is_ascii_identifier_start(first.byte, allow_dollar) {
            consumed = (first.byte == b'\\'
                && self
                    .input
                    .try_consume_identifier_ucn(&mut position, first.width, flags))
                || (!is_ascii(first.byte)
                    && self
                        .input
                        .try_consume_identifier_utf8_char(&mut position, flags));
            if !consumed {
                return position;
            }
        }

        // The C++98 warning is PP-only, but the Unicode attempt above can
        // already have advanced the position or marked the token.
        if !self.input.options.standard(StandardFeature::Cpp11) {
            return position;
        }

        if !consumed {
            let mut is_user_defined_suffix = false;
            if first.byte == b'_' {
                is_user_defined_suffix = true;
            } else if matches!(literal, LiteralSuffixKind::String)
                && self.input.options.standard(StandardFeature::Cpp14)
            {
                const MAX_STANDARD_SUFFIX_LENGTH: usize = 3;
                let mut buffer = [0; MAX_STANDARD_SUFFIX_LENGTH];
                buffer[0] = first.byte;
                let mut width = first.width;
                let mut length = 1;
                loop {
                    let next = self.input.get_char_and_size_no_warn(position + width);
                    if !is_ascii_identifier_continue(next.byte, allow_dollar) {
                        is_user_defined_suffix = is_valid_string_user_defined_suffix(
                            self.input.options,
                            &buffer[..length],
                        );
                        break;
                    }
                    if length == MAX_STANDARD_SUFFIX_LENGTH {
                        break;
                    }
                    buffer[length] = next.byte;
                    length += 1;
                    width += next.width;
                }
            }

            if !is_user_defined_suffix {
                // The reserved-suffix diagnostic is PP-only.
                return position;
            }
            position = self.input.consume_char(position, first.width, flags);
        }

        flags.has_user_defined_suffix = true;
        loop {
            let next = self.input.get_char_and_size(position);
            if is_ascii_identifier_continue(next.byte, allow_dollar) {
                position = self.input.consume_char(position, next.width, flags);
            } else if !((next.byte == b'\\'
                && self
                    .input
                    .try_consume_identifier_ucn(&mut position, next.width, flags))
                || (!is_ascii(next.byte)
                    && self
                        .input
                        .try_consume_identifier_utf8_char(&mut position, flags)))
            {
                break;
            }
        }
        position
    }

    // Lexer::LexStringLiteral. Raw mode has no filename parsing, completion
    // point, or PP diagnostics for Unicode prefixes, embedded NULs or recovery.
    pub(super) fn lex_string_literal(
        &mut self,
        mut position: usize,
        mut flags: RawFlags,
        kind: TokenKind,
    ) -> RawToken {
        let mut byte = self.input.get_and_advance_char(&mut position, &mut flags);
        while byte != b'"' {
            if byte == b'\\' {
                byte = self.input.get_and_advance_char(&mut position, &mut flags);
            }

            // getAndAdvanceChar steps over the virtual NUL too: CurPtr - 1
            // is the byte that terminated this token, even after a splice.
            if byte == b'\n'
                || byte == b'\r'
                || (byte == 0 && position - 1 == self.input.source.len())
            {
                return self.form_token_with_chars(position - 1, TokenKind::Unknown, flags);
            }
            byte = self.input.get_and_advance_char(&mut position, &mut flags);
        }

        if self.input.options.standard(StandardFeature::Cpp) {
            position =
                self.lex_user_defined_suffix(position, &mut flags, LiteralSuffixKind::String);
        }
        // setLiteralData(BufferPtr) is represented by the token's source span.
        self.form_token_with_chars(position, kind, flags)
    }

    // Lexer::LexRawStringLiteral. Read physical bytes between the quotes;
    // compatibility diagnostics require a PP, and phase 1/2 translations
    // are reverted in the raw spelling.
    pub(super) fn lex_raw_string_literal(
        &mut self,
        mut position: usize,
        mut flags: RawFlags,
        kind: TokenKind,
    ) -> RawToken {
        let mut delimiter_length = 0;
        while delimiter_length != 16
            && is_raw_string_delimiter_body(self.input.physical(position + delimiter_length))
        {
            delimiter_length += 1;
        }

        let end = self.input.source.len();
        if self.input.physical(position + delimiter_length) != b'(' {
            // Recover from the start of the malformed delimiter, consuming the
            // next quote if there is one, but not the virtual EOF byte.
            loop {
                let byte = self.input.physical(position);
                position += 1;
                if byte == b'"' {
                    break;
                }
                if byte == 0 && position - 1 == end {
                    position -= 1;
                    break;
                }
            }
            return self.form_token_with_chars(position, TokenKind::Unknown, flags);
        }

        let delimiter = self.input.source.get(position..position + delimiter_length);
        position += delimiter_length + 1;
        loop {
            let byte = self.input.physical(position);
            position += 1;
            if byte == b')' {
                // The checked slice is LexRawStringLiteral's strncmp: a
                // candidate truncated at EOF cannot match a non-NUL delimiter.
                if delimiter.is_some_and(|delimiter| {
                    self.input.source.get(position..position + delimiter_length) == Some(delimiter)
                }) && self.input.physical(position + delimiter_length) == b'"'
                {
                    position += delimiter_length + 1;
                    break;
                }
            } else if byte == 0 && position - 1 == end {
                return self.form_token_with_chars(position - 1, TokenKind::Unknown, flags);
            }
        }

        if self.input.options.standard(StandardFeature::Cpp) {
            position =
                self.lex_user_defined_suffix(position, &mut flags, LiteralSuffixKind::String);
        }
        self.form_token_with_chars(position, kind, flags)
    }

    // Lexer::LexCharConstant. NUL completion and compatibility/recovery
    // diagnostics are PP-only, but an empty character constant is still unknown.
    pub(super) fn lex_char_constant(
        &mut self,
        mut position: usize,
        mut flags: RawFlags,
        kind: TokenKind,
    ) -> RawToken {
        let mut byte = self.input.get_and_advance_char(&mut position, &mut flags);
        if byte == b'\'' {
            return self.form_token_with_chars(position, TokenKind::Unknown, flags);
        }

        while byte != b'\'' {
            if byte == b'\\' {
                byte = self.input.get_and_advance_char(&mut position, &mut flags);
            }

            if byte == b'\n'
                || byte == b'\r'
                || (byte == 0 && position - 1 == self.input.source.len())
            {
                return self.form_token_with_chars(position - 1, TokenKind::Unknown, flags);
            }
            byte = self.input.get_and_advance_char(&mut position, &mut flags);
        }

        if self.input.options.standard(StandardFeature::Cpp) {
            position =
                self.lex_user_defined_suffix(position, &mut flags, LiteralSuffixKind::Character);
        }
        self.form_token_with_chars(position, kind, flags)
    }
}
