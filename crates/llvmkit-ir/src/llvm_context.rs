//! Per-Module interning state. Mirrors the type-storage layout of
//! `llvm/lib/IR/LLVMContextImpl.h` (`LLVMContextImpl`'s `IntegerTypes`
//! / `ArrayTypes` / `FunctionTypes` / `NamedStructTypes` / etc. fields):
//! one `HashMap` per type kind, keyed by the kind's structural fingerprint.
//!
//! Storage layout decisions:
//!
//! - One shared backing arena (`boxcar::Vec<TypeData>`), indexed by
//!   [`TypeSlot`]. Boxcar gives stable addresses under `&self`, so reads
//!   return plain `&TypeData` without `Ref<...>` wrapper noise.
//! - Per-kind intern maps (`int_types: HashMap<u32, TypeSlot>` etc.) instead
//!   of one big `HashMap<TypeKey, TypeSlot>` over a giant enum. Keys stay
//!   small and hash cheaply, and each constructor knows exactly which map
//!   to consult — the same way `LLVMContextImpl` operates.
//! - Singletons (`void`, `half`, ...) live in `OnceCell<TypeSlot>`
//!   slots, lazily filled on first request.
//!
//! `Context` is `pub(crate)` — the public surface is on
//! [`Module`](crate::Module). Promotion to a public `TypePool<'ctx>` is
//! a future-work item if cross-module type sharing ever becomes a need.

use core::cell::{Cell, OnceCell, RefCell};
use core::num::NonZeroU32;
use std::collections::HashMap;

use super::module::PendingSemanticEdit;
use super::use_list::UseList;
use super::value::{GlobalFieldKind, ValueUse};
use crate::addr_space::AddressSpace;
use crate::constant::{ConstantData, ConstantExprData};
use crate::instr_types::{CallAttributeData, CallAttributesSlot};
use crate::r#type::{
    ScalableMemo, SizedMemo, StructBody, TypeData, TypeSlot, TypedPointeeSlot, TypedPointerSlot,
};
use crate::value::{ValueData, ValueKindData, ValueSlot};

use crate::publication_cell::{PublicationCell, PublicationStorage};

pub(crate) struct PreparedStructBody<'ctx> {
    destination: &'ctx PublicationStorage<Option<StructBody>>,
    body: StructBody,
}

impl PreparedStructBody<'_> {
    pub(crate) fn publish(self, edit: &PendingSemanticEdit<'_>) {
        *self.destination.write(edit) = Some(self.body);
    }
}

pub(crate) struct PreparedStructName<'ctx> {
    id: TypeSlot,
    old: Option<&'ctx str>,
    held: &'ctx PublicationCell<Option<usize>>,
    name: AvailableStructName,
}

impl PreparedStructName<'_> {
    pub(crate) fn publish(self, edit: &PendingSemanticEdit<'_>) {
        let ctx = edit.core().context();
        let mut table = ctx.named_struct_types.write(edit);
        if let Some(old) = self.old {
            table.remove(old);
        }
        let name = self.name.unique;
        let stored = if name.is_empty() {
            None
        } else {
            table.insert(name.clone(), self.id);
            Some(ctx.struct_names.push(name))
        };
        ctx.named_struct_types_unique_id.set(edit, self.name.next);
        self.held.set(edit, stored);
    }
}

pub(crate) struct AvailableStructName {
    unique: String,
    next: u32,
}

impl AvailableStructName {
    pub(crate) fn create(self, edit: &PendingSemanticEdit<'_>) -> TypeSlot {
        let ctx = edit.core().context();
        ctx.named_struct_types_unique_id.set(edit, self.next);
        if self.unique.is_empty() {
            ctx.create_anonymous_identified_struct(edit)
        } else {
            ctx.create_named_struct(edit, &self.unique)
        }
    }
}

/// Append-only interning of immutable data. The entry loan excludes
/// writes to the same table until its slot is present. The private
/// constructors below only append a fully formed payload to the arena.
/// No name, use list, existing slot, or caller code participates.
/// Constants with operands must take the separate publication path.
struct InternTable<K, V>(RefCell<HashMap<K, V>>);

impl<K: Eq + core::hash::Hash, V: Copy> InternTable<K, V> {
    fn new() -> Self {
        Self(RefCell::new(HashMap::new()))
    }

    #[inline]
    fn intern(&self, key: K, append: impl FnOnce() -> V) -> V {
        *self.0.borrow_mut().entry(key).or_insert_with(append)
    }
}

pub(crate) struct Context {
    /// Backing arena. `&TypeData` borrows are stable for the lifetime of
    /// the owning module thanks to `boxcar::Vec`'s segmented storage.
    types: boxcar::Vec<TypeData>,

    // ---- Singleton primitives. Each lazily filled on first request.
    void: OnceCell<TypeSlot>,
    label: OnceCell<TypeSlot>,
    metadata: OnceCell<TypeSlot>,
    token: OnceCell<TypeSlot>,
    half: OnceCell<TypeSlot>,
    bfloat: OnceCell<TypeSlot>,
    float: OnceCell<TypeSlot>,
    double: OnceCell<TypeSlot>,
    fp128: OnceCell<TypeSlot>,
    x86_fp80: OnceCell<TypeSlot>,
    ppc_fp128: OnceCell<TypeSlot>,
    x86_amx: OnceCell<TypeSlot>,
    wasm_exnref: OnceCell<TypeSlot>,

    // ---- Parameterised — one map per kind. Keys are small structural
    // fingerprints (mirrors LLVMContextImpl).
    int_types: InternTable<u32, TypeSlot>,
    ptr_types: InternTable<AddressSpace, TypeSlot>,
    array_types: InternTable<(TypeSlot, u64), TypeSlot>,
    fixed_vector_types: InternTable<(TypeSlot, NonZeroU32), TypeSlot>,
    scalable_vector_types: InternTable<(TypeSlot, NonZeroU32), TypeSlot>,
    function_types: InternTable<FunctionKey, TypeSlot>,
    literal_struct_types: InternTable<LiteralStructKey, TypeSlot>,
    named_struct_types: PublicationStorage<HashMap<String, TypeSlot>>,
    /// Insertion-ordered list of named-struct ids, parallel to
    /// `named_struct_types` (which is unordered). Lets the printer emit the
    /// `%Name = type {...}` identity block in declaration order.
    named_struct_order: PublicationStorage<Vec<TypeSlot>>,
    /// Every name an identified struct has held, append-only: `StructType::name`
    /// hands out a `&'ctx str`, which has to outlive a rename.
    struct_names: boxcar::Vec<String>,
    /// The next suffix a renamed struct's colliding name takes. Mirrors
    /// `LLVMContextImpl::NamedStructTypesUniqueID`.
    named_struct_types_unique_id: PublicationCell<u32>,
    /// Typed pointers — `(pointee, address space)` records in a table of their
    /// own, not in the type arena: a typed pointer is no IR type, so no
    /// `TypeSlot` names one. Indexed by `TypedPointerSlot`; uniqued through
    /// `typed_pointer_ids`, as `TypedPointerType::get` uniques per context.
    typed_pointers: RefCell<Vec<(TypedPointeeSlot, AddressSpace)>>,
    typed_pointer_ids: InternTable<(TypedPointeeSlot, AddressSpace), TypedPointerSlot>,
    target_ext_types: InternTable<TargetExtKey, TypeSlot>,

    // ---- Value arena. Like the type arena, `boxcar::Vec` gives
    // stable `&ValueData` borrows under `&self`.
    values: boxcar::Vec<ValueData>,
    // Fresh constant users mutate reverse edges even on fold-only paths.
    // Append-only slots identify these publications without a wrapping counter.
    last_constant_user: Cell<Option<ValueSlot>>,
    publishing_constant: Cell<bool>,

    // Only allocated when the parser mints a placeholder. Constant payloads
    // are immutable. RAUW re-interns their users, so old slots stay incomplete
    // and replacement slots inherit the status of their own operands.
    unresolved_constants: OnceCell<RefCell<HashMap<ValueSlot, ForwardState>>>,

    // ---- Per-kind constant interning. Mirrors
    // `LLVMContextImpl::IntConstants` / `FPConstants` / etc.
    int_constants: IntConstantMap,
    float_constants: FloatConstantMap,
    global_value_ref_constants: InternTable<(TypeSlot, ValueSlot), ValueSlot>,
    gep_offset_constants: RefCell<GepOffsetConstantMap>,
    symbol_delta_constants: RefCell<SymbolDeltaConstantMap>,
    symbol_delta_plus_constants: RefCell<SymbolDeltaPlusConstantMap>,
    null_constants: InternTable<TypeSlot, ValueSlot>,
    undef_constants: InternTable<TypeSlot, ValueSlot>,
    poison_constants: InternTable<TypeSlot, ValueSlot>,
    aggregate_constants: RefCell<AggregateConstantMap>,
    /// `LLVMContextImpl::CAZConstants`: one `ConstantAggregateZero` per type.
    aggregate_zero_constants: InternTable<TypeSlot, ValueSlot>,
    /// One [`ConstantData::Splat`] per vector type and element. Upstream keeps
    /// a splat in whichever map its class lives in (`CDSConstants` for a
    /// `ConstantDataVector`, `VectorConstants` for a `ConstantVector`, the
    /// `ExprConstants` for a scalable `shufflevector`); llvmkit stores every
    /// splat as its one element, so it has one map of its own.
    splat_constants: RefCell<HashMap<(TypeSlot, ValueSlot), ValueSlot>>,
    expr_constants: RefCell<HashMap<ConstantExprData, ValueSlot>>,
    block_address_constants: RefCell<HashMap<(TypeSlot, ValueSlot, ValueSlot), ValueSlot>>,
    dso_local_equivalent_constants: RefCell<HashMap<(TypeSlot, ValueSlot), ValueSlot>>,
    no_cfi_constants: RefCell<HashMap<(TypeSlot, ValueSlot), ValueSlot>>,
    token_none_constant: OnceCell<ValueSlot>,
    target_ext_none_constants: InternTable<TypeSlot, ValueSlot>,
    ptrauth_constants: RefCell<PtrauthConstantMap>,

    // ---- Call-site attribute lists, uniqued as `LLVMContextImpl::AttrsLists`
    // uniques an `AttributeListImpl`. A call site holds a slot into the arena,
    // so `CallBase::setAttributes` swaps the slot and never edits a list
    // another call site shares; the arena is append-only, so a reader's
    // `&CallAttributeData` stays valid however many lists are added after it.
    call_attribute_lists: boxcar::Vec<CallAttributeData>,
    call_attribute_slots: PublicationStorage<HashMap<CallAttributeData, CallAttributesSlot>>,
}

/// Intern key for [`ConstantData::Int`](crate::constant::ConstantData::Int):
/// the integer's type plus its little-endian magnitude words.
type IntConstantMap = InternTable<(TypeSlot, Box<[u64]>), ValueSlot>;
/// Intern key for [`ConstantData::Float`](crate::constant::ConstantData::Float):
/// the float's type plus its IEEE bit pattern (held as a `u128` so
/// every IEEE width up to `fp128` fits without a discriminant).
type FloatConstantMap = InternTable<(TypeSlot, u128), ValueSlot>;
/// Intern key for [`ConstantData::GepOffset`](crate::constant::ConstantData::GepOffset):
/// the pointer type, the host global's value-id, and the byte offset.
type GepOffsetConstantMap = HashMap<(TypeSlot, ValueSlot, i64), ValueSlot>;
/// Intern key for [`ConstantData::SymbolDelta`](crate::constant::ConstantData::SymbolDelta):
/// the integer type and the two symbol value-ids, in order — the delta is not
/// commutative.
type SymbolDeltaConstantMap = HashMap<(TypeSlot, ValueSlot, ValueSlot), ValueSlot>;
/// Intern key for
/// [`ConstantData::SymbolDeltaPlus`](crate::constant::ConstantData::SymbolDeltaPlus):
/// the [`SymbolDeltaConstantMap`] key plus the baked-in addend.
type SymbolDeltaPlusConstantMap = HashMap<(TypeSlot, ValueSlot, ValueSlot, i64), ValueSlot>;
type PtrauthConstantMap = HashMap<
    (
        TypeSlot,
        ValueSlot,
        ValueSlot,
        ValueSlot,
        ValueSlot,
        ValueSlot,
    ),
    ValueSlot,
>;
/// Intern key for `ConstantArray` / `ConstantStruct` / `ConstantVector`
/// payloads: the aggregate's type plus its element value-ids.
type AggregateConstantMap = HashMap<(TypeSlot, Box<[ValueSlot]>), ValueSlot>;

/// Hashable structural key for a function type. Children are already
/// interned, so by-value [`TypeSlot`] equality is exactly LLVM's
/// pointer-equality-after-interning.
#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub(crate) struct FunctionKey {
    pub ret: TypeSlot,
    pub params: Box<[TypeSlot]>,
    pub is_var_arg: bool,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub(crate) struct LiteralStructKey {
    pub elements: Box<[TypeSlot]>,
    pub packed: bool,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub(crate) struct TargetExtKey {
    pub name: String,
    pub type_params: Box<[TypeSlot]>,
    pub int_params: Box<[u32]>,
}

/// Reverse edges can be observed through a shared value. The only writers
/// are pending edits of its owner and the guarded constant interner here.
#[derive(Debug)]
pub(super) struct UseListStorage(RefCell<UseList>);

impl UseListStorage {
    pub(super) fn new() -> Self {
        Self(RefCell::new(UseList::new()))
    }

    pub(super) fn borrow(&self) -> core::cell::Ref<'_, UseList> {
        self.0.borrow()
    }
}

/// A consumed sentinel and the immutable constant users rebuilt during
/// its replacement must no longer be admitted through retained identities.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ForwardState {
    Pending,
    Retired,
}

impl PendingSemanticEdit<'_> {
    /// The arena itself is private to the interner. All other fresh
    /// definitions join their owner's pending publication.
    #[inline]
    pub(crate) fn push_value(&self, value: ValueData) -> ValueSlot {
        self.core().context().push_value(value)
    }

    /// Intern an admitted list while publishing its call or changing its
    /// attributes. Mirrors AttributeList::getImpl's FoldingSet lookup in
    /// LLVMContextImpl::AttrsLists. Equal lists share one slot.
    pub(crate) fn intern_call_attributes(&self, attrs: CallAttributeData) -> CallAttributesSlot {
        let context = self.core().context();
        if let Some(&slot) = context.call_attribute_slots.borrow().get(&attrs) {
            return slot;
        }
        let slot = CallAttributesSlot::from_index(context.call_attribute_lists.push(attrs.clone()));
        context.call_attribute_slots.write(self).insert(attrs, slot);
        slot
    }

    /// A forward reference awaiting its referent.
    ///
    /// **The one constant kind that is deliberately not uniqued.** Placeholders
    /// carry no payload, so every one of them is structurally identical — yet
    /// each stands for a *different* unresolved reference that the parser
    /// replaces individually as the named value is reached. Interning them
    /// would collapse every pending forward reference in a module into one
    /// node, and resolving the first would silently resolve them all. The name
    /// says `push`, not `intern`, for that reason.
    pub(super) fn push_constant_forward_ref_placeholder(&self, ty: TypeSlot) -> ValueSlot {
        let context = self.core().context();
        let id = self.push_value(ValueData {
            ty,
            name: PublicationStorage::new(None),
            debug_loc: None,
            kind: ValueKindData::Constant(ConstantData::ForwardRefPlaceholder),
            use_list: UseListStorage::new(),
        });
        context
            .unresolved_constants
            .get_or_init(RefCell::default)
            .borrow_mut()
            .insert(id, ForwardState::Pending);
        id
    }

    pub(super) fn retire_forward_constant(&self, id: ValueSlot) {
        let context = self.core().context();
        context
            .unresolved_constants
            .get_or_init(RefCell::default)
            .borrow_mut()
            .insert(id, ForwardState::Retired);
    }

    fn use_list_mut(&self, slot: ValueSlot) -> core::cell::RefMut<'_, UseList> {
        self.core().context().use_list_of(slot).0.borrow_mut()
    }

    /// Register `edge` as a new use of `value`.
    ///
    /// Mirrors `Value::addUse` (`Value.h`), which forwards to
    /// `Use::addToList` (`Use.h`): upstream threads its use list through the
    /// uses themselves and a new one becomes the **head**, so the list reads
    /// newest-first. llvmkit stores the same sequence rather than appending,
    /// because the sequence is contractual — `LLParser::sortUseListOrder`
    /// keys each use by its position in it, and
    /// `AsmWriter::predictValueUseListOrder` emits a shuffle against it.
    ///
    /// Amortised constant time, as upstream's is constant: the [`UseList`]
    /// keeps its edges oldest first, so the new head is a push. Shifting a
    /// `Vec` instead made a value with K uses cost K squared to build.
    pub(crate) fn add_use(&self, value: ValueSlot, edge: ValueUse) {
        self.use_list_mut(value).push_front(edge);
    }

    /// Drop the first `edge` from `value`'s use list, if it is there.
    /// Mirrors `Use::removeFromList` (`Use.h`); an operand that names a value
    /// twice holds two equal edges, and each removal takes one. Amortised
    /// constant time, as upstream's unlinking is constant ([`UseList`]).
    pub(crate) fn remove_use(&self, value: ValueSlot, edge: ValueUse) {
        self.use_list_mut(value).remove_first(edge);
    }

    /// Move `edges` — a head-first snapshot of another value's use list —
    /// onto the head of `value`'s.
    ///
    /// Mirrors the drain loop in `Value::replaceAllUsesWith`
    /// (`lib/IR/Value.cpp`), which repeatedly takes the *head* of the old
    /// list and `Use::set`s it, prepending each in turn to the new list. The
    /// net effect reverses the moved run — which is exactly the reversal
    /// `AsmWriter::predictValueUseListOrder` compensates for with its
    /// `GetsReversed` flag, so reproducing it here is what makes a
    /// forward-referenced value's printed shuffle match upstream's.
    pub(crate) fn prepend_moved_uses(&self, value: ValueSlot, edges: &[ValueUse]) {
        if edges.is_empty() {
            return;
        }
        let mut list = self.use_list_mut(value);
        // Prepending each edge in snapshot order leaves the last one at the
        // head: the moved run lands reversed, in front of the list.
        for edge in edges {
            list.push_front(*edge);
        }
    }

    /// Return the current head even if re-uniquing another user rewrote it.
    pub(super) fn pop_use(&self, value: ValueSlot) -> Option<ValueUse> {
        self.use_list_mut(value).pop_front()
    }

    pub(super) fn clear_uses(&self, slot: ValueSlot) {
        self.use_list_mut(slot).clear();
    }

    pub(super) fn remove_all_uses(&self, slot: ValueSlot, edge: ValueUse) {
        self.use_list_mut(slot).remove_all(edge);
    }

    pub(super) fn replace_first_use(&self, slot: ValueSlot, old: ValueUse, new: ValueUse) -> bool {
        self.use_list_mut(slot).replace_first(old, new)
    }

    pub(super) fn replace_use_order(&self, slot: ValueSlot, uses: Vec<ValueUse>) {
        self.use_list_mut(slot).replace_head_first(uses);
    }

    /// Keep the relative order when an interned constant takes the place of
    /// another. The caller rewrites the moved users under the same guard.
    pub(super) fn transfer_constant_users(&self, old: ValueSlot, new: ValueSlot) -> Vec<ValueUse> {
        let moved = core::mem::take(&mut *self.use_list_mut(old)).to_vec();
        let mut list = self.use_list_mut(new);
        for edge in moved.iter().rev() {
            list.push_front(*edge);
        }
        moved
    }

    /// Move a global object's single-slot field edge from `old` to `new`.
    ///
    /// The counterpart of `Use::set` for the fields llvmkit stores as bare
    /// `Cell`s rather than as operands: without this, an initializer or
    /// aliasee would hold a value that neither `num_uses` counts nor RAUW can
    /// find. Callers set the cell; this keeps the reverse edge honest.
    pub(super) fn retarget_global_field_use(
        &self,
        owner: ValueSlot,
        field: GlobalFieldKind,
        old: Option<ValueSlot>,
        new: Option<ValueSlot>,
    ) {
        let context = self.core().context();
        let old = old.map(|slot| context.use_edge_target(slot));
        let new = new.map(|slot| context.use_edge_target(slot));
        if old == new {
            return;
        }
        let edge = ValueUse::GlobalField { owner, field };
        if let Some(old) = old {
            self.remove_use(old, edge);
        }
        if let Some(new) = new {
            self.add_use(new, edge);
        }
    }
}

impl Context {
    pub(crate) fn new() -> Self {
        Self {
            types: boxcar::Vec::new(),
            void: OnceCell::new(),
            label: OnceCell::new(),
            metadata: OnceCell::new(),
            token: OnceCell::new(),
            half: OnceCell::new(),
            bfloat: OnceCell::new(),
            float: OnceCell::new(),
            double: OnceCell::new(),
            fp128: OnceCell::new(),
            x86_fp80: OnceCell::new(),
            ppc_fp128: OnceCell::new(),
            x86_amx: OnceCell::new(),
            wasm_exnref: OnceCell::new(),
            int_types: InternTable::new(),
            ptr_types: InternTable::new(),
            array_types: InternTable::new(),
            fixed_vector_types: InternTable::new(),
            scalable_vector_types: InternTable::new(),
            function_types: InternTable::new(),
            literal_struct_types: InternTable::new(),
            named_struct_types: PublicationStorage::new(HashMap::new()),
            named_struct_order: PublicationStorage::new(Vec::new()),
            struct_names: boxcar::Vec::new(),
            named_struct_types_unique_id: PublicationCell::new(0),
            typed_pointers: RefCell::new(Vec::new()),
            typed_pointer_ids: InternTable::new(),
            target_ext_types: InternTable::new(),
            values: boxcar::Vec::new(),
            last_constant_user: Cell::new(None),
            publishing_constant: Cell::new(false),
            unresolved_constants: OnceCell::new(),
            int_constants: InternTable::new(),
            float_constants: InternTable::new(),
            global_value_ref_constants: InternTable::new(),
            gep_offset_constants: RefCell::new(HashMap::new()),
            symbol_delta_constants: RefCell::new(HashMap::new()),
            symbol_delta_plus_constants: RefCell::new(HashMap::new()),
            null_constants: InternTable::new(),
            undef_constants: InternTable::new(),
            poison_constants: InternTable::new(),
            aggregate_constants: RefCell::new(HashMap::new()),
            aggregate_zero_constants: InternTable::new(),
            splat_constants: RefCell::new(HashMap::new()),
            expr_constants: RefCell::new(HashMap::new()),
            block_address_constants: RefCell::new(HashMap::new()),
            dso_local_equivalent_constants: RefCell::new(HashMap::new()),
            no_cfi_constants: RefCell::new(HashMap::new()),
            token_none_constant: OnceCell::new(),
            target_ext_none_constants: InternTable::new(),
            ptrauth_constants: RefCell::new(HashMap::new()),
            call_attribute_lists: boxcar::Vec::new(),
            call_attribute_slots: PublicationStorage::new(HashMap::new()),
        }
    }

    /// Resolve a type id to its payload. Address is stable for the
    /// lifetime of the owning module.
    pub(crate) fn type_data(&self, id: TypeSlot) -> &TypeData {
        self.types
            .get(id.arena_index())
            .expect("invalid TypeSlot: out of arena range (cross-module mixing?)")
    }

    fn push(&self, data: TypeData) -> TypeSlot {
        let idx = self.types.push(data);
        // Keep the Option niche without narrowing the arena index.
        TypeSlot::from_index(idx)
    }

    // ---- Singleton accessors ----

    pub(crate) fn void(&self) -> TypeSlot {
        self.singleton(&self.void, TypeData::Void)
    }
    pub(crate) fn label(&self) -> TypeSlot {
        self.singleton(&self.label, TypeData::Label)
    }
    pub(crate) fn metadata(&self) -> TypeSlot {
        self.singleton(&self.metadata, TypeData::Metadata)
    }
    pub(crate) fn token(&self) -> TypeSlot {
        self.singleton(&self.token, TypeData::Token)
    }
    pub(crate) fn half(&self) -> TypeSlot {
        self.singleton(&self.half, TypeData::Half)
    }
    pub(crate) fn bfloat(&self) -> TypeSlot {
        self.singleton(&self.bfloat, TypeData::Bfloat)
    }
    pub(crate) fn float(&self) -> TypeSlot {
        self.singleton(&self.float, TypeData::Float)
    }
    pub(crate) fn double(&self) -> TypeSlot {
        self.singleton(&self.double, TypeData::Double)
    }
    pub(crate) fn fp128(&self) -> TypeSlot {
        self.singleton(&self.fp128, TypeData::Fp128)
    }
    pub(crate) fn x86_fp80(&self) -> TypeSlot {
        self.singleton(&self.x86_fp80, TypeData::X86Fp80)
    }
    pub(crate) fn ppc_fp128(&self) -> TypeSlot {
        self.singleton(&self.ppc_fp128, TypeData::PpcFp128)
    }
    pub(crate) fn x86_amx(&self) -> TypeSlot {
        self.singleton(&self.x86_amx, TypeData::X86Amx)
    }
    pub(crate) fn wasm_exnref(&self) -> TypeSlot {
        self.singleton(&self.wasm_exnref, TypeData::WasmExnRef)
    }

    fn singleton(&self, slot: &OnceCell<TypeSlot>, data: TypeData) -> TypeSlot {
        *slot.get_or_init(|| self.push(data))
    }

    // ---- Parameterised constructors ----

    pub(crate) fn int_type(&self, bits: u32) -> TypeSlot {
        self.int_types
            .intern(bits, || self.push(TypeData::Integer { bits }))
    }

    pub(crate) fn ptr_type(&self, addr_space: AddressSpace) -> TypeSlot {
        self.ptr_types
            .intern(addr_space, || self.push(TypeData::Pointer { addr_space }))
    }

    pub(crate) fn array_type(&self, elem: TypeSlot, n: u64) -> TypeSlot {
        let key = (elem, n);
        self.array_types
            .intern(key, || self.push(TypeData::Array { elem, n }))
    }

    /// Interns `<n x elem>`. Mirrors `FixedVectorType::get`'s uniquing; its
    /// `NumElts > 0` assert is `n`'s type. The element rule is the caller's:
    /// the public routes run it (`ModuleRef::vector_type`) or cannot break it
    /// (`VectorType::of`).
    pub(crate) fn fixed_vector_type(&self, elem: TypeSlot, n: NonZeroU32) -> TypeSlot {
        let key = (elem, n);
        self.fixed_vector_types
            .intern(key, || self.push(TypeData::FixedVector { elem, n }))
    }

    /// Interns `<vscale x min x elem>`. Mirrors `ScalableVectorType::get`'s
    /// uniquing; its `MinNumElts > 0` assert is `min`'s type. The element
    /// rule is the caller's, as for [`Self::fixed_vector_type`].
    pub(crate) fn scalable_vector_type(&self, elem: TypeSlot, min: NonZeroU32) -> TypeSlot {
        let key = (elem, min);
        self.scalable_vector_types
            .intern(key, || self.push(TypeData::ScalableVector { elem, min }))
    }

    /// Mirrors `VectorType::get(Type *ElementType, unsigned NumElements, bool
    /// Scalable)` (`DerivedTypes.h`), which dispatches to
    /// `FixedVectorType::get` / `ScalableVectorType::get` on the flag.
    ///
    /// The two siblings above are those two; this is the form the
    /// `ShuffleVectorInst(Value *, Value *, ArrayRef<int>, ...)` constructor
    /// writes in its initializer list, so reproducing that constructor means
    /// writing the same call. The view-level twin of this function, spelled the
    /// same way, is `constant_fold::vector_type_with_scalability`.
    pub(crate) fn vector_type_with_scalability(
        &self,
        elem: TypeSlot,
        n: NonZeroU32,
        scalable: bool,
    ) -> TypeSlot {
        if scalable {
            self.scalable_vector_type(elem, n)
        } else {
            self.fixed_vector_type(elem, n)
        }
    }

    pub(crate) fn function_type(
        &self,
        ret: TypeSlot,
        params: Box<[TypeSlot]>,
        is_var_arg: bool,
    ) -> crate::IrResult<TypeSlot> {
        require_function_parameter_count(params.len())?;
        let key = FunctionKey {
            ret,
            params: params.clone(),
            is_var_arg,
        };
        Ok(self.function_types.intern(key, || {
            self.push(TypeData::Function {
                ret,
                params,
                is_var_arg,
            })
        }))
    }

    pub(crate) fn literal_struct_type(&self, elements: Box<[TypeSlot]>, packed: bool) -> TypeSlot {
        let key = LiteralStructKey {
            elements: elements.clone(),
            packed,
        };
        self.literal_struct_types.intern(key, || {
            self.push(TypeData::Struct(crate::r#type::StructTypeData {
                identity: crate::r#type::StructIdentity::Literal,
                body: PublicationStorage::new(Some(StructBody { elements, packed })),
                schema_held: OnceCell::new(),
                sized: Cell::new(SizedMemo::NotKnown),
                scalable: Cell::new(ScalableMemo::Unknown),
                non_local_target_ext: Cell::new(None),
            }))
        })
    }

    /// The typed pointer to `pointee` in `addr_space`, uniqued. Mirrors
    /// `TypedPointerType::get`'s `ASTypedPointerTypes` lookup.
    pub(crate) fn typed_pointer_type(
        &self,
        pointee: TypedPointeeSlot,
        addr_space: AddressSpace,
    ) -> TypedPointerSlot {
        let key = (pointee, addr_space);
        self.typed_pointer_ids.intern(key, || {
            let mut table = self.typed_pointers.borrow_mut();
            let id = TypedPointerSlot::from_index(table.len());
            table.push(key);
            id
        })
    }

    /// The `(pointee, address space)` record behind `slot`.
    pub(crate) fn typed_pointer_data(
        &self,
        slot: TypedPointerSlot,
    ) -> (TypedPointeeSlot, AddressSpace) {
        self.typed_pointers
            .borrow()
            .get(slot.table_index())
            .copied()
            .unwrap_or_else(|| unreachable!("a TypedPointerSlot indexes its own context's table"))
    }

    pub(crate) fn target_ext_type(
        &self,
        name: String,
        type_params: Box<[TypeSlot]>,
        int_params: Box<[u32]>,
    ) -> TypeSlot {
        let key = TargetExtKey {
            name: name.clone(),
            type_params: type_params.clone(),
            int_params: int_params.clone(),
        };
        self.target_ext_types.intern(key, || {
            self.push(TypeData::TargetExt(crate::r#type::TargetExtTypeData {
                name,
                type_params,
                int_params,
            }))
        })
    }

    /// Insert a fresh name after admission has established its absence.
    pub(crate) fn create_named_struct(
        &self,
        edit: &PendingSemanticEdit<'_>,
        name: &str,
    ) -> TypeSlot {
        let id = self.push(TypeData::Struct(crate::r#type::StructTypeData {
            identity: crate::r#type::StructIdentity::Identified {
                name: PublicationCell::new(Some(self.struct_names.push(name.to_owned()))),
            },
            body: PublicationStorage::new(None),
            schema_held: OnceCell::new(),
            sized: Cell::new(SizedMemo::NotKnown),
            scalable: Cell::new(ScalableMemo::Unknown),
            non_local_target_ext: Cell::new(None),
        }));
        self.named_struct_types
            .write(edit)
            .insert(name.to_owned(), id);
        self.named_struct_order.write(edit).push(id);
        id
    }

    /// An identified struct with no name — what `%0 = type { i32 }` is.
    /// Mirrors `StructType::create(Context)` with no name argument.
    ///
    /// Never interned: two anonymous identified structs with the same body are
    /// still two types, which is the whole point of the identified regime.
    pub(crate) fn create_anonymous_identified_struct(
        &self,
        edit: &PendingSemanticEdit<'_>,
    ) -> TypeSlot {
        let id = self.push(TypeData::Struct(crate::r#type::StructTypeData {
            identity: crate::r#type::StructIdentity::Identified {
                name: PublicationCell::new(None),
            },
            body: PublicationStorage::new(None),
            schema_held: OnceCell::new(),
            sized: Cell::new(SizedMemo::NotKnown),
            scalable: Cell::new(ScalableMemo::Unknown),
            non_local_target_ext: Cell::new(None),
        }));
        self.named_struct_order.write(edit).push(id);
        id
    }

    /// Hold the struct `id`, and every struct it holds by value, by name: a
    /// schema minted it or a whole check confirmed it, so a `StructOf` or a
    /// `SchemaValue` may rest on that name from here on, and
    /// `TypeWriter::set_struct_name` refuses it. A struct already held has its own
    /// fields held, and a by-value body is finite (`prepare_struct_body`), so
    /// the walk ends.
    pub(crate) fn hold_schema_struct(&self, id: TypeSlot) {
        let Some(data) = self.type_data(id).as_struct() else {
            return;
        };
        // Mark the permanent hold before following shared or recursive children.
        if data.schema_held.set(()).is_err() {
            return;
        }
        if let Some(body) = data.body.borrow().as_ref() {
            for element in &body.elements {
                self.hold_schema_struct(*element);
            }
        }
    }

    /// The name at `index` in the list of every name a struct has held.
    pub(crate) fn struct_name(&self, index: usize) -> Option<&str> {
        self.struct_names.get(index).map(String::as_str)
    }

    /// Rename the identified struct `id`, or remove its name with an empty
    /// `name`. Mirrors `StructType::setName` (`lib/IR/Type.cpp`), arm for arm:
    /// the same name changes nothing, the old name leaves the table first, and
    /// a name in use takes the first free `.N` suffix from
    /// `NamedStructTypesUniqueID`, a counter that only rises.
    pub(crate) fn prepare_struct_name(
        &self,
        id: TypeSlot,
        name: &str,
    ) -> crate::IrResult<Option<PreparedStructName<'_>>> {
        let data = self
            .type_data(id)
            .as_struct()
            .ok_or(crate::IrError::LiteralStructNameNotSettable)?;
        let crate::r#type::StructIdentity::Identified { name: held } = &data.identity else {
            return Err(crate::IrError::LiteralStructNameNotSettable);
        };
        let old = data.identity.name(self);
        if data.schema_held.get().is_some() {
            return Err(crate::IrError::SchemaStructNameNotSettable {
                name: old.unwrap_or_default().to_owned(),
            });
        }
        if old.unwrap_or_default() == name {
            return Ok(None);
        }
        Ok(Some(PreparedStructName {
            id,
            old,
            held,
            name: self.available_struct_name(name, old)?,
        }))
    }

    /// LLVM StructType::setName removes the old name before probing.
    /// Ignore that same slot here to make the probe read-only.
    pub(crate) fn available_struct_name(
        &self,
        name: &str,
        old: Option<&str>,
    ) -> crate::IrResult<AvailableStructName> {
        let table = self.named_struct_types.borrow();
        let initial = self.named_struct_types_unique_id.get();
        let mut next = initial;
        let mut unique = name.to_owned();
        if !name.is_empty() {
            while old != Some(unique.as_str()) && table.contains_key(&unique) {
                unique = format!("{name}.{next}");
                next = next.wrapping_add(1);
                if initial == next && old != Some(unique.as_str()) && table.contains_key(&unique) {
                    return Err(crate::IrError::StructNameExhausted);
                }
            }
        }
        Ok(AvailableStructName { unique, next })
    }

    /// This anonymous identified struct's position among the module's
    /// anonymous identified structs — the number `AsmWriter` prints it under.
    /// Mirrors `TypePrinting::NumberedTypes`, which counts only the unnamed
    /// ones.
    pub(crate) fn anonymous_identified_struct_number(&self, id: TypeSlot) -> Option<u32> {
        let mut number: u32 = 0;
        for &candidate in self.named_struct_order.borrow().iter() {
            let TypeData::Struct(data) = self.type_data(candidate) else {
                continue;
            };
            if !data.identity.is_anonymous_identified() {
                continue;
            }
            if candidate == id {
                return Some(number);
            }
            number = number.saturating_add(1);
        }
        None
    }

    pub(crate) fn named_struct(&self, name: &str) -> Option<TypeSlot> {
        self.named_struct_types.borrow().get(name).copied()
    }

    /// Named-struct ids in insertion (declaration) order. Cloned out of the
    /// `RefCell` to avoid holding a borrow across the caller's work, matching
    /// the `ModuleCore::iter_functions`/`iter_globals` snapshot pattern
    /// (the crate-internal iterators, not the public `functions()`/
    /// `globals()` surface).
    pub(crate) fn iter_named_structs(&self) -> Vec<TypeSlot> {
        self.named_struct_order.borrow().clone()
    }

    pub(crate) fn prepare_struct_body(
        &self,
        id: TypeSlot,
        body: StructBody,
    ) -> crate::IrResult<PreparedStructBody<'_>> {
        let data = self
            .type_data(id)
            .as_struct()
            .ok_or(crate::IrError::LiteralStructBodyNotSettable)?;
        if data.identity.is_literal() {
            return Err(crate::IrError::LiteralStructBodyNotSettable);
        }
        if data.body.borrow().is_some() {
            return Err(crate::IrError::StructBodyAlreadySet {
                name: data.identity.name(self).unwrap_or_default().to_owned(),
            });
        }
        if self.body_would_be_recursive(id, &body) {
            return Err(crate::IrError::RecursiveStructBody {
                name: data.identity.name(self).unwrap_or_default().to_owned(),
            });
        }
        Ok(PreparedStructBody {
            destination: &data.body,
            body,
        })
    }

    /// Mirrors `StructType::checkBody`: one worklist, a `SmallSetVector`
    /// upstream, of every type `body` reaches, each entered once, so the
    /// check costs the distinct types reached. A walk from each element
    /// with a fresh visited list, searched linearly, cost each element its
    /// whole reach again: a wide body over a shared struct was quadratic.
    fn body_would_be_recursive(&self, target: TypeSlot, body: &StructBody) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut worklist = Vec::new();
        let mut enqueue = |ty: TypeSlot, worklist: &mut Vec<TypeSlot>| {
            if seen.insert(ty) {
                worklist.push(ty);
            }
        };
        for &elem in &body.elements {
            enqueue(elem, &mut worklist);
        }
        let mut next = 0;
        while let Some(&ty) = worklist.get(next) {
            next += 1;
            if ty == target {
                return true;
            }
            // `Worklist.insert_range(Ty->subtypes())`.
            match self.type_data(ty) {
                TypeData::Function { ret, params, .. } => {
                    enqueue(*ret, &mut worklist);
                    for &param in params.iter() {
                        enqueue(param, &mut worklist);
                    }
                }
                TypeData::Array { elem, .. }
                | TypeData::FixedVector { elem, .. }
                | TypeData::ScalableVector { elem, .. } => enqueue(*elem, &mut worklist),
                // `target` is never borrowed here: reaching it returned above.
                TypeData::Struct(s) => {
                    if let Some(body) = s.body.borrow().as_ref() {
                        for &elem in &body.elements {
                            enqueue(elem, &mut worklist);
                        }
                    }
                }
                TypeData::TargetExt(data) => {
                    for &param in data.type_params.iter() {
                        enqueue(param, &mut worklist);
                    }
                }
                TypeData::Void
                | TypeData::Half
                | TypeData::Bfloat
                | TypeData::Float
                | TypeData::Double
                | TypeData::X86Fp80
                | TypeData::Fp128
                | TypeData::PpcFp128
                | TypeData::X86Amx
                | TypeData::WasmExnRef
                | TypeData::Label
                | TypeData::Metadata
                | TypeData::Token
                | TypeData::Integer { .. }
                | TypeData::Pointer { .. } => {}
            }
        }
        false
    }

    // ---- Value arena ----

    /// Resolve a value-id to its payload. Address is stable for the
    /// lifetime of the owning module.
    pub(crate) fn value_data(&self, id: ValueSlot) -> &ValueData {
        match self.values.get(id.arena_index()) {
            Some(d) => d,
            None => unreachable!("invalid ValueSlot: out of arena range (cross-module mixing?)"),
        }
    }

    /// How many values the arena holds. A slot whose index is at least this
    /// count was pushed after the count was read.
    pub(crate) fn value_count(&self) -> usize {
        self.values.count()
    }

    /// Push a fresh value to the arena and return its id.
    #[cfg(test)]
    pub(crate) fn push_unlinked_fixture(&self, data: ValueData) -> ValueSlot {
        self.push_value(data)
    }

    fn push_value(&self, data: ValueData) -> ValueSlot {
        let idx = self.values.push(data);
        ValueSlot::from_index(idx)
    }

    // ---- Call-site attribute lists ----

    /// The attribute list a call site's slot names. Address is stable for the
    /// lifetime of the owning module, as [`Self::value_data`]'s is.
    pub(crate) fn call_attributes(&self, slot: CallAttributesSlot) -> &CallAttributeData {
        match self.call_attribute_lists.get(slot.arena_index()) {
            Some(attrs) => attrs,
            None => unreachable!(
                "invalid CallAttributesSlot: minted only by intern_call_attributes on this context"
            ),
        }
    }

    pub(super) fn last_constant_user(&self) -> Option<ValueSlot> {
        self.last_constant_user.get()
    }

    pub(super) fn publishing_constant(&self) -> bool {
        self.publishing_constant.get()
    }

    /// Publish the value, its reverse edges and the interning entry together.
    /// No client code runs here. An interrupted insert must stay detectable
    /// even if a later constant is successfully interned.
    fn publish_constant_user<K: Eq + core::hash::Hash>(
        &self,
        data: ValueData,
        table: &RefCell<HashMap<K, ValueSlot>>,
        key: K,
    ) -> ValueSlot {
        let interrupted = self.publishing_constant.replace(true);
        let user = self.push_value(data);
        if let ValueKindData::Constant(data) = &self.value_data(user).kind {
            let mut unresolved = self.unresolved_constants.get().map(RefCell::borrow_mut);
            data.for_each_operand(|operand| {
                if let Some(slots) = &mut unresolved
                    && slots.contains_key(&operand)
                {
                    slots.insert(user, ForwardState::Pending);
                }
                // This new constant owns its publication. No body revision
                // is spent, and an unwind leaves publishing_constant set.
                self.last_constant_user.set(Some(user));
                self.use_list_of(operand)
                    .0
                    .borrow_mut()
                    .push_front(ValueUse::Constant(user));
            });
        }
        table.borrow_mut().insert(key, user);
        self.publishing_constant.set(interrupted);
        user
    }

    /// The value a use edge should be registered against.
    ///
    /// llvmkit gives a global object its *value* type and interns a separate
    /// pointer-typed [`ConstantData::GlobalValueRef`] to stand for `@name`
    /// where a constant is wanted. Upstream has no such node: a `GlobalValue`
    /// **is** a pointer-typed `Constant`, so a field or operand naming one is
    /// a `Use` of the global itself.
    ///
    /// Registering on the wrapper instead would not merely relabel the edge,
    /// it would lose count — the wrapper is *interned*, so three aliases of
    /// one global share one node and `getNumUses` answers 1 where upstream
    /// answers 3. `uselistorder`, whose index vector has to name every use
    /// exactly once, is where that stops being invisible.
    pub(crate) fn use_edge_target(&self, value: ValueSlot) -> ValueSlot {
        Self::referenced_global(self.value_data(value)).unwrap_or(value)
    }

    #[inline]
    fn referenced_global(data: &ValueData) -> Option<ValueSlot> {
        match &data.kind {
            ValueKindData::Constant(ConstantData::GlobalValueRef { value }) => Some(*value),
            _ => None,
        }
    }

    // ---- Use lists ----
    //
    // The doors every edge goes through. Each reads its value through
    // [`Self::use_edge_target`], so a `GlobalValueRef` wrapper never holds an
    // edge of its own: an operand cell may hold the wrapper, but the edge it
    // stands for is on the global's one list, as upstream's `Use` is on the
    // `GlobalValue`'s.

    /// The use list of `value`, read through the wrapper. Mirrors
    /// `Value::UseList` (`Value.h`).
    pub(crate) fn use_list_of(&self, value: ValueSlot) -> &UseListStorage {
        self.use_list_for(self.value_data(value))
    }

    /// Keep a payload already admitted by the caller. A wrapper refers to
    /// the named global's one use list.
    #[inline]
    pub(super) fn use_list_for<'read>(
        &'read self,
        data: &'read ValueData,
    ) -> &'read UseListStorage {
        match Self::referenced_global(data) {
            Some(global) => &self.value_data(global).use_list,
            None => &data.use_list,
        }
    }

    /// Point a global object's single-slot field at `replacement` when it
    /// currently holds `from`. The [`ValueUse::GlobalField`] counterpart of
    /// `instruction::rewrite_operand_cells`: this cell is what `Use::set`
    /// would write to upstream.
    pub(crate) fn rewrite_global_field_cell(
        &self,
        edit: &PendingSemanticEdit<'_>,
        owner: ValueSlot,
        field: GlobalFieldKind,
        from: ValueSlot,
        replacement: ValueSlot,
    ) {
        // The edge is registered against the global itself (see
        // [`Self::use_edge_target`]) while the cell may hold the interned
        // pointer wrapper standing for it, so matching goes through the same
        // unwrap — and re-wrapping the replacement *re-interns* rather than
        // mutating, per the constant-uniquing law.
        let rewritten = |held: ValueSlot| -> ValueSlot {
            if held == from {
                return replacement;
            }
            match &self.value_data(replacement).kind {
                // A global object is not itself a `Constant` in llvmkit, so a
                // cell that held a wrapper needs one again.
                ValueKindData::Function(_)
                | ValueKindData::GlobalAlias(_)
                | ValueKindData::GlobalIfunc(_)
                | ValueKindData::GlobalVariable(_) => {
                    let ty = self.value_data(held).ty;
                    self.intern_constant_global_value_ref(ty, replacement)
                }
                _ => replacement,
            }
        };
        let redirect = |held| (self.use_edge_target(held) == from).then(|| rewritten(held));
        match (&self.value_data(owner).kind, field) {
            (ValueKindData::GlobalVariable(g), GlobalFieldKind::Initializer) => {
                if let Some(new) = g.initializer().and_then(redirect) {
                    g.set_initializer(edit, Some(new));
                }
            }
            (ValueKindData::GlobalAlias(a), GlobalFieldKind::Aliasee) => {
                if let Some(new) = redirect(a.aliasee()) {
                    a.set_aliasee(edit, new);
                }
            }
            (ValueKindData::GlobalIfunc(i), GlobalFieldKind::IfuncResolver) => {
                if let Some(new) = redirect(i.resolver()) {
                    i.set_resolver(edit, new);
                }
            }
            (ValueKindData::Function(f), GlobalFieldKind::Function(field)) => {
                f.rewrite_operand(edit, field, redirect)
            }
            // A `GlobalField` edge is only ever registered by
            // `retarget_global_field_use`, called from the one setter that
            // owns that exact cell, so a mismatched owner/field pair cannot
            // be constructed.
            (_, _) => unreachable!("GlobalField edge names a field its owner does not have"),
        }
    }

    // ---- Constant interning ----
    //
    // Each kind has its own intern map. Keys are the structural
    // fingerprint matching `LLVMContextImpl`'s constant uniquing.

    pub(crate) fn intern_constant_int(&self, ty: TypeSlot, words: Box<[u64]>) -> ValueSlot {
        let key = (ty, words.clone());
        self.int_constants.intern(key, || {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::Int(words)),
                use_list: UseListStorage::new(),
            })
        })
    }

    pub(crate) fn intern_constant_float(&self, ty: TypeSlot, bits: u128) -> ValueSlot {
        let key = (ty, bits);
        self.float_constants.intern(key, || {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::Float(bits)),
                use_list: UseListStorage::new(),
            })
        })
    }

    pub(crate) fn intern_constant_null(&self, ty: TypeSlot) -> ValueSlot {
        self.null_constants.intern(ty, || {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::PointerNull),
                use_list: UseListStorage::new(),
            })
        })
    }

    pub(crate) fn intern_constant_undef(&self, ty: TypeSlot) -> ValueSlot {
        self.undef_constants.intern(ty, || {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::Undef),
                use_list: UseListStorage::new(),
            })
        })
    }

    pub(crate) fn intern_constant_poison(&self, ty: TypeSlot) -> ValueSlot {
        self.poison_constants.intern(ty, || {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::Poison),
                use_list: UseListStorage::new(),
            })
        })
    }

    pub(crate) fn intern_constant_global_value_ref(
        &self,
        ty: TypeSlot,
        value: ValueSlot,
    ) -> ValueSlot {
        let key = (ty, value);
        self.global_value_ref_constants.intern(key, || {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::GlobalValueRef { value }),
                use_list: UseListStorage::new(),
            })
        })
    }

    /// The table is absent until the parser creates its first sentinel.
    /// A rewritten immutable user keeps its old slot marked as retired.
    #[inline]
    fn forward_state(&self, slot: ValueSlot) -> Option<ForwardState> {
        self.unresolved_constants
            .get()?
            .borrow()
            .get(&slot)
            .copied()
    }

    /// Both pending and retired operands must stay out of an internal fold.
    #[inline]
    pub(super) fn is_unresolved_constant(&self, slot: ValueSlot) -> bool {
        self.forward_state(slot).is_some()
    }

    #[inline]
    pub(super) fn retired_constant(&self, slot: ValueSlot) -> bool {
        self.forward_state(slot) == Some(ForwardState::Retired)
    }

    /// A public fold declines an incomplete operand but reports a retired
    /// identity. Check both cases with a single lookup.
    #[inline]
    pub(super) fn pending_constant(&self, slot: ValueSlot) -> crate::IrResult<bool> {
        match self.forward_state(slot) {
            Some(ForwardState::Retired) => Err(crate::IrError::ErasedValueId),
            Some(ForwardState::Pending) => Ok(true),
            None => Ok(false),
        }
    }

    /// `ConstantAggregateZero::get(Ty)`: the one zero of an array, struct or
    /// vector type, keyed by the type alone, so its length costs nothing.
    pub(crate) fn intern_constant_aggregate_zero(&self, ty: TypeSlot) -> ValueSlot {
        self.aggregate_zero_constants.intern(ty, || {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::AggregateZero),
                use_list: UseListStorage::new(),
            })
        })
    }

    /// The `insertelement` of `ConstantVector::getSplat`'s scalable branch:
    /// `Type *IdxTy = Type::getInt64Ty(…); Constant *PoisonV =
    /// PoisonValue::get(VTy); V = ConstantExpr::getInsertElement(PoisonV, V,
    /// ConstantInt::get(IdxTy, 0));`, which does not fold for a scalable
    /// vector (`ConstantFoldInsertElementInstruction`'s "Do not iterate on
    /// scalable vector"). With [`Self::get_splat_shuffle`], the one spelling
    /// of that expression: the splat interns it, an operand change rebuilds
    /// it, and `constants.rs::scalable_get_splat_element` recognises it.
    pub(crate) fn get_splat_insert(&self, ty: TypeSlot, element: ValueSlot) -> ConstantExprData {
        ConstantExprData {
            opcode: crate::constant::ConstantExprOpcode::InsertElement,
            result_ty: ty,
            source_ty: None,
            operands: Box::new([
                self.intern_constant_poison(ty),
                element,
                self.intern_constant_int(self.int_type(64), Box::new([])),
            ]),
            indices: Box::new([]),
            mask: Box::new([]),
            flags: crate::constant::ConstantExprFlags::none(),
        }
    }

    /// Whether `insert` and `shuffle` are exactly what
    /// [`Self::get_splat_insert`] and [`Self::get_splat_shuffle`] would build
    /// at `ty` (`insert` being `shuffle`'s first operand), read off the stored
    /// slots without interning anything: the recogniser of the same spelling.
    pub(crate) fn is_get_splat(
        &self,
        ty: TypeSlot,
        insert: &ConstantExprData,
        shuffle: &ConstantExprData,
    ) -> bool {
        let is_poison_of_ty = |slot: ValueSlot| {
            let value = self.value_data(slot);
            value.ty == ty && matches!(value.kind, ValueKindData::Constant(ConstantData::Poison))
        };
        let is_i64_zero = |slot: ValueSlot| {
            let value = self.value_data(slot);
            matches!(self.type_data(value.ty), TypeData::Integer { bits: 64 })
                && matches!(&value.kind, ValueKindData::Constant(ConstantData::Int(words)) if words.is_empty())
        };
        let is_zero_mask = |slot: ValueSlot| {
            let value = self.value_data(slot);
            matches!(
                value.kind,
                ValueKindData::Constant(ConstantData::AggregateZero)
            ) && matches!(self.type_data(value.ty), TypeData::ScalableVector { elem, min }
                    if matches!(self.type_data(*elem), TypeData::Integer { bits: 32 })
                        && self.type_data(ty).element_count().is_some_and(|count| count.min == *min))
        };
        let plain = |data: &ConstantExprData| {
            data.result_ty == ty
                && data.source_ty.is_none()
                && data.indices.is_empty()
                && data.mask.is_empty()
                && data.flags == crate::constant::ConstantExprFlags::none()
        };
        matches!(self.type_data(ty), TypeData::ScalableVector { .. })
            && plain(insert)
            && plain(shuffle)
            && insert.opcode == crate::constant::ConstantExprOpcode::InsertElement
            && shuffle.opcode == crate::constant::ConstantExprOpcode::ShuffleVector
            && matches!(*insert.operands, [into, _, index] if is_poison_of_ty(into) && is_i64_zero(index))
            && matches!(*shuffle.operands, [_, other, mask] if is_poison_of_ty(other) && is_zero_mask(mask))
    }

    /// `ConstantExpr::getShuffleVector(V, PoisonV, Zeros)`: the
    /// `shufflevector` of `getSplat`'s scalable branch over `insert`, its mask
    /// the `i32` zero of `ty`'s element count. `None` for a type with no
    /// element count.
    pub(crate) fn get_splat_shuffle(
        &self,
        ty: TypeSlot,
        insert: ValueSlot,
    ) -> Option<ConstantExprData> {
        let count = self.type_data(ty).element_count()?;
        let mask_ty = self.scalable_vector_type(self.int_type(32), count.min);
        Some(ConstantExprData {
            opcode: crate::constant::ConstantExprOpcode::ShuffleVector,
            result_ty: ty,
            source_ty: None,
            operands: Box::new([
                insert,
                self.intern_constant_poison(ty),
                self.intern_constant_aggregate_zero(mask_ty),
            ]),
            indices: Box::new([]),
            mask: Box::new([]),
            flags: crate::constant::ConstantExprFlags::none(),
        })
    }

    pub(crate) fn intern_constant_token_none(&self, ty: TypeSlot) -> ValueSlot {
        *self.token_none_constant.get_or_init(|| {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::TokenNone),
                use_list: UseListStorage::new(),
            })
        })
    }

    pub(crate) fn intern_constant_target_ext_none(&self, ty: TypeSlot) -> ValueSlot {
        self.target_ext_none_constants.intern(ty, || {
            self.push_value(ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::TargetExtNone),
                use_list: UseListStorage::new(),
            })
        })
    }
}

/// FunctionType::FunctionType (Type.cpp) stores the return type alongside
/// the arguments in Type::NumContainedTys (unsigned, Type.h).
fn require_function_parameter_count(parameters: usize) -> crate::IrResult<()> {
    if u32::try_from(parameters).is_ok_and(|count| count < u32::MAX) {
        Ok(())
    } else {
        Err(crate::IrError::TooManyFunctionParameters)
    }
}

/// llvmkit-specific. FunctionType::FunctionType (Type.cpp) includes the
/// return type in Type::NumContainedTys, even on a variadic function.
#[test]
fn function_parameter_limit_leaves_room_for_return_type() {
    let max = usize::try_from(u32::MAX).unwrap();
    assert!(require_function_parameter_count(max - 1).is_ok());
    assert!(matches!(
        require_function_parameter_count(max),
        Err(crate::IrError::TooManyFunctionParameters)
    ));
    assert!(require_function_parameter_count(usize::MAX).is_err());
}

/// llvmkit-specific. AttributeList::getImpl (llvm/lib/IR/Attributes.cpp)
/// uniques equal lists. A refused CallInst::Create must leave that table
/// alone, even when the refusal happens after operand admission.
#[test]
fn call_attributes_are_interned_only_during_publication() -> crate::IrResult<()> {
    use crate::{CallInst, CallSiteConfig, Dyn, IrBuilder, IrError, Linkage, Module};

    let mut module = Module::dynamic("call-lists")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let callee = layout
        .globals()
        .add_typed_function::<i32, (i32,), _>("callee", Linkage::External)?;
    let target = ir.resolve(callee)?.as_function();
    let arg = ir.i32_type().const_int(1_i32);
    let context = ir.core_ref().context();
    let before = context.call_attribute_lists.count();
    assert!(matches!(
        CallInst::<Dyn, _>::create_detached(
            &mut layout,
            target.signature(),
            target.as_erased(),
            [arg],
            CallSiteConfig::new("bad\0name"),
        ),
        Err(IrError::InvalidValueName { .. })
    ));
    assert_eq!(context.call_attribute_lists.count(), before);

    let caller = layout
        .globals()
        .add_typed_function::<i32, (), _>("caller", Linkage::External)?;
    let entry = ir
        .resolve(caller)?
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    assert!(matches!(
        builder.call_with_config(callee, (arg,), CallSiteConfig::new("bad\0name")),
        Err(IrError::InvalidValueName { .. })
    ));
    assert_eq!(context.call_attribute_lists.count(), before);
    builder.call_with_config(callee, (arg,), CallSiteConfig::new("first"))?;
    let second = builder.call_with_config(callee, (arg,), CallSiteConfig::new("second"))?;
    assert_eq!(context.call_attribute_lists.count(), before + 1);
    builder.ret(ir.resolve(second)?.result())?;
    Ok(())
}

/// Only a live writer can intern an operand-bearing constant. The owner
/// comes from that writer, including for a nested fold or replacement.
impl crate::layout_token::ConstantPublication<'_> {
    /// Materialise a `getelementptr inbounds (i8, ptr @<base>, i64 <off>)`
    /// constant of pointer type `ty`.
    pub(crate) fn intern_constant_gep_offset(
        self,
        ty: TypeSlot,
        base_id: ValueSlot,
        off: i64,
    ) -> ValueSlot {
        let key = (ty, base_id, off);
        if let Some(&id) = self.context().gep_offset_constants.borrow().get(&key) {
            return id;
        }
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::GepOffset { base_id, off }),
                use_list: UseListStorage::new(),
            },
            &self.context().gep_offset_constants,
            key,
        )
    }

    pub(crate) fn intern_constant_symbol_delta(
        self,
        ty: TypeSlot,
        hi_id: ValueSlot,
        lo_id: ValueSlot,
    ) -> ValueSlot {
        let key = (ty, hi_id, lo_id);
        if let Some(&id) = self.context().symbol_delta_constants.borrow().get(&key) {
            return id;
        }
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::SymbolDelta { hi_id, lo_id }),
                use_list: UseListStorage::new(),
            },
            &self.context().symbol_delta_constants,
            key,
        )
    }

    pub(crate) fn intern_constant_symbol_delta_plus(
        self,
        ty: TypeSlot,
        hi_id: ValueSlot,
        lo_id: ValueSlot,
        addend: i64,
    ) -> ValueSlot {
        let key = (ty, hi_id, lo_id, addend);
        if let Some(&id) = self
            .context()
            .symbol_delta_plus_constants
            .borrow()
            .get(&key)
        {
            return id;
        }
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::SymbolDeltaPlus {
                    hi_id,
                    lo_id,
                    addend,
                }),
                use_list: UseListStorage::new(),
            },
            &self.context().symbol_delta_plus_constants,
            key,
        )
    }

    pub(crate) fn intern_constant_aggregate(
        self,
        ty: TypeSlot,
        elements: Box<[ValueSlot]>,
    ) -> ValueSlot {
        let key = (ty, elements.clone());
        if let Some(&id) = self.context().aggregate_constants.borrow().get(&key) {
            return id;
        }
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::Aggregate(elements)),
                use_list: UseListStorage::new(),
            },
            &self.context().aggregate_constants,
            key,
        )
    }

    /// The splat of `element` at the vector type `ty`, uniqued per pair. The
    /// caller has applied `ConstantVector::getSplat`'s canonicalisation, so
    /// `element` is no null, `undef` or `poison` (those are the zero and the
    /// two markers). A fixed splat registers one use of `element`; see
    /// `docs/divergences.md` D39 for what that means for a `ConstantVector`
    /// splat. A scalable splat interns `getSplat`'s `insertelement` and
    /// registers one use of that, as upstream's `shufflevector` does.
    pub(crate) fn intern_constant_splat(self, ty: TypeSlot, element: ValueSlot) -> ValueSlot {
        let key = (ty, element);
        if let Some(&id) = self.context().splat_constants.borrow().get(&key) {
            return id;
        }
        let insert = matches!(
            self.context().type_data(ty),
            TypeData::ScalableVector { .. }
        )
        .then(|| self.intern_constant_expr(self.context().get_splat_insert(ty, element)));
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::Splat { element, insert }),
                use_list: UseListStorage::new(),
            },
            &self.context().splat_constants,
            key,
        )
    }

    pub(crate) fn intern_constant_expr(self, data: ConstantExprData) -> ValueSlot {
        if let Some(&id) = self.context().expr_constants.borrow().get(&data) {
            return id;
        }
        let ty = data.result_ty;
        let key = data.clone();
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::Expr(data)),
                use_list: UseListStorage::new(),
            },
            &self.context().expr_constants,
            key,
        )
    }

    pub(crate) fn intern_constant_block_address(
        self,
        ty: TypeSlot,
        function: ValueSlot,
        block: ValueSlot,
    ) -> ValueSlot {
        let key = (ty, function, block);
        if let Some(&id) = self.context().block_address_constants.borrow().get(&key) {
            return id;
        }
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::BlockAddress { function, block }),
                use_list: UseListStorage::new(),
            },
            &self.context().block_address_constants,
            key,
        )
    }

    pub(crate) fn intern_constant_dso_local_equivalent(
        self,
        ty: TypeSlot,
        function: ValueSlot,
    ) -> ValueSlot {
        let key = (ty, function);
        if let Some(&id) = self
            .context()
            .dso_local_equivalent_constants
            .borrow()
            .get(&key)
        {
            return id;
        }
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::DsoLocalEquivalent { function }),
                use_list: UseListStorage::new(),
            },
            &self.context().dso_local_equivalent_constants,
            key,
        )
    }

    pub(crate) fn intern_constant_no_cfi(self, ty: TypeSlot, function: ValueSlot) -> ValueSlot {
        let key = (ty, function);
        if let Some(&id) = self.context().no_cfi_constants.borrow().get(&key) {
            return id;
        }
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::NoCfi { function }),
                use_list: UseListStorage::new(),
            },
            &self.context().no_cfi_constants,
            key,
        )
    }

    pub(crate) fn intern_constant_ptrauth(
        self,
        ty: TypeSlot,
        pointer: ValueSlot,
        key: ValueSlot,
        discriminator: ValueSlot,
        addr_discriminator: ValueSlot,
        deactivation_symbol: ValueSlot,
    ) -> ValueSlot {
        let map_key = (
            ty,
            pointer,
            key,
            discriminator,
            addr_discriminator,
            deactivation_symbol,
        );
        if let Some(&id) = self.context().ptrauth_constants.borrow().get(&map_key) {
            return id;
        }
        self.context().publish_constant_user(
            ValueData {
                ty,
                name: PublicationStorage::new(None),
                debug_loc: None,
                kind: ValueKindData::Constant(ConstantData::PtrAuth {
                    pointer,
                    key,
                    discriminator,
                    addr_discriminator,
                    deactivation_symbol,
                }),
                use_list: UseListStorage::new(),
            },
            &self.context().ptrauth_constants,
            map_key,
        )
    }
}
