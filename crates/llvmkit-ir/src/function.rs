//! Function value. Mirrors `llvm/include/llvm/IR/Function.h` and
//! `llvm/lib/IR/Function.cpp`.
//!
//! Models `define <ret> @name(<params>) { ... }`
//! with `Linkage`, visibility, DLL storage class, DSO locality, calling
//! convention, [`UnnamedAddr`], address space, section/partition, comdat,
//! alignment, GC, prefix/prologue/personality data, metadata attachments, and
//! per-index attribute slots.
//!
//! ## Storage shape
//!
//! - The function value lives at one value-arena entry.
//! - Each parameter is its own value-arena entry (one argument-category
//!   record per slot), so an `Argument<'ctx, B>` can be `Copy` and
//!   round-trip through the user/use machinery exactly like any other
//!   value.
//! - Basic blocks live in a `RefCell<Vec<ValueSlot>>` so the IrBuilder
//!   can append while holding a `&'ctx ModuleCore` borrow.
//!
//! ## Return-type safety
//!
//! [`FunctionValue<'ctx, R>`] carries a [`ReturnMarker`] generic. A
//! function known to return `i32` is spelled
//! `FunctionValue<'ctx, i32>`; one that returns `void` is
//! `FunctionValue<'ctx, ()>`; parsed / runtime IR uses
//! `FunctionValue<'ctx, Dyn>`. The marker propagates to the function's
//! basic blocks and to any [`IrBuilder`](crate::IrBuilder) positioned
//! inside them, so the builder's `ret` can be statically typed.

use core::cell::{Cell, RefCell};
use core::iter::FusedIterator;
use core::marker::PhantomData;

use super::AttrIndex;
use super::DebugLoc;
use super::addr_space::AddressSpace;
use super::argument::Argument;
use super::attributes::{AttrKind, Attribute, AttributeStorage, AttributeStored, StrBoolAttrKind};
use super::basic_block::{BasicBlock, BasicBlockData};
use super::block_params::BlockParamsDyn;
use super::block_state::{BlockTerminationState, Terminated, Unterminated};
use super::calling_conv::CallingConv;
use super::capability::{CanMutate, Capability, CapabilityOf, Mutable, ReadOnly};
use super::comdat::ComdatRef;
use super::constant::{Constant, IsConstant};
use super::derived_types::FunctionType;
use super::derived_types::{FloatType, IntType};
use super::error::{BlockError, IrError, IrResult, ValueCategoryLabel};
use super::float_kind::FloatKind;
use super::function_signature::{
    FunctionParamList, FunctionReturn, FunctionSignature, TypedFunctionValue,
};
use super::global_value::{
    DllStorageClass, GlobalValue, Linkage, Visibility, is_implicit_dso_local,
};
use super::int_width::IntWidth;
use super::intrinsics::{IntrinsicDescriptor, IntrinsicFunctionData, IntrinsicId};
use super::marker::{Dyn, ReturnMarker, marker_kind_label};
use super::metadata::MetadataAttachmentSet;
use super::metadata::{MetadataAttachmentKind, MetadataId, StoredBrand};
use super::module::{Module, ModuleBrand, ModuleRef, ModuleView, Unverified};
use super::pass_context::FunctionView;
use super::r#type::{Type, TypeData, TypeSlot, TypeSlotAccess};
use super::unnamed_addr::UnnamedAddr;
use super::value::{
    GlobalFieldKind, HasDebugLoc, HasName, IsValue, SetName, Typed, UseList, Value, ValueData,
    ValueKindData, ValueSlot, ValueSlotAccess, sealed,
};
use super::value_id::ViewIn;
use super::value_id::{FunctionId, TypedFunctionId};
use super::value_symbol_table::ValueSymbolTable;
pub(crate) mod address_taken;

use crate::Branded;
use crate::support::alignment::MaybeAlign;
use crate::support::ap_float::ApFloatSemantics;
use crate::support::floating_point_mode::DenormalMode;

// --------------------------------------------------------------------------
// Storage payload
// --------------------------------------------------------------------------

/// Lifetime-free payload stored under
/// [`ValueKindData::Function`](crate::value::ValueKindData::Function).
#[derive(Debug)]
pub(super) struct FunctionData {
    pub(super) signature: TypeSlot,
    linkage: RefCell<Linkage>,
    visibility: RefCell<Visibility>,
    pub(super) dll_storage_class: RefCell<DllStorageClass>,
    /// `GlobalValue::IsDSOLocal`. See [`FunctionValue::is_dso_local`].
    dso_local: Cell<bool>,
    pub(super) calling_conv: RefCell<CallingConv>,
    pub(super) unnamed_addr: RefCell<UnnamedAddr>,
    pub(super) address_space: RefCell<AddressSpace>,
    pub(super) section: RefCell<Option<String>>,
    pub(super) partition: RefCell<Option<String>>,
    pub(super) align: RefCell<MaybeAlign>,
    pub(super) gc: RefCell<Option<String>>,
    pub(super) prefix_data: Cell<Option<ValueSlot>>,
    pub(super) prologue_data: Cell<Option<ValueSlot>>,
    pub(super) personality_fn: Cell<Option<ValueSlot>>,
    pub(super) comdat: RefCell<Option<String>>,
    /// One value-id per parameter, in declaration order. Set once at
    /// function-creation time after every argument value-id is known;
    /// LLVM does not allow adding parameters in place afterwards, so
    /// this stays effectively immutable past the constructor.
    pub(super) args: RefCell<Box<[ValueSlot]>>,
    /// The block value ids in layout order. A [`KeyedList`], as upstream's
    /// block list is an intrusive list: inserting next to a block, erasing
    /// one and `splice`-ing one to the end are constant time.
    ///
    /// [`KeyedList`]: crate::keyed_list::KeyedList
    pub(super) basic_blocks: RefCell<crate::keyed_list::KeyedList<ValueSlot>>,
    pub(super) attributes: RefCell<AttributeStorage>,
    pub(super) function_attr_groups: RefCell<Vec<u32>>,
    pub(super) metadata: RefCell<MetadataAttachmentSet<StoredBrand>>,
    /// The intrinsic this function's name and signature declare, if any —
    /// upstream's `IntID`, recomputed on a rename as
    /// `Function::updateAfterNameChange` does.
    pub(super) intrinsic: RefCell<Option<IntrinsicFunctionData>>,
    pub(super) symbol_table: ValueSymbolTable,
}

impl<B: ModuleBrand> Module<B, Unverified> {
    /// Change the linkage of a function in this module. Local linkage resets
    /// visibility and DLL storage class and sets the DSO-local bit.
    pub fn set_function_linkage<R: ReturnMarker>(
        &mut self,
        id: FunctionId<R, B>,
        linkage: Linkage,
    ) -> IrResult<()> {
        let function = self.try_view(id).ok_or(IrError::ForeignValueId)?;
        let reset_visibility = linkage.is_local();
        let visibility = if reset_visibility {
            Visibility::Default
        } else {
            function.visibility()
        };
        let reset_storage =
            reset_visibility && function.dll_storage_class() != DllStorageClass::Default;
        let set_dso_local = is_implicit_dso_local(linkage, visibility) && !function.is_dso_local();
        if linkage == function.linkage()
            && visibility == function.visibility()
            && !reset_storage
            && !set_dso_local
        {
            return self.core_ref().require_coherent();
        }
        let edit = self.core_ref().begin_semantic_edit()?;
        if reset_visibility {
            *function.data().visibility.borrow_mut() = Visibility::Default;
            *function.data().dll_storage_class.borrow_mut() = DllStorageClass::Default;
        }
        *function.data().linkage.borrow_mut() = linkage;
        if set_dso_local {
            function.data().dso_local.set(true);
        }
        edit.complete();
        Ok(())
    }

    /// Change the visibility of a function in this module and set the
    /// DSO-local bit when implied by its linkage and new visibility.
    pub fn set_function_visibility<R: ReturnMarker>(
        &mut self,
        id: FunctionId<R, B>,
        visibility: Visibility,
    ) -> IrResult<()> {
        let function = self.try_view(id).ok_or(IrError::ForeignValueId)?;
        let set_dso_local =
            is_implicit_dso_local(function.linkage(), visibility) && !function.is_dso_local();
        if visibility == function.visibility() && !set_dso_local {
            return self.core_ref().require_coherent();
        }
        let edit = self.core_ref().begin_semantic_edit()?;
        *function.data().visibility.borrow_mut() = visibility;
        if set_dso_local {
            function.data().dso_local.set(true);
        }
        edit.complete();
        Ok(())
    }

    /// Set the DSO-local bit of an admitted function through its owner.
    /// A foreign or absent function is refused before any write.
    pub fn set_function_dso_local<R: ReturnMarker>(
        &mut self,
        id: FunctionId<R, B>,
        dso_local: bool,
    ) -> IrResult<()> {
        let function = self.try_view(id).ok_or(IrError::ForeignValueId)?;
        if function.is_dso_local() == dso_local {
            return self.core_ref().require_coherent();
        }
        let edit = self.core_ref().begin_semantic_edit()?;
        function.data().dso_local.set(dso_local);
        edit.complete();
        Ok(())
    }
}

impl FunctionData {
    pub(super) fn linkage(&self) -> Linkage {
        *self.linkage.borrow()
    }

    pub(super) fn is_dso_local(&self) -> bool {
        self.dso_local.get()
    }

    pub(super) fn new(
        signature: TypeSlot,
        linkage: Linkage,
        address_space: AddressSpace,
        calling_conv: CallingConv,
        intrinsic: Option<IntrinsicFunctionData>,
    ) -> Self {
        Self {
            signature,
            linkage: RefCell::new(linkage),
            visibility: RefCell::new(Visibility::Default),
            dll_storage_class: RefCell::new(DllStorageClass::Default),
            // The `GlobalValue` constructor's `IsDSOLocal(false)`, then its
            // `setLinkage(Linkage)`, which sets the bit for a local linkage.
            dso_local: Cell::new(is_implicit_dso_local(linkage, Visibility::Default)),
            calling_conv: RefCell::new(calling_conv),
            unnamed_addr: RefCell::new(UnnamedAddr::None),
            address_space: RefCell::new(address_space),
            section: RefCell::new(None),
            partition: RefCell::new(None),
            align: RefCell::new(MaybeAlign::NONE),
            gc: RefCell::new(None),
            prefix_data: Cell::new(None),
            prologue_data: Cell::new(None),
            personality_fn: Cell::new(None),
            comdat: RefCell::new(None),
            args: RefCell::new(Box::new([])),
            basic_blocks: RefCell::new(crate::keyed_list::KeyedList::new()),
            attributes: RefCell::new(AttributeStorage::new()),
            function_attr_groups: RefCell::new(Vec::new()),
            metadata: RefCell::new(MetadataAttachmentSet::new()),
            intrinsic: RefCell::new(intrinsic),
            symbol_table: ValueSymbolTable::new(),
        }
    }
}

// --------------------------------------------------------------------------
// Public handle
// --------------------------------------------------------------------------

/// Where a new block goes in its function's block list: upstream's
/// `InsertBefore` argument to `BasicBlock::Create`, with "after" spelled
/// rather than computed as the next block (`this->getNextNode()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockPlacement {
    /// Last, as `InsertBefore = nullptr` puts it.
    End,
    /// Immediately before the given block.
    Before(ValueSlot),
    /// Immediately after the given block.
    After(ValueSlot),
}

/// Typed handle to a function value parametrised by its return shape.
///
/// The `R: ReturnMarker` parameter encodes the return type at compile
/// time (see [`crate::marker`]). Use [`FunctionValue::as_dyn`]
/// to widen to the runtime-checked [`Dyn`] form.
///
/// `C` is the handle's [`Capability`] (D8): a function viewed through an
/// unverified module is [`Mutable`]; one viewed through a verified module or
/// reached from a read-only view is [`ReadOnly`] and has no setters.
pub struct FunctionValue<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability = Mutable> {
    id: ValueSlot,
    pub(super) module: ModuleRef<'ctx, B, C>,
    /// Cached signature type id. The value's value-arena type is the
    /// pointer-to-function on real LLVM; here we cache the function-
    /// type id directly so `signature()` is a thin lookup.
    signature: TypeSlot,
    pub(super) _r: PhantomData<R>,
}

// Manual derives — `derive` would propagate `R: Trait` bounds that
// callers should not have to spell. The fields themselves are all
// trivially `Copy`/`Hash`/`Eq`.
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Clone for FunctionValue<'ctx, R, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Copy for FunctionValue<'ctx, R, B, C> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> PartialEq
    for FunctionValue<'ctx, R, B, C>
{
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module && self.signature == other.signature
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> Eq for FunctionValue<'ctx, R, B, C> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> core::hash::Hash
    for FunctionValue<'ctx, R, B, C>
{
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.module.hash(h);
        self.signature.hash(h);
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> core::fmt::Debug
    for FunctionValue<'ctx, R, B, C>
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FunctionValue")
            .field("id", &self.id)
            .field("signature", &self.signature)
            .finish()
    }
}

impl<R: ReturnMarker, B: ModuleBrand, C: Capability> CapabilityOf for FunctionValue<'_, R, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand, C: Capability> FunctionValue<'ctx, Dyn, B, C> {
    /// Recover a return marker from a discovered function, preserving its capability.
    ///
    /// # Errors
    ///
    /// Returns [`IrError::ReturnTypeMismatch`] when the IR return type disagrees with `R`.
    pub fn with_return_marker<R: ReturnMarker>(self) -> IrResult<FunctionValue<'ctx, R, B, C>> {
        let ty = self.return_type();
        if let Some(expected) = marker_kind_label::<R>()
            && !signature_matches_marker::<R>(ty.data())
        {
            return Err(IrError::ReturnTypeMismatch {
                expected,
                got: ty.kind_label(),
            });
        }
        Ok(FunctionValue::from_parts_unchecked(self.id, self.module))
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> FunctionValue<'ctx, R, B, C> {
    /// Construct from raw parts. Crate-internal: only the
    /// function-creation paths hand these out, after they've
    /// validated that the signature's return type matches `R`.
    #[inline]
    pub(super) fn from_parts_unchecked<M>(id: ValueSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        let module = module.into();
        let data = module.value_data(id);
        let signature = match &data.kind {
            ValueKindData::Function(f) => f.signature,
            _ => unreachable!("FunctionValue handle invariant: kind is Function"),
        };
        Self {
            id,
            module,
            signature,
            _r: PhantomData,
        }
    }

    /// Widen to the erased [`Value`] handle. The value's IR type is
    /// the function-pointer type; we use the cached signature here
    /// because the slice does not yet need the pointer wrapper, and
    /// LLVM 17+ pointers are opaque (so the signature is the only
    /// useful per-value type-side information). Keeps this handle's
    /// capability.
    #[inline]
    pub fn as_erased(self) -> Value<'ctx, B, C> {
        Value::from_parts(self.id, self.module, self.signature)
    }

    /// Storable, module-tagged [`FunctionId<R>`] for this function (llvmkit
    /// 2.0), resolvable via [`Module::view`](crate::Module::view) /
    /// [`Module::try_view`](crate::Module::try_view). Preserves the
    /// return-shape marker `R`; the signature is recovered from the arena on
    /// view.
    #[inline]
    pub fn id(self) -> FunctionId<R, B> {
        FunctionId::from_raw(self.module.id(), self.id)
    }

    /// Erase the return-shape marker, producing a runtime-checked
    /// [`Dyn`] handle at the same capability.
    #[inline]
    pub fn as_dyn(self) -> FunctionValue<'ctx, Dyn, B, C> {
        FunctionValue {
            id: self.id,
            module: self.module,
            signature: self.signature,
            _r: PhantomData,
        }
    }

    /// This function at [`ReadOnly`]. Always sound — reading is a subset of
    /// mutating — and the way to compare a function reached through a
    /// read-only route with one reached from the module: equality is defined
    /// within one capability.
    #[inline]
    pub fn read_only(self) -> FunctionValue<'ctx, R, B, ReadOnly> {
        FunctionValue {
            id: self.id,
            module: self.module.read_only(),
            signature: self.signature,
            _r: PhantomData,
        }
    }

    /// Read-only function view for analysis and pass contexts.
    #[inline]
    pub fn as_view(self) -> FunctionView<'ctx, B> {
        FunctionView::from(self)
    }

    /// Borrow the storage payload.
    pub(super) fn data(self) -> &'ctx FunctionData {
        match &self.as_erased().data().kind {
            ValueKindData::Function(f) => f,
            _ => unreachable!("FunctionValue handle invariant: kind is Function"),
        }
    }

    /// Function name; [`None`] for an unnamed function, which the printer
    /// numbers. Mirrors `Value::getName`, which answers the empty string there.
    #[inline]
    pub fn name(self) -> Option<String> {
        self.as_erased().name()
    }

    /// Rename this function through its module's symbol table. Mirrors
    /// `Value::setName` on a `Function`: a name another global value holds is
    /// uniqued (`name.1`, or `name1` on an NVPTX module), and the intrinsic
    /// identity is recomputed from the new name
    /// (`Function::updateAfterNameChange`).
    ///
    /// # Errors
    ///
    /// [`IrError::InvalidValueName`] for a name containing a NUL byte, which
    /// `Value::setNameImpl` asserts against; the function keeps its name.
    ///
    /// # Panics
    ///
    /// Panics if `module_token` is not this function's module — reachable
    /// with two modules of one brand, such as two [`Module::dynamic`] values.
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

    /// Leave this function unnamed. Mirrors `Value::setName("")`.
    ///
    /// # Panics
    ///
    /// Panics if `module_token` is not this function's module — reachable
    /// with two modules of one brand, such as two [`Module::dynamic`] values.
    pub fn clear_name(self, module_token: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.as_erased().clear_name(module_token);
    }

    /// Owning module reference.
    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.module.module())
    }

    /// Function signature, at this function's capability.
    #[inline]
    pub fn signature(self) -> FunctionType<'ctx, B, C> {
        FunctionType::new(self.signature, self.module)
    }

    /// Generated intrinsic identity, when this function's name and signature
    /// declare an intrinsic.
    #[inline]
    pub fn intrinsic_id(self) -> Option<IntrinsicId> {
        self.data().intrinsic.borrow().as_ref().map(|data| data.id)
    }

    /// Generated intrinsic descriptor, including overload types, when present,
    /// at this function's capability.
    pub fn intrinsic_descriptor(self) -> Option<IntrinsicDescriptor<'ctx, B, C>> {
        let intrinsic = self.data().intrinsic.borrow();
        let data = intrinsic.as_ref()?;
        let overloads = data
            .overloads
            .iter()
            .map(|id| Type::new(*id, self.module))
            .collect::<Box<[_]>>();
        IntrinsicDescriptor::new(data.id, overloads).ok()
    }

    /// Whether this function's name starts with `llvm.`. Mirrors
    /// `Function::isIntrinsic`, which answers `HasLLVMReservedName` — set from
    /// the name alone, by `Function`'s constructor and
    /// `Function::updateAfterNameChange`. As upstream warns, this can be
    /// `true` while [`Self::intrinsic_id`] answers [`None`]: an `llvm.` name no
    /// intrinsic has, or one whose signature is not the name's.
    #[inline]
    pub fn is_intrinsic(self) -> bool {
        self.name().is_some_and(|name| name.starts_with("llvm."))
    }

    /// Function return type, at this function's capability.
    #[inline]
    pub fn return_type(self) -> Type<'ctx, B, C> {
        self.signature().return_type()
    }

    /// Wrap this function with a typed parameter tuple schema, returning the
    /// storable [`TypedFunctionId`]. Resolve it back into the borrowing
    /// [`TypedFunctionValue`] facade with [`Module::view`](crate::Module::view).
    #[inline]
    pub fn with_typed_params<Params>(self) -> IrResult<TypedFunctionId<R, Params, B>>
    where
        R: FunctionReturn<Marker = R>,
        Params: FunctionParamList,
    {
        TypedFunctionValue::<R, Params, B, C>::try_from_function(self).map(|f| f.id())
    }

    /// Wrap this function with a Rust function-pointer signature schema,
    /// returning the storable [`TypedFunctionId`].
    #[inline]
    pub fn with_typed_signature<Sig>(self) -> IrResult<TypedFunctionId<Sig::Ret, Sig::Params, B>>
    where
        Sig: FunctionSignature,
        Sig::Ret: FunctionReturn<Marker = R>,
    {
        TypedFunctionValue::<Sig::Ret, Sig::Params, B, C>::try_from_function(self).map(|f| f.id())
    }

    /// Linkage of this function.
    #[inline]
    pub fn linkage(self) -> Linkage {
        self.data().linkage()
    }

    #[inline]
    pub fn visibility(self) -> Visibility {
        *self.data().visibility.borrow()
    }

    #[inline]
    pub fn dll_storage_class(self) -> DllStorageClass {
        *self.data().dll_storage_class.borrow()
    }

    #[inline]
    pub fn set_dll_storage_class(self, _module: &'ctx Module<B, Unverified>, cls: DllStorageClass)
    where
        C: CanMutate,
    {
        *self.data().dll_storage_class.borrow_mut() = cls;
    }

    /// Whether the function resolves within its own linkage unit. Mirrors
    /// `GlobalValue::isDSOLocal`: one bit, which `dso_local` and
    /// [`Module::set_function_dso_local`] sets directly. The module's
    /// linkage and visibility setters can also set it when [`Self::is_implicit_dso_local`]
    /// holds.
    #[inline]
    pub fn is_dso_local(self) -> bool {
        self.data().is_dso_local()
    }

    /// Whether this function has a body whose semantics cannot be replaced
    /// with a differently optimized definition. Mirrors
    /// `GlobalValue::hasExactDefinition` and `mayBeDerefined`.
    pub fn has_exact_definition(self) -> bool {
        self.entry_block().is_some() && self.definition_is_exact()
    }

    /// `GlobalValue::isDefinitionExact`, which also classifies declarations.
    pub(crate) fn definition_is_exact(self) -> bool {
        match self.linkage() {
            Linkage::WeakOdr | Linkage::LinkOnceOdr | Linkage::AvailableExternally => false,
            Linkage::WeakAny
            | Linkage::LinkOnceAny
            | Linkage::Common
            | Linkage::ExternalWeak
            | Linkage::External
            | Linkage::Appending
            | Linkage::Internal
            | Linkage::Private => {
                !GlobalValue::Function(self.as_dyn()).is_interposable()
                    && (self.entry_block().is_none() || !self.has_fn_attribute(AttrKind::NoBuiltin))
            }
        }
    }

    /// Mirrors `GlobalValue::isImplicitDSOLocal`: a local linkage, or a
    /// visibility other than the default on any linkage but `extern_weak`.
    #[inline]
    pub fn is_implicit_dso_local(self) -> bool {
        is_implicit_dso_local(self.linkage(), self.visibility())
    }

    /// Calling convention.
    #[inline]
    pub fn calling_conv(self) -> CallingConv {
        *self.data().calling_conv.borrow()
    }

    /// Update calling convention.
    #[inline]
    pub fn set_calling_conv(self, _module: &'ctx Module<B, Unverified>, cc: CallingConv)
    where
        C: CanMutate,
    {
        *self.data().calling_conv.borrow_mut() = cc;
    }

    /// Unnamed-address marker. Mirrors `GlobalValue::getUnnamedAddr`.
    #[inline]
    pub fn unnamed_addr(self) -> UnnamedAddr {
        *self.data().unnamed_addr.borrow()
    }

    /// Update the unnamed-address marker. Mirrors
    /// `GlobalValue::setUnnamedAddr`.
    #[inline]
    pub fn set_unnamed_addr(self, _module: &'ctx Module<B, Unverified>, value: UnnamedAddr)
    where
        C: CanMutate,
    {
        *self.data().unnamed_addr.borrow_mut() = value;
    }

    #[inline]
    pub fn address_space(self) -> AddressSpace {
        *self.data().address_space.borrow()
    }

    #[inline]
    pub fn set_address_space(
        self,
        _module: &'ctx Module<B, Unverified>,
        address_space: AddressSpace,
    ) where
        C: CanMutate,
    {
        *self.data().address_space.borrow_mut() = address_space;
    }

    pub fn section(self) -> Option<String> {
        self.data().section.borrow().clone()
    }

    pub fn set_section<S>(self, _module: &'ctx Module<B, Unverified>, section: S)
    where
        S: Into<String>,
        C: CanMutate,
    {
        *self.data().section.borrow_mut() = Some(section.into());
    }

    pub fn clear_section(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        *self.data().section.borrow_mut() = None;
    }

    pub fn partition(self) -> Option<String> {
        self.data().partition.borrow().clone()
    }

    pub fn set_partition<P>(self, _module: &'ctx Module<B, Unverified>, partition: P)
    where
        P: Into<String>,
        C: CanMutate,
    {
        *self.data().partition.borrow_mut() = Some(partition.into());
    }

    pub fn clear_partition(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        *self.data().partition.borrow_mut() = None;
    }

    #[inline]
    pub fn align(self) -> MaybeAlign {
        *self.data().align.borrow()
    }

    #[inline]
    pub fn set_align(self, _module: &'ctx Module<B, Unverified>, align: MaybeAlign)
    where
        C: CanMutate,
    {
        *self.data().align.borrow_mut() = align;
    }

    pub fn gc(self) -> Option<String> {
        self.data().gc.borrow().clone()
    }

    pub fn set_gc<G>(self, _module: &'ctx Module<B, Unverified>, gc: G)
    where
        G: Into<String>,
        C: CanMutate,
    {
        *self.data().gc.borrow_mut() = Some(gc.into());
    }

    pub fn clear_gc(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        *self.data().gc.borrow_mut() = None;
    }
    pub fn prefix_data(self) -> Option<Constant<'ctx, B, C>> {
        self.data().prefix_data.get().map(|id| {
            let data = self.module.module().context().value_data(id);
            Constant::from_parts(Value::from_parts(id, self.module, data.ty))
        })
    }

    pub fn set_prefix_data<Data>(
        self,
        _module: &'ctx Module<B, Unverified>,
        data: Data,
    ) -> IrResult<()>
    where
        Data: IsConstant<'ctx, B>,
        C: CanMutate,
    {
        let id = self.checked_constant_id(data)?;
        self.retarget_global_field_use(
            GlobalFieldKind::PrefixData,
            self.data().prefix_data.get(),
            Some(id),
        );
        self.data().prefix_data.set(Some(id));
        Ok(())
    }

    pub fn clear_prefix_data(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.retarget_global_field_use(
            GlobalFieldKind::PrefixData,
            self.data().prefix_data.get(),
            None,
        );
        self.data().prefix_data.set(None);
    }

    pub fn prologue_data(self) -> Option<Constant<'ctx, B, C>> {
        self.data().prologue_data.get().map(|id| {
            let data = self.module.module().context().value_data(id);
            Constant::from_parts(Value::from_parts(id, self.module, data.ty))
        })
    }

    pub fn set_prologue_data<Data>(
        self,
        _module: &'ctx Module<B, Unverified>,
        data: Data,
    ) -> IrResult<()>
    where
        Data: IsConstant<'ctx, B>,
        C: CanMutate,
    {
        let id = self.checked_constant_id(data)?;
        self.retarget_global_field_use(
            GlobalFieldKind::PrologueData,
            self.data().prologue_data.get(),
            Some(id),
        );
        self.data().prologue_data.set(Some(id));
        Ok(())
    }

    pub fn clear_prologue_data(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.retarget_global_field_use(
            GlobalFieldKind::PrologueData,
            self.data().prologue_data.get(),
            None,
        );
        self.data().prologue_data.set(None);
    }

    pub fn personality_fn(self) -> Option<Constant<'ctx, B, C>> {
        self.data().personality_fn.get().map(|id| {
            let data = self.module.module().context().value_data(id);
            Constant::from_parts(Value::from_parts(id, self.module, data.ty))
        })
    }

    pub fn set_personality_fn<Data>(
        self,
        _module: &'ctx Module<B, Unverified>,
        data: Data,
    ) -> IrResult<()>
    where
        Data: IsConstant<'ctx, B>,
        C: CanMutate,
    {
        let id = self.checked_constant_id(data)?;
        self.retarget_global_field_use(
            GlobalFieldKind::PersonalityFn,
            self.data().personality_fn.get(),
            Some(id),
        );
        self.data().personality_fn.set(Some(id));
        Ok(())
    }

    pub fn clear_personality_fn(self, _module: &'ctx Module<B, Unverified>)
    where
        C: CanMutate,
    {
        self.retarget_global_field_use(
            GlobalFieldKind::PersonalityFn,
            self.data().personality_fn.get(),
            None,
        );
        self.data().personality_fn.set(None);
    }

    /// Keep a single-slot field's reverse use edge in step with its cell.
    fn retarget_global_field_use(
        self,
        field: GlobalFieldKind,
        old: Option<ValueSlot>,
        new: Option<ValueSlot>,
    ) where
        C: CanMutate,
    {
        self.module
            .module()
            .context()
            .retarget_global_field_use(self.id, field, old, new);
    }

    fn checked_constant_id<Data>(self, data: Data) -> IrResult<ValueSlot>
    where
        Data: IsConstant<'ctx, B>,
    {
        // Boundary: the caller's constant, admitted against this function's
        // module before it is stored.
        data.as_constant().slot_in(self.module.id())
    }

    /// Comdat reference, if attached, at this function's capability.
    pub fn comdat(self) -> Option<ComdatRef<'ctx, B, C>> {
        let name = self.data().comdat.borrow().clone()?;
        self.module.comdat(&name)
    }

    /// Attach a comdat. A comdat another module minted — one that shares
    /// this brand, since a different brand is a type error — is refused with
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
        // Boundary: the caller's comdat, admitted against this function's
        // module before its name is stored.
        let name = comdat.name_in(self.module.id())?;
        *self.data().comdat.borrow_mut() = Some(name.to_owned());
        Ok(())
    }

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

    /// Whether a return or parameter carries an explicit passing convention
    /// (the verifier's musttail ABI kinds or an integer extension attribute).
    pub fn has_passing_attributes(self) -> bool {
        self.data().attributes.borrow().has_passing_attributes()
    }

    /// Add an attribute at `index` to an already-created function.
    /// Mirrors `Function::addAttributeAtIndex`. Complements the
    /// build-time [`function_builder().attribute`](crate::function::FunctionBuilder::attribute)
    /// path for the common case where a function is forward-declared
    /// with [`add_function_dyn`](crate::Module::add_function_dyn) (or
    /// [`add_typed_function`](crate::Module::add_typed_function)) and gains
    /// attributes only once its body is being emitted. De-duplicates by
    /// structural equality.
    #[inline]
    pub fn add_attribute(
        self,
        _module: &'ctx Module<B, Unverified>,
        index: AttrIndex,
        attr: crate::Attribute<'ctx, B>,
    ) where
        C: CanMutate,
    {
        self.data().attributes.borrow_mut().add(index, attr);
    }

    pub fn add_function_attr_group(self, _module: &'ctx Module<B, Unverified>, group: u32)
    where
        C: CanMutate,
    {
        self.data().function_attr_groups.borrow_mut().push(group);
    }
    pub fn set_attributes(self, _module: &'ctx Module<B, Unverified>, attributes: AttributeStorage)
    where
        C: CanMutate,
    {
        *self.data().attributes.borrow_mut() = attributes;
    }

    pub(super) fn function_attr_groups(self) -> Vec<u32> {
        self.data().function_attr_groups.borrow().clone()
    }

    /// Convenience: add a string-valued attribute (`"key"="value"`) at
    /// `index`. Mirrors `Function::addAttributeAtIndex` with a string
    /// attribute, e.g. `"frame-pointer"="all"`.
    #[inline]
    pub fn set_string_attribute<Key, ValueText>(
        self,
        module: &'ctx Module<B, Unverified>,
        index: AttrIndex,
        key: Key,
        value: ValueText,
    ) where
        Key: Into<String>,
        ValueText: Into<String>,
        C: CanMutate,
    {
        self.add_attribute(module, index, crate::Attribute::string(key, value));
    }

    fn string_attribute_in_storage(storage: &AttributeStorage, key: &str) -> Option<String> {
        storage
            .get(AttrIndex::Function)?
            .iter()
            .rev()
            .find_map(|attr| match attr {
                AttributeStored::String {
                    key: attr_key,
                    value,
                } if attr_key == key => Some(value.clone()),
                _ => None,
            })
    }

    /// The parsed value of the boolean string attribute `kind`, or `None`
    /// when the function (and its referenced attribute groups) do not carry
    /// it.
    ///
    /// Mirrors `Attribute::getValueAsBool` (`lib/IR/Attributes.cpp`): the
    /// attribute is `true` exactly when its value text is `"true"` (upstream
    /// asserts the stored text is `""`, `"false"`, or `"true"`). Upstream
    /// folds an absent attribute into `false`; the `Option` keeps absence
    /// distinguishable from an explicit `"false"`.
    pub fn str_bool_attribute(self, kind: StrBoolAttrKind) -> Option<bool> {
        self.function_string_attribute(kind.key())
            .map(|value| value == "true")
    }

    /// Whether this function's attribute list carries the function attribute
    /// `kind`. Ports `Function::hasFnAttribute(Attribute::AttrKind)`
    /// (`IR/Function.h`), which is `AttributeSets.hasFnAttr(Kind)` — the same
    /// question `CallBase::hasFnAttrOnCalledFunction` asks as
    /// `F->getAttributes().hasFnAttr(Kind)`.
    ///
    /// Parsed groups are merged into the list during `validateEndOfModule`.
    /// Modules under construction can still carry pending group numbers.
    ///
    /// An intrinsic declaration needs no third source: the attributes
    /// `Intrinsic::getAttributes` gives it — which upstream's `Function`
    /// constructor installs, and `UpgradeIntrinsicFunction` reinstalls after
    /// parsing — are stored on it by `get_or_insert_intrinsic_declaration`,
    /// the only route that creates a function under an intrinsic's name. What
    /// is read is the list as it stands, so a list replaced through
    /// [`set_attributes`](Self::set_attributes) answers for itself, as
    /// upstream's does after `Function::setAttributes`.
    pub(crate) fn has_fn_attribute(self, kind: AttrKind) -> bool {
        if self
            .data()
            .attributes
            .borrow()
            .has_kind(AttrIndex::Function, kind)
        {
            return true;
        }
        let module = self.module.module();
        self.data()
            .function_attr_groups
            .borrow()
            .iter()
            .any(|group| {
                module
                    .attribute_group(*group)
                    .is_some_and(|storage| storage.has_kind(AttrIndex::Function, kind))
            })
    }

    pub(crate) fn function_string_attribute(self, key: &str) -> Option<String> {
        {
            let attrs = self.data().attributes.borrow();
            if let Some(value) = Self::string_attribute_in_storage(&attrs, key) {
                return Some(value);
            }
        }

        let module = self.module.module();
        for group in self.data().function_attr_groups.borrow().iter().rev() {
            if let Some(storage) = module.attribute_group(*group)
                && let Some(value) = Self::string_attribute_in_storage(&storage, key)
            {
                return Some(value);
            }
        }
        None
    }

    /// Return the representational value of `"denormal-fp-math"`.
    ///
    /// Mirrors `Function::getDenormalModeRaw` in
    /// `llvm/lib/IR/Function.cpp`.
    pub fn denormal_mode_raw(self) -> Option<DenormalMode> {
        DenormalMode::from_attribute_value(
            self.function_string_attribute("denormal-fp-math")
                .as_deref()
                .unwrap_or(""),
        )
    }

    /// Return the representational value of `"denormal-fp-math-f32"`.
    ///
    /// Mirrors `Function::getDenormalModeF32Raw`; `None` means the f32-specific
    /// attribute was not present or could not be parsed.
    pub fn denormal_mode_f32_raw(self) -> Option<DenormalMode> {
        self.function_string_attribute("denormal-fp-math-f32")
            .as_deref()
            .and_then(DenormalMode::from_attribute_value)
    }

    /// Denormal handling mode for a floating-point operation in this function.
    ///
    /// Mirrors `Function::getDenormalMode`: f32-specific attributes override
    /// the generic mode, and invalid generic text makes analysis decline by
    /// returning the dynamic mode.
    pub fn denormal_mode(self, semantics: ApFloatSemantics) -> DenormalMode {
        if semantics == ApFloatSemantics::IeeeSingle
            && let Some(mode) = self.denormal_mode_f32_raw()
        {
            return mode;
        }
        self.denormal_mode_raw()
            .unwrap_or_else(DenormalMode::dynamic)
    }

    /// Number of parameters.
    #[inline]
    pub fn arg_count(self) -> u32 {
        u32::try_from(self.data().args.borrow().len())
            .unwrap_or_else(|_| unreachable!("function has more than u32::MAX params"))
    }

    /// Parameter at slot `index`, at this function's capability. Mirrors
    /// `Function::getArg`.
    pub fn param(self, index: u32) -> IrResult<Argument<'ctx, B, C>> {
        let count = self.arg_count();
        let slot = usize::try_from(index)
            .unwrap_or_else(|_| unreachable!("u32 fits in usize on supported targets"));
        let id = self
            .data()
            .args
            .borrow()
            .get(slot)
            .copied()
            .ok_or(IrError::ArgumentIndexOutOfRange { index, count })?;
        let arg_ty = self
            .signature()
            .params()
            .nth(slot)
            .unwrap_or_else(|| unreachable!("argument count matches signature"))
            .slot_trusting_same_module();
        Ok(Argument::from_parts(
            id,
            self.module,
            arg_ty,
            self.id,
            index,
        ))
    }

    /// Iterate the function parameters in declaration order, at this
    /// function's capability.
    pub fn params(
        self,
    ) -> impl ExactSizeIterator<Item = Argument<'ctx, B, C>> + DoubleEndedIterator + FusedIterator + 'ctx
    {
        let module = self.module;
        let parent = self.id;
        let signature = self.signature;
        let args: Box<[ValueSlot]> = self.data().args.borrow().clone();
        let param_types: Vec<TypeSlot> = FunctionType::new(signature, module)
            .params()
            .map(|t| t.slot_trusting_same_module())
            .collect();
        args.into_vec()
            .into_iter()
            .zip(param_types)
            .enumerate()
            .map(move |(slot, (id, ty))| {
                let slot = u32::try_from(slot)
                    .unwrap_or_else(|_| unreachable!("function parameter slot exceeds u32::MAX"));
                Argument::from_parts(id, module, ty, parent, slot)
            })
    }

    // ---- Basic blocks ----

    /// Append a fresh basic block to this function. Mirrors
    /// `BasicBlock::Create(ctx, name, parent)`. Non-empty names are assigned
    /// through the function's `ValueSymbolTable::rename_value`, so the returned
    /// block already carries its final function-local unique name.
    pub fn append_basic_block<Name>(
        self,
        _module: &'ctx Module<B, Unverified>,
        name: Name,
    ) -> BasicBlock<'ctx, R, Unterminated, B>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.append_basic_block_unchecked(name)
    }

    /// [`append_basic_block`](Self::append_basic_block) without the
    /// `&Module<Unverified>` capability token.
    ///
    /// Crate-internal. The token on the public entry point is a *capability
    /// proof* only — it is bound to `_module` and never read. This variant
    /// exists for callers that have already discharged that proof but cannot
    /// re-present it: [`crate::IrBuilder`] stores only `&ModuleCore` (its
    /// `at_end` constructor is handed a block, not a token), and since a
    /// `Module` now owns its core, the ephemeral token it can reconstruct is a
    /// *local* whose region is too short to satisfy `&'ctx Module<…>`.
    /// Every builder was itself constructed from a module token or from a block
    /// minted through one, so the capability is already established; the
    /// handle's own [`CanMutate`] bound is the type-level half of that proof.
    #[inline]
    pub(crate) fn append_basic_block_unchecked<Name>(
        self,
        name: Name,
    ) -> BasicBlock<'ctx, R, Unterminated, B>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.insert_basic_block_unchecked(BlockPlacement::End, name)
    }

    /// Create a fresh basic block at `placement` in this function's block
    /// list. Mirrors `BasicBlock::Create(Context, Name, Parent,
    /// InsertBefore)`: [`append_basic_block_unchecked`](Self::append_basic_block_unchecked)
    /// is the `InsertBefore = nullptr` case.
    ///
    /// Crate-internal, with the same capability argument as
    /// `append_basic_block_unchecked`. An anchor in `placement` must be one
    /// of this function's blocks; the split routines pass the block they are
    /// splitting, after checking it is.
    pub(crate) fn insert_basic_block_unchecked<Name>(
        self,
        placement: BlockPlacement,
        name: Name,
    ) -> BasicBlock<'ctx, R, Unterminated, B>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        let name = name.into();
        let label_ty = self
            .module
            .module()
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let bb_id = self.module.module().context().push_value(ValueData {
            ty: label_ty,
            name: RefCell::new(None),
            debug_loc: None,
            kind: ValueKindData::BasicBlock(BasicBlockData::new(Some(self.id))),
            use_list: core::cell::RefCell::new(UseList::new()),
        });
        {
            let mut blocks = self.data().basic_blocks.borrow_mut();
            let placed = match placement {
                BlockPlacement::End => {
                    blocks.push_back(bb_id);
                    true
                }
                BlockPlacement::Before(anchor) => blocks.insert_before(anchor, bb_id),
                BlockPlacement::After(anchor) => blocks.insert_after(anchor, bb_id),
            };
            // The split routines check the anchor is in this list first.
            if !placed {
                unreachable!("a block placement's anchor is one of the function's blocks");
            }
        }
        if !name.is_empty() {
            self.set_local_value_name(bb_id, Some(&name));
        }
        BasicBlock::from_parts(bb_id, self.module.proven_mutable(), label_ty)
    }

    /// Move an already-attached basic block to the end of this function's
    /// block list. Mirrors the `F.splice(F.end(), &F, BB->getIterator())`
    /// step in LLVM's `LLParser::PerFunctionState::defineBB`.
    pub fn move_basic_block_to_end<R2, S2>(
        self,
        module: &'ctx Module<B, Unverified>,
        block: BasicBlock<'ctx, R2, S2, B>,
    ) -> IrResult<()>
    where
        R2: ReturnMarker,
        S2: BlockTerminationState,
        C: CanMutate,
    {
        let _ = module;
        // Boundary: the caller's block, admitted against this function's
        // module before its parent is compared or this block list is searched.
        let block_id = block.to_erased().slot_in(self.module.id())?;
        let ValueKindData::BasicBlock(data) = &block.to_erased().data().kind else {
            return Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::BasicBlock,
                got: block.to_erased().category().into(),
            });
        };
        if *data.parent.borrow() != Some(self.id) {
            return Err(BlockError::BlockNotInFunction.into());
        }
        let mut blocks = self.data().basic_blocks.borrow_mut();
        // Constant time, as upstream's splice is, wherever the block sits.
        // The parent was checked above, so a block missing here is a block
        // list out of step with its parents.
        if !blocks.contains(block_id) {
            return Err(BlockError::ParentListMissingBlock.into());
        }
        blocks.push_back(block_id);
        Ok(())
    }

    /// `value` as one of this function's basic blocks, or `None` when it is
    /// not a basic block, is another function's, or is another module's.
    ///
    /// Mirrors `dyn_cast<BasicBlock>(V)` followed by a `BB->getParent() == F`
    /// test, the pair the parser asks of every label it resolves. Constant
    /// time: it reads the value's kind and the block's parent, where
    /// searching [`Self::basic_blocks`] would cost one step per block.
    pub fn basic_block<C2: Capability>(
        self,
        value: Value<'ctx, B, C2>,
    ) -> Option<BasicBlock<'ctx, R, Terminated, B, BlockParamsDyn, C>> {
        let block_id = value.slot_in(self.module.id()).ok()?;
        let ValueKindData::BasicBlock(data) = &value.data().kind else {
            return None;
        };
        if *data.parent.borrow() != Some(self.id) {
            return None;
        }
        Some(BasicBlock::from_parts(
            block_id,
            self.module,
            value.ty().slot_trusting_same_module(),
        ))
    }

    /// Iterate the basic blocks in insertion order as non-insertion
    /// labels/views, at this function's capability.
    pub fn basic_blocks(
        self,
    ) -> impl ExactSizeIterator<Item = BasicBlock<'ctx, R, Terminated, B, BlockParamsDyn, C>>
    + DoubleEndedIterator
    + FusedIterator
    + 'ctx {
        let module = self.module.module();
        let label_ty = module
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let block_module = self.module;
        let ids: Vec<ValueSlot> = self.data().basic_blocks.borrow().to_vec();
        ids.into_iter()
            .map(move |id| BasicBlock::from_parts(id, block_module, label_ty))
    }

    /// The entry block, at this function's capability.
    pub fn entry_block(self) -> Option<BasicBlock<'ctx, R, Terminated, B, BlockParamsDyn, C>> {
        let id = self.data().basic_blocks.borrow().first()?;
        let module = self.module.module();
        Some(BasicBlock::from_parts(
            id,
            self.module,
            module
                .label_type::<B>()
                .as_type()
                .slot_trusting_same_module(),
        ))
    }

    /// Recreate an insertion-capability handle for an unterminated block in this
    /// function. This is the controlled construction path used by parsers for
    /// forward-declared blocks; ordinary block enumeration returns terminated
    /// read-only handles.
    pub fn basic_block_for_construction(
        self,
        module: &'ctx Module<B, Unverified>,
        value: Value<'ctx, B>,
    ) -> IrResult<BasicBlock<'ctx, R, Unterminated, B>>
    where
        C: CanMutate,
    {
        let _ = module;
        // Boundary: the caller's value, admitted against this function's
        // module before its parent is compared or a handle is made of it.
        let block_id = value.slot_in(self.module.id())?;
        let ValueKindData::BasicBlock(data) = &value.data().kind else {
            return Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::BasicBlock,
                got: value.category().into(),
            });
        };
        if *data.parent.borrow() != Some(self.id) {
            return Err(BlockError::BlockNotInFunction.into());
        }
        let block = BasicBlock::from_parts(
            block_id,
            self.module.proven_mutable(),
            value.ty().slot_trusting_same_module(),
        );
        if block.terminator().is_some_and(|inst| inst.is_terminator()) {
            return Err(BlockError::InsertionIntoTerminatedBlock.into());
        }
        Ok(block)
    }
    pub(super) fn set_local_value_name(self, id: ValueSlot, requested: Option<&str>)
    where
        C: CanMutate,
    {
        let value = self.module.module().context().value_data(id);
        // `makeUniqueName` appends a dot only for a `GlobalValue`, which a
        // function-local value never is.
        self.data()
            .symbol_table
            .set_value_name(value, id, requested, false);
    }

    pub(super) fn remove_local_value_name(self, id: ValueSlot)
    where
        C: CanMutate,
    {
        let value = self.module.module().context().value_data(id);
        if let Some(name) = value.name.borrow().as_deref() {
            self.data().symbol_table.remove_value_name(name, id);
        }
    }

    /// View this function as a `ptr`-typed [`Constant`] referencing it by
    /// name — i.e. the constant `ptr @<name>`, suitable as a global
    /// initializer.
    ///
    /// Mirrors LLVM's `GlobalValue`: the function's value type remains its
    /// signature, while the constant's type is the default-address-space
    /// pointer returned by `GlobalValue::getType`.
    #[inline]
    pub fn as_global_constant_ptr(self) -> Constant<'ctx, B, C> {
        let module = self.module.module();
        // A function's address has the function's own address space, not 0.
        // Mirrors `GlobalValue::getType`, which is built from
        // `PointerType::get(C, AddressSpace)`; hard-coding 0 made every
        // reference to a function in a non-zero program address space
        // (`test/Assembler/call-nonzero-program-addrspace.ll`) come out as a
        // plain `ptr`.
        let ptr_ty = module
            .ptr_type::<B>(self.address_space())
            .as_type()
            .slot_trusting_same_module();
        let id = module
            .context()
            .intern_constant_global_value_ref(ptr_ty, self.id);
        Constant::from_parts(Value::from_parts(id, self.module, ptr_ty))
    }

    /// A `ptr`-typed constant referencing this function, as a *distinct* arena
    /// node (`getelementptr inbounds (i8, ptr @<self>, i64 0)`).
    ///
    /// Unlike [`Self::as_global_constant_ptr`] (which reuses the function's own
    /// value-id, so its arena type is the function *signature*), this interns a
    /// separate `ptr`-typed constant. Needed inside an **aggregate** initializer,
    /// where the assembly writer prints each element's type from the element
    /// value's arena type: a bare function reference would print as `void () @f`
    /// (invalid — "functions are not values"), whereas this prints as a proper
    /// `ptr getelementptr (...)` element. The byte offset is always 0 (the
    /// function entry).
    pub fn as_aggregate_ptr(self, addr_space: AddressSpace) -> Constant<'ctx, B, C> {
        let module = self.module.module();
        let ptr_ty = module
            .ptr_type::<B>(addr_space)
            .as_type()
            .slot_trusting_same_module();
        let id = module
            .context()
            .intern_constant_gep_offset(ptr_ty, self.id, 0);
        Constant::from_parts(Value::from_parts(id, self.module, ptr_ty))
    }
}

/// The member that takes a [`Mutable`] receiver: the rename hook a mutator
/// runs.
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> FunctionValue<'ctx, R, B, Mutable> {
    /// Recompute the intrinsic identity from the current name. Ports
    /// `Function::updateAfterNameChange`: a name without the `llvm.` prefix is
    /// no intrinsic (`IntID = Intrinsic::not_intrinsic`), and otherwise
    /// upstream sets `IntID = Intrinsic::lookupIntrinsicID(Name)`. llvmkit's
    /// identity carries the overload types the signature determines, so it is
    /// stored only when this function's signature is the one the name declares
    /// — a name-only identity has no spelling here (`docs/divergences.md`,
    /// the `updateAfterNameChange` entry). `LibFuncCache` and
    /// `HasLLVMReservedName` have no stored counterpart: llvmkit caches no
    /// library-function classification on a function, and
    /// [`Self::is_intrinsic`] reads the reserved prefix from the name.
    pub(crate) fn update_after_name_change(self) {
        let name = self.name().unwrap_or_default();
        let intrinsic = if name.starts_with("llvm.") {
            match self
                .module
                .intrinsic_descriptor_from_signature(&name, self.signature())
            {
                Ok(descriptor) => Some(descriptor.to_function_data()),
                // `lookupIntrinsicID` finds no intrinsic of this name and
                // answers `not_intrinsic`: upstream's answer too.
                Err(IrError::UnknownIntrinsic { .. }) => None,
                // The name resolves to an intrinsic, but no descriptor of it
                // has this signature, or the name's overload suffix does not
                // spell one: `descriptor_for_name`, `function_type_ref` and
                // the final comparison all answer `IntrinsicSignatureMismatch`
                // here. `InvalidOperation` is the same answer from inside the
                // generated tables — an `IIT` entry `iit_descriptors` cannot
                // decode, an overload `append_mangled_type` cannot spell, or an
                // overload that would put an element no vector may hold into a
                // decoded vector (`intrinsics.rs`'s `fixed_vector_type` /
                // `scalable_vector_type` refuse it as that mismatch).
                // Upstream would still store the id (`docs/divergences.md`,
                // the `updateAfterNameChange` entry).
                Err(
                    IrError::IntrinsicSignatureMismatch { .. } | IrError::InvalidOperation { .. },
                ) => None,
                // Read off `intrinsic_descriptor_from_signature`,
                // `descriptor_for_name` and `IntrinsicDescriptor::new`, the
                // one other variant they return is `ForeignType`, which needs
                // a type of another module: this function's own signature and
                // the overloads demangled into its own module are neither.
                // No identity either way.
                Err(_) => None,
            }
        } else {
            None
        };
        *self.data().intrinsic.borrow_mut() = intrinsic;
    }
}

/// Iterator over the basic blocks of one function, in insertion order. The
/// named form of [`FunctionValue::basic_blocks`]'s walk, returned by
/// [`FunctionValue`]'s `IntoIterator`: it snapshots the function's block ids
/// up front, so IR mutation during the walk does not disturb it. `C` is the
/// capability of the function it walks, and of the blocks it yields.
#[derive(Branded)]
#[branded(Debug)]
pub struct FunctionBasicBlocks<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability = Mutable> {
    ids: std::vec::IntoIter<ValueSlot>,
    module: ModuleRef<'ctx, B, C>,
    label_ty: TypeSlot,
    _r: PhantomData<R>,
}

impl<R: ReturnMarker, B: ModuleBrand, C: Capability> CapabilityOf
    for FunctionBasicBlocks<'_, R, B, C>
{
    type Capability = C;
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability>
    FunctionBasicBlocks<'ctx, R, B, C>
{
    /// The block at `id`, as the walk yields it: at the walked function's
    /// capability.
    #[inline]
    fn block(&self, id: ValueSlot) -> BasicBlock<'ctx, R, Terminated, B, BlockParamsDyn, C> {
        BasicBlock::from_parts(id, self.module, self.label_ty)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> Iterator
    for FunctionBasicBlocks<'ctx, R, B, C>
{
    type Item = BasicBlock<'ctx, R, Terminated, B, BlockParamsDyn, C>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let id = self.ids.next()?;
        Some(self.block(id))
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.ids.size_hint()
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> ExactSizeIterator
    for FunctionBasicBlocks<'ctx, R, B, C>
{
    #[inline]
    fn len(&self) -> usize {
        self.ids.len()
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> DoubleEndedIterator
    for FunctionBasicBlocks<'ctx, R, B, C>
{
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        let id = self.ids.next_back()?;
        Some(self.block(id))
    }
}

// The inner `vec::IntoIter` is fused, and `next` forwards to it directly.
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> FusedIterator
    for FunctionBasicBlocks<'ctx, R, B, C>
{
}

/// Iterating a function yields its basic blocks in insertion order (the same
/// walk as [`FunctionValue::basic_blocks`]), matching LLVM's
/// `for (BasicBlock &BB : F)`. Sugar beside the named method, not a
/// replacement.
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> IntoIterator
    for FunctionValue<'ctx, R, B, C>
{
    type Item = BasicBlock<'ctx, R, Terminated, B, BlockParamsDyn, C>;
    type IntoIter = FunctionBasicBlocks<'ctx, R, B, C>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        let module = self.module.module();
        let label_ty = module
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let ids: Vec<ValueSlot> = self.data().basic_blocks.borrow().to_vec();
        FunctionBasicBlocks {
            ids: ids.into_iter(),
            module: self.module,
            label_ty,
            _r: PhantomData,
        }
    }
}

// --------------------------------------------------------------------------
// Marker-narrowing helpers
// --------------------------------------------------------------------------

/// Crate-internal: validate that a function's signature matches the
/// caller's chosen [`ReturnMarker`].
///
/// Mirrors the runtime side of LLVM's `Function::Create` invariant
/// (the `RetTy` template parameter on the C++ IRBuilder enforces this
/// at the type level; we do the same here for static markers, with
/// a runtime fallback for [`Dyn`] / aggregate return types).
pub(super) fn signature_matches_marker<R: ReturnMarker>(ret: &TypeData) -> bool {
    use super::marker::ExpectedRetKind;
    match R::expected_kind() {
        ExpectedRetKind::Dyn => true,
        ExpectedRetKind::Void => matches!(ret, TypeData::Void),
        ExpectedRetKind::Ptr(space) => {
            matches!(ret, TypeData::Pointer { addr_space } if *addr_space == space)
        }
        ExpectedRetKind::IntStatic(b) => matches!(ret, TypeData::Integer { bits } if *bits == b),
        ExpectedRetKind::IntDyn => matches!(ret, TypeData::Integer { .. }),
        // One equality against the crate's single `TypeData` -> label map.
        // This was a seven-arm match on a `&'static str` closed by an
        // `unreachable!`, which is to say a hand-written inverse of a map that
        // already existed — and the panic guarded only the two copies agreeing.
        ExpectedRetKind::FloatStatic(kind) => ret.kind_label() == kind,
        ExpectedRetKind::FloatDyn => matches!(
            ret,
            TypeData::Half
                | TypeData::Bfloat
                | TypeData::Float
                | TypeData::Double
                | TypeData::Fp128
                | TypeData::X86Fp80
                | TypeData::PpcFp128
        ),
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> sealed::Sealed
    for FunctionValue<'ctx, R, B, C>
{
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> IsValue<'ctx, B>
    for FunctionValue<'ctx, R, B, C>
{
    #[inline]
    fn as_erased(self) -> Value<'ctx, B, C> {
        FunctionValue::as_erased(self)
    }
}
crate::value::impl_into_erased_value_for_handle!(FunctionValue[R: ReturnMarker]);
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> Typed<'ctx, B>
    for FunctionValue<'ctx, R, B, C>
{
    #[inline]
    fn ty(self) -> Type<'ctx, B, C> {
        Type::new(self.signature, self.module)
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> HasName<'ctx, B>
    for FunctionValue<'ctx, R, B, C>
{
    #[inline]
    fn name(self) -> Option<String> {
        self.as_erased().name()
    }
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: CanMutate> SetName<'ctx, B>
    for FunctionValue<'ctx, R, B, C>
{
    #[inline]
    fn set_name<Name>(self, module_token: &'ctx Module<B, Unverified>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        FunctionValue::set_name(self, module_token, name)
    }
    #[inline]
    fn clear_name(self, module_token: &'ctx Module<B, Unverified>) {
        FunctionValue::clear_name(self, module_token);
    }
}
impl<R: ReturnMarker, B: ModuleBrand, C: Capability> HasDebugLoc for FunctionValue<'_, R, B, C> {
    #[inline]
    fn debug_loc(self) -> Option<DebugLoc> {
        self.as_erased().debug_loc()
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> From<FunctionValue<'ctx, R, B, C>>
    for Value<'ctx, B, C>
{
    #[inline]
    fn from(f: FunctionValue<'ctx, R, B, C>) -> Self {
        f.as_erased()
    }
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> TryFrom<Value<'ctx, B, C>>
    for FunctionValue<'ctx, Dyn, B, C>
{
    type Error = IrError;
    fn try_from(v: Value<'ctx, B, C>) -> IrResult<Self> {
        match &v.data().kind {
            ValueKindData::Function(f) => Ok(Self {
                // Internal: a re-wrap that keeps `v`'s own module.
                id: v.slot_trusting_same_module(),
                module: v.module,
                signature: f.signature,
                _r: PhantomData,
            }),
            _ => Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::Function,
                got: v.category().into(),
            }),
        }
    }
}

mod into_callee_sealed {
    pub trait Sealed {}
}

/// Values accepted where a builder names a **direct** function callee — the
/// `@name` operand of `call` / `invoke` / `callbr`, as opposed to the
/// function-*pointer* operand of the indirect forms (which take
/// [`IntoPointerValue`](crate::IntoPointerValue)).
///
/// The storable currency at these positions is [`FunctionId`] — that is what
/// [`Module::add_function_dyn`](crate::Module::add_function_dyn) and the
/// [`FunctionBuilder`] hand back and what a struct stores. This trait is the
/// *accepting* bound: it also takes the borrowing [`FunctionValue`] directly,
/// so an in-scope handle can be called without a round trip through the
/// module. Resolution is module-checked and fallible, exactly like
/// [`IntoErasedValue`](crate::IntoErasedValue) at operand positions: a
/// [`FunctionId`] minted in another module yields
/// [`IrError::ForeignValueId`] instead of silently naming a same-numbered slot
/// here.
///
/// The return marker `R` rides through unchanged, so the callee still pins the
/// call's result shape.
pub trait IntoCallee<'ctx, R: ReturnMarker, B: ModuleBrand>: into_callee_sealed::Sealed {
    #[doc(hidden)]
    fn into_callee(self, module: ModuleRef<'ctx, B>) -> IrResult<FunctionValue<'ctx, R, B>>;
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand, C: Capability> into_callee_sealed::Sealed
    for FunctionValue<'ctx, R, B, C>
{
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> IntoCallee<'ctx, R, B>
    for FunctionValue<'ctx, R, B, C>
{
    #[inline]
    fn into_callee(self, module: ModuleRef<'ctx, B>) -> IrResult<FunctionValue<'ctx, R, B>> {
        // Boundary: refuse a handle minted by another module. A handle of any
        // capability is admitted and re-minted at `module`'s, so naming a
        // function as a callee is not mutating it.
        self.admitted_at(module)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> FunctionValue<'ctx, R, B, C> {
    /// Crate-internal: this function admitted at `module` through the checked
    /// door — [`IrError::ForeignValueId`] unless `module` is this function's
    /// own — and re-minted at `module`'s capability. The function twin of
    /// [`Value::admitted_at`](crate::value::Value): how an authority lifts a
    /// function of any capability, taking the capability from a reference it
    /// already holds, never from the operand.
    #[inline]
    pub(crate) fn admitted_at<C2: Capability>(
        self,
        module: ModuleRef<'ctx, B, C2>,
    ) -> IrResult<FunctionValue<'ctx, R, B, C2>> {
        let id = self.slot_in(module.id())?;
        Ok(FunctionValue {
            id,
            module,
            signature: self.signature,
            _r: PhantomData,
        })
    }
}

impl<R: ReturnMarker, B: ModuleBrand> into_callee_sealed::Sealed for FunctionId<R, B> {}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> IntoCallee<'ctx, R, B> for FunctionId<R, B> {
    #[inline]
    fn into_callee(self, module: ModuleRef<'ctx, B>) -> IrResult<FunctionValue<'ctx, R, B>> {
        ViewIn::resolve_in(self, module).ok_or(IrError::ForeignValueId)
    }
}

// --------------------------------------------------------------------------
// FunctionBuilder
// --------------------------------------------------------------------------

/// Builder for [`Module::function_builder`]. Use this when you want
/// to set linkage, calling convention, attributes, parameter names,
/// or `unnamed_addr` at creation time without the call site growing
/// past three arguments.
///
/// The `R: ReturnMarker` parameter selects the typed
/// [`FunctionValue<'ctx, R>`] surface; the [`build`](Self::build)
/// step validates that the signature's return type matches `R` and
/// returns [`IrError::ReturnTypeMismatch`] otherwise.
///
/// ```ignore
/// let f = m.function_builder::<i32, _>("worker", fn_ty)
///     .linkage(Linkage::Internal)
///     .calling_conv(CallingConv::FAST)
///     .unnamed_addr(UnnamedAddr::Local)
///     .param_name(0, "x")
///     .return_attribute(AttrKind::NoUndef)
///     .build()?;
/// ```
#[derive(Branded)]
#[branded(Debug)]
pub struct FunctionBuilder<'ctx, R: ReturnMarker, B: ModuleBrand> {
    module: ModuleRef<'ctx, B>,
    name: String,
    /// Kept at `ReadOnly` — a signature of any capability is accepted — and
    /// admitted against the module at `build`.
    signature: FunctionType<'ctx, B, ReadOnly>,
    linkage: Linkage,
    visibility: Visibility,
    dll_storage_class: DllStorageClass,
    dso_local: bool,
    calling_conv: CallingConv,
    unnamed_addr: UnnamedAddr,
    address_space: AddressSpace,
    section: Option<String>,
    partition: Option<String>,
    align: MaybeAlign,
    gc: Option<String>,
    // Kept at `ReadOnly` — a constant of any capability is accepted — and
    // admitted against the module at `build`.
    prefix_data: Option<Constant<'ctx, B, ReadOnly>>,
    prologue_data: Option<Constant<'ctx, B, ReadOnly>>,
    personality_fn: Option<Constant<'ctx, B, ReadOnly>>,
    /// Kept at `ReadOnly` for the same reason — a comdat of any capability is
    /// accepted — and admitted against the module at `build` before its name
    /// is stored.
    comdat: Option<ComdatRef<'ctx, B, ReadOnly>>,
    attributes: AttributeStorage,
    function_attr_groups: Vec<u32>,
    /// Pending `(slot, name)` pairs to apply after the function value
    /// exists. Slots out of range error at `build()` time.
    param_names: Vec<(u32, String)>,
    _r: PhantomData<R>,
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> FunctionBuilder<'ctx, R, B> {
    /// Crate-internal constructor; users start through
    /// [`Module::function_builder`].
    pub(super) fn new<N>(
        module: ModuleRef<'ctx, B>,
        name: N,
        signature: FunctionType<'ctx, B, impl Capability>,
    ) -> Self
    where
        N: Into<String>,
    {
        Self {
            module,
            name: name.into(),
            signature: signature.read_only(),
            linkage: Linkage::default(),
            visibility: Visibility::Default,
            dll_storage_class: DllStorageClass::Default,
            dso_local: false,
            calling_conv: CallingConv::default(),
            unnamed_addr: UnnamedAddr::None,
            // `Function::Create(Ty, Linkage, N, M)`: with no address space
            // given, `M.getDataLayout().getProgramAddressSpace()`.
            address_space: module.module().data_layout().program_addr_space(),
            section: None,
            partition: None,
            align: MaybeAlign::NONE,
            gc: None,
            prefix_data: None,
            prologue_data: None,
            personality_fn: None,
            comdat: None,
            attributes: AttributeStorage::new(),
            function_attr_groups: Vec::new(),
            param_names: Vec::new(),
            _r: PhantomData,
        }
    }

    /// Override the linkage.
    #[must_use]
    pub fn linkage(mut self, linkage: Linkage) -> Self {
        self.linkage = linkage;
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

    /// Mark the function `dso_local`, as `setDSOLocal(true)` does. A local
    /// linkage or a hidden or protected visibility sets the bit anyway
    /// ([`FunctionValue::is_implicit_dso_local`]).
    #[must_use]
    pub fn dso_local(mut self, dso_local: bool) -> Self {
        self.dso_local = dso_local;
        self
    }

    /// Override the calling convention.
    #[must_use]
    pub fn calling_conv(mut self, cc: CallingConv) -> Self {
        self.calling_conv = cc;
        self
    }

    /// Set the unnamed-address marker. Default is [`UnnamedAddr::None`].
    #[must_use]
    pub fn unnamed_addr(mut self, value: UnnamedAddr) -> Self {
        self.unnamed_addr = value;
        self
    }

    #[must_use]
    pub fn address_space(mut self, address_space: AddressSpace) -> Self {
        self.address_space = address_space;
        self
    }

    pub fn section<Section>(mut self, section: Section) -> Self
    where
        Section: Into<String>,
    {
        self.section = Some(section.into());
        self
    }

    pub fn partition<Partition>(mut self, partition: Partition) -> Self
    where
        Partition: Into<String>,
    {
        self.partition = Some(partition.into());
        self
    }

    #[must_use]
    pub fn align(mut self, align: MaybeAlign) -> Self {
        self.align = align;
        self
    }

    pub fn gc<Gc>(mut self, gc: Gc) -> Self
    where
        Gc: Into<String>,
    {
        self.gc = Some(gc.into());
        self
    }
    pub fn prefix_data<C>(mut self, data: C) -> Self
    where
        C: IsConstant<'ctx, B>,
    {
        self.prefix_data = Some(data.as_constant().read_only());
        self
    }

    pub fn prologue_data<C>(mut self, data: C) -> Self
    where
        C: IsConstant<'ctx, B>,
    {
        self.prologue_data = Some(data.as_constant().read_only());
        self
    }

    pub fn personality_fn<C>(mut self, data: C) -> Self
    where
        C: IsConstant<'ctx, B>,
    {
        self.personality_fn = Some(data.as_constant().read_only());
        self
    }

    /// Attach a comdat. One minted by another module that shares the brand is
    /// refused by [`build`](Self::build) with [`IrError::ForeignComdat`]. A
    /// comdat of any capability is accepted.
    #[must_use]
    pub fn comdat<C: Capability>(mut self, comdat: ComdatRef<'ctx, B, C>) -> Self {
        self.comdat = Some(comdat.read_only());
        self
    }

    #[must_use]
    pub fn attribute(mut self, index: AttrIndex, attr: Attribute<'ctx, B>) -> Self {
        self.attributes.add(index, attr);
        self
    }

    #[must_use]
    pub fn attribute_storage(mut self, attributes: AttributeStorage) -> Self {
        self.attributes = attributes;
        self
    }

    #[must_use]
    pub fn function_attr_group(mut self, group: u32) -> Self {
        if !self.function_attr_groups.contains(&group) {
            self.function_attr_groups.push(group);
        }
        self
    }

    /// Convenience: add an enum-flavored attribute on the function's
    /// return slot. Mirrors `Function::addRetAttr(AttrKind)`.
    #[must_use]
    pub fn return_attribute(self, kind: AttrKind) -> Self {
        let attr = crate::Attribute::enum_attr(kind)
            .unwrap_or_else(|| unreachable!("return_attribute called with non-enum kind"));
        self.attribute(AttrIndex::Return, attr)
    }

    /// Convenience: add an enum-flavored attribute on parameter
    /// `slot`. Mirrors `Function::addParamAttr(slot, AttrKind)`.
    #[must_use]
    pub fn param_attribute(self, slot: u32, kind: AttrKind) -> Self {
        let attr = crate::Attribute::enum_attr(kind)
            .unwrap_or_else(|| unreachable!("param_attribute called with non-enum kind"));
        self.attribute(AttrIndex::Param(slot), attr)
    }

    /// Bind a textual name to parameter `slot`. The name is applied
    /// at [`build`](Self::build) time, after the function value's
    /// argument records exist in the value arena.
    pub fn param_name<Name>(mut self, slot: u32, name: Name) -> Self
    where
        Name: Into<String>,
    {
        self.param_names.push((slot, name.into()));
        self
    }

    /// Materialize the function, returning its storable [`FunctionId`].
    /// Mirrors `Function::Create`. Resolve the id back into a borrowing
    /// [`FunctionValue`] with [`Module::view`](crate::Module::view).
    ///
    /// The chain up to here stays handle-free: every setter takes and returns
    /// the builder itself, and the borrowing handle exists only inside this
    /// method, where the collected settings are applied.
    ///
    /// Returns [`IrError::ReturnTypeMismatch`] if the signature's
    /// return type does not match the chosen [`ReturnMarker`], and
    /// [`IrError::ForeignType`], [`IrError::ForeignValueId`] or
    /// [`IrError::ForeignComdat`] if the signature, a constant or the comdat
    /// was minted by another module sharing this brand; nothing is created.
    pub fn build(self) -> IrResult<FunctionId<R, B>> {
        // Boundary: the caller's signature, constants and comdat, parked by
        // the infallible setters, are admitted against this module before the
        // function is created — `ForeignType` / `ForeignValueId` /
        // `ForeignComdat`.
        let owner = self.module.id();
        let signature = self.signature.admitted_at(self.module)?;
        let prefix_data = self.prefix_data.map(|c| c.slot_in(owner)).transpose()?;
        let prologue_data = self.prologue_data.map(|c| c.slot_in(owner)).transpose()?;
        let personality_fn = self.personality_fn.map(|c| c.slot_in(owner)).transpose()?;
        let comdat = self
            .comdat
            .map(|comdat| comdat.name_in(owner).map(str::to_owned))
            .transpose()?;
        let f = self
            .module
            .add_function_checked::<R, _>(&self.name, signature, self.linkage)?;
        *f.data().visibility.borrow_mut() = self.visibility;
        *f.data().dll_storage_class.borrow_mut() = self.dll_storage_class;
        // The bit `setLinkage` and `setVisibility` leave, then `setDSOLocal`.
        f.data()
            .dso_local
            .set(self.dso_local || is_implicit_dso_local(self.linkage, self.visibility));
        *f.data().calling_conv.borrow_mut() = self.calling_conv;
        *f.data().unnamed_addr.borrow_mut() = self.unnamed_addr;
        *f.data().address_space.borrow_mut() = self.address_space;
        if let Some(section) = self.section {
            *f.data().section.borrow_mut() = Some(section);
        }
        if let Some(partition) = self.partition {
            *f.data().partition.borrow_mut() = Some(partition);
        }
        *f.data().align.borrow_mut() = self.align;
        if let Some(gc) = self.gc {
            *f.data().gc.borrow_mut() = Some(gc);
        }
        // Each of these is a use like any other, so the construction path
        // registers the same reverse edge the setters do.
        if let Some(prefix_data) = prefix_data {
            f.retarget_global_field_use(GlobalFieldKind::PrefixData, None, Some(prefix_data));
            f.data().prefix_data.set(Some(prefix_data));
        }
        if let Some(prologue_data) = prologue_data {
            f.retarget_global_field_use(GlobalFieldKind::PrologueData, None, Some(prologue_data));
            f.data().prologue_data.set(Some(prologue_data));
        }
        if let Some(personality_fn) = personality_fn {
            f.retarget_global_field_use(GlobalFieldKind::PersonalityFn, None, Some(personality_fn));
            f.data().personality_fn.set(Some(personality_fn));
        }
        if let Some(comdat) = comdat {
            *f.data().comdat.borrow_mut() = Some(comdat);
        }
        *f.data().attributes.borrow_mut() = self.attributes;
        for group in self.function_attr_groups {
            let mut groups = f.data().function_attr_groups.borrow_mut();
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        // Apply parameter names.
        for (slot, name) in self.param_names {
            let arg = f.param(slot)?;
            // Internal: `f`'s own argument.
            f.set_local_value_name(arg.slot_trusting_same_module(), Some(&name));
        }
        Ok(f.id())
    }
}

// --------------------------------------------------------------------------
// Per-marker monomorphic constructors used by typed builders
// --------------------------------------------------------------------------
//
// `FunctionValue<'ctx, W>` and friends need integer-typed
// return-type accessors. The relevant per-marker accessors live on
// the type-state-aware impl blocks where the IrBuilder constructs
// them; here we expose only what's universally needed.

impl<'ctx, W: IntWidth + ReturnMarker, B: ModuleBrand + 'ctx, C: Capability>
    FunctionValue<'ctx, W, B, C>
{
    /// Return type as an integer-typed handle, at this function's capability.
    /// Mirrors the `Function::getReturnType()` round-trip on a typed function.
    #[inline]
    pub fn return_int_type(self) -> IntType<'ctx, W, B, C> {
        let signature = self.signature();
        IntType::new(
            signature.return_type().slot_trusting_same_module(),
            self.module,
        )
    }
}

impl<'ctx, K: FloatKind + ReturnMarker, B: ModuleBrand + 'ctx, C: Capability>
    FunctionValue<'ctx, K, B, C>
{
    /// Return type as a kind-typed float handle, at this function's
    /// capability.
    #[inline]
    pub fn return_float_type(self) -> FloatType<'ctx, K, B, C> {
        let signature = self.signature();
        FloatType::new(
            signature.return_type().slot_trusting_same_module(),
            self.module,
        )
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> core::fmt::Display
    for FunctionValue<'ctx, R, B, C>
{
    /// Print the full `define` form -- header, signature, attributes and
    /// every basic block -- exactly as it appears in module output. A
    /// function with no basic blocks prints the one-line `declare` form
    /// instead. Mirrors LLVM's `Function::print`.
    ///
    /// Note this is the *definition*, not the operand form: to print a
    /// function the way it appears as a call operand (`ptr @name`), go
    /// through [`FunctionValue::as_erased`] instead.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        crate::asm_writer::fmt_function(f, self.as_dyn())
    }
}
