// Part of the LLVM Project, under the Apache License v2.0 with LLVM Exceptions.
// See https://llvm.org/LICENSE.txt for license information.
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception

// clang/lib/Lex/UnicodeCharSets.h supplies the data; Lexer.cpp chooses the
// active profile. In particular XID_CONTINUE_RANGES excludes XID_START_RANGES.
mod generated {
    include!(concat!(env!("OUT_DIR"), "/unicode_ranges.rs"));

    pub(super) mod sets {
        use crate::llvm::support::unicode_char_ranges::UnicodeCharSet;

        macro_rules! wrap_ranges {
            ($($name:ident),+ $(,)?) => {
                $(pub(crate) const $name: UnicodeCharSet<'static> =
                    UnicodeCharSet::from_generated_ranges(super::$name);)+
            };
        }

        wrap_ranges!(
            XID_START_RANGES,
            XID_CONTINUE_RANGES,
            MATHEMATICAL_NOTATION_PROFILE_ID_START_RANGES,
            MATHEMATICAL_NOTATION_PROFILE_ID_CONTINUE_RANGES,
            C11_ALLOWED_ID_CHAR_RANGES,
            C99_ALLOWED_ID_CHAR_RANGES,
            C11_DISALLOWED_INITIAL_ID_CHAR_RANGES,
            C99_DISALLOWED_INITIAL_ID_CHAR_RANGES,
            UNICODE_WHITESPACE_CHAR_RANGES,
        );
    }
}

pub(crate) use generated::sets::*;
