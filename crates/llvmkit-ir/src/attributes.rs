//! Attributes. Mirrors `llvm/include/llvm/IR/Attributes.{h,td}` and
//! `llvm/lib/IR/Attributes.cpp`.
//!
//! Phase B subset per the IR foundation plan: enum kind, integer attrs
//! (`align`, `dereferenceable`), range attrs, string attrs, type attrs.
//! The deeper attribute-set machinery (FoldingSet-keyed `AttributeSetNode`) is
//! deferred to a later revision.
//!
//! Type-state shape:
//!
//! - [`AttrKind`] - closed enum of every well-known LLVM attribute kind
//!   (drawn from `Attributes.td`). Exhaustive, like every public enum here:
//!   an LLVM bump that adds a kind is a breaking change that fails to compile
//!   in every un-updated `match` rather than slipping through a wildcard.
//! - [`Attribute`] - sum type of LLVM payload categories. The checked
//!   constructors reject mismatched kind/payload pairs. Direct construction
//!   of the public `Enum`, `Int` and `Type` variants bypasses those checks.
//! - [`ReturnAttributeFlag`] and [`ParameterAttributeFlag`] - payload-free
//!   kinds admitted for the indicated function attachment.
//! - [`AttributeSet`] / [`AttributeList`] - keyed by [`AttrIndex`]. The
//!   list maps function / return / per-parameter slots to attribute
//!   sets.

use crate::Branded;
use core::iter::FusedIterator;
use std::fmt;

use super::ApInt;
use super::capability::{Capability, ReadOnly};
use super::constant_range::ConstantRange;
use super::constant_range_list::ConstantRangeList;
use super::error::{IrError, IrResult};
use super::module::{ModuleBrand, ModuleId};
use super::r#type::{Type, TypeKind, TypeSlot, TypeSlotAccess};
use crate::support::known_fp_class::FpClassTest;

/// Whether an operation references memory, modifies memory, both, or neither.
/// Mirrors `llvm::ModRefInfo` in `llvm/include/llvm/Support/ModRef.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModRefInfo {
    NoModRef,
    Ref,
    Mod,
    ModRef,
}

impl ModRefInfo {
    const fn bits(self) -> u32 {
        match self {
            Self::NoModRef => 0,
            Self::Ref => 1,
            Self::Mod => 2,
            Self::ModRef => 3,
        }
    }

    const fn from_bits(bits: u32) -> Self {
        match bits {
            0 => Self::NoModRef,
            1 => Self::Ref,
            2 => Self::Mod,
            _ => Self::ModRef,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::NoModRef => "none",
            Self::Ref => "read",
            Self::Mod => "write",
            Self::ModRef => "readwrite",
        }
    }
}

impl core::ops::BitOr for ModRefInfo {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self::from_bits(self.bits() | rhs.bits())
    }
}

/// Memory location class used by the `memory(...)` function attribute.
/// Mirrors `llvm::IRMemLocation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemoryClass {
    ArgMem,
    InaccessibleMem,
    ErrnoMem,
    Other,
    TargetMem0,
    TargetMem1,
}

impl MemoryClass {
    const ALL: [Self; 6] = [
        Self::ArgMem,
        Self::InaccessibleMem,
        Self::ErrnoMem,
        Self::Other,
        Self::TargetMem0,
        Self::TargetMem1,
    ];

    const fn shift(self) -> u32 {
        match self {
            Self::ArgMem => 0,
            Self::InaccessibleMem => 2,
            Self::ErrnoMem => 4,
            Self::Other => 6,
            Self::TargetMem0 => 8,
            Self::TargetMem1 => 10,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::ArgMem => "argmem",
            Self::InaccessibleMem => "inaccessiblemem",
            Self::ErrnoMem => "errnomem",
            Self::Other => "other",
            Self::TargetMem0 => "target_mem0",
            Self::TargetMem1 => "target_mem1",
        }
    }
}

/// Encoded memory effects for `memory(...)`. Two bits are stored per
/// [`MemoryClass`], exactly matching `MemoryEffectsBase` in `ModRef.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MemoryEffects {
    data: u32,
}

impl MemoryEffects {
    const LOC_MASK: u32 = 3;

    pub const fn unknown() -> Self {
        Self::from_mod_ref(ModRefInfo::ModRef)
    }

    pub const fn none() -> Self {
        Self::from_mod_ref(ModRefInfo::NoModRef)
    }

    pub const fn read_only() -> Self {
        Self::from_mod_ref(ModRefInfo::Ref)
    }

    pub const fn write_only() -> Self {
        Self::from_mod_ref(ModRefInfo::Mod)
    }

    pub const fn arg_mem_only() -> Self {
        Self::none().with_mod_ref(MemoryClass::ArgMem, ModRefInfo::ModRef)
    }

    pub const fn inaccessible_mem_only() -> Self {
        Self::none().with_mod_ref(MemoryClass::InaccessibleMem, ModRefInfo::ModRef)
    }

    pub const fn inaccessible_or_arg_mem_only() -> Self {
        Self::none()
            .with_mod_ref(MemoryClass::ArgMem, ModRefInfo::ModRef)
            .with_mod_ref(MemoryClass::InaccessibleMem, ModRefInfo::ModRef)
    }

    /// Decode the canonical packed value emitted by intrinsic TableGen.
    pub(crate) const fn create_from_int_value(data: u32) -> Self {
        Self { data }
    }

    pub const fn to_int_value(self) -> u32 {
        self.data
    }

    /// The [`ModRefInfo`] recorded for `location`.
    ///
    /// Mirrors `MemoryEffectsBase::getModRef` (`ModRef.h`); the `get_` prefix
    /// is dropped per C-GETTER.
    pub const fn mod_ref(self, location: MemoryClass) -> ModRefInfo {
        ModRefInfo::from_bits((self.data >> location.shift()) & Self::LOC_MASK)
    }

    pub const fn with_mod_ref(self, location: MemoryClass, mod_ref: ModRefInfo) -> Self {
        let shift = location.shift();
        Self {
            data: (self.data & !(Self::LOC_MASK << shift)) | (mod_ref.bits() << shift),
        }
    }

    pub(crate) const fn from_mod_ref(mod_ref: ModRefInfo) -> Self {
        let bits = mod_ref.bits();
        Self {
            data: bits | (bits << 2) | (bits << 4) | (bits << 6) | (bits << 8) | (bits << 10),
        }
    }

    pub(crate) fn aggregate_mod_ref(self) -> ModRefInfo {
        let mut bits = 0;
        for location in MemoryClass::ALL {
            bits |= self.mod_ref(location).bits();
        }
        ModRefInfo::from_bits(bits)
    }

    /// Whether no memory of any class is read or written.
    ///
    /// Ports `MemoryEffectsBase::doesNotAccessMemory` (`ModRef.h`).
    pub fn does_not_access_memory(self) -> bool {
        self.aggregate_mod_ref() == ModRefInfo::NoModRef
    }

    /// Whether memory may be read but is never written.
    ///
    /// Ports `MemoryEffectsBase::onlyReadsMemory`. Note the upstream sense:
    /// "reads at most", so an operation that touches nothing answers true.
    pub fn only_reads_memory(self) -> bool {
        !matches!(
            self.aggregate_mod_ref(),
            ModRefInfo::Mod | ModRefInfo::ModRef
        )
    }

    /// Whether memory may be written but is never read.
    ///
    /// Ports `MemoryEffectsBase::onlyWritesMemory`, with the same "at most"
    /// sense as [`Self::only_reads_memory`].
    pub fn only_writes_memory(self) -> bool {
        !matches!(
            self.aggregate_mod_ref(),
            ModRefInfo::Ref | ModRefInfo::ModRef
        )
    }
}

/// Intersection. Mirrors `MemoryEffectsBase::operator&` (`ModRef.h`): a raw
/// bitwise AND of the packed per-location words, which is exact because each
/// location's two bits are independent.
impl core::ops::BitAnd for MemoryEffects {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self {
            data: self.data & rhs.data,
        }
    }
}

/// Mirrors `MemoryEffectsBase::operator&=`.
impl core::ops::BitAndAssign for MemoryEffects {
    fn bitand_assign(&mut self, rhs: Self) {
        self.data &= rhs.data;
    }
}

/// Union. Mirrors `MemoryEffectsBase::operator|` (`ModRef.h`): a raw bitwise OR
/// of the packed per-location words, exact for the same reason the AND is.
impl core::ops::BitOr for MemoryEffects {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self {
            data: self.data | rhs.data,
        }
    }
}

/// Mirrors `MemoryEffectsBase::operator|=`.
impl core::ops::BitOrAssign for MemoryEffects {
    fn bitor_assign(&mut self, rhs: Self) {
        self.data |= rhs.data;
    }
}

impl fmt::Display for MemoryEffects {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let effects = *self;
        let other = effects.mod_ref(MemoryClass::Other);
        let aggregate = effects.aggregate_mod_ref();
        let mut first = true;

        f.write_str("memory(")?;
        if other != ModRefInfo::NoModRef || aggregate == other {
            f.write_str(other.name())?;
            first = false;
        }

        for location in MemoryClass::ALL {
            let mod_ref = effects.mod_ref(location);
            if mod_ref == other || location == MemoryClass::Other {
                continue;
            }
            if !first {
                f.write_str(", ")?;
            }
            first = false;
            write!(f, "{}: {}", location.name(), mod_ref.name())?;
        }

        f.write_str(")")
    }
}

// --------------------------------------------------------------------------
// AttrKind
// --------------------------------------------------------------------------

/// Discriminator for attribute kinds. Mirrors the `def Foo : ...Attr<...>`
/// declarations in `Attributes.td`.
///
/// Exhaustive: adding an LLVM attribute kind is a breaking change, and should
/// be. A downstream `match` that dispatches on attribute kind wants to be told
/// when the vocabulary grows, not to route the newcomer into a wildcard.
///
/// **Variant order is load-bearing, and `Ord` exposes it.** It is
/// `Attribute::AttrKind`'s enum order — what `AttributeImpl::cmp` compares
/// with `getKindAsEnum() < AI.getKindAsEnum()`, and therefore the order
/// `AssemblyWriter` prints an attribute list in.
/// `utils/TableGen/Basic/Attributes.cpp` builds it by walking `EnumAttr`,
/// `TypeAttr`, `IntAttr`, `ConstantRangeAttr` and `ConstantRangeListAttr` in
/// that order — its own comment says "Emit attribute enums in the same order
/// llvm::Attribute::operator< expects" — and `getAllDerivedDefinitions` hands
/// each class back sorted by *def name*.
///
/// So the sort key is the `Attributes.td` **def name**, not the `.ll` keyword
/// and not the Rust spelling. `SExt` sorts before `SafeStack` because
/// `'E' < 'a'`. The variants whose Rust spelling differs from the def name are
/// `Sext`/`SExt`, `Zext`/`ZExt`, `SanitizeHwAddress`/`SanitizeHWAddress`,
/// `StrictFp`/`StrictFP`, `NoFpClass`/`NoFPClass`, `UwTable`/`UWTable` and
/// `VscaleRange`/`VScaleRange`; of those only `SExt` has a position that
/// depends on the casing.
/// `crates/llvmkit-asmparser/tests/attribute_td_drift.rs::a_function_attribute_list_prints_in_attributes_td_enum_order`
/// reads the order back out of the vendored `.td`, so a hand-placed variant
/// cannot drift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AttrKind {
    // ---- `EnumAttr` (flag) attributes ----
    AllocAlign,
    AllocatedPointer,
    AlwaysInline,
    Builtin,
    Cold,
    Convergent,
    CoroDestroyOnlyWhenComplete,
    CoroElideSafe,
    DeadOnReturn,
    DeadOnUnwind,
    DisableSanitizerInstrumentation,
    FnRetThunkExtern,
    Hot,
    HybridPatchable,
    ImmArg,
    InReg,
    InlineHint,
    JumpTable,
    MinSize,
    MustProgress,
    Naked,
    Nest,
    NoAlias,
    NoBuiltin,
    NoCallback,
    NoCfCheck,
    NoCreateUndefOrPoison,
    NoDivergenceSource,
    NoDuplicate,
    NoExt,
    NoFree,
    NoImplicitFloat,
    NoInline,
    NoMerge,
    NoProfile,
    NoRecurse,
    NoRedZone,
    NoReturn,
    NoSanitizeBounds,
    NoSanitizeCoverage,
    NoSync,
    NoUndef,
    NoUnwind,
    NonLazyBind,
    NonNull,
    NullPointerIsValid,
    OptForFuzzing,
    OptimizeForDebugging,
    OptimizeForSize,
    OptimizeNone,
    PresplitCoroutine,
    ReadNone,
    ReadOnly,
    Returned,
    ReturnsTwice,
    /// `SExt` upstream, which is why it sorts before `SafeStack`.
    Sext,
    SafeStack,
    SanitizeAddress,
    SanitizeAllocToken,
    SanitizeHwAddress,
    SanitizeMemTag,
    SanitizeMemory,
    SanitizeNumericalStability,
    SanitizeRealtime,
    SanitizeRealtimeBlocking,
    SanitizeThread,
    SanitizeType,
    ShadowCallStack,
    SkipProfile,
    Speculatable,
    SpeculativeLoadHardening,
    StackProtect,
    StackProtectReq,
    StackProtectStrong,
    StrictFp,
    SwiftAsync,
    SwiftError,
    SwiftSelf,
    WillReturn,
    Writable,
    WriteOnly,
    Zext,

    // ---- `TypeAttr` (type-valued) attributes ----
    ByRef,
    ByVal,
    ElementType,
    InAlloca,
    Preallocated,
    StructRet,

    // ---- `IntAttr` (integer-valued) attributes ----
    Alignment,
    AllocKind,
    AllocSize,
    Captures,
    Dereferenceable,
    DereferenceableOrNull,
    Memory,
    NoFpClass,
    StackAlignment,
    UwTable,
    VscaleRange,

    // ---- `ConstantRangeAttr` ----
    Range,

    // ---- `ConstantRangeListAttr` ----
    Initializes,
}

/// Where `Attributes.td` declares an attribute may be written. Mirrors the
/// `[FnAttr]` / `[ParamAttr]` / `[RetAttr]` list on each `def`, which upstream
/// generates into `AttributeProperty` and reads back through
/// `Attribute::canUseAsFnAttr` and its two siblings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AttributePositions {
    /// May be written on a function, or in an `attributes #N = { … }` group.
    pub function: bool,
    /// May be written on a parameter.
    pub parameter: bool,
    /// May be written on a return value.
    pub return_value: bool,
}

/// Kinds copied by `getParameterABIAttributes` in LLVM's Verifier.cpp, in upstream order.
pub(super) const PARAMETER_ABI_ATTR_KINDS: [AttrKind; 10] = [
    AttrKind::StructRet,
    AttrKind::ByVal,
    AttrKind::InAlloca,
    AttrKind::InReg,
    AttrKind::StackAlignment,
    AttrKind::SwiftSelf,
    AttrKind::SwiftAsync,
    AttrKind::SwiftError,
    AttrKind::Preallocated,
    AttrKind::ByRef,
];

impl AttrKind {
    /// The positions `Attributes.td` declares for this attribute.
    ///
    /// Extracted from the vendored `.td` and pinned against it by
    /// `attribute_td_drift.rs`, which is the second copy this table needs —
    /// a hand-written position that drifts is a *wrong diagnostic*, not a
    /// missing one.
    pub const fn positions(self) -> AttributePositions {
        const fn at(function: bool, parameter: bool, return_value: bool) -> AttributePositions {
            AttributePositions {
                function,
                parameter,
                return_value,
            }
        }
        match self {
            // `[FnAttr, ParamAttr, RetAttr]`
            Self::StackAlignment => at(true, true, true),

            // `[ParamAttr, RetAttr]`
            Self::Alignment
            | Self::Dereferenceable
            | Self::DereferenceableOrNull
            | Self::InReg
            | Self::NoAlias
            | Self::NoExt
            | Self::NoFpClass
            | Self::NoUndef
            | Self::NonNull
            | Self::Range
            | Self::Sext
            | Self::Zext => at(false, true, true),

            // `[FnAttr, ParamAttr]`
            Self::NoFree | Self::Preallocated => at(true, true, false),

            // `[ParamAttr]`
            Self::Captures
            | Self::AllocAlign
            | Self::AllocatedPointer
            | Self::ByRef
            | Self::ByVal
            | Self::DeadOnReturn
            | Self::DeadOnUnwind
            | Self::ElementType
            | Self::ImmArg
            | Self::InAlloca
            | Self::Initializes
            | Self::Nest
            | Self::ReadNone
            | Self::ReadOnly
            | Self::Returned
            | Self::StructRet
            | Self::SwiftAsync
            | Self::SwiftError
            | Self::SwiftSelf
            | Self::Writable
            | Self::WriteOnly => at(false, true, false),

            // `[FnAttr]` — everything else. This catch-all is a *default*, not
            // a forced arm: `AttrKind` is exhaustive, so every remaining
            // variant could be named. It stays because `[FnAttr]` genuinely is
            // the default position in `Attributes.td` and naming ~200 variants
            // to say so would obscure the three lists above it. What keeps it
            // from silently guessing wrong for a future variant is
            // `attribute_td_drift.rs`, which checks every position in this
            // table against the `.td`.
            _ => at(true, false, false),
        }
    }

    /// Mirrors `Attribute::canUseAsFnAttr`.
    #[must_use]
    pub const fn can_use_as_fn_attr(self) -> bool {
        self.positions().function
    }

    /// Mirrors `Attribute::canUseAsParamAttr`.
    #[must_use]
    pub const fn can_use_as_param_attr(self) -> bool {
        self.positions().parameter
    }

    /// Mirrors `Attribute::canUseAsRetAttr`.
    #[must_use]
    pub const fn can_use_as_ret_attr(self) -> bool {
        self.positions().return_value
    }

    /// Mnemonic spelling used in `.ll` syntax. Mirrors the `def` name in
    /// `Attributes.td` (lowercased / underscored where appropriate).
    pub const fn name(self) -> &'static str {
        match self {
            // Enum / flag
            Self::AlwaysInline => "alwaysinline",
            Self::AllocAlign => "allocalign",
            Self::AllocatedPointer => "allocptr",
            Self::Builtin => "builtin",
            Self::Cold => "cold",
            Self::Convergent => "convergent",
            Self::CoroDestroyOnlyWhenComplete => "coro_only_destroy_when_complete",
            Self::CoroElideSafe => "coro_elide_safe",
            Self::DeadOnReturn => "dead_on_return",
            Self::DeadOnUnwind => "dead_on_unwind",
            Self::DisableSanitizerInstrumentation => "disable_sanitizer_instrumentation",
            Self::FnRetThunkExtern => "fn_ret_thunk_extern",
            Self::Hot => "hot",
            Self::HybridPatchable => "hybrid_patchable",
            Self::ImmArg => "immarg",
            Self::InReg => "inreg",
            Self::InlineHint => "inlinehint",
            Self::JumpTable => "jumptable",
            Self::MinSize => "minsize",
            Self::MustProgress => "mustprogress",
            Self::Naked => "naked",
            Self::Nest => "nest",
            Self::NoAlias => "noalias",
            Self::NoBuiltin => "nobuiltin",
            Self::NoCallback => "nocallback",
            Self::NoCreateUndefOrPoison => "nocreateundeforpoison",
            Self::NoCfCheck => "nocf_check",
            Self::NoDivergenceSource => "nodivergencesource",
            Self::NoDuplicate => "noduplicate",
            Self::NoExt => "noext",
            Self::NoFree => "nofree",
            Self::NoImplicitFloat => "noimplicitfloat",
            Self::NoInline => "noinline",
            Self::NoMerge => "nomerge",
            Self::NoProfile => "noprofile",
            Self::NoRecurse => "norecurse",
            Self::NoRedZone => "noredzone",
            Self::NoReturn => "noreturn",
            Self::NoSanitizeBounds => "nosanitize_bounds",
            Self::NoSanitizeCoverage => "nosanitize_coverage",
            Self::NoSync => "nosync",
            Self::NoUndef => "noundef",
            Self::NoUnwind => "nounwind",
            Self::NonLazyBind => "nonlazybind",
            Self::NonNull => "nonnull",
            Self::NullPointerIsValid => "null_pointer_is_valid",
            Self::OptForFuzzing => "optforfuzzing",
            Self::OptimizeForDebugging => "optdebug",
            Self::OptimizeForSize => "optsize",
            Self::OptimizeNone => "optnone",
            Self::PresplitCoroutine => "presplitcoroutine",
            Self::ReadNone => "readnone",
            Self::ReadOnly => "readonly",
            Self::Returned => "returned",
            Self::ReturnsTwice => "returns_twice",
            Self::Sext => "signext",
            Self::SafeStack => "safestack",
            Self::SanitizeAddress => "sanitize_address",
            Self::SanitizeAllocToken => "sanitize_alloc_token",
            Self::SanitizeHwAddress => "sanitize_hwaddress",
            Self::SanitizeMemTag => "sanitize_memtag",
            Self::SanitizeMemory => "sanitize_memory",
            Self::SanitizeNumericalStability => "sanitize_numerical_stability",
            Self::SanitizeRealtime => "sanitize_realtime",
            Self::SanitizeRealtimeBlocking => "sanitize_realtime_blocking",
            Self::SanitizeThread => "sanitize_thread",
            Self::SanitizeType => "sanitize_type",
            Self::ShadowCallStack => "shadowcallstack",
            Self::SkipProfile => "skipprofile",
            Self::Speculatable => "speculatable",
            Self::SpeculativeLoadHardening => "speculative_load_hardening",
            Self::StackProtect => "ssp",
            Self::StackProtectReq => "sspreq",
            Self::StackProtectStrong => "sspstrong",
            Self::StrictFp => "strictfp",
            Self::SwiftAsync => "swiftasync",
            Self::SwiftError => "swifterror",
            Self::SwiftSelf => "swiftself",
            Self::WillReturn => "willreturn",
            Self::Writable => "writable",
            Self::WriteOnly => "writeonly",
            Self::Zext => "zeroext",
            // Integer
            Self::Alignment => "align",
            Self::AllocKind => "allockind",
            Self::Captures => "captures",
            Self::AllocSize => "allocsize",
            Self::Dereferenceable => "dereferenceable",
            Self::DereferenceableOrNull => "dereferenceable_or_null",
            Self::StackAlignment => "alignstack",
            Self::UwTable => "uwtable",
            Self::VscaleRange => "vscale_range",
            Self::Range => "range",
            Self::Memory => "memory",
            Self::NoFpClass => "nofpclass",
            Self::Initializes => "initializes",
            // Type
            Self::ByRef => "byref",
            Self::ByVal => "byval",
            Self::ElementType => "elementtype",
            Self::InAlloca => "inalloca",
            Self::Preallocated => "preallocated",
            Self::StructRet => "sret",
        }
    }

    /// `true` for kinds whose payload is a single `u64`.
    pub const fn is_int_kind(self) -> bool {
        matches!(
            self,
            Self::Alignment
                | Self::AllocKind
                | Self::AllocSize
                | Self::Dereferenceable
                | Self::DereferenceableOrNull
                | Self::StackAlignment
                | Self::UwTable
                | Self::VscaleRange
        )
    }

    /// `true` for kinds whose payload is a `Type<'ctx>`.
    pub const fn is_type_kind(self) -> bool {
        matches!(
            self,
            Self::ByRef
                | Self::ByVal
                | Self::ElementType
                | Self::InAlloca
                | Self::Preallocated
                | Self::StructRet
        )
    }

    /// `true` for kinds whose payload is an integer constant range.
    #[inline]
    pub const fn is_range_kind(self) -> bool {
        matches!(self, Self::Range)
    }

    /// `true` for the exact memory-effects payload attribute.
    #[inline]
    pub const fn is_memory_kind(self) -> bool {
        matches!(self, Self::Memory)
    }

    /// `true` for the floating-point class-mask payload attribute.
    #[inline]
    pub const fn is_fp_class_kind(self) -> bool {
        matches!(self, Self::NoFpClass)
    }

    /// `true` for kinds whose payload is a list of integer constant ranges.
    /// Mirrors `Attribute::isConstantRangeListAttrKind`.
    #[inline]
    pub const fn is_range_list_kind(self) -> bool {
        matches!(self, Self::Initializes)
    }

    /// `true` for plain enum / flag kinds (no payload).
    #[inline]
    pub const fn is_enum_kind(self) -> bool {
        !self.is_int_kind()
            && !self.is_type_kind()
            && !self.is_range_kind()
            && !self.is_memory_kind()
            && !self.is_fp_class_kind()
            && !self.is_range_list_kind()
            && !matches!(self, Self::Captures)
    }
}

impl fmt::Display for AttrKind {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Refusal when admitting a dynamically selected flag for a function
/// parameter or return value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AttributeFlagError {
    /// The kind requires a semantic payload.
    #[error("attribute {0} requires a payload")]
    RequiresPayload(AttrKind),
    /// The flag is unavailable at the selected attachment.
    #[error("attribute {kind} does not apply to function {attachment}")]
    WrongAttachment {
        kind: AttrKind,
        attachment: &'static str,
    },
}

macro_rules! value_attribute_flags {
    (
        $(#[$doc:meta])* $flag:ident, $legal_at_site:ident, $attachment:literal,
        [$($constant:ident => $kind:ident),+ $(,)?]
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $flag(AttrKind);

        impl $flag {
            $(
                #[doc = concat!("The [`AttrKind::", stringify!($kind), "`] flag.")]
                pub const $constant: Self = Self(AttrKind::$kind);
            )+

            /// The underlying LLVM attribute kind.
            #[inline]
            pub const fn kind(self) -> AttrKind {
                self.0
            }
        }

        // The names for statically selected flags must agree with the
        // existing LLVM payload and position tables.
        const _: () = {
            $(
                assert!(AttrKind::$kind.is_enum_kind());
                assert!(AttrKind::$kind.$legal_at_site());
            )+
        };

        impl TryFrom<AttrKind> for $flag {
            type Error = AttributeFlagError;

            fn try_from(kind: AttrKind) -> Result<Self, Self::Error> {
                if !kind.is_enum_kind() {
                    return Err(AttributeFlagError::RequiresPayload(kind));
                }
                if !kind.$legal_at_site() {
                    return Err(AttributeFlagError::WrongAttachment {
                        kind,
                        attachment: $attachment,
                    });
                }
                Ok(Self(kind))
            }
        }
    };
}

value_attribute_flags!(
    /// Payload-free attribute allowed on a function's return slot.
    ///
    /// This establishes the attachment category. Type-specific conditions
    /// and whether the function fulfills the attribute's promise are separate.
    ReturnAttributeFlag, can_use_as_ret_attr, "return values",
    [
        IN_REG => InReg,
        NO_ALIAS => NoAlias,
        NO_EXT => NoExt,
        NO_UNDEF => NoUndef,
        NON_NULL => NonNull,
        SIGN_EXT => Sext,
        ZERO_EXT => Zext,
    ]
);

value_attribute_flags!(
    /// Payload-free attribute allowed on a function parameter.
    ///
    /// This establishes the attachment category. Parameter identity,
    /// type-specific conditions, and fulfillment of the promise are separate.
    ParameterAttributeFlag, can_use_as_param_attr, "parameters",
    [
        ALLOC_ALIGN => AllocAlign,
        ALLOCATED_POINTER => AllocatedPointer,
        DEAD_ON_RETURN => DeadOnReturn,
        DEAD_ON_UNWIND => DeadOnUnwind,
        IMM_ARG => ImmArg,
        IN_REG => InReg,
        NEST => Nest,
        NO_ALIAS => NoAlias,
        NO_EXT => NoExt,
        NO_FREE => NoFree,
        NO_UNDEF => NoUndef,
        NON_NULL => NonNull,
        READ_NONE => ReadNone,
        READ_ONLY => ReadOnly,
        RETURNED => Returned,
        SIGN_EXT => Sext,
        SWIFT_ASYNC => SwiftAsync,
        SWIFT_ERROR => SwiftError,
        SWIFT_SELF => SwiftSelf,
        WRITABLE => Writable,
        WRITE_ONLY => WriteOnly,
        ZERO_EXT => Zext,
    ]
);

// --------------------------------------------------------------------------
// StrBoolAttrKind
// --------------------------------------------------------------------------

/// The string attributes `Attributes.td` declares as `StrBoolAttr`: string
/// attributes whose value is a boolean spelled `"true"` / `"false"`.
///
/// This is a *reader* layer. Construction stays `Attribute::String { key,
/// value }` — the string-attribute namespace is genuinely open (target
/// dependent keys like `"target-features"` live alongside these), so only
/// reading gains the typed spelling:
/// [`FunctionValue::str_bool_attribute`](crate::function::FunctionValue::str_bool_attribute).
/// Variants follow the `.td`'s declaration order. The two `ComplexStrAttr`
/// declarations (`"denormal-fp-math"`, `"denormal-fp-math-f32"`) are not
/// here — they are already typed via [`DenormalMode`](crate::DenormalMode)
/// readers.
///
/// Exhaustive: a future upstream addition is a breaking change that every
/// un-updated `match` reports at compile time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrBoolAttrKind {
    /// `"marked_for_windows_hot_patching"` (`MarkedForWindowsSecureHotPatching`).
    MarkedForWindowsHotPatching,
    /// `"allow_direct_access_in_hot_patch_function"`.
    AllowDirectAccessInHotPatchFunction,
    /// `"less-precise-fpmad"`.
    LessPreciseFpmad,
    /// `"no-infs-fp-math"`.
    NoInfsFpMath,
    /// `"no-nans-fp-math"`.
    NoNansFpMath,
    /// `"no-signed-zeros-fp-math"`.
    NoSignedZerosFpMath,
    /// `"no-jump-tables"`.
    NoJumpTables,
    /// `"no-inline-line-tables"`.
    NoInlineLineTables,
    /// `"profile-sample-accurate"`.
    ProfileSampleAccurate,
    /// `"use-sample-profile"`.
    UseSampleProfile,
    /// `"loader-replaceable"`.
    LoaderReplaceable,
}

impl StrBoolAttrKind {
    /// The attribute key exactly as `Attributes.td` spells it.
    pub const fn key(self) -> &'static str {
        match self {
            Self::MarkedForWindowsHotPatching => "marked_for_windows_hot_patching",
            Self::AllowDirectAccessInHotPatchFunction => {
                "allow_direct_access_in_hot_patch_function"
            }
            Self::LessPreciseFpmad => "less-precise-fpmad",
            Self::NoInfsFpMath => "no-infs-fp-math",
            Self::NoNansFpMath => "no-nans-fp-math",
            Self::NoSignedZerosFpMath => "no-signed-zeros-fp-math",
            Self::NoJumpTables => "no-jump-tables",
            Self::NoInlineLineTables => "no-inline-line-tables",
            Self::ProfileSampleAccurate => "profile-sample-accurate",
            Self::UseSampleProfile => "use-sample-profile",
            Self::LoaderReplaceable => "loader-replaceable",
        }
    }

    /// The kind whose [`key`](Self::key) is `key`, or `None` when `key` is
    /// not a `StrBoolAttr` declaration.
    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "marked_for_windows_hot_patching" => Self::MarkedForWindowsHotPatching,
            "allow_direct_access_in_hot_patch_function" => {
                Self::AllowDirectAccessInHotPatchFunction
            }
            "less-precise-fpmad" => Self::LessPreciseFpmad,
            "no-infs-fp-math" => Self::NoInfsFpMath,
            "no-nans-fp-math" => Self::NoNansFpMath,
            "no-signed-zeros-fp-math" => Self::NoSignedZerosFpMath,
            "no-jump-tables" => Self::NoJumpTables,
            "no-inline-line-tables" => Self::NoInlineLineTables,
            "profile-sample-accurate" => Self::ProfileSampleAccurate,
            "use-sample-profile" => Self::UseSampleProfile,
            "loader-replaceable" => Self::LoaderReplaceable,
            _ => return None,
        })
    }
}

// --------------------------------------------------------------------------
// Attribute
// --------------------------------------------------------------------------

/// A single attribute.
///
/// One variant per payload category. Constructors at module level
/// (`Attribute::int`, `Attribute::type_attr`, etc.) refuse mismatched
/// kinds at runtime; in practice consumers should use the convenience
/// builders instead of constructing variants directly.
#[derive(Branded)]
#[branded(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Attribute<'ctx, B: ModuleBrand> {
    /// Flag-only attribute (`AlwaysInline`, `NoReturn`, ...).
    Enum(AttrKind),
    /// Integer-valued attribute (`align(8)`, `dereferenceable(N)`, ...).
    Int(AttrKind, u64),
    /// Type-valued attribute (`byval(T)`, `sret(T)`, ...). An attribute is a
    /// record, so the type it holds is `ReadOnly` whatever capability it was
    /// built from (D1, D8).
    Type(AttrKind, Type<'ctx, B, ReadOnly>),
    /// Integer constant-range attribute (`range(i32 0, 8)`).
    Range {
        ty: Type<'ctx, B, ReadOnly>,
        lower: ApInt,
        upper: ApInt,
    },
    /// Exact function memory effects (`memory(read)`, `memory(argmem: read)`).
    Memory(MemoryEffects),
    /// Floating-point classes the value is guaranteed not to be
    /// (`nofpclass(nan inf)`). Mirrors `Attribute::getWithNoFPClass`.
    ///
    /// Upstream stores the mask as a plain integer payload and special-cases
    /// its printing; here the payload is the [`FpClassTest`] it means, which
    /// is the same shape [`Attribute::Memory`] already uses for
    /// [`MemoryEffects`].
    NoFpClass(FpClassTest),
    /// `allocsize(N)` / `allocsize(N, M)` — which parameters give the
    /// allocation's element size and, optionally, its element count.
    ///
    /// Upstream packs both into one `uint64_t` and reserves `-1` in the low
    /// half to mean "absent" (`packAllocSizeArgs`). That reservation is a
    /// storage trick, not semantics, so the absent case is an `Option` here
    /// (design law 3) and the packing is not reproduced.
    AllocSize {
        /// Parameter index giving the size of one element.
        element_size: u32,
        /// Parameter index giving the number of elements, if the attribute
        /// names one.
        element_count: Option<u32>,
    },
    /// `vscale_range(min)` / `vscale_range(min, max)` — bounds on `vscale`.
    ///
    /// Upstream reserves `0` in the packed max to mean "unbounded", and
    /// `parseVScaleRangeArguments` defaults a missing max to *min*, not to
    /// unbounded — the two are different states and only the `Option` keeps
    /// them apart.
    VScaleRange {
        /// Smallest `vscale` the function supports.
        min: u32,
        /// Largest `vscale`, or `None` for unbounded.
        max: Option<u32>,
    },
    /// `allockind("alloc,zeroed")` — what an allocator function does.
    AllocKind(AllocFnKind),
    /// `captures(address, ret: provenance)` — which components of a pointer
    /// parameter a call may capture.
    Captures(CaptureInfo),
    /// `initializes((-4, 0), (4, 8))` — the byte ranges, relative to the
    /// pointer argument, that the callee writes before any read of them.
    ///
    /// The payload is the checked [`ConstantRangeList`], not a bare `Vec`, so
    /// an unordered or overlapping list cannot reach the variant.
    Initializes(ConstantRangeList),
    /// Free-form key=value string attribute. Used for target-dependent
    /// attributes (`"target-features"`, `"frame-pointer"`, ...).
    String { key: String, value: String },
}

/// Which components of a pointer a call may capture. Mirrors
/// `enum class CaptureComponents` in `llvm/include/llvm/Support/ModRef.h`.
///
/// This is a **lattice, not four independent flags**: `ADDRESS` literally
/// contains `ADDRESS_IS_NULL`'s bit, and `PROVENANCE` contains
/// `READ_PROVENANCE`'s. Spelling it as a masked newtype rather than four
/// bools is what makes the invariant-violating states unrepresentable —
/// "captures the address but not whether it is null" cannot be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CaptureComponents(u8);

impl CaptureComponents {
    /// Captures nothing.
    pub const NONE: Self = Self(0);
    /// Captures only whether the address is null.
    pub const ADDRESS_IS_NULL: Self = Self(1 << 0);
    /// Captures the address — which subsumes capturing its nullness.
    pub const ADDRESS: Self = Self((1 << 1) | 1);
    /// Captures provenance for reads only.
    pub const READ_PROVENANCE: Self = Self(1 << 2);
    /// Captures full provenance — which subsumes read provenance.
    pub const PROVENANCE: Self = Self((1 << 3) | (1 << 2));
    /// Captures everything.
    pub const ALL: Self = Self(0b1111);

    /// Mirrors `capturesNothing`.
    #[must_use]
    pub const fn captures_nothing(self) -> bool {
        self.0 == 0
    }
    /// Mirrors `capturesAnything`.
    #[must_use]
    pub const fn captures_anything(self) -> bool {
        self.0 != 0
    }
    /// Mirrors `capturesAddressIsNullOnly`.
    #[must_use]
    pub const fn captures_address_is_null_only(self) -> bool {
        self.0 & Self::ADDRESS.0 == Self::ADDRESS_IS_NULL.0
    }
    /// Mirrors `capturesAddress`.
    #[must_use]
    pub const fn captures_address(self) -> bool {
        self.0 & Self::ADDRESS.0 != 0
    }
    /// Mirrors `capturesReadProvenanceOnly`.
    #[must_use]
    pub const fn captures_read_provenance_only(self) -> bool {
        self.0 & Self::PROVENANCE.0 == Self::READ_PROVENANCE.0
    }
    /// Mirrors `capturesFullProvenance`.
    #[must_use]
    pub const fn captures_full_provenance(self) -> bool {
        self.0 & Self::PROVENANCE.0 == Self::PROVENANCE.0
    }
    /// Mirrors `capturesAnyProvenance`.
    #[must_use]
    pub const fn captures_any_provenance(self) -> bool {
        self.0 & Self::PROVENANCE.0 != 0
    }
    /// Mirrors `capturesAll`.
    #[must_use]
    pub const fn captures_all(self) -> bool {
        self.0 == Self::ALL.0
    }

    /// The component one `captures` word names.
    #[must_use]
    pub fn from_keyword(word: &str) -> Option<Self> {
        match word {
            "none" => Some(Self::NONE),
            "address_is_null" => Some(Self::ADDRESS_IS_NULL),
            "address" => Some(Self::ADDRESS),
            "read_provenance" => Some(Self::READ_PROVENANCE),
            "provenance" => Some(Self::PROVENANCE),
            _ => None,
        }
    }
}

impl core::ops::BitOr for CaptureComponents {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl core::ops::BitAnd for CaptureComponents {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl core::ops::BitOrAssign for CaptureComponents {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl fmt::Display for CaptureComponents {
    /// Mirrors `operator<<(raw_ostream &, CaptureComponents)`.
    ///
    /// The two provenance tests are **not** `else if` in upstream, and the
    /// separator is `", "`. A value of `0b1000` — reachable only from a raw
    /// integer payload, never from the parser — prints as the empty string,
    /// because `capturesNothing` is false but neither provenance predicate
    /// fires. That is upstream's behaviour and is left alone.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.captures_nothing() {
            return f.write_str("none");
        }
        let mut first = true;
        let mut sep = |f: &mut fmt::Formatter<'_>| -> fmt::Result {
            if !first {
                f.write_str(", ")?;
            }
            first = false;
            Ok(())
        };
        if self.captures_address_is_null_only() {
            sep(f)?;
            f.write_str("address_is_null")?;
        } else if self.captures_address() {
            sep(f)?;
            f.write_str("address")?;
        }
        if self.captures_read_provenance_only() {
            sep(f)?;
            f.write_str("read_provenance")?;
        }
        if self.captures_full_provenance() {
            sep(f)?;
            f.write_str("provenance")?;
        }
        Ok(())
    }
}

/// What a call captures, split into the return value and everything else.
/// Mirrors `class CaptureInfo` in `llvm/include/llvm/Support/ModRef.h`.
///
/// Named fields rather than upstream's positional `(Other, Ret)` constructor,
/// which is easy to transpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CaptureInfo {
    /// What is captured other than through the return value.
    pub other: CaptureComponents,
    /// What is captured through the return value.
    pub ret: CaptureComponents,
}

impl CaptureInfo {
    /// Captures nothing at all. Mirrors `CaptureInfo::none`.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            other: CaptureComponents::NONE,
            ret: CaptureComponents::NONE,
        }
    }

    /// Captures everything. Mirrors `CaptureInfo::all`.
    #[must_use]
    pub const fn all() -> Self {
        Self {
            other: CaptureComponents::ALL,
            ret: CaptureComponents::ALL,
        }
    }

    /// Captures only through the return value. Mirrors `CaptureInfo::retOnly`.
    #[must_use]
    pub const fn ret_only(ret: CaptureComponents) -> Self {
        Self {
            other: CaptureComponents::NONE,
            ret,
        }
    }

    /// Everything captured either way. Upstream spells this as an *implicit*
    /// conversion to `CaptureComponents`; here it is explicit.
    #[must_use]
    pub fn union_components(self) -> CaptureComponents {
        self.other | self.ret
    }

    /// The attribute payload encoding. Mirrors `CaptureInfo::toIntValue`.
    #[must_use]
    pub const fn to_int_value(self) -> u64 {
        ((self.other.0 as u64) << 4) | (self.ret.0 as u64)
    }

    /// Mirrors `CaptureInfo::createFromIntValue`.
    #[must_use]
    pub const fn from_int_value(value: u64) -> Self {
        Self {
            other: CaptureComponents(((value >> 4) & 0xf) as u8),
            ret: CaptureComponents((value & 0xf) as u8),
        }
    }
}

impl fmt::Display for CaptureInfo {
    /// Mirrors `operator<<(raw_ostream &, CaptureInfo)`, which is also what
    /// `Attribute::getAsString` emits for this attribute — the `captures`
    /// keyword and its parens come from here, not from the attribute-name
    /// table.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("captures(")?;
        let mut first = true;
        if self.other.captures_anything() || self.other == self.ret {
            write!(f, "{}", self.other)?;
            first = false;
        }
        if self.other != self.ret {
            if !first {
                f.write_str(", ")?;
            }
            write!(f, "ret: {}", self.ret)?;
        }
        f.write_str(")")
    }
}

/// What an allocator function does, as `allockind("…")` spells it. Mirrors
/// `enum class AllocFnKind` in `llvm/include/llvm/IR/Attributes.h`, which is
/// a bitmask: a function may be several of these at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct AllocFnKind(u8);

impl AllocFnKind {
    /// No kind named. Upstream's `Unknown`, and the value
    /// `LLParser::parseAllocKind` rejects an empty list for.
    pub const UNKNOWN: Self = Self(0);
    /// Returns a new allocation.
    pub const ALLOC: Self = Self(1 << 0);
    /// Resizes the `allocptr` argument.
    pub const REALLOC: Self = Self(1 << 1);
    /// Frees the `allocptr` argument.
    pub const FREE: Self = Self(1 << 2);
    /// Returns uninitialized memory.
    pub const UNINITIALIZED: Self = Self(1 << 3);
    /// Returns zeroed memory.
    pub const ZEROED: Self = Self(1 << 4);
    /// Aligns allocations per the `allocalign` argument.
    pub const ALIGNED: Self = Self(1 << 5);

    /// The `.ll` spelling of each kind, in the order
    /// `Attribute::getAsString` emits them — which is the declaration order,
    /// not the order they were written in the source.
    const NAMED: &'static [(Self, &'static str)] = &[
        (Self::ALLOC, "alloc"),
        (Self::REALLOC, "realloc"),
        (Self::FREE, "free"),
        (Self::UNINITIALIZED, "uninitialized"),
        (Self::ZEROED, "zeroed"),
        (Self::ALIGNED, "aligned"),
    ];

    /// The kind one `allockind` word names, or `None` if it names none.
    #[must_use]
    pub fn from_keyword(word: &str) -> Option<Self> {
        Self::NAMED
            .iter()
            .find(|(_, name)| *name == word)
            .map(|(kind, _)| *kind)
    }

    /// Whether every kind in `other` is set here.
    #[must_use]
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no kind is named — upstream's `== AllocFnKind::Unknown`.
    #[must_use]
    pub fn is_unknown(self) -> bool {
        self.0 == 0
    }

    /// The kinds set here, in `getAsString` order.
    pub fn keywords(self) -> impl Iterator<Item = &'static str> {
        Self::NAMED
            .iter()
            .filter(move |(kind, _)| self.contains(*kind))
            .map(|(_, name)| *name)
    }
}

impl core::ops::BitOr for AllocFnKind {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl core::ops::BitOrAssign for AllocFnKind {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl fmt::Display for AllocFnKind {
    /// The quoted, comma-joined body of `allockind("…")`, matching
    /// `Attribute::getAsString`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for name in self.keywords() {
            if !first {
                f.write_str(",")?;
            }
            first = false;
            f.write_str(name)?;
        }
        Ok(())
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> Attribute<'ctx, B> {
    /// Admission for a single attribute attached directly to a function.
    pub(crate) fn require_owner(&self, owner: ModuleId) -> IrResult<()> {
        if let Self::Type(_, ty) | Self::Range { ty, .. } = self {
            ty.slot_in(owner)?;
        }
        Ok(())
    }

    /// Construct an enum-flavored attribute.
    /// Returns `None` if `kind` expects a payload.
    pub fn enum_attr(kind: AttrKind) -> Option<Self> {
        if kind.is_enum_kind() {
            Some(Self::Enum(kind))
        } else {
            None
        }
    }

    /// Construct an integer-valued attribute.
    /// Returns `None` if `kind` is not an integer-flavored kind.
    pub fn int(kind: AttrKind, value: u64) -> Option<Self> {
        if kind.is_int_kind() {
            Some(Self::Int(kind, value))
        } else {
            None
        }
    }

    /// Construct a memory-effects attribute.
    pub fn memory(effects: MemoryEffects) -> Self {
        Self::Memory(effects)
    }

    /// Construct a type-valued attribute. Returns `None` if `kind` is
    /// not a type-flavored kind.
    pub fn type_attr<C: Capability>(kind: AttrKind, ty: Type<'ctx, B, C>) -> Option<Self> {
        if kind.is_type_kind() {
            Some(Self::Type(kind, ty.read_only()))
        } else {
            None
        }
    }

    /// Construct an integer range attribute. Returns `None` when `ty` is not an
    /// integer type, when the bounds have the wrong bit width, or when the
    /// range spells an empty set other than LLVM's canonical full-set form
    /// `range(T 0, 0)`.
    pub fn range<C: Capability>(ty: Type<'ctx, B, C>, lower: ApInt, upper: ApInt) -> Option<Self> {
        let TypeKind::Integer { bits } = ty.kind() else {
            return None;
        };
        if lower.bit_width() != bits || upper.bit_width() != bits {
            return None;
        }
        if lower.eq_ap_int(&upper) && !lower.is_zero() {
            return None;
        }
        Some(Self::Range {
            ty: ty.read_only(),
            lower,
            upper,
        })
    }

    /// Construct an `initializes` attribute. Returns `None` when the ranges
    /// are unordered or overlapping — the condition
    /// `ConstantRangeList::getConstantRangeList` reports as `std::nullopt` and
    /// `LLParser::parseInitializesAttr` renders as
    /// `Invalid (unordered or overlapping) range list`.
    pub fn initializes(ranges: Vec<ConstantRange>) -> Option<Self> {
        ConstantRangeList::new(ranges).map(Self::Initializes)
    }

    /// Construct a string key=value attribute. Always valid.
    pub fn string<Key, ValueText>(key: Key, value: ValueText) -> Self
    where
        Key: Into<String>,
        ValueText: Into<String>,
    {
        Self::String {
            key: key.into(),
            value: value.into(),
        }
    }

    /// `true` for string-flavored attributes.
    #[inline]
    pub fn is_string(&self) -> bool {
        matches!(self, Self::String { .. })
    }

    /// Enum kind, or `None` for string attributes.
    pub fn kind(&self) -> Option<AttrKind> {
        match self {
            Self::Enum(k) | Self::Int(k, _) | Self::Type(k, _) => Some(*k),
            Self::Range { .. } => Some(AttrKind::Range),
            Self::Memory(_) => Some(AttrKind::Memory),
            Self::NoFpClass(_) => Some(AttrKind::NoFpClass),
            Self::AllocSize { .. } => Some(AttrKind::AllocSize),
            Self::VScaleRange { .. } => Some(AttrKind::VscaleRange),
            Self::AllocKind(_) => Some(AttrKind::AllocKind),
            Self::Captures(_) => Some(AttrKind::Captures),
            Self::Initializes(_) => Some(AttrKind::Initializes),
            Self::String { .. } => None,
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> fmt::Display for Attribute<'ctx, B> {
    /// Render in `.ll` syntax (`alwaysinline`, `align(8)`, `byval(i32)`,
    /// `"key"="value"`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Enum(k) => f.write_str(k.name()),
            Self::Int(AttrKind::Alignment, v) => write!(f, "align {v}"),
            Self::Int(AttrKind::UwTable, 2) => f.write_str("uwtable"),
            Self::Int(AttrKind::UwTable, 1) => f.write_str("uwtable(sync)"),
            Self::Int(k, v) => write!(f, "{}({v})", k.name()),
            Self::Type(k, t) => write!(f, "{}({t})", k.name()),
            Self::Range { ty, lower, upper } => write!(
                f,
                "range({ty} {}, {})",
                lower.to_string_radix(10, crate::Signedness::Signed),
                upper.to_string_radix(10, crate::Signedness::Signed)
            ),
            Self::AllocSize {
                element_size,
                element_count: Some(count),
            } => write!(f, "allocsize({element_size},{count})"),
            Self::AllocSize {
                element_size,
                element_count: None,
            } => write!(f, "allocsize({element_size})"),
            Self::VScaleRange { min, max } => {
                write!(f, "vscale_range({min},{})", max.unwrap_or(0))
            }
            Self::AllocKind(kind) => write!(f, "allockind(\"{kind}\")"),
            Self::Captures(info) => write!(f, "{info}"),
            Self::Initializes(ranges) => write!(f, "initializes({ranges})"),
            Self::Memory(effects) => write!(f, "{effects}"),
            Self::NoFpClass(mask) => write!(f, "nofpclass({})", FpClassMaskNames(*mask)),
            Self::String { key, value } if value.is_empty() => write!(f, "\"{key}\""),
            Self::String { key, value } => write!(f, "\"{key}\"=\"{value}\""),
        }
    }
}

/// The class names `nofpclass`'s mask prints as, in the order upstream
/// consumes them.
///
/// Ports `NoFPClassName` (`llvm/lib/Support/FloatingPointMode.cpp`), whose own
/// comment gives the rule: "Every bitfield has a unique name and one or more
/// aliasing names that cover multiple bits. Names should be listed in order of
/// preference, with higher popcounts listed first. Bits are consumed as
/// printed."
///
/// **This is deliberately not the parser's keyword order.** `keywordToFPClassTest`
/// lists `norm` before `sub` before `zero`; printing goes `zero`, `sub`, `norm`.
/// Printing in parse order would emit a mask that re-parses to the same value
/// but does not match `clang`'s bytes, which the round-trip tests would catch
/// and a parse-only test would not.
const NO_FP_CLASS_NAMES: &[(FpClassTest, &str)] = &[
    (FpClassTest::ALL, "all"),
    (FpClassTest::NAN, "nan"),
    (FpClassTest::SIGNALING_NAN, "snan"),
    (FpClassTest::QUIET_NAN, "qnan"),
    (FpClassTest::INFINITY, "inf"),
    (FpClassTest::NEGATIVE_INFINITY, "ninf"),
    (FpClassTest::POSITIVE_INFINITY, "pinf"),
    (FpClassTest::ZERO, "zero"),
    (FpClassTest::NEGATIVE_ZERO, "nzero"),
    (FpClassTest::POSITIVE_ZERO, "pzero"),
    (FpClassTest::SUBNORMAL, "sub"),
    (FpClassTest::NEGATIVE_SUBNORMAL, "nsub"),
    (FpClassTest::POSITIVE_SUBNORMAL, "psub"),
    (FpClassTest::NORMAL, "norm"),
    (FpClassTest::NEGATIVE_NORMAL, "nnorm"),
    (FpClassTest::POSITIVE_NORMAL, "pnorm"),
];

/// Renders a `nofpclass` mask as its space-separated class names.
///
/// Ports `operator<<(raw_ostream &, FPClassTest)`. An empty mask prints as
/// `none`, which upstream also accepts back.
struct FpClassMaskNames(FpClassTest);

impl fmt::Display for FpClassMaskNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut remaining = self.0;
        if remaining.is_none() {
            return f.write_str("none");
        }
        let mut first = true;
        for (bits, name) in NO_FP_CLASS_NAMES {
            if !remaining.contains(*bits) {
                continue;
            }
            if !first {
                f.write_str(" ")?;
            }
            f.write_str(name)?;
            first = false;
            // Clear the bits so no aliasing name prints them again.
            remaining = remaining.difference(*bits);
        }
        debug_assert!(
            remaining.is_none(),
            "every nofpclass bit has a name in NO_FP_CLASS_NAMES"
        );
        Ok(())
    }
}

// --------------------------------------------------------------------------
// AttrIndex
// --------------------------------------------------------------------------

/// Index into an [`AttributeList`]. Mirrors `AttributeList::AttrIndex`
/// (`Attributes.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AttrIndex {
    /// Attributes that apply to the function as a whole.
    Function,
    /// Attributes that apply to the return value.
    Return,
    /// Attributes that apply to a single parameter (0-based).
    Param(u32),
}

impl AttrIndex {
    pub const FIRST_ARG_INDEX: u32 = 0;
}

// --------------------------------------------------------------------------
// AttributeSet
// --------------------------------------------------------------------------

/// A collection of attributes that all apply to the same index. Mirrors
/// `AttributeSet` (`Attributes.h`); the storage shape here is a flat
/// `Vec` rather than the upstream `FoldingSet`-uniqued node, which is
/// fine for the foundation.
#[derive(Branded)]
#[branded(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub struct AttributeSet<'ctx, B: ModuleBrand> {
    attrs: Vec<Attribute<'ctx, B>>,
}

impl<'ctx, B: ModuleBrand + 'ctx> AttributeSet<'ctx, B> {
    pub fn new() -> Self {
        Self { attrs: Vec::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.attrs.is_empty()
    }

    pub fn len(&self) -> usize {
        self.attrs.len()
    }

    pub fn iter(
        &self,
    ) -> impl ExactSizeIterator<Item = &Attribute<'ctx, B>> + DoubleEndedIterator + FusedIterator
    {
        self.attrs.iter()
    }

    /// Add `attr` if not already present (by `==`). No-op otherwise.
    pub fn add(&mut self, attr: Attribute<'ctx, B>) {
        if !self.attrs.contains(&attr) {
            self.attrs.push(attr);
        }
    }

    /// Remove every attribute matching the given enum/int/type kind.
    /// String attributes are unaffected.
    pub fn remove_kind(&mut self, kind: AttrKind) {
        self.attrs.retain(|a| a.kind() != Some(kind));
    }

    /// Remove every string attribute matching `key`.
    pub fn remove_string(&mut self, key: &str) {
        self.attrs.retain(|a| match a {
            Attribute::String { key: k, .. } => k != key,
            _ => true,
        });
    }

    /// `true` if any attribute in the set matches `kind`.
    pub fn has_kind(&self, kind: AttrKind) -> bool {
        self.attrs.iter().any(|a| a.kind() == Some(kind))
    }

    /// Look up the integer payload for an integer-flavored kind.
    pub fn int_value(&self, kind: AttrKind) -> Option<u64> {
        self.attrs.iter().find_map(|a| match a {
            Attribute::Int(k, v) if *k == kind => Some(*v),
            _ => None,
        })
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> FromIterator<Attribute<'ctx, B>> for AttributeSet<'ctx, B> {
    fn from_iter<I: IntoIterator<Item = Attribute<'ctx, B>>>(iter: I) -> Self {
        Self {
            attrs: iter.into_iter().collect(),
        }
    }
}

/// `for attr in &set` — the borrowing counterpart of the
/// [`FromIterator`] impl above, yielding exactly what
/// [`AttributeSet::iter`] does.
impl<'a, 'ctx, B: ModuleBrand + 'ctx> IntoIterator for &'a AttributeSet<'ctx, B> {
    type Item = &'a Attribute<'ctx, B>;
    type IntoIter = core::slice::Iter<'a, Attribute<'ctx, B>>;

    fn into_iter(self) -> Self::IntoIter {
        self.attrs.iter()
    }
}

// --------------------------------------------------------------------------
// AttributeList
// --------------------------------------------------------------------------

/// Per-index attribute table. Mirrors `AttributeList` (`Attributes.h`)
/// in shape; storage is flat (a small `Vec<(AttrIndex, AttributeSet)>`)
/// instead of the upstream FoldingSet, which is fine for the foundation.
#[derive(Branded)]
#[branded(Debug, Clone, PartialEq, Eq)]
pub struct AttributeList<'ctx, B: ModuleBrand> {
    entries: Vec<(AttrIndex, AttributeSet<'ctx, B>)>,
}

impl<'ctx, B: ModuleBrand + 'ctx> Default for AttributeList<'ctx, B> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> AttributeList<'ctx, B> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Read-only iterator over `(index, set)` pairs.
    pub fn iter(
        &self,
    ) -> impl ExactSizeIterator<Item = (AttrIndex, &AttributeSet<'ctx, B>)>
    + DoubleEndedIterator
    + FusedIterator {
        self.entries.iter().map(|(i, s)| (*i, s))
    }

    /// Borrow the attribute set at `index`, or `None` if no entry is
    /// present.
    pub fn get(&self, index: AttrIndex) -> Option<&AttributeSet<'ctx, B>> {
        self.entries
            .iter()
            .find_map(|(i, s)| (*i == index).then_some(s))
    }

    /// Mutably borrow the set at `index`, creating an empty entry if
    /// none exists.
    pub fn or_default_mut(&mut self, index: AttrIndex) -> &mut AttributeSet<'ctx, B> {
        if let Some(pos) = self.entries.iter().position(|(i, _)| *i == index) {
            return &mut self.entries[pos].1;
        }
        // `push` followed by indexing the last slot is the panic-free
        // equivalent of `last_mut().unwrap()`.
        let pos = self.entries.len();
        self.entries.push((index, AttributeSet::new()));
        &mut self.entries[pos].1
    }

    /// Add `attr` at `index`. Convenience wrapper around
    /// [`or_default_mut`](Self::or_default_mut).
    pub fn add(&mut self, index: AttrIndex, attr: Attribute<'ctx, B>) {
        self.or_default_mut(index).add(attr);
    }

    /// `true` if no index has any attributes.
    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(|(_, s)| s.is_empty())
    }
}

/// The projection [`AttributeList`]'s borrowing iterator applies: a stored
/// entry becomes the `(index, set)` pair [`AttributeList::iter`] yields.
///
/// Spelled as a `fn` pointer, and named, because `IntoIterator::IntoIter` is
/// an associated *type*: a closure's own type is unnameable and `impl Trait`
/// is not allowed there.
type AttributeListEntryProjection<'a, 'ctx, B> =
    fn(&'a (AttrIndex, AttributeSet<'ctx, B>)) -> (AttrIndex, &'a AttributeSet<'ctx, B>);

/// `for (index, set) in &list` — yields exactly what
/// [`AttributeList::iter`] does.
impl<'a, 'ctx, B: ModuleBrand + 'ctx> IntoIterator for &'a AttributeList<'ctx, B> {
    type Item = (AttrIndex, &'a AttributeSet<'ctx, B>);
    type IntoIter = core::iter::Map<
        core::slice::Iter<'a, (AttrIndex, AttributeSet<'ctx, B>)>,
        AttributeListEntryProjection<'a, 'ctx, B>,
    >;

    fn into_iter(self) -> Self::IntoIter {
        // The annotation is what coerces the closure to the `fn` pointer.
        let project: AttributeListEntryProjection<'a, 'ctx, B> = |(index, set)| (*index, set);
        self.entries.iter().map(project)
    }
}

// --------------------------------------------------------------------------
// Lifetime-free storage shape
// --------------------------------------------------------------------------

/// Type identity in an attribute list before it has a destination. As in
/// `Attribute::get(Context, Kind, Type *)`, equality includes the type's
/// identity. Keep its owner through cloning, merging and replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct StoredAttributeType {
    owner: ModuleId,
    pub(super) slot: TypeSlot,
}

impl StoredAttributeType {
    fn new<B: ModuleBrand>(ty: Type<'_, B, ReadOnly>) -> Self {
        Self {
            owner: ty.module().id(),
            // This slot remains paired with its own module until attachment.
            slot: ty.slot_trusting_same_module(),
        }
    }
}

/// Lifetime-free storage for [`Attribute`]. Only type-bearing attributes
/// refer to an arena. The attachment site admits them before publication.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum AttributeStored {
    Enum(AttrKind),
    Int(AttrKind, u64),
    Type(AttrKind, StoredAttributeType),
    Range {
        ty: StoredAttributeType,
        // Keep the large pair off the common attribute path.
        bounds: Box<(ApInt, ApInt)>,
    },
    Memory(MemoryEffects),
    NoFpClass(FpClassTest),
    AllocSize {
        element_size: u32,
        element_count: Option<u32>,
    },
    VScaleRange {
        min: u32,
        max: Option<u32>,
    },
    AllocKind(AllocFnKind),
    Captures(CaptureInfo),
    Initializes(ConstantRangeList),
    String {
        key: String,
        value: String,
    },
}

impl AttributeStored {
    /// Build storage form from a public [`Attribute`].
    pub(super) fn from_attribute<B: ModuleBrand>(attr: Attribute<'_, B>) -> Self {
        match attr {
            Attribute::Enum(k) => Self::Enum(k),
            Attribute::Int(k, v) => Self::Int(k, v),
            Attribute::Type(k, ty) => Self::Type(k, StoredAttributeType::new(ty)),
            Attribute::Range { ty, lower, upper } => Self::Range {
                ty: StoredAttributeType::new(ty),
                bounds: Box::new((lower, upper)),
            },
            Attribute::Memory(effects) => Self::Memory(effects),
            Attribute::NoFpClass(mask) => Self::NoFpClass(mask),
            Attribute::AllocSize {
                element_size,
                element_count,
            } => Self::AllocSize {
                element_size,
                element_count,
            },
            Attribute::VScaleRange { min, max } => Self::VScaleRange { min, max },
            Attribute::AllocKind(kind) => Self::AllocKind(kind),
            Attribute::Captures(info) => Self::Captures(info),
            Attribute::Initializes(ranges) => Self::Initializes(ranges),
            Attribute::String { key, value } => Self::String { key, value },
        }
    }

    /// Enum kind, or `None` for string attributes. The storage-side twin of
    /// [`Attribute::kind`].
    pub(super) fn kind(&self) -> Option<AttrKind> {
        match self {
            Self::Enum(k) | Self::Int(k, _) | Self::Type(k, _) => Some(*k),
            Self::Range { .. } => Some(AttrKind::Range),
            Self::Memory(_) => Some(AttrKind::Memory),
            Self::NoFpClass(_) => Some(AttrKind::NoFpClass),
            Self::AllocSize { .. } => Some(AttrKind::AllocSize),
            Self::VScaleRange { .. } => Some(AttrKind::VscaleRange),
            Self::AllocKind(_) => Some(AttrKind::AllocKind),
            Self::Captures(_) => Some(AttrKind::Captures),
            Self::Initializes(_) => Some(AttrKind::Initializes),
            Self::String { .. } => None,
        }
    }

    /// The key of a string attribute — `Attribute::getKindAsString` — or
    /// `None` for every enum-kinded form.
    fn string_key(&self) -> Option<&str> {
        match self {
            Self::String { key, .. } => Some(key.as_str()),
            _ => None,
        }
    }

    /// `AttributeComparator` (`lib/IR/Attributes.cpp`): "enum-kinded
    /// attributes first, sorted relative to their `AttrKind` enum value, then
    /// strings, sorted by key".
    ///
    /// Upstream writes it as three `operator()` overloads because
    /// `addAttributeImpl` is templated and calls `lower_bound` with a bare
    /// `Attribute::AttrKind` or a bare `StringRef`. All three read only the
    /// kind (or the key) of the element and of the sought value — the
    /// two-`Attribute` overload never looks at an attribute's *payload* — so
    /// one predicate over two `AttributeStored`s computes exactly what each of
    /// them does, and `slice::partition_point` takes the whole sought
    /// attribute where `lower_bound` takes its kind.
    fn precedes(&self, other: &Self) -> bool {
        match (self.kind(), other.kind()) {
            // `return A0.getKindAsEnum() < A1.getKindAsEnum();`
            (Some(a), Some(b)) => a < b,
            // `if (A1IsString) return true;` — an enum kind precedes a string.
            (Some(_), None) => true,
            // `if (A0IsString) { … else return false; }` — a string never
            // precedes an enum kind.
            (None, Some(_)) => false,
            // `return A0.getKindAsString() < A1.getKindAsString();`
            (None, None) => self.string_key() < other.string_key(),
        }
    }

    /// `It->hasAttribute(Kind)`, as `addAttributeImpl` asks it of the
    /// `lower_bound` result: equivalence under [`Self::precedes`], which is
    /// kind equality for enum attributes and key equality for string ones.
    fn same_slot_as(&self, other: &Self) -> bool {
        !self.precedes(other) && !other.precedes(self)
    }
}
impl fmt::Display for AttributeStored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Enum(k) => f.write_str(k.name()),
            Self::Int(AttrKind::Alignment, v) => write!(f, "align {v}"),
            Self::Int(AttrKind::UwTable, 2) => f.write_str("uwtable"),
            Self::Int(AttrKind::UwTable, 1) => f.write_str("uwtable(sync)"),
            Self::Int(k, v) => write!(f, "{}({v})", k.name()),
            Self::Type(_, _) | Self::Range { .. } => {
                unreachable!("typed attributes need a module context to print")
            }
            Self::Memory(effects) => write!(f, "{effects}"),
            Self::NoFpClass(mask) => write!(f, "nofpclass({})", FpClassMaskNames(*mask)),
            // `Attribute::getAsString` writes both `allocsize` arguments with
            // no space after the comma, and prints an unbounded
            // `vscale_range` max as `0` — the value it reserves for it.
            Self::AllocSize {
                element_size,
                element_count: Some(count),
            } => write!(f, "allocsize({element_size},{count})"),
            Self::AllocSize {
                element_size,
                element_count: None,
            } => write!(f, "allocsize({element_size})"),
            Self::VScaleRange { min, max } => {
                write!(f, "vscale_range({min},{})", max.unwrap_or(0))
            }
            Self::AllocKind(kind) => write!(f, "allockind(\"{kind}\")"),
            Self::Captures(info) => write!(f, "{info}"),
            Self::Initializes(ranges) => write!(f, "initializes({ranges})"),
            Self::String { key, value } if value.is_empty() => write!(f, "\"{key}\""),
            Self::String { key, value } => write!(f, "\"{key}\"=\"{value}\""),
        }
    }
}

/// Lifetime-free counterpart of [`AttributeList`] for functions, calls and
/// numbered groups. Type and range attributes retain their module identity.
/// A list can be assembled without a destination. Attaching it to a module
/// that does not own one of its types returns [`IrError::ForeignType`].
#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub struct AttributeStorage {
    entries: Vec<(AttrIndex, Vec<AttributeStored>)>,
}

impl AttributeStorage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Like `AttributeList::hasParentContext`, checked once at attachment.
    /// An unattached list may mix origins. Only the entries still present
    /// after replacement and removal need to belong to the destination.
    pub(crate) fn require_owner(&self, owner: ModuleId) -> IrResult<()> {
        for (_, attrs) in &self.entries {
            for attr in attrs {
                if let AttributeStored::Type(_, ty) | AttributeStored::Range { ty, .. } = attr
                    && ty.owner != owner
                {
                    return Err(IrError::ForeignType);
                }
            }
        }
        Ok(())
    }

    /// Admit occupied parameter indices against a function's fixed arguments.
    pub(crate) fn require_parameter_indices(&self, count: usize) -> IrResult<()> {
        for (index, _) in &self.entries {
            let AttrIndex::Param(slot) = *index else {
                continue;
            };
            let index = usize::try_from(slot).unwrap_or(usize::MAX);
            if index >= count {
                return Err(IrError::ArgumentIndexOutOfRange { index, count });
            }
        }
        Ok(())
    }

    pub(super) fn has_passing_attributes(&self) -> bool {
        self.entries.iter().any(|(index, attributes)| {
            *index != AttrIndex::Function
                && attributes
                    .iter()
                    .filter_map(AttributeStored::kind)
                    .any(|kind| {
                        PARAMETER_ABI_ATTR_KINDS.contains(&kind)
                            || matches!(kind, AttrKind::Sext | AttrKind::Zext | AttrKind::NoExt)
                    })
        })
    }

    /// Insert `attr` at `index`, **replacing** any attribute already stored
    /// there with the same kind (or, for a string attribute, the same key),
    /// and keeping the set sorted by `AttributeComparator`'s order.
    ///
    /// Ports `addAttributeImpl` (`lib/IR/Attributes.cpp`), which every
    /// `AttrBuilder::addAttribute` overload goes through:
    ///
    /// ```text
    /// auto It = lower_bound(Attrs, Kind, AttributeComparator());
    /// if (It != Attrs.end() && It->hasAttribute(Kind))
    ///   std::swap(*It, Attr);
    /// else
    ///   Attrs.insert(It, Attr);
    /// ```
    ///
    /// An `AttrBuilder` can never hold two attributes of one kind, so
    /// `align(4)` followed by `align(8)` leaves only `align(8)`; and because
    /// the vector is only ever grown through this routine, it is sorted at
    /// every point — which is what `AttributeSetNode::getSorted`'s
    /// `assert(llvm::is_sorted(SortedAttrs))` relies on and what
    /// `AssemblyWriter` prints. `declare void @f() "k"="1" "j"="2"` therefore
    /// comes back with `"j"` first.
    pub fn add<B: ModuleBrand>(&mut self, index: AttrIndex, attr: Attribute<'_, B>) {
        self.add_stored(index, AttributeStored::from_attribute(attr));
    }

    pub(super) fn add_stored(&mut self, index: AttrIndex, stored: AttributeStored) {
        let Some(pos) = self.entries.iter().position(|(i, _)| *i == index) else {
            self.entries.push((index, vec![stored]));
            return;
        };
        let set = &mut self.entries[pos].1;
        // `auto It = lower_bound(Attrs, Kind, AttributeComparator());`
        let it = set.partition_point(|existing| existing.precedes(&stored));
        // `if (It != Attrs.end() && It->hasAttribute(Kind))`
        match set.get(it) {
            // `std::swap(*It, Attr);`
            Some(existing) if existing.same_slot_as(&stored) => set[it] = stored,
            // `Attrs.insert(It, Attr);`
            _ => set.insert(it, stored),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(|(_, attrs)| attrs.is_empty())
    }

    /// `true` if every stored attribute here is also present in `other`.
    /// The `nofpclass` mask recorded at `index`, if one is.
    ///
    /// Ports `AttributeList::getRetNoFPClass` and
    /// `AttributeList::getParamNoFPClass`, which are the two spellings
    /// `computeKnownFPClass` reads. Answers the mask itself rather than the
    /// stored attribute, so the crate-private storage type stays private.
    pub fn no_fp_class(&self, index: AttrIndex) -> Option<FpClassTest> {
        self.entries
            .iter()
            .find(|(stored_index, _)| *stored_index == index)?
            .1
            .iter()
            .find_map(|attr| match attr {
                AttributeStored::NoFpClass(mask) => Some(*mask),
                _ => None,
            })
    }

    /// The `memory(...)` attribute recorded at `index`, or `None` without one.
    ///
    /// Ports `AttributeSetNode::getMemoryEffects` (`Attributes.cpp`), `if (auto
    /// A = findEnumAttribute(Attribute::Memory)) return A->getMemoryEffects();
    /// return MemoryEffects::unknown();`, with the `unknown()` fallback left to
    /// the caller as `None`, so a caller can tell an absent attribute from a
    /// stored `memory(readwrite)`.
    pub(crate) fn memory_effects(&self, index: AttrIndex) -> Option<MemoryEffects> {
        self.get(index)?
            .iter()
            .find_map(|attribute| match attribute {
                AttributeStored::Memory(effects) => Some(*effects),
                _ => None,
            })
    }

    /// `AttributeSet::getCaptureInfo` (`Attributes.cpp`).
    pub(crate) fn capture_info(&self, index: AttrIndex) -> CaptureInfo {
        self.get(index)
            .into_iter()
            .flatten()
            .find_map(|attribute| match attribute {
                AttributeStored::Captures(info) => Some(*info),
                _ => None,
            })
            .unwrap_or_else(CaptureInfo::all)
    }

    /// The allocation contract recorded on the function, when present.
    pub(crate) fn allocation_kind(&self) -> Option<AllocFnKind> {
        self.get(AttrIndex::Function)?
            .iter()
            .find_map(|attribute| match attribute {
                AttributeStored::AllocKind(kind) => Some(*kind),
                _ => None,
            })
    }

    /// The `range` attribute recorded at `index`, as its range.
    ///
    /// Ports `Attribute::getRange()` of the `getAttribute(Attribute::Range)`
    /// that `CallBase::getRange` (on the return) and `Argument::getRange` (on
    /// a parameter) read, with `isValid()` spelled as `Some`. The parser
    /// stores only a pair `parseRangeAttr` accepted, which is a valid
    /// `ConstantRange`; a pair `ConstantRange::new` refuses reads as no
    /// attribute rather than panicking.
    pub(crate) fn range(&self, index: AttrIndex) -> Option<ConstantRange> {
        self.get(index)?
            .iter()
            .find_map(|attribute| match attribute {
                AttributeStored::Range { bounds, .. } => {
                    ConstantRange::new(bounds.0.clone(), bounds.1.clone()).ok()
                }
                _ => None,
            })
    }

    /// The `vscale_range` pair recorded at `index`, if one is.
    ///
    /// Ports the `Attribute::getVScaleRangeMin` / `getVScaleRangeMax` pair
    /// that `llvm::getVScaleRange` reads off `getFnAttribute`. Answers the
    /// pair itself rather than the stored attribute, so the crate-private
    /// storage type stays private — the same shape as [`Self::no_fp_class`].
    /// `None` for "no attribute here"; the inner `None` is upstream's
    /// `std::optional<unsigned>` "unbounded" max.
    pub fn vscale_range(&self, index: AttrIndex) -> Option<(u32, Option<u32>)> {
        self.entries
            .iter()
            .find(|(stored_index, _)| *stored_index == index)?
            .1
            .iter()
            .find_map(|attr| match attr {
                AttributeStored::VScaleRange { min, max } => Some((*min, *max)),
                _ => None,
            })
    }

    pub fn is_subset_of(&self, other: &Self) -> bool {
        self.entries.iter().all(|(index, attrs)| {
            other
                .get(*index)
                .is_some_and(|other_attrs| attrs.iter().all(|attr| other_attrs.contains(attr)))
        })
    }

    /// Merge every attribute from `other` into this storage, preserving
    /// per-index de-duplication.
    pub fn merge_from(&mut self, other: &Self) {
        for (index, attrs) in &other.entries {
            for attr in attrs {
                self.add_stored(*index, attr.clone());
            }
        }
    }

    /// Set equality over attribute contents. Entry and attribute insertion
    /// order are intentionally ignored; attributes are already de-duplicated
    /// within each index by [`Self::add`].
    pub fn has_same_attributes(&self, other: &Self) -> bool {
        self.is_subset_of(other) && other.is_subset_of(self)
    }

    /// Set equality for one attribute index. Attribute storage at other
    /// indexes is ignored.
    pub fn index_has_same_attributes(&self, other: &Self, index: AttrIndex) -> bool {
        self.index_is_subset_of(other, index) && other.index_is_subset_of(self, index)
    }

    /// `true` when every non-empty entry in this storage is at `index`, and
    /// that entry exactly matches `other` at the same index.
    pub fn has_only_index_attributes_matching(&self, other: &Self, index: AttrIndex) -> bool {
        self.entries
            .iter()
            .all(|(entry_index, attrs)| *entry_index == index || attrs.is_empty())
            && self.index_has_same_attributes(other, index)
    }

    /// `true` when every non-empty entry in this storage is at `index`, and
    /// that entry contains only attributes also present in `other` at the same
    /// index.
    pub fn has_only_index_attributes_subset_of(&self, other: &Self, index: AttrIndex) -> bool {
        self.entries
            .iter()
            .all(|(entry_index, attrs)| *entry_index == index || attrs.is_empty())
            && self.index_is_subset_of(other, index)
    }

    fn index_is_subset_of(&self, other: &Self, index: AttrIndex) -> bool {
        let Some(attrs) = self.get(index) else {
            return true;
        };
        match other.get(index) {
            Some(other_attrs) => attrs.iter().all(|attr| other_attrs.contains(attr)),
            None => attrs.is_empty(),
        }
    }

    /// Borrow the slice of stored attributes at `index`, or `None`
    /// when no entry exists. Used by the AsmWriter for parameter /
    /// return / function attribute printing.
    pub(super) fn get(&self, index: AttrIndex) -> Option<&[AttributeStored]> {
        self.entries
            .iter()
            .find_map(|(i, set)| (*i == index).then_some(set.as_slice()))
    }

    /// `true` when an attribute of `kind` is recorded at `index`.
    ///
    /// Ports `AttributeList::hasParamAttr` / `hasFnAttr` for the enum-kind
    /// spelling, which `LLParser::parseFunctionHeader` asks of parameter 0 to
    /// enforce `functions with 'sret' argument must return void`.
    pub fn has_kind(&self, index: AttrIndex, kind: AttrKind) -> bool {
        self.get(index)
            .is_some_and(|attrs| attrs.iter().any(|attr| attr.kind() == Some(kind)))
    }

    /// The integer payload recorded at `index` for an integer-flavoured
    /// `kind`, if one is.
    ///
    /// Ports the `AttrBuilder` getters that read a single integer attribute
    /// back out — `getAlignment`, `getStackAlignment` and friends in
    /// `lib/IR/Attributes.cpp` — which `LLParser::parseFunctionHeader` needs
    /// to move a parsed `align` from the attribute list into the function's
    /// alignment field.
    pub fn int_value(&self, index: AttrIndex, kind: AttrKind) -> Option<u64> {
        self.get(index)?.iter().find_map(|attr| match attr {
            AttributeStored::Int(k, v) if *k == kind => Some(*v),
            _ => None,
        })
    }

    /// The type payload recorded at `index` for a type-flavoured `kind`, if
    /// one is.
    ///
    /// Ports `AttributeList::getParamElementType` — the spelling
    /// `Verifier::verifyInlineAsmCall` uses to ask whether a call argument
    /// carries `elementtype`, where its sibling arm asks
    /// `paramHasAttr(ArgNo, Attribute::ElementType)` ([`Self::has_kind`]).
    pub(crate) fn type_value(&self, index: AttrIndex, kind: AttrKind) -> Option<TypeSlot> {
        self.get(index)?.iter().find_map(|attr| match attr {
            AttributeStored::Type(k, ty) if *k == kind => Some(ty.slot),
            _ => None,
        })
    }

    /// Drop every attribute of `kind` at `index`, removing an empty set.
    ///
    /// Ports `AttrBuilder::removeAttribute(Attribute::AttrKind)` and the empty
    /// slot handling in `AttributeList::removeAttributeAtIndex`.
    pub fn remove(&mut self, index: AttrIndex, kind: AttrKind) {
        if let Some(pos) = self.entries.iter().position(|(i, _)| *i == index) {
            let attrs = &mut self.entries[pos].1;
            attrs.retain(|attr| attr.kind() != Some(kind));
            if attrs.is_empty() {
                self.entries.remove(pos);
            }
        }
    }
}

/// Upstream provenance: mirrors `class Attribute` / `AttributeSet` /
/// `AttributeList` from `lib/IR/Attributes.cpp`, exercised at runtime by
/// `unittests/IR/AttributesTest.cpp`. Display assertions track the
/// `getAsString` shape used in `test/Assembler/unnamed_addr.ll` and other
/// `test/Assembler/*.ll` fixtures.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::module::DynBrand;
    type TestAttribute<'ctx> = Attribute<'ctx, DynBrand>;
    type TestAttributeSet<'ctx> = AttributeSet<'ctx, DynBrand>;
    type TestAttributeList<'ctx> = AttributeList<'ctx, DynBrand>;

    /// Mirrors `Attribute::get(LLVMContext &, AttrKind)` /
    /// `Attribute::get(LLVMContext &, AttrKind, uint64_t)` validation in
    /// `lib/IR/Attributes.cpp`. Closest unit-test:
    /// `unittests/IR/AttributesTest.cpp::TEST(Attributes, AttributeRoundTrip)`.
    #[test]
    fn enum_kind_constructors_validate() {
        assert!(TestAttribute::<'_>::enum_attr(AttrKind::AlwaysInline).is_some());
        // Integer kind rejected by enum_attr:
        assert!(TestAttribute::<'_>::enum_attr(AttrKind::Alignment).is_none());
        // Enum kind rejected by int constructor:
        assert!(TestAttribute::<'_>::int(AttrKind::AlwaysInline, 8).is_none());
        // Integer kind accepted:
        assert!(matches!(
            TestAttribute::<'_>::int(AttrKind::Alignment, 8),
            Some(Attribute::Int(AttrKind::Alignment, 8))
        ));
    }

    /// llvmkit-specific: Rust enum partition. Closest upstream:
    /// `Attribute::isEnumAttribute` / `isIntAttribute` / `isTypeAttribute`
    /// in `lib/IR/Attributes.cpp`, extended for `RangeAttr` and `Memory`.
    #[test]
    fn kind_partition_is_total() {
        // Check a representative of each payload category.
        let kinds = [
            AttrKind::AlwaysInline,
            AttrKind::Alignment,
            AttrKind::ByVal,
            AttrKind::Range,
            AttrKind::Memory,
            AttrKind::NoFpClass,
            AttrKind::Initializes,
            AttrKind::Captures,
        ];
        for k in kinds {
            let categories = [
                k.is_enum_kind(),
                k.is_int_kind(),
                k.is_type_kind(),
                k.is_range_kind(),
                k.is_memory_kind(),
                k.is_fp_class_kind(),
                k.is_range_list_kind(),
                matches!(k, AttrKind::Captures),
            ];
            assert_eq!(
                categories.into_iter().filter(|category| *category).count(),
                1,
                "{k:?} fails partition"
            );
        }
    }

    /// Mirrors `Attribute::getAsString` in `lib/IR/Attributes.cpp`;
    /// rendered shape matches assembler emission in
    /// `test/Assembler/unnamed_addr.ll` and `lib/IR/AsmWriter.cpp`.
    #[test]
    fn display_renders_attribute_text() {
        assert_eq!(
            format!("{}", TestAttribute::<'_>::Enum(AttrKind::NoReturn)),
            "noreturn"
        );
        assert_eq!(
            format!("{}", TestAttribute::<'_>::Int(AttrKind::Alignment, 8)),
            "align 8"
        );
        let s = TestAttribute::<'_>::string("target-features", "+sse2");
        assert_eq!(format!("{s}"), "\"target-features\"=\"+sse2\"");
        let bare = TestAttribute::<'_>::string("nobuiltin", "");
        assert_eq!(format!("{bare}"), "\"nobuiltin\"");
        assert_eq!(
            format!(
                "{}",
                TestAttribute::<'_>::memory(MemoryEffects::read_only())
            ),
            "memory(read)"
        );
        assert_eq!(
            format!(
                "{}",
                TestAttribute::<'_>::memory(
                    MemoryEffects::none()
                        .with_mod_ref(MemoryClass::ArgMem, ModRefInfo::Ref)
                        .with_mod_ref(MemoryClass::TargetMem0, ModRefInfo::Mod)
                )
            ),
            "memory(argmem: read, target_mem0: write)"
        );
    }

    /// Mirrors `AttributeSetNode::get` dedup semantics in
    /// `lib/IR/Attributes.cpp` (and `unittests/IR/AttributesTest.cpp`).
    #[test]
    fn attribute_set_dedupes_and_iterates() {
        let mut s = TestAttributeSet::<'_>::new();
        s.add(TestAttribute::Enum(AttrKind::NoReturn));
        s.add(TestAttribute::Enum(AttrKind::NoReturn)); // duplicate ignored
        s.add(TestAttribute::Int(AttrKind::Alignment, 8));
        assert_eq!(s.len(), 2);
        assert!(s.has_kind(AttrKind::NoReturn));
        assert_eq!(s.int_value(AttrKind::Alignment), Some(8));
    }

    /// Mirrors `AttributeList::addAttributeAtIndex` /
    /// `getAttributes(AttrIndex)` in `lib/IR/Attributes.cpp`.
    #[test]
    fn attribute_list_indexed_storage() {
        let mut l = TestAttributeList::<'_>::new();
        l.add(AttrIndex::Function, TestAttribute::Enum(AttrKind::NoReturn));
        l.add(AttrIndex::Param(0), TestAttribute::Enum(AttrKind::NoAlias));
        assert!(
            l.get(AttrIndex::Function)
                .unwrap()
                .has_kind(AttrKind::NoReturn)
        );
        assert!(
            l.get(AttrIndex::Param(0))
                .unwrap()
                .has_kind(AttrKind::NoAlias)
        );
        assert!(l.get(AttrIndex::Param(1)).is_none());
    }
}
