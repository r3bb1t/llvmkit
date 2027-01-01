// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// See https://llvm.org/LICENSE.txt for license information.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception
//
// Modified from llvm/include/llvm/Support/ConvertUTF.h and
// llvm/lib/Support/ConvertUTF.cpp for Rust and single-sequence conversion.
/*
 * Copyright © 1991-2015 Unicode, Inc. All rights reserved.
 * Distributed under the Terms of Use in
 * http://www.unicode.org/copyright.html.
 *
 * Permission is hereby granted, free of charge, to any person obtaining
 * a copy of the Unicode data files and any associated documentation
 * (the "Data Files") or Unicode software and any associated documentation
 * (the "Software") to deal in the Data Files or Software
 * without restriction, including without limitation the rights to use,
 * copy, modify, merge, publish, distribute, and/or sell copies of
 * the Data Files or Software, and to permit persons to whom the Data Files
 * or Software are furnished to do so, provided that
 * (a) this copyright and permission notice appear with all copies
 * of the Data Files or Software,
 * (b) this copyright and permission notice appear in associated
 * documentation, and
 * (c) there is clear notice in each modified Data File or in the Software
 * as well as in the documentation associated with the Data File(s) or
 * Software that the data or software has been modified.
 *
 * THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF
 * ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
 * WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
 * NONINFRINGEMENT OF THIRD PARTY RIGHTS.
 * IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS
 * NOTICE BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL
 * DAMAGES, OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE,
 * DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
 * TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
 * PERFORMANCE OF THE DATA FILES OR SOFTWARE.
 *
 * Except as contained in this notice, the name of a copyright holder
 * shall not be used in advertising or otherwise to promote the sale,
 * use or other dealings in these Data Files or Software without prior
 * written authorization of the copyright holder.
 */

const MAX_LEGAL_UTF32: u32 = 0x10_ffff;
const SURROGATE_START: u32 = 0xd800;
const SURROGATE_END: u32 = 0xdfff;
const REPLACEMENT_CHARACTER: u32 = 0xfffd;

// ConvertUTF.cpp's offsetsFromUTF8 and firstByteMark. The entries for
// five- and six-byte sequences are not reached by strict conversion.
const OFFSETS_FROM_UTF8: [u32; 4] = [0x0000_0000, 0x0000_3080, 0x000e_2080, 0x03c8_2080];
const FIRST_BYTE_MARK: [u8; 5] = [0, 0, 0xc0, 0xe0, 0xf0];

/// The source failures of ConvertUTF.h's ConversionResult. A strict
/// single-sequence conversion has room for its target by construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Utf8Error {
    Exhausted,
    Illegal,
}

// ConvertUTF.cpp's trailingBytesForUTF8 table has these contiguous runs.
// The nominal widths are used even for illegal lead bytes: the extent check
// comes before the legality check.
fn trailing_bytes_for_utf8(first: u8) -> usize {
    match first {
        0x00..=0xbf => 0,
        0xc0..=0xdf => 1,
        0xe0..=0xef => 2,
        0xf0..=0xf7 => 3,
        0xf8..=0xfb => 4,
        0xfc..=0xff => 5,
    }
}

fn get_num_bytes_for_utf8(first: u8) -> usize {
    trailing_bytes_for_utf8(first) + 1
}

/// ConvertUTF.h's convertUTF8Sequence in strict mode. The returned width
/// replaces the updated source pointer; an error does not consume any bytes.
pub(crate) fn convert_utf8_sequence(input: &[u8]) -> Result<(u32, usize), Utf8Error> {
    let &first = input.first().ok_or(Utf8Error::Exhausted)?;
    let size = get_num_bytes_for_utf8(first);
    let sequence = input.get(..size).ok_or(Utf8Error::Exhausted)?;
    let code_point = convert_utf8_to_utf32_impl(sequence, first)?;
    Ok((code_point, size))
}

// ConvertUTF.cpp::ConvertUTF8toUTF32 calls ConvertUTF8toUTF32Impl with
// InputIsPartial=false. This is its strict path with one target element.
fn convert_utf8_to_utf32_impl(sequence: &[u8], first: u8) -> Result<u32, Utf8Error> {
    let mut code_point = 0;
    let extra_bytes_to_read = trailing_bytes_for_utf8(first);
    if extra_bytes_to_read >= sequence.len() {
        return Err(Utf8Error::Exhausted);
    }
    if !is_legal_utf8(sequence) {
        return Err(Utf8Error::Illegal);
    }

    // ConvertUTF8toUTF32Impl's fallthrough adds and shifts each nonfinal byte.
    for &byte in &sequence[..extra_bytes_to_read] {
        code_point += u32::from(byte);
        code_point <<= 6;
    }
    code_point += u32::from(sequence[extra_bytes_to_read]);
    code_point -= OFFSETS_FROM_UTF8[extra_bytes_to_read];

    if code_point <= MAX_LEGAL_UTF32 {
        if (SURROGATE_START..=SURROGATE_END).contains(&code_point) {
            return Err(Utf8Error::Illegal);
        }
        Ok(code_point)
    } else {
        // isLegalUTF8 excludes this path. There is no output for an error
        // in the single-sequence result, unlike the upstream out-parameter.
        Err(Utf8Error::Illegal)
    }
}

// ConvertUTF.cpp::isLegalUTF8 checks trailing bytes from last to first.
// `sequence` is already bounded to the nominal width by the caller.
fn is_legal_utf8(sequence: &[u8]) -> bool {
    let length = sequence.len();
    if !(1..=4).contains(&length) {
        return false;
    }
    if length == 4 && !is_continuation_byte(sequence[3]) {
        return false;
    }
    if length >= 3 && !is_continuation_byte(sequence[2]) {
        return false;
    }
    if length >= 2 {
        let second = sequence[1];
        if !is_continuation_byte(second) {
            return false;
        }
        let invalid = match sequence[0] {
            0xe0 => second < 0xa0,
            0xed => second > 0x9f,
            0xf0 => second < 0x90,
            0xf4 => second > 0x8f,
            _ => second < 0x80,
        };
        if invalid {
            return false;
        }
    }
    let first = sequence[0];
    if (0x80..0xc2).contains(&first) {
        return false;
    }
    first <= 0xf4
}

fn is_continuation_byte(byte: u8) -> bool {
    (0x80..=0xbf).contains(&byte)
}

/// ConvertUTF.cpp's getUTF8SequenceSize: unlike decoding, this only checks
/// legality, and returns zero for an incomplete or illegal sequence.
pub(crate) fn get_utf8_sequence_size(input: &[u8]) -> usize {
    // Upstream's callers provide a lead byte. An empty Rust slice has none.
    let Some(&first) = input.first() else {
        return 0;
    };
    let length = trailing_bytes_for_utf8(first) + 1;
    if input.get(..length).is_some_and(is_legal_utf8) {
        length
    } else {
        0
    }
}

// ConvertUTF.cpp::ConvertUTF32toUTF8 in strict mode, for the single input
// and four-byte target supplied by ConvertCodePointToUTF8.
pub(super) fn convert_utf32_to_utf8(mut code_point: u32, target: &mut [u8; 4]) -> Option<usize> {
    if (SURROGATE_START..=SURROGATE_END).contains(&code_point) {
        return None;
    }
    let mut legal = true;
    let size = if code_point < 0x80 {
        1
    } else if code_point < 0x800 {
        2
    } else if code_point < 0x1_0000 {
        3
    } else if code_point <= MAX_LEGAL_UTF32 {
        4
    } else {
        code_point = REPLACEMENT_CHARACTER;
        legal = false;
        3
    };

    // The full-size target rules out targetExhausted. The fallthrough writes
    // the trailing bytes backwards, then narrows the masked leading value.
    for byte in target[1..size].iter_mut().rev() {
        *byte = ((code_point | 0x80) & 0xbf).to_le_bytes()[0];
        code_point >>= 6;
    }
    target[0] = (code_point | u32::from(FIRST_BYTE_MARK[size])).to_le_bytes()[0];
    legal.then_some(size)
}
