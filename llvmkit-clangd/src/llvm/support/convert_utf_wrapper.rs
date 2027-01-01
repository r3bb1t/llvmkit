// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// See https://llvm.org/LICENSE.txt for license information.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception

use super::convert_utf::convert_utf32_to_utf8;

/// A successful single-code-point conversion, with its inline output storage.
pub(crate) struct EncodedUtf8 {
    buffer: [u8; 4],
    length: usize,
}

impl EncodedUtf8 {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.buffer[..self.length]
    }
}

/// ConvertUTFWrapper.cpp::ConvertCodePointToUTF8. A result is published only
/// on success, in place of advancing the caller's output pointer.
pub(crate) fn convert_code_point_to_utf8(code_point: u32) -> Option<EncodedUtf8> {
    let mut buffer = [0; 4];
    let length = convert_utf32_to_utf8(code_point, &mut buffer)?;
    Some(EncodedUtf8 { buffer, length })
}
