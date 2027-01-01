use super::Tables;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};

const STANDARDS: &str = "clang/include/clang/Basic/LangStandards.def";
const OPTIONS: &str = "clang/include/clang/Basic/LangOptions.def";

// LangFeatures in LangStandard.h, in bit order. Keep the upstream record
// intact; generate predicates only for flags the raw lexer or cook reads.
const STANDARD_FEATURES: &[(&str, Option<&str>)] = &[
    ("LineComment", Some("LineComments")),
    ("C99", Some("C99")),
    ("C11", Some("C11")),
    ("C17", None),
    ("C23", Some("C23")),
    ("C2y", None),
    ("CPlusPlus", Some("Cpp")),
    ("CPlusPlus11", Some("Cpp11")),
    ("CPlusPlus14", Some("Cpp14")),
    ("CPlusPlus17", Some("Cpp17")),
    ("CPlusPlus20", Some("Cpp20")),
    ("CPlusPlus23", None),
    ("CPlusPlus26", None),
    ("CPlusPlus29", None),
    ("Digraphs", Some("Digraphs")),
    ("GNUMode", Some("Gnu")),
    ("HexFloat", None),
    ("OpenCL", Some("OpenCl")),
    ("HLSL", None),
];

// Describe the lexical effect, not the full frontend option's meaning.
const OPTION_FEATURES: &[(&str, &str, &str)] = &[
    (
        "LineComment",
        "LineComments",
        "Start with `//` comments enabled. The scanner can still recognize line comments when this starts disabled.",
    ),
    (
        "TraditionalCPP",
        "TraditionalPreprocessor",
        "Use traditional preprocessing's `//` disambiguation outside C++. This does not run a preprocessor.",
    ),
    (
        "Trigraphs",
        "Trigraphs",
        "Recognize trigraphs, for example `??=` as `#`; cooking converts flagged spellings.",
    ),
    (
        "Digraphs",
        "Digraphs",
        "Recognize alternate punctuator spellings such as `<:` for `[` and `%:` for `#`.",
    ),
    (
        "DollarIdents",
        "DollarIdentifiers",
        "Allow `$` at the start of and within identifiers.",
    ),
    (
        "RawStringLiterals",
        "RawStringLiterals",
        "Recognize raw string literals such as `R\"(text)\"`, subject to prefix rules for the dialect.",
    ),
    (
        "AllowLiteralDigitSeparator",
        "LiteralDigitSeparators",
        "Allow apostrophe separators in preprocessing numbers, such as `1'000`.",
    ),
    (
        "Reflection",
        "Reflection",
        "Recognize `^^` as a single reflection token. This takes precedence over the reserved-operator error in OpenCL.",
    ),
    (
        "MicrosoftExt",
        "MicrosoftExtensions",
        "Use Microsoft extension token rules, including `#@` and treating Ctrl-Z as EOF, and recognize Microsoft extension keywords when cooking.",
    ),
    (
        "MSVCCompat",
        "MicrosoftCompatibility",
        "Apply Microsoft compatibility rules to keyword registration, including the configured MSVC version.",
    ),
    (
        "GNUKeywords",
        "GnuKeywords",
        "Recognize keywords gated on GNU extensions when cooking.",
    ),
    (
        "CXXOperatorNames",
        "CppOperatorNames",
        "Cook alternative C++ operator names, such as `and`, to their corresponding punctuator kinds.",
    ),
    (
        "Coroutines",
        "Coroutines",
        "Enable the coroutine keyword registrations when cooking.",
    ),
    (
        "DeclSpecKeyword",
        "DeclspecKeyword",
        "Cook `__declspec` as a keyword.",
    ),
    (
        "WChar",
        "WideCharacter",
        "Enable the `wchar_t` keyword registrations when cooking.",
    ),
    (
        "Char8",
        "Char8",
        "Enable the `char8_t` keyword registrations when cooking.",
    ),
    (
        "Bool",
        "Bool",
        "Enable the `bool`, `true`, and `false` keyword registrations. A standard can also enable them independently.",
    ),
    (
        "Half",
        "Half",
        "Enable the `half` keyword registrations when cooking.",
    ),
    (
        "AltiVec",
        "AltiVec",
        "Enable keywords gated on AltiVec when cooking.",
    ),
    (
        "ZVector",
        "ZVector",
        "Enable keywords gated on the System z vector extension when cooking.",
    ),
    (
        "Borland",
        "Borland",
        "Enable keywords gated on Borland extensions when cooking.",
    ),
    (
        "SYCLIsHost",
        "SyclHost",
        "Enable SYCL keyword registrations for host code. Either SYCL switch enables these registrations.",
    ),
    (
        "SYCLIsDevice",
        "SyclDevice",
        "Enable SYCL keyword registrations for device code. Either SYCL switch enables these registrations.",
    ),
    (
        "ZOSExt",
        "ZosExtensions",
        "Enable keywords gated on z/OS extensions when cooking.",
    ),
    (
        "FixedPoint",
        "FixedPoint",
        "Enable keywords gated on fixed-point types when cooking.",
    ),
    (
        "DeferTS",
        "DeferTechnicalSpecification",
        "Enable the C `_Defer` technical specification keyword when cooking.",
    ),
    (
        "ParseUnknownAnytype",
        "ParseUnknownAnytype",
        "Cook `__unknown_anytype` as a keyword; this does not enable parsing.",
    ),
    (
        "IEEE128",
        "Ieee128",
        "Register `__ieee128` as an alternate spelling of `__float128` when cooking.",
    ),
];

fn invalid(path: &str, construct: &str) -> io::Error {
    io::Error::other(format!("{path}: unexpected {construct}"))
}

/// These two .def files contain macro invocations and macro boilerplate, but
/// no conditional data rows. Scan string literals before commas/parentheses.
fn declarations<'input>(
    input: &'input str,
    path: &str,
) -> io::Result<Vec<(&'input str, Vec<&'input str>)>> {
    let mut remaining = input;
    let mut rows = Vec::new();
    loop {
        remaining = remaining.trim_start();
        if remaining.is_empty() {
            return Ok(rows);
        }
        if remaining.starts_with("//") {
            remaining = remaining.split_once('\n').map_or("", |(_, rest)| rest);
            continue;
        }
        if remaining.starts_with("/*") {
            remaining = remaining
                .split_once("*/")
                .ok_or_else(|| invalid(path, remaining))?
                .1;
            continue;
        }
        if let Some(after_hash) = remaining.strip_prefix('#') {
            let (directive, rest) = after_hash.split_once('\n').unwrap_or((after_hash, ""));
            let mut words = directive.split_whitespace();
            let command = words.next();
            let operand = words
                .next()
                .unwrap_or_default()
                .split('(')
                .next()
                .unwrap_or_default();
            let known = match path {
                STANDARDS => matches!(
                    operand,
                    "LANGSTANDARD" | "LANGSTANDARD_ALIAS" | "LANGSTANDARD_ALIAS_DEPR"
                ),
                OPTIONS => matches!(operand, "LANGOPT" | "ENUM_LANGOPT" | "VALUE_LANGOPT"),
                _ => false,
            };
            match command {
                Some("endif" | "error") => {}
                Some("ifndef" | "define" | "undef") if known => {}
                _ => return Err(invalid(path, directive)),
            }
            remaining = rest;
            continue;
        }
        let (name, arguments) = remaining
            .split_once('(')
            .ok_or_else(|| invalid(path, remaining))?;
        let name = name.trim_end();
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte == b'_')
        {
            return Err(invalid(path, name));
        }
        let mut depth = 1;
        let mut quoted = false;
        let mut escaped = false;
        let mut start = 0;
        let mut end = None;
        let mut values = Vec::new();
        for (index, byte) in arguments.bytes().enumerate() {
            if quoted {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    quoted = false;
                }
                continue;
            }
            match byte {
                b'"' => quoted = true,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        values.push(arguments[start..index].trim());
                        end = Some(index + 1);
                        break;
                    }
                }
                b',' if depth == 1 => {
                    values.push(arguments[start..index].trim());
                    start = index + 1;
                }
                _ => {}
            }
        }
        remaining = &arguments[end.ok_or_else(|| invalid(path, remaining))?..];
        rows.push((name, values));
    }
}

fn bit(index: usize) -> io::Result<u32> {
    u32::try_from(index)
        .ok()
        .and_then(|index| 1u32.checked_shl(index))
        .ok_or_else(|| io::Error::other("language feature bit exceeds mask"))
}

fn variant(id: &str, lang: &str) -> Option<(&'static str, String)> {
    for (language, prefix, group, spelling) in [
        ("C", "gnu", "CStandard", "Gnu"),
        ("C", "c", "CStandard", "C"),
        ("CXX", "gnucxx", "CppStandard", "GnuCpp"),
        ("CXX", "cxx", "CppStandard", "Cpp"),
        ("OpenCL", "openclcpp", "OpenClCppStandard", "OpenClCpp"),
        ("OpenCL", "opencl", "OpenClStandard", "OpenCl"),
        ("HLSL", "hlsl", "HlslStandard", "Hlsl"),
    ] {
        if lang == language
            && let Some(suffix) = id.strip_prefix(prefix)
        {
            if suffix.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
                return Some((group, format!("{spelling}{suffix}")));
            }
            return None;
        }
    }
    None
}

fn quote(value: &str) -> bool {
    value.starts_with('"') && value.ends_with('"') && value.len() >= 2
}

fn standards(tables: &Tables) -> io::Result<()> {
    let source = tables.read(STANDARDS)?;
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut identifiers = BTreeSet::new();
    let mut spellings = BTreeSet::new();
    let mut variants = BTreeSet::new();
    for (name, values) in declarations(&source, STANDARDS)? {
        match (name, values.as_slice()) {
            ("LANGSTANDARD", [id, spelling, lang, description, flags, version])
                if quote(spelling)
                    && quote(description)
                    && identifiers.insert(*id)
                    && spellings.insert(*spelling)
                    && (*version == "std::nullopt" || version.parse::<u32>().is_ok()) =>
            {
                let (group, rust) = variant(id, lang).ok_or_else(|| invalid(STANDARDS, id))?;
                if !variants.insert((group, rust.clone())) {
                    return Err(invalid(STANDARDS, id));
                }
                let mut mask = 0;
                if *flags != "0" {
                    for flag in flags.split('|').map(str::trim) {
                        let index = STANDARD_FEATURES
                            .iter()
                            .position(|(cpp, _)| *cpp == flag)
                            .ok_or_else(|| invalid(STANDARDS, flag))?;
                        mask |= bit(index)?;
                    }
                }
                groups.entry(group).or_default().push((
                    rust,
                    mask,
                    spelling.trim_matches('"'),
                    description.trim_matches('"'),
                ));
            }
            ("LANGSTANDARD_ALIAS" | "LANGSTANDARD_ALIAS_DEPR", [id, spelling])
                if identifiers.contains(id) && quote(spelling) && spellings.insert(*spelling) => {}
            _ => {
                return Err(invalid(
                    STANDARDS,
                    &format!("{name}({})", values.join(", ")),
                ));
            }
        }
    }
    let mut output = Vec::new();
    emit_features(
        &mut output,
        "pub(crate)",
        "StandardFeature",
        STANDARD_FEATURES
            .iter()
            .enumerate()
            .filter_map(|(index, &(_, variant))| variant.map(|variant| (index, variant, None))),
    )?;
    for (group, variants) in groups {
        let family = match group {
            "CStandard" => "C",
            "CppStandard" => "C++",
            "OpenClStandard" => "OpenCL C",
            "OpenClCppStandard" => "C++ for OpenCL",
            "HlslStandard" => "HLSL",
            _ => return Err(invalid(STANDARDS, group)),
        };
        writeln!(
            output,
            "/// {family} standard modes for lexical analysis.\n\
             #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]\n\
             pub enum {group} {{\n\
             \x20   /// Use the default for the selected language.\n\
             \x20   #[default]\n\
             \x20   Unspecified,"
        )?;
        for (variant, _, spelling, description) in &variants {
            let documentation = format!("{description} (Clang mode `{spelling}`).");
            writeln!(output, "    #[doc = {documentation:?}]\n    {variant},")?;
        }
        writeln!(
            output,
            "}}\nimpl {group} {{\n    pub(super) const fn features(self, default: Self) -> u32 {{\n        match (self, default) {{"
        )?;
        for (variant, flags, _, _) in &variants {
            writeln!(
                output,
                "            (Self::{variant}, _) | (Self::Unspecified, Self::{variant}) => {flags},"
            )?;
        }
        writeln!(
            output,
            "            (Self::Unspecified, Self::Unspecified) => 0,\n        }}\n    }}\n}}"
        )?;
    }
    tables.write("lang_standards.rs", output)
}

fn emit_features<
    'name,
    Features: Iterator<Item = (usize, &'name str, Option<&'name str>)> + Clone,
>(
    output: &mut Vec<u8>,
    visibility: &str,
    name: &str,
    features: Features,
) -> io::Result<()> {
    writeln!(
        output,
        "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\n{visibility} enum {name} {{"
    )?;
    for (_, rust, documentation) in features.clone() {
        if let Some(documentation) = documentation {
            writeln!(output, "    #[doc = {documentation:?}]")?;
        }
        writeln!(output, "    {rust},")?;
    }
    writeln!(
        output,
        "}}\nimpl {name} {{\n    pub(super) const fn mask(self) -> u32 {{\n        match self {{"
    )?;
    for (index, rust, _) in features {
        writeln!(output, "            Self::{rust} => {},", bit(index)?)?;
    }
    writeln!(output, "        }}\n    }}\n}}")?;
    Ok(())
}

fn options(tables: &Tables) -> io::Result<()> {
    let source = tables
        .read(OPTIONS)?
        .replace("\\\r\n", " ")
        .replace("\\\n", " ");
    let mut defaults = BTreeMap::new();
    for (name, arguments) in declarations(&source, OPTIONS)? {
        let argument_list = match (name, arguments.as_slice()) {
            ("LANGOPT" | "VALUE_LANGOPT", [field, width, default, compatibility, description]) => {
                [field, width, default, compatibility, description]
            }
            ("ENUM_LANGOPT", [field, _, width, default, compatibility, description]) => {
                [field, width, default, compatibility, description]
            }
            _ => {
                return Err(invalid(
                    OPTIONS,
                    &format!("{name}({})", arguments.join(", ")),
                ));
            }
        };
        let [&field, &width, &default, &compatibility, &description] = argument_list;
        if width.parse::<u8>().is_err()
            || !matches!(compatibility, "Benign" | "Compatible" | "NotCompatible")
            || !quote(description)
            || defaults.insert(field, default).is_some()
        {
            return Err(invalid(
                OPTIONS,
                &format!("{name}({})", arguments.join(", ")),
            ));
        }
    }
    let mut flags = 0;
    for (index, &(cpp, _, _)) in OPTION_FEATURES.iter().enumerate() {
        match defaults.get(cpp).copied() {
            Some("0") => {}
            Some("1") => flags |= bit(index)?,
            _ => return Err(invalid(OPTIONS, cpp)),
        }
    }
    let version = defaults
        .get("MSCompatibilityVersion")
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or_else(|| invalid(OPTIONS, "MSCompatibilityVersion"))?;
    let mut output = Vec::new();
    writeln!(
        output,
        "/// A lexical option that can be overridden after selecting a language standard.\n///\n\
         /// Enable or disable it with [`LanguageOptions::set_feature`]. Options that affect\n\
         /// keyword registration take effect during cooking."
    )?;
    emit_features(
        &mut output,
        "pub",
        "LanguageFeature",
        OPTION_FEATURES
            .iter()
            .enumerate()
            .map(|(index, &(_, variant, documentation))| (index, variant, Some(documentation))),
    )?;
    writeln!(
        output,
        "const DEFAULT_FEATURES: u32 = {flags};\nconst DEFAULT_MICROSOFT_VERSION: u32 = {version};"
    )?;
    tables.write("language_features.rs", output)
}

pub(super) fn generate(tables: &Tables) -> io::Result<()> {
    standards(tables)?;
    options(tables)
}
