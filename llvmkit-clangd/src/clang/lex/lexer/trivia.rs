//! Raw comment, whitespace and EOF paths from `clang/lib/Lex/Lexer.cpp`.

use super::super::super::super::llvm::support::convert_utf::get_utf8_sequence_size;
use super::super::super::basic::char_info::{
    is_ascii, is_horizontal_whitespace, is_vertical_whitespace,
};
use super::{LanguageFeature, RawFlags, RawLexer, RawToken, TokenKind};

impl RawLexer<'_> {
    // Lexer::SkipWhitespace, with neither directive nor whitespace-token mode.
    pub(super) fn skip_whitespace(&mut self, mut position: usize, flags: &mut RawFlags) {
        let mut saw_newline = position
            .checked_sub(1)
            .is_some_and(|previous| is_vertical_whitespace(self.input.physical(previous)));
        let mut byte = self.input.physical(position);

        if saw_newline {
            self.new_line.get_or_insert(position - 1);
        }
        loop {
            while byte == b' ' || is_horizontal_whitespace(byte) {
                position += 1;
                byte = self.input.physical(position);
            }
            if !is_vertical_whitespace(byte) {
                break;
            }
            // SkipWhitespace's lastNewLine only feeds the PP empty-line handler.
            if self.input.physical(position) == b'\n' {
                self.new_line.get_or_insert(position);
            }
            saw_newline = true;
            position += 1;
            byte = self.input.physical(position);
        }

        flags.leading_space = !position
            .checked_sub(1)
            .is_some_and(|previous| is_vertical_whitespace(self.input.physical(previous)));
        if saw_newline {
            flags.start_of_line = true;
            flags.physical_start_of_line = true;
        }
        self.position = position;
    }

    // Lexer::SkipLineComment. PP diagnostics and comment handlers are absent.
    pub(super) fn skip_line_comment(
        &mut self,
        mut position: usize,
        mut flags: RawFlags,
    ) -> RawToken {
        if !self.line_comment {
            self.line_comment = true;
        }
        let end = self.input.source.len();
        loop {
            let mut byte = self.input.physical(position);
            while is_ascii(byte) && byte != 0 && byte != b'\n' && byte != b'\r' {
                position += 1;
                byte = self.input.physical(position);
            }

            if !is_ascii(byte) {
                let width = get_utf8_sequence_size(&self.input.source[position..]);
                position += width.max(1);
                continue;
            }

            let next_line = position;
            if byte != 0 {
                let Some(mut escape) = position.checked_sub(1) else {
                    break;
                };
                while is_horizontal_whitespace(self.input.physical(escape)) {
                    let Some(previous) = escape.checked_sub(1) else {
                        return self.save_line_comment(next_line, flags);
                    };
                    escape = previous;
                }

                if self.input.physical(escape) == b'\\' {
                    position = escape;
                } else if self.is_backslash_trigraph_at_slash(escape)
                    && self.input.options.feature(LanguageFeature::Trigraphs)
                {
                    position = escape - 2;
                } else {
                    break;
                }
            }

            let old_position = position;
            byte = self.input.get_and_advance_char(&mut position, &mut flags);
            if byte != 0 && position == old_position + 1 {
                position = next_line;
                break;
            }
            // The multi-line warning's scan has no raw-mode side effects.
            if byte == b'\r' || byte == b'\n' || position == end + 1 {
                position -= 1;
                break;
            }
        }
        self.save_line_comment(position, flags)
    }

    // Lexer::SaveLineComment returns before rewriting directive comments in raw mode.
    fn save_line_comment(&mut self, position: usize, flags: RawFlags) -> RawToken {
        self.form_token_with_chars(position, TokenKind::Comment, flags)
    }

    fn is_backslash_trigraph_at_slash(&self, slash: usize) -> bool {
        self.input.physical(slash) == b'/'
            && slash
                .checked_sub(1)
                .is_some_and(|previous| self.input.physical(previous) == b'?')
            && slash
                .checked_sub(2)
                .is_some_and(|previous| self.input.physical(previous) == b'?')
    }

    // isEndOfBlockCommentWithEscapedNewLine walks backwards from the newline
    // before a slash. Its trigraph option is tested only after finding a star.
    fn is_end_of_block_comment_with_escaped_new_line(
        &self,
        mut position: usize,
        trigraphs: bool,
    ) -> bool {
        let mut saw_trigraph = false;
        loop {
            let Some(mut previous) = position.checked_sub(1) else {
                return false;
            };
            let mut byte = self.input.physical(previous);
            if byte == b'\n' || byte == b'\r' {
                if byte == self.input.physical(position) {
                    return false;
                }
                let Some(before_pair) = previous.checked_sub(1) else {
                    return false;
                };
                previous = before_pair;
                byte = self.input.physical(previous);
            }

            while is_horizontal_whitespace(byte) || byte == 0 {
                let Some(before_space) = previous.checked_sub(1) else {
                    return false;
                };
                previous = before_space;
                byte = self.input.physical(previous);
            }

            let before_escape = if byte == b'\\' {
                previous.checked_sub(1)
            } else if self.is_backslash_trigraph_at_slash(previous) {
                saw_trigraph = true;
                previous.checked_sub(3)
            } else {
                return false;
            };
            let Some(before_escape) = before_escape else {
                return false;
            };
            position = before_escape;

            let byte = self.input.physical(position);
            if byte == b'*' {
                break;
            }
            if byte != b'\n' && byte != b'\r' {
                return false;
            }
        }

        !saw_trigraph || trigraphs
    }

    // Lexer::SkipBlockComment. Only the leading lookahead is translated; the
    // remaining scan uses physical bytes and the special escaped closer check.
    pub(super) fn skip_block_comment(
        &mut self,
        mut position: usize,
        flags: &mut RawFlags,
    ) -> Option<RawToken> {
        let end = self.input.source.len();
        let first = self.input.get_char_and_size(position);
        let mut byte = first.byte;
        position += first.width;
        if byte == 0 && position == end + 1 {
            self.position = end;
            return None;
        }

        // The slash immediately after the opener is part of the body, even if
        // we found it through a splice.
        if byte == b'/' {
            byte = self.input.physical(position);
            position += 1;
        }

        loop {
            // Use SkipBlockComment's portable scalar windows without pointer
            // alignment. Leave interesting bytes to the scalar remainder.
            if position + 24 < end && byte != b'/' && is_ascii(byte) {
                while position + 16 < end {
                    let window = &self.input.source[position..position + 16];
                    if !window.is_ascii() || window.contains(&b'/') {
                        break;
                    }
                    position += 16;
                }
                byte = self.input.physical(position);
                position += 1;
            }

            while byte != b'/' && byte != 0 {
                if !is_ascii(byte) {
                    let width = get_utf8_sequence_size(&self.input.source[position - 1..]);
                    position += width.saturating_sub(1);
                }
                byte = self.input.physical(position);
                position += 1;
            }

            if byte == b'/' {
                if let Some(previous) = position.checked_sub(2) {
                    let previous_byte = self.input.physical(previous);
                    if previous_byte == b'*' {
                        break;
                    }
                    if (previous_byte == b'\n' || previous_byte == b'\r')
                        && self.is_end_of_block_comment_with_escaped_new_line(
                            previous,
                            self.input.options.feature(LanguageFeature::Trigraphs),
                        )
                    {
                        break;
                    }
                }
                // The nested-opener probe only serves a non-raw diagnostic.
            } else if byte == 0 && position == end + 1 {
                // Without KeepWhitespaceMode an unterminated block is discarded.
                self.position = end;
                return None;
            }

            byte = self.input.physical(position);
            position += 1;
        }

        Some(self.form_token_with_chars(position, TokenKind::Comment, *flags))
    }

    pub(super) fn lex_end_of_file(&mut self) -> RawToken {
        // Lexer::LexEndOfFile, raw arm: reset the token before forming EOF at
        // BufferEnd, irrespective of how much of the source remains.
        let end = self.input.source.len();
        self.position = end;
        self.form_token_with_chars(end, TokenKind::EndOfFile, RawFlags::default())
    }
}
