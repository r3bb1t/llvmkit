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
//! - Basic blocks live in a keyed list. Changes to the list and the
//!   function's properties require a pending edit from the owner.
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

use crate::layout_token::ConstantPublication;
use core::cell::Cell;
use core::iter::FusedIterator;
use core::marker::PhantomData;

use super::AttrIndex;
use super::DebugLoc;
use super::addr_space::AddressSpace;
use super::argument::Argument;
use super::attributes::{
    AttrKind, Attribute, AttributeStorage, AttributeStored, ParameterAttributeFlag,
    ReturnAttributeFlag, StrBoolAttrKind,
};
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
use super::layout_token::LayoutToken;
use super::marker::{Dyn, ReturnMarker, marker_kind_label};
use super::metadata::MetadataAttachmentSet;
use super::metadata::{MetadataAttachmentKind, MetadataId, StoredBrand};
use super::module::{Module, ModuleBrand, ModuleRef, ModuleView, PendingSemanticEdit, Unverified};
use super::pass_context::{FunctionView, Globals};
use super::publication_cell::{PublicationCell, PublicationStorage};
use super::r#type::{Type, TypeData, TypeSlot, TypeSlotAccess};
use super::unnamed_addr::UnnamedAddr;
use super::value::{
    FunctionOperand, GlobalFieldKind, HasDebugLoc, HasName, IsValue, SetName, Typed,
    UseListStorage, Value, ValueData, ValueKindData, ValueSlot, ValueSlotAccess, sealed,
};
use super::value_id::ViewIn;
use super::value_id::{FunctionId, TypedFunctionId};
use super::value_symbol_table::{ParameterNames, PreparedLocalName, ValueSymbolTable};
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
    linkage: PublicationStorage<Linkage>,
    visibility: PublicationStorage<Visibility>,
    dll_storage_class: PublicationStorage<DllStorageClass>,
    /// `GlobalValue::IsDSOLocal`. See [`FunctionValue::is_dso_local`].
    dso_local: PublicationCell<bool>,
    calling_conv: PublicationStorage<CallingConv>,
    unnamed_addr: PublicationStorage<UnnamedAddr>,
    address_space: PublicationStorage<AddressSpace>,
    section: PublicationStorage<Option<String>>,
    partition: PublicationStorage<Option<String>>,
    align: PublicationStorage<MaybeAlign>,
    gc: PublicationStorage<Option<String>>,
    prefix_data: PublicationCell<Option<ValueSlot>>,
    prologue_data: PublicationCell<Option<ValueSlot>>,
    personality_fn: PublicationCell<Option<ValueSlot>>,
    comdat: PublicationStorage<Option<String>>,
    /// One value-id per parameter, in declaration order. Set once at
    /// function-creation time after every argument value-id is known;
    /// LLVM does not allow adding parameters in place afterwards, so
    /// this stays effectively immutable past the constructor.
    pub(super) args: PublicationStorage<Box<[ValueSlot]>>,
    /// The block value ids in layout order. A [`KeyedList`], as upstream's
    /// block list is an intrusive list: inserting next to a block, erasing
    /// one and `splice`-ing one to the end are constant time.
    ///
    /// [`KeyedList`]: crate::keyed_list::KeyedList
    pub(super) basic_blocks: PublicationStorage<crate::keyed_list::KeyedList<ValueSlot>>,
    attributes: PublicationStorage<AttributeStorage>,
    function_attr_groups: PublicationStorage<Vec<u32>>,
    metadata: PublicationStorage<MetadataAttachmentSet<StoredBrand>>,
    /// The intrinsic this function's name and signature declare, if any —
    /// upstream's `IntID`, recomputed on a rename as
    /// `Function::updateAfterNameChange` does.
    pub(super) intrinsic: PublicationStorage<Option<IntrinsicFunctionData>>,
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
        self.layout_token()
            .globals()
            .edit_function(id)?
            .set_linkage(linkage)
    }

    /// Change the visibility of a function in this module and set the
    /// DSO-local bit when implied by its linkage and new visibility.
    pub fn set_function_visibility<R: ReturnMarker>(
        &mut self,
        id: FunctionId<R, B>,
        visibility: Visibility,
    ) -> IrResult<()> {
        self.layout_token()
            .globals()
            .edit_function(id)?
            .set_visibility(visibility)
    }

    /// Set the DSO-local bit of an admitted function through its owner.
    /// A foreign or absent function is refused before any write.
    pub fn set_function_dso_local<R: ReturnMarker>(
        &mut self,
        id: FunctionId<R, B>,
        dso_local: bool,
    ) -> IrResult<()> {
        self.layout_token()
            .globals()
            .edit_function(id)?
            .set_dso_local(dso_local)
    }
}

/// Exclusive access to the properties of one live function.
///
/// Obtain this loan through [`Globals::edit_function`] during construction
/// or a module rewrite. Each setter checks its inputs before publishing.
/// A refusal keeps earlier successful edits and leaves the loan usable.
#[derive(Branded)]
#[branded(Debug)]
pub struct FunctionEditor<'edit, 'ctx, B: ModuleBrand> {
    globals: Globals<'edit, 'ctx, B>,
    target: FunctionValue<'ctx, Dyn, B>,
    revision: Cell<u64>,
}

impl<'edit, 'ctx, B: ModuleBrand> Globals<'edit, 'ctx, B> {
    /// Resolve a live function in this module and lend its property editor.
    pub fn edit_function<R: ReturnMarker>(
        self,
        id: FunctionId<R, B>,
    ) -> IrResult<FunctionEditor<'edit, 'ctx, B>> {
        let target = id.resolve_checked(self.module())?.as_dyn();
        self.module().module().require_coherent()?;
        Ok(FunctionEditor {
            globals: self,
            target,
            revision: Cell::new(0),
        })
    }
}

impl<'ctx, B: ModuleBrand> FunctionEditor<'_, 'ctx, B> {
    fn publish(&mut self, write: impl FnOnce(&PendingSemanticEdit<'_>)) -> IrResult<()> {
        let edit = self
            .globals
            .publication_authority()
            .begin_publication(Some(&self.revision))?;
        write(&edit);
        edit.complete();
        Ok(())
    }

    fn set<T: PartialEq>(&mut self, cell: &PublicationStorage<T>, value: T) -> IrResult<()> {
        if *cell.borrow() == value {
            return self.globals.module().module().require_coherent();
        }
        self.publish(|edit| *cell.write(edit) = value)
    }

    /// Set linkage and apply the visibility, storage and DSO-local rules of
    /// `GlobalValue::setLinkage`.
    pub fn set_linkage(&mut self, linkage: Linkage) -> IrResult<()> {
        let function = self.target;
        let visibility = if linkage.is_local() {
            Visibility::Default
        } else {
            function.visibility()
        };
        let storage = if linkage.is_local() {
            DllStorageClass::Default
        } else {
            function.dll_storage_class()
        };
        let local = function.is_dso_local() || is_implicit_dso_local(linkage, visibility);
        if linkage == function.linkage()
            && visibility == function.visibility()
            && storage == function.dll_storage_class()
            && local == function.is_dso_local()
        {
            return self.globals.module().module().require_coherent();
        }
        self.publish(|edit| {
            *function.data().linkage.write(edit) = linkage;
            *function.data().visibility.write(edit) = visibility;
            *function.data().dll_storage_class.write(edit) = storage;
            function.data().dso_local.set(edit, local);
        })
    }

    /// Set visibility and any DSO-local bit it implies.
    pub fn set_visibility(&mut self, visibility: Visibility) -> IrResult<()> {
        let function = self.target;
        let local =
            function.is_dso_local() || is_implicit_dso_local(function.linkage(), visibility);
        if visibility == function.visibility() && local == function.is_dso_local() {
            return self.globals.module().module().require_coherent();
        }
        self.publish(|edit| {
            *function.data().visibility.write(edit) = visibility;
            function.data().dso_local.set(edit, local);
        })
    }

    /// Set the DSO-local bit explicitly.
    pub fn set_dso_local(&mut self, local: bool) -> IrResult<()> {
        let function = self.target;
        if local == function.is_dso_local() {
            return self.globals.module().module().require_coherent();
        }
        self.publish(|edit| function.data().dso_local.set(edit, local))
    }

    pub fn set_dll_storage_class(&mut self, class: DllStorageClass) -> IrResult<()> {
        self.set(&self.target.data().dll_storage_class, class)
    }

    pub fn set_calling_conv(&mut self, cc: CallingConv) -> IrResult<()> {
        self.set(&self.target.data().calling_conv, cc)
    }

    pub fn set_unnamed_addr(&mut self, value: UnnamedAddr) -> IrResult<()> {
        self.set(&self.target.data().unnamed_addr, value)
    }

    pub fn set_section<S: Into<String>>(&mut self, section: S) -> IrResult<()> {
        self.set(&self.target.data().section, Some(section.into()))
    }

    pub fn clear_section(&mut self) -> IrResult<()> {
        self.set(&self.target.data().section, None)
    }

    pub fn set_partition<P: Into<String>>(&mut self, partition: P) -> IrResult<()> {
        self.set(&self.target.data().partition, Some(partition.into()))
    }

    pub fn clear_partition(&mut self) -> IrResult<()> {
        self.set(&self.target.data().partition, None)
    }

    pub fn set_align(&mut self, align: MaybeAlign) -> IrResult<()> {
        self.set(&self.target.data().align, align)
    }

    pub fn set_gc<G: Into<String>>(&mut self, gc: G) -> IrResult<()> {
        self.set(&self.target.data().gc, Some(gc.into()))
    }

    pub fn clear_gc(&mut self) -> IrResult<()> {
        self.set(&self.target.data().gc, None)
    }

    /// Attach a comdat already declared in the same module.
    pub fn set_comdat<C: Capability>(&mut self, comdat: ComdatRef<'ctx, B, C>) -> IrResult<()> {
        let name = comdat.name_in(self.globals.module().id())?;
        self.set(&self.target.data().comdat, Some(name.to_owned()))
    }

    pub fn clear_comdat(&mut self) -> IrResult<()> {
        self.set(&self.target.data().comdat, None)
    }

    /// Set or replace one metadata attachment. Both the target and the
    /// metadata must belong to this editor's module.
    pub fn set_metadata(
        &mut self,
        kind: MetadataAttachmentKind,
        id: MetadataId<B>,
    ) -> IrResult<()> {
        let module = self.globals.module();
        let id = MetadataId::from_raw(module.id(), module.module().metadata_slot_of(id)?);
        let metadata = &self.target.data().metadata;
        if metadata.borrow().get(&kind) == Some(id) {
            return module.module().require_coherent();
        }
        self.publish(|edit| metadata.write(edit).insert(kind, id))
    }

    /// Add or replace one attribute, mirroring `Function::addAttributeAtIndex`.
    pub fn add_attribute(&mut self, index: AttrIndex, attr: Attribute<'ctx, B>) -> IrResult<()> {
        attr.require_owner(self.globals.module().id())?;
        let stored = AttributeStored::from_attribute(attr);
        let attributes = &self.target.data().attributes;
        if attributes
            .borrow()
            .get(index)
            .is_some_and(|set| set.contains(&stored))
        {
            return self.globals.module().module().require_coherent();
        }
        self.publish(|edit| attributes.write(edit).add_stored(index, stored))
    }

    pub fn add_function_attr_group(&mut self, group: u32) -> IrResult<()> {
        let groups = &self.target.data().function_attr_groups;
        self.publish(|edit| groups.write(edit).push(group))
    }

    pub fn set_attributes(&mut self, attributes: AttributeStorage) -> IrResult<()> {
        attributes.require_owner(self.globals.module().id())?;
        self.set(&self.target.data().attributes, attributes)
    }

    pub fn set_string_attribute<Key: Into<String>, Text: Into<String>>(
        &mut self,
        index: AttrIndex,
        key: Key,
        value: Text,
    ) -> IrResult<()> {
        self.add_attribute(index, Attribute::string(key, value))
    }

    fn set_operand(&mut self, field: FunctionOperand, new: Option<ValueSlot>) -> IrResult<()> {
        let function = self.target;
        if function.data().operand(field).get() == new {
            return self.globals.module().module().require_coherent();
        }
        self.publish(|edit| function.set_operand_in(edit, field, new))
    }

    pub fn set_prefix_data<Data: IsConstant<'ctx, B>>(&mut self, data: Data) -> IrResult<()> {
        let id = data.as_constant().slot_in(self.globals.module().id())?;
        self.set_operand(FunctionOperand::PrefixData, Some(id))
    }

    pub fn clear_prefix_data(&mut self) -> IrResult<()> {
        self.set_operand(FunctionOperand::PrefixData, None)
    }

    pub fn set_prologue_data<Data: IsConstant<'ctx, B>>(&mut self, data: Data) -> IrResult<()> {
        let id = data.as_constant().slot_in(self.globals.module().id())?;
        self.set_operand(FunctionOperand::PrologueData, Some(id))
    }

    pub fn clear_prologue_data(&mut self) -> IrResult<()> {
        self.set_operand(FunctionOperand::PrologueData, None)
    }

    pub fn set_personality_fn<Data: IsConstant<'ctx, B>>(&mut self, data: Data) -> IrResult<()> {
        let id = data.as_constant().slot_in(self.globals.module().id())?;
        self.set_operand(FunctionOperand::PersonalityFn, Some(id))
    }

    pub fn clear_personality_fn(&mut self) -> IrResult<()> {
        self.set_operand(FunctionOperand::PersonalityFn, None)
    }
}

impl FunctionData {
    pub(super) fn attributes(&self) -> core::cell::Ref<'_, AttributeStorage> {
        self.attributes.borrow()
    }

    pub(super) fn function_attr_groups(&self) -> core::cell::Ref<'_, Vec<u32>> {
        self.function_attr_groups.borrow()
    }

    pub(super) fn align(&self) -> MaybeAlign {
        *self.align.borrow()
    }

    pub(super) fn address_space(&self) -> AddressSpace {
        *self.address_space.borrow()
    }

    pub(super) fn unnamed_addr(&self) -> UnnamedAddr {
        *self.unnamed_addr.borrow()
    }

    pub(super) fn resolve_groups(
        &self,
        edit: &PendingSemanticEdit<'_>,
        align: MaybeAlign,
        attributes: AttributeStorage,
    ) {
        *self.align.write(edit) = align;
        *self.attributes.write(edit) = attributes;
        self.function_attr_groups.write(edit).clear();
    }

    fn operand(&self, field: FunctionOperand) -> &PublicationCell<Option<ValueSlot>> {
        match field {
            FunctionOperand::PersonalityFn => &self.personality_fn,
            FunctionOperand::PrefixData => &self.prefix_data,
            FunctionOperand::PrologueData => &self.prologue_data,
        }
    }

    /// RAUW already owns the publication guard and transfers the reverse edge.
    pub(super) fn rewrite_operand(
        &self,
        edit: &PendingSemanticEdit<'_>,
        field: FunctionOperand,
        redirect: impl FnOnce(ValueSlot) -> Option<ValueSlot>,
    ) {
        let cell = self.operand(field);
        if let Some(new) = cell.get().and_then(redirect) {
            cell.set(edit, Some(new));
        }
    }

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
        attributes: AttributeStorage,
    ) -> Self {
        Self {
            signature,
            linkage: PublicationStorage::new(linkage),
            visibility: PublicationStorage::new(Visibility::Default),
            dll_storage_class: PublicationStorage::new(DllStorageClass::Default),
            // The `GlobalValue` constructor's `IsDSOLocal(false)`, then its
            // `setLinkage(Linkage)`, which sets the bit for a local linkage.
            dso_local: PublicationCell::new(is_implicit_dso_local(linkage, Visibility::Default)),
            calling_conv: PublicationStorage::new(calling_conv),
            unnamed_addr: PublicationStorage::new(UnnamedAddr::None),
            address_space: PublicationStorage::new(address_space),
            section: PublicationStorage::new(None),
            partition: PublicationStorage::new(None),
            align: PublicationStorage::new(MaybeAlign::NONE),
            gc: PublicationStorage::new(None),
            prefix_data: PublicationCell::new(None),
            prologue_data: PublicationCell::new(None),
            personality_fn: PublicationCell::new(None),
            comdat: PublicationStorage::new(None),
            args: PublicationStorage::new(Box::new([])),
            basic_blocks: crate::publication_cell::PublicationStorage::new(
                crate::keyed_list::KeyedList::new(),
            ),
            attributes: PublicationStorage::new(attributes),
            function_attr_groups: PublicationStorage::new(Vec::new()),
            metadata: PublicationStorage::new(MetadataAttachmentSet::new()),
            intrinsic: PublicationStorage::new(intrinsic),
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
/// Edit function properties through [`Globals::edit_function`] with this function's id.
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
    /// An interrupted owner cannot issue fresh evidence. A live function
    /// whose return type disagrees with `R` gives [`IrError::ReturnTypeMismatch`].
    pub fn with_return_marker<R: ReturnMarker>(self) -> IrResult<FunctionValue<'ctx, R, B, C>> {
        self.module.require_live(self.id)?;
        require_return_marker::<R, _>(self.return_type())?;
        Ok(FunctionValue {
            id: self.id,
            module: self.module,
            signature: self.signature,
            _r: PhantomData,
        })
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
    /// 2.0), resolvable via [`Module::resolve`](crate::Module::resolve) /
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
    /// A foreign layout token or retired value is refused before mutation.
    pub fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        self.as_erased().set_name(key, name)
    }

    /// Leave this function unnamed. Mirrors `Value::setName("")`.
    ///
    /// A foreign layout token or retired value is refused before mutation.
    pub fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()>
    where
        C: CanMutate,
    {
        self.as_erased().clear_name(key)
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
    /// [`TypedFunctionValue`] facade with [`Module::resolve`](crate::Module::resolve).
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
        self.stored_entry_block().is_some() && self.definition_is_exact()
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
                    && (self.stored_entry_block().is_none()
                        || !self.has_fn_attribute(AttrKind::NoBuiltin))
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

    /// Unnamed-address marker. Mirrors `GlobalValue::getUnnamedAddr`.
    #[inline]
    pub fn unnamed_addr(self) -> UnnamedAddr {
        *self.data().unnamed_addr.borrow()
    }

    #[inline]
    pub fn address_space(self) -> AddressSpace {
        *self.data().address_space.borrow()
    }

    pub fn section(self) -> Option<String> {
        self.data().section.borrow().clone()
    }

    pub fn partition(self) -> Option<String> {
        self.data().partition.borrow().clone()
    }

    #[inline]
    pub fn align(self) -> MaybeAlign {
        *self.data().align.borrow()
    }

    pub fn gc(self) -> Option<String> {
        self.data().gc.borrow().clone()
    }

    fn attached_constant(self, slot: Option<ValueSlot>) -> IrResult<Option<Constant<'ctx, B, C>>> {
        self.module.module().require_coherent()?;
        let Some(slot) = slot else {
            return Ok(None);
        };
        let data = self.module.value_data(slot);
        if data.is_retired(self.module.context(), slot) {
            return Err(IrError::ErasedValueId);
        }
        Ok(Some(Constant::from_parts(Value::from_parts(
            slot,
            self.module,
            data.ty,
        ))))
    }

    /// The diagnostic printer and verifier walk stored operands directly.
    fn stored_constant(self, slot: Option<ValueSlot>) -> Option<Constant<'ctx, B, C>> {
        slot.map(|id| {
            let data = self.module.value_data(id);
            Constant::from_parts(Value::from_parts(id, self.module, data.ty))
        })
    }

    /// The current prefix data, if present.
    ///
    /// # Errors
    /// Refuses an interrupted publication or retired identity.
    pub fn prefix_data(self) -> IrResult<Option<Constant<'ctx, B, C>>> {
        self.attached_constant(self.data().prefix_data.get())
    }

    pub(super) fn stored_prefix_data(self) -> Option<Constant<'ctx, B, C>> {
        self.stored_constant(self.data().prefix_data.get())
    }

    /// The current prologue data, if present.
    ///
    /// # Errors
    /// Refuses an interrupted publication or retired identity.
    pub fn prologue_data(self) -> IrResult<Option<Constant<'ctx, B, C>>> {
        self.attached_constant(self.data().prologue_data.get())
    }

    pub(super) fn stored_prologue_data(self) -> Option<Constant<'ctx, B, C>> {
        self.stored_constant(self.data().prologue_data.get())
    }

    /// The current personality function, if present.
    ///
    /// # Errors
    /// Refuses an interrupted publication or retired identity.
    pub fn personality_fn(self) -> IrResult<Option<Constant<'ctx, B, C>>> {
        self.attached_constant(self.data().personality_fn.get())
    }

    pub(super) fn stored_personality_fn(self) -> Option<Constant<'ctx, B, C>> {
        self.stored_constant(self.data().personality_fn.get())
    }

    /// Comdat reference, if attached, at this function's capability.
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
        self.data().metadata.borrow()
    }

    /// Whether a return or parameter carries an explicit passing convention
    /// (the verifier's musttail ABI kinds or an integer extension attribute).
    pub fn has_passing_attributes(self) -> bool {
        self.data().attributes.borrow().has_passing_attributes()
    }

    pub(super) fn function_attr_groups(self) -> Vec<u32> {
        self.data().function_attr_groups.borrow().clone()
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
    /// [`set_attributes`](FunctionEditor::set_attributes) answers for itself, as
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
        let count = self.data().args.borrow().len();
        let slot = usize::try_from(index)
            .unwrap_or_else(|_| unreachable!("u32 fits in usize on supported targets"));
        let id = self
            .data()
            .args
            .borrow()
            .get(slot)
            .copied()
            .ok_or(IrError::ArgumentIndexOutOfRange { index: slot, count })?;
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

    /// Append a fresh basic block. Mirrors `BasicBlock::Create(ctx, name, parent)`.
    /// A foreign function, invalid name, exhausted suffix or publication
    /// failure leaves the block list intact.
    pub fn append_basic_block<Name>(
        self,
        layout: &mut LayoutToken<'ctx, B>,
        name: Name,
    ) -> IrResult<BasicBlock<'ctx, R, Unterminated, B>>
    where
        Name: Into<String>,
        C: CanMutate,
    {
        layout.block_declarations(self)?.append(name)
    }

    /// Mirrors `BasicBlock::Create(Context, Name, Parent, InsertBefore)`.
    /// The caller checks the anchor and reserves the spelling before
    /// opening the edit that covers this block and any related writes.
    pub(crate) fn insert_basic_block_unchecked(
        self,
        edit: &PendingSemanticEdit<'_>,
        placement: BlockPlacement,
        name: PreparedLocalName<'_>,
    ) -> BasicBlock<'ctx, R, Unterminated, B>
    where
        C: CanMutate,
    {
        let label_ty = edit
            .core()
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let bb_id = edit.push_value(ValueData {
            ty: label_ty,
            name: PublicationStorage::new(None),
            debug_loc: None,
            kind: ValueKindData::BasicBlock(BasicBlockData::new(Some(self.id))),
            use_list: UseListStorage::new(),
        });
        {
            let mut blocks = self.data().basic_blocks.write(edit);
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
        name.publish(edit, bb_id);
        BasicBlock::from_parts(bb_id, self.module.proven_mutable(), label_ty)
    }

    /// Move an already-attached basic block to the end of this function's
    /// block list. Mirrors the `F.splice(F.end(), &F, BB->getIterator())`
    /// step in LLVM's `LLParser::PerFunctionState::defineBB`.
    pub fn move_basic_block_to_end<R2, S2>(
        self,
        layout: &mut LayoutToken<'ctx, B>,
        block: BasicBlock<'ctx, R2, S2, B>,
    ) -> IrResult<()>
    where
        R2: ReturnMarker,
        S2: BlockTerminationState,
        C: CanMutate,
    {
        self.slot_in(layout.module().id())?;
        // Boundary: the caller's block, admitted against this function's
        // module before its parent is compared or this block list is searched.
        let block_id = block.to_erased().slot_in(self.module.id())?;
        let ValueKindData::BasicBlock(data) = &block.to_erased().data().kind else {
            return Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::BasicBlock,
                got: block.to_erased().category().into(),
            });
        };
        if data.parent_id() != Some(self.id) {
            return Err(BlockError::BlockNotInFunction.into());
        }
        let blocks = self.data().basic_blocks.borrow();
        // Constant time, as upstream's splice is, wherever the block sits.
        // The parent was checked above, so a block missing here is a block
        // list out of step with its parents.
        if !blocks.contains(block_id) {
            return Err(BlockError::ParentListMissingBlock.into());
        }
        if blocks.last() == Some(block_id) {
            return Ok(());
        }
        drop(blocks);
        let edit = layout.publication_authority().begin_semantic_edit()?;
        self.data().basic_blocks.write(&edit).push_back(block_id);
        edit.complete();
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
    ) -> Option<FunctionBlock<'ctx, R, B, C>> {
        let block_id = value.slot_in(self.module.id()).ok()?;
        let ValueKindData::BasicBlock(data) = &value.data().kind else {
            return None;
        };
        if data.parent_id() != Some(self.id) {
            return None;
        }
        Some(BasicBlock::from_parts(
            block_id,
            self.module,
            value.ty().slot_trusting_same_module(),
        ))
    }

    /// Snapshot this function's basic-block membership in insertion order.
    /// An incomplete publication returns [`IrError::MutationInterrupted`].
    /// After an edit, resolve a saved block ID for current liveness.
    pub fn basic_blocks(self) -> IrResult<FunctionBasicBlocks<'ctx, R, B, C>> {
        self.module.module().require_coherent()?;
        Ok(self.stored_basic_blocks())
    }

    /// The block list for a publication, diagnostic or admitted body read.
    pub(super) fn stored_basic_blocks(self) -> FunctionBasicBlocks<'ctx, R, B, C> {
        let module = self.module.module();
        let label_ty = module
            .label_type::<B>()
            .as_type()
            .slot_trusting_same_module();
        let ids = self.data().basic_blocks.borrow().to_vec();
        FunctionBasicBlocks {
            ids: ids.into_iter(),
            module: self.module,
            label_ty,
            _r: PhantomData,
        }
    }

    /// The entry block of this function, or `Ok(None)` for a declaration.
    /// Returns the same admission errors as [`Self::basic_blocks`].
    pub fn entry_block(self) -> IrResult<Option<FunctionBlock<'ctx, R, B, C>>> {
        self.module.module().require_coherent()?;
        Ok(self.stored_entry_block())
    }

    pub(super) fn stored_entry_block(self) -> Option<FunctionBlock<'ctx, R, B, C>> {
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
        self.slot_in(module.id())?;
        // Boundary: the caller's value, admitted against this function's
        // module before its parent is compared or a handle is made of it.
        let block_id = value.slot_in(self.module.id())?;
        let ValueKindData::BasicBlock(data) = &value.data().kind else {
            return Err(IrError::ValueCategoryMismatch {
                expected: ValueCategoryLabel::BasicBlock,
                got: value.category().into(),
            });
        };
        if data.parent_id() != Some(self.id) {
            return Err(BlockError::BlockNotInFunction.into());
        }
        let block = BasicBlock::from_parts(
            block_id,
            self.module.proven_mutable(),
            value.ty().slot_trusting_same_module(),
        );
        if block
            .stored_last_instruction()
            .is_some_and(|inst| inst.is_terminator())
        {
            return Err(BlockError::InsertionIntoTerminatedBlock.into());
        }
        Ok(block)
    }
    pub(super) fn remove_local_value_name(self, edit: &PendingSemanticEdit<'_>, id: ValueSlot)
    where
        C: CanMutate,
    {
        self.data().symbol_table.remove_binding(edit, id);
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
}

impl<'ctx, B: ModuleBrand> Globals<'_, 'ctx, B> {
    /// A `ptr`-typed constant referencing this function, as a *distinct* arena
    /// node (`getelementptr inbounds (i8, ptr @<function>, i64 0)`).
    ///
    /// Unlike [`FunctionValue::as_global_constant_ptr`] (which reuses the function's own
    /// value-id, so its arena type is the function *signature*), this interns a
    /// separate `ptr`-typed constant. Needed inside an **aggregate** initializer,
    /// where the assembly writer prints each element's type from the element
    /// value's arena type: a bare function reference would print as `void () @f`
    /// (invalid — "functions are not values"), whereas this prints as a proper
    /// `ptr getelementptr (...)` element. The byte offset is always 0 (the
    /// function entry).
    pub fn as_aggregate_ptr<R: ReturnMarker>(
        &mut self,
        function: FunctionId<R, B>,
        addr_space: AddressSpace,
    ) -> IrResult<Constant<'ctx, B>> {
        let owner = self.module();
        let function = function.resolve_checked(owner)?;
        owner.module().require_no_assembly_observation()?;
        let ptr_ty = owner
            .ptr_type(addr_space)
            .as_type()
            .slot_trusting_same_module();
        let id = ConstantPublication::from_globals(self).intern_constant_gep_offset(
            ptr_ty,
            function.id,
            0,
        );
        Ok(Constant::from_parts(Value::from_parts(id, owner, ptr_ty)))
    }
}

/// The member that takes a [`Mutable`] receiver: the rename hook a mutator
/// runs.
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> FunctionValue<'ctx, R, B, Mutable> {
    /// Publish an operand and its reverse edge together, as in
    /// Function::setHungoffOperand.
    fn set_operand_in(
        self,
        edit: &PendingSemanticEdit<'_>,
        field: FunctionOperand,
        new: Option<ValueSlot>,
    ) {
        let cell = self.data().operand(field);
        edit.retarget_global_field_use(self.id, GlobalFieldKind::Function(field), cell.get(), new);
        cell.set(edit, new);
    }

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
    pub(crate) fn update_after_name_change(self, edit: &PendingSemanticEdit<'_>) {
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
        let ValueKindData::Function(function) = &edit.core().context().value_data(self.id).kind
        else {
            unreachable!("FunctionValue handle invariant: kind is Function");
        };
        *function.intrinsic.write(edit) = intrinsic;
    }
}

/// Block observed through a function, with its return marker and capability.
pub type FunctionBlock<'ctx, R, B, C = Mutable> =
    BasicBlock<'ctx, R, Terminated, B, BlockParamsDyn, C>;

/// Historical block membership captured by [`FunctionValue::basic_blocks`],
/// in insertion order. Each block keeps the function's capability and
/// return marker.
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
    fn block(&self, id: ValueSlot) -> FunctionBlock<'ctx, R, B, C> {
        BasicBlock::from_parts(id, self.module, self.label_ty)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability> Iterator
    for FunctionBasicBlocks<'ctx, R, B, C>
{
    type Item = FunctionBlock<'ctx, R, B, C>;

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

// --------------------------------------------------------------------------
// Marker-narrowing helpers
// --------------------------------------------------------------------------

/// Validate a return marker at a dynamic-to-static boundary. An ID and
/// its views retain the proof because the signature is immutable.
pub(super) fn require_return_marker<R: ReturnMarker, B: ModuleBrand>(
    ty: Type<'_, B, impl Capability>,
) -> IrResult<()> {
    if let Some(expected) = marker_kind_label::<R>()
        && !signature_matches_marker::<R>(ty.data())
    {
        return Err(IrError::ReturnTypeMismatch {
            expected,
            got: ty.kind_label(),
        });
    }
    Ok(())
}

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
    fn set_name<Name>(self, key: &mut LayoutToken<'ctx, B>, name: Name) -> IrResult<()>
    where
        Name: Into<String>,
    {
        FunctionValue::set_name(self, key, name)
    }
    #[inline]
    fn clear_name(self, key: &mut LayoutToken<'ctx, B>) -> IrResult<()> {
        FunctionValue::clear_name(self, key)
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
        match &v.live_data()?.kind {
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
/// [`Globals::add_function_dyn`](crate::Globals::add_function_dyn) and the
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
        self.resolve_checked(module)
    }
}

// --------------------------------------------------------------------------
// FunctionBuilder
// --------------------------------------------------------------------------

/// Builder for [`Globals::function_builder`]. Use this when you want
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
/// let f = key.globals().function_builder::<i32, _>("worker", fn_ty)
///     .linkage(Linkage::Internal)
///     .calling_conv(CallingConv::FAST)
///     .unnamed_addr(UnnamedAddr::Local)
///     .param_name(0, "x")
///     .return_attribute(ReturnAttributeFlag::NO_UNDEF)
///     .build()?;
/// ```
#[derive(Branded)]
#[branded(Debug)]
pub struct FunctionBuilder<'edit, 'ctx, R: ReturnMarker, B: ModuleBrand> {
    globals: Globals<'edit, 'ctx, B>,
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

impl<'edit, 'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> FunctionBuilder<'edit, 'ctx, R, B> {
    /// Crate-internal constructor; users start through
    /// [`Globals::function_builder`].
    pub(super) fn new<N>(
        globals: Globals<'edit, 'ctx, B>,
        name: N,
        signature: FunctionType<'ctx, B, impl Capability>,
    ) -> Self
    where
        N: Into<String>,
    {
        let module = globals.module();
        Self {
            globals,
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

    /// Add a raw attribute and attachment index. Publication admits the
    /// owner of any type payload and checks parameter indices.
    #[must_use]
    pub fn attribute(mut self, index: AttrIndex, attr: Attribute<'ctx, B>) -> Self {
        self.attributes.add(index, attr);
        self
    }

    /// Replace the raw attribute list. Publication admits type owners and
    /// parameter indices in this list.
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

    /// Attach a payload-free flag to the function's return slot.
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{AttrKind, FunctionBuilder, ModuleBrand};
    /// fn wrong_site<B: ModuleBrand>(builder: FunctionBuilder<'_, '_, i32, B>) {
    ///     let _ = builder.return_attribute(AttrKind::NoInline);
    /// }
    /// ```
    #[must_use]
    pub fn return_attribute(self, flag: ReturnAttributeFlag) -> Self {
        self.attribute(AttrIndex::Return, Attribute::Enum(flag.kind()))
    }

    /// Attach a payload-free flag to the parameter at `slot`.
    /// The parameter index is admitted at [`build`](Self::build).
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{AttrKind, FunctionBuilder, ModuleBrand};
    /// fn missing_payload<B: ModuleBrand>(builder: FunctionBuilder<'_, '_, i32, B>) {
    ///     let _ = builder.param_attribute(0, AttrKind::ByVal);
    /// }
    /// ```
    #[must_use]
    pub fn param_attribute(self, slot: u32, flag: ParameterAttributeFlag) -> Self {
        self.attribute(AttrIndex::Param(slot), Attribute::Enum(flag.kind()))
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
    /// [`FunctionValue`] with [`Module::resolve`](crate::Module::resolve).
    ///
    /// The chain up to here stays handle-free: every setter takes and returns
    /// the builder itself, and the borrowing handle exists only inside this
    /// method, where the collected settings are applied.
    ///
    /// Returns [`IrError::ReturnTypeMismatch`] if the signature's
    /// return type does not match the chosen [`ReturnMarker`], and
    /// [`IrError::ForeignType`], [`IrError::ForeignValueId`] or
    /// [`IrError::ForeignComdat`] if the signature, an attribute type, a
    /// constant or the comdat belongs to a different module.
    /// [`IrError::ArgumentIndexOutOfRange`] reports an attribute or name
    /// targeting a parameter the signature does not declare. A refusal
    /// creates no function.
    pub fn build(self) -> IrResult<FunctionId<R, B>> {
        // Boundary: the caller's signature, attributes, constants and comdat, parked by
        // the infallible setters, are admitted against this module before the
        // function is created — `ForeignType` / `ForeignValueId` /
        // `ForeignComdat`.
        let module = self.globals.module();
        let owner = module.id();
        let signature = self.signature.admitted_at(module)?;
        self.attributes.require_owner(owner)?;
        let parameter_count = signature.params().len();
        self.attributes.require_parameter_indices(parameter_count)?;
        let prefix_data = self
            .prefix_data
            .map(|c| c.as_erased().id().slot_in(module))
            .transpose()?;
        let prologue_data = self
            .prologue_data
            .map(|c| c.as_erased().id().slot_in(module))
            .transpose()?;
        let personality_fn = self
            .personality_fn
            .map(|c| c.as_erased().id().slot_in(module))
            .transpose()?;
        let comdat = self
            .comdat
            .map(|comdat| comdat.name_in(owner).map(str::to_owned))
            .transpose()?;
        let names = ParameterNames::prepare(parameter_count, self.param_names)?;
        let (f, edit) =
            self.globals
                .add_function_checked::<R>(&self.name, signature, self.linkage)?;
        *f.data().visibility.write(&edit) = self.visibility;
        *f.data().dll_storage_class.write(&edit) = self.dll_storage_class;
        // The bit `setLinkage` and `setVisibility` leave, then `setDSOLocal`.
        f.data().dso_local.set(
            &edit,
            self.dso_local || is_implicit_dso_local(self.linkage, self.visibility),
        );
        *f.data().calling_conv.write(&edit) = self.calling_conv;
        *f.data().unnamed_addr.write(&edit) = self.unnamed_addr;
        *f.data().address_space.write(&edit) = self.address_space;
        if let Some(section) = self.section {
            *f.data().section.write(&edit) = Some(section);
        }
        if let Some(partition) = self.partition {
            *f.data().partition.write(&edit) = Some(partition);
        }
        *f.data().align.write(&edit) = self.align;
        if let Some(gc) = self.gc {
            *f.data().gc.write(&edit) = Some(gc);
        }
        // Each of these is a use like any other, so the construction path
        // registers the same reverse edge the setters do.
        if let Some(prefix_data) = prefix_data {
            f.set_operand_in(&edit, FunctionOperand::PrefixData, Some(prefix_data));
        }
        if let Some(prologue_data) = prologue_data {
            f.set_operand_in(&edit, FunctionOperand::PrologueData, Some(prologue_data));
        }
        if let Some(personality_fn) = personality_fn {
            f.set_operand_in(&edit, FunctionOperand::PersonalityFn, Some(personality_fn));
        }
        if let Some(comdat) = comdat {
            *f.data().comdat.write(&edit) = Some(comdat);
        }
        *f.data().attributes.write(&edit) = self.attributes;
        for group in self.function_attr_groups {
            let mut groups = f.data().function_attr_groups.write(&edit);
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        names.publish(&edit, &f.data().symbol_table, &f.data().args.borrow());
        edit.complete();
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
