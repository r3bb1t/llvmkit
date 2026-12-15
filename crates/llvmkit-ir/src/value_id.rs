//! Storable, module-tagged value ids and the [`Module`](crate::Module)
//! view-minting API (0.0.4, cycle A).
//!
//! Every lifetime-borrowing value handle in this crate ([`Value`],
//! [`IntValue`], [`FunctionValue`],
//! ...) borrows its owning module for `'ctx` and so cannot outlive it or be
//! stored past the construction closure. This module introduces the *dual*
//! representation: a family of minimal, `Copy`, lifetime-free **ids** that a
//! caller can store freely, plus [`Module::resolve`](crate::Module::resolve) /
//! [`Module::try_view`](crate::Module::try_view) to resolve an id back into a
//! borrowing handle.
//!
//! Cycle A was purely **additive**: every handle gained a
//! [`id`](crate::Value::id)-style accessor that mints its id, while the
//! builders kept returning borrowing handles. Cycle B rewires the builders to
//! return ids, one family at a time — arithmetic, casts, comparisons, memory,
//! aggregates, vectors, calls, the module-level declarations, blocks/branches
//! and phi have all flipped, so no builder hands back a borrowing handle any
//! more. [`IrBuilder::resolve`](crate::IrBuilder::resolve) is the builder-side twin
//! of [`Module::resolve`](crate::Module::resolve) for reading at a build site.
//!
//! One naming rule holds across the whole surface: `handle.id()` mints the
//! storable, module-tagged id. The bare arena slot a handle or an id names is
//! crate-internal, and leaves either only through a checked door (`slot_in`,
//! or `ViewIn::resolve_in` for the ids) or the named unchecked one
//! (`slot_trusting_same_module`, which a value id has on the storage brand
//! only and a block id not at all). Historical graph queries use
//! `snapshot_slot_in` to check the tag against the captured owner. Their
//! membership test is against the snapshot, separate from live resolution.
//!
//! Two shapes of id live here: the **value ids** ([`ValueId`], [`IntValueId`],
//! ...), which name a value and nothing more, and the **instruction ids**
//! ([`CallInstId`], [`AtomicRmwInstId`], ...), whose [`ViewIn::View`] is an
//! opcode handle so that a builder returning one keeps the opcode's typed API
//! reachable through a single view.
//!
//! # Representation
//!
//! An id is `{ tag: ModuleId, slot: ValueSlot, <type markers>, _brand }`. It
//! carries **no** cached IR type — the type is recovered from the arena when
//! the id is viewed, keeping the id as small as a tagged index. The `tag` is
//! the process-unique [`ModuleId`] of the owning module;
//! [`Module::resolve`](crate::Module::resolve) checks it before touching the arena
//! so an id from a foreign module can never mis-resolve against an in-range
//! slot.
//!
//! The `_brand` phantom is always `Invariant<B>` (`PhantomData<fn(B) -> B>`):
//! `Send`-neutral and invariant in `B`, exactly like the borrowing handles.
//! Every brand is a `'static` type — a named brand, a
//! [`module_new!`](crate::module_new) brand, or [`DynBrand`](crate::DynBrand) —
//! so an id is `'static` automatically and can be stored anywhere, including
//! across a thread boundary. That is why no `'static` bound is imposed here.

use core::marker::PhantomData;

use crate::Branded;
use crate::addr_space::{AddrSpace, SpaceDyn};
use crate::basic_block::BasicBlockLabel;
use crate::block_params::{BlockParams, BlockParamsDyn};
use crate::capability::Capability;
use crate::comparison::{FcmpInst, FloatingComparisonShape, IcmpInst, IntegerComparisonShape};
use crate::element::VecElem;
use crate::error::{IrError, IrResult};
use crate::float_kind::{FloatDyn, FloatKind, IntoFloatValue, into_float_value_sealed};
use crate::floating_shape::{FloatingShape, FloatingShapeProjection};
use crate::function::{FunctionValue, signature_matches_marker};
use crate::function_signature::{
    FunctionParamList, FunctionReturn, TypedFunctionValue, TypedVarArgsFunctionValue,
};
use crate::global_alias::GlobalAlias;
use crate::global_ifunc::GlobalIfunc;
use crate::global_variable::GlobalVariable;
use crate::instruction::{InstructionKindData, NonTerminator};
use crate::instructions::{
    AllocaInst, AtomicCmpXchgInst, AtomicRmwInst, CallInst, FaddInst, FdivInst, FmulInst, FnegInst,
    FpPhiInst, FreezeInst, FremInst, FsubInst, GepPointer, GepPointerId, OtherPhiInst, PhiInst,
    PointerPhiInst, TypedCallInst, VaArgInst,
};
use crate::int_width::{IntDyn, IntWidth, IntoIntValue, into_int_value_sealed};
use crate::integer_binary::{
    AddInst, AndInst, AshrInst, IntegerShape, IntegerShapeProjection, LshrInst, MulInst, OrInst,
    SdivInst, ShlInst, SremInst, SubInst, UdivInst, UremInst, XorInst,
};
use crate::intrinsic_inst::IntrinsicInst;
use crate::marker::{Dyn, ReturnMarker};
use crate::metadata::StoredBrand;
use crate::module::{Invariant, ModuleBrand, ModuleId, ModuleRef};
use crate::r#type::{TypeData, TypeSlot};
use crate::value::{
    FloatValue, IntValue, IntoErasedValue, IntoPointerValue, IsValue, PointerValue,
    SealedValueSlot, Value, ValueKindData, ValueSlot, VectorValue, into_erased_value_sealed,
    into_pointer_value_sealed,
};
use crate::vec_len::VecLen;

// --------------------------------------------------------------------------
// The id family
// --------------------------------------------------------------------------

/// Declare a minimal, `Copy` value id with an optional list of leading type
/// markers (before the always-present brand `B`). Generates the struct plus
/// manual `Copy`/`Clone`/`Eq`/`PartialEq`/`Hash`/`Ord`/`PartialOrd`/`Debug`
/// impls — manual because a `derive` would propagate a `Marker: Trait` bound
/// onto the impl that callers should never have to spell (the `FunctionValue`
/// precedent), and because `Debug` must print `tag`/`slot` only, never the
/// phantoms.
///
/// The ordering is lexicographic over `(tag, slot)` — the same two fields
/// `PartialEq` and `Hash` walk, so `cmp` returns `Equal` exactly when `eq` is
/// true. It exists so an id can key a `BTreeMap`/`BTreeSet`: a pass that
/// wants deterministic output needs a total order that does not vary run to
/// run, which a `HashMap` iteration order does not give. `ModuleId`s are
/// allocated in creation order and slots are arena indices, so the order is
/// meaningful within one module and merely deterministic across modules — it
/// is **not** a claim about position in the instruction stream.
macro_rules! decl_value_id {
    (
        $(#[$attr:meta])*
        $name:ident $([$($mk:ident : $mkb:path => $mf:ident),+ $(,)?])?
    ) => {
        $(#[$attr])*
        pub struct $name<$($($mk: $mkb,)+)? B: ModuleBrand> {
            tag: ModuleId,
            slot: ValueSlot,
            $($($mf: PhantomData<$mk>,)+)?
            _brand: Invariant<B>,
        }

        impl<$($($mk: $mkb,)+)? B: ModuleBrand> $name<$($($mk,)+)? B> {
            /// Crate-internal: mint an id from an already-resolved tag + slot.
            /// The only callers are the value handles' `id` accessors, which
            /// pass their owning [`ModuleId`] and arena slot.
            #[inline]
            pub(crate) fn from_raw(tag: ModuleId, slot: ValueSlot) -> Self {
                Self {
                    tag,
                    slot,
                    $($($mf: PhantomData,)+)?
                    _brand: PhantomData,
                }
            }
        }

        impl<$($($mk: $mkb,)+)? B: ModuleBrand> Clone for $name<$($($mk,)+)? B> {
            #[inline]
            fn clone(&self) -> Self {
                *self
            }
        }
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> Copy for $name<$($($mk,)+)? B> {}
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> PartialEq for $name<$($($mk,)+)? B> {
            #[inline]
            fn eq(&self, other: &Self) -> bool {
                self.tag == other.tag && self.slot == other.slot
            }
        }
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> Eq for $name<$($($mk,)+)? B> {}
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> core::hash::Hash for $name<$($($mk,)+)? B> {
            #[inline]
            fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
                self.tag.hash(state);
                self.slot.hash(state);
            }
        }
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> Ord for $name<$($($mk,)+)? B> {
            #[inline]
            fn cmp(&self, other: &Self) -> core::cmp::Ordering {
                self.tag
                    .cmp(&other.tag)
                    .then_with(|| self.slot.cmp(&other.slot))
            }
        }
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> PartialOrd for $name<$($($mk,)+)? B> {
            #[inline]
            fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> core::fmt::Debug for $name<$($($mk,)+)? B> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.debug_struct(stringify!($name))
                    .field("tag", &self.tag)
                    .field("slot", &self.slot)
                    .finish()
            }
        }
    };
}

decl_value_id! {
    /// Storable, module-tagged id for any IR value — the erased id, resolved
    /// by [`Module::resolve`](crate::Module::resolve) back into a [`Value`].
    ///
    /// The id analogue of the erased [`Value`] handle: it carries no type
    /// marker, so [`Module::resolve`](crate::Module::resolve) recovers the value's
    /// cached type from the arena when minting the handle.
    ValueId
}

/// **The value-id currency's tag check** — the one comparison every value
/// id's slot passes before it is read against a module. Each
/// [`ViewIn::resolve_in`] and [`ValueId::slot_in`] call it, so a foreign id is
/// refused in one place, the way `MetadataId::into_stored` refuses a foreign
/// metadata id (D5).
///
/// `Some(slot)` when `owner` minted the id — `tag` is its [`ModuleId`] — and
/// `None` otherwise.
#[inline]
fn slot_admitted_by(tag: ModuleId, slot: ValueSlot, owner: ModuleId) -> Option<ValueSlot> {
    (tag == owner).then_some(slot)
}

impl<B: ModuleBrand> ValueId<B> {
    /// The caller holds availability at this builder's protected position.
    #[inline]
    pub(crate) fn slot_of_available<'ctx, 'point, F, S, R>(
        proof: crate::Available<'point, Self>,
        _: &crate::IrBuilder<'_, 'ctx, B, F, crate::ir_builder::At<'point, S>, R>,
    ) -> ValueSlot
    where
        F: crate::IrBuilderFolder<'ctx, B>,
        S: crate::Positioning,
        R: ReturnMarker,
    {
        proof.id().slot
    }

    /// The checked door: check owner and liveness before taking the slot. The id-currency twin of
    /// [`ValueSlotAccess::slot_in`](crate::value::ValueSlotAccess::slot_in) on
    /// the handles.
    ///
    /// The unchecked door is defined on the storage brand alone, as
    /// `MetadataId`'s is.
    #[inline]
    pub(crate) fn slot_in<C: Capability>(self, owner: ModuleRef<'_, B, C>) -> IrResult<ValueSlot> {
        live_data(self.tag, self.slot, owner).map(|_| self.slot)
    }

    /// The worklist has checked owner coherence. Its entries can be any
    /// value, so check the tag and classify the live local slot.
    #[inline]
    pub(super) fn resolve_non_terminator_in_coherent_module<'ctx, C: Capability>(
        self,
        owner: ModuleRef<'ctx, B, C>,
    ) -> Option<NonTerminator<'ctx, B, C>>
    where
        B: 'ctx,
    {
        let slot = slot_admitted_by(self.tag, self.slot, owner.id())?;
        NonTerminator::try_from_coherent_slot(slot, owner)
    }

    /// Historical graph queries only. A matching owner allows a lookup in
    /// the captured positions, without granting access to the current arena.
    pub(crate) fn snapshot_slot_in(self, owner: ModuleId) -> Option<ValueSlot> {
        slot_admitted_by(self.tag, self.slot, owner)
    }
}

impl<R: ReturnMarker, B: ModuleBrand> FunctionId<R, B> {
    pub(crate) fn check_module(self, owner: ModuleId) -> IrResult<()> {
        slot_admitted_by(self.tag, self.slot, owner)
            .map(|_| ())
            .ok_or(IrError::ForeignValueId)
    }
}

impl<B: ModuleBrand> GlobalId<B> {
    pub(crate) fn check_module(self, owner: ModuleId) -> IrResult<()> {
        slot_admitted_by(self.tag, self.slot, owner)
            .map(|_| ())
            .ok_or(IrError::ForeignValueId)
    }
}

impl ValueId<StoredBrand> {
    /// Crate-internal: the module tag a **stored** id carries, so the metadata
    /// layer can re-mint it — retargeted to another slot of the same module
    /// (RAUW), or retagged back into the caller's brand.
    #[inline]
    pub(crate) fn tag(self) -> ModuleId {
        self.tag
    }

    /// The unchecked door: the arena slot a **stored** id names, trusting that
    /// it is read against the module that stores it.
    ///
    /// Defined only for the storage brand, which is what discharges the
    /// trust: a stored value id is minted by the metadata layer from a
    /// caller's id through [`slot_in`](ValueId::slot_in), or by the module
    /// itself, so it is native to the module holding it. A caller-supplied
    /// `ValueId<B>` has no such accessor.
    #[inline]
    pub(crate) fn slot_trusting_same_module(self) -> ValueSlot {
        self.slot
    }
}

decl_value_id! {
    /// Storable, module-tagged id for an `iN` value, resolved into an
    /// [`IntValue<W>`](crate::IntValue). The width marker `W` is preserved on
    /// the id and re-attached on view.
    IntValueId [W: IntWidth => _w]
}

decl_value_id! {
    /// Storable, module-tagged id for a floating-point value, resolved into a
    /// [`FloatValue<K>`](crate::FloatValue). The float-kind marker `K` is
    /// preserved on the id and re-attached on view.
    FloatValueId [K: FloatKind => _k]
}

decl_value_id! {
    /// Storable, module-tagged id for a pointer value, resolved into a
    /// [`PointerValue<A>`](crate::PointerValue). The address-space marker `A`
    /// is preserved on the id and re-attached on view.
    PointerValueId [A: AddrSpace => _a]
}

decl_value_id! {
    /// Storable, module-tagged id for a function value, resolved into a
    /// [`FunctionValue<R>`](crate::FunctionValue). The return-shape marker `R`
    /// is preserved on the id; the signature is recovered from the arena on
    /// view.
    FunctionId [R: ReturnMarker => _r]
}

decl_value_id! {
    /// Storable, module-tagged id for a function whose return *and* parameter
    /// schema are known statically, resolved into a
    /// [`TypedFunctionValue<Ret, Params>`](crate::TypedFunctionValue).
    ///
    /// The full schema — not just the return marker — rides on the id, the way
    /// [`TypedCallInstId`] carries its `Ret`, so viewing it recovers the
    /// infallible typed surface ([`TypedFunctionValue::params`],
    /// [`TypedFunctionValue::as_function`]) without a re-narrowing step.
    TypedFunctionId [Ret: FunctionReturn => _ret, Params: FunctionParamList => _params]
}

decl_value_id! {
    /// Storable, module-tagged id for a variadic function whose fixed-prefix
    /// schema is known statically, resolved into a
    /// [`TypedVarArgsFunctionValue<Ret, Params>`](crate::TypedVarArgsFunctionValue).
    /// The variadic twin of [`TypedFunctionId`].
    TypedVarArgsFunctionId [Ret: FunctionReturn => _ret, Params: FunctionParamList => _params]
}

decl_value_id! {
    /// Storable, module-tagged id for a module-level global variable, resolved
    /// into a [`GlobalVariable`].
    GlobalId
}

decl_value_id! {
    /// Storable, module-tagged id for a module-level global alias, resolved
    /// into a [`GlobalAlias`].
    GlobalAliasId
}

decl_value_id! {
    /// Storable, module-tagged id for a module-level `ifunc`, resolved into a
    /// [`GlobalIfunc`].
    GlobalIfuncId
}

/// Storable, module-tagged id for a basic block, resolved into a copyable
/// [`BasicBlockLabel<R, B, Params>`](crate::BasicBlockLabel) (never the linear
/// [`BasicBlock`](crate::BasicBlock)).
///
/// Outside `decl_value_id!` because — unlike the other ids — its parameter
/// marker `Params` follows the brand `B` in the generic list (to carry the
/// `= BlockParamsDyn` default in trailing position), matching the handle it
/// resolves to. The trait impls still come from [`Branded`], which copies the
/// generics verbatim and adds no bounds, and whose `Debug` skips phantoms —
/// the same output the macro's hand-written impls produced.
///
/// The ordering is the id family's: lexicographic over `(tag, slot)`, so
/// block ids can key a `BTreeMap` and give a pass deterministic iteration
/// order. It is *not* a claim about layout order inside the function.
#[derive(Branded)]
#[branded(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId<R: ReturnMarker, B: ModuleBrand, Params: BlockParams = BlockParamsDyn> {
    tag: ModuleId,
    slot: ValueSlot,
    _r: PhantomData<R>,
    _params: Invariant<Params>,
    _brand: Invariant<B>,
}

impl<R: ReturnMarker, B: ModuleBrand, Params: BlockParams> BlockId<R, B, Params> {
    /// Crate-internal: mint a block id from an already-resolved tag + slot.
    #[inline]
    pub(crate) fn from_raw(tag: ModuleId, slot: ValueSlot) -> Self {
        Self {
            tag,
            slot,
            _r: PhantomData,
            _params: PhantomData,
            _brand: PhantomData,
        }
    }

    /// The checked door: check owner and liveness before taking the slot. Built on the value-id
    /// currency's one comparison, `slot_admitted_by`, as `ValueId::slot_in`
    /// is (D5).
    ///
    /// A block id the crate read off its own function's CFG (a terminator's
    /// successors, an instruction's parent, a predecessor list) never passes
    /// through an id at all: those reads take the slot-level query beside
    /// the id-returning one (`cfg::successor_ids`,
    /// `FunctionCfg::predecessor_slots`, `InstructionView::parent_slot`).
    #[inline]
    pub(crate) fn slot_in<C: Capability>(self, owner: ModuleRef<'_, B, C>) -> IrResult<ValueSlot> {
        live_data(self.tag, self.slot, owner).map(|_| self.slot)
    }

    /// Historical graph queries only. Neither end of a captured edge
    /// acquires liveness or present-day membership through a snapshot.
    pub(crate) fn snapshot_slot_in(self, owner: ModuleId) -> Option<ValueSlot> {
        slot_admitted_by(self.tag, self.slot, owner)
    }

    /// Drop the parameter interpretation, retaining the block's return
    /// marker. Resolve this ID after an edit retires the typed parameter list
    /// but leaves the block alive.
    #[inline]
    pub fn erase_params(self) -> BlockId<R, B> {
        BlockId::from_raw(self.tag, self.slot)
    }
}

// --------------------------------------------------------------------------
// The instruction-id family
// --------------------------------------------------------------------------
//
// Most builders hand back a *value*, and the ids above say everything there is
// to say about one. A few builders instead hand back an **opcode handle** that
// carries its own typed API — [`CallInst::classify_callee`] /
// `return_int_value`, [`TypedCallInst::result`], [`AtomicRmwInst::operation`],
// ... Collapsing those to the erased [`ValueId`] would throw that API away *at
// the return position*, and recovering it would cost a view plus an
// [`InstructionView`](crate::InstructionView) narrowing plus a `kind()` match.
//
// So each such opcode handle gets its own id, exactly the move
// [`FunctionId`] (`View = FunctionValue`) and [`BlockId`]
// (`View = BasicBlockLabel`) already make: a read becomes
// `b.resolve(call)?.return_int_value()` — one view, which a read needed anyway —
// and the typed opcode API survives intact.
//
// Each resolver checks the arena's *instruction kind* before minting, the same
// way [`GlobalId`] / [`BlockId`] check their value category: the opcode handles
// reach their payload through an `unreachable!` on a wrong kind, so the kind
// check is what keeps a foreign or repurposed slot from turning into a panic.
// The result type is recovered from the arena rather than cached on the id,
// mirroring [`FunctionId`]'s signature recovery.

decl_value_id! {
    /// Storable, module-tagged id for a `call` instruction, resolved into a
    /// [`CallInst<R>`](crate::CallInst). The return-shape marker `R` is
    /// preserved on the id, so viewing it recovers the marker-gated
    /// `return_int_value` / `return_float_value` / `return_pointer_value`
    /// accessors; the call's result type is recovered from the arena.
    ///
    /// Deliberately **not** an [`IntoErasedValue`] operand: a call may be
    /// void, so its result is reached through
    /// [`CallInst::return_value`](crate::CallInst::return_value) or a
    /// marker-gated typed accessor — never by widening the instruction itself.
    CallInstId [R: ReturnMarker => _r]
}

decl_value_id! {
    /// Storable, module-tagged id for a schema-typed `call` instruction,
    /// resolved into a [`TypedCallInst<Ret>`](crate::TypedCallInst). The full
    /// return schema `Ret` — not just its marker — rides on the id, so viewing
    /// it recovers the infallible [`TypedCallInst::result`] whose type is
    /// `Ret::CallResult`.
    TypedCallInstId [Ret: FunctionReturn => _ret]
}

decl_value_id! {
    /// Storable, module-tagged id for a call to a generated intrinsic
    /// declaration, resolved into an [`IntrinsicInst<R>`](crate::IntrinsicInst).
    /// The intrinsic identity is re-derived from the callee on view, the way
    /// [`IntrinsicInst::from_call`] derives it, so the id stays a tagged index.
    IntrinsicInstId [R: ReturnMarker => _r]
}

decl_value_id! {
    /// Storable, module-tagged id for a `freeze` instruction, resolved into a
    /// [`FreezeInst`].
    FreezeInstId
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `add` instruction.
    AddId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `sub` instruction.
    SubId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `mul` instruction.
    MulId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `udiv` instruction.
    UdivId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `sdiv` instruction.
    SdivId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `urem` instruction.
    UremId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `srem` instruction.
    SremId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `shl` instruction.
    ShlId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `lshr` instruction.
    LshrId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `ashr` instruction.
    AshrId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `and` instruction.
    AndId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `or` instruction.
    OrId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `xor` instruction.
    XorId [S: IntegerShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `fadd` instruction.
    FaddId [S: FloatingShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `fsub` instruction.
    FsubId [S: FloatingShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `fmul` instruction.
    FmulId [S: FloatingShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `fdiv` instruction.
    FdivId [S: FloatingShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `frem` instruction.
    FremId [S: FloatingShape => _shape]
}

decl_value_id! {
    /// Persistent identity of a shape-admitted `fneg` instruction.
    FnegId [S: FloatingShape => _shape]
}

decl_value_id! {
    /// An admitted `icmp` instruction identity with its operand shape.
    IcmpId [S: IntegerComparisonShape => _shape]
}

decl_value_id! {
    /// An admitted `fcmp` instruction identity with its operand shape.
    FcmpId [S: FloatingComparisonShape => _shape]
}

decl_value_id! {
    /// Persistent vector value identity retaining its element and count markers.
    VectorValueId [E: VecElem => _element, L: VecLen => _lanes]
}

decl_value_id! {
    /// Persistent identity of a classified [`AllocaInst`].
    ///
    /// A pointer's value identity alone carries no allocation opcode.
    ///
    /// ```compile_fail,E0308
    /// use llvmkit_ir::{AllocaInstId, ModuleBrand, PointerValueId, SpaceDyn};
    ///
    /// fn retain_allocation<B: ModuleBrand>(_: AllocaInstId<B>) {}
    ///
    /// fn with_pointer<B: ModuleBrand>(pointer: PointerValueId<SpaceDyn, B>) {
    ///     retain_allocation(pointer);
    /// }
    /// ```
    AllocaInstId
}

decl_value_id! {
    /// Storable, module-tagged id for a `va_arg` instruction, resolved into a
    /// [`VaArgInst`].
    VaArgInstId
}

decl_value_id! {
    /// Storable, module-tagged id for an `atomicrmw` instruction, resolved into
    /// an [`AtomicRmwInst`].
    AtomicRmwInstId
}

decl_value_id! {
    /// Storable, module-tagged id for a `cmpxchg` instruction, resolved into an
    /// [`AtomicCmpXchgInst`].
    AtomicCmpXchgInstId
}

decl_value_id! {
    /// Storable, module-tagged id for an integer-typed `phi`, resolved into a
    /// [`PhiInst<W>`](crate::PhiInst). The width marker `W` is preserved on the
    /// id and re-attached on view, so the typed phi surface
    /// ([`PhiInst::as_int_value`](crate::PhiInst::as_int_value),
    /// [`PhiInst::incomings`](crate::PhiInst::incomings),
    /// [`PhiInst::remove_incoming`](crate::PhiInst::remove_incoming)) survives a
    /// single [`view`](crate::IrBuilder::resolve).
    PhiInstId [W: IntWidth => _w]
}

decl_value_id! {
    /// Storable, module-tagged id for a floating-point `phi`, resolved into an
    /// [`FpPhiInst<K>`](crate::FpPhiInst). The float-kind marker `K` is
    /// preserved on the id and re-attached on view.
    FpPhiInstId [K: FloatKind => _k]
}

decl_value_id! {
    /// Storable, module-tagged id for a pointer-typed `phi`, resolved into a
    /// [`PointerPhiInst<A>`](crate::PointerPhiInst). The address-space marker
    /// `A` is preserved on the id and re-attached on view.
    PointerPhiInstId [A: AddrSpace => _a]
}

decl_value_id! {
    /// Storable, module-tagged id for a `phi` whose result type is neither
    /// integer, float, nor pointer (vector / array / struct), resolved into an
    /// [`OtherPhiInst`] — the erased phi handle
    /// [`PhiKind::Other`](crate::PhiKind) also surfaces.
    OtherPhiInstId
}

// --------------------------------------------------------------------------
// Marker erasure: `as_dyn` on the ids
// --------------------------------------------------------------------------
//
// Every marker-carrying *handle* that can drop its marker does so through a
// spelled, infallible `as_dyn` ([`IntValue::as_dyn`], [`FloatValue::as_dyn`],
// [`FunctionValue::as_dyn`], [`CallInst::as_dyn`], ...). The ids mirror that
// method one-for-one, so erasing a marker never costs a round trip through the
// module: without it, `id -> Dyn id` had to go
// `module.resolve(id)?.as_dyn().id()` (and for a block, the fallible
// `to_erased().try_into()?.id()`), which needs a `ModuleRef` an id-holding
// caller may not have.
//
// This is a *spelled* marker erasure between two ids of the same family, not
// the silent typed -> erased widening the `Into*Value` operand traits forbid:
// the destination is still a typed id, `Dyn` is a runtime-checked marker
// rather than the erased [`ValueId`], and the caller had to name `as_dyn` to
// get it. Ids whose handle has no `as_dyn` ([`IntrinsicInstId`], the phi ids,
// [`TypedFunctionId`] — which drops its schema through
// [`as_function`](TypedFunctionId::as_function) instead) deliberately have none
// either.

/// Mirror a handle's `as_dyn` on the id that resolves to it: retag the single
/// leading marker to its `Dyn` form, keeping `(tag, slot)`. A pure retag — no
/// module, no arena access, no fallibility.
macro_rules! impl_as_dyn_for_id {
    ($( $name:ident [$mk:ident : $mkb:path => $dyn_mk:ty] ( $handle:literal ) ),+ $(,)?) => { $(
        impl<$mk: $mkb, B: ModuleBrand> $name<$mk, B> {
            #[doc = concat!("Erase the marker, mirroring [`", $handle, "`](crate::", $handle, ").")]
            ///
            /// A pure retag of the same `(tag, slot)`: no view, no arena
            /// access. Equivalent to `module.resolve(id)?.as_dyn().id()` without
            /// needing a module in hand.
            #[inline]
            pub fn as_dyn(self) -> $name<$dyn_mk, B> {
                $name::from_raw(self.tag, self.slot)
            }
        }
    )+ };
}

impl_as_dyn_for_id!(
    IntValueId[W: IntWidth => IntDyn]("IntValue::as_dyn"),
    FloatValueId[K: FloatKind => FloatDyn]("FloatValue::as_dyn"),
    PointerValueId[A: AddrSpace => SpaceDyn]("PointerValue::as_dyn"),
    FunctionId[R: ReturnMarker => Dyn]("FunctionValue::as_dyn"),
    CallInstId[R: ReturnMarker => Dyn]("CallInst::as_dyn"),
);

impl<A: AddrSpace, B: ModuleBrand> PointerValueId<A, B> {
    #[inline]
    pub(crate) fn erase_shape(self) -> ValueId<B> {
        ValueId::from_raw(self.tag, self.slot)
    }
}

impl<W: IntWidth, B: ModuleBrand> IntValueId<W, B> {
    #[inline]
    pub(crate) fn erase_shape(self) -> ValueId<B> {
        ValueId::from_raw(self.tag, self.slot)
    }

    /// The schema's physical layout is the same sealed integer marker.
    pub(crate) fn from_access_id(id: crate::StaticAccessValueId<W, B>) -> Self
    where
        W: crate::StaticIntWidth + crate::IrField<Layout = W>,
    {
        let value = id.as_erased();
        Self::from_raw(value.tag, value.slot)
    }
}

impl<Ret: FunctionReturn, B: ModuleBrand> TypedCallInstId<Ret, B> {
    /// Drop the return *schema*, yielding the marker-erased
    /// [`CallInstId<Dyn>`](CallInstId) — the id-side mirror of
    /// [`TypedCallInst::as_dyn`](crate::TypedCallInst::as_dyn), which likewise
    /// lands on the erased [`CallInst`] rather than a typed one.
    ///
    /// A pure retag of the same `(tag, slot)`: no view, no arena access.
    #[inline]
    pub fn as_dyn(self) -> CallInstId<Dyn, B> {
        CallInstId::from_raw(self.tag, self.slot)
    }
}

impl<R: ReturnMarker, B: ModuleBrand, Params: BlockParams> BlockId<R, B, Params> {
    /// Erase the return-shape *and* parameter markers, yielding the
    /// runtime-checked [`BlockId<Dyn>`](BlockId) — the id-side mirror of the
    /// label's erasure, which likewise lands on `BasicBlockLabel<Dyn>`
    /// (`BlockParamsDyn` included) and until now was the only route:
    /// `module.resolve(id)?.to_erased().try_into()?.id()`.
    ///
    /// A pure retag of the same `(tag, slot)`: no view, no arena access, and
    /// infallible where the label route was not. Both markers go because
    /// `Dyn` on a block *is* the `<Dyn, BlockParamsDyn>` shape the
    /// erased CFG surface ([`BasicBlock::successors`](crate::BasicBlock::successors),
    /// [`InvokeInst::normal_destination`](crate::InvokeInst::normal_destination),
    /// ...) speaks. Dropping the parameter schema this way is spelled, so it
    /// cannot happen by accident: a typed [`BlockCall`](crate::BlockCall) edge
    /// still needs the un-erased id to keep its
    /// [`CallArgs`](crate::CallArgs) bound.
    #[inline]
    pub fn as_dyn(self) -> BlockId<Dyn, B> {
        BlockId::from_raw(self.tag, self.slot)
    }
}

// --------------------------------------------------------------------------
// ViewIn: the resolution boundary
// --------------------------------------------------------------------------

mod sealed {
    use super::{ModuleId, SealedValueSlot};

    pub trait Sealed<B: super::ModuleBrand> {}
    pub trait PhiValue<B: super::ModuleBrand> {
        fn phi_id_from_slot(tag: ModuleId, slot: SealedValueSlot) -> Self;
    }
}

impl<T: crate::IrField, A: AddrSpace, B: ModuleBrand> sealed::Sealed<B>
    for crate::TypedPointerValueId<T, A, B>
{
}
impl<A: AddrSpace, B: ModuleBrand> sealed::Sealed<B> for crate::DynamicPointerValueId<A, B> {}
impl<B: ModuleBrand> sealed::Sealed<B> for crate::DynamicAccessValueId<B> {}
impl<B: ModuleBrand> sealed::Sealed<B> for crate::DynamicVectorPointerValueId<B> {}
impl<B: ModuleBrand> sealed::Sealed<B> for crate::GepAccessId<B> {}
impl<T: crate::IrField, B: ModuleBrand> sealed::Sealed<B> for crate::StaticAccessValueId<T, B> {}

/// Resolve a value id back into its borrowing handle within a module.
///
/// This is the shared machinery behind [`Module::resolve`](crate::Module::resolve)
/// and [`Module::try_view`](crate::Module::try_view): each id type maps to the
/// handle type it mints via [`ViewIn::View`], and `resolve_in`
/// performs the module-tag check (the choke point that keeps a foreign id from
/// mis-resolving) before recovering the handle from the arena.
///
/// The trait is **sealed** — the closed set of id types is part of the IR
/// vocabulary, not an extension point. It is `'ctx`-parameterised so
/// [`View`](ViewIn::View) can name a `'ctx`-borrowing handle while the id
/// itself stays lifetime-free, and [`View`](ViewIn::View) is generic over the
/// handle's [`Capability`]: the id does not decide whether its handle may
/// mutate, the module it resolves against does (D8).
pub trait ViewIn<'ctx, B: ModuleBrand>: Copy + sealed::Sealed<B> {
    /// The borrowing handle this id resolves into, at capability `C`.
    type View<C: Capability>;

    /// Optional lookup for consumers that need only presence.
    #[doc(hidden)]
    fn resolve_in<C: Capability>(self, module: ModuleRef<'ctx, B, C>) -> Option<Self::View<C>> {
        self.resolve_checked(module).ok()
    }

    /// The sole resolution path. Preserve the cause for operand admission.
    #[doc(hidden)]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>>;
}

/// A typed value ID whose marker describes the value's type and can be
/// preserved when a PHI produces a new value of that type.
///
/// IDs for a specific entity, such as a global or a call instruction, do not
/// meet this bound. A pointer-typed global can contribute its pointer value
/// through a [`PointerValueId`], or through an erased [`ValueId`].
pub trait PhiValueId<'ctx, B: ModuleBrand>:
    sealed::PhiValue<B>
    + ViewIn<
        'ctx,
        B,
        View<crate::Mutable>: IsValue<'ctx, B, Capability = crate::Mutable> + crate::Typed<'ctx, B>,
    >
{
}

macro_rules! phi_value_id {
    ($id:ident, $marker:ident: $bound:ident) => {
        impl<$marker: $bound, B: ModuleBrand> sealed::PhiValue<B> for $id<$marker, B> {
            #[inline]
            fn phi_id_from_slot(tag: ModuleId, slot: SealedValueSlot) -> Self {
                Self::from_raw(tag, slot.0)
            }
        }

        impl<'ctx, $marker: $bound, B: ModuleBrand> PhiValueId<'ctx, B> for $id<$marker, B> {}
    };
}

phi_value_id!(IntValueId, W: IntWidth);
phi_value_id!(FloatValueId, K: FloatKind);
phi_value_id!(PointerValueId, A: AddrSpace);

#[inline]
fn live_data<B: ModuleBrand, C: Capability>(
    tag: ModuleId,
    slot: ValueSlot,
    module: ModuleRef<'_, B, C>,
) -> IrResult<&crate::value::ValueData> {
    let slot = slot_admitted_by(tag, slot, module.id()).ok_or(IrError::ForeignValueId)?;
    module.live_value_data(slot)
}

impl<B: ModuleBrand> sealed::Sealed<B> for ValueId<B> {}
impl<'ctx, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for ValueId<B> {
    type View<C: Capability> = Value<'ctx, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let slot = self.slot;
        let ty = live_data(self.tag, slot, module)?.ty;
        Ok(Value::from_parts(slot, module, ty))
    }
}

impl<E: VecElem, L: VecLen, B: ModuleBrand> sealed::Sealed<B> for VectorValueId<E, L, B> {}
impl<'ctx, E: VecElem, L: VecLen, B: ModuleBrand> ViewIn<'ctx, B> for VectorValueId<E, L, B> {
    type View<C: Capability> = VectorValue<'ctx, E, L, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let ty = live_data(self.tag, self.slot, module)?.ty;
        Ok(VectorValue::from_value_unchecked(Value::from_parts(
            self.slot, module, ty,
        )))
    }
}

impl<B: ModuleBrand> GepPointerId<B> {
    /// Erase the pointer shape while keeping the same owner and identity.
    pub fn as_value_id(self) -> ValueId<B> {
        match self {
            Self::Scalar(id) => id.erase_shape(),
            Self::Vector(id) => ValueId::from_raw(id.tag, id.slot),
        }
    }
}

impl<B: ModuleBrand> sealed::Sealed<B> for GepPointerId<B> {}

impl<'ctx, B: ModuleBrand> ViewIn<'ctx, B> for GepPointerId<B> {
    type View<C: Capability> = GepPointer<'ctx, B, C>;

    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        match self {
            Self::Scalar(id) => id.resolve_checked(module).map(GepPointer::Scalar),
            Self::Vector(id) => id.resolve_checked(module).map(GepPointer::Vector),
        }
    }
}

macro_rules! shaped_instruction_id {
    ($id:ident, $view:ident, $shape:ident, $marker:ident => $result:ty) => {
        shaped_instruction_id!(@resolve $id, $view, $shape, $marker => $result, IntegerShape, IntegerShapeProjection);
    };
    ($id:ident, $view:ident, FloatingShape) => {
        shaped_instruction_id!(@resolve $id, $view, FloatingShape, S => S, FloatingShape, FloatingShapeProjection);
    };
    (@resolve $id:ident, $view:ident, $shape:ident, $marker:ident => $result:ty, $domain:ident, $projection:ident) => {
        impl<$marker: $shape, B: ModuleBrand> sealed::Sealed<B> for $id<$marker, B> {}

        impl<$marker: $shape, B: ModuleBrand> $id<$marker, B> {
            /// Preserve the projected shape of the SSA result.
            #[inline]
            pub fn result_id(self) -> <$result as $domain>::Id<B> {
                <$result as $projection>::result_id(self.tag, SealedValueSlot(self.slot))
            }
        }

        impl<'ctx, $marker: $shape, B: ModuleBrand> ViewIn<'ctx, B> for $id<$marker, B> {
            type View<C: Capability> = $view<'ctx, $marker, B, C>;

            #[inline]
            fn resolve_checked<C: Capability>(
                self,
                module: ModuleRef<'ctx, B, C>,
            ) -> IrResult<Self::View<C>> {
                let data = live_data(self.tag, self.slot, module)?;
                Ok($view::from_live_id(self.slot, module, data))
            }
        }
    };
}

shaped_instruction_id!(AddId, AddInst, IntegerShape, S => S);
shaped_instruction_id!(SubId, SubInst, IntegerShape, S => S);
shaped_instruction_id!(MulId, MulInst, IntegerShape, S => S);
shaped_instruction_id!(UdivId, UdivInst, IntegerShape, S => S);
shaped_instruction_id!(SdivId, SdivInst, IntegerShape, S => S);
shaped_instruction_id!(UremId, UremInst, IntegerShape, S => S);
shaped_instruction_id!(SremId, SremInst, IntegerShape, S => S);
shaped_instruction_id!(ShlId, ShlInst, IntegerShape, S => S);
shaped_instruction_id!(LshrId, LshrInst, IntegerShape, S => S);
shaped_instruction_id!(AshrId, AshrInst, IntegerShape, S => S);
shaped_instruction_id!(AndId, AndInst, IntegerShape, S => S);
shaped_instruction_id!(OrId, OrInst, IntegerShape, S => S);
shaped_instruction_id!(XorId, XorInst, IntegerShape, S => S);
shaped_instruction_id!(FaddId, FaddInst, FloatingShape);
shaped_instruction_id!(FsubId, FsubInst, FloatingShape);
shaped_instruction_id!(FmulId, FmulInst, FloatingShape);
shaped_instruction_id!(FdivId, FdivInst, FloatingShape);
shaped_instruction_id!(FremId, FremInst, FloatingShape);
shaped_instruction_id!(FnegId, FnegInst, FloatingShape);
shaped_instruction_id!(IcmpId, IcmpInst, IntegerComparisonShape, S => S::Mask);
shaped_instruction_id!(FcmpId, FcmpInst, FloatingComparisonShape, S => S::Mask);

impl<B: ModuleBrand> AllocaInstId<B> {
    /// The scalar pointer result uses the same identity as the instruction.
    #[inline]
    pub fn result_id(self) -> PointerValueId<SpaceDyn, B> {
        PointerValueId::from_raw(self.tag, self.slot)
    }
}

impl<B: ModuleBrand> sealed::Sealed<B> for AllocaInstId<B> {}

impl<'ctx, B: ModuleBrand> ViewIn<'ctx, B> for AllocaInstId<B> {
    type View<C: Capability> = AllocaInst<'ctx, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        // The classified handle mints the ID and the opcode survives for the
        // lifetime of that identity. Only its owner and liveness need admission.
        let ty = live_data(self.tag, self.slot, module)?.ty;
        Ok(AllocaInst::from_raw(self.slot, module, ty))
    }
}

impl<W: IntWidth, B: ModuleBrand> sealed::Sealed<B> for IntValueId<W, B> {}
impl<W: IntWidth, B: ModuleBrand> IntValueId<W, B> {
    pub(crate) fn resolve_available<'context, 'point, F, S, R>(
        proof: crate::Available<'point, Self>,
        builder: &crate::IrBuilder<'_, 'context, B, F, crate::ir_builder::At<'point, S>, R>,
    ) -> IntValue<'context, W, B>
    where
        F: crate::IrBuilderFolder<'context, B>,
        S: crate::Positioning,
        R: ReturnMarker,
    {
        let module = builder.mutable_ref();
        let slot = proof.id().slot;
        let ty = module.value_data(slot).ty;
        IntValue::from_value_unchecked(Value::from_parts(slot, module, ty))
    }
}

impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for IntValueId<W, B> {
    type View<C: Capability> = IntValue<'ctx, W, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let slot = self.slot;
        let ty = live_data(self.tag, slot, module)?.ty;
        debug_assert!(
            matches!(
                module.type_data(ty),
                TypeData::Integer { bits } if W::static_bits().is_none_or(|w| w == *bits)
            ),
            "IntValueId width marker does not match the arena type at its slot",
        );
        Ok(IntValue::from_value_unchecked(Value::from_parts(
            slot, module, ty,
        )))
    }
}

impl<K: FloatKind, B: ModuleBrand> sealed::Sealed<B> for FloatValueId<K, B> {}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for FloatValueId<K, B> {
    type View<C: Capability> = FloatValue<'ctx, K, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let slot = self.slot;
        let ty = live_data(self.tag, slot, module)?.ty;
        debug_assert!(
            matches!(
                module.type_data(ty),
                TypeData::Half
                    | TypeData::Bfloat
                    | TypeData::Float
                    | TypeData::Double
                    | TypeData::X86Fp80
                    | TypeData::Fp128
                    | TypeData::PpcFp128
            ),
            "FloatValueId kind marker does not match the arena type at its slot",
        );
        Ok(FloatValue::from_value_unchecked(Value::from_parts(
            slot, module, ty,
        )))
    }
}

impl<A: AddrSpace, B: ModuleBrand> sealed::Sealed<B> for PointerValueId<A, B> {}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for PointerValueId<A, B> {
    type View<C: Capability> = PointerValue<'ctx, A, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let slot = self.slot;
        let ty = live_data(self.tag, slot, module)?.ty;
        debug_assert!(
            matches!(module.type_data(ty), TypeData::Pointer { .. }),
            "PointerValueId points at a non-pointer arena type at its slot",
        );
        debug_assert!(
            A::static_space().is_none_or(|space| module
                .type_data(ty)
                .as_pointer()
                .is_some_and(|got| got == space)),
            "PointerValueId's address-space marker disagrees with its arena type",
        );
        Ok(PointerValue::from_value_unchecked(Value::from_parts(
            slot, module, ty,
        )))
    }
}

impl<R: ReturnMarker, B: ModuleBrand> sealed::Sealed<B> for FunctionId<R, B> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for FunctionId<R, B> {
    type View<C: Capability> = FunctionValue<'ctx, R, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let slot = self.slot;
        let signature = match &live_data(self.tag, slot, module)?.kind {
            ValueKindData::Function(f) => f.signature,
            _ => {
                return Err(IrError::ValueIdKindMismatch);
            }
        };
        debug_assert!(
            module
                .type_data(signature)
                .as_function()
                .is_some_and(|(ret, ..)| signature_matches_marker::<R>(module.type_data(ret))),
            "FunctionId return marker does not match the arena signature at its slot",
        );
        Ok(FunctionValue::from_parts_unchecked(slot, module))
    }
}

/// Resolve a *typed function facade* id: reuse [`FunctionId`]'s resolver for
/// the tag check, the `Function` value-category check and the signature
/// recovery, then re-validate the full schema through the same checks as
/// `try_from_function`. Shared by [`TypedFunctionId`] and
/// [`TypedVarArgsFunctionId`], which differ only in that facade — and it is
/// the facade check that separates them (fixed-arity vs `...`), so it cannot
/// be skipped.
macro_rules! impl_view_in_for_typed_function_id {
    ($( $name:ident => $facade:ident ),+ $(,)?) => { $(
        impl<Ret: FunctionReturn, Params: FunctionParamList, B: ModuleBrand> sealed::Sealed<B>
            for $name<Ret, Params, B>
        {
        }
        impl<'ctx, Ret, Params, B> ViewIn<'ctx, B> for $name<Ret, Params, B>
        where
            Ret: FunctionReturn,
            Params: FunctionParamList,
            B: ModuleBrand + 'ctx,
        {
            type View<C: Capability> = $facade<'ctx, Ret, Params, B, C>;

            #[inline]
            fn resolve_checked<C: Capability>(
                self,
                module: ModuleRef<'ctx, B, C>,
            ) -> IrResult<Self::View<C>> {
                let function =
                    FunctionId::<Ret::Marker, B>::from_raw(self.tag, self.slot).resolve_checked(module)?;
                $facade::try_from_live_function(function)
            }
        }

        impl<Ret: FunctionReturn, Params: FunctionParamList, B: ModuleBrand>
            $name<Ret, Params, B>
        {
            /// Drop the parameter schema, yielding the underlying
            #[doc = concat!("[`FunctionId<Ret::Marker>`](FunctionId) — the id-side mirror of\n\
                             [`", stringify!($facade), "::as_function`](crate::", stringify!($facade), "::as_function).")]
            ///
            /// A pure retag of the same `(tag, slot)`: no view, no arena
            /// access, and no schema re-validation — the id could only have
            /// been minted from an already-validated facade.
            #[inline]
            pub fn as_function(self) -> FunctionId<Ret::Marker, B> {
                FunctionId::from_raw(self.tag, self.slot)
            }
        }
    )+ };
}

impl_view_in_for_typed_function_id!(
    TypedFunctionId => TypedFunctionValue,
    TypedVarArgsFunctionId => TypedVarArgsFunctionValue,
);

/// Implement [`ViewIn`] for a module-level global-value id whose handle is the
/// `{ id, module, ty }` scaffold: tag-check, confirm the arena slot really
/// holds that global category, then rebuild the handle with the pointer type
/// recovered from the arena. The category check is what keeps a foreign or
/// repurposed slot from reaching the handle's `unreachable!` payload accessor.
macro_rules! impl_view_in_for_global_id {
    ($( $name:ident => $handle:ident [$kind:ident] ),+ $(,)?) => { $(
        impl<B: ModuleBrand> sealed::Sealed<B> for $name<B> {}
        impl<'ctx, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for $name<B> {
            type View<C: Capability> = $handle<'ctx, B, C>;

            #[inline]
            fn resolve_checked<C: Capability>(
                self,
                module: ModuleRef<'ctx, B, C>,
            ) -> IrResult<Self::View<C>> {
                let slot = self.slot;
                let data = live_data(self.tag, slot, module)?;
                if !matches!(data.kind, ValueKindData::$kind(_)) {
                    return Err(IrError::ValueIdKindMismatch);
                }
                Ok($handle::from_parts_unchecked(slot, module, data.ty))
            }
        }
    )+ };
}

impl_view_in_for_global_id!(
    GlobalId => GlobalVariable [GlobalVariable],
    GlobalAliasId => GlobalAlias [GlobalAlias],
    GlobalIfuncId => GlobalIfunc [GlobalIfunc],
);

impl<R: ReturnMarker, B: ModuleBrand, Params: BlockParams> sealed::Sealed<B>
    for BlockId<R, B, Params>
{
}
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, Params: BlockParams> ViewIn<'ctx, B>
    for BlockId<R, B, Params>
{
    type View<C: Capability> = BasicBlockLabel<'ctx, R, B, Params, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let slot = self.slot;
        let data = live_data(self.tag, slot, module)?;
        let ValueKindData::BasicBlock(block) = &data.kind else {
            return Err(IrError::ValueIdKindMismatch);
        };
        block.admit_parameters::<Params>()?;
        debug_assert!(
            matches!(module.type_data(data.ty), TypeData::Label),
            "BlockId points at a non-label arena type at its slot",
        );
        Ok(BasicBlockLabel::from_parts(slot, module, data.ty))
    }
}

/// Tag-check `tag`/`slot` against `module`, confirm the slot really holds a
/// `call` instruction, and yield the call's result type from the arena.
/// Shared by the three call-shaped instruction ids, which differ only in the
/// handle they wrap around the same `(slot, module, result-type)` triple.
fn call_result_type_in<B: ModuleBrand, C: Capability>(
    tag: ModuleId,
    slot: ValueSlot,
    module: ModuleRef<'_, B, C>,
) -> IrResult<TypeSlot> {
    let data = live_data(tag, slot, module)?;
    let ValueKindData::Instruction(inst) = &data.kind else {
        return Err(IrError::ValueIdKindMismatch);
    };
    if !matches!(inst.kind, InstructionKindData::Call(_)) {
        return Err(IrError::ValueIdKindMismatch);
    }
    Ok(data.ty)
}

impl<R: ReturnMarker, B: ModuleBrand> sealed::Sealed<B> for CallInstId<R, B> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for CallInstId<R, B> {
    type View<C: Capability> = CallInst<'ctx, R, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let ty = call_result_type_in(self.tag, self.slot, module)?;
        debug_assert!(
            signature_matches_marker::<R>(module.type_data(ty)),
            "CallInstId return marker does not match the arena result type at its slot",
        );
        Ok(CallInst::from_raw(self.slot, module, ty))
    }
}

impl<Ret: FunctionReturn, B: ModuleBrand> sealed::Sealed<B> for TypedCallInstId<Ret, B> {}
impl<'ctx, Ret: FunctionReturn, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for TypedCallInstId<Ret, B> {
    type View<C: Capability> = TypedCallInst<'ctx, Ret, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let ty = call_result_type_in(self.tag, self.slot, module)?;
        debug_assert!(
            signature_matches_marker::<Ret::Marker>(module.type_data(ty)),
            "TypedCallInstId return marker does not match the arena result type at its slot",
        );
        Ok(TypedCallInst::from_call(CallInst::from_raw(
            self.slot, module, ty,
        )))
    }
}

impl<R: ReturnMarker, B: ModuleBrand> sealed::Sealed<B> for IntrinsicInstId<R, B> {}
impl<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for IntrinsicInstId<R, B> {
    type View<C: Capability> = IntrinsicInst<'ctx, R, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let ty = call_result_type_in(self.tag, self.slot, module)?;
        debug_assert!(
            signature_matches_marker::<R>(module.type_data(ty)),
            "IntrinsicInstId return marker does not match the arena result type at its slot",
        );
        IntrinsicInst::from_call(CallInst::from_raw(self.slot, module, ty))
            .ok_or(IrError::ValueIdKindMismatch)
    }
}

/// Implement [`ViewIn`] for a marker-free instruction id whose handle is the
/// `{ id, module, ty }` opcode scaffold: tag-check, confirm the arena slot
/// really holds that opcode, then rebuild the handle through its crate-private
/// constructor with the result type recovered from the arena.
macro_rules! impl_view_in_for_instruction_id {
    ($( $name:ident => $handle:ident [$kind:ident] ),+ $(,)?) => { $(
        impl<B: ModuleBrand> sealed::Sealed<B> for $name<B> {}
        impl<'ctx, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for $name<B> {
            type View<C: Capability> = $handle<'ctx, B, C>;

            #[inline]
            fn resolve_checked<C: Capability>(
                self,
                module: ModuleRef<'ctx, B, C>,
            ) -> IrResult<Self::View<C>> {
                let slot = self.slot;
                let data = live_data(self.tag, slot, module)?;
                let ValueKindData::Instruction(inst) = &data.kind else {
                    return Err(IrError::ValueIdKindMismatch);
                };
                if !matches!(inst.kind, InstructionKindData::$kind(_)) {
                    return Err(IrError::ValueIdKindMismatch);
                }
                Ok($handle::from_raw(slot, module, data.ty))
            }
        }
    )+ };
}

impl_view_in_for_instruction_id!(
    FreezeInstId => FreezeInst [Freeze],
    VaArgInstId => VaArgInst [VaArg],
    AtomicRmwInstId => AtomicRmwInst [AtomicRmw],
    AtomicCmpXchgInstId => AtomicCmpXchgInst [AtomicCmpXchg],
    OtherPhiInstId => OtherPhiInst [Phi],
);

/// Tag-check `tag`/`slot` against `module`, confirm the slot really holds a
/// `phi`, and yield the phi's result type from the arena. The phi twin of
/// [`call_result_type_in`], shared by the three *typed* phi ids (the erased
/// [`OtherPhiInstId`] goes through [`impl_view_in_for_instruction_id`], which
/// performs the same two checks).
fn phi_result_type_in<B: ModuleBrand, C: Capability>(
    tag: ModuleId,
    slot: ValueSlot,
    module: ModuleRef<'_, B, C>,
) -> IrResult<TypeSlot> {
    let data = live_data(tag, slot, module)?;
    let ValueKindData::Instruction(inst) = &data.kind else {
        return Err(IrError::ValueIdKindMismatch);
    };
    if !matches!(inst.kind, InstructionKindData::Phi(_)) {
        return Err(IrError::ValueIdKindMismatch);
    }
    Ok(data.ty)
}

impl<W: IntWidth, B: ModuleBrand> sealed::Sealed<B> for PhiInstId<W, B> {}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for PhiInstId<W, B> {
    type View<C: Capability> = PhiInst<'ctx, W, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let ty = phi_result_type_in(self.tag, self.slot, module)?;
        debug_assert!(
            matches!(
                module.type_data(ty),
                TypeData::Integer { bits } if W::static_bits().is_none_or(|w| w == *bits)
            ),
            "PhiInstId width marker does not match the arena result type at its slot",
        );
        Ok(PhiInst::from_raw(self.slot, module, ty))
    }
}

impl<K: FloatKind, B: ModuleBrand> sealed::Sealed<B> for FpPhiInstId<K, B> {}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for FpPhiInstId<K, B> {
    type View<C: Capability> = FpPhiInst<'ctx, K, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let ty = phi_result_type_in(self.tag, self.slot, module)?;
        debug_assert!(
            matches!(
                module.type_data(ty),
                TypeData::Half
                    | TypeData::Bfloat
                    | TypeData::Float
                    | TypeData::Double
                    | TypeData::X86Fp80
                    | TypeData::Fp128
                    | TypeData::PpcFp128
            ),
            "FpPhiInstId kind marker does not match the arena result type at its slot",
        );
        Ok(FpPhiInst::from_raw(self.slot, module, ty))
    }
}

impl<A: AddrSpace, B: ModuleBrand> sealed::Sealed<B> for PointerPhiInstId<A, B> {}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx> ViewIn<'ctx, B> for PointerPhiInstId<A, B> {
    type View<C: Capability> = PointerPhiInst<'ctx, A, B, C>;

    #[inline]
    fn resolve_checked<C: Capability>(
        self,
        module: ModuleRef<'ctx, B, C>,
    ) -> IrResult<Self::View<C>> {
        let ty = phi_result_type_in(self.tag, self.slot, module)?;
        debug_assert!(
            matches!(
                module.type_data(ty),
                TypeData::Pointer { addr_space }
                    if A::static_space().is_none_or(|space| space == *addr_space)
            ),
            "PointerPhiInstId points at a phi whose result is not a pointer in its address space",
        );
        Ok(PointerPhiInst::from_raw(self.slot, module, ty))
    }
}

// --------------------------------------------------------------------------
// Into*-id: typed ids as builder operands
// --------------------------------------------------------------------------
//
// The three *typed-value* ids lift into their handle at an operand position,
// so that (in cycle B) `int_add(some_int_id, 2i32, "x")` compiles. Each
// conversion reports a foreign module tag as [`IrError::ForeignValueId`].
//
// Delegate to the view resolver to preserve owner, liveness and interruption
// diagnostics without repeating admission.
//
// Deliberately NOT implemented for the erased [`ValueId`]: erased -> typed must
// stay a *spelled* narrowing ([`Module::try_view`](crate::Module::try_view) /
// `TryFrom`), never a silent operand lift. See the compile-fail fixture
// `tests/compile_fail/erased_id_not_int_operand.rs`.

impl<W: IntWidth, B: ModuleBrand> into_int_value_sealed::Sealed for IntValueId<W, B> {}
impl<'ctx, W: IntWidth, B: ModuleBrand + 'ctx> IntoIntValue<'ctx, W, B> for IntValueId<W, B> {
    #[inline]
    fn into_int_value<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<IntValue<'ctx, W, B, ModuleCapability>> {
        self.resolve_checked(module)
    }
}

impl<K: FloatKind, B: ModuleBrand> into_float_value_sealed::Sealed for FloatValueId<K, B> {}
impl<'ctx, K: FloatKind, B: ModuleBrand + 'ctx> IntoFloatValue<'ctx, K, B> for FloatValueId<K, B> {
    #[inline]
    fn into_float_value<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<FloatValue<'ctx, K, B, ModuleCapability>> {
        self.resolve_checked(module)
    }
}

impl<A: AddrSpace, B: ModuleBrand> into_pointer_value_sealed::Sealed for PointerValueId<A, B> {}
impl<'ctx, A: AddrSpace, B: ModuleBrand + 'ctx> IntoPointerValue<'ctx, B> for PointerValueId<A, B> {
    type Space = A;

    #[inline]
    fn into_pointer_value<ModuleCapability: Capability>(
        self,
        module: ModuleRef<'ctx, B, ModuleCapability>,
    ) -> IrResult<PointerValue<'ctx, A, B, ModuleCapability>> {
        self.resolve_checked(module)
    }
}

// --------------------------------------------------------------------------
// IntoErasedValue: every id at an erased-by-design operand slot
// --------------------------------------------------------------------------
//
// The counterpart to the block above for operand slots whose declared type is
// the *erased* [`Value`] — `store`'s stored value, the call-argument
// lists, the aggregate element slots, ... Every id lifts here, including the
// erased [`ValueId`], because widening an erased id to an erased operand is
// not the erased -> typed narrowing the `Into*Value` traits forbid; the
// compile-fail fixture `tests/compile_fail/erased_id_not_int_operand.rs` keeps
// that narrowing rejected at the *typed* positions.
//
// Resolve through ViewIn::resolve_checked before widening. Preserve foreign
// owner, retired identity and interrupted publication diagnostics.
//
// [`BlockId`] is absent: its handle [`BasicBlockLabel`] is not an [`IsValue`]
// and a block is never an operand at these slots — it reaches a terminator
// through `IntoBasicBlockLabel`, not through the erased value path.
// [`TypedFunctionId`] / [`TypedVarArgsFunctionId`] are absent for the mirror
// reason: their handles are schema *facades*, not [`IsValue`]s, so an erased
// operand is reached through the underlying function
// ([`TypedFunctionId::as_function`]), never by widening the facade.

/// Implement [`IntoErasedValue`] for an id whose [`ViewIn`] handle is an
/// [`IsValue`], by resolving then widening. Optional square-bracketed marker
/// parameters are emitted ahead of the brand `B`, matching the id declarations.
macro_rules! impl_into_erased_value_for_id {
    ($( $name:ident $([$($mk:ident : $mkb:path),+ $(,)?])? ),+ $(,)?) => { $(
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> into_erased_value_sealed::Sealed
            for $name<$($($mk,)+)? B>
        {
        }
        impl<'ctx, $($($mk: $mkb,)+)? B: ModuleBrand + 'ctx> IntoErasedValue<'ctx, B>
            for $name<$($($mk,)+)? B>
        {
            #[inline]
            fn into_erased_value<ModuleCapability: Capability>(
                self,
                module: ModuleRef<'ctx, B, ModuleCapability>,
            ) -> IrResult<Value<'ctx, B, ModuleCapability>> {
                self.resolve_checked(module)
                    .map(IsValue::as_erased)
            }
        }
    )+ };
}

impl_into_erased_value_for_id!(
    ValueId,
    IntValueId[W: IntWidth],
    FloatValueId[K: FloatKind],
    PointerValueId[A: AddrSpace],
    FunctionId[R: ReturnMarker],
    GlobalId,
    GlobalAliasId,
    GlobalIfuncId,
);

/// Implement [`IntoErasedValue`] for an instruction id whose opcode handle is
/// not an [`IsValue`] — the opcode scaffold widens through its inherent
/// `to_erased` instead.
///
/// Only for opcodes that *always* define a value. The call-shaped ids are
/// deliberately absent: a `call` may be void, which is exactly why
/// [`CallInst`] is not an [`IsValue`] either, and the compile-fail fixtures
/// `typed_call_void_result_use` / `call_void_no_return_accessor` keep that
/// rejection locked.
macro_rules! impl_into_erased_value_for_instruction_id {
    ($( $name:ident $([$($mk:ident : $mkb:path),+ $(,)?])? ),+ $(,)?) => { $(
        impl<$($($mk: $mkb,)+)? B: ModuleBrand> into_erased_value_sealed::Sealed
            for $name<$($($mk,)+)? B>
        {
        }
        impl<'ctx, $($($mk: $mkb,)+)? B: ModuleBrand + 'ctx> IntoErasedValue<'ctx, B>
            for $name<$($($mk,)+)? B>
        {
            #[inline]
            fn into_erased_value<ModuleCapability: Capability>(
                self,
                module: ModuleRef<'ctx, B, ModuleCapability>,
            ) -> IrResult<Value<'ctx, B, ModuleCapability>> {
                self.resolve_checked(module)
                    .map(|inst| inst.to_erased())
            }
        }
    )+ };
}

impl_into_erased_value_for_instruction_id!(
    FreezeInstId,
    VaArgInstId,
    AtomicRmwInstId,
    AtomicCmpXchgInstId,
    PhiInstId[W: IntWidth],
    FpPhiInstId[K: FloatKind],
    PointerPhiInstId[A: AddrSpace],
    OtherPhiInstId,
);

#[cfg(test)]
mod tests {
    use crate::value::ValueSlotAccess;
    use crate::{IrError, Linkage, Module};

    /// `BlockId::slot_in` admits a block id against the module that minted it
    /// and refuses it against any other with `ForeignValueId`, on the value-id
    /// currency's one comparison. Positive control: the home module admits
    /// the id and hands back the block's own slot.
    ///
    /// No upstream counterpart: llvmkit-specific regression for the block-id
    /// checked door (Task 24 fix round 2); a `BasicBlock *` carries no module
    /// tag to compare.
    #[test]
    fn block_id_slot_in_refuses_an_id_of_another_module() -> Result<(), IrError> {
        let mut home_owner = Module::dynamic("home")?;
        let mut home_layout = home_owner.layout_token();
        let home = home_layout.module();
        let foreign = Module::dynamic("foreign")?;
        let fn_ty = home.function_type_no_parameters(home.void_type())?;
        let f = home_layout
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let entry = home
            .resolve(f)?
            .append_basic_block(&mut home_layout, "entry")?;
        let id = entry.id();
        assert_eq!(
            id.slot_in(home.capability_ref()),
            Ok(entry.to_erased().slot_trusting_same_module())
        );
        assert_eq!(
            id.slot_in(foreign.capability_ref()),
            Err(IrError::ForeignValueId)
        );
        Ok(())
    }
}
