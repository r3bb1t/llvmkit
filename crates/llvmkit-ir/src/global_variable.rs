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
//! [`Globals::add_global`] /
//! [`Globals::add_global_constant`] /
//! [`Globals::global_builder`].

use super::DebugLoc;
use super::addr_space::AddressSpace;
use super::capability::{CanMutate, Capability, CapabilityOf, Mutable, ReadOnly};
use super::comdat::ComdatRef;
use super::constant::{Constant, IsConstant};
use super::derived_types::{IntType, PointerType};
use super::error::{IrError, IrResult, ValueCategoryLabel};
use super::global_value::{
    DllStorageClass, GlobalEditor, GlobalProperties, Linkage, ThreadLocalMode, Visibility,
    is_implicit_dso_local,
};
use super::int_width::{IntoIntValue, into_int_value_sealed};
use super::layout_token::LayoutToken;
use super::metadata::{MetadataAttachmentSet, StoredBrand};
use super::module::{ModuleBrand, ModuleRef, ModuleView, PendingSemanticEdit};
use super::pass_context::Globals;
use super::publication_cell::{PublicationCell, PublicationStorage};
use super::r#type::{IrType, Type, TypeSlot, TypeSlotAccess};
use super::unnamed_addr::UnnamedAddr;
use super::value::{
    GlobalFieldKind, HasDebugLoc, HasName, IntValue, IsValue, SetName, Typed, Value, ValueKindData,
    ValueSlot, ValueSlotAccess, sealed,
};
use super::value_id::{GlobalId, IntValueId, ViewIn};
use crate::Branded;
use crate::layout_token::ConstantPublication;
use crate::support::alignment::MaybeAlign;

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
    externally_initialized: PublicationCell<bool>,
    initializer: PublicationCell<Option<ValueSlot>>,
    properties: PublicationStorage<GlobalProperties>,
    align: PublicationCell<MaybeAlign>,
    section: PublicationStorage<Option<String>>,
    comdat: PublicationStorage<Option<String>>,
    code_model: PublicationCell<Option<CodeModel>>,
    sanitizer_metadata: PublicationCell<Option<SanitizerMetadata>>,
}

impl GlobalVariableData {
    pub(super) fn initializer(&self) -> Option<ValueSlot> {
        self.initializer.get()
    }

    // Both the setter and RAUW must already be publishing a checked edit.
    pub(super) fn set_initializer(&self, edit: &PendingSemanticEdit<'_>, value: Option<ValueSlot>) {
        self.initializer.set(edit, value);
    }

    pub(super) fn properties(&self) -> core::cell::Ref<'_, GlobalProperties> {
        self.properties.borrow()
    }

    pub(super) fn align(&self) -> MaybeAlign {
        self.align.get()
    }
}

/// A symbolic `i64` difference between globals, optionally adjusted by an addend.
///
/// [`Globals::try_delta_from`] and [`Globals::try_delta_from_plus`] produce a
/// constant usable as a global initializer or an `i64` operand. Its bits are
/// resolved at link time. LLVM's `ConstantInt::classof` (Constants.h)
/// reserves [`ConstantIntValue`](crate::ConstantIntValue) accessors for
/// literals with stored bits.
#[derive(Branded)]
pub struct SymbolDeltaValue<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    constant: Constant<'ctx, B, C>,
}

impl<'ctx, B: ModuleBrand, C: Capability> SymbolDeltaValue<'ctx, B, C> {
    /// The symbol difference as a constant expression.
    pub fn as_constant(self) -> Constant<'ctx, B, C> {
        self.constant
    }

    /// The same expression as an integer operand.
    pub fn as_int_value(self) -> IntValue<'ctx, i64, B, C> {
        // The private field is filled by the delta constructors at the
        // owning module's i64 type.
        IntValue::from_value_unchecked(self.as_erased())
    }

    /// Widen to the erased value at the same capability.
    pub fn as_erased(self) -> Value<'ctx, B, C> {
        self.constant.as_erased()
    }

    /// Storable integer identity of this expression.
    pub fn id(self) -> IntValueId<i64, B> {
        self.as_int_value().id()
    }

    /// Integer type of the symbol difference.
    pub fn ty(self) -> IntType<'ctx, i64, B, C> {
        self.as_int_value().ty()
    }

    /// Width of the integer result.
    pub fn bit_width(self) -> u32 {
        self.ty().bit_width()
    }
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for SymbolDeltaValue<'_, B, C> {
    type Capability = C;
}

impl<B: ModuleBrand, C: Capability> sealed::Sealed for SymbolDeltaValue<'_, B, C> {}
impl<'ctx, B: ModuleBrand, C: Capability> IsValue<'ctx, B> for SymbolDeltaValue<'ctx, B, C> {
    fn as_erased(self) -> Value<'ctx, B, C> {
        Self::as_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(SymbolDeltaValue);

impl<'ctx, B: ModuleBrand, C: Capability> IsConstant<'ctx, B> for SymbolDeltaValue<'ctx, B, C> {
    fn as_constant(self) -> Constant<'ctx, B, C> {
        self.constant
    }
}

impl<B: ModuleBrand, C: Capability> into_int_value_sealed::Sealed for SymbolDeltaValue<'_, B, C> {}
impl<'ctx, B: ModuleBrand, C: Capability> IntoIntValue<'ctx, i64, B>
    for SymbolDeltaValue<'ctx, B, C>
{
    fn into_int_value<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<IntValue<'ctx, i64, B, ModuleCapability>> {
        self.as_int_value().into_int_value(module)
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> Typed<'ctx, B> for SymbolDeltaValue<'ctx, B, C> {
    fn ty(self) -> Type<'ctx, B, C> {
        self.constant.ty()
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> HasName<'ctx, B> for SymbolDeltaValue<'ctx, B, C> {
    fn name(self) -> Option<String> {
        self.constant.name()
    }
}

impl<'ctx, B: ModuleBrand, C: CanMutate> SetName<'ctx, B> for SymbolDeltaValue<'ctx, B, C> {
    fn set_name<Name: Into<String>>(
        self,
        key: &mut LayoutToken<'ctx, B>,
        name: Name,
    ) -> IrResult<()> {
        self.constant.set_name(key, name)
    }
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        self.constant.clear_name(key)
    }
}

impl<B: ModuleBrand, C: Capability> HasDebugLoc for SymbolDeltaValue<'_, B, C> {
    fn debug_loc(self) -> Option<DebugLoc> {
        self.constant.debug_loc()
    }
}

impl<B: ModuleBrand, C: Capability> core::fmt::Display for SymbolDeltaValue<'_, B, C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.constant, f)
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> From<SymbolDeltaValue<'ctx, B, C>>
    for Constant<'ctx, B, C>
{
    fn from(delta: SymbolDeltaValue<'ctx, B, C>) -> Self {
        delta.as_constant()
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> From<SymbolDeltaValue<'ctx, B, C>> for Value<'ctx, B, C> {
    fn from(delta: SymbolDeltaValue<'ctx, B, C>) -> Self {
        delta.as_erased()
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> From<SymbolDeltaValue<'ctx, B, C>>
    for IntValue<'ctx, i64, B, C>
{
    fn from(delta: SymbolDeltaValue<'ctx, B, C>) -> Self {
        delta.as_int_value()
    }
}

impl<'edit, 'ctx, B: ModuleBrand> Globals<'edit, 'ctx, B> {
    /// A `ptr`-typed constant pointing `off` bytes into this global, printed as
    /// `getelementptr inbounds (i8, ptr @<global>, i64 off)`.
    ///
    /// For the common byte-offset-into-global case, this materialises a compact
    /// special GEP-offset constant. Use the represented `ConstantExpr`
    /// constructors when you need a parser-needed LLVM constant-expression form
    /// outside this byte-offset helper. `off == 0` is equivalent to
    /// [`GlobalVariable::as_constant`] but always prints the gep form; prefer
    /// `as_constant` for the zero case.
    pub fn as_global_constant_ptr_offset(
        &mut self,
        global: GlobalId<B>,
        off: i64,
        addr_space: AddressSpace,
    ) -> IrResult<Constant<'ctx, B>> {
        self.global_ptr_offset(global, off, Some(addr_space))
    }

    /// A pointer `off` bytes into this global, in the global's address space.
    pub fn ptr_offset(&mut self, global: GlobalId<B>, off: i64) -> IrResult<Constant<'ctx, B>> {
        self.global_ptr_offset(global, off, None)
    }

    fn global_ptr_offset(
        &mut self,
        global: GlobalId<B>,
        off: i64,
        addr_space: Option<AddressSpace>,
    ) -> IrResult<Constant<'ctx, B>> {
        let owner = self.module();
        let global = global.resolve_checked(owner)?;
        owner.module().require_no_assembly_observation()?;
        let ptr_ty = owner
            .ptr_type(addr_space.unwrap_or_else(|| global.address_space()))
            .as_type()
            .slot_trusting_same_module();
        let id = ConstantPublication::from_globals(self)
            .intern_constant_gep_offset(ptr_ty, global.id, off);
        Ok(Constant::from_parts(Value::from_parts(id, owner, ptr_ty)))
    }

    /// An `i64` constant equal to `base_addr - other_addr`, printed as the
    /// const-expr `sub (i64 ptrtoint (ptr @base to i64), i64 ptrtoint (ptr
    /// @other to i64))`.
    ///
    /// This specialised symbol-delta constant materialises the two-symbol
    /// difference form needed to bake a link-time delta into a global
    /// initializer; it is separate from the represented parser-needed
    /// `ConstantExpr` opcode subset. lld resolves the subtraction at link time,
    /// so the delta is a real constant in the image without either absolute
    /// address being known at emit time. Use it to express an address as
    /// store `globals.try_delta_from(real, anchor)?` in a data global and add it to
    /// `ptrtoint @anchor` at the use site. Both globals must be defined symbols
    /// in the final image.
    pub fn try_delta_from(
        &mut self,
        base: GlobalId<B>,
        other: GlobalId<B>,
    ) -> IrResult<SymbolDeltaValue<'ctx, B>> {
        let owner = self.module();
        let base = base.resolve_checked(owner)?;
        let other = other.resolve_checked(owner)?;
        let module = owner.module();
        module.require_no_assembly_observation()?;
        let i64_ty = module.i64_type::<B>().as_type().slot_trusting_same_module();
        let id = ConstantPublication::from_globals(self)
            .intern_constant_symbol_delta(i64_ty, base.id, other.id);
        Ok(SymbolDeltaValue {
            constant: Constant::from_parts(Value::from_parts(id, owner, i64_ty)),
        })
    }

    /// An `i64` constant equal to `(base_addr - other_addr) + addend`, printed
    /// as `add (i64 sub (i64 ptrtoint(@real), i64 ptrtoint(@anchor)),
    /// i64 K)` -- the encrypted-delta form.
    pub fn try_delta_from_plus(
        &mut self,
        base: GlobalId<B>,
        other: GlobalId<B>,
        addend: i64,
    ) -> IrResult<SymbolDeltaValue<'ctx, B>> {
        let owner = self.module();
        let base = base.resolve_checked(owner)?;
        let other = other.resolve_checked(owner)?;
        let module = owner.module();
        module.require_no_assembly_observation()?;
        let i64_ty = module.i64_type::<B>().as_type().slot_trusting_same_module();
        let id = ConstantPublication::from_globals(self)
            .intern_constant_symbol_delta_plus(i64_ty, base.id, other.id, addend);
        Ok(SymbolDeltaValue {
            constant: Constant::from_parts(Value::from_parts(id, owner, i64_ty)),
        })
    }

    /// Resolve a live [`GlobalVariable`] in this module and lend exclusive editing authority.
    pub fn edit_global(
        self,
        id: GlobalId<B>,
    ) -> IrResult<GlobalEditor<'edit, 'ctx, B, GlobalVariable<'ctx, B>>> {
        let target = id.resolve_checked(self.module())?;
        Ok(GlobalEditor::new(self, target, &target.data().properties))
    }
}

/// Both the constructor and setInitializer require the initializer's type
/// to equal the variable's value type. Admit the caller's constant first,
/// then read its current type in the same arena as the checked value type.
fn initializer_slot<'ctx, B: ModuleBrand, C: Capability>(
    module: ModuleRef<'ctx, B>,
    expected: TypeSlot,
    constant: Constant<'ctx, B, C>,
) -> IrResult<ValueSlot> {
    let slot = constant.as_erased().id().slot_in(module)?;
    let actual = module.value_data(slot).ty;
    if actual != expected {
        return Err(IrError::TypeIdentityMismatch {
            expected: Type::new(expected, module).rendered(),
            got: Type::new(actual, module).rendered(),
        });
    }
    Ok(slot)
}

impl<'ctx, B: ModuleBrand> GlobalEditor<'_, 'ctx, B, GlobalVariable<'ctx, B>> {
    /// Set an initializer of the variable's declared type. Mirrors
    /// `GlobalVariable::setInitializer`, with an error on a type mismatch.
    pub fn set_initializer<Init: IsConstant<'ctx, B>>(&mut self, init: Init) -> IrResult<()> {
        let global = self.target();
        let initializer =
            initializer_slot(global.module, global.data().value_type, init.as_constant())?;
        self.retarget_initializer(Some(initializer))
    }

    /// Remove the initializer, leaving a declaration.
    pub fn clear_initializer(&mut self) -> IrResult<()> {
        self.retarget_initializer(None)
    }

    fn retarget_initializer(&mut self, new: Option<ValueSlot>) -> IrResult<()> {
        let old = self.target().data().initializer();
        if old == new {
            return self.target().module.module().require_coherent();
        }
        self.publish(|global, edit| {
            edit.retarget_global_field_use(global.id, GlobalFieldKind::Initializer, old, new);
            global.data().set_initializer(edit, new);
        })
    }

    /// Set or clear alignment, as in `GlobalObject::setAlignment`.
    pub fn set_align(&mut self, align: MaybeAlign) -> IrResult<()> {
        self.publish(|global, edit| global.data().align.set(edit, align))
    }

    /// Mirrors `GlobalObject::setSection`.
    pub fn set_section<S: Into<String>>(&mut self, section: S) -> IrResult<()> {
        let section = section.into();
        self.publish(|global, edit| *global.data().section.write(edit) = Some(section))
    }

    /// Clear the section.
    pub fn clear_section(&mut self) -> IrResult<()> {
        self.publish(|global, edit| *global.data().section.write(edit) = None)
    }

    /// Mirrors `GlobalVariable::setCodeModel`.
    pub fn set_code_model(&mut self, model: CodeModel) -> IrResult<()> {
        self.publish(|global, edit| global.data().code_model.set(edit, Some(model)))
    }

    /// Clear the code model.
    pub fn clear_code_model(&mut self) -> IrResult<()> {
        self.publish(|global, edit| global.data().code_model.set(edit, None))
    }

    /// Mirrors `GlobalValue::setSanitizerMetadata`.
    pub fn set_sanitizer_metadata(&mut self, metadata: SanitizerMetadata) -> IrResult<()> {
        self.publish(|global, edit| global.data().sanitizer_metadata.set(edit, Some(metadata)))
    }

    /// Mirrors `GlobalValue::removeSanitizerMetadata`.
    pub fn clear_sanitizer_metadata(&mut self) -> IrResult<()> {
        self.publish(|global, edit| global.data().sanitizer_metadata.set(edit, None))
    }

    /// Mirrors `GlobalVariable::setExternallyInitialized(true)`.
    pub fn set_externally_initialized(&mut self) -> IrResult<()> {
        self.publish(|global, edit| global.data().externally_initialized.set(edit, true))
    }

    /// Mirrors `GlobalVariable::setExternallyInitialized(false)`.
    pub fn clear_externally_initialized(&mut self) -> IrResult<()> {
        self.publish(|global, edit| global.data().externally_initialized.set(edit, false))
    }

    /// Attach an existing comdat from the target's module.
    pub fn set_comdat<C: Capability>(&mut self, comdat: ComdatRef<'ctx, B, C>) -> IrResult<()> {
        let name = comdat.name_in(self.target().module.id())?.to_owned();
        self.publish(|global, edit| *global.data().comdat.write(edit) = Some(name))
    }

    /// Clear the attached comdat.
    pub fn clear_comdat(&mut self) -> IrResult<()> {
        self.publish(|global, edit| *global.data().comdat.write(edit) = None)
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
    /// resolvable via [`Module::resolve`](crate::Module::resolve) /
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
    /// A foreign layout token or retired value is refused before mutation.
    pub fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.as_erased().set_name(key, name)
    }

    /// Leave this global unnamed. Mirrors `Value::setName("")`.
    ///
    /// A foreign layout token or retired value is refused before mutation.
    pub fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()>
    where
        C: CanMutate,
    {
        self.as_erased().clear_name(key)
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
    pub fn has_initializer(self) -> IrResult<bool> {
        self.module.module().require_coherent()?;
        Ok(self.data().initializer().is_some())
    }

    /// Whether the global has an initializer that every other instance of it
    /// is guaranteed to share. Mirrors `GlobalVariable::hasDefinitiveInitializer`:
    /// the initializer of an interposable global may change to something
    /// arbitrary at link time, and that of an `externally_initialized` one at
    /// run time before C++ initializers are evaluated.
    pub fn has_definitive_initializer(self) -> IrResult<bool> {
        Ok(self.definitive_initializer()?.is_some())
    }

    /// Check the owner once for analyses that also need the constant.
    pub(super) fn definitive_initializer(self) -> IrResult<Option<Constant<'ctx, B, C>>> {
        Ok(self.initializer()?.filter(|_| {
            !crate::constant_fold::global_is_interposable(self.module(), self.id)
                && !self.is_externally_initialized()
        }))
    }

    /// Initializer constant, if any. Mirrors `GlobalVariable::getInitializer`.
    /// A declaration returns `Ok(None)`. An interrupted owner returns
    /// [`IrError::MutationInterrupted`] even for an earlier handle.
    pub fn initializer(self) -> IrResult<Option<Constant<'ctx, B, C>>> {
        self.module.module().require_coherent()?;
        Ok(self.stored_initializer())
    }

    /// The assembler can describe stored data for diagnostics even when
    /// publication stopped between changing the operand and its reverse use.
    pub(super) fn stored_initializer(self) -> Option<Constant<'ctx, B, C>> {
        let id = self.data().initializer()?;
        let value_data = self.module.value_data(id);
        Some(Constant::from_parts(Value::from_parts(
            id,
            self.module,
            value_data.ty,
        )))
    }

    /// Linkage. Mirrors `GlobalValue::getLinkage`.
    #[inline]
    pub fn linkage(self) -> Linkage {
        self.data().properties().linkage
    }

    /// Whether the global resolves within its own linkage unit. Mirrors
    /// `GlobalValue::isDSOLocal`: one bit, which `dso_local` and
    /// [`GlobalEditor::set_dso_local`] sets, and [`GlobalEditor::set_linkage`] and
    /// [`GlobalEditor::set_visibility`] set too when [`Self::is_implicit_dso_local`]
    /// holds.
    #[inline]
    pub fn is_dso_local(self) -> bool {
        self.data().properties().dso_local
    }

    /// Mirrors `GlobalValue::isImplicitDSOLocal`: a local linkage, or a
    /// visibility other than the default on any linkage but `extern_weak`.
    #[inline]
    pub fn is_implicit_dso_local(self) -> bool {
        is_implicit_dso_local(self.linkage(), self.visibility())
    }

    /// Visibility. Mirrors `GlobalValue::getVisibility`.
    #[inline]
    pub fn visibility(self) -> Visibility {
        self.data().properties().visibility
    }

    /// DLL storage class. Mirrors `GlobalValue::getDLLStorageClass`.
    #[inline]
    pub fn dll_storage_class(self) -> DllStorageClass {
        self.data().properties().dll_storage_class
    }

    /// Thread-local mode. Mirrors `GlobalValue::getThreadLocalMode`.
    #[inline]
    pub fn thread_local_mode(self) -> ThreadLocalMode {
        self.data().properties().thread_local_mode
    }

    /// Unnamed-addr marker. Mirrors `GlobalValue::getUnnamedAddr`.
    #[inline]
    pub fn unnamed_addr(self) -> UnnamedAddr {
        self.data().properties().unnamed_addr
    }

    /// Required alignment, if any. Mirrors `GlobalValue::getAlign`.
    #[inline]
    pub fn align(self) -> MaybeAlign {
        self.data().align.get()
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

    /// Partition name, if set. Mirrors
    /// `GlobalValue::getPartition`.
    pub fn partition(self) -> Option<String> {
        self.data().properties().partition.clone()
    }

    /// The per-global code model, if one is set. Mirrors
    /// `GlobalVariable::getCodeModel`.
    pub fn code_model(self) -> Option<CodeModel> {
        self.data().code_model.get()
    }

    /// The sanitizer metadata, if any. Mirrors
    /// `GlobalValue::getSanitizerMetadata` paired with
    /// `hasSanitizerMetadata` — upstream needs both because the payload lives
    /// in a context side table; the `Option` is the same question asked once.
    pub fn sanitizer_metadata(self) -> Option<SanitizerMetadata> {
        self.data().sanitizer_metadata.get()
    }

    /// Whether the global is memory-tagged. Mirrors
    /// `GlobalValue::isTagged`.
    pub fn is_tagged(self) -> bool {
        self.sanitizer_metadata().is_some_and(|m| m.memtag)
    }

    /// Comdat reference, if attached, at this global's capability. Mirrors
    /// `GlobalValue::getComdat`.
    pub fn comdat(self) -> Option<ComdatRef<'ctx, B, C>> {
        let name = self.data().comdat.borrow().clone()?;
        self.module.comdat(&name)
    }

    /// Snapshot the current metadata attachments after admitting the owner.
    pub fn metadata(self) -> IrResult<MetadataAttachmentSet<B>> {
        self.module.module().require_coherent()?;
        Ok(MetadataAttachmentSet::from_stored(&self.metadata_stored()))
    }

    /// Crate-internal: the stored attachment set, for the printer and the
    /// verifier, which already work inside the owning module.
    pub(crate) fn metadata_stored(
        self,
    ) -> core::cell::Ref<'ctx, MetadataAttachmentSet<StoredBrand>> {
        core::cell::Ref::map(self.data().properties(), |data| &data.metadata)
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
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        GlobalVariable::set_name(self, key, name)
    }
    #[inline]
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        GlobalVariable::clear_name(self, key)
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
        match &v.live_data()?.kind {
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
/// [`Globals::global_builder`].
#[derive(Branded)]
#[branded(Debug)]
pub struct GlobalBuilder<'edit, 'ctx, B: ModuleBrand> {
    globals: Globals<'edit, 'ctx, B>,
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

impl<'edit, 'ctx, B: ModuleBrand> GlobalBuilder<'edit, 'ctx, B> {
    pub(super) fn new<N, T>(globals: Globals<'edit, 'ctx, B>, name: N, value_type: T) -> Self
    where
        N: Into<String>,
        T: IrType<'ctx, B>,
    {
        let module = globals.module();
        Self {
            globals,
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
    /// [`build`](Self::build) checks that the constant is live in this
    /// module and its type matches the global's declared value type.
    /// [`Globals::add_global`] derives the value type from its initializer.
    pub fn initializer<C: IsConstant<'ctx, B>>(mut self, init: C) -> Self {
        self.initializer = Some(init.as_constant().read_only());
        self
    }

    /// Materialise the global, returning its storable [`GlobalId`]. Mirrors
    /// the second `GlobalVariable::GlobalVariable(Module &M, ...)` ctor.
    /// Resolve the id back into a borrowing [`GlobalVariable`] with
    /// [`Module::resolve`](crate::Module::resolve).
    ///
    /// Errors with [`IrError::ForeignType`] when the value type, with
    /// [`IrError::ForeignValueId`] when the initializer, and with
    /// [`IrError::ForeignComdat`] when the comdat, was minted by another
    /// module sharing this brand. A different initializer type yields
    /// [`IrError::TypeIdentityMismatch`]. All checks precede installation.
    pub fn build(self) -> IrResult<GlobalId<B>> {
        // Each handle's slot names a different type or value — or nothing — in
        // another module's arena, and a comdat's name a different comdat or
        // none, so all three are admitted before anything is installed.
        let module = self.globals.module();
        let owner = module.id();
        let value_type = self.value_type.slot_in(owner)?;
        let initializer = self
            .initializer
            .map(|constant| initializer_slot(module, value_type, constant))
            .transpose()?;
        let comdat = self
            .comdat
            .map(|comdat| comdat.name_in(owner).map(str::to_owned))
            .transpose()?;
        let (globals, name, data) = self.into_data(value_type, initializer, comdat);
        globals.install_global_variable(name, data)
    }

    /// Lower the builder to its storage payload, holding what `build`
    /// admitted rather than anything read off the handles again.
    fn into_data(
        self,
        value_type: TypeSlot,
        initializer: Option<ValueSlot>,
        comdat: Option<String>,
    ) -> (Globals<'edit, 'ctx, B>, String, GlobalVariableData) {
        let GlobalBuilder {
            globals,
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
            externally_initialized: PublicationCell::new(externally_initialized),
            initializer: PublicationCell::new(initializer),
            properties: PublicationStorage::new(GlobalProperties {
                linkage,
                dso_local: dso_local || is_implicit_dso_local(linkage, visibility),
                visibility,
                dll_storage_class,
                thread_local_mode,
                unnamed_addr,
                partition,
                metadata: MetadataAttachmentSet::new(),
            }),
            align: PublicationCell::new(align),
            section: PublicationStorage::new(section),
            comdat: PublicationStorage::new(comdat),
            code_model: PublicationCell::new(None),
            sanitizer_metadata: PublicationCell::new(None),
        };
        (globals, name, data)
    }
}
