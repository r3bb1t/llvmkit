//! The spelling operations used from `clang/lib/Lex/LiteralSupport.cpp`.

use super::super::basic::{lang_options::LanguageOptions, lang_standards::StandardFeature};
use crate::llvm::support::{
    convert_utf_wrapper::convert_code_point_to_utf8,
    unicode_name_to_codepoint::name_to_codepoint_loose,
};

// `LiteralSupport.cpp::appendCodePoint` appends nothing when conversion fails.
fn append_code_point(code_point: u32, output: &mut Vec<u8>) {
    if let Some(encoded) = convert_code_point_to_utf8(code_point) {
        output.extend_from_slice(encoded.bytes());
    }
}

// `llvm::hexDigitValue` uses an unsigned sentinel for non-hex bytes.
fn append_hex_digit(code_point: u32, byte: u8) -> Option<u32> {
    let value = char::from(byte).to_digit(16)?;
    Some((code_point << 4) + value)
}

// The escape arms of `expandUCNs`. The scanner has already validated the
// spelling; the checked split replaces upstream's assertions and pointer reads.
fn read_ucn(input: &[u8]) -> Option<(u32, &[u8])> {
    let (&kind, body) = input.split_first()?;
    if !matches!(kind, b'u' | b'U' | b'N') {
        return None;
    }

    if kind == b'u'
        && let Some(mut delimited) = body.strip_prefix(b"{")
    {
        let mut code_point = 0;
        while let Some((&byte, rest)) = delimited.split_first() {
            if byte == b'}' {
                return Some((code_point, rest));
            }
            code_point = append_hex_digit(code_point, byte)?;
            delimited = rest;
        }
        return None;
    }

    if kind == b'N' {
        let delimited = body.strip_prefix(b"{")?;
        let end = delimited.iter().position(|&byte| byte == b'}')?;
        let code_point = name_to_codepoint_loose(&delimited[..end])?;
        return Some((code_point, &delimited[end + 1..]));
    }

    let digit_count = if kind == b'u' { 4 } else { 8 };
    let (digits, rest) = body.split_at_checked(digit_count)?;
    let mut code_point = 0;
    for &byte in digits {
        code_point = append_hex_digit(code_point, byte)?;
    }
    Some((code_point, rest))
}

pub(crate) fn expand_ucns(mut input: &[u8], output: &mut Vec<u8>) {
    while let Some((&byte, rest)) = input.split_first() {
        if byte != b'\\' {
            output.push(byte);
            input = rest;
            continue;
        }

        let Some((code_point, rest)) = read_ucn(rest) else {
            // Upstream requires a validated identifier. Leave the remaining
            // spelling intact if that precondition is violated, not truncated.
            output.extend_from_slice(input);
            return;
        };
        append_code_point(code_point, output);
        input = rest;
    }
}

// `NumericLiteralParser::isValidUDSuffix`.
pub(crate) fn is_valid_numeric_user_defined_suffix(
    options: &LanguageOptions,
    suffix: &[u8],
) -> bool {
    if !options.standard(StandardFeature::Cpp11) || suffix.is_empty() {
        return false;
    }
    if suffix.starts_with(b"_") && !suffix.starts_with(b"__") {
        return true;
    }
    if !options.standard(StandardFeature::Cpp14) {
        return false;
    }

    match suffix {
        b"h" | b"min" | b"s" | b"ms" | b"us" | b"ns" | b"il" | b"i" | b"if" => true,
        b"d" | b"y" => options.standard(StandardFeature::Cpp20),
        _ => false,
    }
}

// `StringLiteralParser::isValidUDSuffix`; `LexUDSuffix` gates this on C++14.
pub(crate) fn is_valid_string_user_defined_suffix(
    options: &LanguageOptions,
    suffix: &[u8],
) -> bool {
    is_valid_numeric_user_defined_suffix(options, suffix) || suffix == b"sv"
}
