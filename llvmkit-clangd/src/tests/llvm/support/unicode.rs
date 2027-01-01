// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// See https://llvm.org/LICENSE.txt for license information.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception

use crate::llvm::support::convert_utf::{Utf8Error, convert_utf8_sequence, get_utf8_sequence_size};
use crate::llvm::support::unicode_name_to_codepoint::{
    name_to_codepoint_loose, name_to_codepoint_strict,
};

/// `llvm/unittests/Support/UnicodeTest.cpp::Unicode::nameToCodepointStrict`.
#[test]
fn name_to_codepoint_strict_cases() {
    for (name, expected) in [
        // generated codepoints
        ("CJK UNIFIED IDEOGRAPH-3400", Some(0x3400)),
        ("CJK UNIFIED IDEOGRAPH-4DBF", Some(0x4DBF)),
        ("CJK UNIFIED IDEOGRAPH-4E00", Some(0x4E00)),
        ("CJK UNIFIED IDEOGRAPH-9FFC", Some(0x9FFC)),
        ("CJK UNIFIED IDEOGRAPH-20000", Some(0x2_0000)),
        ("CJK UNIFIED IDEOGRAPH-2A6DD", Some(0x2_A6DD)),
        ("CJK UNIFIED IDEOGRAPH-2A700", Some(0x2_A700)),
        ("CJK UNIFIED IDEOGRAPH-2B740", Some(0x2_B740)),
        ("CJK UNIFIED IDEOGRAPH-2B81D", Some(0x2_B81D)),
        ("CJK UNIFIED IDEOGRAPH-2B820", Some(0x2_B820)),
        ("CJK UNIFIED IDEOGRAPH-2CEA1", Some(0x2_CEA1)),
        ("CJK UNIFIED IDEOGRAPH-2CEB0", Some(0x2_CEB0)),
        ("CJK UNIFIED IDEOGRAPH-2EBE0", Some(0x2_EBE0)),
        ("CJK UNIFIED IDEOGRAPH-30000", Some(0x3_0000)),
        ("CJK UNIFIED IDEOGRAPH-3134A", Some(0x3_134A)),
        ("TANGUT IDEOGRAPH-17000", Some(0x1_7000)),
        ("TANGUT IDEOGRAPH-187F7", Some(0x1_87F7)),
        ("TANGUT IDEOGRAPH-18D00", Some(0x1_8D00)),
        ("TANGUT IDEOGRAPH-18D08", Some(0x1_8D08)),
        ("KHITAN SMALL SCRIPT CHARACTER-18B00", Some(0x1_8B00)),
        ("KHITAN SMALL SCRIPT CHARACTER-18CD5", Some(0x1_8CD5)),
        ("NUSHU CHARACTER-1B170", Some(0x1_B170)),
        ("NUSHU CHARACTER-1B2FB", Some(0x1_B2FB)),
        ("CJK COMPATIBILITY IDEOGRAPH-F900", Some(0xF900)),
        ("CJK COMPATIBILITY IDEOGRAPH-FA6D", Some(0xFA6D)),
        ("CJK COMPATIBILITY IDEOGRAPH-FA70", Some(0xFA70)),
        ("CJK COMPATIBILITY IDEOGRAPH-FAD9", Some(0xFAD9)),
        ("CJK COMPATIBILITY IDEOGRAPH-2F800", Some(0x2_F800)),
        ("CJK COMPATIBILITY IDEOGRAPH-2FA1D", Some(0x2_FA1D)),
        ("CJK UNIFIED IDEOGRAPH-31350", Some(0x3_1350)), // Unicode 15.0
        ("CJK UNIFIED IDEOGRAPH-2EBF0", Some(0x2_EBF0)), // Unicode 15.1
        ("EGYPTIAN HIEROGLYPH-13460", Some(0x1_3460)),   // Unicode 16.0
        ("SEAL CHARACTER-3D000", Some(0x3_D000)),        // Unicode 18.0
        ("HANGUL SYLLABLE GA", Some(0xAC00)),
        ("HANGUL SYLLABLE GASS", Some(0xAC14)),
        ("HANGUL SYLLABLE GAELH", Some(0xAC2B)),
        ("HANGUL SYLLABLE GEOLB", Some(0xAC7B)),
        ("HANGUL SYLLABLE WA", Some(0xC640)),
        ("HANGUL SYLLABLE A", Some(0xC544)),
        ("HANGUL SYLLABLE E", Some(0xC5D0)),
        ("HANGUL SYLLABLE I", Some(0xC774)),
        ("UNICORN FACE", Some(0x1_F984)),
        ("ARABIC TATWEEL", Some(0x640)),
        ("GLAGOLITIC CAPITAL LETTER YESTU", Some(0x2C05)),
        ("EGYPTIAN HIEROGLYPH A001", Some(0x1_3000)),
        ("BECAUSE", Some(0x2235)),
        ("BELL", Some(0x1_F514)),
        ("FLAMINGO", Some(0x1_F9A9)),
        ("FLAMINGO", Some(0x1_F9A9)),
        ("OX", Some(0x1_F402)), // 2 characters
        (
            "ARABIC LIGATURE UIGHUR KIRGHIZ YEH WITH HAMZA \
             ABOVE WITH ALEF MAKSURA ISOLATED FORM",
            Some(0xFBF9),
        ),
        ("KAWI LETTER A", Some(0x1_1F04)), // Unicode 15.0
        ("PINK HEART", Some(0x1_FA77)),    // Unicode 15.0
        ("IDEOGRAPHIC DESCRIPTION CHARACTER ROTATION", Some(0x2FFF)), // Unicode 15.1
        ("HARP", Some(0x1_FA89)),          // Unicode 16.0
        ("HAIRY CREATURE", Some(0x1_FAC8)), // Unicode 17.0
        ("MONARCH BUTTERFLY", Some(0x1_FACC)), // Unicode 18.0
        // Aliases
        ("NULL", Some(0x0)),
        ("ALERT", Some(0x7)),
        ("HORIZONTAL TABULATION", Some(0x9)),
        ("CHARACTER TABULATION", Some(0x9)),
        ("LINE FEED", Some(0xA)),
        ("NEW LINE", Some(0xA)),
        ("CHARACTER TABULATION WITH JUSTIFICATION", Some(0x89)),
        ("HORIZONTAL TABULATION WITH JUSTIFICATION", Some(0x89)),
        ("WEIERSTRASS ELLIPTIC FUNCTION", Some(0x2118)), // correction
        ("SCRIPT CAPITAL P", Some(0x2118)),              // correction
        ("BYTE ORDER MARK", Some(0xFEFF)),               // alternate
        ("ZERO WIDTH NO-BREAK SPACE", Some(0xFEFF)),     // alternate
        ("PADDING CHARACTER", Some(0x80)),               // figment
        ("HIGH OCTET PRESET", Some(0x81)),               // figment
        ("BEL", Some(0x7)),                              // abbreviation
        ("FVS1", Some(0x180B)),                          // abbreviation
        ("ZWJ", Some(0x200D)),                           // abbreviation
        ("VS256", Some(0xE_01EF)),                       // abbreviation
        // Should perform exact case match
        ("", None),
        ("NOT A UNICODE CHARACTER", None),
        ("unicorn face", None),
        ("UNICORN FaCE", None),
        ("UNICORNFaCE", None),
        ("UNICORN", None),
        ("HANGUL SYLLABLE i", None),
        ("hANGUL SYLLABLE i", None),
        ("HANGULSYLLABLEI", None),
        ("HANGUL SYLLABLE", None),
        ("cJK COMPATIBILITY IDEOGRAPH-2FA1D", None),
        ("CJK COMPATIBILITY IDEOGRAPH-2FA1d", None),
        ("CJK COMPATIBILITY IDEOGRAPH 2FA1D", None),
        ("CJK COMPATIBILITY IDEOGRAPH-NOTANUMBER", None),
        ("CJK COMPATIBILITY IDEOGRAPH-1", None),
        ("ZERO WIDTH NO BREAK SPACE", None),
    ] {
        assert_eq!(
            name_to_codepoint_strict(name.as_bytes()),
            expected,
            "{name:?}"
        );
    }
}

/// `llvm/unittests/Support/UnicodeTest.cpp::Unicode::nameToCodepointLoose`.
#[test]
fn name_to_codepoint_loose_cases() {
    for (name, expected) in [
        // generated codepoints
        ("CJK UNIFIED IDEOGRAPH-4DBF", Some(0x4DBF)),
        ("CJK UNIFIED IDEOGRAPH-4E00", Some(0x4E00)),
        ("CJK UNIFIED IDEOGRAPH-9FFC", Some(0x9FFC)),
        ("CJK UNIFIED IDEOGRAPH-20000", Some(0x2_0000)),
        ("CJK UNIFIED IDEOGRAPH-2A6DD", Some(0x2_A6DD)),
        ("CJK UNIFIED IDEOGRAPH-2A700", Some(0x2_A700)),
        ("CJK UNIFIED IDEOGRAPH-2B740", Some(0x2_B740)),
        ("CJK UNIFIED IDEOGRAPH-3400", Some(0x3400)),
        ("CJK UNIFIED IDEOGRAPH-2B81D", Some(0x2_B81D)),
        ("CJK UNIFIED IDEOGRAPH-2B820", Some(0x2_B820)),
        ("CJK UNIFIED IDEOGRAPH-2CEA1", Some(0x2_CEA1)),
        ("CJK UNIFIED IDEOGRAPH-2CEB0", Some(0x2_CEB0)),
        ("CJK UNIFIED IDEOGRAPH-2EBE0", Some(0x2_EBE0)),
        ("CJK UNIFIED IDEOGRAPH-30000", Some(0x3_0000)),
        ("CJK UNIFIED IDEOGRAPH-3134A", Some(0x3_134A)),
        ("TANGUT IDEOGRAPH-17000", Some(0x1_7000)),
        ("TANGUT IDEOGRAPH-187F7", Some(0x1_87F7)),
        ("TANGUT IDEOGRAPH-18D00", Some(0x1_8D00)),
        ("TANGUT IDEOGRAPH-18D08", Some(0x1_8D08)),
        ("KHITAN SMALL SCRIPT CHARACTER-18B00", Some(0x1_8B00)),
        ("KHITAN SMALL SCRIPT CHARACTER-18CD5", Some(0x1_8CD5)),
        ("NUSHU CHARACTER-1B170", Some(0x1_B170)),
        ("NUSHU CHARACTER-1B2FB", Some(0x1_B2FB)),
        ("CJK COMPATIBILITY IDEOGRAPH-F900", Some(0xF900)),
        ("CJK COMPATIBILITY IDEOGRAPH-FA6D", Some(0xFA6D)),
        ("CJK COMPATIBILITY IDEOGRAPH-FA70", Some(0xFA70)),
        ("CJK COMPATIBILITY IDEOGRAPH-FAD9", Some(0xFAD9)),
        ("CJK COMPATIBILITY IDEOGRAPH-2F800", Some(0x2_F800)),
        ("CJK COMPATIBILITY IDEOGRAPH-2FA1D", Some(0x2_FA1D)),
        ("HANGUL SYLLABLE GA", Some(0xAC00)),
        ("HANGUL SYLLABLE GASS", Some(0xAC14)),
        ("HANGUL SYLLABLE GAELH", Some(0xAC2B)),
        ("HANGUL SYLLABLE GEOLB", Some(0xAC7B)),
        ("HANGUL SYLLABLE WA", Some(0xC640)),
        ("HANGUL SYLLABLE A", Some(0xC544)),
        ("HANGUL SYLLABLE E", Some(0xC5D0)),
        ("HANGUL SYLLABLE I", Some(0xC774)),
        ("UNICORN FACE", Some(0x1_F984)),
        ("ARABIC TATWEEL", Some(0x640)),
        ("GLAGOLITIC CAPITAL LETTER YESTU", Some(0x2C05)),
        ("EGYPTIAN HIEROGLYPH A001", Some(0x1_3000)),
        ("BECAUSE", Some(0x2235)),
        ("BELL", Some(0x1_F514)),
        ("FLAMINGO", Some(0x1_F9A9)),
        ("OX", Some(0x1_F402)), // 2 characters
        (
            "ARABIC LIGATURE UIGHUR KIRGHIZ YEH WITH HAMZA \
             ABOVE WITH ALEF MAKSURA ISOLATED FORM",
            Some(0xFBF9),
        ),
        // Aliases
        ("NULL", Some(0x0)),
        ("ALERT", Some(0x7)),
        ("HORIZONTAL TABULATION", Some(0x9)),
        ("CHARACTER TABULATION", Some(0x9)),
        ("LINE FEED", Some(0xA)),
        ("NEW LINE", Some(0xA)),
        ("CHARACTER TABULATION WITH JUSTIFICATION", Some(0x89)),
        ("HORIZONTAL TABULATION WITH JUSTIFICATION", Some(0x89)),
        ("WEIERSTRASS ELLIPTIC FUNCTION", Some(0x2118)), // correction
        ("SCRIPT CAPITAL P", Some(0x2118)),              // correction
        ("BYTE ORDER MARK", Some(0xFEFF)),               // alternate
        ("ZERO WIDTH NO-BREAK SPACE", Some(0xFEFF)),     // alternate
        ("ZERO WIDTH NO BREAK SPACE", Some(0xFEFF)),     // alternate
        // Should perform loose matching
        ("", None),
        ("NOT A UNICODE CHARACTER", None),
        ("unicorn face", Some(0x1_F984)),
        ("UNICORN FaCE", Some(0x1_F984)),
        ("UNICORNFaCE", Some(0x1_F984)),
        ("UNICORN", None),
        ("HANGUL SYLLABLE i", Some(0xC774)),
        ("hANGUL SYLLABLE i", Some(0xC774)),
        ("HANGULSYLLABLEI", Some(0xC774)),
        ("HANGUL SYLLABLE", None),
        ("cJK COMPATIBILITY IDEOGRAPH-2FA1D", Some(0x2_FA1D)),
        ("CJK COMPATIBILITY IDEOGRAPH-2FA1d", Some(0x2_FA1D)),
        ("CJK COMPATIBILITY IDEOGRAPH 2FA1D", Some(0x2_FA1D)),
        ("CJK COMPATIBILITY IDEOGRAPH-NOTANUMBER", None),
        ("CJK COMPATIBILITY IDEOGRAPH-1", None),
        // https://unicode.org/reports/tr44/#Matching_Names
        // UAX44-LM2: Medial hyphens are ignored, non medial hyphens are not
        ("S-T-I-C-K-F-I-G-U-R-E", Some(0x1_FBC5)),
        ("-STICK FIGURE", None),
        ("STICK FIGURE-", None),
        ("STICK FIGURE -", None),
        ("STICK FIGURE --", None),
        ("STICK--FIGURE", None),
        ("TIBETAN LETTER A", Some(0xF68)),
        ("TIBETAN LETTERA", Some(0xF68)),
        ("TIBETAN LETTER-A", Some(0xF68)),
        ("TIBETAN LETTER -A", Some(0xF60)),
        ("TIBETAN LETTER  -A", Some(0xF60)),
        // GH64161
        ("LEFT-TO-RIGHT OVERRIDE", Some(0x202D)),
        ("LEFT TO RIGHT OVERRIDE", Some(0x202D)),
        ("LEFTTORIGHTOVERRIDE", Some(0x202D)),
        ("LEFT-TO-RIGHT-OVERRIDE", Some(0x202D)),
        ("-LEFT-TO-RIGHT OVERRIDE", None),
        ("LEFT-TO-RIGHT OVERRIDE-", None),
        // special case
        ("HANGUL JUNGSEONG O-E", Some(0x1180)),
        ("HANGUL JUNGSEONG OE", Some(0x116C)),
        // names that are prefix to existing characters should not match
        ("B", None),
        ("BE", None),
        ("BEE", None),
        ("BEET", None),
        ("BEETL", None),
    ] {
        assert_eq!(
            name_to_codepoint_loose(name.as_bytes()),
            expected,
            "{name:?}"
        );
    }
    assert!(name_to_codepoint_loose(b"BEETLE").is_some());
}

/// Derived from `llvm/include/llvm/Support/ConvertUTF.h::convertUTF8Sequence`
/// and `llvm/lib/Support/ConvertUTF.cpp::ConvertUTF8toUTF32Impl` and `isLegalUTF8`.
/// The extent check wins over legality; neither error returns a consumed width.
#[test]
fn strict_utf8_source_failures() {
    let cases: &[(&[u8], Utf8Error)] = &[
        (b"", Utf8Error::Exhausted),
        (b"\xc2", Utf8Error::Exhausted),
        (b"\xe2\x28", Utf8Error::Exhausted),
        (b"\xe2\x28\xa1", Utf8Error::Illegal),
        (b"\x80", Utf8Error::Illegal),
        (b"\xc0\x80", Utf8Error::Illegal),
        (b"\xe0\x9f\xbf", Utf8Error::Illegal),
        (b"\xed\xa0\x80", Utf8Error::Illegal),
        (b"\xf0\x8f\xbf\xbf", Utf8Error::Illegal),
        (b"\xf4\x90\x80\x80", Utf8Error::Illegal),
        (b"\xf8\x80\x80\x80", Utf8Error::Exhausted),
        (b"\xf8\x80\x80\x80\x80", Utf8Error::Illegal),
    ];
    for &(input, expected) in cases {
        assert_eq!(convert_utf8_sequence(input), Err(expected), "{input:02x?}");
    }
}

/// Derived from `llvm/include/llvm/Support/ConvertUTF.h::convertUTF8Sequence`
/// and `llvm/lib/Support/ConvertUTF.cpp::getUTF8SequenceSize`:
/// the first sequence does not consume, or depend on, the next byte.
#[test]
fn strict_utf8_consumes_only_first_sequence() {
    let cases: &[(&[u8], u32, usize)] = &[
        (b"\0\x80", 0, 1),
        (b"\xc2\x80\x80", 0x80, 2),
        (b"\xe0\xa0\x80\x80", 0x800, 3),
        (b"\xf4\x8f\xbf\xbf\x80", 0x10_FFFF, 4),
    ];
    for &(input, code_point, width) in cases {
        assert_eq!(
            convert_utf8_sequence(input),
            Ok((code_point, width)),
            "{input:02x?}"
        );
        assert_eq!(get_utf8_sequence_size(input), width, "{input:02x?}");
    }
}
