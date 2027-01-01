// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// See https://llvm.org/LICENSE.txt for license information.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception

include!(concat!(env!("OUT_DIR"), "/character_classes.rs"));

/// clang/Basic/CharInfo.h's unsigned-byte isASCII overload.
pub(crate) fn is_ascii(byte: u8) -> bool {
    byte <= 127
}

/// clang/Basic/CharInfo.h's code-point isASCII overload.
pub(crate) fn is_ascii_code_point(code_point: u32) -> bool {
    code_point <= 127
}

/// The byte's flags from CharInfo.cpp's charinfo::InfoTable.
pub(crate) fn character_class(byte: u8) -> u16 {
    CHARACTER_CLASSES[usize::from(byte)]
}

pub(crate) fn is_ascii_identifier_start(byte: u8, allow_dollar: bool) -> bool {
    if character_class(byte) & (CHAR_UPPER | CHAR_LOWER | CHAR_UNDER) != 0 {
        return true;
    }
    allow_dollar && byte == b'$'
}

/// CharInfo.h's one-argument isAsciiIdentifierContinue overload.
pub(crate) fn is_ascii_identifier_continue_without_dollar(byte: u8) -> bool {
    ID_CONTINUE[usize::from(byte)]
}

pub(crate) fn is_ascii_identifier_continue(byte: u8, allow_dollar: bool) -> bool {
    if is_ascii_identifier_continue_without_dollar(byte) {
        return true;
    }
    allow_dollar && byte == b'$'
}

pub(crate) fn is_horizontal_whitespace(byte: u8) -> bool {
    character_class(byte) & (CHAR_HORZ_WS | CHAR_SPACE) != 0
}

pub(crate) fn is_vertical_whitespace(byte: u8) -> bool {
    character_class(byte) & CHAR_VERT_WS != 0
}

pub(crate) fn is_whitespace(byte: u8) -> bool {
    character_class(byte) & (CHAR_HORZ_WS | CHAR_VERT_WS | CHAR_SPACE) != 0
}

pub(crate) fn is_preprocessing_number_body(byte: u8) -> bool {
    character_class(byte) & (CHAR_UPPER | CHAR_LOWER | CHAR_DIGIT | CHAR_UNDER | CHAR_PERIOD) != 0
}

/// CharInfo.h::isRawStringDelimBody: check the class before excluding the
/// individual punctuators that cannot appear in the delimiter.
pub(crate) fn is_raw_string_delimiter_body(byte: u8) -> bool {
    character_class(byte)
        & (CHAR_UPPER | CHAR_LOWER | CHAR_PERIOD | CHAR_DIGIT | CHAR_UNDER | CHAR_PUNCT)
        != 0
        && byte != b'('
        && byte != b')'
        && byte != b'\\'
}
