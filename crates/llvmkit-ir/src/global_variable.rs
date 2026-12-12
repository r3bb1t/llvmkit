//! Module-level global variable. Mirrors
//! `llvm/include/llvm/IR/GlobalVariable.h` and the relevant slice of
//! `llvm/lib/IR/Globals.cpp`.
//!
//! A global variable is the IR-level equivalent of a top-level `static`
//! / `extern` symbol in C. Its *value type* (the data behind the
//! pointer) and its *handle type* (`ptr addrspace(N)`) are distinct:
//! callers reference `@g` as a pointer, but the initializer is typed
//! as the value type.
//!
//! Materialise a global through
//! [`Module::add_global`](Module::add_global) /
//! [`Module::add_global_constant`](Module::add_global_constant) /
//! [`Module::global_builder`](Module::global_builder).

use super::DebugLoc;
use super::addr_space::AddressSpace;
use super::capability::{CanMutate, Capability, CapabilityOf, Mutable, ReadOnly};
use super::comdat::ComdatRef;
use super::constant::{Constant, IsConstant};
use super::derived_types::PointerType;
use super::error::{IrError, IrResult, ValueCategoryLabel};
use super::global_value::{
    DllStorageClass, Linkage, ThreadLocalMode, Visibility, is_implicit_dso_local,
};
use super::module::{Module, ModuleBrand, ModuleRef, ModuleView, Unverified};
use super::r#type::{IrType, Type, TypeSlot, TypeSlotAccess};
use super::unnamed_addr::UnnamedAddr;
use super::value::{
    GlobalFieldKind, HasDebugLoc, HasName, IsValue, SetName, Typed, Value, ValueKindData,
    ValueSlot, ValueSlotAccess, sealed,
};
use super::value_id::GlobalId;
use crate::Branded;
use crate::support::alignment::MaybeAlign;

use super::constants::ConstantIntValue;
use super::metadata::MetadataAttachmentSet;
use super::metadata::{MetadataAttachmentKind, MetadataId, StoredBrand};
use core::cell::{Cell, RefCell};

// --------------------------------------------------------------------------
// Code model and sanitizer metadata
// --------------------------------------------------------------------------

/// Per-global code model. Mirrors `enum CodeModel::Model`
/// (`llvm/Support/CodeGen.h`), as `GlobalVariable::setCodeModel` stores it.
///
/// Distinct from [`crate::module_flags::ModuleFlagKey::CodeModel`], which
/// merely *names* the `"Code Model"` module flag; these are its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CodeModel {
    Tiny,
    Small,
    Kernel,
    Medium,
    Large,
}

impl CodeModel {
    /// The `.ll` spelling, as `AssemblyWriter::printGlobal` writes it inside
    /// `code_model "..."`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Small => "small",
            Self::Kernel => "kernel",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    /// Read a spelling back. Mirrors the chain in
    /// `LLParser::parseOptionalCodeModel`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "tiny" => Self::Tiny,
            "small" => Self::Small,
            "kernel" => Self::Kernel,
            "medium" => Self::Medium,
            "large" => Self::Large,
            _ => return None,
        })
    }
}

impl core::fmt::Display for CodeModel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

/// The sanitizer opt-outs and opt-ins a global may carry. Mirrors
/// `GlobalValue::SanitizerMetadata` (`llvm/IR/GlobalValue.h`).
///
/// Upstream keeps a presence bit on the `GlobalValue` and the payload in a
/// side table on the context, with a documented dangling-reference hazard its
/// by-value setter exists to dodge. That shape is a C++ allocation artifact,
/// not semantics, so here it is one honest `Option<SanitizerMetadata>` on the
/// global (annex A13). Every field is a storage bool — the flag *is* the
/// datum — so the selector-bool rule does not apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SanitizerMetadata {
    pub no_address: bool,
    pub no_hwaddress: bool,
    pub memtag: bool,
    pub is_dyn_init: bool,
}

// --------------------------------------------------------------------------
// Storage payload
// --------------------------------------------------------------------------

/// Lifetime-free payload for a global variable. Stored in the value
/// arena under `ValueKindData::GlobalVariable`. Mirrors the data
/// portion of `class GlobalVariable` in `IR/GlobalVariable.h`.
#[derive(Debug)]
pub(super) struct GlobalVariableData {
    /// Type of the data the global holds (the *pointee* type). The
    /// outer [`crate::value::ValueData::ty`] is the *pointer* type
    /// (`ptr addrspace(N)`).
    pub(super) value_type: TypeSlot,
    pub(super) address_space: AddressSpace,
    pub(super) is_constant: bool,
    pub(super) externally_initialized: Cell<bool>,
    pub(super) initializer: Cell<Option<ValueSlot>>,
    pub(super) linkage: Cell<Linkage>,
    /// `GlobalValue::IsDSOLocal`. See [`GlobalVariable::is_dso_local`].
    dso_local: Cell<bool>,
    pub(super) visibility: Cell<Visibility>,
    pub(super) dll_storage_class: Cell<DllStorageClass>,
    pub(super) thread_local_mode: Cell<ThreadLocalMode>,
    pub(super) unnamed_addr: Cell<UnnamedAddr>,
    pub(super) align: Cell<MaybeAlign>,
    pub(super) section: RefCell<Option<String>>,
    pub(super) partition: RefCell<Option<String>>,
    /// Comdat name (no leading `$`). The actual `ComdatData` lives in
    /// the owning module's comdat storage.
    pub(super) comdat: RefCell<Option<String>>,
    pub(super) code_model: Cell<Option<CodeModel>>,
    pub(super) sanitizer_metadata: Cell<Option<SanitizerMetadata>>,
    pub(super) metadata: RefCell<MetadataAttachmentSet<StoredBrand>>,
}

// Construction goes through `GlobalBuilder::into_data`.

impl GlobalVariableData {
    pub(super) fn is_dso_local(&self) -> bool {
        self.dso_local.get()
    }
}

impl<B: ModuleBrand> Module<B, Unverified> {
    /// Set the DSO-local bit of a global in this module.
    pub fn set_global_dso_local(&mut self, id: GlobalId<B>, dso_local: bool) -> IrResult<()> {
        let global = self.try_view(id).ok_or(IrError::ForeignValueId)?;
        if global.is_dso_local() == dso_local {
            return self.core_ref().require_coherent();
        }
        let edit = self.core_ref().begin_semantic_edit()?;
        global.data().dso_local.set(dso_local);
        edit.complete();
        Ok(())
    }
}

// --------------------------------------------------------------------------
// Public handle
// --------------------------------------------------------------------------

/// Module-level global variable handle. Mirrors `GlobalVariable *`
/// in upstream LLVM.
///
/// The handle's [`Typed`] / [`Value::ty`] is the *pointer* type
/// (`ptr addrspace(N)`). Use [`Self::value_type`] to obtain the type
/// of the stored data, and [`Self::initializer`] to read the
/// initializer when one is present.
///
/// `C` is the handle's [`Capability`] (D8): a global viewed through an
/// unverified module is [`Mutable`]; one viewed through a verified module is
/// [`ReadOnly`] and has no setters.
#[derive(Branded)]
pub struct GlobalVariable<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    /// Cached pointer type id (`ptr addrspace(N)`).
    ty: TypeSlot,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for GlobalVariable<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> GlobalVariable<'ctx, B, C> {
    #[inline]
    pub(super) fn from_parts_unchecked<M>(id: ValueSlot, module: M, ty: TypeSlot) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
            ty,
        }
    }

    /// Widen to the erased [`Value`] handle, at the same capability.
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.ty)
    }

    /// This global at [`ReadOnly`]. Always sound — reading
    /// is a subset of mutating.
    #[inline]
    pub fn read_only(self) -> GlobalVariable<'ctx, B, crate::ReadOnly> {
        GlobalVariable {
            id: self.id,
            module: self.module.read_only(),
            ty: self.ty,
        }
    }

    /// Storable, module-tagged [`GlobalId`] for this global (0.0.4),
    /// resolvable via [`Module::view`](crate::Module::view) /
    /// [`Module::try_view`](crate::Module::try_view).
    #[inline]
    pub fn id(self) -> GlobalId<B> {
        GlobalId::from_raw(self.module.id(), self.id)
    }

    /// Widen to the erased [`Constant`] handle. Globals are
    /// constants in the LLVM sense (their *address* is the constant);
    /// this lets them appear in initializers of other globals or as
    /// `ConstantExpr` operands.
    #[inline]
    pub fn as_constant(self) -> Constant<'ctx, B, C> {
        Constant::from_parts(Value::from_parts(self.id, self.module, self.ty))
    }

    /// View this global as a pointer-typed constant reference. Mirrors
    /// `GlobalValue::getType`: the global's stored value type is separate from
    /// the `ptr addrspace(N)` type used when its address appears as a constant.
    #[inline]
    pub fn as_global_constant_ptr(self) -> Constant<'ctx, B, C> {
        let module = self.module.module();
        let ptr_ty = module
            .ptr_type::<B>(self.address_space())
            .as_type()
            .slot_trusting_same_module();
        let id = module
            .context()
            .intern_constant_global_value_ref(ptr_ty, self.id);
        Constant::from_parts(Value::from_parts(id, self.module, ptr_ty))
    }

    /// A `ptr`-typed constant pointing `off` bytes into this global, printed as
    /// `getelementptr inbounds (i8, ptr @<self>, i64 off)`.
    ///
    /// For the common byte-offset-into-global case, this materialises a compact
    /// special GEP-offset constant. Use the represented `ConstantExpr`
    /// constructors when you need a parser-needed LLVM constant-expression form
    /// outside this byte-offset helper. `off == 0` is equivalent to
    /// [`Self::as_constant`] but always prints the gep form; prefer
    /// `as_constant` for the zero case.
    pub fn as_global_constant_ptr_offset(
        self,
        off: i64,
        addr_space: AddressSpace,
    ) -> Constant<'ctx, B, C> {
        let module = self.module.module();
        let ptr_ty = module
            .ptr_type::<B>(addr_space)
            .as_type()
            .slot_trusting_same_module();
        let id = module
            .context()
            .intern_constant_gep_offset(ptr_ty, self.id, off);
        Constant::from_parts(Value::from_parts(id, self.module, ptr_ty))
    }

    /// A `ptr`-typed constant pointing `off` bytes into this global, preserving
    /// this global's address space in both the GEP result and pointer operand.
    pub fn ptr_offset(self, off: i64) -> Constant<'ctx, B, C> {
        let module = self.module.module();
        let ptr_ty = module
            .ptr_type::<B>(self.address_space())
            .as_type()
            .slot_trusting_same_module();
        let id = module
            .context()
            .intern_constant_gep_offset(ptr_ty, self.id, off);
        Constant::from_parts(Value::from_parts(id, self.module, ptr_ty))
    }

    /// An `i64` constant equal to `self_addr - other_addr`, printed as the
    /// const-expr `sub (i64 ptrtoint (ptr @self to i64), i64 ptrtoint (ptr
    /// @other to i64))`.
    ///
    /// This specialised symbol-delta constant materialises the two-symbol
    /// difference form needed to bake a link-time delta into a global
    /// initializer; it is separate from the represented parser-needed
    /// `ConstantExpr` opcode subset. lld resolves the subtraction at link time,
    /// so the delta is a real constant in the image without either absolute
    /// address being known at emit time. Use it to express an address as
    /// store `real.try_delta_from(anchor)?` in a data global and add it to
    /// `ptrtoint @anchor` at the use site. Both globals must be defined symbols
    /// in the final image.
    pub fn try_delta_from<OtherCapability: Capability>(
        self,
        other: GlobalVariable<'ctx, B, OtherCapability>,
    ) -> IrResult<ConstantIntValue<'ctx, i64, B, C>> {
        // Boundary: the caller's other global, admitted against this global's
        // module before its slot is interned into a constant here.
        let other_id = other.slot_in(self.module.id())?;
        let module = self.module.module();
        let i64_ty = module.i64_type::<B>().as_type().slot_trusting_same_module();
        let id = module
            .context()
            .intern_constant_symbol_delta(i64_ty, self.id, other_id);
        Ok(ConstantIntValue::<i64, B, C>::from_parts_typed(
            Constant::from_parts(Value::from_parts(id, self.module, i64_ty)),
        ))
    }

    /// An `i64` constant equal to `(self_addr - other_addr) + addend`, printed
    /// as `add (i64 sub (i64 ptrtoint(@real), i64 ptrtoint(@anchor)),
    /// i64 K)` -- the encrypted-delta form.
    pub fn try_delta_from_plus<OtherCapability: Capability>(
        self,
        other: GlobalVariable<'ctx, B, OtherCapability>,
        addend: i64,
    ) -> IrResult<ConstantIntValue<'ctx, i64, B, C>> {
        // Boundary: the caller's other global, admitted against this global's
        // module before its slot is interned into a constant here.
        let other_id = other.slot_in(self.module.id())?;
        let module = self.module.module();
        let i64_ty = module.i64_type::<B>().as_type().slot_trusting_same_module();
        let id = module
            .context()
            .intern_constant_symbol_delta_plus(i64_ty, self.id, other_id, addend);
        Ok(ConstantIntValue::<i64, B, C>::from_parts_typed(
            Constant::from_parts(Value::from_parts(id, self.module, i64_ty)),
        ))
    }

    fn data(self) -> &'ctx GlobalVariableData {
        match &self.module.value_data(self.id).kind {
            ValueKindData::GlobalVariable(g) => g,
            _ => unreachable!("GlobalVariable handle invariant: ValueKindData::GlobalVariable"),
        }
    }

    /// Owning module (borrowed for the lifetime of the handle).
    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.module.module())
    }

    /// Pointer type (`ptr addrspace(N)`) of `@<name>`.
    #[inline]
    pub fn ty(self) -> PointerType<'ctx, crate::SpaceDyn, B, C> {
        PointerType::new(self.ty, self.module)
    }

    /// Type of the stored data (the *pointee* type). Mirrors
    /// `GlobalValue::getValueType`.
    #[inline]
    pub fn value_type(self) -> Type<'ctx, B, C> {
        Type::new(self.data().value_type, self.module)
    }

    /// Address space of the global. Mirrors
    /// `GlobalValue::getAddressSpace`.
    #[inline]
    pub fn address_space(self) -> AddressSpace {
        self.data().address_space
    }

    /// Symbol name (without the leading `@`); [`None`] for an unnamed global,
    /// which the printer numbers. Mirrors `Value::getName`, which answers the
    /// empty string there.
    #[inline]
    pub fn name(self) -> Option<String> {
        self.as_erased().name()
    }

    /// Rename this global through its module's symbol table. Mirrors
    /// `Value::setName` on a `GlobalVariable`: a name another global value
    /// holds is uniqued (`name.1`, or `name1` on an NVPTX module).
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidValueName`] for a name containing a NUL byte, which
    /// `Value::setNameImpl` asserts against; the global keeps its name.
    ///
    /// # Panics
    ///
    /// Panics if `module_token` is not this global's module — reachable with
    /// two modules of one brand, such as two [`Module::dynamic`] values.
    pub fn set_name<Name>(
        self,
        module_token: &'ctx Module<B, Unverified>,
        name: Name,
    ) -> IrResult<()>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.as_erased().set_name(module_token, name)
    }

    /// Leave this global unnamed. Mirrors `Value::setName("")`.
    ///
    /// # Panics
    ///
    /// Panics if `module_token` is not this global's module — reachable with
    /// two modules of one brand, such as two [`Module::dynamic`] values.
    pub fn clear_name(self, module_token: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.as_erased().clear_name(module_token);
    }

    /// `true` if this was declared with `constant` (vs `global`).
    /// Mirrors `GlobalVariable::isConstant`.
    #[inline]
    pub fn is_constant(self) -> bool {
        self.data().is_constant
    }

    /// Whether the global has an `externally_initialized` marker.
    /// Mirrors `GlobalVariable::isExternallyInitialized`.
    #[inline]
    pub fn is_externally_initialized(self) -> bool {
        self.data().externally_initialized.get()
    }

    /// `true` if the global has an initializer attached. Globals
    /// without an initializer are *declarations*; with one they are
    /// *definitions*. Mirrors `GlobalVariable::hasInitializer`.
    #[inline]
    pub fn has_initializer(self) -> bool {
        self.data().initializer.get().is_some()
    }

    /// Whether the global has an initializer that every other instance of it
    /// is guaranteed to share. Mirrors `GlobalVariable::hasDefinitiveInitializer`:
    /// the initializer of an interposable global may change to something
    /// arbitrary at link time, and that of an `externally_initialized` one at
    /// run time before C++ initializers are evaluated.
    pub fn has_definitive_initializer(self) -> bool {
        self.has_initializer()
            && !crate::constant_fold::global_is_interposable(self.module(), self.id)
            && !self.is_externally_initialized()
    }

    /// Initializer constant, if any. Mirrors
    /// `GlobalVariable::getInitializer`.
    pub fn initializer(self) -> Option<Constant<'ctx, B, C>> {
        let id = self.data().initializer.get()?;
        let value_data = self.module.value_data(id);
        Some(Constant::from_parts(Value::from_parts(
            id,
            self.module,
            value_data.ty,
        )))
    }

    /// Set the initializer. Mirrors `GlobalVariable::setInitializer`.
    ///
    /// Errors with [`IrError::ForeignValueId`] when `init` was minted by
    /// another module, and with [`IrError::TypeIdentityMismatch`] when its
    /// type is not the global's value type; either way the existing
    /// initializer stays. The brand `B` keeps out, at compile time, a constant
    /// from a module with a *different* brand; two modules that share a brand
    /// (`DynBrand`, or a re-issued named brand) are told apart only by the
    /// module tag, which is checked first.
    pub fn set_initializer<Init>(
        self,
        _module: &'ctx Module<B, Unverified>,
        init: Init,
    ) -> IrResult<()>
    where
        Init: IsConstant<'ctx, B>,
        C: CanMutate,
    {
        let constant = init.as_constant();
        // Admitted before the type comparison below, which reads the
        // constant's type slot against this module's arena.
        let initializer = constant.slot_in(self.module.id())?;
        if constant.ty().slot_trusting_same_module() != self.data().value_type {
            let value_ty = self.value_type();
            return Err(IrError::TypeIdentityMismatch {
                expected: value_ty.rendered(),
                got: constant.ty().rendered(),
            });
        }
        self.retarget_initializer_use(Some(initializer));
        self.data().initializer.set(Some(initializer));
        Ok(())
    }

    /// Clear the initializer.
    pub fn clear_initializer(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.retarget_initializer_use(None);
        self.data().initializer.set(None);
    }

    /// Keep the initializer's reverse use edge in step with the cell.
    fn retarget_initializer_use(self, new: Option<ValueSlot>)
    where
        C: CanMutate,
    {
        self.module.module().context().retarget_global_field_use(
            self.id,
            GlobalFieldKind::Initializer,
            self.data().initializer.get(),
            new,
        );
    }

    /// Linkage. Mirrors `GlobalValue::getLinkage`.
    #[inline]
    pub fn linkage(self) -> Linkage {
        self.data().linkage.get()
    }

    /// Whether the global resolves within its own linkage unit. Mirrors
    /// `GlobalValue::isDSOLocal`: one bit, which `dso_local` and
    /// [`Module::set_global_dso_local`] sets, and [`Self::set_linkage`] and
    /// [`Self::set_visibility`] set too when [`Self::is_implicit_dso_local`]
    /// holds.
    #[inline]
    pub fn is_dso_local(self) -> bool {
        self.data().is_dso_local()
    }

    /// Mirrors `GlobalValue::isImplicitDSOLocal`: a local linkage, or a
    /// visibility other than the default on any linkage but `extern_weak`.
    #[inline]
    pub fn is_implicit_dso_local(self) -> bool {
        is_implicit_dso_local(self.linkage(), self.visibility())
    }

    /// Update the linkage. Mirrors `GlobalValue::setLinkage`: a local linkage
    /// resets the visibility and the DLL storage class to their defaults, and
    /// a linkage under which the global is implicitly DSO-local sets
    /// [`Self::is_dso_local`].
    #[inline]
    pub fn set_linkage(self, _module: &'ctx Module<B, Unverified>, linkage: Linkage)
    where
        C: CanMutate,
    {
        if linkage.is_local() {
            self.data().visibility.set(Visibility::Default);
            self.data().dll_storage_class.set(DllStorageClass::Default);
        }
        self.data().linkage.set(linkage);
        if self.is_implicit_dso_local() {
            self.data().dso_local.set(true);
        }
    }

    /// Visibility. Mirrors `GlobalValue::getVisibility`.
    #[inline]
    pub fn visibility(self) -> Visibility {
        self.data().visibility.get()
    }

    /// Update visibility. Mirrors `GlobalValue::setVisibility`, which sets
    /// [`Self::is_dso_local`] when the visibility makes the global implicitly
    /// DSO-local. Its assertion that a local linkage keeps the default
    /// visibility is not ported as a crash: the visibility is stored as given.
    #[inline]
    pub fn set_visibility(self, _module: &'ctx Module<B, Unverified>, vis: Visibility)
    where
        C: CanMutate,
    {
        self.data().visibility.set(vis);
        if self.is_implicit_dso_local() {
            self.data().dso_local.set(true);
        }
    }

    /// DLL storage class. Mirrors `GlobalValue::getDLLStorageClass`.
    #[inline]
    pub fn dll_storage_class(self) -> DllStorageClass {
        self.data().dll_storage_class.get()
    }

    /// Update DLL storage class. Mirrors
    /// `GlobalValue::setDLLStorageClass`.
    #[inline]
    pub fn set_dll_storage_class(self, _module: &'ctx Module<B, Unverified>, cls: DllStorageClass)
    where
        C: CanMutate,
    {
        self.data().dll_storage_class.set(cls);
    }

    /// Thread-local mode. Mirrors `GlobalValue::getThreadLocalMode`.
    #[inline]
    pub fn thread_local_mode(self) -> ThreadLocalMode {
        self.data().thread_local_mode.get()
    }

    /// Update thread-local mode. Mirrors
    /// `GlobalValue::setThreadLocalMode`.
    #[inline]
    pub fn set_thread_local_mode(self, _module: &'ctx Module<B, Unverified>, tlm: ThreadLocalMode)
    where
        C: CanMutate,
    {
        self.data().thread_local_mode.set(tlm);
    }

    /// Unnamed-addr marker. Mirrors `GlobalValue::getUnnamedAddr`.
    #[inline]
    pub fn unnamed_addr(self) -> UnnamedAddr {
        self.data().unnamed_addr.get()
    }

    /// Update unnamed-addr marker. Mirrors
    /// `GlobalValue::setUnnamedAddr`.
    #[inline]
    pub fn set_unnamed_addr(self, _module: &'ctx Module<B, Unverified>, value: UnnamedAddr)
    where
        C: CanMutate,
    {
        self.data().unnamed_addr.set(value);
    }

    /// Required alignment, if any. Mirrors `GlobalValue::getAlign`.
    #[inline]
    pub fn align(self) -> MaybeAlign {
        self.data().align.get()
    }

    /// Set or clear the alignment. Mirrors `GlobalValue::setAlignment`.
    #[inline]
    pub fn set_align(self, _module: &'ctx Module<B, Unverified>, align: MaybeAlign)
    where
        C: CanMutate,
    {
        self.data().align.set(align);
    }

    /// `true` if the global has been pinned to a custom section.
    /// Mirrors `GlobalValue::hasSection`.
    #[inline]
    pub fn has_section(self) -> bool {
        self.data().section.borrow().is_some()
    }

    /// Section name, if set. Mirrors `GlobalValue::getSection`.
    pub fn section(self) -> Option<String> {
        self.data().section.borrow().clone()
    }

    /// Set the section. Mirrors `GlobalValue::setSection`.
    pub fn set_section<S>(self, _module: &'ctx Module<B, Unverified>, section: S)
    where
        S: Into<String>,
        C: CanMutate,
    {
        *self.data().section.borrow_mut() = Some(section.into());
    }

    /// Clear the section.
    pub fn clear_section(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        *self.data().section.borrow_mut() = None;
    }

    /// Partition name, if set. Mirrors
    /// `GlobalValue::getPartition`.
    pub fn partition(self) -> Option<String> {
        self.data().partition.borrow().clone()
    }

    /// The per-global code model, if one is set. Mirrors
    /// `GlobalVariable::getCodeModel`.
    pub fn code_model(self) -> Option<CodeModel> {
        self.data().code_model.get()
    }

    /// Set the code model. Mirrors `GlobalVariable::setCodeModel`.
    pub fn set_code_model(self, _module: &'ctx Module<B, Unverified>, model: CodeModel)
    where
        C: CanMutate,
    {
        self.data().code_model.set(Some(model));
    }

    /// Clear the code model.
    pub fn clear_code_model(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.data().code_model.set(None);
    }

    /// The sanitizer metadata, if any. Mirrors
    /// `GlobalValue::getSanitizerMetadata` paired with
    /// `hasSanitizerMetadata` — upstream needs both because the payload lives
    /// in a context side table; the `Option` is the same question asked once.
    pub fn sanitizer_metadata(self) -> Option<SanitizerMetadata> {
        self.data().sanitizer_metadata.get()
    }

    /// Set the sanitizer metadata. Mirrors
    /// `GlobalValue::setSanitizerMetadata`.
    pub fn set_sanitizer_metadata(
        self,
        _module: &'ctx Module<B, Unverified>,
        metadata: SanitizerMetadata,
    ) where
        C: CanMutate,
    {
        self.data().sanitizer_metadata.set(Some(metadata));
    }

    /// Drop the sanitizer metadata. Mirrors
    /// `GlobalValue::removeSanitizerMetadata`.
    pub fn clear_sanitizer_metadata(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.data().sanitizer_metadata.set(None);
    }

    /// Whether the global is memory-tagged. Mirrors
    /// `GlobalValue::isTagged`.
    pub fn is_tagged(self) -> bool {
        self.sanitizer_metadata().is_some_and(|m| m.memtag)
    }

    /// Set the partition. Mirrors
    /// `GlobalValue::setPartition`.
    pub fn set_partition<P>(self, _module: &'ctx Module<B, Unverified>, partition: P)
    where
        P: Into<String>,
        C: CanMutate,
    {
        *self.data().partition.borrow_mut() = Some(partition.into());
    }

    /// Clear the partition.
    pub fn clear_partition(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        *self.data().partition.borrow_mut() = None;
    }

    /// Toggle the `externally_initialized` marker. Mirrors
    /// `GlobalVariable::setExternallyInitialized`.
    #[inline]
    pub fn set_externally_initialized(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.data().externally_initialized.set(true);
    }

    /// Clearing twin of
    /// [`set_externally_initialized`](Self::set_externally_initialized).
    #[inline]
    pub fn clear_externally_initialized(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.data().externally_initialized.set(false);
    }

    /// Comdat reference, if attached, at this global's capability. Mirrors
    /// `GlobalValue::getComdat`.
    pub fn comdat(self) -> Option<ComdatRef<'ctx, B, C>> {
        let name = self.data().comdat.borrow().clone()?;
        self.module.comdat(&name)
    }

    /// Attach a comdat. The comdat must already exist in the owning module
    /// (use [`Module::get_or_insert_comdat`](crate::Module::get_or_insert_comdat)
    /// to materialise one). The brand on [`ComdatRef`] keeps out, at compile
    /// time, a comdat of a module with a *different* brand; two modules that
    /// share a brand (`DynBrand`, or a re-issued named brand) are told apart
    /// by the module tag, so a comdat another module minted is refused with
    /// [`IrError::ForeignComdat`] and the attachment stays as it was. Only the
    /// comdat's name is read, so a comdat of any capability is accepted.
    pub fn set_comdat<ComdatCapability: Capability>(
        self,
        _module: &'ctx Module<B, Unverified>,
        comdat: ComdatRef<'ctx, B, ComdatCapability>,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        // Boundary: the caller's comdat, admitted against this global's module
        // before its name is stored.
        let name = comdat.name_in(self.module.id())?;
        *self.data().comdat.borrow_mut() = Some(name.to_owned());
        Ok(())
    }

    /// Clear the attached comdat.
    pub fn clear_comdat(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        *self.data().comdat.borrow_mut() = None;
    }

    pub fn metadata(self) -> MetadataAttachmentSet<B> {
        MetadataAttachmentSet::from_stored(&self.data().metadata.borrow())
    }

    /// Crate-internal: the stored attachment set, for the printer and the
    /// verifier, which already work inside the owning module.
    pub(crate) fn metadata_stored(
        self,
    ) -> core::cell::Ref<'ctx, MetadataAttachmentSet<StoredBrand>> {
        self.data().metadata.borrow()
    }

    /// Set or replace one metadata attachment.
    ///
    /// `Err(IrError::ForeignMetadataId)` when `id` was minted by another
    /// module — the module token proves *which* module may be mutated, and the
    /// id's tag is what proves the node belongs to it.
    pub fn set_metadata(
        self,
        module: &'ctx Module<B, Unverified>,
        kind: MetadataAttachmentKind,
        id: MetadataId<B>,
    ) -> IrResult<()>
    where
        C: CanMutate,
    {
        let id = id.into_stored(module.id())?;
        self.data().metadata.borrow_mut().insert(kind, id);
        Ok(())
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> core::fmt::Display for GlobalVariable<'ctx, B, C> {
    /// Print the full definition line `@name = <linkage> global <type>
    /// <init>, ...`, exactly as it appears in module output. Matches the
    /// module-level sibling handles [`GlobalAlias`](crate::GlobalAlias) and
    /// [`GlobalIfunc`](crate::GlobalIfunc), which likewise print their
    /// definition rather than their operand form.
    ///
    /// To print the global the way it appears as an instruction operand
    /// (`ptr @name`), go through [`GlobalVariable::as_erased`] instead.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::asm_writer::fmt_global(f, *self)
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for GlobalVariable<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IsValue<'ctx, B> for GlobalVariable<'ctx, B, C> {
    #[inline]
    fn as_erased(self) -> Value<'ctx, B, C> {
        GlobalVariable::as_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(GlobalVariable);
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IsConstant<'ctx, B>
    for GlobalVariable<'ctx, B, C>
{
    #[inline]
    fn as_constant(self) -> Constant<'ctx, B, C> {
        GlobalVariable::as_constant(self)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> Typed<'ctx, B> for GlobalVariable<'ctx, B, C> {
    #[inline]
    fn ty(self) -> Type<'ctx, B, C> {
        Type::new(self.ty, self.module)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> HasName<'ctx, B> for GlobalVariable<'ctx, B, C> {
    fn name(self) -> Option<String> {
        self.as_erased().name()
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: CanMutate> SetName<'ctx, B> for GlobalVariable<'ctx, B, C> {
    #[inline]
    fn set_name<Name>(self, module_token: &'ctx Module<B, Unverified>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        GlobalVariable::set_name(self, module_token, name)
    }
    #[inline]
    fn clear_name(self, module_token: &'ctx Module<B, Unverified>) {
        GlobalVariable::clear_name(self, module_token);
    }
}
impl<B: ModuleBrand + 'static, C: Capability> HasDebugLoc for GlobalVariable<'_, B, C> {
    fn debug_loc(self) -> Option<DebugLoc> {
        None
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<GlobalVariable<'ctx, B, C>>
    for Value<'ctx, B, C>
{
    #[inline]
    fn from(g: GlobalVariable<'ctx, B, C>) -> Self {
        g.as_erased()
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<GlobalVariable<'ctx, B, C>>
    for Constant<'ctx, B, C>
{
    #[inline]
    fn from(g: GlobalVariable<'ctx, B, C>) -> Self {
        g.as_constant()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Value<'ctx, B, C>>
    for GlobalVariable<'ctx, B, C>
{
    type Error = IrError;
    fn try_from(v: Value<'ctx, B, C>) -> IrResult<Self> {
        match &v.data().kind {
            ValueKindData::GlobalVariable(_) => Ok(Self {
                // Internal: a re-wrap that keeps `v`'s own module.
                id: v.slot_trusting_same_module(),
                module: v.module,
                ty: v.ty().slot_trusting_same_module(),
            }),
            other => {
                let got = crate::value::category_label_for_kind(other);
                Err(IrError::ValueCategoryMismatch {
                    expected: ValueCategoryLabel::GlobalVariable,
                    got,
                })
            }
        }
    }
}

// --------------------------------------------------------------------------
// Builder
// --------------------------------------------------------------------------

/// Chainable builder for adding a [`GlobalVariable`] to a module.
/// Mirrors the configurable form of `GlobalVariable::GlobalVariable`
/// in `lib/IR/Globals.cpp`. Materialise via [`Self::build`].
///
/// Constructed by
/// [`Module::global_builder`](Module::global_builder).
#[derive(Branded)]
#[branded(Debug)]
pub struct GlobalBuilder<'ctx, B: ModuleBrand> {
    module: ModuleRef<'ctx, B>,
    name: String,
    /// Kept as the caller's handle, not its slot, at `ReadOnly`: a type of
    /// any capability is accepted, `build` admits it through the checked
    /// door, and only then does its slot enter this module. Re-minting it at
    /// this module before admission would skip the foreign-module check.
    value_type: Type<'ctx, B, ReadOnly>,
    address_space: AddressSpace,
    is_constant: bool,
    externally_initialized: bool,
    /// Kept as the caller's handle for the same reason, at `ReadOnly`: an
    /// initializer of any capability is accepted, and `build` admits it.
    initializer: Option<Constant<'ctx, B, ReadOnly>>,
    linkage: Linkage,
    dso_local: bool,
    visibility: Visibility,
    dll_storage_class: DllStorageClass,
    thread_local_mode: ThreadLocalMode,
    unnamed_addr: UnnamedAddr,
    align: MaybeAlign,
    section: Option<String>,
    partition: Option<String>,
    /// Kept as the caller's handle for the same reason, at `ReadOnly`: a
    /// comdat of any capability is accepted, and `build` admits it before its
    /// name is stored.
    comdat: Option<ComdatRef<'ctx, B, ReadOnly>>,
}

impl<'ctx, B: ModuleBrand + 'ctx> GlobalBuilder<'ctx, B> {
    pub(super) fn new<M, N, T>(module: M, name: N, value_type: T) -> Self
    where
        M: Into<ModuleRef<'ctx, B>>,
        N: Into<String>,
        T: IrType<'ctx, B>,
    {
        let module = module.into();
        Self {
            module,
            name: name.into(),
            value_type: value_type.as_type().read_only(),
            // `GlobalVariable::GlobalVariable`: with no address space given,
            // `M.getDataLayout().getDefaultGlobalsAddressSpace()`.
            address_space: module.module().data_layout().default_globals_addr_space(),
            is_constant: false,
            externally_initialized: false,
            initializer: None,
            linkage: Linkage::External,
            dso_local: false,
            visibility: Visibility::Default,
            dll_storage_class: DllStorageClass::Default,
            thread_local_mode: ThreadLocalMode::NotThreadLocal,
            unnamed_addr: UnnamedAddr::None,
            align: MaybeAlign::default(),
            section: None,
            partition: None,
            comdat: None,
        }
    }

    /// Mark as `constant` (vs `global`). Mirrors
    /// `GlobalVariable::setConstant`. Default is a mutable `global`.
    #[must_use]
    pub fn constant(mut self) -> Self {
        self.is_constant = true;
        self
    }

    /// Address space. Mirrors the `AddressSpace` ctor argument; without it the
    /// global takes the data layout's default globals address space, as of
    /// when this builder was made.
    #[must_use]
    pub fn address_space(mut self, addrspace: AddressSpace) -> Self {
        self.address_space = addrspace;
        self
    }

    /// Linkage. Mirrors the `Linkage` ctor argument.
    #[must_use]
    pub fn linkage(mut self, linkage: Linkage) -> Self {
        self.linkage = linkage;
        self
    }

    /// Mark the global `dso_local`, as `GlobalValue::setDSOLocal(true)` does.
    /// A local linkage or a hidden or protected visibility sets the bit
    /// anyway ([`GlobalVariable::is_implicit_dso_local`]).
    #[must_use]
    pub fn dso_local(mut self, dso_local: bool) -> Self {
        self.dso_local = dso_local;
        self
    }

    /// Visibility. Mirrors `GlobalValue::setVisibility`.
    #[must_use]
    pub fn visibility(mut self, vis: Visibility) -> Self {
        self.visibility = vis;
        self
    }

    /// DLL storage class. Mirrors
    /// `GlobalValue::setDLLStorageClass`.
    #[must_use]
    pub fn dll_storage_class(mut self, cls: DllStorageClass) -> Self {
        self.dll_storage_class = cls;
        self
    }

    /// Thread-local mode. Mirrors
    /// `GlobalVariable::setThreadLocalMode`.
    #[must_use]
    pub fn thread_local_mode(mut self, tlm: ThreadLocalMode) -> Self {
        self.thread_local_mode = tlm;
        self
    }

    /// Unnamed-addr marker. Mirrors
    /// `GlobalValue::setUnnamedAddr`.
    #[must_use]
    pub fn unnamed_addr(mut self, value: UnnamedAddr) -> Self {
        self.unnamed_addr = value;
        self
    }

    /// Alignment. Mirrors `GlobalValue::setAlignment`.
    #[must_use]
    pub fn align(mut self, align: MaybeAlign) -> Self {
        self.align = align;
        self
    }

    /// Section name. Mirrors `GlobalValue::setSection`.
    pub fn section<Section>(mut self, section: Section) -> Self
    where
        Section: Into<String>,
    {
        self.section = Some(section.into());
        self
    }

    /// Partition name. Mirrors `GlobalValue::setPartition`.
    pub fn partition<Partition>(mut self, partition: Partition) -> Self
    where
        Partition: Into<String>,
    {
        self.partition = Some(partition.into());
        self
    }

    /// Attach a comdat. The brand on [`ComdatRef`] keeps out a comdat of a
    /// module with a *different* brand at compile time; one minted by another
    /// module that shares the brand is refused by [`build`](Self::build) with
    /// [`IrError::ForeignComdat`]. A comdat of any capability is accepted.
    #[must_use]
    pub fn comdat<C: Capability>(mut self, comdat: ComdatRef<'ctx, B, C>) -> Self {
        self.comdat = Some(comdat.read_only());
        self
    }

    /// Mark as `externally_initialized`. Mirrors
    /// `GlobalVariable::setExternallyInitialized`. Default off.
    #[must_use]
    pub fn externally_initialized(mut self) -> Self {
        self.externally_initialized = true;
        self
    }

    /// Attach an initializer.
    ///
    /// The builder keeps the constant's handle, which [`build`](Self::build)
    /// checks belongs to this module. Callers are responsible for supplying
    /// an initializer whose type matches the global's value type (the
    /// higher-level `Module::add_global` derives the value type from the
    /// initializer, so they always agree by construction).
    pub fn initializer<C: IsConstant<'ctx, B>>(mut self, init: C) -> Self {
        self.initializer = Some(init.as_constant().read_only());
        self
    }

    /// Materialise the global, returning its storable [`GlobalId`]. Mirrors
    /// the second `GlobalVariable::GlobalVariable(Module &M, ...)` ctor.
    /// Resolve the id back into a borrowing [`GlobalVariable`] with
    /// [`Module::view`](crate::Module::view).
    ///
    /// Errors with [`IrError::ForeignType`] when the value type, with
    /// [`IrError::ForeignValueId`] when the initializer, and with
    /// [`IrError::ForeignComdat`] when the comdat, was minted by another
    /// module sharing this brand; nothing is installed.
    pub fn build(self) -> IrResult<GlobalId<B>> {
        // Each handle's slot names a different type or value — or nothing — in
        // another module's arena, and a comdat's name a different comdat or
        // none, so all three are admitted before anything is installed.
        let owner = self.module.id();
        let value_type = self.value_type.slot_in(owner)?;
        let initializer = self
            .initializer
            .map(|constant| constant.slot_in(owner))
            .transpose()?;
        let comdat = self
            .comdat
            .map(|comdat| comdat.name_in(owner).map(str::to_owned))
            .transpose()?;
        let module = self.module;
        let (name, data, address_space) = self.into_data(value_type, initializer, comdat);
        module
            .install_global_variable(name, data, address_space)
            .map(|g| g.id())
    }

    /// Lower the builder to its storage payload, holding what `build`
    /// admitted rather than anything read off the handles again.
    fn into_data(
        self,
        value_type: TypeSlot,
        initializer: Option<ValueSlot>,
        comdat: Option<String>,
    ) -> (String, GlobalVariableData, AddressSpace) {
        let GlobalBuilder {
            module: _,
            name,
            value_type: _,
            address_space,
            is_constant,
            externally_initialized,
            initializer: _,
            linkage,
            dso_local,
            visibility,
            dll_storage_class,
            thread_local_mode,
            unnamed_addr,
            align,
            section,
            partition,
            comdat: _,
        } = self;
        let data = GlobalVariableData {
            value_type,
            address_space,
            is_constant,
            externally_initialized: Cell::new(externally_initialized),
            initializer: Cell::new(initializer),
            linkage: Cell::new(linkage),
            // The bit the constructor's `setLinkage` and the parser's
            // `setVisibility` leave, then `maybeSetDSOLocal`.
            dso_local: Cell::new(dso_local || is_implicit_dso_local(linkage, visibility)),
            visibility: Cell::new(visibility),
            dll_storage_class: Cell::new(dll_storage_class),
            thread_local_mode: Cell::new(thread_local_mode),
            unnamed_addr: Cell::new(unnamed_addr),
            align: Cell::new(align),
            section: RefCell::new(section),
            partition: RefCell::new(partition),
            comdat: RefCell::new(comdat),
            code_model: Cell::new(None),
            sanitizer_metadata: Cell::new(None),
            metadata: RefCell::new(MetadataAttachmentSet::new()),
        };
        (name, data, address_space)
    }
}
