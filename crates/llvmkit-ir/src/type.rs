//! IR type system. Mirrors `llvm/include/llvm/IR/Type.h` and
//! `llvm/lib/IR/Type.cpp`.
//!
//! ## Representation
//!
//! Storage is index-based: every interned type lives in the owning
//! module's interning context, identified by a crate-internal `TypeSlot`
//! (a `NonZeroUsize` newtype). Children are also `TypeSlot`s, so the
//! storage payload `TypeData` is lifetime-free, has trivial `Hash`/`Eq`
//! derivability at the storage layer, and never participates in
//! pointer comparisons.
//!
//! Per the IR foundation plan (Pivot 1, "dual-view"):
//!
//! - **Storage:** an internal `TypeData` enum, one variant
//!   per LLVM `TypeID`.
//! - **Public handle:** [`Type`] is `(TypeSlot, ModuleRef<'ctx>)`. Its
//!   `Copy + Clone + PartialEq + Eq + Hash + Debug` impls are hand-written
//!   so they bound nothing on the brand; equality and hashing include the
//!   module, and the slot leaves the handle only through `TypeSlotAccess`.
//! - **Analysis enum:** [`TypeKind`] is the discriminator users
//!   pattern-match for read-only inspection.
//!
//! Bit-width constants [`MIN_INT_BITS`] / [`MAX_INT_BITS`] mirror
//! `IntegerType::MIN_INT_BITS` / `MAX_INT_BITS` (`DerivedTypes.h`).

use super::publication_cell::{PublicationCell, PublicationStorage};
use core::cell::Cell;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::num::{NonZeroU32, NonZeroUsize};
use std::collections::HashSet;

use crate::TypeKindLabel;
use crate::addr_space::AddressSpace;
use crate::capability::{Capability, CapabilityOf, Mutable};
use crate::error::RenderedType;
use crate::error::{IrError, IrResult};
use crate::llvm_context::Context;
use crate::module::{ModuleBrand, ModuleCore, ModuleId, ModuleRef, ModuleView};
use crate::support::type_size::BitSize;

/// Minimum legal integer width. Mirrors `IntegerType::MIN_INT_BITS`
/// (`DerivedTypes.h`).
pub const MIN_INT_BITS: u32 = 1;

/// Maximum legal integer width. Mirrors `IntegerType::MAX_INT_BITS`
/// (`DerivedTypes.h`). Equals `1 << 23` (8 388 608).
pub const MAX_INT_BITS: u32 = 1 << 23;

// --------------------------------------------------------------------------
// Type id
// --------------------------------------------------------------------------

/// Stable index into one module's type arena. Crate-private: a type slot is
/// untagged and means something only in the module that minted it, so it
/// never leaves the crate — callers compare and store [`Type`] handles, whose
/// equality includes the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TypeSlot(NonZeroUsize);

impl TypeSlot {
    /// Build from a 0-based arena index. Stored as `index + 1` so the
    /// underlying value is always non-zero.
    #[inline]
    pub(crate) fn from_index(index: usize) -> Self {
        // A live non-ZST arena entry cannot have index usize::MAX.
        match NonZeroUsize::new(index.wrapping_add(1)) {
            Some(raw) => Self(raw),
            None => unreachable!("index exceeds addressable arena"),
        }
    }

    /// Recover the 0-based arena index.
    #[inline]
    pub(crate) fn arena_index(self) -> usize {
        self.0.get() - 1
    }
}

/// Index into a context's typed-pointer table — a table of its own, beside
/// the type arena, because a typed pointer is no IR type
/// (`TypedPointerType.h`: "not legal to use this type ... in LLVM IR"), so no
/// [`TypeSlot`] may name one. Crate-internal like [`TypeSlot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TypedPointerSlot(NonZeroUsize);

impl TypedPointerSlot {
    /// Build from a 0-based table index. Stored as `index + 1` so the
    /// underlying value is always non-zero.
    #[inline]
    pub(crate) fn from_index(index: usize) -> Self {
        // A live non-ZST arena entry cannot have index usize::MAX.
        match NonZeroUsize::new(index.wrapping_add(1)) {
            Some(raw) => Self(raw),
            None => unreachable!("index exceeds addressable arena"),
        }
    }

    /// Recover the 0-based table index.
    #[inline]
    pub(crate) fn table_index(self) -> usize {
        self.0.get() - 1
    }
}

/// What a typed pointer's slot points at: an IR type, or another typed
/// pointer (`TypedPointerType::isValidElementType` admits one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TypedPointeeSlot {
    Ir(TypeSlot),
    Typed(TypedPointerSlot),
}

// --------------------------------------------------------------------------
// Internal payload
// --------------------------------------------------------------------------

/// Internal payload for a single interned type.
///
/// One variant per `Type::TypeID` (`Type.h`). Children are stored as
/// [`TypeSlot`] indices into the same module's arena.
#[derive(Debug)]
pub(crate) enum TypeData {
    // ---- Primitive / sized-but-childless ----
    Void,
    Half,
    Bfloat,
    Float,
    Double,
    X86Fp80,
    Fp128,
    PpcFp128,
    X86Amx,
    WasmExnRef,
    Label,
    Metadata,
    Token,
    Integer {
        bits: u32,
    },
    /// Opaque pointer (LLVM 17+). Element types are no longer carried by
    /// `Pointer`; `getelementptr` / `load` / `store` carry them
    /// explicitly.
    Pointer {
        addr_space: AddressSpace,
    },

    // ---- Derived ----
    Function {
        ret: TypeSlot,
        params: Box<[TypeSlot]>,
        is_var_arg: bool,
    },
    Array {
        elem: TypeSlot,
        n: u64,
    },
    /// `FixedVectorType`. The lane count is never zero: `FixedVectorType::get`
    /// asserts `NumElts > 0`.
    FixedVector {
        elem: TypeSlot,
        n: NonZeroU32,
    },
    /// `ScalableVectorType`. The minimum lane count is never zero:
    /// `ScalableVectorType::get` asserts `MinNumElts > 0`.
    ScalableVector {
        elem: TypeSlot,
        min: NonZeroU32,
    },
    Struct(StructTypeData),
    TargetExt(TargetExtTypeData),
}

impl TypeData {
    /// The diagnostic label for this type's kind.
    ///
    /// The single `TypeData` → [`TypeKindLabel`] map in the crate.
    /// [`Type::kind_label`] delegates here, and so does
    /// `function::signature_matches_marker`, which used to carry a
    /// seven-arm copy keyed on a `&'static str` and closed with an
    /// `unreachable!`. One map, exhaustively matched, so a new `TypeData`
    /// variant is a compile error in exactly one place.
    pub(crate) fn kind_label(&self) -> TypeKindLabel {
        match self {
            TypeData::Void => TypeKindLabel::Void,
            TypeData::Half => TypeKindLabel::Half,
            TypeData::Bfloat => TypeKindLabel::Bfloat,
            TypeData::Float => TypeKindLabel::Float,
            TypeData::Double => TypeKindLabel::Double,
            TypeData::X86Fp80 => TypeKindLabel::X86Fp80,
            TypeData::Fp128 => TypeKindLabel::Fp128,
            TypeData::PpcFp128 => TypeKindLabel::PpcFp128,
            TypeData::X86Amx => TypeKindLabel::X86Amx,
            TypeData::WasmExnRef => TypeKindLabel::WasmExnRef,
            TypeData::Label => TypeKindLabel::Label,
            TypeData::Metadata => TypeKindLabel::Metadata,
            TypeData::Token => TypeKindLabel::Token,
            TypeData::Integer { .. } => TypeKindLabel::Integer,
            TypeData::Pointer { .. } => TypeKindLabel::Pointer,
            TypeData::Function { .. } => TypeKindLabel::Function,
            TypeData::Array { .. } => TypeKindLabel::Array,
            TypeData::FixedVector { .. } => TypeKindLabel::FixedVector,
            TypeData::ScalableVector { .. } => TypeKindLabel::ScalableVector,
            TypeData::Struct(_) => TypeKindLabel::Struct,
            TypeData::TargetExt(_) => TypeKindLabel::TargetExt,
        }
    }

    // ---- Per-variant projection helpers ----
    //
    // Every typed handle (IntType, ArrayType, ...) wraps a `TypeSlot` whose
    // payload, by construction, is the matching variant. Accessors on
    // those handles call the corresponding `as_*` helper here and rely on
    // `expect("<Foo> invariant")` to make the by-construction promise
    // explicit. Centralising the per-variant projection means there is
    // exactly one place per kind where the invariant is named, instead of
    // a hidden `_ => unreachable!()` arm sprinkled across handle methods.

    #[inline]
    pub(crate) fn as_integer(&self) -> Option<u32> {
        if let Self::Integer { bits } = *self {
            Some(bits)
        } else {
            None
        }
    }
    #[inline]
    pub(crate) fn as_pointer(&self) -> Option<AddressSpace> {
        if let Self::Pointer { addr_space } = *self {
            Some(addr_space)
        } else {
            None
        }
    }
    #[inline]
    pub(crate) fn as_array(&self) -> Option<(TypeSlot, u64)> {
        if let Self::Array { elem, n } = *self {
            Some((elem, n))
        } else {
            None
        }
    }
    #[inline]
    pub(crate) fn as_vector(&self) -> Option<(TypeSlot, NonZeroU32, bool)> {
        match *self {
            Self::FixedVector { elem, n } => Some((elem, n, false)),
            Self::ScalableVector { elem, min } => Some((elem, min, true)),
            _ => None,
        }
    }
    /// A vector's [`ElementCount`] (`VectorType::getElementCount`), or `None`
    /// for a non-vector.
    #[inline]
    pub(crate) fn element_count(&self) -> Option<ElementCount> {
        self.as_vector()
            .map(|(_, min, scalable)| ElementCount { min, scalable })
    }
    #[inline]
    pub(crate) fn as_function(&self) -> Option<(TypeSlot, &[TypeSlot], bool)> {
        if let Self::Function {
            ret,
            params,
            is_var_arg,
        } = self
        {
            Some((*ret, params, *is_var_arg))
        } else {
            None
        }
    }
    #[inline]
    pub(crate) fn as_struct(&self) -> Option<&StructTypeData> {
        if let Self::Struct(s) = self {
            Some(s)
        } else {
            None
        }
    }
    #[inline]
    pub(crate) fn as_target_ext(&self) -> Option<&TargetExtTypeData> {
        if let Self::TargetExt(t) = self {
            Some(t)
        } else {
            None
        }
    }
}

/// A vector's lane count and whether it scales with `vscale`. Mirrors
/// `ElementCount` (`llvm/include/llvm/Support/TypeSize.h`), as
/// `VectorType::getElementCount` returns it: equality compares both the count
/// and the scalability, as upstream's `getElementCount() == …` comparisons do.
///
/// A vector always has at least one lane. The absence of a vector count is
/// represented separately, by `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementCount {
    /// The lane count: exact for a fixed vector, the known minimum for a
    /// scalable one (`ElementCount::getKnownMinValue`).
    pub(crate) min: NonZeroU32,
    /// Whether the count is a multiple of `vscale`
    /// (`ElementCount::isScalable`).
    pub(crate) scalable: bool,
}

impl ElementCount {
    /// The count for a fixed vector or the known minimum for a scalable one.
    #[inline]
    pub const fn known_min(self) -> NonZeroU32 {
        self.min
    }

    /// Whether the lane count scales with `vscale`.
    #[inline]
    pub const fn is_scalable(self) -> bool {
        self.scalable
    }
}

/// Payload for any struct type — literal or identified.
///
/// [`StructIdentity`] is the discriminator, not the name: a literal struct's
/// `body` is set at creation and never changes, while an identified struct's
/// may be filled in later via `set_struct_body` and is `None` while opaque.
#[derive(Debug)]
pub(crate) struct StructTypeData {
    pub(crate) identity: StructIdentity,
    pub(crate) body: PublicationStorage<Option<StructBody>>,
    /// Whether a schema minted this struct, or a whole check confirmed it, and
    /// from then on a `StructOf` or a `SchemaValue` may rest on its name, so
    /// `TypeWriter::set_struct_name` refuses it. `Context::hold_schema_struct` sets
    /// it. llvmkit-only: upstream has no schemas, and `StructType::setName`
    /// renames anything.
    pub(crate) schema_held: core::cell::OnceCell<()>,
    /// Mirrors the `SCDB_IsSized` subclass-data bit: set the first time
    /// [`struct_is_sized`] answers true, and read before anything else, as
    /// `StructType::isSized` reads it. Only true is remembered, as upstream
    /// remembers only true: an unsized answer may come from an opaque field
    /// that a later body makes sized. A sized answer cannot go stale, because
    /// a body is set once (`Context::prepare_struct_body` refuses a second).
    pub(crate) sized: Cell<SizedMemo>,
    /// Mirrors the `SCDB_ContainsScalableVector` and
    /// `SCDB_NotContainsScalableVector` bits: settled once [`is_scalable`]
    /// has answered for this struct, which it reads before anything else,
    /// as `StructType::isScalableTy` does. An opaque struct's answer is
    /// never remembered, as upstream does not set either bit for one.
    ///
    /// A struct with a body remembers `false` even when a field is a still
    /// opaque struct, as upstream sets `SCDB_NotContainsScalableVector` on
    /// any non-opaque struct whose fields answered false: if that field later
    /// gets a body holding a scalable vector, the outer struct still answers
    /// `false`. This is upstream's own behaviour, kept rather than corrected,
    /// so the verifier's `Globals cannot contain scalable types` check
    /// accepts what upstream's accepts after the same sequence of edits.
    pub(crate) scalable: Cell<ScalableMemo>,
    /// LLVM's `SCDB_ContainsNonLocalTargetExtType` and
    /// `SCDB_NotContainsNonLocalTargetExtType` bits. An opaque body leaves
    /// this unknown so a later definition can supply its answer.
    pub(crate) non_local_target_ext: Cell<Option<bool>>,
}

/// What `StructType::isSized` remembers of a struct: upstream's one
/// `SCDB_IsSized` bit. There is no "unsized" state, since an unsized answer
/// is never remembered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SizedMemo {
    /// The bit is clear: ask the body.
    NotKnown,
    /// The bit is set: the struct is sized, for good.
    Sized,
}

/// What `StructType::isScalableTy` remembers of a struct: upstream's
/// `SCDB_ContainsScalableVector` and `SCDB_NotContainsScalableVector` bits,
/// of which at most one is ever set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScalableMemo {
    /// Neither bit is set: ask the body.
    Unknown,
    /// `SCDB_ContainsScalableVector`.
    Scalable,
    /// `SCDB_NotContainsScalableVector`.
    NotScalable,
}

/// Which of LLVM's two struct-identity regimes a struct type belongs to.
///
/// Mirrors the `StructType::get` / `StructType::create` split. A *literal*
/// struct is structurally uniqued: `{i32}` written twice is one type. An
/// *identified* struct never unifies — `%a = type {i32}` and `%b = type {i32}`
/// are distinct, and so are `%0 = type {i32}` and `%1 = type {i32}`.
///
/// The name is not the discriminator. llvmkit used to spell literal-ness as
/// `name.is_none()`, which cannot represent an *anonymous identified* struct
/// — exactly what `%0 = type {i32}` is.
///
/// An identified struct's name can be replaced or removed
/// (`StructType::setName`), so it is an index into the context's list of every
/// name a struct has held, not a string here. `StructType::name` hands out a
/// `&'ctx str`, so a replaced name has to stay alive: upstream's own test reads
/// the old name across the rename (`TEST(TypesTest, StructType)`, PR13522).
#[derive(Debug)]
pub(crate) enum StructIdentity {
    Literal,
    Identified {
        name: PublicationCell<Option<usize>>,
    },
}

impl StructIdentity {
    /// The declared name, for an identified struct that has one.
    #[inline]
    pub(crate) fn name<'a>(&self, context: &'a Context) -> Option<&'a str> {
        match self {
            Self::Literal => None,
            Self::Identified { name } => context.struct_name(name.get()?),
        }
    }

    /// `true` for an identified struct with no name, the kind `%0` is.
    #[inline]
    pub(crate) fn is_anonymous_identified(&self) -> bool {
        matches!(self, Self::Identified { name } if name.get().is_none())
    }

    #[inline]
    pub(crate) fn is_literal(&self) -> bool {
        matches!(self, Self::Literal)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct StructBody {
    pub(crate) elements: Box<[TypeSlot]>,
    pub(crate) packed: bool,
}

#[derive(Debug)]
pub(crate) struct TargetExtTypeData {
    pub(crate) name: String,
    pub(crate) type_params: Box<[TypeSlot]>,
    pub(crate) int_params: Box<[u32]>,
}

// --------------------------------------------------------------------------
// Public handle
// --------------------------------------------------------------------------

/// Erased public handle for any IR type.
///
/// Two-field record: an arena index plus a brand-carrying module
/// reference. Equality and hashing compare the branded module reference by
/// [`ModuleId`], so the handle remains cheap to copy and
/// store in maps.
///
/// `C` is the [`Capability`] of the module reference (D8): a type minted
/// from an unverified [`Module`](crate::Module) is [`Mutable`], one minted
/// through a [`ModuleView`] is [`ReadOnly`](crate::ReadOnly), and every type
/// reached from it — an element, a return type, a scalar type — keeps it.
pub struct Type<'ctx, B: ModuleBrand, C: Capability = Mutable> {
    // Private to this module: the slot leaves a type handle only through the
    // two doors of `TypeSlotAccess`.
    id: TypeSlot,
    pub(crate) module: ModuleRef<'ctx, B, C>,
}

impl<B: ModuleBrand, C: Capability> Clone for Type<'_, B, C> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: ModuleBrand, C: Capability> Copy for Type<'_, B, C> {}

impl<B: ModuleBrand, C: Capability> PartialEq for Type<'_, B, C> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.module == other.module
    }
}

impl<B: ModuleBrand, C: Capability> Eq for Type<'_, B, C> {}

impl<B: ModuleBrand, C: Capability> Hash for Type<'_, B, C> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.module.hash(state);
    }
}

impl<B: ModuleBrand, C: Capability> fmt::Debug for Type<'_, B, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Type").field("id", &self.id).finish()
    }
}

impl<B: ModuleBrand, C: Capability> CapabilityOf for Type<'_, B, C> {
    type Capability = C;
}

impl<'ctx, B: ModuleBrand + 'ctx, C: Capability> Type<'ctx, B, C> {
    /// Construct from raw parts. Crate-internal: a public Module method
    /// is the only path that hands out type handles.
    #[inline]
    pub(crate) fn new<M>(id: TypeSlot, module: M) -> Self
    where
        M: Into<ModuleRef<'ctx, B, C>>,
    {
        Self {
            id,
            module: module.into(),
        }
    }

    /// Borrow the underlying payload via the module's arena.
    #[inline]
    pub(crate) fn data(self) -> &'ctx TypeData {
        self.module.type_data(self.id)
    }

    /// Owning module reference.
    #[inline]
    pub fn module(self) -> ModuleView<'ctx, B> {
        ModuleView::new(self.module.module())
    }

    /// This type at [`ReadOnly`](crate::ReadOnly). Always sound — reading is a
    /// subset of mutating — and the way to compare a type minted through a
    /// [`ModuleView`] with one minted from the module itself: equality is
    /// defined within one capability.
    #[inline]
    pub fn read_only(self) -> Type<'ctx, B, crate::ReadOnly> {
        Type {
            id: self.id,
            module: self.module.read_only(),
        }
    }

    /// Crate-internal: this type admitted at `module` through the checked
    /// door — [`IrError::ForeignType`](crate::IrError::ForeignType) unless
    /// `module` is this type's own — and re-minted at `module`'s capability.
    /// The type twin of `Value::admitted_at`: how an authority takes a type
    /// operand of any capability (R12), the capability coming from a
    /// reference it already holds, never from the operand.
    #[inline]
    pub(crate) fn admitted_at<C2: Capability>(
        self,
        module: ModuleRef<'ctx, B, C2>,
    ) -> crate::IrResult<Type<'ctx, B, C2>> {
        let id = self.slot_in(module.id())?;
        Ok(Type { id, module })
    }

    /// Require `got` to be exactly `self`, reporting the most precise
    /// error available when it is not.
    ///
    /// The crate's one answer to "this value claims a type it may not
    /// have". `self` is the *known-good* type — an operand's, a
    /// destination type's, a declared variable's — and `got` the runtime
    /// type of the value under suspicion.
    ///
    /// **Compares two runtime types, never a type against a marker.** That
    /// distinction is the whole point and callers must preserve it: a
    /// marker-keyed check (`W::narrow`) asks "is this *some* value of
    /// `W`", which for the erased [`IntDyn`](crate::int_width::IntDyn) /
    /// [`FloatDyn`](crate::float_kind::FloatDyn) markers means "any
    /// integer" / "any float" and would silently drop the width/kind
    /// check this performs. Reach for `narrow` only where the expected
    /// type is *statically* fixed (e.g. an icmp result is always `i1`),
    /// never where it comes from an operand or a declared variable.
    ///
    /// Two kinds get a dedicated error instead of
    /// [`IrError::TypeMismatch`], because [`TypeKindLabel`] collapses each
    /// of them into one variant that omits the only fact distinguishing
    /// the two sides:
    ///
    /// - **Integer width** drift reports
    ///   [`IrError::OperandWidthMismatch`]: `TypeKindLabel` has a
    ///   *single*, width-less `Integer` variant, so an i32-vs-i64 drift
    ///   would otherwise read "expected integer, got integer" — true, and
    ///   silent about the only fact that distinguishes them. This mirrors
    ///   the split `IntValue`'s `TryFrom<Value>` performs (`value.rs`),
    ///   for the same reason.
    /// - **Pointer address space** drift reports
    ///   [`IrError::AddressSpaceMismatch`], the identical argument applied
    ///   to the single, address-space-less `Pointer` variant. It needs its
    ///   own error rather than reusing `OperandWidthMismatch`: an address
    ///   space is not a width, and `lhs`/`rhs` bit counts would misname
    ///   what the numbers are.
    ///
    /// Both arms fire only when the two sides *share* the kind. A genuine
    /// cross-kind drift (`i32` vs `ptr`) falls through to the general arm,
    /// where the labels are already exactly the right amount of detail --
    /// never an `AddressSpaceMismatch` about an address space one side
    /// does not have. Float kinds need no special case either:
    /// `TypeKindLabel` has a distinct variant per kind
    /// (`Half`/`Float`/`Double`/…), so their `TypeMismatch` already names
    /// both sides precisely — they too fall through.
    ///
    /// No false rejections: `llvm_context.rs` memoizes `int_type(bits)` by
    /// width and `ptr_type(addr_space)` by address space, so `TypeSlot`
    /// equality is structural type equality — a correctly typed value
    /// always compares equal. Cost is one `ModuleId` compare (the admission
    /// of `got`) and one `TypeSlot` compare.
    ///
    /// Errors with [`IrError::ForeignType`] if `got` belongs to another module.
    pub(crate) fn require_match(self, got: Self) -> IrResult<()> {
        // `got` is admitted against this type's module first: two modules'
        // arenas can hold different types at one slot, so a bare slot
        // comparison would accept a type of another module that merely shares
        // the number — and the arms below would describe it as a width or
        // address-space drift it is not.
        if self.id == got.slot_in(self.module.id())? {
            return Ok(());
        }
        let (expected_data, got_data) = (self.data(), got.data());
        Err(match (expected_data.as_integer(), got_data.as_integer()) {
            (Some(lhs), Some(rhs)) => IrError::OperandWidthMismatch { lhs, rhs },
            _ => match (expected_data.as_pointer(), got_data.as_pointer()) {
                (Some(expected), Some(got)) => IrError::AddressSpaceMismatch { expected, got },
                // Every failure here is an *identity* mismatch — the guard
                // above compares slots within one module — so the kinds can
                // agree while the types differ. Reporting labels alone rendered
                // "expected struct, got struct" for two distinct structs, and
                // the two arms above are the special cases that were added to
                // dodge that for integers and pointers rather than to fix it.
                _ => IrError::TypeIdentityMismatch {
                    expected: self.rendered(),
                    got: got.rendered(),
                },
            },
        })
    }

    /// Analysis-mode discriminator. Pattern-match here for read-only IR
    /// inspection.
    pub fn kind(self) -> TypeKind {
        match self.data() {
            TypeData::Void => TypeKind::Void,
            TypeData::Half => TypeKind::Half,
            TypeData::Bfloat => TypeKind::Bfloat,
            TypeData::Float => TypeKind::Float,
            TypeData::Double => TypeKind::Double,
            TypeData::X86Fp80 => TypeKind::X86Fp80,
            TypeData::Fp128 => TypeKind::Fp128,
            TypeData::PpcFp128 => TypeKind::PpcFp128,
            TypeData::X86Amx => TypeKind::X86Amx,
            TypeData::WasmExnRef => TypeKind::WasmExnRef,
            TypeData::Label => TypeKind::Label,
            TypeData::Metadata => TypeKind::Metadata,
            TypeData::Token => TypeKind::Token,
            TypeData::Integer { bits } => TypeKind::Integer { bits: *bits },
            TypeData::Pointer { addr_space } => TypeKind::Pointer {
                addr_space: *addr_space,
            },
            TypeData::Function { .. } => TypeKind::Function,
            TypeData::Array { .. } => TypeKind::Array,
            TypeData::FixedVector { .. } => TypeKind::FixedVector,
            TypeData::ScalableVector { .. } => TypeKind::ScalableVector,
            TypeData::Struct(_) => TypeKind::Struct,
            TypeData::TargetExt(_) => TypeKind::TargetExt,
        }
    }

    /// `TypeKindLabel` for diagnostics.
    pub fn kind_label(self) -> TypeKindLabel {
        self.data().kind_label()
    }

    /// This type's kind *and* printed form, for a diagnostic that compares two
    /// runtime types.
    ///
    /// [`kind_label`](Self::kind_label) is enough when the expectation is
    /// fixed at the call site ("must be an integer"). It is not enough when
    /// both sides are runtime types: two structs both label `struct`, so a
    /// diagnostic built from labels alone renders "expected struct, got
    /// struct". [`RenderedType`] carries the spelling too, and this is its
    /// only constructor — which is what keeps its two halves from disagreeing.
    ///
    /// Allocates, so it belongs on an error path.
    pub fn rendered(self) -> RenderedType {
        RenderedType::new(self.kind_label(), self.to_string().into_boxed_str())
    }

    // ---- LLVM-style predicates (`Type.h`) ----

    #[inline]
    pub fn is_void(self) -> bool {
        matches!(self.data(), TypeData::Void)
    }
    #[inline]
    pub fn is_integer(self) -> bool {
        matches!(self.data(), TypeData::Integer { .. })
    }
    #[inline]
    pub fn is_pointer(self) -> bool {
        matches!(self.data(), TypeData::Pointer { .. })
    }
    #[inline]
    pub fn is_function(self) -> bool {
        matches!(self.data(), TypeData::Function { .. })
    }
    #[inline]
    pub fn is_array(self) -> bool {
        matches!(self.data(), TypeData::Array { .. })
    }
    #[inline]
    pub fn is_struct(self) -> bool {
        matches!(self.data(), TypeData::Struct(_))
    }
    #[inline]
    pub fn is_label(self) -> bool {
        matches!(self.data(), TypeData::Label)
    }
    #[inline]
    pub fn is_metadata(self) -> bool {
        matches!(self.data(), TypeData::Metadata)
    }
    #[inline]
    pub fn is_token(self) -> bool {
        matches!(self.data(), TypeData::Token)
    }
    #[inline]
    pub fn is_target_ext(self) -> bool {
        matches!(self.data(), TypeData::TargetExt(_))
    }

    /// `true` for any of fixed / scalable vector. Mirrors `isVectorTy`.
    #[inline]
    pub fn is_vector(self) -> bool {
        matches!(
            self.data(),
            TypeData::FixedVector { .. } | TypeData::ScalableVector { .. }
        )
    }

    /// Mirrors `isIEEELikeFPTy`.
    pub fn is_ieee_like_fp(self) -> bool {
        is_ieee_like_fp_data(self.data())
    }

    /// Mirrors `isFloatingPointTy`.
    pub fn is_floating_point(self) -> bool {
        is_floating_point_data(self.data())
    }

    /// Mirrors `isFPOrFPVectorTy` — a floating-point type, or a fixed or
    /// scalable vector whose element is one.
    ///
    /// This is **not** the predicate that decides whether a `call`, `select`
    /// or `phi` is an `FPMathOperator` and may therefore carry fast-math
    /// flags: `FPMathOperator::classof` asks
    /// [`is_supported_floating_point_type`](crate::operator::is_supported_floating_point_type),
    /// which also accepts a homogeneous floating-point aggregate. It *is* the
    /// predicate `parseCompare`'s `FCmp` arm and `parseAtomicRMW`'s
    /// floating-point-operand check ask.
    pub fn is_float_or_float_vector(self) -> bool {
        is_float_or_float_vector(self.module.module(), self.id)
    }

    /// Mirrors `isAggregateType`. Vectors are first-class but not
    /// aggregate per LangRef.
    pub fn is_aggregate(self) -> bool {
        matches!(self.data(), TypeData::Array { .. } | TypeData::Struct(_))
    }

    /// Mirrors `isSingleValueType`.
    pub fn is_single_value(self) -> bool {
        self.is_floating_point()
            || self.is_integer()
            || self.is_pointer()
            || self.is_vector()
            || matches!(self.data(), TypeData::X86Amx)
            || self.is_target_ext()
    }

    /// Mirrors `Type::isSized` together with `StructType::isSized`. Composite
    /// types recurse; opaque named structs remain unsized until their body is
    /// filled; a struct holding a scalable vector is unsized unless *every*
    /// element is that same scalable vector.
    ///
    /// Upstream's `Visited` set is an optional parameter that most callers
    /// leave null; `LLParser`'s `getelementptr` paths are among the few that
    /// supply one. llvmkit always threads it. On every constructible type the
    /// answer is identical — `StructType::checkBody` already rejects a body
    /// that reaches its own struct, so no cycle exists to find — but a
    /// predicate that recurses on its input should not rely on a guard in
    /// another file staying complete, and house law forbids the stack
    /// overflow that would follow if it ever did not.
    pub fn is_sized(self) -> bool {
        is_sized(self.module.module(), self.id, &mut HashSet::new())
    }

    /// LLVM Type::containsNonLocalTargetExtType, for stack allocation.
    /// Arrays and structures expose their member types to this rule.
    pub(crate) fn contains_non_local_target_ext_type(self) -> bool {
        fn contains<B: ModuleBrand, C: Capability>(
            ty: Type<'_, B, C>,
            visited: &mut HashSet<TypeSlot>,
        ) -> bool {
            match ty.data() {
                TypeData::Array { elem, .. } => contains(Type::new(*elem, ty.module), visited),
                TypeData::Struct(data) => {
                    if let Some(answer) = data.non_local_target_ext.get() {
                        return answer;
                    }
                    let body = data.body.borrow();
                    let Some(body) = body.as_ref() else {
                        return false;
                    };
                    if !visited.insert(ty.id) {
                        return false;
                    }
                    let answer = body
                        .elements
                        .iter()
                        .any(|&field| contains(Type::new(field, ty.module), visited));
                    data.non_local_target_ext.set(Some(answer));
                    answer
                }
                TypeData::TargetExt(_) => !crate::TargetExtType::new(ty.id, ty.module)
                    .has_property(crate::TargetExtProperty::CanBeLocal),
                _ => false,
            }
        }

        contains(self, &mut HashSet::new())
    }

    /// Mirrors `Type::isScalableTy`: whether this type *is* or *contains* a
    /// scalable vector, counting a target extension type whose layout type is
    /// one (`Type::isScalableTargetExtTy`).
    ///
    /// Distinct from `VectorType::is_scalable`, which asks only whether *that*
    /// vector is scalable. This walks array elements and struct bodies, so
    /// `[4 x { <vscale x 2 x i32> }]` answers `true`.
    pub fn is_scalable(self) -> bool {
        is_scalable(self.module.module(), self.id, &mut HashSet::new())
    }

    /// Mirrors `Type::isFirstClassType`: every `TypeID` *except*
    /// `Function`, `Void`, and *opaque* identified structs.
    pub fn is_first_class(self) -> bool {
        match self.data() {
            TypeData::Function { .. } | TypeData::Void => false,
            TypeData::Struct(s) => s.body.borrow().is_some(),
            _ => true,
        }
    }

    // ---- Scalar / vector projection (`Type.h`) ----

    /// The element type of a vector, or `self` for anything else.
    /// Mirrors `Type::getScalarType`.
    pub fn scalar_type(self) -> Self {
        Type::new(scalar_type_slot(self.module.module(), self.id), self.module)
    }

    /// Element count of a vector — the exact count of a fixed vector, the
    /// *minimum* count of a scalable one (`ElementCount::getKnownMinValue`).
    /// `None` for a non-vector. Never zero: a vector has at least one lane
    /// (`FixedVectorType::get` and `ScalableVectorType::get` assert it).
    ///
    /// The count alone does not say whether the vector is scalable, so two
    /// equal counts are not two equal `ElementCount`s.
    pub fn vector_element_count(self) -> Option<NonZeroU32> {
        self.data().element_count().map(|count| count.min)
    }

    /// Bit width of this type's *scalar* type, or 0 where LLVM has no answer.
    /// Mirrors `Type::getScalarSizeInBits`, whose zero return is the "not a
    /// sized primitive" signal the cast table relies on.
    pub fn scalar_size_in_bits(self) -> u32 {
        // "It is safe to assume that the scalar types have a fixed size." It is
        // `unsigned` upstream too, and no scalar is wider than `MAX_INT_BITS`.
        u32::try_from(
            self.scalar_type()
                .primitive_size_in_bits()
                .known_min_value(),
        )
        .unwrap_or(u32::MAX)
    }

    /// Mirrors `Type::getPrimitiveSizeInBits`: the bit width of a primitive
    /// or vector of primitives, and 0 for everything else. The product is 64
    /// bits wide: 2^32 lanes of the widest element fit.
    pub fn primitive_size_in_bits(self) -> BitSize {
        // Upstream's `ETS.getFixedValue()`, behind an `assert`: an element is
        // never a vector, so its size is fixed.
        let element_bits = |elem: TypeSlot| {
            Type::new(elem, self.module)
                .primitive_size_in_bits()
                .known_min_value()
        };
        match self.data() {
            TypeData::Half | TypeData::Bfloat => BitSize::fixed(16),
            TypeData::Float => BitSize::fixed(32),
            TypeData::Double => BitSize::fixed(64),
            TypeData::X86Fp80 => BitSize::fixed(80),
            TypeData::Fp128 | TypeData::PpcFp128 => BitSize::fixed(128),
            TypeData::X86Amx => BitSize::fixed(8192),
            TypeData::Integer { bits } => BitSize::fixed(u64::from(*bits)),
            TypeData::FixedVector { elem, n } => {
                BitSize::fixed(element_bits(*elem) * u64::from(n.get()))
            }
            TypeData::ScalableVector { elem, min } => {
                BitSize::scalable(element_bits(*elem) * u64::from(min.get()))
            }
            _ => BitSize::fixed(0),
        }
    }

    /// Mirrors `Type::isIntOrIntVectorTy`.
    pub fn is_int_or_int_vector(self) -> bool {
        is_int_or_int_vector(self.module.module(), self.id)
    }

    /// Mirrors `Type::isIntegerTy(unsigned BitWidth)`.
    #[inline]
    pub fn is_integer_of_width(self, bit_width: u32) -> bool {
        matches!(self.data(), TypeData::Integer { bits } if *bits == bit_width)
    }

    /// Mirrors `Type::isIntOrIntVectorTy(unsigned BitWidth)` — the width-taking
    /// overload, `getScalarType()->isIntegerTy(BitWidth)`. `i1`/`<N x i1>` is
    /// the width every caller here asks for, and is what `m_LogicalOp`'s
    /// `LogicalOp_match` and `isImpliedCondition`'s entry assertion require.
    #[inline]
    pub fn is_int_or_int_vector_of_width(self, bit_width: u32) -> bool {
        self.scalar_type().is_integer_of_width(bit_width)
    }

    /// Mirrors `Type::isPtrOrPtrVectorTy`.
    pub fn is_ptr_or_ptr_vector(self) -> bool {
        is_ptr_or_ptr_vector(self.module.module(), self.id)
    }

    /// Address space of a pointer type, or `None` if this is not one.
    /// Mirrors `PointerType::getAddressSpace` with the null check folded in
    /// (design law 3: the `dyn_cast` plus null test becomes an `Option`).
    pub fn pointer_address_space(self) -> Option<AddressSpace> {
        match self.data() {
            TypeData::Pointer { addr_space } => Some(*addr_space),
            _ => None,
        }
    }

    // ---- Element / shape validity (`Type.cpp`) ----
    //
    // Deny-lists, not allow-lists, except for vectors — reproduced in that
    // shape so a type kind added later keeps upstream's default answer.

    /// Mirrors `StructType::isValidElementType`.
    pub fn is_valid_struct_element(self) -> bool {
        !matches!(
            self.data(),
            TypeData::Void
                | TypeData::Label
                | TypeData::Metadata
                | TypeData::Function { .. }
                | TypeData::Token
        )
    }

    /// Mirrors `ArrayType::isValidElementType`, which additionally denies
    /// `x86_amx` where the struct predicate does not.
    pub fn is_valid_array_element(self) -> bool {
        self.is_valid_struct_element() && !matches!(self.data(), TypeData::X86Amx)
    }

    /// Mirrors `VectorType::isValidElementType` — the one *allow*-list in the
    /// family: integers, floats, pointers, and target extension types that
    /// declare `CanBeVectorElement`.
    ///
    /// Upstream also admits `TypedPointerTyID`, for the vectors a DXIL or
    /// SPIR-V backend builds in its analyses. llvmkit has no IR type that is a
    /// typed pointer (`TypedPointerType` is analysis-only, as its header
    /// requires), so the arm has nothing to admit.
    pub fn is_valid_vector_element(self) -> bool {
        match self.data() {
            TypeData::Integer { .. } | TypeData::Pointer { .. } => true,
            TypeData::TargetExt(_) => crate::derived_types::TargetExtType::try_from(self)
                .is_ok_and(|t| {
                    t.has_property(crate::derived_types::TargetExtProperty::CanBeVectorElement)
                }),
            _ => self.is_floating_point(),
        }
    }

    /// Mirrors `PointerType::isValidElementType`. Only reachable through
    /// legacy typed-pointer syntax; opaque `ptr` has no element type.
    pub fn is_valid_pointer_element(self) -> bool {
        !matches!(
            self.data(),
            TypeData::Void
                | TypeData::Label
                | TypeData::Metadata
                | TypeData::Token
                | TypeData::X86Amx
        )
    }

    /// Mirrors `FunctionType::isValidReturnType`.
    pub fn is_valid_function_return(self) -> bool {
        !matches!(
            self.data(),
            TypeData::Function { .. } | TypeData::Label | TypeData::Metadata
        )
    }

    /// Mirrors `FunctionType::isValidArgumentType`.
    pub fn is_valid_function_argument(self) -> bool {
        self.is_first_class() && !self.is_label()
    }
}

/// Public discriminator for analysis-mode pattern matching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeKind {
    Void,
    Half,
    Bfloat,
    Float,
    Double,
    X86Fp80,
    Fp128,
    PpcFp128,
    X86Amx,
    WasmExnRef,
    Label,
    Metadata,
    Token,
    Integer { bits: u32 },
    Pointer { addr_space: AddressSpace },
    Function,
    Array,
    FixedVector,
    ScalableVector,
    Struct,
    TargetExt,
}

// --------------------------------------------------------------------------
// Display
// --------------------------------------------------------------------------

impl<'ctx, B: ModuleBrand, C: Capability> fmt::Display for Type<'ctx, B, C> {
    /// IR-textual form. Placeholder until the full `AsmWriter.cpp` port
    /// lands; deterministic but not a faithful reproduction of every
    /// LLVM corner case (notably padding/alignment annotations).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.module
            .module()
            .with_assembly_observation(|| self.fmt_type(f))
    }
}

impl<B: ModuleBrand, C: Capability> Type<'_, B, C> {
    fn fmt_type(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.data() {
            TypeData::Void => f.write_str("void"),
            TypeData::Half => f.write_str("half"),
            TypeData::Bfloat => f.write_str("bfloat"),
            TypeData::Float => f.write_str("float"),
            TypeData::Double => f.write_str("double"),
            TypeData::X86Fp80 => f.write_str("x86_fp80"),
            TypeData::Fp128 => f.write_str("fp128"),
            TypeData::PpcFp128 => f.write_str("ppc_fp128"),
            TypeData::X86Amx => f.write_str("x86_amx"),
            TypeData::WasmExnRef => f.write_str("exnref"),
            TypeData::Label => f.write_str("label"),
            TypeData::Metadata => f.write_str("metadata"),
            TypeData::Token => f.write_str("token"),
            TypeData::Integer { bits } => write!(f, "i{bits}"),
            // `case Type::PointerTyID:` in `TypePrinting::print` — `OS <<
            // "ptr"` then `printAddressSpace(M, PTy->getAddressSpace(), OS)`
            // with the routine's default prefix `" "` and empty suffix. Shared
            // with the four other call sites so the unported
            // `PrintAddrspaceName` branch stays a one-place fix.
            TypeData::Pointer { addr_space } => {
                f.write_str("ptr")?;
                crate::asm_writer::print_address_space(f, *addr_space, " ", "", false)
            }
            TypeData::Function {
                ret,
                params,
                is_var_arg,
            } => {
                let m = self.module;
                write!(f, "{} (", Type::new(*ret, m))?;
                let mut first = true;
                for p in params.iter() {
                    if !first {
                        f.write_str(", ")?;
                    }
                    first = false;
                    write!(f, "{}", Type::new(*p, m))?;
                }
                if *is_var_arg {
                    if !first {
                        f.write_str(", ")?;
                    }
                    f.write_str("...")?;
                }
                f.write_str(")")
            }
            TypeData::Array { elem, n } => {
                write!(f, "[{n} x {}]", Type::new(*elem, self.module))
            }
            TypeData::FixedVector { elem, n } => {
                write!(f, "<{n} x {}>", Type::new(*elem, self.module))
            }
            TypeData::ScalableVector { elem, min } => {
                write!(f, "<vscale x {min} x {}>", Type::new(*elem, self.module))
            }
            TypeData::Struct(s) => {
                // An identified struct prints as its *reference*, never as its
                // body: `%name`, or `%N` for an anonymous one, whose number is
                // its position among the module's anonymous identified structs
                // (`TypePrinting::NumberedTypes`). Only a literal struct spells
                // its body inline.
                if let Some(name) = s.identity.name(self.module.module().context()) {
                    return crate::asm_writer::fmt_llvm_name(f, "%", name);
                }
                if s.identity.is_anonymous_identified() {
                    return match self
                        .module
                        .module()
                        .context()
                        .anonymous_identified_struct_number(self.id)
                    {
                        Some(number) => write!(f, "%{number}"),
                        None => f.write_str("%<unnumbered>"),
                    };
                }
                let body = s.body.borrow();
                let body = body.as_ref().expect("literal struct must have body");
                let m = self.module;
                if body.packed {
                    f.write_str("<{ ")?;
                } else {
                    f.write_str("{ ")?;
                }
                let mut first = true;
                for e in body.elements.iter() {
                    if !first {
                        f.write_str(", ")?;
                    }
                    first = false;
                    write!(f, "{}", Type::new(*e, m))?;
                }
                if body.packed {
                    f.write_str(" }>")
                } else {
                    f.write_str(" }")
                }
            }
            TypeData::TargetExt(t) => {
                write!(f, "target(\"{}\"", t.name)?;
                for tp in t.type_params.iter() {
                    write!(f, ", {}", Type::new(*tp, self.module))?;
                }
                for ip in t.int_params.iter() {
                    write!(f, ", {ip}")?;
                }
                f.write_str(")")
            }
        }
    }
}

// --------------------------------------------------------------------------
// Helpers
// --------------------------------------------------------------------------

/// `ty` under [`DynBrand`](crate::DynBrand) at [`ReadOnly`](crate::ReadOnly),
/// for the layout queries ([`DataLayout`](crate::DataLayout)'s) declared over
/// erased types. The one copy: `value_tracking`, `demanded_bits`,
/// `constant_folding` and `constant_fold` import it. The brand changes and
/// the module does not, and reading is a subset of mutating, so no check is
/// owed.
pub(crate) fn erase_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> Type<'ctx, crate::DynBrand, crate::ReadOnly> {
    Type {
        id: ty.id,
        module: ModuleRef::new(ty.module.module()),
    }
}

/// `Type::getScalarType` one layer below [`Type::scalar_type`].
///
/// The scalar/vector projection family needs a slot-level form because
/// `constants.rs`, `verifier.rs` and `value_tracking.rs` reach it from inside
/// routines that hold a `&ModuleCore` and a `TypeSlot` and cannot construct a
/// `Type` view. These four are the one implementation of each predicate; the
/// `Type` methods above are thin wrappers, not second copies.
pub(crate) fn scalar_type_slot(module: &ModuleCore, id: TypeSlot) -> TypeSlot {
    match module.context().type_data(id) {
        TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => *elem,
        _ => id,
    }
}

/// `Type::isIntOrIntVectorTy`, at the slot layer.
pub(crate) fn is_int_or_int_vector(module: &ModuleCore, id: TypeSlot) -> bool {
    matches!(
        module.context().type_data(scalar_type_slot(module, id)),
        TypeData::Integer { .. }
    )
}

/// `Type::isPtrOrPtrVectorTy`, at the slot layer.
pub(crate) fn is_ptr_or_ptr_vector(module: &ModuleCore, id: TypeSlot) -> bool {
    matches!(
        module.context().type_data(scalar_type_slot(module, id)),
        TypeData::Pointer { .. }
    )
}

/// `Type::isFPOrFPVectorTy`, at the slot layer.
pub(crate) fn is_float_or_float_vector(module: &ModuleCore, id: TypeSlot) -> bool {
    is_floating_point_data(module.context().type_data(scalar_type_slot(module, id)))
}

/// `Type::isIEEELikeFPTy` against the payload, so [`Type::is_ieee_like_fp`] and
/// the slot-layer predicates share one list rather than restating it.
pub(crate) fn is_ieee_like_fp_data(data: &TypeData) -> bool {
    matches!(
        data,
        TypeData::Half | TypeData::Bfloat | TypeData::Float | TypeData::Double | TypeData::Fp128
    )
}

/// `Type::isFloatingPointTy` against the payload.
pub(crate) fn is_floating_point_data(data: &TypeData) -> bool {
    is_ieee_like_fp_data(data) || matches!(data, TypeData::X86Fp80 | TypeData::PpcFp128)
}

/// Mirrors `Type::isSized(SmallPtrSetImpl<Type *> *Visited)`. `visited` is a
/// set, as upstream's is: a list searched on every struct made a wide struct
/// of distinct struct fields quadratic.
pub(crate) fn is_sized(module: &ModuleCore, id: TypeSlot, visited: &mut HashSet<TypeSlot>) -> bool {
    let data = module.context().type_data(id);
    match data {
        TypeData::Void
        | TypeData::Label
        | TypeData::Metadata
        | TypeData::Token
        | TypeData::WasmExnRef
        | TypeData::Function { .. } => false,
        TypeData::Half
        | TypeData::Bfloat
        | TypeData::Float
        | TypeData::Double
        | TypeData::X86Fp80
        | TypeData::Fp128
        | TypeData::PpcFp128
        | TypeData::X86Amx
        | TypeData::Integer { .. }
        | TypeData::Pointer { .. } => true,
        TypeData::Array { elem, .. }
        | TypeData::FixedVector { elem, .. }
        | TypeData::ScalableVector { elem, .. } => is_sized(module, *elem, visited),
        // `Type::isSizedDerivedType` asks the *layout* type, so an extension
        // with no layout — upstream's `void` default, llvmkit's `None` — is
        // unsized rather than trivially sized.
        TypeData::TargetExt(_) => crate::data_layout::target_ext_layout_type(module, id)
            .is_some_and(|layout| is_sized(module, layout, visited)),
        TypeData::Struct(_) => struct_is_sized(module, id, visited),
    }
}

/// Mirrors `StructType::isSized`: an opaque body is unsized, a cycle answers
/// `false`, and an element that is or contains a scalable vector makes the
/// struct unsized — unless the body is homogeneously that scalable vector,
/// which upstream special-cases before the loop.
fn struct_is_sized(module: &ModuleCore, id: TypeSlot, visited: &mut HashSet<TypeSlot>) -> bool {
    let TypeData::Struct(data) = module.context().type_data(id) else {
        return false;
    };
    // `if ((getSubclassData() & SCDB_IsSized) != 0) return true;` — first,
    // before `Visited`, which is what lets a struct reached twice (a field
    // type repeated, or shared two levels down) answer true the second time:
    // `Visited` keeps every struct it has seen, finished or not.
    if data.sized.get() == SizedMemo::Sized {
        return true;
    }
    let borrowed = data.body.borrow();
    let Some(body) = borrowed.as_ref() else {
        return false;
    };
    // `if (Visited && !Visited->insert(...).second) return false;`
    if !visited.insert(id) {
        return false;
    }
    if contains_homogeneous_scalable_vector_types(module, &body.elements) {
        data.sized.set(SizedMemo::Sized);
        return true;
    }
    let sized = body.elements.iter().all(|elem| {
        // Upstream asks `isScalableTy()` with a *fresh* visited set here.
        !is_scalable(module, *elem, &mut HashSet::new()) && is_sized(module, *elem, visited)
    });
    if sized {
        data.sized.set(SizedMemo::Sized);
    }
    sized
}

/// Mirrors `StructType::containsHomogeneousTypes`:
/// `!ElementTys.empty() && all_equal(ElementTys)`. Types are uniqued, so
/// `all_equal` is slot equality.
pub(crate) fn contains_homogeneous_types(elements: &[TypeSlot]) -> bool {
    let Some(first) = elements.first() else {
        return false;
    };
    elements.iter().all(|elem| elem == first)
}

/// Mirrors `StructType::containsHomogeneousScalableVectorTypes`, which is a
/// first-element test followed by a `containsHomogeneousTypes()` call — so
/// this is that call, not a second copy of its body.
fn contains_homogeneous_scalable_vector_types(module: &ModuleCore, elements: &[TypeSlot]) -> bool {
    let Some(first) = elements.first() else {
        return false;
    };
    if !matches!(
        module.context().type_data(*first),
        TypeData::ScalableVector { .. }
    ) {
        return false;
    }
    contains_homogeneous_types(elements)
}

/// Mirrors `Type::isScalableTy` and `StructType::isScalableTy`, including
/// `Type::isScalableTargetExtTy`. Note that upstream does *not* recurse
/// through a fixed vector's element type here — a fixed vector of scalable
/// vectors is unrepresentable — so neither does this.
pub(crate) fn is_scalable(
    module: &ModuleCore,
    id: TypeSlot,
    visited: &mut HashSet<TypeSlot>,
) -> bool {
    match module.context().type_data(id) {
        TypeData::Array { elem, .. } => is_scalable(module, *elem, visited),
        // `StructType::isScalableTy`, in its order: the two remembered
        // answers, then `Visited`, then the fields. An opaque struct has no
        // fields to find one in, and remembers nothing, since a later body
        // may hold one.
        TypeData::Struct(data) => {
            match data.scalable.get() {
                ScalableMemo::Scalable => return true,
                ScalableMemo::NotScalable => return false,
                ScalableMemo::Unknown => {}
            }
            if !visited.insert(id) {
                return false;
            }
            let borrowed = data.body.borrow();
            let Some(body) = borrowed.as_ref() else {
                return false;
            };
            let scalable = body
                .elements
                .iter()
                .any(|elem| is_scalable(module, *elem, visited));
            data.scalable.set(if scalable {
                ScalableMemo::Scalable
            } else {
                ScalableMemo::NotScalable
            });
            scalable
        }
        TypeData::ScalableVector { .. } => true,
        TypeData::TargetExt(_) => crate::data_layout::target_ext_layout_type(module, id)
            .is_some_and(|layout| {
                matches!(
                    module.context().type_data(layout),
                    TypeData::ScalableVector { .. }
                )
            }),
        _ => false,
    }
}

// --------------------------------------------------------------------------
// Sealed marker trait
// --------------------------------------------------------------------------

/// Sealed crate-private supertrait. The empty trait pattern from Rust
/// API Guidelines `C-SEALED`: external crates cannot implement
/// [`IrType`] (or any other sealed trait in this crate) so the kind set
/// stays closed and we can add trait methods non-breakingly.
pub(crate) mod sealed {
    pub trait Sealed {}
}

/// Marker trait implemented by every typed type-handle (`IntType`,
/// `FloatType`, `PointerType`, ..., plus the erased [`Type`] itself).
///
/// Sealed: the closed set of LLVM type kinds is part of the IR spec,
/// not an extension point. Bound generic code with `T: IrType<'ctx>`
/// when a function should accept any type without enumerating every
/// concrete handle.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an LLVM IR type",
    label = "expected an IR type handle (`IntType`, `PointerType`, `Type`, …)",
    note = "an analysis-only type such as `TypedPointerType` never appears in LLVM IR \
            (`TypedPointerType.h`: \"not legal to use this type ... in LLVM IR\")"
)]
pub trait IrType<'ctx, B: ModuleBrand>:
    sealed::Sealed + Copy + Sized + core::fmt::Debug + CapabilityOf
{
    /// Widen to the erased [`Type`] handle, at the same capability.
    fn as_type(self) -> Type<'ctx, B, Self::Capability>;
}

impl<'ctx, B: ModuleBrand, C: Capability> sealed::Sealed for Type<'ctx, B, C> {}
impl<'ctx, B: ModuleBrand, C: Capability> IrType<'ctx, B> for Type<'ctx, B, C> {
    #[inline]
    fn as_type(self) -> Type<'ctx, B, C> {
        self
    }
}

/// A type handle's route to the arena [`TypeSlot`] it names: one checked door
/// and one unchecked door — the type twin of `ValueSlotAccess` in `value.rs`.
///
/// Each module interns types in its own arena, so a type handle's slot means
/// something only in the module that minted it, exactly as a value handle's
/// does, and two modules sharing a brand accept each other's type handles
/// without a type error.
///
/// - [`slot_in`](Self::slot_in) is the **checked door**. It refuses a handle
///   minted by a module other than `owner` with [`IrError::ForeignType`]; a
///   boundary — a site where a caller's type meets a second module — takes it
///   before the slot is stored or looked up.
/// - [`slot_trusting_same_module`](Self::slot_trusting_same_module) is the
///   **unchecked door**: the slot, trusting that it is used only with the
///   handle's own module.
///
/// Crate-private and blanket-implemented over [`IrType`], so every type handle
/// has both doors under the same two names and nothing outside the crate has
/// either.
pub(crate) trait TypeSlotAccess<'ctx, B: ModuleBrand>: IrType<'ctx, B> {
    /// The checked door: this handle's slot, if `owner` minted the handle;
    /// [`IrError::ForeignType`] otherwise.
    #[inline]
    fn slot_in(self, owner: ModuleId) -> IrResult<TypeSlot> {
        let ty = self.as_type();
        if ty.module.id() != owner {
            return Err(IrError::ForeignType);
        }
        Ok(ty.id)
    }

    /// The unchecked door: this handle's slot, trusting that the caller uses
    /// it only with the handle's own module.
    #[inline]
    fn slot_trusting_same_module(self) -> TypeSlot {
        self.as_type().id
    }
}

impl<'ctx, B: ModuleBrand, T: IrType<'ctx, B>> TypeSlotAccess<'ctx, B> for T {}

#[cfg(test)]
mod tests {
    use super::TypeSlotAccess;
    use crate::{IrError, Module};

    /// `Type::require_match` admits the type it is given through the checked
    /// door, so a type of another module at the same arena slot is refused as
    /// `ForeignType` rather than matched. The home `i32` is the positive
    /// control, and the first assertion checks the premise that the two
    /// `i32`s really do share a slot.
    ///
    /// No upstream counterpart: upstream compares `Type *`s, whose identity
    /// is the object's.
    #[test]
    fn require_match_refuses_a_type_of_another_module_at_the_same_slot() {
        let home = Module::dynamic("home").expect("create test module");
        let foreign = Module::dynamic("foreign").expect("create test module");
        let home_i32 = home.i32_type().as_type();
        let foreign_i32 = foreign.i32_type().as_type();
        assert_eq!(
            home_i32.slot_trusting_same_module(),
            foreign_i32.slot_trusting_same_module(),
            "premise: both modules intern i32 at one slot"
        );
        assert!(home_i32.require_match(home.i32_type().as_type()).is_ok());
        let refused = home_i32.require_match(foreign_i32);
        assert!(matches!(refused, Err(IrError::ForeignType)), "{refused:?}");
    }
}
