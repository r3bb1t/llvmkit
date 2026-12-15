//! Default IR-builder folder. Mirrors
//! `llvm/include/llvm/IR/ConstantFolder.h`.
//!
//! The default strategy folds only all-constant inputs. It delegates target-
//! independent arithmetic to [`crate::constant_fold`] and uses the supported
//! `ConstantExpr` constructors for LLVM's desirable constant-expression groups.

use super::constant_fold::{
    GepFold, constant_fold_binary_instruction_trusting_same_module,
    constant_fold_cast_instruction_trusting_same_module,
    constant_fold_compare_instruction_trusting_same_module,
    constant_fold_extract_element_instruction_trusting_same_module,
    constant_fold_extract_value_instruction,
    constant_fold_insert_element_instruction_trusting_same_module,
    constant_fold_insert_value_instruction_trusting_same_module,
    constant_fold_select_instruction_trusting_same_module,
    constant_fold_shuffle_vector_instruction_trusting_same_module, fold_get_element_ptr,
    fold_resolved_unary, unresolved,
};
use super::folder::{FoldWriter, IrBuilderFolder, TrustedFolder, trusted_folder_sealed};
use super::{
    BinaryIntrinsic, BinaryOpcode, CastOpcode, CmpPredicate, Constant, ConstantExprFlags,
    ConstantExprOpcode, ConstantExprOptions, FastMathFlags, FloatType, GepNoWrapFlags, IntType,
    IrError, IrResult, ModuleBrand, ModuleRef, ShuffleMaskElem, Type, TypeData, UnaryOpcode, Value,
};
use crate::CrateOnly;
use crate::layout_token::ConstantPublication;
use core::num::NonZeroU32;

use crate::cmp_predicate::{FloatPredicate, IntPredicate};
use crate::derived_types::VectorType;
use crate::float_kind::FloatKind;
use crate::instr_types::{ExactFlags, OverflowFlags};
use crate::int_width::IntWidth;
use crate::r#type::TypeSlotAccess;
use crate::value::{FloatValue, IntValue, ValueSlotAccess};

/// Default fold strategy: fold target-independent constant-on-constant
/// operations and decline non-constant inputs.
///
/// A materializing hook checks the first operand against its writer before
/// consulting the fold. A hook with several operands refuses one from a module
/// other than its first handle's — [`IrError::ForeignValueId`] for a value,
/// [`IrError::ForeignType`] for a type — before it reads either, exactly as
/// the free [`crate::constant_fold`] entries do (D7). A hook that forwards to
/// another does so through a private helper rather than the other hook, so
/// each hook's check is the only one on its path.
#[derive(Debug, Default, Clone, Copy)]
pub struct ConstantFolder;

impl<'ctx, B: ModuleBrand + 'ctx> IrBuilderFolder<'ctx, B> for ConstantFolder {
    fn fold_bin_op_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        fold_binary(publication, opcode, lhs, rhs, ConstantExprFlags::none())
    }

    fn fold_exact_bin_op_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        exact: ExactFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        fold_exact_binary(publication, opcode, lhs, rhs, exact)
    }

    fn fold_no_wrap_bin_op_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        flags: OverflowFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        fold_no_wrap_binary(publication, opcode, lhs, rhs, flags)
    }

    fn fold_bin_op_fmf_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        _fmf: FastMathFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        fold_binary(publication, opcode, lhs, rhs, ConstantExprFlags::none())
    }

    fn fold_un_op_fmf_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: UnaryOpcode,
        value: Value<'ctx, B>,
        _fmf: FastMathFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(value)?;
        let Some(value) = fold_operand(value) else {
            return Ok(None);
        };
        fold_resolved_unary(publication, opcode, value)
            .map(|folded| folded.map(Constant::as_erased))
    }

    fn fold_cmp_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        predicate: CmpPredicate,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        fold_compare(publication, predicate, lhs, rhs)
    }

    fn requires_gep_instruction(operands: &[Value<'ctx, B>], _token: CrateOnly) -> bool {
        // ConstantFolder::FoldGEP declines a nonconstant base or index
        // regardless of the source type.
        operands.iter().any(|value| fold_operand(*value).is_none())
    }

    fn fold_gep_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        source_ty: Type<'ctx, B>,
        ptr: Value<'ctx, B>,
        indices: &[Value<'ctx, B>],
        no_wrap: GepNoWrapFlags,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(ptr)?;
        // Boundary: the caller's source type and indices, admitted against
        // `ptr`'s module.
        let owner = ptr.module.id();
        source_ty.slot_in(owner)?;
        for index in indices {
            index.slot_in(owner)?;
        }
        // Folding to a constant expression is only legal where
        // `ConstantExpr::isSupportedGetElementPtr` allows one.
        if source_ty.is_scalable() {
            return Ok(None);
        }
        let Some(ptr) = fold_operand(ptr) else {
            return Ok(None);
        };
        let mut index_constants = Vec::with_capacity(indices.len());
        let mut operands = Vec::with_capacity(indices.len().saturating_add(1));
        operands.push(ptr.as_erased());
        for index in indices {
            let Some(index) = fold_operand(*index) else {
                return Ok(None);
            };
            operands.push(index.as_erased());
            index_constants.push(index);
        }
        // `ConstantFolder::FoldGEP`: `ConstantFoldGetElementPtr`, else
        // `ConstantExpr::getGetElementPtr`. The fold hands back the result
        // type it computed, so the expression reuses it.
        let result_ty = match fold_get_element_ptr(publication, ptr, &index_constants, None)? {
            GepFold::Folded(folded) => return Ok(Some(folded.as_erased())),
            GepFold::NoResultType(error) => return Err(error.into()),
            GepFold::Unfolded { result_ty } => result_ty,
        };
        let module = ptr.module;
        module
            .expressions(publication)
            .create_with_options(
                result_ty,
                ConstantExprOpcode::GetElementPtr,
                operands,
                [],
                [],
                ConstantExprOptions::new()
                    .source_ty(source_ty)
                    .flags(ConstantExprFlags::gep(no_wrap)),
            )
            .map(|folded| Some(folded.as_erased()))
    }

    fn fold_select_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        cond: Value<'ctx, B>,
        true_value: Value<'ctx, B>,
        false_value: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(cond)?;
        // Boundary: the caller's arms, admitted against `cond`'s module.
        let owner = cond.module.id();
        true_value.slot_in(owner)?;
        false_value.slot_in(owner)?;
        let Some(cond) = fold_operand(cond) else {
            return Ok(None);
        };
        let (true_value, false_value) = match constants2(true_value, false_value) {
            Some(values) => values,
            None => return Ok(None),
        };
        constant_fold_select_instruction_trusting_same_module(
            publication,
            cond,
            true_value,
            false_value,
        )
        .map(|folded| folded.map(Constant::as_erased))
    }

    fn fold_extract_value_dyn(
        &self,
        aggregate: Value<'ctx, B>,
        indices: &[u32],
    ) -> IrResult<Option<Value<'ctx, B>>> {
        aggregate.live_data()?;
        Ok(fold_extract_value(aggregate, indices))
    }

    fn fold_insert_value_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        aggregate: Value<'ctx, B>,
        value: Value<'ctx, B>,
        indices: &[u32],
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(aggregate)?;
        // Boundary: the caller's inserted value, admitted against
        // `aggregate`'s module.
        value.slot_in(aggregate.module.id())?;
        let (aggregate, value) = match constants2(aggregate, value) {
            Some(values) => values,
            None => return Ok(None),
        };
        constant_fold_insert_value_instruction_trusting_same_module(
            publication,
            aggregate,
            value,
            indices,
        )
        .map(|folded| folded.map(Constant::as_erased))
    }

    fn fold_extract_element_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        vector: Value<'ctx, B>,
        index: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(vector)?;
        // Boundary: the caller's index, admitted against `vector`'s module.
        index.slot_in(vector.module.id())?;
        let (vector, index) = match constants2(vector, index) {
            Some(values) => values,
            None => return Ok(None),
        };
        if let Some(folded) = constant_fold_extract_element_instruction_trusting_same_module(
            publication,
            vector,
            index,
        )? {
            return Ok(Some(folded.as_erased()));
        }
        let Some(result_ty) = vector_element_type(vector.ty()) else {
            return Ok(None);
        };
        vector
            .module
            .expressions(publication)
            .create(
                result_ty,
                ConstantExprOpcode::ExtractElement,
                [vector.as_erased(), index.as_erased()],
                [],
                [],
                ConstantExprFlags::none(),
            )
            .map(|folded| Some(folded.as_erased()))
    }

    fn fold_insert_element_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        vector: Value<'ctx, B>,
        new_element: Value<'ctx, B>,
        index: Value<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(vector)?;
        // Boundary: the caller's element and index, admitted against
        // `vector`'s module.
        let owner = vector.module.id();
        new_element.slot_in(owner)?;
        index.slot_in(owner)?;
        let Some(vector) = fold_operand(vector) else {
            return Ok(None);
        };
        let Some(new_element) = fold_operand(new_element) else {
            return Ok(None);
        };
        let Some(index) = fold_operand(index) else {
            return Ok(None);
        };
        if let Some(folded) = constant_fold_insert_element_instruction_trusting_same_module(
            publication,
            vector,
            new_element,
            index,
        )? {
            return Ok(Some(folded.as_erased()));
        }
        vector
            .module
            .expressions(publication)
            .create(
                vector.ty(),
                ConstantExprOpcode::InsertElement,
                [
                    vector.as_erased(),
                    new_element.as_erased(),
                    index.as_erased(),
                ],
                [],
                [],
                ConstantExprFlags::none(),
            )
            .map(|folded| Some(folded.as_erased()))
    }

    fn fold_shuffle_vector_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        mask: &[ShuffleMaskElem],
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        let (lhs, rhs) = match constants2(lhs, rhs) {
            Some(values) => values,
            None => return Ok(None),
        };
        if let Some(folded) = constant_fold_shuffle_vector_instruction_trusting_same_module(
            publication,
            lhs,
            rhs,
            mask,
        )? {
            return Ok(Some(folded.as_erased()));
        }
        let module = lhs.module;
        let Some(result_ty) = shuffle_result_type(lhs.ty(), mask)? else {
            return Ok(None);
        };
        let mask_constant = shuffle_mask_constant(
            publication,
            module,
            mask,
            result_ty
                .data()
                .as_vector()
                .is_some_and(|(_, _, scalable)| scalable),
        )?;
        module
            .expressions(publication)
            .create(
                result_ty,
                ConstantExprOpcode::ShuffleVector,
                [lhs.as_erased(), rhs.as_erased(), mask_constant.as_erased()],
                [],
                [],
                ConstantExprFlags::none(),
            )
            .map(|folded| Some(folded.as_erased()))
    }

    fn fold_cast_dyn(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest_ty: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(value)?;
        // Boundary: the caller's destination type, admitted against `value`'s
        // module.
        dest_ty.slot_in(value.module.id())?;
        fold_cast(publication, opcode, value, dest_ty)
    }

    fn fold_binary_intrinsic_dyn(
        &self,
        _id: BinaryIntrinsic,
        lhs: Value<'ctx, B>,
        rhs: Value<'ctx, B>,
        ty: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        // Boundary: the caller's operand and type, admitted against `lhs`'s
        // module, so a mixed call is refused rather than declined.
        let owner = lhs.module.id();
        rhs.slot_in(owner)?;
        ty.slot_in(owner)?;
        // Mirrors ConstantFolder.h: use TargetFolder or InstSimplifyFolder instead.
        Ok(None)
    }

    fn create_pointer_cast(
        &self,
        writer: FoldWriter<'_, B>,
        value: Constant<'ctx, B>,
        dest_ty: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(value)?;
        // Boundary: the caller's destination type, admitted against `value`'s
        // module before either type is read.
        dest_ty.slot_in(value.module.id())?;
        let opcode = pointer_cast_opcode(value.ty(), dest_ty)?;
        fold_cast(publication, opcode, value.as_erased(), dest_ty)
    }

    fn create_pointer_bitcast_or_addrspace_cast(
        &self,
        writer: FoldWriter<'_, B>,
        value: Constant<'ctx, B>,
        dest_ty: Type<'ctx, B>,
    ) -> IrResult<Option<Value<'ctx, B>>> {
        let publication = writer.admit(value)?;
        // Boundary: the caller's destination type, admitted against `value`'s
        // module before either type is read.
        dest_ty.slot_in(value.module.id())?;
        let opcode = pointer_bitcast_or_addrspace_cast_opcode(value.ty(), dest_ty)?;
        fold_cast(publication, opcode, value.as_erased(), dest_ty)
    }

    // ---- Typed hooks: native overrides over the erased hooks.
    //
    //      Each override delegates to a `*_dyn` hook returning an erased
    //      `Value`, then re-types it with `narrow_admitted`, which
    //      *checks* the payload's runtime type against the marker -- as
    //      tightly as the marker can be checked. For a static `W`/`K` that is
    //      the full width/kind. For the erased `IntDyn`/`FloatDyn` the marker
    //      names no width or kind, so the check verifies the *category*
    //      (integer, float) and any width is admissible by construction; there
    //      the builder's `accept_folded_*` acceptors stay load-bearing, since
    //      only they know the operand/destination type the result must match.
    //      The two layers are complementary, not redundant.
    //
    //      These sites used to wrap with `from_value_unchecked` and carry a
    //      prose "kernel invariant" per hook, arguing from a reading of
    //      constant_fold.rs that the erased result's type always matches the
    //      marker. The invariants were true when written, but they are claims
    //      about a *different module* that nothing re-checked: the fold path
    //      could be changed without any signal here, and the builder's
    //      `accept_folded_*` acceptors trusted the marker rather than
    //      verifying it. The shared marker check runs on successful folds
    //      without repeating the liveness admission of the inputs or of a
    //      constant just produced by the native folder. ----

    fn fold_int_bin_op<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        // Expected: constant_fold_binary_instruction pins its result to
        // lhs.ty() on every arm (and the ConstantExpr fallback passes lhs.ty()
        // explicitly), so `narrow` should always succeed here. It is checked
        // rather than asserted so a future change to that path surfaces as a
        // typed error instead of a mistyped handle: a drifted *width* (the
        // likeliest shape) as an OperandWidthMismatch carrying both widths, a
        // drifted *kind* as a TypeMismatch. That is `IntWidth::narrow`'s
        // documented split (`int_width.rs`), inherited from the per-marker
        // `TryFrom<Value>` impls, and the same split the builder's
        // `accept_folded_int` reports for the same drift.
        fold_binary(
            publication,
            opcode,
            lhs.as_erased(),
            rhs.as_erased(),
            ConstantExprFlags::none(),
        )?
        .map(IntValue::<W, B>::narrow_admitted)
        .transpose()
    }

    fn fold_int_bin_op_no_wrap<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        flags: OverflowFlags,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        // Expected: fold_no_wrap_binary funnels into the same
        // lhs.ty()-pinned fold_binary path as fold_bin_op_dyn. Checked, per
        // the note on fold_int_bin_op.
        fold_no_wrap_binary(publication, opcode, lhs.as_erased(), rhs.as_erased(), flags)?
            .map(IntValue::<W, B>::narrow_admitted)
            .transpose()
    }

    fn fold_int_bin_op_exact<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
        exact: ExactFlags,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        // Expected: fold_exact_binary -> fold_binary_constants, the same
        // lhs.ty()-pinned path. Checked, per the note on fold_int_bin_op.
        fold_exact_binary(publication, opcode, lhs.as_erased(), rhs.as_erased(), exact)?
            .map(IntValue::<W, B>::narrow_admitted)
            .transpose()
    }

    fn fold_fp_bin_op<K: FloatKind>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: BinaryOpcode,
        lhs: FloatValue<'ctx, K, B>,
        rhs: FloatValue<'ctx, K, B>,
        _fmf: FastMathFlags,
    ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        // Expected: the flags are dropped, as fold_bin_op_fmf_dyn drops them
        // (ConstantFolder.h: FoldBinOpFMF drops the flags for the default
        // folder), and fold_binary preserves lhs.ty(). Checked, per the note
        // on fold_int_bin_op.
        fold_binary(
            publication,
            opcode,
            lhs.as_erased(),
            rhs.as_erased(),
            ConstantExprFlags::none(),
        )?
        .map(FloatValue::<K, B>::narrow_admitted)
        .transpose()
    }

    fn fold_fp_un_op<K: FloatKind>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: UnaryOpcode,
        value: FloatValue<'ctx, K, B>,
        fmf: FastMathFlags,
    ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
        // Expected: constant_fold_unary_instruction's only opcode (Fneg)
        // builds at operand.ty() on every arm, so the result type equals the
        // input's. Checked, per the note on fold_int_bin_op.
        self.fold_un_op_fmf_dyn(writer, opcode, value.as_erased(), fmf)?
            .map(FloatValue::<K, B>::narrow_admitted)
            .transpose()
    }

    fn fold_int_cmp<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        predicate: IntPredicate,
        lhs: IntValue<'ctx, W, B>,
        rhs: IntValue<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, bool, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        // Expected: constant_fold_compare_instruction computes result_ty =
        // compare_result_type(lhs.ty()) once lhs.ty() == rhs.ty() holds, which
        // maps a scalar operand type to scalar i1 (only the vector-operand
        // branch yields `<N x i1>`, and IntValue's IntWidth marker is
        // scalar-only -- IntoIntValue rejects integer vectors). Narrowing to
        // the `bool` marker checks exactly that: the result really is i1.
        fold_compare(
            publication,
            predicate.into(),
            lhs.as_erased(),
            rhs.as_erased(),
        )?
        .map(IntValue::<bool, B>::narrow_admitted)
        .transpose()
    }

    fn fold_fp_cmp<K: FloatKind>(
        &self,
        writer: FoldWriter<'_, B>,
        predicate: FloatPredicate,
        lhs: FloatValue<'ctx, K, B>,
        rhs: FloatValue<'ctx, K, B>,
    ) -> IrResult<Option<IntValue<'ctx, bool, B>>> {
        let publication = writer.admit(lhs)?;
        // Boundary: the caller's operands, admitted against `lhs`'s module.
        rhs.slot_in(lhs.module.id())?;
        // Expected: same constant_fold_compare_instruction path as
        // fold_int_cmp above; FloatValue's FloatKind marker is likewise
        // scalar-only, so the scalar result_ty == i1 argument applies
        // identically for float predicates. Checked the same way.
        fold_compare(
            publication,
            predicate.into(),
            lhs.as_erased(),
            rhs.as_erased(),
        )?
        .map(IntValue::<bool, B>::narrow_admitted)
        .transpose()
    }

    fn fold_cast_to_int<W: IntWidth>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest_ty: IntType<'ctx, W, B>,
    ) -> IrResult<Option<IntValue<'ctx, W, B>>> {
        let publication = writer.admit(value)?;
        // Boundary: the caller's destination type, admitted against `value`'s
        // module.
        dest_ty.slot_in(value.module.id())?;
        // Expected: constant_fold_cast_instruction builds every result at
        // exactly `dest_ty`, and the desirable-ConstantExpr fallback in
        // fold_cast is explicitly dest_ty-typed too. Checked, per the note on
        // fold_int_bin_op.
        fold_cast(publication, opcode, value, dest_ty.as_type())?
            .map(IntValue::<W, B>::narrow_admitted)
            .transpose()
    }

    fn fold_cast_to_fp<K: FloatKind>(
        &self,
        writer: FoldWriter<'_, B>,
        opcode: CastOpcode,
        value: Value<'ctx, B>,
        dest_ty: FloatType<'ctx, K, B>,
    ) -> IrResult<Option<FloatValue<'ctx, K, B>>> {
        let publication = writer.admit(value)?;
        // Boundary: the caller's destination type, admitted against `value`'s
        // module.
        dest_ty.slot_in(value.module.id())?;
        // Expected: same constant_fold_cast_instruction / fold_cast
        // dest_ty-pinning argument as fold_cast_to_int above, for the
        // float-destination opcodes (FpTrunc/FpExt/UiToFp/SiToFp/BitCast).
        // Checked the same way.
        fold_cast(publication, opcode, value, dest_ty.as_type())?
            .map(FloatValue::<K, B>::narrow_admitted)
            .transpose()
    }
}

impl trusted_folder_sealed::Sealed for ConstantFolder {
    const FOLD_STATIC_INT_ADD: bool = true;
}

impl<'ctx, B: ModuleBrand + 'ctx> TrustedFolder<'ctx, B> for ConstantFolder {
    /// The element read out of a constant aggregate, so of the field's type —
    /// `fold_extract_value_dyn` for one index.
    #[inline]
    fn fold_field(
        &self,
        aggregate: Value<'ctx, B>,
        index: u32,
        _token: CrateOnly,
    ) -> Option<Value<'ctx, B>> {
        fold_extract_value(aggregate, &[index])
    }

    /// The constant aggregate rebuilt with the field replaced —
    /// `fold_insert_value_dyn` for one index, past its module check, which the
    /// caller's one-module operands make moot.
    #[inline]
    fn fold_field_insert(
        &self,
        writer: crate::FoldWriter<'_, B>,
        aggregate: Value<'ctx, B>,
        value: Value<'ctx, B>,
        index: u32,
        _token: CrateOnly,
    ) -> Option<Value<'ctx, B>> {
        let (aggregate, value) = constants2(aggregate, value)?;
        constant_fold_insert_value_instruction_trusting_same_module(
            ConstantPublication::from_folder(writer),
            aggregate,
            value,
            &[index],
        )
        .unwrap_or_else(|_| {
            unreachable!(
                "a field of a set struct body, replaced by a constant of the field's type \
                     in the aggregate's module, rebuilds"
            )
        })
        .map(Constant::as_erased)
    }
}

/// `fold_extract_value_dyn`'s body, shared with [`TrustedFolder::fold_field`].
/// Mirrors `ConstantFolder::FoldExtractValue`: a constant aggregate goes to
/// `ConstantFoldExtractValueInstruction`, anything else is no fold.
fn fold_extract_value<'ctx, B: ModuleBrand + 'ctx>(
    aggregate: Value<'ctx, B>,
    indices: &[u32],
) -> Option<Value<'ctx, B>> {
    // The fold below refuses unresolved and retired aggregate constants.
    let aggregate = Constant::try_from_admitted(aggregate).ok()?;
    constant_fold_extract_value_instruction(aggregate, indices).map(Constant::as_erased)
}

/// `fold_no_wrap_bin_op_dyn`'s body, for operands of one module: only `add`
/// and `sub` carry their wrap flags onto a constant expression.
fn fold_no_wrap_binary<'ctx, B: ModuleBrand + 'ctx>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Value<'ctx, B>,
    rhs: Value<'ctx, B>,
    flags: OverflowFlags,
) -> IrResult<Option<Value<'ctx, B>>> {
    let flags = if matches!(opcode, BinaryOpcode::Add | BinaryOpcode::Sub) {
        ConstantExprFlags::overflowing(flags.has_nuw(), flags.has_nsw())
    } else {
        ConstantExprFlags::none()
    };
    fold_binary(publication, opcode, lhs, rhs, flags)
}

/// `fold_cmp_dyn`'s body, for operands of one module.
fn fold_compare<'ctx, B: ModuleBrand + 'ctx>(
    publication: ConstantPublication<'_>,
    predicate: CmpPredicate,
    lhs: Value<'ctx, B>,
    rhs: Value<'ctx, B>,
) -> IrResult<Option<Value<'ctx, B>>> {
    let (lhs, rhs) = match constants2(lhs, rhs) {
        Some(values) => values,
        None => return Ok(None),
    };
    constant_fold_compare_instruction_trusting_same_module(publication, predicate, lhs, rhs)
        .map(|folded| folded.map(Constant::as_erased))
}

/// `fold_cast_dyn`'s body, for a value and destination type of one module.
fn fold_cast<'ctx, B: ModuleBrand + 'ctx>(
    publication: ConstantPublication<'_>,
    opcode: CastOpcode,
    value: Value<'ctx, B>,
    dest_ty: Type<'ctx, B>,
) -> IrResult<Option<Value<'ctx, B>>> {
    let Some(value) = fold_operand(value) else {
        return Ok(None);
    };
    if let Some(expr_opcode) = ConstantExprOpcode::from_cast_opcode(opcode) {
        return value
            .module
            .expressions(publication)
            .create(
                dest_ty,
                expr_opcode,
                [value.as_erased()],
                [],
                [],
                ConstantExprFlags::none(),
            )
            .map(|folded| Some(folded.as_erased()));
    }
    constant_fold_cast_instruction_trusting_same_module(publication, opcode, value, dest_ty)
        .map(|folded| folded.map(Constant::as_erased))
}

fn fold_binary<'ctx, B: ModuleBrand + 'ctx>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Value<'ctx, B>,
    rhs: Value<'ctx, B>,
    flags: ConstantExprFlags,
) -> IrResult<Option<Value<'ctx, B>>> {
    let (lhs, rhs) = match constants2(lhs, rhs) {
        Some(values) => values,
        None => return Ok(None),
    };
    fold_binary_constants(publication, opcode, lhs, rhs, flags)
}

fn fold_binary_constants<'ctx, B: ModuleBrand + 'ctx>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B>,
    rhs: Constant<'ctx, B>,
    flags: ConstantExprFlags,
) -> IrResult<Option<Value<'ctx, B>>> {
    if let Some(expr_opcode) = ConstantExprOpcode::from_binary_opcode(opcode) {
        return lhs
            .module
            .expressions(publication)
            .create(
                lhs.ty(),
                expr_opcode,
                [lhs.as_erased(), rhs.as_erased()],
                [],
                [],
                flags,
            )
            .map(|folded| Some(folded.as_erased()));
    }
    constant_fold_binary_instruction_trusting_same_module(publication, opcode, lhs, rhs)
        .map(|folded| folded.map(Constant::as_erased))
}

fn fold_exact_binary<'ctx, B: ModuleBrand + 'ctx>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Value<'ctx, B>,
    rhs: Value<'ctx, B>,
    exact: ExactFlags,
) -> IrResult<Option<Value<'ctx, B>>> {
    let (lhs, rhs) = match constants2(lhs, rhs) {
        Some(values) => values,
        None => return Ok(None),
    };
    // Upstream `ConstantFolder::FoldExactBinOp` passes
    // `IsExact ? PossiblyExactOperator::IsExact : 0` to `ConstantExpr::get`,
    // but only on its `ConstantExpr::isDesirableBinOp` arm.
    // `binary_constant_expr_opcode` (inside `fold_binary_constants`) is that
    // gate here, and `ConstantExpr::isDesirableBinOp` answers `false` for
    // every opcode this hook is reachable with -- `udiv`, `sdiv`, `lshr` and
    // `ashr` are all in its `return false` list -- so the exactness bit never
    // has a `ConstantExpr` to attach to and both arms fall through to
    // `ConstantFoldBinaryInstruction`. The parameter is threaded to keep the
    // seam shaped like upstream's, not because this folder reads it.
    let _ = exact;
    fold_binary_constants(publication, opcode, lhs, rhs, ConstantExprFlags::none())
}

/// The public hooks can also be called without an IrBuilder. Refuse an
/// incomplete operand before creating any ConstantExpr or reverse edge.
fn fold_operand<'ctx, B: ModuleBrand>(value: Value<'ctx, B>) -> Option<Constant<'ctx, B>> {
    Constant::try_from_admitted(value)
        .ok()
        .filter(|operand| !unresolved(*operand))
}

fn constants2<'ctx, B: ModuleBrand + 'ctx>(
    lhs: Value<'ctx, B>,
    rhs: Value<'ctx, B>,
) -> Option<(Constant<'ctx, B>, Constant<'ctx, B>)> {
    Some((fold_operand(lhs)?, fold_operand(rhs)?))
}

fn pointer_cast_opcode<B: ModuleBrand>(
    source_ty: Type<'_, B>,
    dest_ty: Type<'_, B>,
) -> IrResult<CastOpcode> {
    let Some(source) = ptr_or_ptr_vector_address_space(source_ty) else {
        return invalid_pointer_cast();
    };
    if dest_ty.is_int_or_int_vector() {
        if !lane_shape_matches(source_ty, dest_ty) {
            return invalid_pointer_cast();
        }
        return Ok(CastOpcode::PtrToInt);
    }
    let Some(dest) = ptr_or_ptr_vector_address_space(dest_ty) else {
        return invalid_pointer_cast();
    };
    if source != dest {
        if !lane_shape_matches(source_ty, dest_ty) {
            return invalid_pointer_cast();
        }
        Ok(CastOpcode::AddrSpaceCast)
    } else if pointer_bitcast_shape_matches(source_ty, dest_ty) {
        Ok(CastOpcode::BitCast)
    } else {
        invalid_pointer_cast()
    }
}

fn pointer_bitcast_or_addrspace_cast_opcode<B: ModuleBrand>(
    source_ty: Type<'_, B>,
    dest_ty: Type<'_, B>,
) -> IrResult<CastOpcode> {
    let Some(source) = ptr_or_ptr_vector_address_space(source_ty) else {
        return invalid_pointer_cast();
    };
    let Some(dest) = ptr_or_ptr_vector_address_space(dest_ty) else {
        return invalid_pointer_cast();
    };
    if source != dest {
        if !lane_shape_matches(source_ty, dest_ty) {
            return invalid_pointer_cast();
        }
        Ok(CastOpcode::AddrSpaceCast)
    } else if pointer_bitcast_shape_matches(source_ty, dest_ty) {
        Ok(CastOpcode::BitCast)
    } else {
        invalid_pointer_cast()
    }
}

fn ptr_or_ptr_vector_address_space<B: ModuleBrand>(ty: Type<'_, B>) -> Option<crate::AddressSpace> {
    match ty.data() {
        TypeData::Pointer { addr_space } => Some(*addr_space),
        TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => {
            ptr_or_ptr_vector_address_space(Type::new(*elem, ty.module))
        }
        _ => None,
    }
}

fn lane_shape_matches<B: ModuleBrand>(lhs: Type<'_, B>, rhs: Type<'_, B>) -> bool {
    lhs.data().element_count() == rhs.data().element_count()
}

fn pointer_bitcast_shape_matches<B: ModuleBrand>(lhs: Type<'_, B>, rhs: Type<'_, B>) -> bool {
    match (lhs.data().element_count(), rhs.data().element_count()) {
        (None, None) => true,
        (Some(lhs_shape), Some(rhs_shape)) => lhs_shape == rhs_shape,
        (None, Some(count)) | (Some(count), None) => !count.scalable && count.min.get() == 1,
    }
}

fn invalid_pointer_cast<T>() -> IrResult<T> {
    Err(IrError::InvalidOperation {
        message: "invalid pointer cast constant expression",
    })
}

fn vector_element_type<'ctx, B: ModuleBrand + 'ctx>(ty: Type<'ctx, B>) -> Option<Type<'ctx, B>> {
    let (elem, _, _) = ty.data().as_vector()?;
    Some(Type::new(elem, ty.module))
}

fn shuffle_result_type<'ctx, B: ModuleBrand + 'ctx>(
    lhs_ty: Type<'ctx, B>,
    mask: &[ShuffleMaskElem],
) -> IrResult<Option<Type<'ctx, B>>> {
    let Some((elem, _, scalable)) = lhs_ty.data().as_vector() else {
        return Ok(None);
    };
    let lanes = shuffle_mask_lanes(mask)?;
    let module = lhs_ty.module;
    let elem_ty = Type::new(elem, module);
    Ok(Some(if scalable {
        module.scalable_vector_type(elem_ty, lanes)?.as_type()
    } else {
        module.vector_type(elem_ty, lanes)?.as_type()
    }))
}

/// A shuffle mask's length as the result's lane count — the one copy, which
/// [`IrBuilder::shuffle_vector`] calls too. Upstream builds the result as
/// `VectorType::get(…, Mask.size(), …)`, which asserts a non-zero `unsigned`
/// count, and llvmkit has no zero-lane type to build, so a length that is not
/// a lane count is [`IrError::InvalidShuffleMaskLength`].
///
/// Refused: a zero length, and a length above `u32::MAX`. The second needs a
/// mask of more than `u32::MAX` elements, so no test exercises it; the arm
/// exists because `mask.len()` is a `usize` and the lane count a `u32`.
///
/// [`IrBuilder::shuffle_vector`]: crate::IrBuilder::shuffle_vector
pub(super) fn shuffle_mask_lanes(mask: &[ShuffleMaskElem]) -> IrResult<NonZeroU32> {
    let len = mask.len();
    u32::try_from(len)
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or(IrError::InvalidShuffleMaskLength { len })
}

fn shuffle_mask_constant<'ctx, B: ModuleBrand + 'ctx>(
    publication: ConstantPublication<'_>,
    module: ModuleRef<'ctx, B>,
    mask: &[ShuffleMaskElem],
    scalable: bool,
) -> IrResult<Constant<'ctx, B>> {
    let i32_ty = module.i32_type();
    let mut elements = Vec::with_capacity(mask.len());
    for element in mask {
        match *element {
            ShuffleMaskElem::Poison => {
                elements.push(i32_ty.as_type().undef().as_constant());
            }
            ShuffleMaskElem::Lane(lane) => {
                let lane = i32::try_from(lane).map_err(|_| IrError::InvalidOperation {
                    message: "shufflevector mask lane exceeds i32",
                })?;
                elements.push(i32_ty.const_int(lane).as_constant());
            }
        }
    }
    let lanes = shuffle_mask_lanes(mask)?;
    (if scalable {
        VectorType::scalable_of(i32_ty, lanes)
    } else {
        VectorType::of(i32_ty, lanes)
    })
    .as_dyn()
    .fold_vector(publication, elements)
    .map(|constant| constant.as_constant())
}
