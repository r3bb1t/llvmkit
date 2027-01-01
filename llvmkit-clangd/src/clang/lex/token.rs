//! The raw token and flags reachable from `clang/Lex/Token.h`.

use super::super::super::{Span, TokenKind};

#[derive(Clone, Copy)]
pub(crate) struct RawToken {
    kind: TokenKind,
    span: Span,
    flags: RawFlags,
}

impl RawToken {
    pub(super) const fn new(kind: TokenKind, span: Span, flags: RawFlags) -> Self {
        Self { kind, span, flags }
    }

    pub(crate) const fn kind(self) -> TokenKind {
        self.kind
    }

    pub(crate) const fn span(self) -> Span {
        self.span
    }

    pub(crate) const fn start_of_line(self) -> bool {
        self.flags.start_of_line
    }

    pub(crate) const fn needs_cleaning(self) -> bool {
        self.flags.needs_cleaning
    }

    pub(crate) const fn has_universal_character_name(self) -> bool {
        self.flags.has_universal_character_name
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct RawFlags {
    pub(super) start_of_line: bool,
    pub(super) physical_start_of_line: bool,
    pub(super) leading_space: bool,
    pub(super) needs_cleaning: bool,
    pub(super) has_user_defined_suffix: bool,
    pub(super) has_universal_character_name: bool,
}
