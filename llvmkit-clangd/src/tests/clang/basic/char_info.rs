// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// See https://llvm.org/LICENSE.txt for license information.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception

use crate::clang::basic::char_info;

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::validateInfoTable`;
/// expected masks come from `clang/include/clang/Basic/CharInfo.h::charinfo`.
#[test]
fn validate_info_table() {
    const HORIZONTAL_WHITESPACE: u16 = 0x0001;
    const VERTICAL_WHITESPACE: u16 = 0x0002;
    const SPACE: u16 = 0x0004;
    const DIGIT: u16 = 0x0008;
    const HEX_LETTER: u16 = 0x0010;
    const UPPER: u16 = 0x0020;
    const LOWER: u16 = 0x0040;
    const UNDERSCORE: u16 = 0x0080;
    const PERIOD: u16 = 0x0100;

    for (byte, expected) in [
        (b' ', SPACE),
        (b'\t', HORIZONTAL_WHITESPACE),
        (b'\x0c', HORIZONTAL_WHITESPACE),
        (b'\x0b', HORIZONTAL_WHITESPACE),
        (b'\n', VERTICAL_WHITESPACE),
        (b'\r', VERTICAL_WHITESPACE),
        (b'_', UNDERSCORE),
        (b'.', PERIOD),
    ] {
        assert_eq!(char_info::character_class(byte), expected, "{byte:#04x}");
    }
    for (lower, upper) in (b'a'..=b'f').zip(b'A'..=b'F') {
        assert_eq!(
            char_info::character_class(lower),
            HEX_LETTER | LOWER,
            "{lower:#04x}"
        );
        assert_eq!(
            char_info::character_class(upper),
            HEX_LETTER | UPPER,
            "{upper:#04x}"
        );
    }
    for (lower, upper) in (b'g'..=b'z').zip(b'G'..=b'Z') {
        assert_eq!(char_info::character_class(lower), LOWER, "{lower:#04x}");
        assert_eq!(char_info::character_class(upper), UPPER, "{upper:#04x}");
    }
    for byte in b'0'..=b'9' {
        assert_eq!(char_info::character_class(byte), DIGIT, "{byte:#04x}");
    }
}

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::isASCII`.
#[test]
fn is_ascii() {
    for &byte in b"\0\n a\x7f" {
        assert!(char_info::is_ascii(byte), "{byte:#04x}");
    }
    for &byte in b"\x80\xc2\xff" {
        assert!(!char_info::is_ascii(byte), "{byte:#04x}");
    }
}

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::isAsciiIdentifierStart`.
#[test]
fn is_ascii_identifier_start() {
    for &byte in b"aAzZ_" {
        assert!(
            char_info::is_ascii_identifier_start(byte, false),
            "{byte:#04x}"
        );
    }
    for &byte in b"0.`\0$\x80\xc2\xff" {
        assert!(
            !char_info::is_ascii_identifier_start(byte, false),
            "{byte:#04x}"
        );
    }
    assert!(char_info::is_ascii_identifier_start(b'$', true));
}

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::isAsciiIdentifierContinue`.
#[test]
fn is_ascii_identifier_continue() {
    for &byte in b"aAzZ_0" {
        assert!(
            char_info::is_ascii_identifier_continue_without_dollar(byte),
            "{byte:#04x}"
        );
    }
    for &byte in b".`\0$\x80\xc2\xff" {
        assert!(
            !char_info::is_ascii_identifier_continue_without_dollar(byte),
            "{byte:#04x}"
        );
    }
    assert!(char_info::is_ascii_identifier_continue(b'$', true));
}

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::isHorizontalWhitespace`.
#[test]
fn is_horizontal_whitespace() {
    for &byte in b" \t\x0c\x0b" {
        assert!(char_info::is_horizontal_whitespace(byte), "{byte:#04x}");
    }
    for &byte in b"a_0.`\0\x7f\n\r\x80\xc2\xff" {
        assert!(!char_info::is_horizontal_whitespace(byte), "{byte:#04x}");
    }
}

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::isVerticalWhitespace`.
#[test]
fn is_vertical_whitespace() {
    for &byte in b"\n\r" {
        assert!(char_info::is_vertical_whitespace(byte), "{byte:#04x}");
    }
    for &byte in b"a_0.`\0\x7f \t\x0c\x0b\x80\xc2\xff" {
        assert!(!char_info::is_vertical_whitespace(byte), "{byte:#04x}");
    }
}

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::isWhitespace`.
#[test]
fn is_whitespace() {
    for &byte in b" \t\x0c\x0b\n\r" {
        assert!(char_info::is_whitespace(byte), "{byte:#04x}");
    }
    for &byte in b"a_0.`\0\x7f\x80\xc2\xff" {
        assert!(!char_info::is_whitespace(byte), "{byte:#04x}");
    }
}

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::isPreprocessingNumberBody`.
#[test]
fn is_preprocessing_number_body() {
    for &byte in b"09aAzZ._" {
        assert!(char_info::is_preprocessing_number_body(byte), "{byte:#04x}");
    }
    for &byte in b"/(\0\x80\xc2\xff" {
        assert!(
            !char_info::is_preprocessing_number_body(byte),
            "{byte:#04x}"
        );
    }
}

/// `clang/unittests/Basic/CharInfoTest.cpp::CharInfoTest::isRawStringDelimBody`.
#[test]
fn is_raw_string_delimiter_body() {
    for &byte in b"09aAzZ._/" {
        assert!(char_info::is_raw_string_delimiter_body(byte), "{byte:#04x}");
    }
    for &byte in b"(\0\x80\xc2\xff" {
        assert!(
            !char_info::is_raw_string_delimiter_body(byte),
            "{byte:#04x}"
        );
    }
}
