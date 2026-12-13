//! Shared shape for module-level globals (functions, variables,
//! aliases, ifuncs). Mirrors `llvm/include/llvm/IR/GlobalValue.h`.

use crate::Branded;
use crate::analysis::value_tracking::pointer_analysis::global_value_or_self;
use crate::capability::{Capability, Mutable};
use crate::constant_fold::{global_is_dso_local, global_is_interposable};
use crate::error::{IrError, IrResult};
use crate::function::FunctionValue;
use crate::global_alias::GlobalAlias;
use crate::global_ifunc::GlobalIfunc;
use crate::global_variable::GlobalVariable;
use crate::marker::Dyn;
use crate::metadata::{MetadataAttachmentKind, MetadataAttachmentSet, MetadataId, StoredBrand};
use crate::module::{ModuleBrand, ModuleView, PendingSemanticEdit};
use crate::pass_context::Globals;
use crate::publication_cell::PublicationStorage;
use crate::unnamed_addr::UnnamedAddr;
use crate::value::{Value, ValueKindData, ValueSlot, ValueSlotAccess};
use core::cell::Cell;
use core::fmt;
use core::str::FromStr;

/// Fields shared by global variables, aliases and indirect functions.
#[derive(Debug)]
pub(super) struct GlobalProperties {
    pub(super) linkage: Linkage,
    pub(super) dso_local: bool,
    pub(super) visibility: Visibility,
    pub(super) dll_storage_class: DllStorageClass,
    pub(super) thread_local_mode: ThreadLocalMode,
    pub(super) unnamed_addr: UnnamedAddr,
    pub(super) partition: Option<String>,
    pub(super) metadata: MetadataAttachmentSet<StoredBrand>,
}

/// Exclusive access to a live global variable, alias or indirect function.
///
/// Obtain this editor from [`Globals::edit_global`], [`Globals::edit_alias`]
/// or [`Globals::edit_ifunc`]. The target keeps its category. For example,
/// only a variable has an initializer. The loan prevents another editor or
/// positioned builder from changing the target during a sequence of updates.
/// Each setter publishes independently, so a failed preflight preserves
/// earlier changes and the editor can be used again.
pub struct GlobalEditor<'edit, 'ctx, B: ModuleBrand, G> {
    globals: Globals<'edit, 'ctx, B>,
    target: G,
    properties: &'ctx PublicationStorage<GlobalProperties>,
    revision: Cell<u64>,
}

impl<B: ModuleBrand, G: fmt::Debug> fmt::Debug for GlobalEditor<'_, '_, B, G> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlobalEditor")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

impl<'edit, 'ctx, B: ModuleBrand, G: Copy> GlobalEditor<'edit, 'ctx, B, G> {
    pub(super) fn new(
        globals: Globals<'edit, 'ctx, B>,
        target: G,
        properties: &'ctx PublicationStorage<GlobalProperties>,
    ) -> Self {
        Self {
            globals,
            target,
            properties,
            revision: Cell::new(0),
        }
    }

    pub(super) fn target(&self) -> G {
        self.target
    }

    pub(super) fn publish(
        &mut self,
        write: impl FnOnce(G, &PendingSemanticEdit<'_>),
    ) -> IrResult<()> {
        let edit = self
            .globals
            .publication_authority()
            .begin_publication(Some(&self.revision))?;
        write(self.target, &edit);
        edit.complete();
        Ok(())
    }

    fn update(&mut self, write: impl FnOnce(&mut GlobalProperties)) -> IrResult<()> {
        let properties = self.properties;
        self.publish(|_, edit| write(&mut properties.write(edit)))
    }

    /// Set the DSO-local bit explicitly, as in `GlobalValue::setDSOLocal`.
    pub fn set_dso_local(&mut self, dso_local: bool) -> IrResult<()> {
        if self.properties.borrow().dso_local == dso_local {
            return self.globals.module().module().require_coherent();
        }
        self.update(|data| data.dso_local = dso_local)
    }

    /// Mirrors `GlobalValue::setLinkage`. Local linkage resets visibility
    /// and DLL storage. Changing linkage back leaves the DSO-local bit set.
    pub fn set_linkage(&mut self, linkage: Linkage) -> IrResult<()> {
        self.update(|data| {
            if linkage.is_local() {
                data.visibility = Visibility::Default;
                data.dll_storage_class = DllStorageClass::Default;
            }
            data.linkage = linkage;
            if is_implicit_dso_local(linkage, data.visibility) {
                data.dso_local = true;
            }
        })
    }

    /// Mirrors `GlobalValue::setVisibility`. Visibility that implies local
    /// resolution also sets the DSO-local bit.
    pub fn set_visibility(&mut self, visibility: Visibility) -> IrResult<()> {
        self.update(|data| {
            data.visibility = visibility;
            if is_implicit_dso_local(data.linkage, visibility) {
                data.dso_local = true;
            }
        })
    }

    /// Mirrors `GlobalValue::setDLLStorageClass`.
    pub fn set_dll_storage_class(&mut self, class: DllStorageClass) -> IrResult<()> {
        self.update(|data| data.dll_storage_class = class)
    }

    /// Mirrors `GlobalValue::setThreadLocalMode`.
    pub fn set_thread_local_mode(&mut self, mode: ThreadLocalMode) -> IrResult<()> {
        self.update(|data| data.thread_local_mode = mode)
    }

    /// Mirrors `GlobalValue::setUnnamedAddr`.
    pub fn set_unnamed_addr(&mut self, value: UnnamedAddr) -> IrResult<()> {
        self.update(|data| data.unnamed_addr = value)
    }

    /// Mirrors `GlobalValue::setPartition`.
    pub fn set_partition<P: Into<String>>(&mut self, partition: P) -> IrResult<()> {
        let partition = partition.into();
        self.update(|data| data.partition = Some(partition))
    }

    /// Clear the partition.
    pub fn clear_partition(&mut self) -> IrResult<()> {
        self.update(|data| data.partition = None)
    }

    /// Set or replace one metadata attachment. Check the owner and slot
    /// against the module that admitted the target before updating the set.
    pub fn set_metadata(
        &mut self,
        kind: MetadataAttachmentKind,
        id: MetadataId<B>,
    ) -> IrResult<()> {
        let module = self.globals.module();
        let id = MetadataId::from_raw(module.id(), module.module().metadata_slot_of(id)?);
        self.update(|data| data.metadata.insert(kind, id))
    }
}

/// A global of any kind: upstream's `GlobalValue *`, whose four subclasses are
/// the four handles here.
#[derive(Branded)]
#[branded(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GlobalValue<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    /// `GlobalVariable`.
    Variable(GlobalVariable<'ctx, B, C>),
    /// `Function`.
    Function(FunctionValue<'ctx, Dyn, B, C>),
    /// `GlobalAlias`.
    Alias(GlobalAlias<'ctx, B, C>),
    /// `GlobalIFunc`.
    Ifunc(GlobalIfunc<'ctx, B, C>),
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> GlobalValue<'ctx, B, C> {
    /// `dyn_cast<GlobalValue>(V)`, which is true of `ptr @g` as of `@g`
    /// (`docs/divergences.md` D3).
    pub(crate) fn of(value: Value<'ctx, B, C>) -> Option<Self> {
        let global = global_value_or_self(value);
        match &global.data().kind {
            ValueKindData::GlobalVariable(_) => {
                GlobalVariable::try_from(global).ok().map(Self::Variable)
            }
            ValueKindData::Function(_) => FunctionValue::<Dyn, B, C>::try_from(global)
                .ok()
                .map(Self::Function),
            ValueKindData::GlobalAlias(_) => GlobalAlias::try_from(global).ok().map(Self::Alias),
            ValueKindData::GlobalIfunc(_) => GlobalIfunc::try_from(global).ok().map(Self::Ifunc),
            _ => None,
        }
    }

    /// Widen to the erased [`Value`] handle, at the same capability.
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, C> {
        match self {
            Self::Variable(global) => global.as_erased(),
            Self::Function(function) => function.as_erased(),
            Self::Alias(alias) => alias.as_erased(),
            Self::Ifunc(ifunc) => ifunc.as_erased(),
        }
    }

    fn module_and_slot(self) -> (ModuleView<'ctx, B>, ValueSlot) {
        let value = self.as_erased();
        (value.module(), value.slot_trusting_same_module())
    }

    /// Whether the global's definition may be replaced by something
    /// non-equivalent at link time. Mirrors `GlobalValue::isInterposable`.
    pub fn is_interposable(self) -> bool {
        let (module, slot) = self.module_and_slot();
        global_is_interposable(module, slot)
    }

    /// Whether the global resolves within its own linkage unit. Mirrors
    /// `GlobalValue::isDSOLocal`.
    pub fn is_dso_local(self) -> bool {
        let (module, slot) = self.module_and_slot();
        global_is_dso_local(module, slot)
    }
}

/// Ports `GlobalValue::isImplicitDSOLocal`, on the two fields it reads.
pub(crate) const fn is_implicit_dso_local(linkage: Linkage, visibility: Visibility) -> bool {
    linkage.is_local()
        || (!matches!(visibility, Visibility::Default) && !matches!(linkage, Linkage::ExternalWeak))
}

/// Linkage type. Mirrors `GlobalValue::LinkageTypes`. The discriminant
/// values are not stable across LLVM bitcode versions, so we encode
/// only the symbolic set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Linkage {
    /// Externally visible function/variable.
    External,
    /// Available for inspection but not emission.
    AvailableExternally,
    /// Keep one copy; ODR not asserted.
    LinkOnceAny,
    /// Keep one copy; ODR asserted.
    LinkOnceOdr,
    /// Keep one copy; weak.
    WeakAny,
    /// Keep one copy; weak; ODR asserted.
    WeakOdr,
    /// Special-case linkage for `@llvm.global_ctors` / similar.
    Appending,
    /// Internal to the translation unit.
    Internal,
    /// Like `Internal` but renamed at link time to avoid conflicts.
    Private,
    /// External, but only referenced if defined elsewhere.
    ExternalWeak,
    /// Tentative definitions (Common-style C linkage).
    Common,
}

impl Default for Linkage {
    /// LLVM's default linkage for `Function` / `GlobalVariable` is
    /// `External`.
    #[inline]
    fn default() -> Self {
        Self::External
    }
}

impl Linkage {
    /// Every variant, in declaration order. Exists so
    /// [`FromStr`] can invert [`keyword`](Self::keyword) by searching this
    /// list instead of carrying a second copy of the spelling table; keep it
    /// in step with the enum (the in-file drift-lock test's exhaustive
    /// `match` is the tripwire).
    pub const VARIANTS: [Self; 11] = [
        Self::External,
        Self::AvailableExternally,
        Self::LinkOnceAny,
        Self::LinkOnceOdr,
        Self::WeakAny,
        Self::WeakOdr,
        Self::Appending,
        Self::Internal,
        Self::Private,
        Self::ExternalWeak,
        Self::Common,
    ];

    /// Whether this linkage is local to its translation unit.
    ///
    /// Mirrors `GlobalValue::isLocalLinkage`. It decides whether a symbol's
    /// global identifier takes a source-file-name prefix, and whether its
    /// visibility and DLL storage class are constrained to their defaults.
    pub const fn is_local(self) -> bool {
        matches!(self, Self::Internal | Self::Private)
    }

    /// This linkage's name in a module summary index, where `External` is
    /// spelled out rather than left implicit.
    ///
    /// Mirrors `AsmWriter.cpp::getLinkageName`; [`keyword`](Self::keyword) is
    /// the `getLinkageNameWithSpace` half, which prints nothing for `External`.
    pub const fn summary_name(self) -> &'static str {
        match self {
            Self::External => "external",
            other => other.keyword(),
        }
    }

    /// `.ll` keyword for this linkage, or `""` for `External` (which
    /// has no explicit keyword in textual IR).
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::External => "",
            Self::AvailableExternally => "available_externally",
            Self::LinkOnceAny => "linkonce",
            Self::LinkOnceOdr => "linkonce_odr",
            Self::WeakAny => "weak",
            Self::WeakOdr => "weak_odr",
            Self::Appending => "appending",
            Self::Internal => "internal",
            Self::Private => "private",
            Self::ExternalWeak => "extern_weak",
            Self::Common => "common",
        }
    }
}

impl fmt::Display for Linkage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.keyword())
    }
}

impl FromStr for Linkage {
    type Err = IrError;

    /// Inverse of [`Display`](fmt::Display) / [`Linkage::keyword`], found by
    /// searching [`VARIANTS`](Self::VARIANTS) — the spellings live only in
    /// `keyword`, so the two directions cannot drift. `""` resolves to
    /// [`External`](Self::External), whose textual form *is* the absence of a
    /// keyword, so `display` then `parse` is the identity on every variant.
    /// The lexer half upstream is the linkage keyword block in `LLLexer.cpp`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::VARIANTS
            .into_iter()
            .find(|linkage| linkage.keyword() == s)
            .ok_or_else(|| IrError::InvalidKeyword {
                target: "linkage",
                keyword: s.to_string(),
            })
    }
}

/// Visibility marker. Mirrors `GlobalValue::VisibilityTypes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Visibility {
    /// The GV is visible (default).
    #[default]
    Default,
    /// The GV is hidden.
    Hidden,
    /// The GV is protected.
    Protected,
}

impl Visibility {
    /// Every variant, in declaration order. See
    /// [`Linkage::VARIANTS`] for why it exists.
    pub const VARIANTS: [Self; 3] = [Self::Default, Self::Hidden, Self::Protected];

    /// This visibility's name in a module summary index, where `Default` is
    /// spelled out rather than left implicit.
    ///
    /// Mirrors `AsmWriter.cpp::getVisibilityName`.
    pub const fn summary_name(self) -> &'static str {
        match self.keyword() {
            Some(keyword) => keyword,
            None => "default",
        }
    }

    /// `.ll` keyword for this visibility, or `None` for
    /// [`Self::Default`] (no keyword in textual IR).
    pub const fn keyword(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Hidden => Some("hidden"),
            Self::Protected => Some("protected"),
        }
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.keyword() {
            Some(s) => f.write_str(s),
            None => Ok(()),
        }
    }
}

impl FromStr for Visibility {
    type Err = IrError;

    /// Inverse of [`Display`](fmt::Display) / [`Visibility::keyword`] over
    /// [`VARIANTS`](Self::VARIANTS). The keyword-less
    /// [`Default`](Self::Default) is spelled `""`, matching what `Display`
    /// writes for it, so `display` then `parse` is the identity on every
    /// variant. Mirrors the visibility keyword block in `LLLexer.cpp`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::VARIANTS
            .into_iter()
            .find(|visibility| visibility.keyword().unwrap_or("") == s)
            .ok_or_else(|| IrError::InvalidKeyword {
                target: "visibility",
                keyword: s.to_string(),
            })
    }
}

/// DLL storage class. Mirrors `GlobalValue::DLLStorageClassTypes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DllStorageClass {
    /// No DLL storage class (default).
    #[default]
    Default,
    /// `dllimport` -- to be imported from a DLL.
    DllImport,
    /// `dllexport` -- to be accessible from a DLL.
    DllExport,
}

impl DllStorageClass {
    /// Every variant, in declaration order. See
    /// [`Linkage::VARIANTS`] for why it exists.
    pub const VARIANTS: [Self; 3] = [Self::Default, Self::DllImport, Self::DllExport];

    /// `.ll` keyword for this DLL storage class, or `None` for
    /// [`Self::Default`] (no keyword in textual IR).
    pub const fn keyword(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::DllImport => Some("dllimport"),
            Self::DllExport => Some("dllexport"),
        }
    }
}

impl fmt::Display for DllStorageClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.keyword() {
            Some(s) => f.write_str(s),
            None => Ok(()),
        }
    }
}

impl FromStr for DllStorageClass {
    type Err = IrError;

    /// Inverse of [`Display`](fmt::Display) /
    /// [`DllStorageClass::keyword`] over [`VARIANTS`](Self::VARIANTS); `""`
    /// resolves to the keyword-less [`Default`](Self::Default). Mirrors the
    /// `dllimport` / `dllexport` keyword block in `LLLexer.cpp`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::VARIANTS
            .into_iter()
            .find(|class| class.keyword().unwrap_or("") == s)
            .ok_or_else(|| IrError::InvalidKeyword {
                target: "dll storage class",
                keyword: s.to_string(),
            })
    }
}

/// Thread-local mode. Mirrors `GlobalValue::ThreadLocalMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThreadLocalMode {
    /// Not thread-local (default).
    #[default]
    NotThreadLocal,
    /// `thread_local` -- general-dynamic TLS model.
    GeneralDynamic,
    /// `thread_local(localdynamic)`.
    LocalDynamic,
    /// `thread_local(initialexec)`.
    InitialExec,
    /// `thread_local(localexec)`.
    LocalExec,
}

impl ThreadLocalMode {
    /// Every variant, in declaration order. See
    /// [`Linkage::VARIANTS`] for why it exists.
    pub const VARIANTS: [Self; 5] = [
        Self::NotThreadLocal,
        Self::GeneralDynamic,
        Self::LocalDynamic,
        Self::InitialExec,
        Self::LocalExec,
    ];

    /// `.ll` keyword for this TLS mode, or `None` for
    /// [`Self::NotThreadLocal`] (no keyword in textual IR). Mirrors
    /// `printThreadLocalModel` in `lib/IR/AsmWriter.cpp`.
    pub const fn keyword(self) -> Option<&'static str> {
        match self {
            Self::NotThreadLocal => None,
            Self::GeneralDynamic => Some("thread_local"),
            Self::LocalDynamic => Some("thread_local(localdynamic)"),
            Self::InitialExec => Some("thread_local(initialexec)"),
            Self::LocalExec => Some("thread_local(localexec)"),
        }
    }

    /// Returns `true` if this is any flavour of thread-local. Mirrors
    /// `GlobalValue::isThreadLocal`.
    #[inline]
    pub const fn is_thread_local(self) -> bool {
        !matches!(self, Self::NotThreadLocal)
    }
}

impl fmt::Display for ThreadLocalMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.keyword() {
            Some(s) => f.write_str(s),
            None => Ok(()),
        }
    }
}

impl FromStr for ThreadLocalMode {
    type Err = IrError;

    /// Inverse of [`Display`](fmt::Display) / [`ThreadLocalMode::keyword`]
    /// over [`VARIANTS`](Self::VARIANTS); `""` resolves to the keyword-less
    /// [`NotThreadLocal`](Self::NotThreadLocal). Note the accepted spellings
    /// are the *whole* printed forms — `thread_local(localdynamic)`, not the
    /// bare model name — because that is what
    /// [`keyword`](Self::keyword) emits (`printThreadLocalModel`,
    /// `lib/IR/AsmWriter.cpp`).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::VARIANTS
            .into_iter()
            .find(|mode| mode.keyword().unwrap_or("") == s)
            .ok_or_else(|| IrError::InvalidKeyword {
                target: "thread-local mode",
                keyword: s.to_string(),
            })
    }
}

/// Upstream provenance: the enums mirror `GlobalValue::LinkageTypes`,
/// `VisibilityTypes`, `DLLStorageClassTypes` and `ThreadLocalMode` from
/// `include/llvm/IR/GlobalValue.h`; the spellings are the AsmWriter's
/// (`lib/IR/AsmWriter.cpp`) and the lexer's (`lib/AsmParser/LLLexer.cpp`).
///
/// The tests below are **llvmkit-specific**: they are the `Display`/`FromStr`
/// drift lock, the analogue of `attribute_td_drift.rs`. Upstream cannot have
/// this bug — `LLLexer.cpp` and `AsmWriter.cpp` read the same enum, and the
/// keyword tables are generated — so there is nothing to port. llvmkit spells
/// each keyword exactly once, in the enum's own `keyword()`, and these pin
/// that parsing the printed form recovers the value for *every* variant.
#[cfg(test)]
mod tests {
    use super::*;

    /// llvmkit-specific: Display/FromStr drift lock for [`Linkage`]. The
    /// exhaustive `match` makes a new variant a compile error here, which is
    /// the prompt to extend `VARIANTS`; the count assertion then fails until
    /// it is extended.
    #[test]
    fn linkage_display_and_from_str_round_trip() {
        for linkage in Linkage::VARIANTS {
            match linkage {
                Linkage::External
                | Linkage::AvailableExternally
                | Linkage::LinkOnceAny
                | Linkage::LinkOnceOdr
                | Linkage::WeakAny
                | Linkage::WeakOdr
                | Linkage::Appending
                | Linkage::Internal
                | Linkage::Private
                | Linkage::ExternalWeak
                | Linkage::Common => {}
            }
            assert_eq!(linkage.to_string().parse::<Linkage>(), Ok(linkage));
        }
        // One entry per arm above.
        assert_eq!(Linkage::VARIANTS.len(), 11);
        // The keyword-less variant is reachable through the empty spelling.
        assert_eq!("".parse::<Linkage>(), Ok(Linkage::External));
    }

    /// llvmkit-specific: Display/FromStr drift lock for [`Visibility`].
    #[test]
    fn visibility_display_and_from_str_round_trip() {
        for visibility in Visibility::VARIANTS {
            match visibility {
                Visibility::Default | Visibility::Hidden | Visibility::Protected => {}
            }
            assert_eq!(visibility.to_string().parse::<Visibility>(), Ok(visibility));
        }
        // One entry per arm above.
        assert_eq!(Visibility::VARIANTS.len(), 3);
        assert_eq!("".parse::<Visibility>(), Ok(Visibility::Default));
    }

    /// llvmkit-specific: Display/FromStr drift lock for [`DllStorageClass`].
    #[test]
    fn dll_storage_class_display_and_from_str_round_trip() {
        for class in DllStorageClass::VARIANTS {
            match class {
                DllStorageClass::Default
                | DllStorageClass::DllImport
                | DllStorageClass::DllExport => {}
            }
            assert_eq!(class.to_string().parse::<DllStorageClass>(), Ok(class));
        }
        // One entry per arm above.
        assert_eq!(DllStorageClass::VARIANTS.len(), 3);
        assert_eq!("".parse::<DllStorageClass>(), Ok(DllStorageClass::Default));
    }

    /// llvmkit-specific: Display/FromStr drift lock for [`ThreadLocalMode`].
    /// The parenthesised models round-trip whole, since that is the form
    /// `printThreadLocalModel` prints.
    #[test]
    fn thread_local_mode_display_and_from_str_round_trip() {
        for mode in ThreadLocalMode::VARIANTS {
            match mode {
                ThreadLocalMode::NotThreadLocal
                | ThreadLocalMode::GeneralDynamic
                | ThreadLocalMode::LocalDynamic
                | ThreadLocalMode::InitialExec
                | ThreadLocalMode::LocalExec => {}
            }
            assert_eq!(mode.to_string().parse::<ThreadLocalMode>(), Ok(mode));
        }
        // One entry per arm above.
        assert_eq!(ThreadLocalMode::VARIANTS.len(), 5);
        assert_eq!(
            "".parse::<ThreadLocalMode>(),
            Ok(ThreadLocalMode::NotThreadLocal)
        );
        assert_eq!(
            "thread_local(initialexec)".parse::<ThreadLocalMode>(),
            Ok(ThreadLocalMode::InitialExec)
        );
    }

    /// llvmkit-specific: the negative half of the drift lock. An unknown
    /// keyword is an error for every member of the family, never a silent
    /// fallback to the default variant. Closest upstream: the `LLParser`
    /// entry points that reject an unrecognised keyword outright.
    #[test]
    fn unknown_global_value_keywords_are_rejected() {
        assert_eq!(
            "nosuchlinkage".parse::<Linkage>(),
            Err(IrError::InvalidKeyword {
                target: "linkage",
                keyword: "nosuchlinkage".to_string(),
            })
        );
        assert!("hiddenish".parse::<Visibility>().is_err());
        assert!("dllmaybe".parse::<DllStorageClass>().is_err());
        // The bare model name is not a printed form, so it is not accepted.
        assert!("localdynamic".parse::<ThreadLocalMode>().is_err());
    }
}
