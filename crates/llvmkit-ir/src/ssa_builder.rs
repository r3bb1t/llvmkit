//! On-the-fly SSA construction on top of the typed [`crate::IrBuilder`].
//!
//! Ports the "simple and efficient" algorithm from Braun, Buchwald,
//! Hack, Leißa, Mehofer, Kempf, "Simple and Efficient Construction of
//! Static Single Assignment Form" (CC 2013): callers `declare_*` a
//! typed variable, `write`/`read` it per block as if it were mutable
//! local storage, and the builder inserts the minimal set of phi nodes
//! -- including "incomplete" phis for not-yet-sealed blocks and
//! trivial-phi elimination -- without a separate dominance-frontier
//! pass. The nearest Rust prior art is `cranelift-frontend`'s
//! `FunctionBuilder` (`Variable` + `declare_var`/`def_var`/`use_var`
//! over `SsaBuilder`'s `ssa::SSABuilder`); the nearest LLVM analogue is
//! `llvm/lib/Transforms/Utils/SSAUpdater.cpp`, which solves the same
//! problem incrementally for a single value at a time during
//! transformation passes rather than during initial construction.
//!
//! This module ships the typed variable/block vocabulary, the owned
//! [`SsaState`], construction, `create_block`/`declare_*`/`seal_block`,
//! the private Braun engine (`write_variable`, `read_variable_in`,
//! `add_phi_operands`, `try_remove_trivial_phi`, `emit_operandless_phi`,
//! `resolve`), and the full public lifecycle built on top of it:
//! `switch_to_block`/`finish` and `ins`/`current_block`/`def_*_var`/
//! `use_*_var`/the terminator family
//! `br`/`cond_br`/`switch`/`ret`/`ret_void`/`unreachable`.
//!
//! # The cursor model (0.0.4 cycle D)
//!
//! `SsaBuilder` is **one type**. Its insertion point is *data* — a
//! `cursor: Option<BlockId<..>>` field — not a type-state parameter that
//! changes the builder's type on `switch_to_block`. Every operation that
//! needs an insertion point reports [`IrError::SsaUnpositioned`] when the
//! cursor is empty, and every terminator clears it.
//!
//! This is a deliberate, *local* softening of Doctrine D1, and it is the
//! same trade the crate spells `_dyn` everywhere else: a static law is
//! rendered at runtime exactly where the tool's whole job is to be
//! dynamic. `SsaBuilder` **is** the dynamic-CFG tool — a step-driven
//! lifter discovers its blocks from the input it is decoding, holds the
//! builder across `&mut self` calls, and cannot thread a type-changing
//! value through a suspend/resume boundary without a take/put-back dance
//! (see `examples/lifter_session/src/main.rs`, which the old shape could not
//! express at all).
//!
//! What is emphatically **not** softened: [`crate::IrBuilder`]'s own
//! linear `BasicBlock` token and its terminator-consuming cursor stay
//! exactly as they were. A linear capability never becomes a `Copy` id —
//! that is why the phi `Open`/`Closed` marker was retired while the
//! terminator states were kept.
//!
//! [`SsaState`] carries the Braun bookkeeping and is an owned, `Send`,
//! `Clone`, lifetime-free value: a real lifter stores it in a struct
//! field and snapshots/restores the whole variable environment per
//! branch. The working builder is minted from `(&mut layout, function,
//! &mut state)` and dropped again between steps.

use crate::Branded;
use crate::capability::Capability;
use crate::slot_hash::{SlotMap, SlotSet};
use core::marker::PhantomData;

use super::addr_space::AddrSpace;
use super::basic_block::BasicBlock;
use super::block_state::Unterminated;
use super::constants::ConstantIntValue;
use super::float_kind::{FloatKind, IntoFloatValue, StaticFloatKind};
use super::function::FunctionValue;
use super::instr_types::{
    BranchInstData, BranchKind, ReturnOpData, SwitchInstData, UnreachableInstData,
};
use super::instruction::{Instruction, InstructionKindData, state::Attached};
use super::int_width::{IntWidth, IntoConstantInt, IntoIntValue, StaticIntWidth};
use super::ir_builder::constant_folder::ConstantFolder;
use super::ir_builder::folder::IrBuilderFolder;
use super::ir_builder::{IntoReturnValue, PositionedAtEnd, SsaCursor};
use super::marker::{Dyn, ReturnMarker};
use super::module::{Invariant, Module, ModuleBrand, ModuleId, ModuleRef, Unverified};
use super::r#type::TypeSlot;
use super::r#type::TypeSlotAccess;
use super::value::ValueSlotAccess;
use super::value::{FloatValue, IntValue, IntoPointerValue, PointerValue, Typed, Value, ValueSlot};
use super::value_id::BlockId;
use super::{FloatType, IntType, IrError, IrResult, PointerType};

/// Folds either of `IntoConstantInt`'s two possible associated `Error`
/// types -- `Infallible` for exact-width lifts, [`IrError`] for
/// `IntDyn`-target lifts (see `int_width.rs`) -- down to [`IrResult`]
/// uniformly. Exists so [`SsaBuilder::switch`] can stay generic over
/// `W: IntWidth` for both static markers and `IntDyn` in one signature
/// rather than needing a copy per error shape.
///
/// A crate-wide `impl From<Infallible> for IrError` would let `?` do
/// this instead, but it also gives `IrError: From<E>` a second solution
/// (`E = Infallible`, alongside the reflexive `E = IrError`) everywhere
/// a `?`-chain's error type is inferred purely from an outer
/// `IrError: From<E>` constraint -- `examples/derived_struct_function/src/main.rs`'s
/// module-building block hits exactly that ambiguity. Converting on
/// the CONCRETE `Result<T, Infallible>` / `Result<T, IrError>` types
/// instead of adding an impl to `IrError` itself means this cannot
/// perturb inference anywhere else in the crate.
///
/// Public (not `pub(crate)`) because it appears in `switch`'s public
/// `where` clause; `#[doc(hidden)]` on the method since callers never
/// invoke it directly (mirrors [`function_signature::IntoCallArg`](
/// crate::function_signature::IntoCallArg)'s public-trait/hidden-method
/// split for the same "bound must be nameable, method is plumbing" shape).
pub trait IntoIrResult<T> {
    #[doc(hidden)]
    fn into_ir_result(self) -> IrResult<T>;
}
impl<T> IntoIrResult<T> for Result<T, core::convert::Infallible> {
    #[inline]
    fn into_ir_result(self) -> IrResult<T> {
        match self {
            Ok(v) => Ok(v),
            Err(never) => match never {},
        }
    }
}
impl<T> IntoIrResult<T> for IrResult<T> {
    #[inline]
    fn into_ir_result(self) -> IrResult<T> {
        self
    }
}

// --------------------------------------------------------------------------
// Ids, typed variables, block handle
// --------------------------------------------------------------------------

/// Identity of an SSA session ([`SsaState`], and every [`SsaBuilder`] minted
/// over it); foreign-variable / foreign-block use is a typed runtime error (a
/// generative per-builder brand was rejected: it would force nested closures
/// per function body).
///
/// The owning module's [`ModuleId`] plus a per-module ordinal, so it is
/// unique across modules and not only within one: two modules that share a
/// brand — every `Module::dynamic` is `DynBrand` — each number their first
/// session `0`, and an ordinal alone would let one session accept the other's
/// block or variable, whose slot, index and type mean something only in the
/// module that minted them (D7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SsaBuilderId {
    module: ModuleId,
    ordinal: u64,
}

/// A state snapshot can fork and reuse the next vector index. Stamp each
/// declaration with the builder that issued it so the two cannot alias.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct VarIndex {
    slot: usize,
    scope: u64,
}

/// Typed SSA variable of integer width `W`. Cranelift analogue:
/// `cranelift_frontend::Variable`, specialised per category per llvmkit
/// convention (cf. `PhiInst` / `FpPhiInst` / `PointerPhiInst`).
///
/// Lifetime-free since cycle D: the handle is a `Copy`, module-tagged id
/// exactly like [`crate::IntValueId`] &c, so it can be stored in a
/// lifter's own struct alongside the module and the [`SsaState`]. The
/// owning module is pinned by the *type* parameter `B`, not by a stored
/// `ModuleRef` — resolution happens at the def/use call sites, which
/// already hold the module.
pub struct IntVariable<W: IntWidth, B: ModuleBrand> {
    index: VarIndex,
    owner: SsaBuilderId,
    ty: TypeSlot,
    _b: Invariant<B>,
    _w: core::marker::PhantomData<fn() -> W>,
}

impl<W: IntWidth, B: ModuleBrand> Clone for IntVariable<W, B> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<W: IntWidth, B: ModuleBrand> Copy for IntVariable<W, B> {}
impl<W: IntWidth, B: ModuleBrand> core::fmt::Debug for IntVariable<W, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("IntVariable")
            .field("index", &self.index)
            .field("owner", &self.owner)
            .finish()
    }
}
impl<W: IntWidth, B: ModuleBrand> PartialEq for IntVariable<W, B> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.owner == other.owner && self.ty == other.ty
    }
}
impl<W: IntWidth, B: ModuleBrand> Eq for IntVariable<W, B> {}
impl<W: IntWidth, B: ModuleBrand> core::hash::Hash for IntVariable<W, B> {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.index.hash(h);
        self.owner.hash(h);
        self.ty.hash(h);
    }
}

impl<W: IntWidth, B: ModuleBrand> IntVariable<W, B> {
    /// The [`SsaBuilder`] that declared this variable. Foreign use (a
    /// handle from a different builder) is a typed runtime error at the
    /// def/use call sites.
    #[inline]
    pub fn owner(&self) -> SsaBuilderId {
        self.owner
    }
}

/// Typed SSA variable of float kind `K`. Lifetime-free for the same
/// reason as [`IntVariable`].
pub struct FloatVariable<K: FloatKind, B: ModuleBrand> {
    index: VarIndex,
    owner: SsaBuilderId,
    ty: TypeSlot,
    _b: Invariant<B>,
    _k: core::marker::PhantomData<fn() -> K>,
}

impl<K: FloatKind, B: ModuleBrand> Clone for FloatVariable<K, B> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<K: FloatKind, B: ModuleBrand> Copy for FloatVariable<K, B> {}
impl<K: FloatKind, B: ModuleBrand> core::fmt::Debug for FloatVariable<K, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FloatVariable")
            .field("index", &self.index)
            .field("owner", &self.owner)
            .finish()
    }
}
impl<K: FloatKind, B: ModuleBrand> PartialEq for FloatVariable<K, B> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.owner == other.owner && self.ty == other.ty
    }
}
impl<K: FloatKind, B: ModuleBrand> Eq for FloatVariable<K, B> {}
impl<K: FloatKind, B: ModuleBrand> core::hash::Hash for FloatVariable<K, B> {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.index.hash(h);
        self.owner.hash(h);
        self.ty.hash(h);
    }
}

impl<K: FloatKind, B: ModuleBrand> FloatVariable<K, B> {
    /// The [`SsaBuilder`] that declared this variable.
    #[inline]
    pub fn owner(&self) -> SsaBuilderId {
        self.owner
    }
}

/// Typed SSA variable of pointer category, in the address space its marker
/// `A` names (`SpaceDyn` when the space is run-time data).
/// Lifetime-free for the same reason as [`IntVariable`].
pub struct PointerVariable<A: AddrSpace, B: ModuleBrand> {
    index: VarIndex,
    owner: SsaBuilderId,
    ty: TypeSlot,
    _a: PhantomData<fn() -> A>,
    _b: Invariant<B>,
}

impl<A: AddrSpace, B: ModuleBrand> Clone for PointerVariable<A, B> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<A: AddrSpace, B: ModuleBrand> Copy for PointerVariable<A, B> {}
impl<A: AddrSpace, B: ModuleBrand> core::fmt::Debug for PointerVariable<A, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PointerVariable")
            .field("index", &self.index)
            .field("owner", &self.owner)
            .finish()
    }
}
impl<A: AddrSpace, B: ModuleBrand> PartialEq for PointerVariable<A, B> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.owner == other.owner && self.ty == other.ty
    }
}
impl<A: AddrSpace, B: ModuleBrand> Eq for PointerVariable<A, B> {}
impl<A: AddrSpace, B: ModuleBrand> core::hash::Hash for PointerVariable<A, B> {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.index.hash(h);
        self.owner.hash(h);
        self.ty.hash(h);
    }
}

impl<A: AddrSpace, B: ModuleBrand> PointerVariable<A, B> {
    /// The [`SsaBuilder`] that declared this variable.
    #[inline]
    pub fn owner(&self) -> SsaBuilderId {
        self.owner
    }
}

/// Copyable reference to a block managed by an [`SsaBuilder`]. NOT an
/// insertion capability -- the linear `BasicBlock` handles stay inside the
/// `SsaBuilder`; this implements [`crate::IntoBasicBlockLabel`] as the
/// escape hatch for feeding a `br`/successor built through the plain
/// [`IrBuilder`] surface elsewhere.
///
/// Wraps the storable [`BlockId`] currency with the owning builder's identity,
/// so it is lifetime-free like the id it carries.
///
/// [`IrBuilder`]: crate::IrBuilder
pub struct SsaBlock<R: ReturnMarker, B: ModuleBrand> {
    id: BlockId<R, B>,
    owner: SsaBuilderId,
}

impl<R: ReturnMarker, B: ModuleBrand> Clone for SsaBlock<R, B> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}
impl<R: ReturnMarker, B: ModuleBrand> Copy for SsaBlock<R, B> {}
impl<R: ReturnMarker, B: ModuleBrand> core::fmt::Debug for SsaBlock<R, B> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SsaBlock")
            .field("id", &self.id)
            .field("owner", &self.owner)
            .finish()
    }
}
impl<R: ReturnMarker, B: ModuleBrand> PartialEq for SsaBlock<R, B> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        // `BlockId`'s hand-written `PartialEq` compares `tag`/`slot` only — it
        // deliberately does *not* bound `R: PartialEq` (which `ReturnMarker`
        // does not guarantee) — so this stays clear of the phantom markers,
        // exactly as `BasicBlock`'s own manual `PartialEq` does.
        self.id == other.id && self.owner == other.owner
    }
}
impl<R: ReturnMarker, B: ModuleBrand> Eq for SsaBlock<R, B> {}
impl<R: ReturnMarker, B: ModuleBrand> core::hash::Hash for SsaBlock<R, B> {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.id.hash(h);
        self.owner.hash(h);
    }
}

impl<R: ReturnMarker, B: ModuleBrand> SsaBlock<R, B> {
    /// The underlying storable [`BlockId`], usable anywhere a
    /// [`crate::IntoBasicBlockLabel`] source is accepted (e.g. a plain
    /// `IrBuilder::br` target).
    #[inline]
    pub fn id(&self) -> BlockId<R, B> {
        self.id
    }
}

// `IntoBasicBlockLabel` is sealed to `basic_block.rs` (its `Sealed`
// marker trait is a private submodule there), so `SsaBlock`'s impl lives
// alongside the other implementors in that file instead of here.

/// Diagnostic name for a block id: falls back to a slot-style
/// placeholder when the block was never given a textual name, mirroring
/// how the AsmWriter falls back to numbered slots.
fn block_name<'ctx, B: ModuleBrand + 'ctx>(
    module: ModuleRef<'ctx, B>,
    block_id: ValueSlot,
) -> String {
    let label_ty = module
        .module()
        .label_type::<B>()
        .as_type()
        .slot_trusting_same_module();
    let label = BasicBlock::<Dyn, Unterminated, B>::from_parts(block_id, module, label_ty).label();
    label
        .to_erased()
        .name()
        .unwrap_or_else(|| format!("<block {block_id:?}>"))
}

// --------------------------------------------------------------------------
// SsaState + SsaBuilder + constructors
// --------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct VarData {
    scope: u64,
    ty: TypeSlot,
    name: String,
    poison_on_undef: bool,
}

/// The on-the-fly SSA construction state for one function: Braun's
/// `currentDef` / `incompletePhis` / `sealedBlocks` / `filledBlocks`
/// bookkeeping plus the declared-variable table.
///
/// **Owned, `Send`, `Clone`, lifetime-free.** It holds no borrow of the
/// module and no linear IR capability — only `ValueSlot`s, its function's
/// storable id and the module brand `B` as a phantom tag — so it can live in a struct
/// field, cross a thread boundary alongside its [`Module`], and be
/// *snapshotted and restored* around a speculative branch. (A real
/// lifter saves its whole variable environment before a conditional and
/// restores it on the other arm; the C++ system this crate is modelled
/// on does exactly that.)
///
/// The state is inert on its own: mint a short-lived [`SsaBuilder`] from
/// `(&module, function, &mut state)` to author IR through it, and drop
/// the builder again between steps.
///
/// ```
/// use llvmkit_ir::{Linkage, Module, SsaBuilder, SsaState};
///
/// # fn main() -> Result<(), llvmkit_ir::IrError> {
/// let mut module = Module::dynamic("session")?;
/// let mut key = module.layout_token();
/// let m = key.module();
/// let f = key.globals()
///     .add_typed_function::<(), (), _>("f", Linkage::External)?
///     .as_function();
///
/// // The state outlives every builder minted from it.
/// let mut state = SsaState::for_function(m, m.resolve(f)?)?;
///
/// let entry = {
///     let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut state)?;
///     b.create_block("entry")?
/// };
/// {
///     let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut state)?;
///     b.switch_to_block(entry)?;
///     b.ret_void()?;
///     b.finish()?;
/// }
/// assert!(format!("{m}").contains("ret void"));
/// # Ok(()) }
/// ```
#[derive(Branded)]
#[branded(Debug, Clone)]
pub struct SsaState<B: ModuleBrand> {
    /// The function this state is authoring, as its storable id. Every
    /// builder minted from the state must name the same function, module tag
    /// included, so a state opened in one module cannot drive a builder over
    /// another ([`IrError::SsaForeignFunction`]).
    function: crate::FunctionId<Dyn, B>,
    /// Identity every [`SsaBlock`] / variable handle this state's builders
    /// hand out is stamped with.
    id: SsaBuilderId,
    vars: Vec<VarData>,
    /// Braun `currentDef`: `(block, var) -> definition value`.
    current_def: SlotMap<(ValueSlot, VarIndex), ValueSlot>,
    /// Trivial-phi forwarding (path-compressed on read).
    resolved: SlotMap<ValueSlot, ValueSlot>,
    /// Recorded CFG edges, duplicates preserved (phi operand order).
    preds: SlotMap<ValueSlot, Vec<ValueSlot>>,
    sealed: SlotSet<ValueSlot>,
    /// Braun `filledBlocks`: blocks that have received their terminator.
    /// Populated by the terminator-building methods (`br`/`cond_br`/
    /// `switch`/`ret`/`ret_void`/`unreachable`); consulted by
    /// `switch_to_block` (reject repositioning into a filled block --
    /// `IrError::SsaBlockAlreadyFilled`) and `finish` (every created
    /// block must be filled -- `IrError::SsaUnfilledBlock`).
    filled: SlotSet<ValueSlot>,
    /// Braun `incompletePhis`: `block -> [(var index, phi value)]`.
    incomplete_phis: SlotMap<ValueSlot, Vec<(VarIndex, ValueSlot)>>,
    /// Slots of the phis this layer created and still tracks. Cycle D
    /// stores the raw slot rather than a linear
    /// [`Instruction`](crate::Instruction) handle: keeping a linear
    /// capability here is what forced `SsaState` to carry a `'ctx`, and
    /// the RAUW/erase sites re-mint the handle from the slot at the
    /// moment they need it (`Instruction::from_parts`), which is the same
    /// crate-internal move `try_remove_trivial_phi`'s erase step already
    /// made.
    created_phis: SlotSet<ValueSlot>,
    /// `phi -> declaring variable index`, populated alongside
    /// `created_phis` in `emit_operandless_phi` (the one place that
    /// KNOWS which variable a phi was created for). Lets
    /// `try_remove_trivial_phi` key strict/poison off the originating declaration
    /// directly instead of re-deriving the variable from the phi's
    /// cached type -- see that method's doc comment (D10).
    phi_var: SlotMap<ValueSlot, VarIndex>,
    /// Deterministic iteration for a future `finish()`.
    block_order: Vec<ValueSlot>,
    _b: Invariant<B>,
}

impl<B: ModuleBrand> SsaState<B> {
    /// Begin on-the-fly SSA construction for `function`.
    ///
    /// Errors with [`IrError::ForeignValueId`] if `function` belongs to a
    /// module other than `module`.
    ///
    /// Errors with [`IrError::SsaFunctionHasBlocks`] if `function`
    /// already has a body -- the layer must observe every CFG edge from
    /// birth, so grafting onto a partially-built function is rejected.
    /// This is the *only* place that check runs: re-minting a builder
    /// over an in-progress state must obviously not re-trip it.
    pub fn for_function<'ctx, R: ReturnMarker, C: Capability>(
        module: &'ctx Module<B, Unverified>,
        function: FunctionValue<'ctx, R, B, C>,
    ) -> IrResult<Self>
    where
        B: 'ctx,
    {
        // Boundary: the caller's function must belong to `module`.
        function.slot_in(module.id())?;
        if function.stored_entry_block().is_some() {
            return Err(IrError::SsaFunctionHasBlocks);
        }
        Ok(Self {
            function: function.as_dyn().id(),
            id: SsaBuilderId {
                module: module.id(),
                ordinal: module.next_ssa_builder_id()?,
            },
            vars: Vec::new(),
            current_def: SlotMap::default(),
            resolved: SlotMap::default(),
            preds: SlotMap::default(),
            sealed: SlotSet::default(),
            filled: SlotSet::default(),
            incomplete_phis: SlotMap::default(),
            created_phis: SlotSet::default(),
            phi_var: SlotMap::default(),
            block_order: Vec::new(),
            _b: core::marker::PhantomData,
        })
    }

    /// The identity stamped onto every [`SsaBlock`] and declared variable
    /// handed out by a builder over this state. Two states never share
    /// one, so a handle from another session is refused
    /// ([`IrError::SsaForeignBlock`] / [`IrError::SsaForeignVariable`]) --
    /// including a handle from a *snapshot clone*, which deliberately
    /// keeps the original's id so a restored environment still accepts
    /// the blocks it was minted with.
    #[inline]
    pub fn id(&self) -> SsaBuilderId {
        self.id
    }

    /// Number of blocks created through this state so far.
    #[inline]
    pub fn block_count(&self) -> usize {
        self.block_order.len()
    }

    /// Number of variables declared through this state so far.
    #[inline]
    pub fn variable_count(&self) -> usize {
        self.vars.len()
    }
}

/// The cache lasts only for this builder loan. A resumed cursor often
/// touches just a few blocks before it is parked again.
enum CheckedPredecessors {
    Inline([Option<ValueSlot>; 4]),
    Many(SlotSet<ValueSlot>),
}

impl CheckedPredecessors {
    fn contains(&self, slot: ValueSlot) -> bool {
        match self {
            Self::Inline(checked) => checked.contains(&Some(slot)),
            Self::Many(checked) => checked.contains(&slot),
        }
    }

    fn insert(&mut self, slot: ValueSlot) {
        match self {
            Self::Inline(checked) => {
                if let Some(empty) = checked.iter_mut().find(|entry| entry.is_none()) {
                    *empty = Some(slot);
                    return;
                }
                let mut all =
                    SlotSet::with_capacity_and_hasher(checked.len() + 1, Default::default());
                all.extend(checked.iter().flatten().copied());
                all.insert(slot);
                *self = Self::Many(all);
            }
            Self::Many(checked) => {
                checked.insert(slot);
            }
        }
    }
}

/// Cranelift-`FunctionBuilder`-style layer on top of the typed
/// [`IrBuilder`] implementing Braun et al.'s on-the-fly SSA construction
/// (sealed blocks, incomplete phis, trivial-phi elimination). See the
/// module docs for the algorithm citation and for why the insertion
/// point is *data* rather than a type-state parameter.
///
/// The builder is a short-lived working handle: it borrows the module
/// and its [`SsaState`], and holds nothing that cannot be rebuilt from
/// the two. Mint one, drive it, drop it; the session lives in the state.
///
/// [`IrBuilder`]: crate::IrBuilder
pub struct SsaBuilder<'s, 'ctx, B, F = ConstantFolder, R = Dyn>
where
    B: ModuleBrand,
    F: IrBuilderFolder<'ctx, B> + Clone,
    R: ReturnMarker,
{
    function: FunctionValue<'ctx, R, B>,
    folder: F,
    /// The cursor, as data: `None` = unpositioned. Every operation that
    /// needs an insertion point reports [`IrError::SsaUnpositioned`] when
    /// it is empty, and every terminator empties it.
    ///
    /// The payload is the positioned plain [`IrBuilder`] itself rather
    /// than a bare [`BlockId`], for one reason: it is what lets
    /// [`ins`](Self::ins) hand out a **borrow**. A borrowed positioned
    /// builder cannot reach the plain builder's `self`-consuming
    /// terminators, so an `ins()` caller structurally cannot terminate a
    /// block behind this layer's back and leave the Braun edge
    /// bookkeeping incomplete. The block id is recoverable from it at
    /// any time ([`current_block`](Self::current_block)), so nothing
    /// about "the position is data" is given up.
    ///
    /// [`IrBuilder`]: crate::IrBuilder
    cursor: SsaCursor<'s, 'ctx, B, F, R>,
    state: &'s mut SsaState<B>,
    /// Resuming a snapshot revalidates the blocks it actually touches.
    /// The builder's exclusive layout loan protects the checked sets,
    /// and `terminate` publishes its own new edges to both representations.
    /// A fresh builder knows all its blocks from construction.
    checked_predecessors: Option<CheckedPredecessors>,
    declaration_scope: u64,
    writer_revision: core::cell::Cell<u64>,
}

/// Prints the session's *position*, not its contents: which function is being
/// built, and whether the cursor is currently parked in a block. The Braun
/// state (`SsaState`) is the algorithm's incremental bookkeeping — printing
/// it would dump every variable definition in every block — and the folder is
/// a caller-supplied type with no `Debug` bound.
impl<B, F, R> core::fmt::Debug for SsaBuilder<'_, '_, B, F, R>
where
    B: ModuleBrand,
    F: for<'any> IrBuilderFolder<'any, B> + Clone,
    R: ReturnMarker,
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SsaBuilder")
            .field("function", &self.function.name())
            .field("positioned", &self.cursor.current().is_some())
            .finish()
    }
}

impl<'s, 'ctx, B: ModuleBrand + 'ctx, R: ReturnMarker> SsaBuilder<'s, 'ctx, B, ConstantFolder, R> {
    /// Mint a working builder over `state` using the default
    /// [`ConstantFolder`].
    ///
    /// `function` must be the one `state` was opened for
    /// ([`SsaState::for_function`]), otherwise
    /// [`IrError::SsaForeignFunction`]; a `function` of a module other than
    /// `key`'s module is [`IrError::ForeignValueId`]. The builder starts
    /// unpositioned; call [`switch_to_block`](Self::switch_to_block) before
    /// emitting. It holds `key` `&mut` for as long as it lives.
    pub fn for_function<C: Capability>(
        key: &'s mut crate::LayoutToken<'ctx, B>,
        function: FunctionValue<'ctx, R, B, C>,
        state: &'s mut SsaState<B>,
    ) -> IrResult<Self> {
        Self::with_folder_for_function(key, function, state, ConstantFolder)
    }
}

impl<'s, 'ctx, B, F, R> SsaBuilder<'s, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B> + Clone,
    R: ReturnMarker,
{
    /// [`for_function`](SsaBuilder::for_function) with a caller-supplied
    /// folder.
    pub fn with_folder_for_function<C: Capability>(
        key: &'s mut crate::LayoutToken<'ctx, B>,
        function: FunctionValue<'ctx, R, B, C>,
        state: &'s mut SsaState<B>,
        folder: F,
    ) -> IrResult<Self> {
        let module = key.module();
        // Boundary: the caller's function must belong to `module` — admitted
        // there and re-minted at the module's `Mutable` reference, so a
        // function of either capability names it — then it must be the
        // state's own function, compared by id so the module tag takes part.
        let function = function.admitted_at(module.capability_ref())?;
        if state.function != function.as_dyn().id() {
            return Err(IrError::SsaForeignFunction);
        }
        Ok(SsaBuilder {
            function,
            folder,
            cursor: SsaCursor::new(key),
            checked_predecessors: (!state.block_order.is_empty())
                .then_some(CheckedPredecessors::Inline([None; 4])),
            state,
            declaration_scope: module.next_ssa_builder_id()?,
            writer_revision: core::cell::Cell::new(0),
        })
    }
}

// --------------------------------------------------------------------------
// Session surface: create_block, variable declarations, seal_block
// --------------------------------------------------------------------------

impl<'s, 'ctx, B, F, R> SsaBuilder<'s, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B> + Clone,
    R: ReturnMarker,
{
    /// This session's id. Exposed for diagnostics /
    /// cross-checking; ordinary callers do not need to inspect it.
    /// Same value as [`SsaState::id`], since the identity lives in the
    /// state rather than in the (re-mintable) builder.
    #[inline]
    pub fn id(&self) -> SsaBuilderId {
        self.state.id
    }

    /// Read-only access to the session state this builder is driving.
    #[inline]
    pub fn state(&self) -> &SsaState<B> {
        self.state
    }

    /// Append a block. The FIRST created block is the entry block and is
    /// auto-Braun-sealed: entry has no predecessors by definition
    /// (`Verifier::visitFunction`), so a later branch TO it errors with
    /// [`IrError::SsaBranchToSealedBlock`] once edge-recording lands.
    pub fn create_block<Name: Into<String>>(
        &mut self,
        name: Name,
    ) -> Result<SsaBlock<R, B>, crate::NamedPublicationError> {
        let name = name.into();
        let prepared = self
            .function
            .data()
            .symbol_table
            .prepare_local_name(&name)?;
        let edit = self
            .cursor
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        let block = self.function.insert_basic_block_unchecked(
            &edit,
            crate::function::BlockPlacement::End,
            prepared,
        );
        let id = block.id();
        // Internal: the block was minted in this builder's function just above.
        let block_id = block.slot_trusting_same_module();
        if self.state.block_order.is_empty() {
            self.state.sealed.insert(block_id);
        }
        self.state.block_order.push(block_id);
        self.state.preds.entry(block_id).or_default();
        edit.complete();
        Ok(SsaBlock {
            id,
            owner: self.state.id,
        })
    }

    /// Declare a strict int variable: reading it on a def-less path is a
    /// typed error (D10).
    pub fn declare_int_var<W: StaticIntWidth, Name: Into<String>>(
        &mut self,
        name: Name,
    ) -> IntVariable<W, B> {
        let ty = W::ir_type(self.module_ref()).slot_trusting_same_module();
        self.declare_var_raw(ty, name, false).into()
    }

    /// Poison twin of [`Self::declare_int_var`]: reading on a def-less
    /// path yields `poison` (explicit opt-in, separate method per the
    /// no-bool-params rule).
    pub fn declare_int_var_poison<W: StaticIntWidth, Name: Into<String>>(
        &mut self,
        name: Name,
    ) -> IntVariable<W, B> {
        let ty = W::ir_type(self.module_ref()).slot_trusting_same_module();
        self.declare_var_raw(ty, name, true).into()
    }

    /// Runtime-width int variable. Takes the type explicitly because
    /// [`super::int_width::IntDyn`] carries no static width.
    pub fn declare_int_var_dyn<Name: Into<String>>(
        &mut self,
        ty: IntType<'ctx, super::int_width::IntDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntVariable<super::int_width::IntDyn, B>> {
        let ty = ty.slot_in(self.cursor.module().id())?;
        Ok(self.declare_var_raw(ty, name, false).into())
    }

    /// Poison twin of [`Self::declare_int_var_dyn`].
    pub fn declare_int_var_dyn_poison<Name: Into<String>>(
        &mut self,
        ty: IntType<'ctx, super::int_width::IntDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<IntVariable<super::int_width::IntDyn, B>> {
        let ty = ty.slot_in(self.cursor.module().id())?;
        Ok(self.declare_var_raw(ty, name, true).into())
    }

    /// Declare a strict float variable.
    pub fn declare_float_var<K: StaticFloatKind, Name: Into<String>>(
        &mut self,
        name: Name,
    ) -> FloatVariable<K, B> {
        let ty = K::ir_type(self.module_ref()).slot_trusting_same_module();
        self.declare_var_raw(ty, name, false).into()
    }

    /// Poison twin of [`Self::declare_float_var`].
    pub fn declare_float_var_poison<K: StaticFloatKind, Name: Into<String>>(
        &mut self,
        name: Name,
    ) -> FloatVariable<K, B> {
        let ty = K::ir_type(self.module_ref()).slot_trusting_same_module();
        self.declare_var_raw(ty, name, true).into()
    }

    /// Runtime-kind float variable. Takes the type explicitly because
    /// [`super::float_kind::FloatDyn`] carries no static kind.
    pub fn declare_float_var_dyn<Name: Into<String>>(
        &mut self,
        ty: FloatType<'ctx, super::float_kind::FloatDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatVariable<super::float_kind::FloatDyn, B>> {
        let ty = ty.slot_in(self.cursor.module().id())?;
        Ok(self.declare_var_raw(ty, name, false).into())
    }

    /// Poison twin of [`Self::declare_float_var_dyn`].
    pub fn declare_float_var_dyn_poison<Name: Into<String>>(
        &mut self,
        ty: FloatType<'ctx, super::float_kind::FloatDyn, B, impl Capability>,
        name: Name,
    ) -> IrResult<FloatVariable<super::float_kind::FloatDyn, B>> {
        let ty = ty.slot_in(self.cursor.module().id())?;
        Ok(self.declare_var_raw(ty, name, true).into())
    }

    /// Declare a strict pointer variable in the default address space
    /// (addrspace 0).
    pub fn declare_pointer_var<Name: Into<String>>(
        &mut self,
        name: Name,
    ) -> PointerVariable<crate::Space<0>, B> {
        let ty = self
            .cursor
            .module()
            .ptr_type_in::<0>()
            .slot_trusting_same_module();
        self.declare_var_raw(ty, name, false).into()
    }

    /// Poison twin of [`Self::declare_pointer_var`].
    pub fn declare_pointer_var_poison<Name: Into<String>>(
        &mut self,
        name: Name,
    ) -> PointerVariable<crate::Space<0>, B> {
        let ty = self
            .cursor
            .module()
            .ptr_type_in::<0>()
            .slot_trusting_same_module();
        self.declare_var_raw(ty, name, true).into()
    }

    /// Declare a strict pointer variable in a caller-specified address
    /// space, keeping the type's address-space marker.
    pub fn declare_pointer_var_in_addrspace<A: AddrSpace, Name: Into<String>>(
        &mut self,
        ty: PointerType<'ctx, A, B, impl Capability>,
        name: Name,
    ) -> IrResult<PointerVariable<A, B>> {
        let ty = ty.slot_in(self.cursor.module().id())?;
        Ok(self.declare_var_raw(ty, name, false).into())
    }

    /// Poison twin of [`Self::declare_pointer_var_in_addrspace`].
    pub fn declare_pointer_var_in_addrspace_poison<A: AddrSpace, Name: Into<String>>(
        &mut self,
        ty: PointerType<'ctx, A, B, impl Capability>,
        name: Name,
    ) -> IrResult<PointerVariable<A, B>> {
        let ty = ty.slot_in(self.cursor.module().id())?;
        Ok(self.declare_var_raw(ty, name, true).into())
    }

    /// Shared declare-slot helper: pushes a `VarData` and returns a
    /// same-shaped [`VarHandle`]. Each public `declare_*` method above
    /// narrows the handle into its own phantom shape via `Into`, since
    /// `IntVariable`/`FloatVariable`/`PointerVariable` have different
    /// phantom fields (the pointer variant has none).
    fn declare_var_raw<Name: Into<String>>(
        &mut self,
        ty: TypeSlot,
        name: Name,
        poison_on_undef: bool,
    ) -> VarHandle<B> {
        let index = VarIndex {
            slot: self.state.vars.len(),
            scope: self.declaration_scope,
        };
        self.state.vars.push(VarData {
            scope: index.scope,
            ty,
            name: name.into(),
            poison_on_undef,
        });
        VarHandle {
            index,
            owner: self.state.id,
            ty,
            _b: core::marker::PhantomData,
        }
    }

    /// The session's module at [`Mutable`](crate::Mutable): an `SsaBuilder`
    /// holds the `&Module<B, Unverified>` it was minted from, so its own
    /// reference carries that module's authority.
    #[inline]
    fn module_ref(&self) -> ModuleRef<'ctx, B> {
        self.cursor.module().capability_ref()
    }

    /// The SSA layer's boundary for a caller's block: it must come from this
    /// session ([`IrError::SsaForeignBlock`]), and only then is its slot read.
    /// The session id carries the module ([`SsaBuilderId`]), so a block this
    /// admits was minted by this session, in this builder's module.
    fn admit_block(&self, block: &SsaBlock<R, B>) -> IrResult<ValueSlot> {
        if block.owner != self.state.id {
            return Err(IrError::SsaForeignBlock);
        }
        // BlockId::slot_in has checked both coherence and liveness.
        let slot = block.id.slot_in(self.module_ref())?;
        self.require_membership(slot)?;
        Ok(slot)
    }

    fn require_block(&self, slot: ValueSlot) -> IrResult<()> {
        self.module_ref().require_live(slot)?;
        self.require_membership(slot)
    }

    fn require_membership(&self, slot: ValueSlot) -> IrResult<()> {
        if !self.state.preds.contains_key(&slot)
            || !self.function.data().basic_blocks.borrow().contains(slot)
        {
            return Err(IrError::SsaForeignBlock);
        }
        Ok(())
    }

    /// A clone can predate an edge published by another builder. In
    /// particular, simplifying a PHI from an incomplete predecessor list
    /// could replace all its users and retire a still-needed identity.
    fn require_predecessors(&mut self, slot: ValueSlot) -> IrResult<()> {
        let module = self.module_ref();
        let Some(checked) = &mut self.checked_predecessors else {
            return Ok(());
        };
        if checked.contains(slot) {
            return Ok(());
        }
        let recorded = self
            .state
            .preds
            .get(&slot)
            .ok_or(IrError::SsaForeignBlock)?;
        let block = BasicBlock::<Dyn, Unterminated, B>::from_parts(
            slot,
            module,
            module.live_value_data(slot)?.ty,
        );
        // A splice can remove a return without changing any predecessor
        // edge. Only this loan's own terminator publication is conclusive.
        if self.state.filled.contains(&slot) && block.terminator_slot().is_none() {
            return Err(IrError::SsaUnfilledBlock {
                block: block_name(module, slot),
            });
        }
        if !crate::cfg::predecessors_match(block.to_erased(), recorded) {
            return Err(IrError::SsaPredecessorsChanged);
        }
        checked.insert(slot);
        Ok(())
    }

    /// Snapshots share a session ID. Check the declaration itself before
    /// indexing the current state or interpreting a cached typed definition.
    fn check_owner_var(&self, owner: SsaBuilderId, index: VarIndex) -> IrResult<()> {
        if owner != self.state.id
            || self
                .state
                .vars
                .get(index.slot)
                .is_none_or(|var| var.scope != index.scope)
        {
            return Err(IrError::SsaForeignVariable);
        }
        self.cursor.module().core_ref().require_coherent()
    }

    fn admit_definition(&self, slot: ValueSlot) -> IrResult<()> {
        let module = self.module_ref();
        let data = module.live_value_data(slot)?;
        Value::from_parts(slot, module, data.ty)
            .require_operand_owner(self.function.slot_trusting_same_module())
    }

    /// Braun `sealBlock`: the predecessor set is complete; complete this
    /// block's incomplete phis. A resumed builder refuses a changed
    /// predecessor set ([`IrError::SsaPredecessorsChanged`]) before
    /// sealing the block or consuming pending PHIs.
    pub fn seal_block(&mut self, block: SsaBlock<R, B>) -> IrResult<()> {
        let block_id = self.admit_block(&block)?;
        if self.state.sealed.contains(&block_id)
            && !self.state.incomplete_phis.contains_key(&block_id)
        {
            return Err(IrError::SsaBlockAlreadySealed {
                block: block_name(self.module_ref(), block_id),
            });
        }
        self.complete_block(block_id)
    }

    // Keep completed phis. A refused declaration and any later ones are
    // still pending, so a retry never adds a second copy of an incoming.
    fn complete_block(&mut self, block_id: ValueSlot) -> IrResult<()> {
        self.require_predecessors(block_id)?;
        let mut pending = self
            .state
            .incomplete_phis
            .remove(&block_id)
            .unwrap_or_default();
        self.state.sealed.insert(block_id);
        pending.reverse();
        while let Some(&(var, phi)) = pending.last() {
            if let Err(error) = self.add_phi_operands(var, phi, block_id) {
                if !self.state.created_phis.contains(&phi) {
                    pending.pop();
                }
                if !pending.is_empty() {
                    pending.reverse();
                    self.state
                        .incomplete_phis
                        .entry(block_id)
                        .or_default()
                        .extend(pending);
                }
                return Err(error);
            }
            pending.pop();
        }
        Ok(())
    }
}

// --------------------------------------------------------------------------
// Cursor: switch_to_block, ins, current_block, finish
// --------------------------------------------------------------------------

impl<'s, 'ctx, B, F, R> SsaBuilder<'s, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B> + Clone,
    R: ReturnMarker,
{
    /// Move the cursor to the end of `block`.
    ///
    /// Unlike the pre-cycle-D shape this does not change the builder's
    /// *type* -- the position is data. "Terminate the block you are in
    /// before moving on" is therefore a runtime law here rather than a
    /// static one, enforced by the same [`IrError::SsaBlockAlreadyFilled`]
    /// this method has always raised for an already-terminated target,
    /// plus `finish`'s [`IrError::SsaUnfilledBlock`] sweep for a block
    /// abandoned half-built. See the module docs for why the SSA layer --
    /// and only the SSA layer -- makes that trade.
    pub fn switch_to_block(&mut self, block: SsaBlock<R, B>) -> IrResult<()> {
        let block_id = self.admit_block(&block)?;
        if self.state.filled.contains(&block_id) {
            return Err(IrError::SsaBlockAlreadyFilled {
                block: block_name(self.module_ref(), block_id),
            });
        }
        // `position_at_end_dyn` re-derives the plain builder's linear
        // insertion token from the id and re-checks that the block is
        // still open, so the strict builder's own guarantee is enforced
        // at every reposition rather than assumed from a token this
        // layer had been hoarding.
        self.cursor.position(block.id, self.folder.clone())
    }

    /// `true` while the cursor names a block.
    #[inline]
    pub fn is_positioned(&self) -> bool {
        self.cursor.current().is_some()
    }

    /// Clear the cursor without emitting anything. The block keeps its
    /// (unfilled) status, so `finish` will still insist on a terminator
    /// for it.
    #[inline]
    pub fn clear_position(&mut self) {
        drop(self.cursor.clear());
    }

    /// Seal every remaining unsealed block (draining their incomplete
    /// phis via the private `add_phi_operands` engine step, exactly as
    /// [`Self::seal_block`] would), then require every created block to
    /// have been filled (received a terminator).
    ///
    /// Consuming `self` releases the borrow on the [`SsaState`]. A
    /// builder that is still positioned when `finish` runs is sitting in
    /// a block with no terminator, which is exactly the
    /// [`IrError::SsaUnfilledBlock`] case -- reported up front so the
    /// error names the block the caller was mid-way through rather than
    /// whichever unfilled block happens to come first in creation order.
    pub fn finish(mut self) -> IrResult<()> {
        self.cursor.module().core_ref().require_coherent()?;
        if let Some(open) = self
            .cursor
            .current()
            .map(|b| b.insert_block().slot_trusting_same_module())
        {
            return Err(IrError::SsaUnfilledBlock {
                block: block_name(self.module_ref(), open),
            });
        }
        for block_id in self.state.block_order.clone() {
            self.require_block(block_id)?;
            self.require_predecessors(block_id)?;
            if !self.state.sealed.contains(&block_id)
                || self.state.incomplete_phis.contains_key(&block_id)
            {
                self.complete_block(block_id)?;
            }
        }
        for block_id in &self.state.block_order {
            if !self.state.filled.contains(block_id) {
                return Err(IrError::SsaUnfilledBlock {
                    block: block_name(self.module_ref(), *block_id),
                });
            }
        }
        Ok(())
    }
}

// --------------------------------------------------------------------------
// Positioned surface: ins, current_block, def/use, terminators
// --------------------------------------------------------------------------

impl<'s, 'ctx, B, F, R> SsaBuilder<'s, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B> + Clone,
    R: ReturnMarker,
{
    /// The full existing typed instruction surface, cranelift-style:
    /// `b.ins()?.int_mul(a, b, "x")?`.
    ///
    /// The `&`-return makes the plain
    /// [`IrBuilder`](super::ir_builder::IrBuilder)'s self-consuming
    /// methods (terminators, repositioning) structurally unreachable
    /// through this handle -- the `SsaBuilder` never surrenders its
    /// positioned builder, which keeps its CFG bookkeeping (edges/fill
    /// state) complete. Reaching a terminator or a reposition requires
    /// going through this type's own terminator methods below, each of
    /// which records the bookkeeping the inner call alone would skip.
    ///
    /// What *did* change in cycle D is only the failure mode: an
    /// unpositioned builder used to be a different type (so this was an
    /// `E0599`), and now reports [`IrError::SsaUnpositioned`].
    ///
    /// The positioned builder borrows the session until its last use.
    /// Finish using it before borrowing the session's cursor again.
    ///
    /// ```compile_fail,E0499
    /// use llvmkit_ir::{DynBrand, IrResult, SsaBuilder};
    /// fn overlap(builder: &mut SsaBuilder<'_, '_, DynBrand>) -> IrResult<()> {
    ///     let first = builder.ins()?;
    ///     let _second = builder.ins()?;
    ///     let _ = first.insert_block();
    ///     Ok(())
    /// }
    /// ```
    pub fn ins(
        &mut self,
    ) -> IrResult<&super::ir_builder::IrBuilder<'ctx, 'ctx, B, F, PositionedAtEnd, R>> {
        self.positioned()
    }

    fn positioned(
        &self,
    ) -> IrResult<&super::ir_builder::IrBuilder<'ctx, 'ctx, B, F, PositionedAtEnd, R>> {
        self.cursor.module().core_ref().require_coherent()?;
        self.cursor.current().ok_or(IrError::SsaUnpositioned)
    }

    /// The block the cursor names, as a copyable [`SsaBlock`] handle
    /// (usable as a branch target / phi predecessor elsewhere in this
    /// session's surface). [`IrError::SsaUnpositioned`] when the cursor
    /// is empty.
    pub fn current_block(&self) -> IrResult<SsaBlock<R, B>> {
        Ok(SsaBlock {
            id: self.positioned()?.insert_block().id(),
            owner: self.state.id,
        })
    }

    /// [`ValueSlot`] of the block the cursor names -- the Braun engine's
    /// block key.
    #[inline]
    fn current_block_id(&self) -> IrResult<ValueSlot> {
        Ok(self
            .positioned()?
            .insert_block()
            .slot_trusting_same_module())
    }

    /// Braun `writeVariable`: pure bookkeeping, no IR emitted.
    ///
    /// D11: the engine's trivial-phi RAUW (`try_remove_trivial_phi`)
    /// assumes every value ever written for a variable shares that
    /// variable's pinned `ty`. This is the one seam where an external
    /// value enters `current_def`, so it is where that invariant is
    /// established -- for **every** marker, static ones included.
    ///
    /// A static `W` does not establish it by itself. `IntoIntValue<W>` is
    /// the *identity* on `IntValue<W>` (`int_width.rs`), so the lift adds
    /// no check of its own, and the crate-internal
    /// `IntValue::from_value_unchecked` mints an `IntValue<W>` without
    /// consulting the payload's real type. An in-crate caller can
    /// therefore hand a handle whose IR type contradicts `W` straight to
    /// this method. Keying the check on `W::static_bits().is_none()`
    /// would trust the very claim it exists to verify -- the caller's word
    /// that `W` matches the payload -- so the check is unconditional
    /// (`def_int_var_rejects_forged_static_width_handle` locks the static
    /// half; `tests/ssa_builder.rs`'s `dyn_int_var_wrong_width_def_rejected`
    /// the dyn one).
    ///
    /// No false rejections at a static `W`: [`Self::declare_int_var`]
    /// pins `var.ty` to `W::ir_type(..)`, and types are interned by width
    /// (`llvm_context.rs` memoizes `int_type(bits)`), so a correctly typed
    /// value always compares equal. For a dyn-declared `var`
    /// ([`Self::declare_int_var_dyn`], `W = IntDyn`) the marker proves
    /// only "some integer width" while `var.ty` names the actual one --
    /// `IntoIntValue<IntDyn>` happily lifts a DIFFERENT width than `var.ty`
    /// pins, which is the case this check was originally written for.
    pub fn def_int_var<W: IntWidth, V>(&mut self, var: IntVariable<W, B>, value: V) -> IrResult<()>
    where
        V: IntoIntValue<'ctx, W, B>,
    {
        self.check_owner_var(var.owner, var.index)?;
        let v = value.into_int_value(self.module_ref())?;
        super::r#type::Type::new(var.ty, self.module_ref()).require_match(v.as_erased().ty())?;
        let block = self.current_block_id()?;
        let slot = v.slot_trusting_same_module();
        self.admit_definition(slot)?;
        self.write_variable(var.index, block, slot);
        Ok(())
    }

    /// Braun `readVariable`; the result type reflects the declared
    /// variable (D4), sound because every writer of this variable's
    /// `current_def` entries was type-checked against `var.ty` at
    /// `def_int_var` time, at every marker -- see that method's doc
    /// comment for the full argument.
    pub fn use_int_var<W: IntWidth>(
        &mut self,
        var: IntVariable<W, B>,
    ) -> IrResult<IntValue<'ctx, W, B>> {
        self.check_owner_var(var.owner, var.index)?;
        let block = self.current_block_id()?;
        let id = self.read_variable_in(var.index, block)?;
        let value = Value::from_parts(id, self.module_ref(), var.ty);
        Ok(IntValue::from_value_unchecked(value))
    }

    /// Float twin of [`Self::def_int_var`]; see that method's doc comment
    /// for the full type-check rationale, which mirrors here exactly --
    /// including its reason for checking every marker rather than only the
    /// erased `FloatDyn` one: `FloatValue::from_value_unchecked` forges a
    /// static `K` just as freely as `IntValue`'s does a static `W`, and
    /// `IntoFloatValue<K>` is likewise the identity on `FloatValue<K>`
    /// (`def_float_var_rejects_forged_static_kind_handle` locks the static
    /// half).
    pub fn def_float_var<K: FloatKind, V>(
        &mut self,
        var: FloatVariable<K, B>,
        value: V,
    ) -> IrResult<()>
    where
        V: IntoFloatValue<'ctx, K, B>,
    {
        self.check_owner_var(var.owner, var.index)?;
        let v = value.into_float_value(self.module_ref())?;
        super::r#type::Type::new(var.ty, self.module_ref()).require_match(Typed::ty(v))?;
        let block = self.current_block_id()?;
        let slot = v.slot_trusting_same_module();
        self.admit_definition(slot)?;
        self.write_variable(var.index, block, slot);
        Ok(())
    }

    /// Float twin of [`Self::use_int_var`].
    pub fn use_float_var<K: FloatKind>(
        &mut self,
        var: FloatVariable<K, B>,
    ) -> IrResult<FloatValue<'ctx, K, B>> {
        self.check_owner_var(var.owner, var.index)?;
        let block = self.current_block_id()?;
        let id = self.read_variable_in(var.index, block)?;
        let value = Value::from_parts(id, self.module_ref(), var.ty);
        Ok(FloatValue::from_value_unchecked(value))
    }

    /// Pointer twin of [`Self::def_int_var`]. A pointer variable keeps its
    /// address space in `var.ty` (`declare_pointer_var_in_addrspace`) and in
    /// its marker `A`, and `V::Space = A` holds the value to that marker by
    /// type. A `SpaceDyn` variable's marker says nothing, so the check stays
    /// unconditional, for the same reason the int and float sides are:
    /// a `TypeSlot` equality compare is negligible next to the rest of the
    /// work, and skipping it would silently accept a wrong-address-space
    /// write. Honest rather than optimised.
    ///
    /// A drift here reports [`IrError::AddressSpaceMismatch`], not the
    /// `TypeMismatch { expected: Pointer, got: Pointer }` that
    /// [`TypeKindLabel`](crate::TypeKindLabel)'s single, address-space-less
    /// `Pointer` variant would otherwise force -- the pointer analogue of
    /// the int side's `OperandWidthMismatch`, and the reason this seam can
    /// now share `Type::require_match` with its twins instead of spelling
    /// its own compare (`pointer_var_wrong_addrspace_def_rejected`,
    /// `tests/ssa_builder.rs`, names both address spaces).
    pub fn def_pointer_var<A: AddrSpace, V>(
        &mut self,
        var: PointerVariable<A, B>,
        value: V,
    ) -> IrResult<()>
    where
        V: IntoPointerValue<'ctx, B, Space = A>,
    {
        self.check_owner_var(var.owner, var.index)?;
        let v = value.into_pointer_value(self.module_ref())?;
        super::r#type::Type::new(var.ty, self.module_ref()).require_match(Typed::ty(v))?;
        let block = self.current_block_id()?;
        let slot = v.slot_trusting_same_module();
        self.admit_definition(slot)?;
        self.write_variable(var.index, block, slot);
        Ok(())
    }

    /// Pointer twin of [`Self::use_int_var`].
    pub fn use_pointer_var<A: AddrSpace>(
        &mut self,
        var: PointerVariable<A, B>,
    ) -> IrResult<PointerValue<'ctx, A, B>> {
        self.check_owner_var(var.owner, var.index)?;
        let block = self.current_block_id()?;
        let id = self.read_variable_in(var.index, block)?;
        let value = Value::from_parts(id, self.module_ref(), var.ty);
        Ok(PointerValue::from_value_unchecked(value))
    }

    // ---- Terminators ----
    //
    // A sealed block's predecessor set is final. Auto-sealing the entry
    // also enforces Verifier::visitFunction's entry predecessor rule.
    fn admit_target(&self, dest: &SsaBlock<R, B>) -> IrResult<ValueSlot> {
        let dest_id = self.admit_block(dest)?;
        if self.state.sealed.contains(&dest_id) {
            return Err(IrError::SsaBranchToSealedBlock {
                block: block_name(self.module_ref(), dest_id),
            });
        }
        Ok(dest_id)
    }

    // Reserve the write before consuming the cursor. The same guard covers
    // insertion and Braun's predecessor list, including duplicate edges.
    fn terminate(&mut self, kind: InstructionKindData) -> IrResult<()> {
        let targets = crate::cfg::kind_successor_ids(&kind);
        for &target in &targets {
            self.require_predecessors(target)?;
        }
        let cursor = self.positioned()?;
        let src = cursor.insert_block().slot_trusting_same_module();
        let edit = self
            .cursor
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        cursor.link_ssa_terminator(&edit, kind);
        for target in targets {
            self.state.preds.entry(target).or_default().push(src);
        }
        self.state.filled.insert(src);
        let consumed = self.cursor.clear();
        edit.complete();
        // A custom folder can have its own Drop implementation.
        drop(consumed);
        Ok(())
    }

    /// Produce `br label %dest`. Mirrors `IRBuilder::CreateBr`.
    pub fn br(&mut self, dest: SsaBlock<R, B>) -> IrResult<()> {
        self.terminate(InstructionKindData::Br(BranchInstData {
            kind: crate::publication_cell::PublicationStorage::new(BranchKind::Unconditional(
                self.admit_target(&dest)?,
            )),
        }))
    }

    /// Produce `br i1 <cond>, label %then, label %else`. Mirrors
    /// `IRBuilder::CreateCondBr`. Records the then-edge before the
    /// else-edge -- a phi at a block reachable from both arms sees its
    /// incoming operands added in the same order once each predecessor
    /// is later completed.
    pub fn cond_br<C>(
        &mut self,
        cond: C,
        then_dest: SsaBlock<R, B>,
        else_dest: SsaBlock<R, B>,
    ) -> IrResult<()>
    where
        C: IntoIntValue<'ctx, bool, B>,
    {
        let then_bb = self.admit_target(&then_dest)?;
        let else_bb = self.admit_target(&else_dest)?;
        self.positioned()?;
        let cond = cond
            .into_int_value(self.module_ref())?
            .slot_in(self.cursor.module().id())?;
        self.admit_definition(cond)?;
        self.terminate(InstructionKindData::Br(BranchInstData {
            kind: crate::publication_cell::PublicationStorage::new(BranchKind::Conditional {
                cond: crate::publication_cell::PublicationCell::new(cond),
                then_bb,
                else_bb,
            }),
        }))
    }

    /// Produce `switch <cond>, label %default [ <case> label %dest ... ]`.
    /// Mirrors `IRBuilder::CreateSwitch` and `SwitchInst::addCase`.
    /// The complete payload is checked before publishing the switch.
    ///
    /// Edges are recorded per case OCCURRENCE, duplicates preserved:
    /// the default counts once, and each entry in `cases` counts once
    /// more, even if two entries target the SAME block -- matching
    /// `crate::cfg::FunctionCfg`'s switch successor list (default, then
    /// every case target in order, no deduplication), which is exactly
    /// what the verifier's `build_predecessors` counts phi incoming
    /// entries against ("entry-count must equal predecessor-count with
    /// multiplicity").
    ///
    /// The shared width marker `W` catches static mismatches. Dynamic
    /// width, owner and liveness checks apply to every lifted case. An
    /// integer may name only one case, even if the destinations agree.
    pub fn switch<W, V, C, Cases>(
        &mut self,
        cond: V,
        default_dest: SsaBlock<R, B>,
        cases: Cases,
    ) -> IrResult<()>
    where
        W: IntWidth,
        V: IntoIntValue<'ctx, W, B>,
        Cases: IntoIterator<Item = (C, SsaBlock<R, B>)>,
        C: IntoConstantInt<'ctx, W, B>,
        Result<ConstantIntValue<'ctx, W, B>, C::Error>: IntoIrResult<ConstantIntValue<'ctx, W, B>>,
    {
        let default = self.admit_target(&default_dest)?;
        let cond = cond.into_int_value(self.module_ref())?;
        cond.as_erased()
            .require_operand_owner(self.function.slot_trusting_same_module())?;
        let cond_ty = cond.ty();
        let mut payload = SwitchInstData::new(cond.slot_trusting_same_module(), default);
        let mut seen = SlotSet::default();
        *payload.cases.get_mut() = cases
            .into_iter()
            .map(|(case_value, target)| {
                let target = self.admit_target(&target)?;
                let lifted = case_value.into_constant_int(cond_ty).into_ir_result()?;
                let value = lifted.slot_in(self.cursor.module().id())?;
                if W::static_bits().is_none() {
                    cond_ty.as_type().require_match(lifted.ty().as_type())?;
                }
                // Each live integer constant has one slot in its owner.
                if !seen.insert(value) {
                    return Err(IrError::DuplicateSwitchCase);
                }
                Ok((crate::publication_cell::PublicationCell::new(value), target))
            })
            .collect::<IrResult<Vec<_>>>()?;
        crate::instr_types::HungOffOperands::Switch
            .require_room(0, payload.cases.get_mut().len())?;
        self.terminate(InstructionKindData::Switch(payload))
    }

    /// Produce `ret <value>`. Mirrors `IRBuilder::CreateRet`. Records no
    /// edges -- a `ret` has no successors.
    pub fn ret<V>(&mut self, value: V) -> IrResult<()>
    where
        V: IntoReturnValue<'ctx, R, B>,
    {
        self.positioned()?;
        let value = super::ir_builder::admit_return::<R, _, _>(value, self.module_ref(), || {
            Ok(self.function.return_type())
        })?;
        value.require_operand_owner(self.function.slot_trusting_same_module())?;
        let slot = value.slot_trusting_same_module();
        self.terminate(InstructionKindData::Ret(ReturnOpData::new(Some(slot))))
    }

    /// Produce `unreachable`. Mirrors `IRBuilder::CreateUnreachable`.
    /// Records no edges. An empty cursor or failed publication refuses the write.
    pub fn unreachable(&mut self) -> IrResult<()> {
        self.terminate(InstructionKindData::Unreachable(UnreachableInstData))
    }
}

impl<'s, 'ctx, B, F> SsaBuilder<'s, 'ctx, B, F, ()>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B> + Clone,
{
    /// Produce `ret void`. Mirrors `IRBuilder::CreateRetVoid`. Gated on
    /// the builder's return marker being statically `()`, matching the
    /// inner builder's own `ret_void` split (a [`Dyn`]-marker
    /// builder's `ret_void` would need a runtime parent-function check;
    /// no such builder shape is reachable here since `R = ()` is fixed
    /// by this impl block).
    pub fn ret_void(&mut self) -> IrResult<()> {
        self.terminate(InstructionKindData::Ret(ReturnOpData::new(None)))
    }
}

/// Shared field layout produced by [`SsaBuilder::declare_var_raw`]; each
/// public `IntVariable`/`FloatVariable`/`PointerVariable` constructor
/// below narrows this into its own phantom shape.
struct VarHandle<B: ModuleBrand> {
    index: VarIndex,
    owner: SsaBuilderId,
    ty: TypeSlot,
    _b: Invariant<B>,
}

impl<A: AddrSpace, B: ModuleBrand> From<VarHandle<B>> for PointerVariable<A, B> {
    #[inline]
    fn from(h: VarHandle<B>) -> Self {
        PointerVariable {
            index: h.index,
            owner: h.owner,
            ty: h.ty,
            _a: core::marker::PhantomData,
            _b: core::marker::PhantomData,
        }
    }
}

impl<W: IntWidth, B: ModuleBrand> From<VarHandle<B>> for IntVariable<W, B> {
    #[inline]
    fn from(h: VarHandle<B>) -> Self {
        IntVariable {
            index: h.index,
            owner: h.owner,
            ty: h.ty,
            _b: core::marker::PhantomData,
            _w: core::marker::PhantomData,
        }
    }
}

impl<K: FloatKind, B: ModuleBrand> From<VarHandle<B>> for FloatVariable<K, B> {
    #[inline]
    fn from(h: VarHandle<B>) -> Self {
        FloatVariable {
            index: h.index,
            owner: h.owner,
            ty: h.ty,
            _b: core::marker::PhantomData,
            _k: core::marker::PhantomData,
        }
    }
}

// The Braun engine (private)
// --------------------------------------------------------------------------
//
// Faithful port of the paper's four procedures (`writeVariable`,
// `readVariable`/`readVariableRecursive`, `addPhiOperands`,
// `tryRemoveTrivialPhi`), plus the head-insertion helper
// (`emit_operandless_phi`) and the trivial-phi forwarding lookup
// (`resolve`) that the paper describes as replacing every use of the
// removed phi with the value it forwarded to.
//
// Recursion shape: `read_variable_in` chases a chain of single-predecessor
// blocks *iteratively* (the `loop { ... block = *pred ... }` below), so
// that path never grows the Rust call stack. The two procedures that *do*
// recurse -- `add_phi_operands` (via `read_variable_in` on a multi-pred
// block) and `try_remove_trivial_phi` (into other layer-created phis whose
// operand list became trivial as a side effect) -- are bounded by
// construction: each phi is created at most once per (block, var) pair
// (`emit_operandless_phi` records the fresh PHI as the block's current
// definition, breaking cycles per the paper's "mark" step), and
// `try_remove_trivial_phi` only re-examines phis already present in
// `created_phis`, a strictly shrinking set (each successful removal pops
// its entry before recursing into its users). So recursion depth is
// bounded by the number of blocks in the function, which is itself
// bounded by available memory -- there is no pathological input that
// grows this past a reasonable native stack.
impl<'s, 'ctx, B, F, R> SsaBuilder<'s, 'ctx, B, F, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B> + Clone,
    R: ReturnMarker,
{
    /// Braun `writeVariable`.
    fn write_variable(&mut self, var: VarIndex, block: ValueSlot, value: ValueSlot) {
        self.state.current_def.insert((block, var), value);
    }

    /// Braun `readVariable` + `readVariableRecursive`, restated
    /// iteratively for the single-predecessor chase.
    ///
    /// D11: the paper ends EVERY `readVariableRecursive` branch with
    /// `writeVariable(variable, block, val)` -- including the
    /// single-predecessor case -- memoizing the resolved value at each
    /// block the chase passed through. `chased` accumulates those
    /// intermediate blocks (never the origin block itself, which either
    /// already had a `current_def` hit -- nothing to write -- or is about
    /// to receive its OWN fresh entry via `emit_operandless_phi`
    /// below); whichever branch below resolves the read writes the same
    /// resolved id back to every block in `chased` before returning, so a
    /// second read from any point on the chain is O(1) instead of
    /// re-chasing the whole straight-line run.
    fn read_variable_in(&mut self, var: VarIndex, mut block: ValueSlot) -> IrResult<ValueSlot> {
        let mut chased: Vec<ValueSlot> = Vec::new();
        loop {
            self.require_block(block)?;
            self.require_predecessors(block)?;
            if self.state.sealed.contains(&block) && self.state.incomplete_phis.contains_key(&block)
            {
                self.complete_block(block)?;
            }
            if let Some(v) = self.state.current_def.get(&(block, var)) {
                let resolved = self.resolve(*v);
                self.admit_definition(resolved)?;
                self.memoize_chase(var, &chased, resolved);
                return Ok(resolved);
            }
            if !self.state.sealed.contains(&block) {
                // Incomplete CFG: operandless phi at the head, completed
                // once the block is sealed (see `Self::seal_block`).
                let phi = self.emit_operandless_phi(var, block)?;
                self.memoize_chase(var, &chased, phi);
                return Ok(phi);
            }
            let preds = self
                .state
                .preds
                .get(&block)
                .map(Vec::as_slice)
                .unwrap_or_default();
            match preds {
                [] => {
                    let resolved = self.undefined_read(var, block)?;
                    self.memoize_chase(var, &chased, resolved);
                    return Ok(resolved);
                }
                [pred] => {
                    // A revisit means the chase entered a CLOSED cycle of
                    // sealed single-pred blocks with no def anywhere on it
                    // -- only constructible in an unreachable region (any
                    // cycle reachable from entry has a >=2-pred block that
                    // breaks the chase via its operandless phi). Braun's
                    // recursion diverges on this input too; route it to the
                    // undefined-read handling instead of chasing forever.
                    if chased.contains(&block) {
                        let resolved = self.undefined_read(var, block)?;
                        self.memoize_chase(var, &chased, resolved);
                        return Ok(resolved);
                    }
                    // Single-pred chase: no phi needed at `block` itself,
                    // but `block` is now part of the chain whose resolved
                    // value will be memoized once the chase terminates.
                    chased.push(block);
                    block = *pred;
                }
                _ => {
                    let phi = self.emit_operandless_phi(var, block)?;
                    self.complete_block(block)?;
                    let resolved = self.resolve(phi);
                    self.memoize_chase(var, &chased, resolved);
                    return Ok(resolved);
                }
            }
        }
    }

    /// Write `resolved` back into `current_def` for every block the
    /// single-predecessor chase passed through, per `read_variable_in`'s
    /// doc comment. `chased` never contains the block that actually
    /// produced `resolved` (that block already has its own correct
    /// `current_def`/`incomplete_phis` entry from the branch above), so
    /// every write here is a genuinely new memoization rather than a
    /// redundant overwrite.
    fn memoize_chase(&mut self, var: VarIndex, chased: &[ValueSlot], resolved: ValueSlot) {
        for &block in chased {
            self.write_variable(var, block, resolved);
        }
    }

    /// Re-admit a PHI from stored state before touching its incoming list.
    /// The original builder may have retired it since this snapshot.
    fn admit_phi(
        &self,
        phi: ValueSlot,
    ) -> IrResult<(ValueSlot, &'ctx crate::instr_types::PhiData)> {
        self.admit_definition(phi)?;
        let data = self.module_ref().value_data(phi);
        let crate::value::ValueKindData::Instruction(inst) = &data.kind else {
            return Err(IrError::ValueIdKindMismatch);
        };
        let crate::instruction::InstructionKindData::Phi(payload) = &inst.kind else {
            return Err(IrError::ValueIdKindMismatch);
        };
        Ok((
            inst.parent.get().ok_or(IrError::InstructionHasNoParent)?,
            payload,
        ))
    }

    /// Resolve predecessor reads before publishing any incoming edges.
    /// A later read can simplify an earlier PHI, so follow forwarding again
    /// after the recursive calls have finished.
    fn add_phi_operands(
        &mut self,
        var: VarIndex,
        phi: ValueSlot,
        block: ValueSlot,
    ) -> IrResult<ValueSlot> {
        let (parent, payload) = self.admit_phi(phi)?;
        if parent != block {
            return Err(IrError::SsaForeignBlock);
        }
        if !payload.incoming.borrow().is_empty() {
            return Err(IrError::SsaBlockAlreadySealed {
                block: block_name(self.module_ref(), block),
            });
        }
        let preds = self.state.preds.get(&block).cloned().unwrap_or_default();
        let mut incoming = Vec::with_capacity(preds.len());
        for pred in preds {
            let operand = self.read_variable_in(var, pred)?;
            incoming.push((operand, pred));
        }
        self.try_remove_trivial_phi(phi, Some(incoming))
    }

    /// Braun `tryRemoveTrivialPhi`. Complete a pending PHI or revisit an
    /// existing user after a replacement. A trivial PHI needs only the
    /// replacement and unlink, with the same guard covering both.
    fn try_remove_trivial_phi(
        &mut self,
        phi: ValueSlot,
        pending: Option<Vec<(ValueSlot, ValueSlot)>>,
    ) -> IrResult<ValueSlot> {
        let (block, payload) = self.admit_phi(phi)?;
        self.require_predecessors(block)?;
        let fresh = pending.is_some();
        let mut incoming = pending.unwrap_or_else(|| {
            payload
                .incoming
                .borrow()
                .iter()
                .map(|(value, pred)| (value.get(), *pred))
                .collect()
        });
        let mut same = None;
        let mut distinct = false;
        for (op, pred) in &mut incoming {
            self.require_block(*pred)?;
            *op = self.resolve(*op);
            self.admit_definition(*op)?;
            if *op != phi {
                distinct |= same.is_some_and(|first| first != *op);
                same = Some(*op);
            }
        }
        if distinct {
            if fresh {
                crate::instr_types::HungOffOperands::Phi.require_room(0, incoming.len())?;
                let edit = self
                    .cursor
                    .publication_authority()
                    .begin_publication(Some(&self.writer_revision))?;
                for (value, predecessor) in incoming {
                    edit.append_checked_phi_incoming(payload, phi, value, predecessor);
                }
                edit.complete();
            }
            return Ok(phi);
        }

        let handle = Instruction::<Attached, B>::from_parts(phi, self.module_ref());
        handle.as_view().require_debug_record_destination(block)?;

        // A self-only cycle has the same undefined-read policy as the
        // variable that created this PHI, even for equal-typed variables.
        let replacement = match same {
            Some(value) => value,
            None => {
                let var = *self
                    .state
                    .phi_var
                    .get(&phi)
                    .ok_or(IrError::SsaForeignVariable)?;
                self.undefined_read(var, block)?
            }
        };
        let users = self.phi_user_ids(phi);
        let edit = self
            .cursor
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        handle.replace_and_erase_in(&edit, replacement);
        self.state.phi_var.remove(&phi);
        self.state.created_phis.remove(&phi);
        self.state.resolved.insert(phi, replacement);
        edit.complete();
        for user in users {
            if self.state.created_phis.contains(&user) {
                self.try_remove_trivial_phi(user, None)?;
            }
        }
        Ok(self.resolve(replacement))
    }

    /// Path-compressed forwarding lookup: chase the `resolved` chain built
    /// by [`Self::try_remove_trivial_phi`] and flatten it so future
    /// lookups are O(1).
    fn resolve(&mut self, mut v: ValueSlot) -> ValueSlot {
        let mut chain = Vec::new();
        loop {
            let next = self.state.resolved.get(&v).copied();
            match next {
                Some(next) => {
                    chain.push(v);
                    v = next;
                }
                None => break,
            }
        }
        for id in chain {
            self.state.resolved.insert(id, v);
        }
        v
    }

    /// The variable already carries a checked scalar type. Use the same
    /// head insertion as block arguments, including the publication guard
    /// and the function-local name binding.
    fn emit_operandless_phi(&mut self, var: VarIndex, block: ValueSlot) -> IrResult<ValueSlot> {
        let data = &self.state.vars[var.slot];
        let name = self
            .function
            .data()
            .symbol_table
            .prepare_local_name(&data.name)?;
        let edit = self
            .cursor
            .publication_authority()
            .begin_publication(Some(&self.writer_revision))?;
        let phi = self.cursor.make_phi(&edit, block, data.ty);
        name.publish(&edit, phi);
        self.state.created_phis.insert(phi);
        self.state.phi_var.insert(phi, var);
        // Mark this definition before a predecessor read can revisit the
        // variable. The unfilled PHI and its completion record are one write.
        self.state.current_def.insert((block, var), phi);
        self.state
            .incomplete_phis
            .entry(block)
            .or_default()
            .push((var, phi));
        edit.complete();
        Ok(phi)
    }

    /// Structural users of `phi` restricted to other instructions (the
    /// only category the trivial-phi recursion cares about).
    fn phi_user_ids(&self, phi: ValueSlot) -> Vec<ValueSlot> {
        let module = self.module_ref();
        let value = Value::from_parts(phi, module, module.value_data(phi).ty);
        // Internal: the users of this module's own phi.
        value
            .stored_users()
            .map(|u| u.slot_trusting_same_module())
            .collect()
    }

    /// A strict variable's read reached function entry with no write on
    /// the path: `Err(SsaUseOfUndefinedVariable)`. A poison-on-undef
    /// variable instead materialises `poison <ty>` for that read.
    fn undefined_read(&mut self, var: VarIndex, block: ValueSlot) -> IrResult<ValueSlot> {
        let idx = var.slot;
        let data = &self.state.vars[idx];
        if data.poison_on_undef {
            let module = self.module_ref();
            let ty = super::r#type::Type::new(data.ty, module);
            let poison = ty.poison();
            // Internal: minted in this module from the variable's own type.
            return Ok(poison.slot_trusting_same_module());
        }
        Err(IrError::SsaUseOfUndefinedVariable {
            variable: data.name.clone(),
            block: block_name(self.module_ref(), block),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Linkage;

    /// llvmkit-specific: no upstream C++ equivalent (LLVM's `IRBuilder`
    /// has no on-the-fly SSA layer -- the closest functional relative is
    /// `SSAUpdater::Initialize`, which likewise treats the first block it
    /// sees as needing no predecessor completion). Locks that
    /// `create_block`'s FIRST call auto-seals the entry block, matching
    /// `Verifier::visitFunction`'s invariant that the entry block has no
    /// predecessors.
    #[test]
    fn first_created_block_is_auto_sealed() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-entry-seal")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let entry = b.create_block("entry")?;
        let entry_id = b.admit_block(&entry)?;
        assert!(b.state.sealed.contains(&entry_id));

        // A second block is NOT auto-sealed.
        let second = b.create_block("second")?;
        let second_id = b.admit_block(&second)?;
        assert!(!b.state.sealed.contains(&second_id));
        Ok(())
    }

    /// llvmkit-specific: locks `seal_block`'s double-seal rejection
    /// (Braun's algorithm assumes each block is sealed exactly once,
    /// after which its predecessor set is considered final).
    #[test]
    fn seal_block_twice_errors() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-double-seal")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let _entry = b.create_block("entry")?;
        let second = b.create_block("second")?; // not entry -- unsealed
        b.seal_block(second)?;
        match b.seal_block(second) {
            Err(IrError::SsaBlockAlreadySealed { .. }) => {}
            other => panic!("expected SsaBlockAlreadySealed, got {other:?}"),
        }
        Ok(())
    }

    /// llvmkit-specific: locks `SsaFunctionHasBlocks` -- the layer must
    /// observe every CFG edge from birth, so grafting onto a function
    /// that already has a body is rejected rather than silently missing
    /// the pre-existing blocks' edges. Cycle D moved the check to
    /// [`SsaState::for_function`], the one place a session is *opened*:
    /// `SsaBuilder::for_function` re-mints a working handle over an
    /// in-progress session and must obviously not re-trip it.
    #[test]
    fn for_function_rejects_function_with_existing_blocks() -> Result<(), IrError> {
        let mut m_owner = crate::module_new!("ssa-nonempty-fn")?;
        let mut m_layout = m_owner.layout_token();
        let m = m_layout.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = m_layout
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let _entry = m.resolve(f)?.append_basic_block(&mut m_layout, "entry")?;
        match SsaState::for_function(m, m.resolve(f)?) {
            Err(IrError::SsaFunctionHasBlocks) => {}
            Ok(_) => panic!("expected SsaFunctionHasBlocks, got Ok"),
            Err(other) => panic!("expected SsaFunctionHasBlocks, got {other:?}"),
        }
        Ok(())
    }

    /// llvmkit-specific: locks `SsaForeignBlock` -- a block handle from a
    /// different `SsaBuilder` is a typed runtime error at `seal_block`.
    #[test]
    fn seal_block_rejects_foreign_block() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-foreign-block")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f1 = key
            .globals()
            .add_function_dyn("f1", fn_ty, Linkage::External)?;
        let f2 = key
            .globals()
            .add_function_dyn("f2", fn_ty, Linkage::External)?;
        let mut st_b1 = SsaState::for_function(m, m.resolve(f1)?)?;
        let mut b1 = SsaBuilder::for_function(&mut key, m.resolve(f1)?, &mut st_b1)?;
        let _entry1 = b1.create_block("entry")?;
        let other1 = b1.create_block("other")?;

        let mut st_b2 = SsaState::for_function(m, m.resolve(f2)?)?;
        let mut b2 = SsaBuilder::for_function(&mut key, m.resolve(f2)?, &mut st_b2)?;
        let _entry2 = b2.create_block("entry")?;

        match b2.seal_block(other1) {
            Err(IrError::SsaForeignBlock) => {}
            other => panic!("expected SsaForeignBlock, got {other:?}"),
        }
        Ok(())
    }

    /// llvmkit-specific: locks the declared-variable handle shape (the
    /// `owner` accessor) across all three categories. The old `module()`
    /// accessor is gone with cycle D's lifetime-free variable handles:
    /// the owning module is pinned by the brand type parameter, and the
    /// handle stores no `ModuleRef` to report.
    #[test]
    fn declare_var_family_reports_owner() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-declare")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let int_var = b.declare_int_var::<i32, _>("x");
        let float_var = b.declare_float_var::<f64, _>("y");
        let ptr_var = b.declare_pointer_var("z");
        assert_eq!(int_var.owner(), b.id());
        assert_eq!(float_var.owner(), b.id());
        assert_eq!(ptr_var.owner(), b.id());
        assert_eq!(b.state.vars.len(), 3);
        Ok(())
    }

    /// Ports the paper's central example (Braun et al. 2013, Fig. 2/4):
    /// a single strict int variable written once in the entry block and
    /// read back from the SAME block with no intervening control flow.
    /// `read_variable_in` on a sealed, single-def block returns the
    /// write directly -- no phi at all. Closest upstream functional
    /// reference: `SSAUpdater::GetValueInMiddleOfBlock`'s single-
    /// predecessor fast path (no PHI insertion needed).
    #[test]
    fn read_after_write_same_block_needs_no_phi() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-straight-line")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let entry = b.create_block("entry")?;
        let entry_id = b.admit_block(&entry)?;

        let var: IntVariable<i32, _> = b.declare_int_var("x");
        let one = m.i32_type().const_int(1_i32).slot_trusting_same_module();
        b.write_variable(var.index, entry_id, one);
        let read = b.read_variable_in(var.index, entry_id)?;
        assert_eq!(read, one);
        assert!(b.state.created_phis.is_empty());
        Ok(())
    }

    /// Ports Braun et al. 2013's incomplete-phi + completion flow: a
    /// variable is read inside a NOT-YET-sealed loop block before its
    /// own back-edge write is recorded (`readVariableRecursive`'s
    /// "not sealed" branch, Fig. 4). `seal_block` later completes the
    /// resulting incomplete phi via `add_phi_operands`. Closest upstream
    /// functional reference: `SSAUpdater`'s deferred-PHI-completion model
    /// (LLVM completes eagerly per-value rather than per-block, but the
    /// "operandless placeholder, filled in once the CFG is known" shape
    /// is the same idea).
    #[test]
    fn incomplete_phi_completes_on_seal() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-incomplete-phi")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let _entry = b.create_block("entry")?;
        let entry_id = b.admit_block(&_entry)?;
        let loop_bb = b.create_block("loop")?;
        let loop_id = b.admit_block(&loop_bb)?;

        // Record edges: entry -> loop, loop -> loop (self back-edge).
        b.state.preds.entry(loop_id).or_default().push(entry_id);
        b.state.preds.entry(loop_id).or_default().push(loop_id);

        let var: IntVariable<i32, _> = b.declare_int_var("i");
        let zero = m.i32_type().const_int(0_i32).slot_trusting_same_module();
        b.write_variable(var.index, entry_id, zero);

        // Read inside the not-yet-sealed loop block: creates an
        // incomplete (operandless) phi and records it for later
        // completion.
        let read_before_seal = b.read_variable_in(var.index, loop_id)?;
        assert_eq!(b.state.incomplete_phis.get(&loop_id).map(Vec::len), Some(1));
        assert!(b.state.created_phis.contains(&read_before_seal));

        // Record the loop body's own write (e.g. `i + 1`, modeled
        // here as reusing a fresh constant is fine -- the engine
        // does not care what the value IS, only that a def exists).
        let one = m.i32_type().const_int(1_i32).slot_trusting_same_module();
        b.write_variable(var.index, loop_id, one);

        // Sealing completes the incomplete phi: two distinct incoming
        // values (`zero` from entry, `one` from the loop back-edge),
        // so it is NOT trivial and survives as a real phi.
        b.seal_block(loop_bb)?;
        assert!(
            b.state
                .incomplete_phis
                .get(&loop_id)
                .is_none_or(Vec::is_empty)
        );
        let text = format!("{m}");
        assert!(
            text.contains("phi i32"),
            "expected a real phi, got:\n{text}"
        );
        Ok(())
    }

    /// llvmkit-specific checked publication around Verifier::visitSwitchInst,
    /// llvm/lib/IR/Verifier.cpp. Duplicate constants cannot consume the
    /// cursor or append predecessor records. Distinct cases can share targets.
    #[test]
    fn duplicate_switch_value_leaves_the_ssa_cursor_open() -> IrResult<()> {
        let mut module = Module::dynamic("duplicate-case")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let id = layout
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let function = ir.resolve(id)?;
        let mut state = SsaState::for_function(ir, function)?;
        let mut builder = SsaBuilder::for_function(&mut layout, function, &mut state)?;
        let source = builder.create_block("entry")?;
        let target = builder.create_block("join")?;
        let source_slot = builder.admit_block(&source)?;
        let target_slot = builder.admit_block(&target)?;
        builder.switch_to_block(source)?;

        let before = ir.to_string();
        let revision = ir.as_view().analysis_revision();
        assert!(matches!(
            builder.switch(0_i32, target, [(1_i32, target), (1_i32, target)]),
            Err(IrError::DuplicateSwitchCase)
        ));
        assert_eq!(builder.current_block()?.id(), source.id());
        assert_eq!(ir.to_string(), before);
        assert!(ir.as_view().matches_analysis_revision(revision));
        assert_eq!(
            builder.state.preds.get(&target_slot).map(Vec::as_slice),
            Some([].as_slice())
        );

        builder.switch(0_i32, target, [(1_i32, target), (2_i32, target)])?;
        assert_eq!(
            builder.state.preds.get(&target_slot).map(Vec::as_slice),
            Some([source_slot; 3].as_slice())
        );
        builder.switch_to_block(target)?;
        builder.ret_void()?;
        builder.finish()?;
        module.verify().map(|_| ())
    }

    /// llvmkit-specific. IRBuilderBase::CreateCondBr can give one block
    /// both edges. A user folder's destructor must see the completed
    /// branch and both predecessor entries when the cursor is released.
    #[test]
    fn positioned_folder_drop_unwinds_after_ssa_publication() -> IrResult<()> {
        use core::cell::Cell;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        #[derive(Clone)]
        struct Folder<'a>(&'a Cell<bool>);

        impl<'ctx, B: ModuleBrand + 'ctx> IrBuilderFolder<'ctx, B> for Folder<'_> {}

        impl Drop for Folder<'_> {
            fn drop(&mut self) {
                assert!(!self.0.replace(false), "positioned folder released");
            }
        }

        let mut module = Module::dynamic("ssa-folder-drop").expect("create test module");
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let function = ir.resolve(f)?;
        let mut state = SsaState::for_function(ir, function)?;
        let armed = Cell::new(false);
        let mut b =
            SsaBuilder::with_folder_for_function(&mut key, function, &mut state, Folder(&armed))?;
        let entry = b.create_block("entry")?;
        let exit = b.create_block("exit")?;
        let src = b.admit_block(&entry)?;
        let dest = b.admit_block(&exit)?;
        b.switch_to_block(entry)?;

        // Only the cursor's clone is released during this call.
        armed.set(true);
        let result = catch_unwind(AssertUnwindSafe(|| b.cond_br(true, exit, exit)));
        assert!(
            !armed.replace(false),
            "the positioned folder must be dropped"
        );
        assert!(result.is_err());
        assert!(!b.is_positioned());
        assert!(matches!(
            b.switch_to_block(entry),
            Err(IrError::SsaBlockAlreadyFilled { .. })
        ));
        assert_eq!(
            b.state.preds.get(&dest).map(Vec::as_slice),
            Some([src, src].as_slice())
        );

        // A completed publication leaves this same session usable.
        b.switch_to_block(exit)?;
        b.ret_void()?;
        b.finish()?;
        ir.verify_borrowed()
    }

    /// llvmkit-specific. Interrupt Value::replaceAllUsesWith between
    /// rewriting the consumer and moving its use-list entry.
    #[test]
    fn interrupted_trivial_phi_rewrite_restricts_the_owner() -> IrResult<()> {
        let mut module = Module::dynamic("interruption")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?
            .as_function();
        let mut state = SsaState::for_function(ir, ir.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, ir.resolve(f)?, &mut state)?;
        let entry = b.create_block("entry")?;
        let next = b.create_block("next")?;
        let x = b.declare_int_var::<i32, _>("x");
        b.switch_to_block(entry)?;
        b.def_int_var(x, 1_i32)?;
        b.br(next)?;
        b.switch_to_block(next)?;
        let phi = b.use_int_var(x)?;
        let user = b.ins()?.int_add(phi, 1_i32, "sum")?;
        let held = phi.as_erased().data().use_list.borrow();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| b.seal_block(next)));
        drop(held);
        assert!(result.is_err());
        assert!(matches!(
            b.use_int_var(x),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            b.seal_block(next),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(b.finish(), Err(IrError::MutationInterrupted)));
        assert!(matches!(
            ir.resolve(user),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            ir.verify_borrowed(),
            Err(IrError::MutationInterrupted)
        ));
        Ok(())
    }

    /// Ports Braun et al. 2013's trivial-phi elimination (Fig. 3,
    /// `tryRemoveTrivialPhi`): a phi merging exactly one DISTINCT
    /// incoming value (the same constant from two predecessors) is
    /// redundant and is replaced by that value, leaving no phi
    /// instruction behind. Closest upstream functional reference:
    /// `SSAUpdater::RewriteUse`'s "AvailableVal has a single value"
    /// short-circuit (LLVM's own trivial-phi-avoidance heuristic).
    #[test]
    fn trivial_phi_is_eliminated() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-trivial-join")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let _entry = b.create_block("entry")?;
        let entry_id = b.admit_block(&_entry)?;
        let left = b.create_block("left")?;
        let left_id = b.admit_block(&left)?;
        let right = b.create_block("right")?;
        let right_id = b.admit_block(&right)?;
        let join = b.create_block("join")?;
        let join_id = b.admit_block(&join)?;

        b.state.preds.entry(left_id).or_default().push(entry_id);
        b.state.preds.entry(right_id).or_default().push(entry_id);
        b.state.preds.entry(join_id).or_default().push(left_id);
        b.state.preds.entry(join_id).or_default().push(right_id);
        b.seal_block(left)?;
        b.seal_block(right)?;

        let var: IntVariable<i32, _> = b.declare_int_var("x");
        let same_value = m.i32_type().const_int(7_i32).slot_trusting_same_module();
        // Both predecessors write the SAME value.
        b.write_variable(var.index, left_id, same_value);
        b.write_variable(var.index, right_id, same_value);

        b.seal_block(join)?;
        let read = b.read_variable_in(var.index, join_id)?;
        assert_eq!(
            read, same_value,
            "trivial phi should resolve to the shared value"
        );
        assert!(
            b.state.created_phis.is_empty(),
            "the trivial join phi should have been erased"
        );
        let text = format!("{m}");
        assert!(!text.contains("phi"), "no phi should remain, got:\n{text}");
        Ok(())
    }

    /// Locks the strict-variable undefined-read error: a read that
    /// chases back to the (sealed, predecessor-less) entry block with no
    /// write anywhere on the path is `Err(SsaUseOfUndefinedVariable)`.
    /// Mirrors LLVM's "use of undefined value" outcome for an
    /// uninitialized local in a from-scratch frontend (there is no
    /// single upstream C++ unit test for this -- `mem2reg`/`SSAUpdater`
    /// assume the caller already proved definedness via dominance
    /// analysis on existing IR, whereas this layer is documenting new
    /// IR into existence and must reject the same case itself).
    #[test]
    fn strict_variable_undefined_read_errors() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-undefined-strict")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let entry = b.create_block("entry")?;
        let entry_id = b.admit_block(&entry)?;

        let var: IntVariable<i32, _> = b.declare_int_var("x");
        match b.read_variable_in(var.index, entry_id) {
            Err(IrError::SsaUseOfUndefinedVariable { .. }) => {}
            other => panic!("expected SsaUseOfUndefinedVariable, got {other:?}"),
        }
        Ok(())
    }

    /// Poison twin of [`strict_variable_undefined_read_errors`]: a
    /// `declare_int_var_poison` variable read on the same def-less path
    /// yields `poison i32` instead of an error (D10's explicit-opt-in
    /// escape hatch, mirroring `PoisonValue::get`'s "the value never
    /// caused control flow to depend on it" invariant more directly than
    /// LLVM's own frontends usually do -- Clang, e.g., emits an
    /// uninitialized `undef`/zero-init rather than `poison`).
    #[test]
    fn poison_variable_undefined_read_yields_poison() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-undefined-poison")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let entry = b.create_block("entry")?;
        let entry_id = b.admit_block(&entry)?;

        let var: IntVariable<i32, _> = b.declare_int_var_poison("x");
        let read = b.read_variable_in(var.index, entry_id)?;
        let i32_ty = m.i32_type();
        let poison_id = i32_ty.as_type().poison().slot_trusting_same_module();
        assert_eq!(read, poison_id);
        Ok(())
    }

    /// Review follow-up (D11): Braun et al. 2013 SS2's `readVariableRecursive`
    /// ends EVERY branch -- including the single-predecessor chase -- with
    /// `writeVariable(variable, block, val)`, memoizing the resolved value
    /// at each block it passed through. Without that write-back, a repeated
    /// read at the END of a straight-line chain re-chases the WHOLE chain
    /// from scratch every time (O(chain length) per read, quadratic over a
    /// long straight-line function body). This locks the postcondition
    /// directly on `current_def`: a single `read_variable_in` at the far
    /// end of a 4-block sealed straight-line chain (entry def x -> b1 -> b2
    /// -> b3) must leave b1 and b2 (the blocks merely PASSED THROUGH, not
    /// just b3 itself) with their own `current_def` entry pointing at the
    /// resolved definition, so a second read from any point on the chain is
    /// O(1) instead of re-chasing. No upstream C++ analogue (`SSAUpdater`
    /// does not memoize the same way); this is a direct-from-the-paper
    /// llvmkit-specific white-box check.
    #[test]
    fn read_variable_in_memoizes_single_pred_chase() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-chase-memoization")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let entry = b.create_block("entry")?;
        let entry_id = b.admit_block(&entry)?;
        let b1 = b.create_block("b1")?;
        let b1_id = b.admit_block(&b1)?;
        let b2 = b.create_block("b2")?;
        let b2_id = b.admit_block(&b2)?;
        let b3 = b.create_block("b3")?;
        let b3_id = b.admit_block(&b3)?;

        // Straight-line chain: entry -> b1 -> b2 -> b3, each with a
        // single predecessor, all sealed as soon as their one edge is
        // known (Braun requires the full predecessor set before seal).
        b.state.preds.entry(b1_id).or_default().push(entry_id);
        b.seal_block(b1)?;
        b.state.preds.entry(b2_id).or_default().push(b1_id);
        b.seal_block(b2)?;
        b.state.preds.entry(b3_id).or_default().push(b2_id);
        b.seal_block(b3)?;

        let var: IntVariable<i32, _> = b.declare_int_var("x");
        let one = m.i32_type().const_int(1_i32).slot_trusting_same_module();
        b.write_variable(var.index, entry_id, one);

        // Before the read: only entry has a current_def entry.
        assert!(b.state.current_def.contains_key(&(entry_id, var.index)));
        assert!(!b.state.current_def.contains_key(&(b1_id, var.index)));
        assert!(!b.state.current_def.contains_key(&(b2_id, var.index)));

        let read = b.read_variable_in(var.index, b3_id)?;
        assert_eq!(read, one);

        // After the read: the intermediate blocks the chase passed
        // through (b1, b2) must now be memoized too, per the paper's
        // writeVariable postcondition at the end of every
        // readVariableRecursive branch.
        assert_eq!(
            b.state.current_def.get(&(b1_id, var.index)),
            Some(&one),
            "b1 should be memoized after the chase resolves through it"
        );
        assert_eq!(
            b.state.current_def.get(&(b2_id, var.index)),
            Some(&one),
            "b2 should be memoized after the chase resolves through it"
        );
        Ok(())
    }

    /// llvmkit-specific: no upstream C++ equivalent. LLVM's `SSAUpdater`
    /// carries no per-variable static width to contradict -- `AddAvailableValue`
    /// takes a bare `Value *` and the type agreement it needs is asserted, not
    /// typed (`SSAUpdater::AddAvailableValue`, `SSAUpdater.cpp`). The invariant
    /// this locks is the Rust layer's own: D11's requirement that every value
    /// written for a variable share that variable's pinned `ty`, which the
    /// trivial-phi RAUW (`try_remove_trivial_phi`) depends on.
    ///
    /// Locks [`SsaBuilder::def_int_var`] at a *static* `W` -- the half its old
    /// `W::static_bits().is_none() &&` short-circuit let through, and the same
    /// bug class the `IrBuilder` acceptors shed in `bf57e17`/`b5cb1e5`
    /// (`hostile_native_typed_override_wrong_width_rejected_at_static_width`,
    /// `ir_builder.rs`, is the fold-result analogue). The old doc argued the
    /// static case was safe because `IntValue<W>` proves the width -- circular,
    /// since `from_value_unchecked` exists precisely to mint that claim without
    /// consulting the payload, and `IntoIntValue<W>` is the identity on
    /// `IntValue<W>`, so nothing between the forge and `current_def` re-checks.
    ///
    /// Here `x` is declared `IntVariable<i32>` (so `var.ty` is pinned to `i32`
    /// by `declare_int_var`), but the value handed to `def_int_var` is an
    /// `IntValue<'_, i32, _>` whose real IR type is `i64`. Unlike the honest
    /// halves of the fixtures above, the lie is minted right at the call site
    /// on purpose: an in-crate caller forging the handle *is* the threat this
    /// seam exists to catch. Without the check the `i64` would land in
    /// `current_def` under an `i32`-pinned variable and a later `use_int_var`
    /// would hand back an `IntValue<'_, i32>` that is really an `i64`.
    #[test]
    fn def_int_var_rejects_forged_static_width_handle() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-forged-static-width")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let entry = b.create_block("entry")?;
        let x = b.declare_int_var::<i32, _>("x");

        b.switch_to_block(entry)?;
        let forged: IntValue<'_, i32, _> =
            IntValue::from_value_unchecked(m.i64_type().const_zero().as_erased());

        let err = b
            .def_int_var(x, forged)
            .expect_err("a forged static-width handle must be rejected");

        // Both sides are integers, so the widths are reported rather than a
        // `TypeMismatch { expected: Integer, got: Integer }` that could not
        // say which width was wrong (`Type::require_match`).
        assert_eq!(err, IrError::OperandWidthMismatch { lhs: 32, rhs: 64 });
        Ok(())
    }

    /// Float twin of [`def_int_var_rejects_forged_static_width_handle`],
    /// locking [`SsaBuilder::def_float_var`] at a *static* `K` -- the half its
    /// old `K::ieee_kind().is_none() &&` short-circuit let through.
    /// `FloatValue::from_value_unchecked` forges a static `K` just as freely as
    /// `IntValue`'s does a static `W`, and `IntoFloatValue<K>` is likewise the
    /// identity on `FloatValue<K>`. llvmkit-specific for the same reason as its
    /// int twin.
    ///
    /// Stays [`IrError::TypeMismatch`]: `TypeKindLabel` has a distinct variant
    /// per float kind, so the labels already name both sides precisely -- the
    /// width-less `Integer` variant that forces the int side to report
    /// `OperandWidthMismatch` has no float counterpart
    /// (`Type::require_match`).
    #[test]
    fn def_float_var_rejects_forged_static_kind_handle() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-forged-static-kind")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let entry = b.create_block("entry")?;
        let x = b.declare_float_var::<f32, _>("x");

        b.switch_to_block(entry)?;
        let forged: FloatValue<'_, f32, _> =
            FloatValue::from_value_unchecked(m.f64_type().const_from_bits(0).as_erased());

        let err = b
            .def_float_var(x, forged)
            .expect_err("a forged static-kind handle must be rejected");

        // `Type::require_match` is an identity check, so it reports the two
        // spellings — which is what makes it able to separate two types of
        // one kind, the case the kind labels alone rendered as a diagonal.
        assert_eq!(
            err,
            IrError::TypeIdentityMismatch {
                expected: m.f32_type().as_type().rendered(),
                got: m.f64_type().as_type().rendered(),
            }
        );
        Ok(())
    }

    /// Pointer twin of [`def_int_var_rejects_forged_static_width_handle`],
    /// completing the `def_*_var` trio. A `SpaceDyn` marker claims no address
    /// space, so its forge lies about the *kind*: an honest non-pointer
    /// cannot reach [`SsaBuilder::def_pointer_var`] (there is no
    /// `IntoPointerValue` impl for `IntValue`), and
    /// `PointerValue::from_value_unchecked` is the only door in --
    /// crate-internal, and named as an `ssa_builder.rs` caller by that
    /// method's own doc, which cites `def_pointer_var`'s check as what makes
    /// the arena read (`use_pointer_var`) safe. This is that check.
    ///
    /// Stays [`IrError::TypeMismatch`] rather than the
    /// [`IrError::AddressSpaceMismatch`] its honest wrong-address-space
    /// sibling reports (`pointer_var_wrong_addrspace_def_rejected`,
    /// `tests/ssa_builder.rs`): the address-space arm fires only when BOTH
    /// sides are pointers, since an `i32` has no address space to name
    /// (`Type::require_match`). llvmkit-specific for the same reason as its
    /// int twin: `SSAUpdater` carries no per-variable type to contradict.
    #[test]
    fn def_pointer_var_rejects_forged_non_pointer_handle() -> Result<(), IrError> {
        let mut module = crate::module_new!("ssa-forged-pointer")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fn_ty = m.function_type_no_parameters(m.void_type())?;
        let f = key
            .globals()
            .add_function_dyn("f", fn_ty, Linkage::External)?;
        let mut st_b = SsaState::for_function(m, m.resolve(f)?)?;
        let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut st_b)?;
        let entry = b.create_block("entry")?;
        let p = b.declare_pointer_var("p");

        b.switch_to_block(entry)?;
        let forged: PointerValue<'_, crate::Space<0>, _> =
            PointerValue::from_value_unchecked(m.i32_type().const_zero().as_erased());

        let err = b
            .def_pointer_var(p, forged)
            .expect_err("a forged non-pointer handle must be rejected");

        // Identity check again — see the float twin above.
        assert_eq!(
            err,
            IrError::TypeIdentityMismatch {
                expected: m.ptr_type_in::<0>().as_type().rendered(),
                got: m.i32_type().as_type().rendered(),
            }
        );
        Ok(())
    }
}
