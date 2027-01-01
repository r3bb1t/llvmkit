//! The lexical projection of `LangOptions.h` and `LangOptions.cpp`.

use super::lang_standards::{Language, StandardFeature};

include!(concat!(env!("OUT_DIR"), "/language_features.rs"));

/// Resolved lexical options for a C-family source buffer.
///
/// Build these with [`Self::new`] or use [`Default`] for GNU C++17. Set
/// feature overrides before lexing. A stream snapshots its options,
/// so later overrides do not affect that stream or how it cooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanguageOptions {
    standard: u32,
    features: u32,
    microsoft_compatibility_version: u32,
    assembly: bool,
    objective_c: bool,
    hlsl: bool,
    open_cl_cpp: bool,
    cuda: bool,
}

impl LanguageOptions {
    /// `LangOptions::setLangDefaults` for the empty target triple. The driver,
    /// default-header inclusion, floating-point contracts and code generation
    /// do not participate in raw scanning or identifier lookup.
    pub(crate) fn language_defaults(language: Language) -> Self {
        use LanguageFeature as Feature;
        let mut options = Self {
            standard: 0,
            features: DEFAULT_FEATURES,
            microsoft_compatibility_version: DEFAULT_MICROSOFT_VERSION,
            assembly: false,
            objective_c: false,
            hlsl: false,
            open_cl_cpp: false,
            cuda: false,
        };
        if matches!(language, Language::Assembly(_)) {
            options.assembly = true;
        } else if matches!(
            language,
            Language::ObjectiveC(_) | Language::ObjectiveCpp(_)
        ) {
            options.objective_c = true;
        }

        options.standard = language.standard_features();
        options.set_feature(
            Feature::LineComments,
            options.standard(StandardFeature::LineComments),
        );
        options.set_feature(
            Feature::WideCharacter,
            options.standard(StandardFeature::Cpp),
        );
        options.set_feature(
            Feature::Digraphs,
            options.standard(StandardFeature::Digraphs),
        );
        options.set_feature(
            Feature::RawStringLiterals,
            options.standard(StandardFeature::Cpp11)
                || (!options.standard(StandardFeature::Cpp)
                    && options.standard(StandardFeature::C99)
                    && options.standard(StandardFeature::Gnu)),
        );
        options.set_feature(
            Feature::LiteralDigitSeparators,
            options.standard(StandardFeature::Cpp14) || options.standard(StandardFeature::C23),
        );

        options.hlsl = matches!(language, Language::Hlsl(_));
        if options.open_cl() {
            options.set_feature(Feature::AltiVec, false);
            options.set_feature(Feature::ZVector, false);
            options.open_cl_cpp = options.standard(StandardFeature::Cpp);
        }

        let hip = matches!(language, Language::Hip(_));
        options.cuda = matches!(language, Language::Cuda(_)) || hip;
        options.set_feature(
            Feature::Bool,
            options.open_cl()
                || options.standard(StandardFeature::Cpp)
                || options.standard(StandardFeature::C23),
        );
        options.set_feature(Feature::Half, options.open_cl() || options.hlsl);
        options
    }

    /// Overrides an independent Clang language option.
    ///
    /// Does not change the selected [`Language`] or its standard. Disabling
    /// a feature does not suppress tokens enabled independently by the
    /// language or standard.
    pub fn set_feature(&mut self, feature: LanguageFeature, enabled: bool) {
        if enabled {
            self.features |= feature.mask();
        } else {
            self.features &= !feature.mask();
        }
    }

    /// Returns the current value of an independent Clang language option.
    pub const fn feature(&self, feature: LanguageFeature) -> bool {
        self.features & feature.mask() != 0
    }

    /// Sets the version in Clang's `MSCompatibilityVersion` units.
    ///
    /// For example, use `190_000_000` for MSVC 2015. This sets the version
    /// comparison, not the [`LanguageFeature::MicrosoftCompatibility`] switch.
    pub fn set_microsoft_compatibility_version(&mut self, version: u32) {
        self.microsoft_compatibility_version = version;
    }

    pub(crate) const fn standard(&self, feature: StandardFeature) -> bool {
        self.standard & feature.mask() != 0
    }

    pub(crate) const fn assembly(&self) -> bool {
        self.assembly
    }

    pub(crate) const fn objective_c(&self) -> bool {
        self.objective_c
    }

    pub(crate) const fn hlsl(&self) -> bool {
        self.hlsl
    }

    pub(crate) const fn cuda(&self) -> bool {
        self.cuda
    }

    pub(crate) const fn open_cl(&self) -> bool {
        self.standard(StandardFeature::OpenCl)
    }

    pub(super) const fn open_cl_cpp(&self) -> bool {
        self.open_cl_cpp
    }

    pub(super) const fn is_sycl(&self) -> bool {
        self.feature(LanguageFeature::SyclDevice) || self.feature(LanguageFeature::SyclHost)
    }

    /// `LangOptions::isCompatibleWithMSVC(MSVC2015)`.
    pub(super) const fn is_compatible_with_msvc_2015(&self) -> bool {
        self.microsoft_compatibility_version >= 1900 * 100_000
    }
}
