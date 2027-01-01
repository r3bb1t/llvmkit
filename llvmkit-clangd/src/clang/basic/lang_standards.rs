//! Language families and cumulative standard features (`LangStandard.h`, `LangStandards.cpp`).

include!(concat!(env!("OUT_DIR"), "/lang_standards.rs"));

/// The source language and a standard belonging to that language family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Assembly(CStandard),
    C(CStandard),
    ObjectiveC(CStandard),
    Cpp(CppStandard),
    ObjectiveCpp(CppStandard),
    Cuda(CppStandard),
    Hip(CppStandard),
    OpenCl(OpenClStandard),
    OpenClCpp(OpenClCppStandard),
    Hlsl(HlslStandard),
}

impl Language {
    /// `getDefaultLanguageStandard` with clangd's empty target triple.
    pub(super) const fn standard_features(self) -> u32 {
        match self {
            Self::OpenCl(standard) => standard.features(OpenClStandard::OpenCl12),
            Self::OpenClCpp(standard) => standard.features(OpenClCppStandard::OpenClCpp10),
            Self::Assembly(standard) | Self::C(standard) => standard.features(CStandard::Gnu17),
            Self::ObjectiveC(standard) => standard.features(CStandard::Gnu11),
            Self::Cpp(standard)
            | Self::ObjectiveCpp(standard)
            | Self::Cuda(standard)
            | Self::Hip(standard) => standard.features(CppStandard::GnuCpp17),
            Self::Hlsl(standard) => standard.features(HlslStandard::Hlsl202x),
        }
    }
}
