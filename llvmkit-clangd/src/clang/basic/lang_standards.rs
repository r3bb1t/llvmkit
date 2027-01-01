//! Language families and cumulative standard features (`LangStandard.h`, `LangStandards.cpp`).

include!(concat!(env!("OUT_DIR"), "/lang_standards.rs"));

/// Selects the source language and a standard belonging to that language family.
///
/// Pass this to [`crate::LanguageOptions::new`]. An `Unspecified` standard
/// selects clangd's default for the language, not the compiler driver's
/// options for the host machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    /// C-family lexical rules for preprocessed assembly. Defaults to GNU C17.
    Assembly(CStandard),
    /// C source. Defaults to GNU C17.
    C(CStandard),
    /// Objective-C source. Defaults to GNU C11.
    ObjectiveC(CStandard),
    /// C++ source. Defaults to GNU C++17.
    Cpp(CppStandard),
    /// Objective-C++ source. Defaults to GNU C++17.
    ObjectiveCpp(CppStandard),
    /// CUDA source. Defaults to GNU C++17.
    Cuda(CppStandard),
    /// HIP source. Defaults to GNU C++17.
    Hip(CppStandard),
    /// OpenCL C source. Defaults to OpenCL 1.2.
    OpenCl(OpenClStandard),
    /// C++ for OpenCL source. Defaults to C++ for OpenCL 1.0.
    OpenClCpp(OpenClCppStandard),
    /// HLSL source. Defaults to HLSL 202x.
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
