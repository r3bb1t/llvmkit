// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// See https://llvm.org/LICENSE.txt for license information.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception

use super::super::super::basic::char_info::{
    is_ascii, is_ascii_identifier_continue_without_dollar, is_preprocessing_number_body,
};
use super::{
    ByteCursor, LanguageFeature, RawFlags, RawLexer, RawToken, StandardFeature, TokenKind,
};

// Lexer.cpp::fastParseASCIIIdentifier, portable scalar path. The cursor
// supplies the terminal NUL, which ends the scan without consuming it.
fn fast_parse_ascii_identifier(input: &ByteCursor<'_>, mut position: usize) -> usize {
    while is_ascii_identifier_continue_without_dollar(input.physical(position)) {
        position += 1;
    }
    position
}

impl RawLexer<'_> {
    // Lexer.cpp::LexIdentifierContinue, starting after the first codepoint.
    pub(super) fn lex_identifier_continue(
        &mut self,
        mut position: usize,
        mut flags: RawFlags,
    ) -> RawToken {
        let input = &self.input;
        loop {
            position = fast_parse_ascii_identifier(input, position);
            let character = input.get_char_and_size(position);
            if is_ascii_identifier_continue_without_dollar(character.byte) {
                position = input.consume_char(position, character.width, &mut flags);
                continue;
            }
            if character.byte == b'$' {
                if !input.options.feature(LanguageFeature::DollarIdentifiers) {
                    break;
                }
                position = input.consume_char(position, character.width, &mut flags);
                continue;
            }
            if character.byte == b'\\'
                && input.try_consume_identifier_ucn(&mut position, character.width, &mut flags)
            {
                continue;
            }
            if !is_ascii(character.byte)
                && input.try_consume_identifier_utf8_char(&mut position, &mut flags)
            {
                continue;
            }
            break;
        }

        // The span carries setRawIdentifierData's original start. Raw mode
        // returns before any identifier lookup or preprocessing.
        self.form_token_with_chars(position, TokenKind::RawIdentifier, flags)
    }

    // Lexer.cpp::isHexaLiteral tests only the translated prefix without
    // committing bytes or token flags.
    fn is_hexa_literal(&self, start: usize) -> bool {
        let first = self.input.get_char_and_size_no_warn(start);
        if first.byte != b'0' {
            return false;
        }
        let second = self.input.get_char_and_size_no_warn(start + first.width);
        matches!(second.byte, b'x' | b'X')
    }

    pub(super) fn lex_numeric_constant(
        &mut self,
        mut position: usize,
        mut flags: RawFlags,
    ) -> RawToken {
        let input = &self.input;
        let options = input.options;
        // Lexer.cpp::LexNumericConstant tail-calls itself on a continuation.
        // Each call refreshes lookahead and resets PrevCh, but keeps Result.
        loop {
            let mut character = input.get_char_and_size(position);
            let mut previous = 0;
            while is_preprocessing_number_body(character.byte) {
                position = input.consume_char(position, character.width, &mut flags);
                previous = character.byte;
                if options.hlsl()
                    && character.byte == b'.'
                    && matches!(input.physical(position), b'x' | b'r')
                {
                    // Clang rolls back the cursor only: the consumed width
                    // came from the same translation, and its flags remain.
                    position -= character.width;
                    break;
                }
                character = input.get_char_and_size(position);
            }

            let byte = character.byte;
            let width = character.width;
            if matches!(byte, b'-' | b'+')
                && matches!(previous, b'E' | b'e')
                && (!options.feature(LanguageFeature::MicrosoftExtensions)
                    || !self.is_hexa_literal(self.position))
            {
                position = input.consume_char(position, width, &mut flags);
                continue;
            }

            if matches!(byte, b'-' | b'+') && matches!(previous, b'P' | b'p') {
                let mut is_hex_float = true;
                if !options.standard(StandardFeature::C99) {
                    is_hex_float = self.is_hexa_literal(self.position);
                    if is_hex_float && !options.standard(StandardFeature::Cpp17) {
                        is_hex_float = !input.source[self.position..position].contains(&b'_');
                    }
                }
                if is_hex_float {
                    position = input.consume_char(position, width, &mut flags);
                    continue;
                }
            }

            if byte == b'\'' && options.feature(LanguageFeature::LiteralDigitSeparators) {
                let next = input.get_char_and_size_no_warn(position + width);
                if is_ascii_identifier_continue_without_dollar(next.byte) {
                    position = input.consume_char(position, width, &mut flags);
                    position = input.consume_char(position, next.width, &mut flags);
                    continue;
                }
            }

            if byte == b'$' && options.feature(LanguageFeature::DollarIdentifiers) {
                position = input.consume_char(position, width, &mut flags);
                continue;
            }
            if byte == b'\\' && input.try_consume_identifier_ucn(&mut position, width, &mut flags) {
                continue;
            }
            if !is_ascii(byte) && input.try_consume_identifier_utf8_char(&mut position, &mut flags)
            {
                continue;
            }

            // The span carries setLiteralData's original start.
            return self.form_token_with_chars(position, TokenKind::NumericConstant, flags);
        }
    }
}
