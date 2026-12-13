//! Module-level global alias. Mirrors `llvm/include/llvm/IR/GlobalAlias.h`.

use super::publication_cell::{PublicationCell, PublicationStorage};
use crate::Branded;

use super::DebugLoc;
use super::addr_space::AddressSpace;
use super::capability::{CanMutate, Capability, CapabilityOf, Mutable, ReadOnly};
use super::constant::{Constant, IsConstant};
use super::derived_types::PointerType;
use super::error::{IrError, IrResult, TypeKindLabel, ValueCategoryLabel};
use super::global_value::{
    DllStorageClass, GlobalEditor, GlobalProperties, Linkage, ThreadLocalMode, Visibility,
    is_implicit_dso_local,
};
use super::layout_token::LayoutToken;
use super::metadata::{MetadataAttachmentSet, StoredBrand};
use super::module::{ModuleBrand, ModuleRef, ModuleView, PendingSemanticEdit};
use super::pass_context::Globals;
use super::r#type::{IrType, Type, TypeKind, TypeSlot, TypeSlotAccess};
use super::unnamed_addr::UnnamedAddr;
use super::value::{
    GlobalFieldKind, HasDebugLoc, HasName, IsValue, SetName, Typed, Value, ValueKindData,
    ValueSlot, ValueSlotAccess, sealed,
};
use super::value_id::{GlobalAliasId, ViewIn};

#[derive(Debug)]
pub(super) struct GlobalAliasData {
    pub(super) value_type: TypeSlot,
    pub(super) address_space: AddressSpace,
    aliasee: PublicationCell<ValueSlot>,
    properties: PublicationStorage<GlobalProperties>,
}

impl GlobalAliasData {
    pub(super) fn aliasee(&self) -> ValueSlot {
        self.aliasee.get()
    }

    // Both the setter and RAUW must already be publishing a checked edit.
    pub(super) fn set_aliasee(&self, edit: &PendingSemanticEdit<'_>, value: ValueSlot) {
        self.aliasee.set(edit, value);
    }

    pub(super) fn properties(&self) -> core::cell::Ref<'_, GlobalProperties> {
        self.properties.borrow()
    }
}

impl<'edit, 'ctx, B: ModuleBrand> Globals<'edit, 'ctx, B> {
    /// Resolve a live [`GlobalAlias`] in this module and lend exclusive editing authority.
    pub fn edit_alias(
        self,
        id: GlobalAliasId<B>,
    ) -> IrResult<GlobalEditor<'edit, 'ctx, B, GlobalAlias<'ctx, B>>> {
        let target = id.resolve_checked(self.module())?;
        Ok(GlobalEditor::new(self, target, &target.data().properties))
    }
}

impl<'ctx, B: ModuleBrand> GlobalEditor<'_, 'ctx, B, GlobalAlias<'ctx, B>> {
    /// Replace the aliasee with a constant pointer in the same address space.
    pub fn set_aliasee<C: IsConstant<'ctx, B>>(&mut self, aliasee: C) -> IrResult<()> {
        let target = self.target();
        let constant = aliasee.as_constant();
        let slot = constant.as_erased().id().slot_in(target.module)?;
        if pointer_address_space(constant.ty()) != Some(target.address_space()) {
            return Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Pointer,
                got: constant.ty().kind_label(),
            });
        }
        let old = target.data().aliasee();
        self.publish(|target, edit| {
            edit.retarget_global_field_use(
                target.id,
                GlobalFieldKind::Aliasee,
                Some(old),
                Some(slot),
            );
            target.data().set_aliasee(edit, slot);
        })
    }
}

/// Module-level global alias handle. Mirrors `GlobalAlias *`.
///
/// `C` is the handle's [`Capability`] (D8): an alias viewed through an
/// unverified module is [`Mutable`]; one viewed through a verified module is
/// [`ReadOnly`] and has no setters.
#[derive(Branded)]
pub struct GlobalAlias<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for GlobalAlias<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> GlobalAlias<'ctx, B, C> {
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

    /// Storable, module-tagged [`GlobalAliasId`] for this alias (0.0.4),
    /// resolvable via [`Module::resolve`](crate::Module::resolve) /
    /// [`Module::try_view`](crate::Module::try_view).
    #[inline]
    pub fn id(self) -> GlobalAliasId<B> {
        GlobalAliasId::from_raw(self.module.id(), self.id)
    }

    #[inline]
    pub fn as_constant(self) -> Constant<'ctx, B, C> {
        Constant::from_parts(Value::from_parts(self.id, self.module, self.ty))
    }

    #[inline]
    pub fn as_global_constant_ptr(self) -> Constant<'ctx, B, C> {
        self.as_constant()
    }

    fn data(self) -> &'ctx GlobalAliasData {
        match &self.module.value_data(self.id).kind {
            ValueKindData::GlobalAlias(a) => a,
            _ => unreachable!("GlobalAlias handle invariant: ValueKindData::GlobalAlias"),
        }
    }

    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.module.module())
    }

    #[inline]
    pub fn ty(self) -> PointerType<'ctx, crate::SpaceDyn, B, C> {
        crate::PointerType::new(self.ty, self.module)
    }

    #[inline]
    pub fn value_type(self) -> Type<'ctx, B, C> {
        Type::new(self.data().value_type, self.module)
    }

    #[inline]
    pub fn address_space(self) -> AddressSpace {
        self.data().address_space
    }

    /// Symbol name (without the leading `@`); [`None`] for an unnamed alias,
    /// which the printer numbers. Mirrors `Value::getName`, which answers the
    /// empty string there.
    #[inline]
    pub fn name(self) -> Option<String> {
        self.as_erased().name()
    }

    /// Rename this alias through its module's symbol table. Mirrors
    /// `Value::setName` on a `GlobalAlias`: a name another global value holds
    /// is uniqued (`name.1`, or `name1` on an NVPTX module).
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidValueName`] for a name containing a NUL byte, which
    /// `Value::setNameImpl` asserts against; the alias keeps its name.
    ///
    /// A foreign layout token or retired value is refused before mutation.
    pub fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.as_erased().set_name(key, name)
    }

    /// Leave this alias unnamed. Mirrors `Value::setName("")`.
    ///
    /// A foreign layout token or retired value is refused before mutation.
    pub fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()>
    where
        C: CanMutate,
    {
        self.as_erased().clear_name(key)
    }

    /// The alias's current target. Mirrors `GlobalAlias::getAliasee`.
    /// An interrupted owner returns [`IrError::MutationInterrupted`]
    /// even for a handle acquired before the edit.
    pub fn aliasee(self) -> IrResult<Constant<'ctx, B, C>> {
        self.module.module().require_coherent()?;
        Ok(self.stored_aliasee())
    }

    /// The printer can describe the stored operand after a partial write.
    pub(super) fn stored_aliasee(self) -> Constant<'ctx, B, C> {
        let id = self.data().aliasee();
        let value_data = self.module.value_data(id);
        Constant::from_parts(Value::from_parts(id, self.module, value_data.ty))
    }

    #[inline]
    pub fn linkage(self) -> Linkage {
        self.data().properties().linkage
    }

    /// Whether the alias resolves within its own linkage unit. Mirrors
    /// `GlobalValue::isDSOLocal`: one bit, which `dso_local` and
    /// [`GlobalEditor::set_dso_local`] set, and [`GlobalEditor::set_linkage`] and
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

    #[inline]
    pub fn visibility(self) -> Visibility {
        self.data().properties().visibility
    }

    #[inline]
    pub fn dll_storage_class(self) -> DllStorageClass {
        self.data().properties().dll_storage_class
    }

    #[inline]
    pub fn thread_local_mode(self) -> ThreadLocalMode {
        self.data().properties().thread_local_mode
    }

    #[inline]
    pub fn unnamed_addr(self) -> UnnamedAddr {
        self.data().properties().unnamed_addr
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

    pub fn partition(self) -> Option<String> {
        self.data().properties().partition.clone()
    }
}

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for GlobalAlias<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IsValue<'ctx, B> for GlobalAlias<'ctx, B, C> {
    #[inline]
    fn as_erased(self) -> Value<'ctx, B, C> {
        GlobalAlias::as_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(GlobalAlias);
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IsConstant<'ctx, B> for GlobalAlias<'ctx, B, C> {
    #[inline]
    fn as_constant(self) -> Constant<'ctx, B, C> {
        GlobalAlias::as_constant(self)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> Typed<'ctx, B> for GlobalAlias<'ctx, B, C> {
    #[inline]
    fn ty(self) -> Type<'ctx, B, C> {
        Type::new(self.ty, self.module)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> HasName<'ctx, B> for GlobalAlias<'ctx, B, C> {
    fn name(self) -> Option<String> {
        self.as_erased().name()
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: CanMutate> SetName<'ctx, B> for GlobalAlias<'ctx, B, C> {
    #[inline]
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        GlobalAlias::set_name(self, key, name)
    }
    #[inline]
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        GlobalAlias::clear_name(self, key)
    }
}
impl<B: ModuleBrand + 'static, C: Capability> HasDebugLoc for GlobalAlias<'_, B, C> {
    fn debug_loc(self) -> Option<DebugLoc> {
        None
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<GlobalAlias<'ctx, B, C>>
    for Value<'ctx, B, C>
{
    #[inline]
    fn from(a: GlobalAlias<'ctx, B, C>) -> Self {
        a.as_erased()
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<GlobalAlias<'ctx, B, C>>
    for Constant<'ctx, B, C>
{
    #[inline]
    fn from(a: GlobalAlias<'ctx, B, C>) -> Self {
        a.as_constant()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Value<'ctx, B, C>>
    for GlobalAlias<'ctx, B, C>
{
    type Error = IrError;

    fn try_from(v: Value<'ctx, B, C>) -> IrResult<Self> {
        match &v.live_data()?.kind {
            ValueKindData::GlobalAlias(_) => Ok(Self {
                // Internal: a re-wrap that keeps `v`'s own module.
                id: v.slot_trusting_same_module(),
                module: v.module,
                ty: v.ty().slot_trusting_same_module(),
            }),
            other => Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::GlobalAlias,
                got: crate::value::category_label_for_kind(other),
            }),
        }
    }
}

#[derive(Branded)]
#[branded(Debug)]
pub struct GlobalAliasBuilder<'edit, 'ctx, B: ModuleBrand> {
    globals: Globals<'edit, 'ctx, B>,
    name: String,
    /// Kept as the caller's handle, not its slot, at `ReadOnly`: a type of
    /// any capability is accepted, `build` admits it through the checked
    /// door, and only then does its slot enter this module. Re-minting it at
    /// this module before admission would skip the foreign-module check.
    value_type: Type<'ctx, B, ReadOnly>,
    /// Kept as the caller's handle for the same reason, at `ReadOnly`: an
    /// aliasee of any capability is accepted, and `build` admits it.
    aliasee: Constant<'ctx, B, ReadOnly>,
    address_space: AddressSpace,
    linkage: Linkage,
    dso_local: bool,
    visibility: Visibility,
    dll_storage_class: DllStorageClass,
    thread_local_mode: ThreadLocalMode,
    unnamed_addr: UnnamedAddr,
    partition: Option<String>,
}

impl<'edit, 'ctx, B: ModuleBrand> GlobalAliasBuilder<'edit, 'ctx, B> {
    pub(super) fn new<T, A, N>(
        globals: Globals<'edit, 'ctx, B>,
        name: N,
        value_type: T,
        aliasee: A,
    ) -> Self
    where
        T: IrType<'ctx, B>,
        A: IsConstant<'ctx, B>,
        N: Into<String>,
    {
        let aliasee = aliasee.as_constant().read_only();
        let address_space = pointer_address_space(aliasee.ty()).unwrap_or(AddressSpace::DEFAULT);
        Self {
            globals,
            name: name.into(),
            value_type: value_type.as_type().read_only(),
            aliasee,
            address_space,
            linkage: Linkage::External,
            dso_local: false,
            visibility: Visibility::Default,
            dll_storage_class: DllStorageClass::Default,
            thread_local_mode: ThreadLocalMode::NotThreadLocal,
            unnamed_addr: UnnamedAddr::None,
            partition: None,
        }
    }

    #[must_use]
    pub fn linkage(mut self, linkage: Linkage) -> Self {
        self.linkage = linkage;
        self
    }

    /// Mark the alias `dso_local`, as `GlobalValue::setDSOLocal(true)` does.
    /// A local linkage or a hidden or protected visibility sets the bit
    /// anyway ([`GlobalAlias::is_implicit_dso_local`]).
    #[must_use]
    pub fn dso_local(mut self, dso_local: bool) -> Self {
        self.dso_local = dso_local;
        self
    }

    #[must_use]
    pub fn visibility(mut self, visibility: Visibility) -> Self {
        self.visibility = visibility;
        self
    }

    #[must_use]
    pub fn dll_storage_class(mut self, cls: DllStorageClass) -> Self {
        self.dll_storage_class = cls;
        self
    }

    #[must_use]
    pub fn thread_local_mode(mut self, tlm: ThreadLocalMode) -> Self {
        self.thread_local_mode = tlm;
        self
    }

    #[must_use]
    pub fn unnamed_addr(mut self, value: UnnamedAddr) -> Self {
        self.unnamed_addr = value;
        self
    }

    pub fn partition<Partition>(mut self, partition: Partition) -> Self
    where
        Partition: Into<String>,
    {
        self.partition = Some(partition.into());
        self
    }

    /// Materialise the alias, returning its storable [`GlobalAliasId`].
    /// Resolve the id back into a borrowing [`GlobalAlias`] with
    /// [`Module::resolve`](crate::Module::resolve).
    ///
    /// Errors with [`IrError::ForeignType`] when the value type, and with
    /// [`IrError::ForeignValueId`] when the aliasee, was minted by another
    /// module sharing this brand.
    pub fn build(self) -> IrResult<GlobalAliasId<B>> {
        if !is_valid_alias_linkage(self.linkage) {
            return Err(IrError::InvalidOperation {
                message: "invalid linkage type for alias",
            });
        }
        // Each handle's slot names a different type or value — or nothing — in
        // another module's arena, so both are admitted before this arena is
        // read at either.
        let module = self.globals.module();
        let owner = module.id();
        let value_type = self.value_type.slot_in(owner)?;
        let aliasee = self.aliasee.as_erased().id().slot_in(module)?;
        // The aliasee was admitted just above, so its type handle is this
        // module's too.
        let aliasee_type = self.aliasee.ty();
        if module.module().context().value_data(aliasee).ty
            != aliasee_type.slot_trusting_same_module()
        {
            return Err(IrError::AliaseeTypeChangedBeforeBuild);
        }
        if !matches!(aliasee_type.kind(), TypeKind::Pointer { .. }) {
            return Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Pointer,
                got: aliasee_type.kind_label(),
            });
        }
        let (globals, name, data) = self.into_data(value_type, aliasee);
        globals.install_global_alias(name, data)
    }

    /// Lower the builder to its storage payload, holding the slots `build`
    /// admitted rather than anything read off the handles again.
    fn into_data(
        self,
        value_type: TypeSlot,
        aliasee: ValueSlot,
    ) -> (Globals<'edit, 'ctx, B>, String, GlobalAliasData) {
        let GlobalAliasBuilder {
            globals,
            name,
            value_type: _,
            aliasee: _,
            address_space,
            linkage,
            dso_local,
            visibility,
            dll_storage_class,
            thread_local_mode,
            unnamed_addr,
            partition,
        } = self;
        let data = GlobalAliasData {
            value_type,
            address_space,
            aliasee: PublicationCell::new(aliasee),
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
        };
        (globals, name, data)
    }
}

#[inline]
fn pointer_address_space<B: ModuleBrand, C: Capability>(
    ty: Type<'_, B, C>,
) -> Option<AddressSpace> {
    match ty.kind() {
        TypeKind::Pointer { addr_space } => Some(addr_space),
        _ => None,
    }
}

/// Ports `GlobalAlias::isValidLinkage` (`IR/GlobalAlias.h`):
/// `isExternalLinkage(L) || isLocalLinkage(L) || isWeakLinkage(L) ||
/// isLinkOnceLinkage(L) || isAvailableExternallyLinkage(L)`. `isWeakLinkage`
/// is `weak` / `weak_odr` only, so `extern_weak` is not valid for an alias.
#[inline]
pub const fn is_valid_alias_linkage(linkage: Linkage) -> bool {
    // `isExternalLinkage(L)`
    matches!(linkage, Linkage::External)
        // `isLocalLinkage(L)` — internal or private.
        || matches!(linkage, Linkage::Internal | Linkage::Private)
        // `isWeakLinkage(L)` — `isWeakAnyLinkage` or `isWeakODRLinkage`.
        || matches!(linkage, Linkage::WeakAny | Linkage::WeakOdr)
        // `isLinkOnceLinkage(L)` — `isLinkOnceAnyLinkage` or `isLinkOnceODRLinkage`.
        || matches!(linkage, Linkage::LinkOnceAny | Linkage::LinkOnceOdr)
        // `isAvailableExternallyLinkage(L)`
        || matches!(linkage, Linkage::AvailableExternally)
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> core::fmt::Display for GlobalAlias<'ctx, B, C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::asm_writer::fmt_alias(f, *self)
    }
}
