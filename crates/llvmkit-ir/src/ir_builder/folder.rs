//! Folder trait for the IR builder. Mirrors
//! `llvm/include/llvm/IR/IRBuilderFolder.h`.
//!
//! Upstream returns `Value *` from every hook, with `nullptr` meaning
//! "no fold". The Rust analog uses `IrResult<Option<Value<'ctx, B>>>`:
//! `Ok(None)` declines to fold, `Ok(Some(_))` returns an existing value
//! or constant, and `Err(_)` reports a malformed custom-folder result.

use super::{
    BinaryIntrinsic, BinaryOpcode, CastOpcode, CmpPredicate, Constant, FastMathFlags,
    GepNoWrapFlags, InstructionView, IrResult, ModuleBrand, Type, UnaryOpcode, Value,
};
use crate::cmp_predicate::{FloatPredicate, IntPredicate};
use crate::derived_types::{FloatType, IntType};
use crate::float_kind::FloatKind;
use crate::instr_types::ShuffleMaskElem;
use crate::instr_types::{ExactFlags, OverflowFlags};
use crate::int_width::IntWidth;
use crate::module::{ModuleId, ModuleRef};
use crate::value::{FloatValue, IntValue, Typed, ValueSlotAccess};
use crate::{Branded, CrateOnly, IsValue, LayoutToken, ReadOnly};

/// Authority for a single folder hook that may intern a new constant user.
///
/// A general layout edit would invalidate a builder's insertion point. This
/// loan can only be forwarded to another hook. It has no editing methods
/// and cannot outlive the builder invocation or the layout token's loan.
/// A direct caller obtains it from [`LayoutToken::fold_writer`].
#[derive(Branded)]
#[branded(Debug)]
pub struct FoldWriter<'edit, B: ModuleBrand> {
    owner: ModuleRef<'edit, B, ReadOnly>,
}

impl<'edit, B: ModuleBrand> FoldWriter<'edit, B> {
    #[inline]
    pub(crate) fn owner(self) -> ModuleRef<'edit, B, ReadOnly> {
        self.owner
    }

    /// A custom folder may forward a different leading operand. Admit the
    /// operand before the built-in folder reads or publishes anything.
    #[inline]
    pub(crate) fn admit<'ctx>(
        self,
        operand: impl IsValue<'ctx, B>,
    ) -> IrResult<crate::layout_token::ConstantPublication<'edit>> {
        operand.slot_in(self.owner.id())?;
        // slot_in already checked coherence. A fold that interns a constant
        // user can change reverse uses without publishing an instruction.
        self.owner.module().require_no_assembly_observation()?;
        Ok(crate::layout_token::ConstantPublication::from_folder(self))
    }
}

impl<B: ModuleBrand> LayoutToken<'_, B> {
    /// Lend the authority to materialize constant users to one folder hook.
    #[inline]
    pub fn fold_writer(&mut self) -> FoldWriter<'_, B> {
        FoldWriter {
            owner: self.module().module_ref(),
        }
    }
}

impl<'ctx, B, F, S, R> super::IrBuilder<'_, 'ctx, B, F, S, R>
where
    B: ModuleBrand + 'ctx,
    F: IrBuilderFolder<'ctx, B>,
    S: super::BuilderPositionState,
    R: super::ReturnMarker,
{
    #[inline]
    pub(super) fn fold_writer(&self) -> FoldWriter<'_, B> {
        FoldWriter {
            owner: ModuleRef::new(self.module),
        }
    }
}

/// Strategy for folding values during builder calls.
///
/// Hooks that can create a constant user take a [`FoldWriter`]. Custom
/// implementations may pass it to the built-in folder. A hook that only
/// substitutes an existing value can ignore the loan.
///
/// Scalar operations have two kinds of hooks.
///
/// - The erased `*_dyn` hooks (this section) take and return
///   type-erased [`Value`]. They mirror upstream's `Value *`-in,
///   `Value *`-out signatures directly and are what the parser and the
///   `_dyn` builder methods call. Every hook has a default
///   "decline to fold" body (`Ok(None)`), so a folder that overrides
///   only a handful of hooks (e.g. [`super::constant_folder::ConstantFolder`]'s
///   predecessors before this trait grew) still compiles.
/// - The typed hooks are called by statically typed emitters and return
///   typed handles. The builder does **not**
///   take that static marker on trust: its `accept_folded_*` helpers
///   re-check the result's runtime type against the operand's (or the
///   cast's destination) for *every* marker, static ones included. A
///   static `W` is only as honest as whoever built the handle, and the
///   crate-internal `IntValue::from_value_unchecked` mints an
///   `IntValue<W>` without consulting the payload's real type, so the
///   marker is a claim to verify rather than evidence to trust.
///   Defaults delegate to the matching `_dyn` hook and re-narrow by
///   `TypeSlot`, so a folder that only overrides the erased surface keeps
///   today's semantics.
///   Pointer-, vector-, and aggregate-result folds (`fold_gep_dyn`,
///   `fold_select_dyn`, ...) stay erased: a typed pointer hook could now
///   return a `PointerValue` in its operand's address space, but none is
///   built yet, and vector element typing is deferred (T4).
pub trait IrBuilderFolder<'ctx, B: ModuleBrand + 'ctx> {
    fn fold_bin_op_dyn(
        &self,
        _: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (opcode, lhs, rhs);
        Ok(None)
    }

    /// Mirrors `IRBuilderFolder::FoldExactBinOp(Instruction::BinaryOps,
    /// Value *, Value *, bool IsExact)`. `exact` carries upstream's
    /// `IsExact` parameter — the four `udiv` / `sdiv` / `lshr` / `ashr`
    /// emitters reach this hook whether or not the bit is set, exactly as
    /// `IRBuilder::CreateUDiv` and friends call `FoldExactBinOp` with their
    /// `isExact` default of `false`.
    fn fold_exact_bin_op_dyn(
        &self,
        _: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        exact: ExactFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (opcode, lhs, rhs, exact);
        Ok(None)
    }

    fn fold_no_wrap_bin_op_dyn(
        &self,
        _: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        flags: OverflowFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (opcode, lhs, rhs, flags);
        Ok(None)
    }

    fn fold_bin_op_fmf_dyn(
        &self,
        _: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        fmf: FastMathFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (opcode, lhs, rhs, fmf);
        Ok(None)
    }

    fn fold_un_op_fmf_dyn(
        &self,
        _: FoldWriter<'_, B>,
        opcode: UnaryOpcode,
        value: Value<'ctx, B>,
        fmf: FastMathFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (opcode, value, fmf);
        Ok(None)
    }

    fn fold_cmp_dyn(
        &self,
        _: FoldWriter<'_, B>,
        predicate: CmpPredicate,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (predicate, lhs, rhs);
        Ok(None)
    }

    /// A proven refusal to fold before a typed GEP registers its source
    /// type. The caller supplies the pointer and any dynamic index. The
    /// field form's implicit indices are integer constants. The private
    /// token keeps this decision with the built-in folders.
    #[doc(hidden)]
    fn requires_gep_instruction(_operands: &[Value<'ctx, B>], _token: CrateOnly) -> bool {
        false
    }

    /// Ask this folder for a GEP result before requesting an instruction
    /// name. Schema-preserving GEPs use the sealed [`TrustedFolder`]
    /// contract. An external folder can substitute raw pointers through the
    /// general GEP builders.
    fn fold_gep_dyn(
        &self,
        _: FoldWriter<'_, B>,
        source_ty: Type<'ctx, B>,
        ptr: Value<'ctx, B>,
        indices: &[Value<'ctx, B>],
        no_wrap: GepNoWrapFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (source_ty, ptr, indices, no_wrap);
        Ok(None)
    }

    fn fold_select_dyn(
        &self,
        _: FoldWriter<'_, B>,
        cond: Value<'ctx, B>,
        true_value: Value<'ctx, B>,
        false_value: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (cond, true_value, false_value);
        Ok(None)
    }

    fn fold_extract_value_dyn(
        &self,
        aggregate: Value<'ctx, B>,
        indices: &[u32],
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (aggregate, indices);
        Ok(None)
    }

    fn fold_insert_value_dyn(
        &self,
        _: FoldWriter<'_, B>,
        aggregate: Value<'ctx, B>,
        value: Value<'ctx, B>,
        indices: &[u32],
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (aggregate, value, indices);
        Ok(None)
    }

    fn fold_extract_element_dyn(
        &self,
        _: FoldWriter<'_, B>,
        vector: Value<'ctx, B>,
        index: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (vector, index);
        Ok(None)
    }

    fn fold_insert_element_dyn(
        &self,
        _: FoldWriter<'_, B>,
        vector: Value<'ctx, B>,
        new_element: Value<'ctx, B>,
        index: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (vector, new_element, index);
        Ok(None)
    }

    fn fold_shuffle_vector_dyn(
        &self,
        _: FoldWriter<'_, B>,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        mask: &[ShuffleMaskElem],
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (lhs, rhs, mask);
        Ok(None)
    }

    fn fold_cast_dyn(
        &self,
        _: FoldWriter<'_, B>,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest_ty: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (opcode, value, dest_ty);
        Ok(None)
    }

    fn fold_binary_intrinsic_dyn(
        &self,
        id: BinaryIntrinsic,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        ty: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (id, lhs, rhs, ty);
        Ok(None)
    }

    fn fold_binary_intrinsic_with_fmf_source_dyn(
        &self,
        id: BinaryIntrinsic,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        ty: Type<'ctx, B>,
        fmf_source: &InstructionView<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = fmf_source;
        self.fold_binary_intrinsic_dyn(id, lhs, rhs, ty)
    }

    fn create_pointer_cast(
        &self,
        _: FoldWriter<'_, B>,
        value: Constant<'ctx, B>,
        dest_ty: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (value, dest_ty);
        Ok(None)
    }

    fn create_pointer_bitcast_or_addrspace_cast(
        &self,
        _: FoldWriter<'_, B>,
        value: Constant<'ctx, B>,
        dest_ty: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let _ = (value, dest_ty);
        Ok(None)
    }

    // ---- Typed hooks. Called by the statically-typed emitter paths and
    //      return typed handles. The builder does NOT take that static
    //      marker on trust: its accept_folded_* helpers re-check the
    //      result's runtime type against the operand's (or the cast's
    //      destination) for EVERY marker, static ones included -- a
    //      static W is only as honest as whoever built the handle, and
    //      IntValue::from_value_unchecked mints an IntValue<W> without
    //      consulting the payload's real type. Defaults delegate to
    //      the matching _dyn hook and re-narrow by TypeSlot, so a folder
    //      that only overrides the erased surface keeps today's
    //      semantics. Pointer-, vector-, and aggregate-result folds
    //      (fold_gep_dyn, fold_select_dyn, ...) stay erased: these hooks
    //      predate PointerValue's Space<N> marker, and vector element
    //      typing is deferred (T4). ----

    fn fold_int_bin_op<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        let folded = self.fold_bin_op_dyn(writer, opcode, lhs.as_erased(), rhs.as_erased())?;
        narrow_folded_int(folded, lhs)
    }

    fn fold_int_bin_op_no_wrap<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        flags: OverflowFlags,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        let folded =
            self.fold_no_wrap_bin_op_dyn(writer, opcode, lhs.as_erased(), rhs.as_erased(), flags)?;
        narrow_folded_int(folded, lhs)
    }

    fn fold_int_bin_op_exact<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        exact: ExactFlags,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        let folded =
            self.fold_exact_bin_op_dyn(writer, opcode, lhs.as_erased(), rhs.as_erased(), exact)?;
        narrow_folded_int(folded, lhs)
    }

    fn fold_fp_bin_op<K: FloatKind>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: FloatValue<'ctx, K, B>,
        rhs: FloatValue<'ctx, K, B>,
        fmf: FastMathFlags,
    ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
        let folded =
            self.fold_bin_op_fmf_dyn(writer, opcode, lhs.as_erased(), rhs.as_erased(), fmf)?;
        narrow_folded_fp(folded, lhs)
    }

    fn fold_fp_un_op<K: FloatKind>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: UnaryOpcode,
        value: FloatValue<'ctx, K, B>,
        fmf: FastMathFlags,
    ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
        let folded = self.fold_un_op_fmf_dyn(writer, opcode, value.as_erased(), fmf)?;
        narrow_folded_fp(folded, value)
    }

    fn fold_int_cmp<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        predicate: IntPredicate,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, bool, B>>> {
        let folded =
            self.fold_cmp_dyn(writer, predicate.into(), lhs.as_erased(), rhs.as_erased())?;
        narrow_folded_bool(folded, lhs.as_erased().module.id())
    }

    fn fold_fp_cmp<K: FloatKind>(
        &self,
        writer: FoldWriter<'_, B>,
        predicate: FloatPredicate,
        lhs: FloatValue<'ctx, K, B>,
        rhs: FloatValue<'ctx, K, B>,
    ) -> IrResult<Option<IntValue<'ctx, bool, B>>> {
        let folded =
            self.fold_cmp_dyn(writer, predicate.into(), lhs.as_erased(), rhs.as_erased())?;
        narrow_folded_bool(folded, lhs.as_erased().module.id())
    }

    fn fold_cast_to_int<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest_ty: IntType<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        let folded = self.fold_cast_dyn(writer, opcode, value, dest_ty.as_type())?;
        narrow_folded_cast_int(folded, dest_ty)
    }

    fn fold_cast_to_fp<K: FloatKind>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest_ty: FloatType<'ctx, K, B>,
    ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
        let folded = self.fold_cast_dyn(writer, opcode, value, dest_ty.as_type())?;
        narrow_folded_cast_fp(folded, dest_ty)
    }
}

/// The folder lent by `with_position`. Only the protected integer
/// families can reach this adapter.
#[doc(hidden)]
pub struct PositionFolder<'folder, F>(pub(super) &'folder F);

impl<'ctx, B: ModuleBrand, F: IrBuilderFolder<'ctx, B>> IrBuilderFolder<'ctx, B>
    for PositionFolder<'_, F>
{
    fn fold_int_bin_op_no_wrap<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        flags: OverflowFlags,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        self.0
            .fold_int_bin_op_no_wrap(writer, opcode, lhs, rhs, flags)
    }

    fn fold_int_cmp<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        predicate: IntPredicate,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, bool, B>>> {
        self.0.fold_int_cmp(writer, predicate, lhs, rhs)
    }
}

/// Re-narrow an erased fold result to the operand's int width by TypeSlot
/// equality. Used by the typed hooks' delegating default bodies; native
/// typed overrides (ConstantFolder) skip this entirely.
///
/// Compares against `like`'s *runtime* type, never against `W` — see
/// [`Type::require_match`] for why that distinction is load-bearing, and
/// [`narrow_folded_bool`] for the one seam where narrowing to the marker
/// is in fact correct.
pub(super) fn narrow_folded_int<'ctx, W, B>(
    folded: Option<Value<'ctx, B>>,
    like: IntValue<'ctx, W, B>,
) -> IrResult<Option<IntValue<'ctx, W, B>>>
where
    W: IntWidth,
    B: ModuleBrand + 'ctx,
{
    let Some(v) = folded else { return Ok(None) };
    // Boundary: the folder's result, admitted against `like`'s module before
    // its type is compared.
    v.slot_in(like.as_erased().module.id())?;
    like.as_erased().ty().require_match(v.ty())?;
    Ok(Some(IntValue::from_value_unchecked(v)))
}

/// Re-narrow an erased fold result to the operand's float kind by TypeSlot
/// equality. Mirrors [`narrow_folded_int`] for the float-kind family.
pub(super) fn narrow_folded_fp<'ctx, K, B>(
    folded: Option<Value<'ctx, B>>,
    like: FloatValue<'ctx, K, B>,
) -> IrResult<Option<FloatValue<'ctx, K, B>>>
where
    K: FloatKind,
    B: ModuleBrand + 'ctx,
{
    let Some(v) = folded else { return Ok(None) };
    // Boundary: the folder's result, admitted against `like`'s module before
    // its type is compared.
    v.slot_in(like.as_erased().module.id())?;
    Typed::ty(like).require_match(v.ty())?;
    Ok(Some(FloatValue::from_value_unchecked(v)))
}

/// Re-narrow an erased fold result to `i1` (the fixed result type of every
/// comparison), for the icmp/fcmp typed hooks.
///
/// The one seam in this family that narrows to a *marker* rather than
/// comparing against a runtime type, and the only one where that is sound:
/// every comparison yields `i1` by definition, so the expected type is a
/// compile-time constant rather than an operand's. `bool` is a static
/// marker naming width 1, so `bool::narrow` — unlike `IntDyn::narrow`,
/// which would accept any integer — checks exactly what the hand-rolled
/// `TypeData::Integer { bits: 1 }` match checked, and reports width drift
/// more precisely (see [`Type::require_match`] on why `i1`-vs-`i32` must
/// not read "expected integer, got integer").
pub(super) fn narrow_folded_bool<'ctx, B>(
    folded: Option<Value<'ctx, B>>,
    owner: ModuleId,
) -> IrResult<Option<IntValue<'ctx, bool, B>>>
where
    B: ModuleBrand + 'ctx,
{
    let Some(v) = folded else { return Ok(None) };
    v.slot_in(owner)?;
    <bool as IntWidth>::narrow(v).map(Some)
}

/// Re-narrow an erased cast fold result to the destination int type by
/// TypeSlot equality. Mirrors [`narrow_folded_int`] but compares against
/// `dest_ty` instead of an operand (casts have no same-type operand).
pub(super) fn narrow_folded_cast_int<'ctx, W, B>(
    folded: Option<Value<'ctx, B>>,
    dest_ty: IntType<'ctx, W, B>,
) -> IrResult<Option<IntValue<'ctx, W, B>>>
where
    W: IntWidth,
    B: ModuleBrand + 'ctx,
{
    let Some(v) = folded else { return Ok(None) };
    // Boundary: the folder's result, admitted against `dest_ty`'s module
    // before its type is compared.
    v.slot_in(dest_ty.as_type().module.id())?;
    dest_ty.as_type().require_match(v.ty())?;
    Ok(Some(IntValue::from_value_unchecked(v)))
}

/// Re-narrow an erased cast fold result to the destination float type by
/// TypeSlot equality. Mirrors [`narrow_folded_cast_int`] for float kinds.
pub(super) fn narrow_folded_cast_fp<'ctx, K, B>(
    folded: Option<Value<'ctx, B>>,
    dest_ty: FloatType<'ctx, K, B>,
) -> IrResult<Option<FloatValue<'ctx, K, B>>>
where
    K: FloatKind,
    B: ModuleBrand + 'ctx,
{
    let Some(v) = folded else { return Ok(None) };
    // Boundary: the folder's result, admitted against `dest_ty`'s module
    // before its type is compared.
    v.slot_in(dest_ty.as_type().module.id())?;
    dest_ty.as_type().require_match(v.ty())?;
    Ok(Some(FloatValue::from_value_unchecked(v)))
}

/// Seals [`TrustedFolder`] to llvmkit's own folders. Visible to the sibling
/// folder modules, which implement it; unnameable outside the crate.
pub(super) mod trusted_folder_sealed {
    pub trait Sealed {
        const FOLD_SCALAR_INT_ADD: bool;
    }
}

/// One of llvmkit's own folders — [`NoFolder`](super::no_folder::NoFolder)
/// and [`ConstantFolder`](super::constant_folder::ConstantFolder) — whose
/// struct-field folding is type-correct by construction: `ConstantFolder`
/// hands back the constant aggregate's own element, `NoFolder` folds nothing.
/// Their GEP folds preserve the indexing operation, so a typed builder
/// can retain the result's projected access schema. A protected scalar
/// add also retains its width and availability through these folders.
///
/// The typed derived reads rely on these folders. A folder of your
/// own could fold a field read to a value of another type, so its builder reads
/// through the `try_` forms, which consult it — as upstream's
/// `IRBuilderBase::CreateExtractValue` always consults its folder — and check
/// what it hands back. Sealed; its method takes llvmkit's call token.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not one of llvmkit's own folders",
    label = "not a `TrustedFolder`",
    note = "use `NoFolder` or `ConstantFolder` for trusted schema operations. Custom folders \
            can use checked `try_` field reads and GEPs with an explicit source type"
)]
pub trait TrustedFolder<'ctx, B: ModuleBrand + 'ctx>:
    IrBuilderFolder<'ctx, B> + trusted_folder_sealed::Sealed
{
    /// Field `index` of `aggregate` when this folder folds the read — a value
    /// of the field's type by construction — or `None` to emit the
    /// `extractvalue`.
    #[doc(hidden)]
    fn fold_field(
        &self,
        aggregate: Value<'ctx, B>,
        index: u32,
        token: CrateOnly,
    ) -> Option<Value<'ctx, B>>;

    /// `aggregate` with field `index` replaced by `value` when this folder
    /// folds the write — a value of the aggregate's type by construction — or
    /// `None` to emit the `insertvalue`. The caller hands it a `value` of the
    /// field's type, in `aggregate`'s module.
    #[doc(hidden)]
    fn fold_field_insert(
        &self,
        writer: crate::FoldWriter<'_, B>,
        aggregate: Value<'ctx, B>,
        value: Value<'ctx, B>,
        index: u32,
        token: CrateOnly,
    ) -> Option<Value<'ctx, B>>;
}
