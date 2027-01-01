//! The lexical projection of `IdentifierTable.h` and `IdentifierTable.cpp`.

use super::keyword_registration::{
    BOOLSUPPORT, CHAR8SUPPORT, HALFSUPPORT, KEYALL, KEYALTIVEC, KEYBORLAND, KEYC23, KEYC99,
    KEYCOROUTINES, KEYCUDA, KEYCXX, KEYCXX11, KEYCXX20, KEYDEFERTS, KEYFIXEDPOINT, KEYGNU, KEYHLSL,
    KEYMODULES, KEYMS, KEYMSCOMPAT, KEYNOCXX, KEYNOHLSL, KEYNOMS18, KEYNOOPENCL, KEYOBJC,
    KEYOPENCLC, KEYOPENCLCXX, KEYSYCL, KEYWORD_REGISTRATIONS, KEYZOS, KEYZVECTOR,
    KeywordRegistration, NotableIdentifierKind, ObjectiveCKeywordKind, WCHARSUPPORT,
};
use super::lang_options::{LanguageFeature, LanguageOptions};
use super::lang_standards::StandardFeature;
use super::token_kinds::TokenKind;
use std::collections::HashMap;

// The most permissive status wins when combining individual TokenKey bits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum KeywordStatus {
    Unknown,
    Disabled,
    Future,
    Extension,
    Enabled,
}

fn keyword_status_for_flag(options: &LanguageOptions, flag: u32) -> KeywordStatus {
    use KeywordStatus::{Disabled, Enabled, Extension, Future, Unknown};
    use LanguageFeature as Feature;
    use StandardFeature as Standard;

    let cpp = || options.standard(Standard::Cpp);
    let feature = |feature| options.feature(feature);
    let enabled = |on| if on { Enabled } else { Unknown };
    let extension = |on| if on { Extension } else { Unknown };
    let standard_or_future = |standard, future_in_cpp| {
        if options.standard(standard) {
            Enabled
        } else if cpp() == future_in_cpp {
            Future
        } else {
            Unknown
        }
    };
    match flag {
        KEYC99 => standard_or_future(Standard::C99, false),
        KEYC23 => standard_or_future(Standard::C23, false),
        KEYCXX => enabled(cpp()),
        KEYCXX11 => standard_or_future(Standard::Cpp11, true),
        KEYCXX20 => standard_or_future(Standard::Cpp20, true),
        KEYGNU => extension(feature(Feature::GnuKeywords)),
        KEYMS => extension(feature(Feature::MicrosoftExtensions)),
        BOOLSUPPORT => {
            if feature(Feature::Bool) {
                Enabled
            } else if !cpp() {
                Future
            } else {
                Unknown
            }
        }
        KEYALTIVEC => enabled(feature(Feature::AltiVec)),
        KEYBORLAND => extension(feature(Feature::Borland)),
        KEYOPENCLC => enabled(options.open_cl() && !options.open_cl_cpp()),
        WCHARSUPPORT => enabled(feature(Feature::WideCharacter)),
        HALFSUPPORT => enabled(feature(Feature::Half)),
        CHAR8SUPPORT => {
            if feature(Feature::Char8) {
                Enabled
            } else if options.standard(Standard::Cpp20) {
                Unknown
            } else if cpp() {
                Future
            } else {
                Unknown
            }
        }
        KEYOBJC => enabled(options.objective_c()),
        KEYZVECTOR => enabled(feature(Feature::ZVector)),
        KEYCOROUTINES => enabled(feature(Feature::Coroutines)),
        KEYMODULES => Unknown,
        KEYOPENCLCXX => enabled(options.open_cl_cpp()),
        KEYMSCOMPAT => enabled(feature(Feature::MicrosoftCompatibility)),
        KEYSYCL => enabled(options.is_sycl()),
        KEYCUDA => enabled(options.cuda()),
        KEYZOS => enabled(feature(Feature::ZosExtensions)),
        KEYHLSL => enabled(options.hlsl()),
        KEYNOCXX => enabled(!cpp()),
        KEYNOOPENCL | KEYNOMS18 | KEYNOHLSL => Unknown,
        KEYFIXEDPOINT => {
            if feature(Feature::FixedPoint) {
                Enabled
            } else {
                Disabled
            }
        }
        KEYDEFERTS => {
            if feature(Feature::DeferTechnicalSpecification) {
                Enabled
            } else {
                Disabled
            }
        }
        _ => unreachable!("keyword registration masks contain only generated TokenKey bits"),
    }
}

fn keyword_status(options: &LanguageOptions, mut flags: u32) -> KeywordStatus {
    use KeywordStatus::{Disabled, Enabled, Unknown};
    if flags == KEYALL {
        return Enabled;
    }
    if options.open_cl() && flags & KEYNOOPENCL != 0 {
        return Disabled;
    }
    if options.hlsl() && flags & KEYNOHLSL != 0 {
        return Disabled;
    }
    if options.feature(LanguageFeature::MicrosoftCompatibility)
        && flags & KEYNOMS18 != 0
        && !options.is_compatible_with_msvc_2015()
    {
        return Disabled;
    }
    let mut status = Unknown;
    while flags != 0 {
        let flag = flags & !(flags - 1);
        flags &= !flag;
        status = status.max(keyword_status_for_flag(options, flag));
    }
    if status == Unknown { Disabled } else { status }
}

#[derive(Clone, Copy)]
enum InterestingIdentifier {
    ObjectiveC { _kind: ObjectiveCKeywordKind },
    Notable { _kind: NotableIdentifierKind },
}

#[derive(Clone, Copy)]
enum ModuleKeyword {
    Import,
    Module,
}

struct IdentifierInfo {
    kind: TokenKind,
    interesting: Option<InterestingIdentifier>,
    contextual: Option<ModuleKeyword>,
    operator: bool,
    keyword_in_cpp: bool,
    extension: bool,
    future: bool,
}

impl Default for IdentifierInfo {
    fn default() -> Self {
        Self {
            kind: TokenKind::Identifier,
            interesting: None,
            contextual: None,
            operator: false,
            keyword_in_cpp: false,
            extension: false,
            future: false,
        }
    }
}

pub(crate) struct IdentifierTable {
    entries: HashMap<&'static [u8], IdentifierInfo>,
}

impl IdentifierTable {
    /// `IdentifierTable::AddKeywords`; registration order matters where
    /// several roles share a spelling and `get(Name, TokenCode)` overwrites it.
    pub(crate) fn new(options: &LanguageOptions) -> Self {
        let mut table = Self {
            entries: HashMap::new(),
        };
        for &registration in KEYWORD_REGISTRATIONS {
            match registration {
                KeywordRegistration::Keyword {
                    spelling,
                    kind,
                    flags,
                }
                | KeywordRegistration::Alias {
                    spelling,
                    kind,
                    flags,
                } => {
                    table.add_keyword(spelling, kind, flags, options);
                }
                KeywordRegistration::Operator { spelling, kind } => {
                    if options.feature(LanguageFeature::CppOperatorNames) {
                        table.set_kind(spelling, kind).operator = true;
                    } else {
                        table.mark_cpp_keyword(spelling);
                    }
                }
                KeywordRegistration::ObjectiveC { spelling, kind } => {
                    if options.objective_c() {
                        table.entry(spelling).interesting =
                            Some(InterestingIdentifier::ObjectiveC { _kind: kind });
                    }
                }
                KeywordRegistration::Notable { spelling, kind } => {
                    if kind != NotableIdentifierKind::NotNotable {
                        table.set_kind(spelling, TokenKind::Identifier).interesting =
                            Some(InterestingIdentifier::Notable { _kind: kind });
                    }
                }
            }
        }

        if options.feature(LanguageFeature::ParseUnknownAnytype) {
            table.add_keyword(
                b"__unknown_anytype",
                TokenKind::KeywordUnderscoreUnderscoreUnknownAnytype,
                KEYALL,
                options,
            );
        }
        if options.feature(LanguageFeature::DeclspecKeyword) {
            table.add_keyword(
                b"__declspec",
                TokenKind::KeywordUnderscoreUnderscoreDeclspec,
                KEYALL,
                options,
            );
        }
        if options.feature(LanguageFeature::Ieee128) {
            table.add_keyword(
                b"__ieee128",
                TokenKind::KeywordUnderscoreUnderscoreFloat128,
                KEYALL,
                options,
            );
        }
        table.entry(b"import").contextual = Some(ModuleKeyword::Import);
        table.entry(b"module").contextual = Some(ModuleKeyword::Module);
        table.entry(b"__preprocessed_import").contextual = Some(ModuleKeyword::Import);
        table.entry(b"__preprocessed_module").contextual = Some(ModuleKeyword::Module);
        table
    }

    /// clangd reads only `IdentifierInfo::getTokenID`. Unregistered spellings
    /// return the default ID without allocating an `IdentifierInfo` per word.
    pub(crate) fn kind(&self, spelling: &[u8]) -> TokenKind {
        self.entries
            .get(spelling)
            .map_or(TokenKind::Identifier, |info| info.kind)
    }

    fn entry(&mut self, spelling: &'static [u8]) -> &mut IdentifierInfo {
        self.entries.entry(spelling).or_default()
    }

    fn set_kind(&mut self, spelling: &'static [u8], kind: TokenKind) -> &mut IdentifierInfo {
        let info = self.entry(spelling);
        info.kind = kind;
        info
    }

    fn mark_cpp_keyword(&mut self, spelling: &'static [u8]) {
        self.set_kind(spelling, TokenKind::Identifier)
            .keyword_in_cpp = true;
    }

    fn add_keyword(
        &mut self,
        spelling: &'static [u8],
        kind: TokenKind,
        flags: u32,
        options: &LanguageOptions,
    ) {
        let status = keyword_status(options, flags);
        if status == KeywordStatus::Disabled {
            let cpp_flags =
                KEYCXX | KEYCXX11 | KEYCXX20 | BOOLSUPPORT | WCHARSUPPORT | CHAR8SUPPORT;
            if !options.objective_c() && flags & cpp_flags != 0 {
                self.mark_cpp_keyword(spelling);
            }
            return;
        }
        let info = self.set_kind(
            spelling,
            if status == KeywordStatus::Future {
                TokenKind::Identifier
            } else {
                kind
            },
        );
        info.extension = status == KeywordStatus::Extension;
        info.future = status == KeywordStatus::Future;
    }
}
