//! Module-level indirect function. Mirrors `llvm/include/llvm/IR/GlobalIFunc.h`.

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
use super::value_id::{GlobalIfuncId, ViewIn};

#[derive(Debug)]
pub(super) struct GlobalIfuncData {
    pub(super) value_type: TypeSlot,
    pub(super) address_space: AddressSpace,
    resolver: PublicationCell<ValueSlot>,
    properties: PublicationStorage<GlobalProperties>,
}

impl GlobalIfuncData {
    pub(super) fn resolver(&self) -> ValueSlot {
        self.resolver.get()
    }

    // Both the setter and RAUW must already be publishing a checked edit.
    pub(super) fn set_resolver(&self, edit: &PendingSemanticEdit<'_>, value: ValueSlot) {
        self.resolver.set(edit, value);
    }

    pub(super) fn properties(&self) -> core::cell::Ref<'_, GlobalProperties> {
        self.properties.borrow()
    }
}

impl<'edit, 'ctx, B: ModuleBrand> Globals<'edit, 'ctx, B> {
    /// Resolve a live [`GlobalIfunc`] in this module and lend exclusive editing authority.
    pub fn edit_ifunc(
        self,
        id: GlobalIfuncId<B>,
    ) -> IrResult<GlobalEditor<'edit, 'ctx, B, GlobalIfunc<'ctx, B>>> {
        let target = id.resolve_checked(self.module())?;
        Ok(GlobalEditor::new(self, target, &target.data().properties))
    }
}

impl<'ctx, B: ModuleBrand> GlobalEditor<'_, 'ctx, B, GlobalIfunc<'ctx, B>> {
    /// Replace the resolver with a constant pointer in the same address space.
    pub fn set_resolver<C: IsConstant<'ctx, B>>(&mut self, resolver: C) -> IrResult<()> {
        let target = self.target();
        let constant = resolver.as_constant();
        let slot = constant.as_erased().id().slot_in(target.module)?;
        if pointer_address_space(constant.ty()) != Some(target.address_space()) {
            return Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Pointer,
                got: constant.ty().kind_label(),
            });
        }
        let old = target.data().resolver();
        self.publish(|target, edit| {
            edit.retarget_global_field_use(
                target.id,
                GlobalFieldKind::IfuncResolver,
                Some(old),
                Some(slot),
            );
            target.data().set_resolver(edit, slot);
        })
    }
}

/// Module-level indirect function handle. Mirrors `GlobalIFunc *`.
///
/// `C` is the handle's [`Capability`] (D8): an ifunc viewed through an
/// unverified module is [`Mutable`]; one viewed through a verified module is
/// [`ReadOnly`] and has no setters.
#[derive(Branded)]
pub struct GlobalIfunc<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    ty: TypeSlot,
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for GlobalIfunc<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> GlobalIfunc<'ctx, B, C> {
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

    /// Storable, module-tagged [`GlobalIfuncId`] for this `ifunc` (llvmkit
    /// 2.0), resolvable via [`Module::resolve`](crate::Module::resolve) /
    /// [`Module::try_view`](crate::Module::try_view).
    #[inline]
    pub fn id(self) -> GlobalIfuncId<B> {
        GlobalIfuncId::from_raw(self.module.id(), self.id)
    }

    #[inline]
    pub fn as_constant(self) -> Constant<'ctx, B, C> {
        Constant::from_parts(Value::from_parts(self.id, self.module, self.ty))
    }

    #[inline]
    pub fn as_global_constant_ptr(self) -> Constant<'ctx, B, C> {
        self.as_constant()
    }

    fn data(self) -> &'ctx GlobalIfuncData {
        match &self.module.value_data(self.id).kind {
            ValueKindData::GlobalIfunc(i) => i,
            _ => unreachable!("GlobalIfunc handle invariant: ValueKindData::GlobalIfunc"),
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

    /// Symbol name (without the leading `@`); [`None`] for an unnamed ifunc,
    /// which the printer numbers. Mirrors `Value::getName`, which answers the
    /// empty string there.
    #[inline]
    pub fn name(self) -> Option<String> {
        self.as_erased().name()
    }

    /// Rename this ifunc through its module's symbol table. Mirrors
    /// `Value::setName` on a `GlobalIFunc`: a name another global value holds
    /// is uniqued (`name.1`, or `name1` on an NVPTX module).
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidValueName`] for a name containing a NUL byte, which
    /// `Value::setNameImpl` asserts against; the ifunc keeps its name.
    ///
    /// A foreign layout token or retired value is refused before mutation.
    pub fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.as_erased().set_name(key, name)
    }

    /// Leave this ifunc unnamed. Mirrors `Value::setName("")`.
    ///
    /// A foreign layout token or retired value is refused before mutation.
    pub fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()>
    where
        C: CanMutate,
    {
        self.as_erased().clear_name(key)
    }

    /// The ifunc's current resolver. Mirrors `GlobalIFunc::getResolver`.
    /// An interrupted owner returns [`IrError::MutationInterrupted`]
    /// even for a handle acquired before the edit.
    pub fn resolver(self) -> IrResult<Constant<'ctx, B, C>> {
        self.module.module().require_coherent()?;
        Ok(self.stored_resolver())
    }

    /// The printer can describe the stored operand after a partial write.
    pub(super) fn stored_resolver(self) -> Constant<'ctx, B, C> {
        let id = self.data().resolver();
        let value_data = self.module.value_data(id);
        Constant::from_parts(Value::from_parts(id, self.module, value_data.ty))
    }

    #[inline]
    pub fn linkage(self) -> Linkage {
        self.data().properties().linkage
    }

    /// Whether the ifunc resolves within its own linkage unit. Mirrors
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

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for GlobalIfunc<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IsValue<'ctx, B> for GlobalIfunc<'ctx, B, C> {
    #[inline]
    fn as_erased(self) -> Value<'ctx, B, C> {
        GlobalIfunc::as_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(GlobalIfunc);
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> IsConstant<'ctx, B> for GlobalIfunc<'ctx, B, C> {
    #[inline]
    fn as_constant(self) -> Constant<'ctx, B, C> {
        GlobalIfunc::as_constant(self)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> Typed<'ctx, B> for GlobalIfunc<'ctx, B, C> {
    #[inline]
    fn ty(self) -> Type<'ctx, B, C> {
        Type::new(self.ty, self.module)
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> HasName<'ctx, B> for GlobalIfunc<'ctx, B, C> {
    fn name(self) -> Option<String> {
        self.as_erased().name()
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: CanMutate> SetName<'ctx, B> for GlobalIfunc<'ctx, B, C> {
    #[inline]
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        GlobalIfunc::set_name(self, key, name)
    }
    #[inline]
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        GlobalIfunc::clear_name(self, key)
    }
}
impl<B: ModuleBrand + 'static, C: Capability> HasDebugLoc for GlobalIfunc<'_, B, C> {
    fn debug_loc(self) -> Option<DebugLoc> {
        None
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<GlobalIfunc<'ctx, B, C>>
    for Value<'ctx, B, C>
{
    #[inline]
    fn from(i: GlobalIfunc<'ctx, B, C>) -> Self {
        i.as_erased()
    }
}
impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> From<GlobalIfunc<'ctx, B, C>>
    for Constant<'ctx, B, C>
{
    #[inline]
    fn from(i: GlobalIfunc<'ctx, B, C>) -> Self {
        i.as_constant()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Value<'ctx, B, C>>
    for GlobalIfunc<'ctx, B, C>
{
    type Error = IrError;

    fn try_from(v: Value<'ctx, B, C>) -> IrResult<Self> {
        match &v.live_data()?.kind {
            ValueKindData::GlobalIfunc(_) => Ok(Self {
                // Internal: a re-wrap that keeps `v`'s own module.
                id: v.slot_trusting_same_module(),
                module: v.module,
                ty: v.ty().slot_trusting_same_module(),
            }),
            other => Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::GlobalIfunc,
                got: crate::value::category_label_for_kind(other),
            }),
        }
    }
}

#[derive(Branded)]
#[branded(Debug)]
pub struct GlobalIfuncBuilder<'edit, 'ctx, B: ModuleBrand> {
    globals: Globals<'edit, 'ctx, B>,
    name: String,
    /// Kept as the caller's handle, not its slot, at `ReadOnly`: a type of
    /// any capability is accepted, `build` admits it through the checked
    /// door, and only then does its slot enter this module. Re-minting it at
    /// this module before admission would skip the foreign-module check.
    value_type: Type<'ctx, B, ReadOnly>,
    /// Kept as the caller's handle for the same reason, at `ReadOnly`: a
    /// resolver of any capability is accepted, and `build` admits it.
    resolver: Constant<'ctx, B, ReadOnly>,
    address_space: AddressSpace,
    linkage: Linkage,
    dso_local: bool,
    visibility: Visibility,
    dll_storage_class: DllStorageClass,
    thread_local_mode: ThreadLocalMode,
    unnamed_addr: UnnamedAddr,
    partition: Option<String>,
}

impl<'edit, 'ctx, B: ModuleBrand> GlobalIfuncBuilder<'edit, 'ctx, B> {
    pub(super) fn new<T, R, N>(
        globals: Globals<'edit, 'ctx, B>,
        name: N,
        value_type: T,
        resolver: R,
    ) -> Self
    where
        T: IrType<'ctx, B>,
        R: IsConstant<'ctx, B>,
        N: Into<String>,
    {
        let resolver = resolver.as_constant().read_only();
        let address_space = pointer_address_space(resolver.ty()).unwrap_or(AddressSpace::DEFAULT);
        Self {
            globals,
            name: name.into(),
            value_type: value_type.as_type().read_only(),
            resolver,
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

    /// Mark the ifunc `dso_local`, as `GlobalValue::setDSOLocal(true)` does.
    /// A local linkage or a hidden or protected visibility sets the bit
    /// anyway ([`GlobalIfunc::is_implicit_dso_local`]).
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

    /// The three clauses `parseAliasOrIFunc` reads before it knows whether it
    /// is looking at an alias or an ifunc, so an ifunc accepts them too.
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

    /// Materialise the `ifunc`, returning its storable [`GlobalIfuncId`].
    /// Resolve the id back into a borrowing [`GlobalIfunc`] with
    /// [`Module::resolve`](crate::Module::resolve).
    ///
    /// Errors with [`IrError::ForeignType`] when the value type, and with
    /// [`IrError::ForeignValueId`] when the resolver, was minted by another
    /// module sharing this brand.
    pub fn build(self) -> IrResult<GlobalIfuncId<B>> {
        // The linkage is deliberately *not* checked here. Upstream rejects a
        // bad ifunc linkage in `Verifier::visitGlobalIFunc`, not at
        // construction and not in `parseAliasOrIFunc` — whose `isValidLinkage`
        // guard is `if (IsAlias && ...)`. Checking it here made that
        // diagnostic unreachable; it now lives in
        // `VerifierRule::IfuncInvalidLinkage`.
        // Each handle's slot names a different type or value — or nothing — in
        // another module's arena, so both are admitted before this arena is
        // read at either.
        let module = self.globals.module();
        let owner = module.id();
        let value_type = self.value_type.slot_in(owner)?;
        let resolver = self.resolver.as_erased().id().slot_in(module)?;
        // The resolver was admitted just above, so its type handle is this
        // module's too.
        let resolver_type = self.resolver.ty();
        if module.module().context().value_data(resolver).ty
            != resolver_type.slot_trusting_same_module()
        {
            return Err(IrError::IfuncResolverTypeChangedBeforeBuild);
        }
        if !matches!(resolver_type.kind(), TypeKind::Pointer { .. }) {
            return Err(IrError::TypeMismatch {
                expected: TypeKindLabel::Pointer,
                got: resolver_type.kind_label(),
            });
        }
        let (globals, name, data) = self.into_data(value_type, resolver);
        globals.install_global_ifunc(name, data)
    }

    /// Lower the builder to its storage payload, holding the slots `build`
    /// admitted rather than anything read off the handles again.
    fn into_data(
        self,
        value_type: TypeSlot,
        resolver: ValueSlot,
    ) -> (Globals<'edit, 'ctx, B>, String, GlobalIfuncData) {
        let GlobalIfuncBuilder {
            globals,
            name,
            value_type: _,
            resolver: _,
            address_space,
            linkage,
            dso_local,
            visibility,
            dll_storage_class,
            thread_local_mode,
            unnamed_addr,
            partition,
        } = self;
        let data = GlobalIfuncData {
            value_type,
            address_space,
            resolver: PublicationCell::new(resolver),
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

/// Ports `GlobalIFunc::isValidLinkage` (`IR/GlobalIFunc.h`):
/// `isExternalLinkage(L) || isLocalLinkage(L) || isWeakLinkage(L) ||
/// isLinkOnceLinkage(L)`. `isWeakLinkage` is `weak` / `weak_odr` only, so
/// `extern_weak` is not valid for an ifunc (`test/Verifier/ifunc.ll`'s
/// `@inval_linkage`).
#[inline]
pub const fn is_valid_ifunc_linkage(linkage: Linkage) -> bool {
    // `isExternalLinkage(L)`
    matches!(linkage, Linkage::External)
        // `isLocalLinkage(L)` — internal or private.
        || matches!(linkage, Linkage::Internal | Linkage::Private)
        // `isWeakLinkage(L)` — `isWeakAnyLinkage` or `isWeakODRLinkage`.
        || matches!(linkage, Linkage::WeakAny | Linkage::WeakOdr)
        // `isLinkOnceLinkage(L)` — `isLinkOnceAnyLinkage` or `isLinkOnceODRLinkage`.
        || matches!(linkage, Linkage::LinkOnceAny | Linkage::LinkOnceOdr)
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> core::fmt::Display for GlobalIfunc<'ctx, B, C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::asm_writer::fmt_ifunc(f, *self)
    }
}
