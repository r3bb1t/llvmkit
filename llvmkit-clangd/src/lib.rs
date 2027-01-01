#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![doc = include_str!("../README.md")]
//!
//! ## API reference
//!
//! - Input: [`lex`], [`lex_owned`], [`lex_reader`].
//! - Configuration: [`Language`], [`LanguageOptions`], [`LanguageFeature`].
//! - Stages and transformations: [`Raw`], [`Cooked`], [`cook`], [`strip_comments`].
//! - Inspection and output: [`TokenStream`], [`Token`], [`TokenKind`], [`Tokens`],
//!   [`TokenRange`], [`Span`].
//! - Errors: [`LexError`], [`ReadLexError`].

mod clang;
mod llvm;
mod support;

#[cfg(test)]
mod tests;

pub use clang::basic::lang_options::{LanguageFeature, LanguageOptions};
pub use clang::basic::lang_standards::{
    CStandard, CppStandard, HlslStandard, Language, OpenClCppStandard, OpenClStandard,
};
pub use clang::basic::token_kinds::TokenKind;
pub use clang::lex::lexer::LexError;
/// A half-open byte range into the original source, returned by [`Token::span`].
pub use llvmkit_support::Span;
pub use support::lex::{ReadLexError, cook, lex, lex_owned, lex_reader, strip_comments};
pub use support::token::{Cooked, Raw, Token, TokenRange, TokenStream, Tokens};
