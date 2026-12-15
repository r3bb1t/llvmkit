//! Target-independent constant folding.
//!
//! Mirrors the pure-constant portions of `llvm/lib/IR/ConstantFold.cpp`.
//!
//! A fold may intern a new constant user and change existing reverse uses,
//! even when its operands are read-only. Those operations borrow the module's
//! layout token. Reading an aggregate element needs no writer.
//!
//! ## One module per fold
//!
//! A fold reads each handle through the module that minted it and builds its
//! result in its first handle's module. Two modules that share a brand — every
//! `Module::dynamic` is `DynBrand` — accept each other's handles without a type
//! error, so under D7 each public entry that takes more than one handle admits
//! every later one against its first handle's module through the checked door
//! (`slot_in`), before anything is read, and returns
//! [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) or [`IrError::ForeignType`](crate::IrError::ForeignType). It then calls its
//! crate-private `_trusting_same_module` core, which is the one crate code
//! calls with operands it minted or has already admitted — so each entry's
//! check is the only one on its path.

use crate::layout_token::ConstantPublication;
use core::convert::Infallible;
use core::num::NonZeroU32;

use super::array_len::ArrLenDyn;
use super::capability::Capability;
use super::cmp_predicate::{CmpPredicate, FloatPredicate, IntPredicate};
use super::constant::{
    Constant, ConstantData, ConstantExprData, ConstantExprFlags, ConstantExprInRange,
    ConstantExprOpcode, aggregate_element_count, is_poison, is_undef, is_undef_or_poison,
};
use super::constants::{ConstantExprOptions, ConstantFloatValue, ConstantIntValue, gep_lane_count};
use super::data_layout::FunctionPtrAlignType;
use super::derived_types::{ArrayType, FloatType, IntType, StructType, VectorType, erase_sized};
use super::element::ElemDyn;
use super::float_kind::FloatDyn;
use super::gep_no_wrap_flags::GepNoWrapFlags;
use super::global_alias::GlobalAlias;
use super::global_ifunc::GlobalIfunc;
use super::global_value::Linkage;
use super::global_variable::GlobalVariable;
use super::instr_types::{BinaryOpcode, CastOpcode, ShuffleMaskElem, UnaryOpcode};
use super::instruction::{InstructionKindData, InstructionView};
use super::instructions::{cast_is_valid, is_eliminable_cast_pair};
use super::int_width::IntDyn;
use super::layout_token::LayoutToken;
use super::module::{ModuleBrand, ModuleId, ModuleRef, ModuleView};
use super::r#type::{IrType, Type, TypeData, TypeSlotAccess};
use super::type_components::lanes;
use super::unnamed_addr::UnnamedAddr;
use super::value::{IsValue, Value, ValueKindData, ValueSlot, ValueSlotAccess};
use super::vec_len::LenDyn;
use super::{Dyn, FunctionValue, GepConstantError, IrResult, RoundingMode};
use crate::support::alignment::Align;
use crate::support::ap_float::{ApFloatCmpResult, ApFloatSemantics, ApFloatSign, NanPayload};
use crate::support::ap_int::{ApInt, Signedness};

impl<B: ModuleBrand> LayoutToken<'_, B> {
    /// Fresh users change their operands' use lists. Validate the authority
    /// before entering the folder, even when the answer might be cached.
    pub(crate) fn admit_fold(&mut self, owner: ModuleId) -> IrResult<ConstantPublication<'_>> {
        self.admit(owner)?;
        self.module().core_ref().require_publishable()?;
        Ok(ConstantPublication::from_folder(self.fold_writer()))
    }
}

/// Dispatch an instruction to the target-independent pure-constant folds
/// mirrored from `llvm/lib/IR/ConstantFold.cpp`.
///
/// Callers get `Ok(None)` when an operand is non-constant or the opcode has no
/// pure-constant fold. DataLayout / TLI analysis folds live in
/// [`crate::analysis::constant_folding`].
pub fn constant_fold_instruction<'ctx, B, C>(
    key: &mut LayoutToken<'ctx, B>,
    instruction: &InstructionView<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    let publication = key.fold_writer().admit(*instruction)?;
    let value = instruction.as_erased();
    // The operands are minted on the instruction's own reference, so a fold
    // keeps the instruction's capability (R12).
    let module = value.module;
    let ValueKindData::Instruction(data) = &value.data().kind else {
        return Ok(None);
    };

    // Upstream's `ConstantFoldInstruction` never threads `PossiblyExactOperator`'s
    // `isExact()` into the fold: `ConstantFoldInstOperandsImpl` (Analysis/
    // ConstantFolding.cpp) always calls `ConstantFoldBinaryOpOperands`, which
    // folds the plain value regardless of the instruction's `exact` flag. Only
    // `IrBuilderFolder::FoldExactBinOp` (see `ir_builder/constant_folder.rs`)
    // ever looks at exactness, and only to flag a lazily-built `ConstantExpr`;
    // it too falls back to the plain fold for non-`ConstantExpr` opcodes like
    // `udiv`/`sdiv`/`lshr`/`ashr`. So `is_exact` is intentionally dropped here.
    if let Some((opcode, lhs, rhs)) = binary_instruction_parts(&data.kind) {
        let Some(lhs) = constant_from_id(module, lhs) else {
            return Ok(None);
        };
        let Some(rhs) = constant_from_id(module, rhs) else {
            return Ok(None);
        };
        return constant_fold_binary_instruction_trusting_same_module(
            publication,
            opcode,
            lhs,
            rhs,
        );
    }

    match &data.kind {
        InstructionKindData::Cast(cast) => {
            let Some(src) = constant_from_id(module, cast.src.get()) else {
                return Ok(None);
            };
            constant_fold_cast_instruction_trusting_same_module(
                publication,
                cast.kind,
                src,
                value.ty(),
            )
        }
        InstructionKindData::Icmp(cmp) => {
            let Some(lhs) = constant_from_id(module, cmp.lhs.get()) else {
                return Ok(None);
            };
            let Some(rhs) = constant_from_id(module, cmp.rhs.get()) else {
                return Ok(None);
            };
            constant_fold_compare_instruction_trusting_same_module(
                publication,
                CmpPredicate::Int(cmp.predicate),
                lhs,
                rhs,
            )
        }
        InstructionKindData::Fcmp(cmp) => {
            let Some(lhs) = constant_from_id(module, cmp.lhs.get()) else {
                return Ok(None);
            };
            let Some(rhs) = constant_from_id(module, cmp.rhs.get()) else {
                return Ok(None);
            };
            constant_fold_compare_instruction_trusting_same_module(
                publication,
                CmpPredicate::Float(cmp.predicate),
                lhs,
                rhs,
            )
        }
        InstructionKindData::Fneg(fneg) => {
            let Some(src) = constant_from_id(module, fneg.src.get()) else {
                return Ok(None);
            };
            fold_resolved_unary(publication, UnaryOpcode::Fneg, src)
        }
        InstructionKindData::Select(select) => {
            let Some(cond) = constant_from_id(module, select.cond.get()) else {
                return Ok(None);
            };
            let Some(true_value) = constant_from_id(module, select.true_val.get()) else {
                return Ok(None);
            };
            let Some(false_value) = constant_from_id(module, select.false_val.get()) else {
                return Ok(None);
            };
            constant_fold_select_instruction_trusting_same_module(
                publication,
                cond,
                true_value,
                false_value,
            )
        }
        InstructionKindData::ExtractElement(extract) => {
            let Some(vector) = constant_from_id(module, extract.vector.get()) else {
                return Ok(None);
            };
            let Some(index) = constant_from_id(module, extract.index.get()) else {
                return Ok(None);
            };
            constant_fold_extract_element_instruction_trusting_same_module(
                publication,
                vector,
                index,
            )
        }
        InstructionKindData::InsertElement(insert) => {
            let Some(vector) = constant_from_id(module, insert.vector.get()) else {
                return Ok(None);
            };
            let Some(element) = constant_from_id(module, insert.value.get()) else {
                return Ok(None);
            };
            let Some(index) = constant_from_id(module, insert.index.get()) else {
                return Ok(None);
            };
            constant_fold_insert_element_instruction_trusting_same_module(
                publication,
                vector,
                element,
                index,
            )
        }
        InstructionKindData::ShuffleVector(shuffle) => {
            let Some(lhs) = constant_from_id(module, shuffle.lhs.get()) else {
                return Ok(None);
            };
            let Some(rhs) = constant_from_id(module, shuffle.rhs.get()) else {
                return Ok(None);
            };
            constant_fold_shuffle_vector_instruction_trusting_same_module(
                publication,
                lhs,
                rhs,
                &shuffle.mask,
            )
        }
        InstructionKindData::ExtractValue(extract) => {
            let Some(aggregate) = constant_from_id(module, extract.aggregate.get()) else {
                return Ok(None);
            };
            Ok(fold_resolved_extract_value(aggregate, &extract.indices))
        }
        InstructionKindData::InsertValue(insert) => {
            let Some(aggregate) = constant_from_id(module, insert.aggregate.get()) else {
                return Ok(None);
            };
            let Some(inserted) = constant_from_id(module, insert.value.get()) else {
                return Ok(None);
            };
            constant_fold_insert_value_instruction_trusting_same_module(
                publication,
                aggregate,
                inserted,
                &insert.indices,
            )
        }
        InstructionKindData::Gep(gep) => {
            let Some(pointer) = constant_from_id(module, gep.ptr.get()) else {
                return Ok(None);
            };
            let Some(indices) = constants_from_ids(module, gep.indices.iter().map(|id| id.get()))
            else {
                return Ok(None);
            };
            let source_ty = Type::new(gep.source_ty, module);
            // `ConstantExpr::isSupportedGetElementPtr`, which
            // `ConstantFoldInstOperandsImpl` asks before it folds anything.
            if source_ty.is_scalable() {
                return Ok(None);
            }
            constant_fold_get_element_ptr_trusting_same_module(publication, pointer, &indices, None)
        }
        InstructionKindData::Add(_)
        | InstructionKindData::Sub(_)
        | InstructionKindData::Mul(_)
        | InstructionKindData::Udiv(_)
        | InstructionKindData::Sdiv(_)
        | InstructionKindData::Urem(_)
        | InstructionKindData::Srem(_)
        | InstructionKindData::Shl(_)
        | InstructionKindData::Lshr(_)
        | InstructionKindData::Ashr(_)
        | InstructionKindData::And(_)
        | InstructionKindData::Or(_)
        | InstructionKindData::Xor(_)
        | InstructionKindData::Fadd(_)
        | InstructionKindData::Fsub(_)
        | InstructionKindData::Fmul(_)
        | InstructionKindData::Fdiv(_)
        | InstructionKindData::Frem(_)
        | InstructionKindData::Alloca(_)
        | InstructionKindData::Load(_)
        | InstructionKindData::Store(_)
        | InstructionKindData::Call(_)
        | InstructionKindData::Phi(_)
        | InstructionKindData::Freeze(_)
        | InstructionKindData::VaArg(_)
        | InstructionKindData::Fence(_)
        | InstructionKindData::AtomicCmpXchg(_)
        | InstructionKindData::AtomicRmw(_)
        | InstructionKindData::Switch(_)
        | InstructionKindData::IndirectBr(_)
        | InstructionKindData::Invoke(_)
        | InstructionKindData::CallBr(_)
        | InstructionKindData::LandingPad(_)
        | InstructionKindData::Resume(_)
        | InstructionKindData::CleanupPad(_)
        | InstructionKindData::CatchPad(_)
        | InstructionKindData::CatchReturn(_)
        | InstructionKindData::CleanupReturn(_)
        | InstructionKindData::CatchSwitch(_)
        | InstructionKindData::Ret(_)
        | InstructionKindData::Br(_)
        | InstructionKindData::Unreachable(_) => Ok(None),
    }
}

fn binary_instruction_parts(
    kind: &InstructionKindData,
) -> Option<(BinaryOpcode, ValueSlot, ValueSlot)> {
    let (opcode, data) = match kind {
        InstructionKindData::Add(data) => (BinaryOpcode::Add, data),
        InstructionKindData::Sub(data) => (BinaryOpcode::Sub, data),
        InstructionKindData::Mul(data) => (BinaryOpcode::Mul, data),
        InstructionKindData::Udiv(data) => (BinaryOpcode::Udiv, data),
        InstructionKindData::Sdiv(data) => (BinaryOpcode::Sdiv, data),
        InstructionKindData::Urem(data) => (BinaryOpcode::Urem, data),
        InstructionKindData::Srem(data) => (BinaryOpcode::Srem, data),
        InstructionKindData::Shl(data) => (BinaryOpcode::Shl, data),
        InstructionKindData::Lshr(data) => (BinaryOpcode::Lshr, data),
        InstructionKindData::Ashr(data) => (BinaryOpcode::Ashr, data),
        InstructionKindData::And(data) => (BinaryOpcode::And, data),
        InstructionKindData::Or(data) => (BinaryOpcode::Or, data),
        InstructionKindData::Xor(data) => (BinaryOpcode::Xor, data),
        InstructionKindData::Fadd(data) => (BinaryOpcode::Fadd, data),
        InstructionKindData::Fsub(data) => (BinaryOpcode::Fsub, data),
        InstructionKindData::Fmul(data) => (BinaryOpcode::Fmul, data),
        InstructionKindData::Fdiv(data) => (BinaryOpcode::Fdiv, data),
        InstructionKindData::Frem(data) => (BinaryOpcode::Frem, data),
        InstructionKindData::Fcmp(_)
        | InstructionKindData::Alloca(_)
        | InstructionKindData::Load(_)
        | InstructionKindData::Store(_)
        | InstructionKindData::Gep(_)
        | InstructionKindData::Call(_)
        | InstructionKindData::Select(_)
        | InstructionKindData::Cast(_)
        | InstructionKindData::Icmp(_)
        | InstructionKindData::Phi(_)
        | InstructionKindData::Fneg(_)
        | InstructionKindData::Freeze(_)
        | InstructionKindData::VaArg(_)
        | InstructionKindData::ExtractValue(_)
        | InstructionKindData::InsertValue(_)
        | InstructionKindData::ExtractElement(_)
        | InstructionKindData::InsertElement(_)
        | InstructionKindData::ShuffleVector(_)
        | InstructionKindData::Fence(_)
        | InstructionKindData::AtomicCmpXchg(_)
        | InstructionKindData::AtomicRmw(_)
        | InstructionKindData::Switch(_)
        | InstructionKindData::IndirectBr(_)
        | InstructionKindData::Invoke(_)
        | InstructionKindData::CallBr(_)
        | InstructionKindData::LandingPad(_)
        | InstructionKindData::Resume(_)
        | InstructionKindData::CleanupPad(_)
        | InstructionKindData::CatchPad(_)
        | InstructionKindData::CatchReturn(_)
        | InstructionKindData::CleanupReturn(_)
        | InstructionKindData::CatchSwitch(_)
        | InstructionKindData::Ret(_)
        | InstructionKindData::Br(_)
        | InstructionKindData::Unreachable(_) => return None,
    };
    Some((opcode, data.lhs.get(), data.rhs.get()))
}

/// The writer admitted the first operand's module. Unlike later inputs,
/// this constant has not passed through `slot_in`, so distinguish a
/// retired ID from one still waiting for the parser.
#[inline]
pub(super) fn pending_operand<'ctx, B: ModuleBrand, C: Capability>(
    operand: Constant<'ctx, B, C>,
) -> IrResult<bool> {
    operand
        .module
        .context()
        .pending_constant(operand.slot_trusting_same_module())
}

/// A placeholder and its constant users can still be rewritten by the
/// parser. Even an identity or an absorber must leave those uses intact.
#[inline]
pub(super) fn unresolved<'ctx, B: ModuleBrand, C: Capability>(
    operand: Constant<'ctx, B, C>,
) -> bool {
    operand
        .module
        .context()
        .is_unresolved_constant(operand.slot_trusting_same_module())
}

/// `dyn_cast<Constant>(V)` for folding the value at `id`. LLVM uses an
/// Argument for a local forward reference, so it fails that cast.
///
/// `isa<Constant>` is true of every `GlobalValue` upstream. llvmkit stores each
/// global kind in its own [`ValueKindData`] variant, so each is answered here as
/// the constant its `as_global_constant_ptr` names, which is the form the rest
/// of the folder reads (`docs/divergences.md` D3).
pub(crate) fn constant_from_id<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    module: ModuleRef<'ctx, B, C>,
    id: ValueSlot,
) -> Option<Constant<'ctx, B, C>> {
    let data = module.context().value_data(id);
    match &data.kind {
        ValueKindData::Constant(_) if module.context().is_unresolved_constant(id) => None,
        ValueKindData::Constant(_) => {
            Some(Constant::from_parts(Value::from_parts(id, module, data.ty)))
        }
        ValueKindData::Function(_) => Some(
            FunctionValue::<Dyn, B, C>::from_parts_unchecked(id, module).as_global_constant_ptr(),
        ),
        ValueKindData::GlobalAlias(_) => {
            Some(GlobalAlias::from_parts_unchecked(id, module, data.ty).as_global_constant_ptr())
        }
        ValueKindData::GlobalIfunc(_) => {
            Some(GlobalIfunc::from_parts_unchecked(id, module, data.ty).as_global_constant_ptr())
        }
        ValueKindData::GlobalVariable(_) => {
            Some(GlobalVariable::from_parts_unchecked(id, module, data.ty).as_global_constant_ptr())
        }
        ValueKindData::Argument { .. }
        | ValueKindData::BasicBlock(_)
        | ValueKindData::Instruction(_)
        | ValueKindData::MetadataAsValue(_)
        | ValueKindData::InlineAsm(_) => None,
    }
}

fn constants_from_ids<'ctx, B, C, I>(
    module: ModuleRef<'ctx, B, C>,
    ids: I,
) -> Option<Vec<Constant<'ctx, B, C>>>
where
    B: ModuleBrand + 'ctx,
    C: Capability,
    I: IntoIterator<Item = ValueSlot>,
{
    let mut constants = Vec::new();
    for id in ids {
        constants.push(constant_from_id(module, id)?);
    }
    Some(constants)
}

/// Fold a unary instruction with constant operands.
pub fn constant_fold_unary_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    opcode: UnaryOpcode,
    operand: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(operand.module.id())?;
    if pending_operand(operand)? {
        return Ok(None);
    }
    fold_resolved_unary(publication, opcode, operand)
}

pub(crate) fn fold_resolved_unary<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: UnaryOpcode,
    operand: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if is_poison(operand) {
        return Ok(Some(poison_for(operand.ty())));
    }

    match opcode {
        UnaryOpcode::Fneg => {
            if is_undef(operand) && !matches!(operand.ty().data(), TypeData::FixedVector { .. }) {
                return Ok(Some(operand));
            }
            if let Some((element_ty, lanes, scalable)) = operand.ty().data().as_vector() {
                let element_ty = Type::new(element_ty, operand.module);
                if let Some(splat) = operand.splat_value(false) {
                    let Some(folded) = fold_resolved_unary(publication, opcode, splat)? else {
                        return Ok(None);
                    };
                    return vector_splat_constant(publication, operand.ty(), folded);
                }
                if scalable {
                    return Ok(None);
                }
                let Some(walk) = lane_walk(&[operand], lanes, true) else {
                    return Ok(None);
                };
                let Some(elements) =
                    fixed_vector_elements_for_rebuild(publication, operand, walk, element_ty)?
                else {
                    return Ok(None);
                };
                let mut folded = Vec::with_capacity(elements.len());
                for element in elements {
                    let Some(result) = fold_resolved_unary(publication, opcode, element)? else {
                        return Ok(None);
                    };
                    folded.push(result);
                }
                return walk.finish(publication, operand.ty(), folded);
            }
            let Ok(value) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(operand) else {
                return Ok(None);
            };
            let negated = value.ap_float().change_sign();
            Ok(Some(value.ty().const_ap_float(&negated)?.as_constant()))
        }
    }
}

/// Fold a binary instruction with constant operands.
///
/// Errors with [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) if `rhs` belongs to a module other
/// than `lhs`'s.
pub fn constant_fold_binary_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(lhs.module.id())?;
    // Boundary: the caller's operands, admitted against `lhs`'s module.
    rhs.slot_in(lhs.module.id())?;
    if pending_operand(lhs)? || unresolved(rhs) {
        return Ok(None);
    }
    constant_fold_binary_instruction_trusting_same_module(publication, opcode, lhs, rhs)
}

/// [`constant_fold_binary_instruction`] for operands of one module.
pub(crate) fn constant_fold_binary_instruction_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if lhs.ty() != rhs.ty() {
        return Ok(None);
    }
    if let Some(opcode) = ScalarAddOrXor::from_binary(opcode)
        && matches!(lhs.ty().data(), TypeData::Integer { .. })
    {
        return Ok(fold_scalar_add_or_xor(publication, opcode, lhs, rhs));
    }

    if let Some(folded) = binop_identity(opcode, lhs, rhs) {
        return Ok(Some(folded));
    }

    if is_poison(lhs) || is_poison(rhs) {
        return Ok(Some(poison_for(lhs.ty())));
    }
    if matches!(
        opcode,
        BinaryOpcode::Udiv | BinaryOpcode::Sdiv | BinaryOpcode::Urem | BinaryOpcode::Srem
    ) && Constant::is_null_value(rhs)
    {
        return Ok(Some(poison_for(lhs.ty())));
    }

    if let Some(folded) = fold_undef_int_binary(publication, opcode, lhs, rhs) {
        return Ok(Some(folded));
    }
    if let Some(folded) = fold_undef_float_binary(publication, opcode, lhs, rhs)? {
        return Ok(Some(folded));
    }

    if let Some(folded) = binop_rhs_absorber(opcode, rhs) {
        return Ok(Some(folded));
    }

    if let Some(folded) = fold_global_pointer_and_mask(opcode, lhs, rhs) {
        return Ok(Some(folded));
    }

    if let Some(folded) = fold_vector_binary(publication, opcode, lhs, rhs)? {
        return Ok(Some(folded));
    }

    if let Some(folded) = fold_constant_expr_associative_binary(
        opcode,
        lhs,
        rhs,
        Constant::try_from_admitted,
        |lhs, rhs, step| match step {
            AssociativeBinaryStep::Build => {
                build_binary_constant_or_expr(publication, opcode, lhs, rhs)
            }
            AssociativeBinaryStep::Fold => {
                constant_fold_binary_instruction_trusting_same_module(publication, opcode, lhs, rhs)
            }
        },
    )? {
        return Ok(Some(folded));
    }

    if matches!(opcode, BinaryOpcode::Urem | BinaryOpcode::Srem)
        && let Some(folded) = fold_i1_binary(publication, opcode, lhs, rhs)?
    {
        return Ok(Some(folded));
    }

    let folded = match opcode {
        BinaryOpcode::Add
        | BinaryOpcode::Sub
        | BinaryOpcode::Mul
        | BinaryOpcode::Udiv
        | BinaryOpcode::Sdiv
        | BinaryOpcode::Urem
        | BinaryOpcode::Srem
        | BinaryOpcode::Shl
        | BinaryOpcode::Lshr
        | BinaryOpcode::Ashr
        | BinaryOpcode::And
        | BinaryOpcode::Or
        | BinaryOpcode::Xor => fold_int_binary(opcode, lhs, rhs),
        BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem => fold_float_binary(opcode, lhs, rhs)?,
    };
    if folded.is_some() {
        return Ok(folded);
    }
    if let Some(folded) = fold_i1_binary(publication, opcode, lhs, rhs)? {
        return Ok(Some(folded));
    }
    if let Some(folded) = binop_lhs_absorber(opcode, lhs) {
        return Ok(Some(folded));
    }
    Ok(None)
}

/// The scalar operations reachable from an unflagged Add, including the
/// i1 lowering to Xor. Both accept and return the same integer type.
#[derive(Clone, Copy)]
enum ScalarAddOrXor {
    Add,
    Xor,
}

impl ScalarAddOrXor {
    fn from_binary(opcode: BinaryOpcode) -> Option<Self> {
        match opcode {
            BinaryOpcode::Add => Some(Self::Add),
            BinaryOpcode::Xor => Some(Self::Xor),
            _ => None,
        }
    }

    fn binary(self) -> BinaryOpcode {
        match self {
            Self::Add => BinaryOpcode::Add,
            Self::Xor => BinaryOpcode::Xor,
        }
    }

    fn expression(self) -> ConstantExprOpcode {
        match self {
            Self::Add => ConstantExprOpcode::Add,
            Self::Xor => ConstantExprOpcode::Xor,
        }
    }
}

/// The all-constant branch of an unflagged scalar add. Both operands have
/// already been admitted at the same owner, with the same scalar integer
/// type, and neither contains a pending forward reference.
pub(crate) fn constant_add_admitted<'ctx, B: ModuleBrand, C: Capability>(
    publication: ConstantPublication<'_>,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Constant<'ctx, B, C> {
    build_scalar_add_or_xor(publication, ScalarAddOrXor::Add, lhs, rhs)
}

fn build_scalar_add_or_xor<'ctx, B: ModuleBrand, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: ScalarAddOrXor,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Constant<'ctx, B, C> {
    if let Some(folded) = fold_scalar_add_or_xor(publication, opcode, lhs, rhs) {
        return folded;
    }
    let ty = lhs.ty().slot_trusting_same_module();
    let slot = publication.intern_constant_expr(ConstantExprData {
        opcode: opcode.expression(),
        result_ty: ty,
        source_ty: None,
        operands: Box::new([
            lhs.slot_trusting_same_module(),
            rhs.slot_trusting_same_module(),
        ]),
        indices: Box::new([]),
        mask: Box::new([]),
        flags: ConstantExprFlags::none(),
    });
    Constant::from_parts(Value::from_parts(slot, lhs.module, ty))
}

fn fold_scalar_add_or_xor<'ctx, B: ModuleBrand, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: ScalarAddOrXor,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Option<Constant<'ctx, B, C>> {
    let binary = opcode.binary();
    if let Some(identity) = binop_identity(binary, lhs, rhs) {
        return Some(identity);
    }
    if is_poison(lhs) || is_poison(rhs) {
        return Some(poison_for(lhs.ty()));
    }
    if let Some(undef) = fold_undef_int_binary(publication, binary, lhs, rhs) {
        return Some(undef);
    }
    let reassociated = fold_constant_expr_associative_binary(
        binary,
        lhs,
        rhs,
        // A stored binary ConstantExpr admits constant operands of its exact
        // integer type. Raw global slots have pointer type.
        |operand| Ok::<_, Infallible>(Constant::from_parts(operand)),
        |lhs, rhs, step| {
            Ok(match step {
                AssociativeBinaryStep::Build => {
                    Some(build_scalar_add_or_xor(publication, opcode, lhs, rhs))
                }
                AssociativeBinaryStep::Fold => {
                    fold_scalar_add_or_xor(publication, opcode, lhs, rhs)
                }
            })
        },
    )
    .unwrap_or_else(|never| match never {});
    if reassociated.is_some() {
        return reassociated;
    }
    if let Some(folded) = fold_int_binary(binary, lhs, rhs) {
        return Some(folded);
    }
    if matches!(opcode, ScalarAddOrXor::Add)
        && matches!(lhs.ty().data(), TypeData::Integer { bits: 1 })
    {
        return Some(build_scalar_add_or_xor(
            publication,
            ScalarAddOrXor::Xor,
            lhs,
            rhs,
        ));
    }
    None
}

fn fold_vector_binary<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some((element_ty, lanes, scalable)) = lhs.ty().data().as_vector() else {
        return Ok(None);
    };
    let element_ty = Type::new(element_ty, lhs.module);
    if let (Some(lhs_splat), Some(rhs_splat)) = (lhs.splat_value(false), rhs.splat_value(false)) {
        let Some(folded) =
            build_binary_constant_or_expr(publication, opcode, lhs_splat, rhs_splat)?
        else {
            return Ok(None);
        };
        return vector_splat_constant(publication, lhs.ty(), folded);
    }
    if scalable {
        return Ok(None);
    }
    let Some(walk) = lane_walk(&[lhs, rhs], lanes, true) else {
        return Ok(None);
    };
    let Some(lhs_elements) = fixed_vector_elements_for_rebuild(publication, lhs, walk, element_ty)?
    else {
        return Ok(None);
    };
    let Some(rhs_elements) = fixed_vector_elements_for_rebuild(publication, rhs, walk, element_ty)?
    else {
        return Ok(None);
    };
    if lhs_elements.len() != rhs_elements.len() {
        return Ok(None);
    }
    let mut folded = Vec::with_capacity(lhs_elements.len());
    for (lhs_element, rhs_element) in lhs_elements.into_iter().zip(rhs_elements) {
        let Some(element) =
            build_binary_constant_or_expr(publication, opcode, lhs_element, rhs_element)?
        else {
            return Ok(None);
        };
        folded.push(element);
    }
    walk.finish(publication, lhs.ty(), folded)
}

enum AssociativeBinaryStep {
    Build,
    Fold,
}

fn fold_constant_expr_associative_binary<'ctx, B: ModuleBrand, C: Capability, E>(
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
    operand: impl Fn(Value<'ctx, B, C>) -> Result<Constant<'ctx, B, C>, E>,
    combine: impl Fn(
        Constant<'ctx, B, C>,
        Constant<'ctx, B, C>,
        AssociativeBinaryStep,
    ) -> Result<Option<Constant<'ctx, B, C>>, E>,
) -> Result<Option<Constant<'ctx, B, C>>, E> {
    let ValueKindData::Constant(ConstantData::Expr(expr)) = &lhs.as_erased().data().kind else {
        if opcode.is_commutative()
            && matches!(
                &rhs.as_erased().data().kind,
                ValueKindData::Constant(ConstantData::Expr(_))
            )
        {
            let step = if ConstantIntValue::<IntDyn, B, C>::try_from_admitted(lhs).is_ok()
                && opcode.is_desirable_constant_expr()
            {
                AssociativeBinaryStep::Build
            } else {
                AssociativeBinaryStep::Fold
            };
            return combine(rhs, lhs, step);
        }
        return Ok(None);
    };
    if !opcode.is_associative() || expr.opcode.binary_opcode() != Some(opcode) {
        return Ok(None);
    }
    let [operand0, operand1] = expr.operands.as_ref() else {
        return Ok(None);
    };
    let module = lhs.module;
    let operand0_data = module.context().value_data(*operand0);
    let operand1_data = module.context().value_data(*operand1);
    let operand0 = operand(Value::from_parts(*operand0, module, operand0_data.ty))?;
    let operand1 = operand(Value::from_parts(*operand1, module, operand1_data.ty))?;
    let Some(nested) = combine(operand1, rhs, AssociativeBinaryStep::Build)? else {
        return Ok(None);
    };
    if constant_expr_binary_opcode_of(nested) == Some(opcode) {
        return Ok(None);
    }
    combine(operand0, nested, AssociativeBinaryStep::Build)
}

fn build_binary_constant_or_expr<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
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
                ConstantExprFlags::none(),
            )
            .map(Some);
    }
    constant_fold_binary_instruction_trusting_same_module(publication, opcode, lhs, rhs)
}

fn constant_expr_binary_opcode_of<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> Option<BinaryOpcode> {
    let ValueKindData::Constant(ConstantData::Expr(expr)) = &constant.as_erased().data().kind
    else {
        return None;
    };
    expr.opcode.binary_opcode()
}

/// Fold a cast instruction with a constant operand. A cast
/// `CastInst::castIsValid` refuses does not fold (`Ok(None)`): upstream's
/// `ConstantFoldCastInstruction` is only reached with a valid cast, which its
/// callers guarantee.
///
/// Errors with [`IrError::ForeignType`](crate::IrError::ForeignType) if `dest_ty` belongs to a module other
/// than `operand`'s.
pub fn constant_fold_cast_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    opcode: CastOpcode,
    operand: Constant<'ctx, B, C>,
    dest_ty: Type<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(operand.module.id())?;
    // Boundary: the caller's destination type, admitted against `operand`'s
    // module.
    dest_ty.slot_in(operand.module.id())?;
    if pending_operand(operand)? {
        return Ok(None);
    }
    constant_fold_cast_instruction_trusting_same_module(publication, opcode, operand, dest_ty)
}

/// [`constant_fold_cast_instruction`] for an operand and type of one module.
pub(crate) fn constant_fold_cast_instruction_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    opcode: CastOpcode,
    operand: Constant<'ctx, B, C>,
    dest_ty: Type<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    // Upstream's callers guarantee `CastInst::castIsValid` before
    // `ConstantFoldCastInstruction`; here every route in (the public entry,
    // the builder's folder, the constant evaluator, the analyses) passes
    // through this one check, so no arm below folds an invalid cast.
    if !cast_is_valid(opcode, operand.ty(), dest_ty) {
        return Ok(None);
    }
    fold_valid_cast(publication, opcode, operand, dest_ty)
}

/// `ConstantFoldCastInstruction` for a cast already known valid: the entry
/// above checked it, the cast-pair fold checked the pair's cast, or it is a
/// lane of a valid same-lane vector cast. Each of `cast_is_valid`'s vector
/// rules asks that the element counts agree and then applies the scalar rule
/// to the elements — `bitcast`'s equal total size, over equal lane counts, is
/// equal element size — so each lane of a valid same-lane vector cast is a
/// valid cast, and the per-lane recursion does not re-validate it.
fn fold_valid_cast<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: CastOpcode,
    operand: Constant<'ctx, B, C>,
    dest_ty: Type<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if is_poison(operand) {
        return Ok(Some(poison_for(dest_ty)));
    }
    if is_undef(operand) {
        return match opcode {
            CastOpcode::Zext | CastOpcode::Sext | CastOpcode::UiToFp | CastOpcode::SiToFp => {
                Ok(dest_ty.null_value())
            }
            CastOpcode::Trunc
            | CastOpcode::FpTrunc
            | CastOpcode::FpExt
            | CastOpcode::FpToUi
            | CastOpcode::FpToSi
            | CastOpcode::BitCast
            | CastOpcode::PtrToAddr
            | CastOpcode::PtrToInt
            | CastOpcode::IntToPtr
            | CastOpcode::AddrSpaceCast => Ok(Some(dest_ty.undef().as_constant())),
        };
    }
    if Constant::is_null_value(operand) && !matches!(opcode, CastOpcode::AddrSpaceCast) {
        return Ok(dest_ty.null_value());
    }
    if let Some(folded) = fold_constant_cast_pair(publication, opcode, operand, dest_ty)? {
        return Ok(Some(folded));
    }
    if let Some(folded) = fold_same_lane_vector_cast(publication, opcode, operand, dest_ty)? {
        return Ok(Some(folded));
    }

    match opcode {
        CastOpcode::Trunc | CastOpcode::Zext | CastOpcode::Sext => {
            let Ok(src) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(operand) else {
                return Ok(None);
            };
            let Ok(dst_ty) = IntType::<IntDyn, B, C>::try_from(dest_ty) else {
                return Ok(None);
            };
            let src_ap = src.ap_int();
            let dst_bits = dst_ty.bit_width();
            let result = match opcode {
                CastOpcode::Trunc => src_ap.trunc(dst_bits),
                CastOpcode::Zext => src_ap.zext(dst_bits),
                CastOpcode::Sext => src_ap.sext(dst_bits),
                _ => None,
            };
            let Some(result) = result else {
                return Ok(None);
            };
            Ok(Some(dst_ty.const_ap_int(&result)?.as_constant()))
        }
        CastOpcode::FpTrunc | CastOpcode::FpExt => {
            let Ok(src) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(operand) else {
                return Ok(None);
            };
            let Ok(dst_ty) = FloatType::<FloatDyn, B, C>::try_from(dest_ty) else {
                return Ok(None);
            };
            let (result, _, _) = src
                .ap_float()
                .convert(dst_ty.semantics(), RoundingMode::NearestTiesToEven);
            Ok(Some(dst_ty.const_ap_float(&result)?.as_constant()))
        }
        CastOpcode::FpToUi | CastOpcode::FpToSi => {
            let Ok(src) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(operand) else {
                return Ok(None);
            };
            let Ok(dst_ty) = IntType::<IntDyn, B, C>::try_from(dest_ty) else {
                return Ok(None);
            };
            let signedness = match opcode {
                CastOpcode::FpToSi => Signedness::Signed,
                _ => Signedness::Unsigned,
            };
            let (result, status, _) = src.ap_float().convert_to_integer(
                dst_ty.bit_width(),
                signedness,
                RoundingMode::TowardZero,
            );
            if status.contains(crate::ApFloatStatus::INVALID_OP) {
                return Ok(Some(poison_for(dst_ty.as_type())));
            }
            Ok(Some(dst_ty.const_ap_int(&result)?.as_constant()))
        }
        CastOpcode::UiToFp | CastOpcode::SiToFp => {
            let Ok(src) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(operand) else {
                return Ok(None);
            };
            let Ok(dst_ty) = FloatType::<FloatDyn, B, C>::try_from(dest_ty) else {
                return Ok(None);
            };
            let signedness = match opcode {
                CastOpcode::SiToFp => Signedness::Signed,
                _ => Signedness::Unsigned,
            };
            let (result, _) = crate::ApFloat::convert_from_ap_int(
                dst_ty.semantics(),
                &src.ap_int(),
                signedness,
                RoundingMode::NearestTiesToEven,
            );
            Ok(Some(dst_ty.const_ap_float(&result)?.as_constant()))
        }
        CastOpcode::BitCast => fold_bitcast(publication, operand, dest_ty),
        CastOpcode::PtrToAddr
        | CastOpcode::PtrToInt
        | CastOpcode::IntToPtr
        | CastOpcode::AddrSpaceCast => Ok(None),
    }
}

/// `dyn_cast<ConstantExpr>(C)` with `CE->isCast()`: its opcode and
/// `CE->getOperand(0)`.
pub(crate) fn constant_cast_expr<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> Option<(CastOpcode, Constant<'ctx, B, C>)> {
    let ValueKindData::Constant(ConstantData::Expr(expr)) = &constant.as_erased().data().kind
    else {
        return None;
    };
    let opcode = expr.opcode.cast_opcode()?;
    let [source] = expr.operands.as_ref() else {
        return None;
    };
    Some((opcode, constant_from_id(constant.module, *source)?))
}

/// Ports the `CE->isCast()` arm of `ConstantFoldCastInstruction`, with
/// `foldConstantCastPair`: no `DataLayout`, so a pair that needs one stands.
fn fold_constant_cast_pair<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: CastOpcode,
    operand: Constant<'ctx, B, C>,
    dest_ty: Type<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some((first_opcode, source)) = constant_cast_expr(operand) else {
        return Ok(None);
    };
    let Some(new_opcode) = is_eliminable_cast_pair(
        first_opcode,
        opcode,
        source.ty(),
        operand.ty(),
        dest_ty,
        None,
    ) else {
        return Ok(None);
    };
    // The pair's cast is `isEliminableCastPair`'s table answer, not a cast
    // that follows from the one the entry checked, so it is checked itself.
    if !cast_is_valid(new_opcode, source.ty(), dest_ty) {
        return Ok(None);
    }
    fold_maybe_undesirable_cast(publication, new_opcode, source, dest_ty)
}

fn fold_maybe_undesirable_cast<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: CastOpcode,
    value: Constant<'ctx, B, C>,
    dest_ty: Type<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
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
            .map(Some);
    }
    fold_valid_cast(publication, opcode, value, dest_ty)
}

/// Fold an integer or floating-point compare instruction.
///
/// Errors with [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) if `rhs` belongs to a module other
/// than `lhs`'s.
pub fn constant_fold_compare_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    predicate: CmpPredicate,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(lhs.module.id())?;
    // Boundary: the caller's operands, admitted against `lhs`'s module.
    rhs.slot_in(lhs.module.id())?;
    if pending_operand(lhs)? || unresolved(rhs) {
        return Ok(None);
    }
    constant_fold_compare_instruction_trusting_same_module(publication, predicate, lhs, rhs)
}

/// [`constant_fold_compare_instruction`] for operands of one module.
pub(crate) fn constant_fold_compare_instruction_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    predicate: CmpPredicate,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if lhs.ty() != rhs.ty() {
        return Ok(None);
    }

    let result_ty = compare_result_type(lhs.ty());
    if matches!(predicate, CmpPredicate::Float(FloatPredicate::False)) {
        return bool_constant_for_type(publication, result_ty, false);
    }
    if matches!(predicate, CmpPredicate::Float(FloatPredicate::True)) {
        return bool_constant_for_type(publication, result_ty, true);
    }
    if is_poison(lhs) || is_poison(rhs) {
        return Ok(Some(poison_for(result_ty)));
    }
    if is_undef(lhs) || is_undef(rhs) {
        return fold_undef_compare(publication, predicate, result_ty, lhs, rhs);
    }
    if let CmpPredicate::Int(pred) = predicate {
        if Constant::is_null_value(rhs) {
            match pred {
                IntPredicate::Uge => return bool_constant_for_type(publication, result_ty, true),
                IntPredicate::Ult => return bool_constant_for_type(publication, result_ty, false),
                _ => {}
            }
        }
        if is_i1_or_i1_vector_type(lhs.ty()) {
            match pred {
                IntPredicate::Eq => {
                    let lhs_is_expr = matches!(
                        &lhs.as_erased().data().kind,
                        ValueKindData::Constant(ConstantData::Expr(_))
                    );
                    let (lhs, rhs) = if lhs_is_expr {
                        let Some(rhs_not) = constant_not(publication, rhs)? else {
                            return Ok(None);
                        };
                        (lhs, rhs_not)
                    } else {
                        let Some(lhs_not) = constant_not(publication, lhs)? else {
                            return Ok(None);
                        };
                        (lhs_not, rhs)
                    };
                    return build_binary_constant_or_expr(publication, BinaryOpcode::Xor, lhs, rhs);
                }
                IntPredicate::Ne => {
                    return build_binary_constant_or_expr(publication, BinaryOpcode::Xor, lhs, rhs);
                }
                _ => {}
            }
        }
    }

    if lhs.ty().data().as_vector().is_some()
        && let (Some(lhs_splat), Some(rhs_splat)) = (lhs.splat_value(false), rhs.splat_value(false))
        && let Some(folded) = constant_fold_compare_instruction_trusting_same_module(
            publication,
            predicate,
            lhs_splat,
            rhs_splat,
        )?
    {
        return vector_splat_constant(publication, result_ty, folded);
    }
    if let Some((element_ty, lanes, scalable)) = lhs.ty().data().as_vector() {
        if scalable {
            return Ok(None);
        }
        let element_ty = Type::new(element_ty, lhs.module);
        let Some(walk) = lane_walk(&[lhs, rhs], lanes, true) else {
            return Ok(None);
        };
        let Some(lhs_elements) =
            fixed_vector_elements_for_rebuild(publication, lhs, walk, element_ty)?
        else {
            return Ok(None);
        };
        let Some(rhs_elements) =
            fixed_vector_elements_for_rebuild(publication, rhs, walk, element_ty)?
        else {
            return Ok(None);
        };
        if lhs_elements.len() != rhs_elements.len() {
            return Ok(None);
        }
        let mut result = Vec::with_capacity(lhs_elements.len());
        for (lhs_element, rhs_element) in lhs_elements.into_iter().zip(rhs_elements) {
            let Some(folded) = constant_fold_compare_instruction_trusting_same_module(
                publication,
                predicate,
                lhs_element,
                rhs_element,
            )?
            else {
                return Ok(None);
            };
            result.push(folded);
        }
        return walk.finish(publication, result_ty, result);
    }

    match predicate {
        CmpPredicate::Int(pred) => {
            if let (Ok(lhs_int), Ok(rhs_int)) = (
                ConstantIntValue::<IntDyn, B, C>::try_from_admitted(lhs),
                ConstantIntValue::<IntDyn, B, C>::try_from_admitted(rhs),
            ) {
                let result = fold_int_predicate(pred, &lhs_int.ap_int(), &rhs_int.ap_int());
                return bool_constant_for_type(publication, result_ty, result);
            }
            if let Some(relation) = evaluate_icmp_relation(lhs, rhs)
                && let Some(result) = relation_satisfies_predicate(relation, pred)
            {
                return bool_constant_for_type(publication, result_ty, result);
            }
            let lhs_is_not_expr = !matches!(
                &lhs.as_erased().data().kind,
                ValueKindData::Constant(ConstantData::Expr(_))
            );
            let rhs_is_expr = matches!(
                &rhs.as_erased().data().kind,
                ValueKindData::Constant(ConstantData::Expr(_))
            );
            if (lhs_is_not_expr && rhs_is_expr)
                || (Constant::is_null_value(lhs) && !Constant::is_null_value(rhs))
            {
                return constant_fold_compare_instruction_trusting_same_module(
                    publication,
                    CmpPredicate::Int(swapped_int_predicate(pred)),
                    rhs,
                    lhs,
                );
            }
            Ok(None)
        }
        CmpPredicate::Float(pred) => {
            if lhs == rhs {
                match pred {
                    FloatPredicate::One => {
                        return bool_constant_for_type(publication, result_ty, false);
                    }
                    FloatPredicate::Ueq => {
                        return bool_constant_for_type(publication, result_ty, true);
                    }
                    _ => {}
                }
            }
            let Ok(lhs) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(lhs) else {
                return Ok(None);
            };
            let Ok(rhs) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(rhs) else {
                return Ok(None);
            };
            let result = fold_float_predicate(pred, lhs.ap_float().compare(&rhs.ap_float()));
            bool_constant_for_type(publication, result_ty, result)
        }
    }
}

fn evaluate_icmp_relation<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Option<IntPredicate> {
    if lhs == rhs {
        return Some(IntPredicate::Eq);
    }
    if !matches!(lhs.ty().data(), TypeData::Pointer { .. }) {
        return None;
    }
    if constant_relation_complexity(lhs) < constant_relation_complexity(rhs) {
        return evaluate_icmp_relation(rhs, lhs).map(swapped_int_predicate);
    }
    if let Some(relation) = evaluate_gep_icmp_relation(lhs, rhs) {
        return Some(relation);
    }
    if let Some((lhs_function, _)) = block_address_info(lhs) {
        if let Some((rhs_function, _)) = block_address_info(rhs) {
            if lhs_function != rhs_function {
                return Some(IntPredicate::Ne);
            }
        } else if is_pointer_null(rhs) {
            return Some(IntPredicate::Ne);
        }
    }
    if let Some(lhs_global) = global_value_ref(lhs) {
        if let Some(rhs_global) = global_value_ref(rhs) {
            return are_globals_potentially_equal(lhs.as_erased().module(), lhs_global, rhs_global);
        }
        if block_address_info(rhs).is_some() {
            return Some(IntPredicate::Ne);
        }
        // GlobalVals can never be null unless they have external weak linkage
        // (aliases are not evaluated here). Upstream additionally requires
        // `!NullPointerIsDefined(nullptr, GV->getType()->getAddressSpace())`
        // (ConstantFold.cpp), and `NullPointerIsDefined(nullptr, AS)`
        // (Function.cpp) is `AS != 0`, i.e. defined (so the fold is unsound)
        // whenever the global's address space isn't the default 0.
        if is_pointer_null(rhs)
            && !global_has_external_weak_linkage(lhs.as_erased().module(), lhs_global)
            && !global_is_alias(lhs.as_erased().module(), lhs_global)
            && pointer_address_space(lhs.ty()) == Some(crate::AddressSpace::DEFAULT)
        {
            return Some(IntPredicate::Ugt);
        }
    }
    None
}

fn evaluate_gep_icmp_relation<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Option<IntPredicate> {
    let lhs_expr = gep_expr_data(lhs)?;
    let module = lhs.as_erased().module();
    let lhs_base_global = gep_base_global(module, lhs_expr);

    if is_pointer_null(rhs) {
        if let Some(lhs_base_global) = lhs_base_global
            && !global_has_external_weak_linkage(module, lhs_base_global)
            && gep_expr_is_inbounds(lhs_expr)
        {
            return Some(IntPredicate::Ugt);
        }
        return None;
    }

    if let Some(rhs_global) = global_value_ref(rhs) {
        if let Some(lhs_global) = lhs_base_global
            && lhs_global != rhs_global
        {
            if gep_has_all_zero_indices(module, lhs_expr) {
                return are_globals_potentially_equal(module, lhs_global, rhs_global);
            }
            return None;
        }
        return None;
    }

    if let Some(rhs_expr) = gep_expr_data(rhs)
        && let (Some(lhs_global), Some(rhs_global)) =
            (lhs_base_global, gep_base_global(module, rhs_expr))
        && lhs_global != rhs_global
    {
        if gep_has_all_zero_indices(module, lhs_expr) && gep_has_all_zero_indices(module, rhs_expr)
        {
            return are_globals_potentially_equal(module, lhs_global, rhs_global);
        }
        return None;
    }

    None
}

fn gep_expr_data<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> Option<&'ctx ConstantExprData> {
    let ValueKindData::Constant(ConstantData::Expr(expr)) = &constant.as_erased().data().kind
    else {
        return None;
    };
    if expr.opcode == ConstantExprOpcode::GetElementPtr {
        Some(expr)
    } else {
        None
    }
}

fn gep_base_global<'ctx, B: ModuleBrand + 'ctx>(
    module: ModuleView<'ctx, B>,
    expr: &ConstantExprData,
) -> Option<ValueSlot> {
    let base = constant_from_id(ModuleRef::from(module), *expr.operands.first()?)?;
    global_value_ref(base)
}

fn gep_has_all_zero_indices<'ctx, B: ModuleBrand + 'ctx>(
    module: ModuleView<'ctx, B>,
    expr: &ConstantExprData,
) -> bool {
    expr.operands.iter().skip(1).all(|id| {
        constant_from_id(ModuleRef::from(module), *id)
            .is_some_and(|index| is_zero_int_constant(index))
    })
}

fn gep_expr_is_inbounds(expr: &ConstantExprData) -> bool {
    matches!(
        &expr.flags,
        ConstantExprFlags::Gep(flags) if flags.no_wrap().contains(GepNoWrapFlags::IN_BOUNDS)
    )
}

fn relation_satisfies_predicate(relation: IntPredicate, predicate: IntPredicate) -> Option<bool> {
    match relation {
        IntPredicate::Eq => Some(int_predicate_true_when_equal(predicate)),
        IntPredicate::Ne => match predicate {
            IntPredicate::Eq => Some(false),
            IntPredicate::Ne => Some(true),
            _ => None,
        },
        IntPredicate::Ult => match predicate {
            IntPredicate::Ult | IntPredicate::Ne | IntPredicate::Ule => Some(true),
            IntPredicate::Ugt | IntPredicate::Eq | IntPredicate::Uge => Some(false),
            _ => None,
        },
        IntPredicate::Ugt => match predicate {
            IntPredicate::Ugt | IntPredicate::Ne | IntPredicate::Uge => Some(true),
            IntPredicate::Ult | IntPredicate::Eq | IntPredicate::Ule => Some(false),
            _ => None,
        },
        IntPredicate::Ule => match predicate {
            IntPredicate::Ugt => Some(false),
            IntPredicate::Ult | IntPredicate::Ule => Some(true),
            _ => None,
        },
        IntPredicate::Uge => match predicate {
            IntPredicate::Ult => Some(false),
            IntPredicate::Ugt | IntPredicate::Uge => Some(true),
            _ => None,
        },
        IntPredicate::Slt => match predicate {
            IntPredicate::Slt | IntPredicate::Ne | IntPredicate::Sle => Some(true),
            IntPredicate::Sgt | IntPredicate::Eq | IntPredicate::Sge => Some(false),
            _ => None,
        },
        IntPredicate::Sgt => match predicate {
            IntPredicate::Sgt | IntPredicate::Ne | IntPredicate::Sge => Some(true),
            IntPredicate::Slt | IntPredicate::Eq | IntPredicate::Sle => Some(false),
            _ => None,
        },
        IntPredicate::Sle => match predicate {
            IntPredicate::Sgt => Some(false),
            IntPredicate::Slt | IntPredicate::Sle => Some(true),
            _ => None,
        },
        IntPredicate::Sge => match predicate {
            IntPredicate::Slt => Some(false),
            IntPredicate::Sgt | IntPredicate::Sge => Some(true),
            _ => None,
        },
    }
}

fn swapped_int_predicate(predicate: IntPredicate) -> IntPredicate {
    match predicate {
        IntPredicate::Eq => IntPredicate::Eq,
        IntPredicate::Ne => IntPredicate::Ne,
        IntPredicate::Ugt => IntPredicate::Ult,
        IntPredicate::Uge => IntPredicate::Ule,
        IntPredicate::Ult => IntPredicate::Ugt,
        IntPredicate::Ule => IntPredicate::Uge,
        IntPredicate::Sgt => IntPredicate::Slt,
        IntPredicate::Sge => IntPredicate::Sle,
        IntPredicate::Slt => IntPredicate::Sgt,
        IntPredicate::Sle => IntPredicate::Sge,
    }
}

fn constant_relation_complexity<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> u8 {
    match &constant.as_erased().data().kind {
        ValueKindData::Constant(ConstantData::Expr(_)) => 3,
        ValueKindData::Constant(ConstantData::GlobalValueRef { .. })
        | ValueKindData::Function(_)
        | ValueKindData::GlobalAlias(_)
        | ValueKindData::GlobalIfunc(_)
        | ValueKindData::GlobalVariable(_) => 2,
        ValueKindData::Constant(ConstantData::BlockAddress { .. }) => 1,
        _ => 0,
    }
}

fn global_value_ref<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> Option<ValueSlot> {
    // Internal: `constant` is read in its own module.
    global_value_ref_from_id(
        constant.as_erased().module(),
        constant.slot_trusting_same_module(),
    )
}

fn global_value_ref_from_id<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    id: ValueSlot,
) -> Option<ValueSlot> {
    match &module.context().value_data(id).kind {
        ValueKindData::Constant(ConstantData::GlobalValueRef { value }) => Some(*value),
        ValueKindData::Function(_)
        | ValueKindData::GlobalAlias(_)
        | ValueKindData::GlobalIfunc(_)
        | ValueKindData::GlobalVariable(_) => Some(id),
        _ => None,
    }
}

fn block_address_info<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> Option<(ValueSlot, ValueSlot)> {
    let ValueKindData::Constant(ConstantData::BlockAddress { function, block }) =
        &constant.as_erased().data().kind
    else {
        return None;
    };
    Some((*function, *block))
}

fn is_pointer_null<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    matches!(
        &constant.as_erased().data().kind,
        ValueKindData::Constant(ConstantData::PointerNull)
    )
}

fn are_globals_potentially_equal<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    lhs: ValueSlot,
    rhs: ValueSlot,
) -> Option<IntPredicate> {
    if lhs == rhs {
        return Some(IntPredicate::Eq);
    }
    if global_is_alias(module, lhs) || global_is_alias(module, rhs) {
        return None;
    }
    if global_is_unsafe_for_equality(module, lhs) || global_is_unsafe_for_equality(module, rhs) {
        return None;
    }
    Some(IntPredicate::Ne)
}

fn global_is_unsafe_for_equality<B: ModuleBrand>(module: ModuleView<'_, B>, id: ValueSlot) -> bool {
    if global_is_interposable(module, id) || global_has_global_unnamed_addr(module, id) {
        return true;
    }
    match &module.context().value_data(id).kind {
        ValueKindData::GlobalVariable(data) => {
            !Type::new(data.value_type, module).is_sized()
                || type_is_empty(Type::new(data.value_type, module))
        }
        ValueKindData::GlobalAlias(_) => true,
        _ => false,
    }
}

/// Ports `GlobalValue::isInterposable`. Upstream's `getParent() &&` has no
/// counterpart: a global here always has its module.
pub(crate) fn global_is_interposable<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    id: ValueSlot,
) -> bool {
    if global_linkage(module, id).is_some_and(linkage_is_interposable) {
        return true;
    }
    module.semantic_interposition() && !global_is_dso_local(module, id)
}

/// Ports `GlobalValue::isInterposableLinkage`.
fn linkage_is_interposable(linkage: Linkage) -> bool {
    matches!(
        linkage,
        Linkage::WeakAny | Linkage::LinkOnceAny | Linkage::Common | Linkage::ExternalWeak
    )
}

/// Ports `GlobalValue::isDSOLocal`: the bit `setDSOLocal` sets and clears, and
/// that `setLinkage` and `setVisibility` set whenever `isImplicitDSOLocal`
/// holds.
pub(crate) fn global_is_dso_local<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    id: ValueSlot,
) -> bool {
    match &module.context().value_data(id).kind {
        ValueKindData::GlobalVariable(data) => data.properties().dso_local,
        ValueKindData::Function(data) => data.is_dso_local(),
        ValueKindData::GlobalAlias(data) => data.properties().dso_local,
        ValueKindData::GlobalIfunc(data) => data.properties().dso_local,
        _ => false,
    }
}

fn linkage_is_weak_for_linker(linkage: Linkage) -> bool {
    matches!(
        linkage,
        Linkage::WeakAny
            | Linkage::WeakOdr
            | Linkage::LinkOnceAny
            | Linkage::LinkOnceOdr
            | Linkage::Common
            | Linkage::ExternalWeak
    )
}

fn global_has_external_weak_linkage<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    id: ValueSlot,
) -> bool {
    global_linkage(module, id).is_some_and(|linkage| linkage == Linkage::ExternalWeak)
}

fn global_linkage<B: ModuleBrand>(module: ModuleView<'_, B>, id: ValueSlot) -> Option<Linkage> {
    match &module.context().value_data(id).kind {
        ValueKindData::GlobalVariable(data) => Some(data.properties().linkage),
        ValueKindData::Function(data) => Some(data.linkage()),
        ValueKindData::GlobalAlias(data) => Some(data.properties().linkage),
        ValueKindData::GlobalIfunc(data) => Some(data.properties().linkage),
        _ => None,
    }
}

fn global_has_global_unnamed_addr<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    id: ValueSlot,
) -> bool {
    match &module.context().value_data(id).kind {
        ValueKindData::GlobalVariable(data) => {
            data.properties().unnamed_addr == UnnamedAddr::Global
        }
        ValueKindData::Function(data) => data.unnamed_addr() == UnnamedAddr::Global,
        ValueKindData::GlobalAlias(data) => data.properties().unnamed_addr == UnnamedAddr::Global,
        _ => false,
    }
}

fn global_is_alias<B: ModuleBrand>(module: ModuleView<'_, B>, id: ValueSlot) -> bool {
    matches!(
        &module.context().value_data(id).kind,
        ValueKindData::GlobalAlias(_)
    )
}

fn type_is_empty<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
    match ty.data() {
        TypeData::Array { elem, n } => *n == 0 || type_is_empty(Type::new(*elem, ty.module)),
        TypeData::Struct(data) => data.body.borrow().as_ref().is_some_and(|body| {
            body.elements
                .iter()
                .all(|elem| type_is_empty(Type::new(*elem, ty.module)))
        }),
        _ => false,
    }
}

/// Fold a `select` with constant condition/arms.
///
/// Errors with [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) if either arm belongs to a module
/// other than `condition`'s.
pub fn constant_fold_select_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    condition: Constant<'ctx, B, C>,
    true_value: Constant<'ctx, B, C>,
    false_value: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(condition.module.id())?;
    // Boundary: the caller's arms, admitted against `condition`'s module.
    let owner = condition.module.id();
    true_value.slot_in(owner)?;
    false_value.slot_in(owner)?;
    if pending_operand(condition)? || unresolved(true_value) || unresolved(false_value) {
        return Ok(None);
    }
    constant_fold_select_instruction_trusting_same_module(
        publication,
        condition,
        true_value,
        false_value,
    )
}

/// [`constant_fold_select_instruction`] for operands of one module.
pub(crate) fn constant_fold_select_instruction_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    condition: Constant<'ctx, B, C>,
    true_value: Constant<'ctx, B, C>,
    false_value: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if true_value.ty() != false_value.ty() {
        return Ok(None);
    }
    if Constant::is_null_value(condition) {
        return Ok(Some(false_value));
    }
    if condition.is_all_ones_value() {
        return Ok(Some(true_value));
    }

    if let Some(condition) = bool_constant_value(condition) {
        return Ok(Some(if condition { true_value } else { false_value }));
    }

    // `if (ConstantVector *CondV = dyn_cast<ConstantVector>(Cond))`: an `i1`
    // lane is no `ConstantDataSequential` element, so a fixed element list or
    // splat of them is a `ConstantVector` (a zero is answered above). The
    // lanes are read one at a time, as upstream's loop reads them, so a lane
    // that `break`s ends the walk there. A splat that stores one lane walks
    // at most `MAX_EXPANDED_LANES` (D40).
    if let Some((_, lanes, false)) = condition.ty().data().as_vector()
        && matches!(
            &condition.as_erased().data().kind,
            ValueKindData::Constant(ConstantData::Aggregate(_) | ConstantData::Splat { .. })
        )
        && may_walk_lanes(condition, u64::from(lanes.get()))
    {
        let Some((value_element_ty, value_lanes, value_scalable)) =
            true_value.ty().data().as_vector()
        else {
            return Ok(None);
        };
        if value_lanes != lanes || value_scalable {
            return Ok(None);
        }
        let Ok(lane_count) = usize::try_from(lanes.get()) else {
            return Ok(None);
        };
        let value_element_ty = Type::new(value_element_ty, true_value.module);
        let mut result = Vec::new();
        for lane in 0..lanes.get() {
            // `ConstantExpr::getExtractElement(V1, ConstantInt::get(Ty, i))`,
            // the same of `V2`, and `cast<Constant>(CondV->getOperand(i))`.
            let true_element = extract_lane(publication, true_value, lane, value_element_ty)?;
            let false_element = extract_lane(publication, false_value, lane, value_element_ty)?;
            let Some(condition) = condition.aggregate_element(lane) else {
                return Ok(None);
            };
            // Upstream (ConstantFold.cpp) `break`s out of the per-element loop
            // on a non-`ConstantInt` lane rather than bailing out of the whole
            // fold: the partially-built `Result` is then discarded (its length
            // no longer matches the lane count), and control falls through to
            // the whole-value poison/undef checks below. That lets e.g.
            // `select <2 x i1> <cond-exprs>, poison, %b` still fold to `%b`.
            let selected = if is_poison(condition) {
                poison_for(value_element_ty)
            } else if true_element == false_element {
                true_element
            } else if is_undef(condition) {
                if is_undef(true_element) {
                    true_element
                } else {
                    false_element
                }
            } else if let Some(condition) = bool_constant_value(condition) {
                if condition {
                    true_element
                } else {
                    false_element
                }
            } else {
                break;
            };
            result.push(selected);
        }
        if result.len() == lane_count {
            return constant_aggregate_from_elements(publication, true_value.ty(), result);
        }
    }

    if is_poison(condition) {
        return Ok(Some(poison_for(true_value.ty())));
    }
    if is_undef(condition) {
        return Ok(Some(if is_undef(true_value) {
            true_value
        } else {
            false_value
        }));
    }
    if true_value == false_value {
        return Ok(Some(true_value));
    }
    if is_poison(true_value) {
        return Ok(Some(false_value));
    }
    if is_poison(false_value) {
        return Ok(Some(true_value));
    }
    if is_undef(true_value) && is_not_poison_for_select(false_value) {
        return Ok(Some(false_value));
    }
    if is_undef(false_value) && is_not_poison_for_select(true_value) {
        return Ok(Some(true_value));
    }
    Ok(None)
}

/// Fold an `extractelement` with constant vector and index operands.
///
/// Errors with [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) if `index` belongs to a module other
/// than `vector`'s.
pub fn constant_fold_extract_element_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    vector: Constant<'ctx, B, C>,
    index: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(vector.module.id())?;
    // Boundary: the caller's index, admitted against `vector`'s module.
    index.slot_in(vector.module.id())?;
    if pending_operand(vector)? || unresolved(index) {
        return Ok(None);
    }
    constant_fold_extract_element_instruction_trusting_same_module(publication, vector, index)
}

/// [`constant_fold_extract_element_instruction`] for operands of one module.
pub(crate) fn constant_fold_extract_element_instruction_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    vector: Constant<'ctx, B, C>,
    index: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some((element_ty, lanes, scalable)) = vector.ty().data().as_vector() else {
        return Ok(None);
    };
    let element_ty = Type::new(element_ty, vector.module);
    if is_poison(vector) || is_undef_or_poison(index) {
        return Ok(Some(poison_for(element_ty)));
    }
    if is_undef(vector) {
        return Ok(Some(element_ty.undef().as_constant()));
    }
    let Ok(index_constant) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(index) else {
        return Ok(None);
    };
    let index_ap = index_constant.ap_int();
    // `if (auto *ValFVTy = dyn_cast<FixedVectorType>(Val->getType()))
    //   if (CIdx->uge(ValFVTy->getNumElements())) return PoisonValue::get(…);`
    if !scalable {
        let limit = u64::from(lanes.get());
        if index_ap.limited_value(limit) == limit {
            return Ok(Some(poison_for(element_ty)));
        }
    }

    if let ValueKindData::Constant(ConstantData::Expr(expr)) = &vector.as_erased().data().kind {
        match expr.opcode {
            ConstantExprOpcode::GetElementPtr => {
                let module = vector.module;
                let Some(source_ty) = expr.source_ty.map(|id| Type::new(id, module)) else {
                    return Ok(None);
                };
                let mut operands = Vec::with_capacity(expr.operands.len());
                for operand in expr.operands.iter().copied() {
                    let Some(operand) = constant_from_id(module, operand) else {
                        return Ok(None);
                    };
                    let operand = if operand.ty().data().as_vector().is_some() {
                        let Some(scalar) =
                            constant_fold_extract_element_instruction_trusting_same_module(
                                publication,
                                operand,
                                index_constant.as_constant(),
                            )?
                        else {
                            return Ok(None);
                        };
                        scalar
                    } else {
                        operand
                    };
                    operands.push(operand.as_erased());
                }
                return module
                    .expressions(publication)
                    .create_with_options(
                        element_ty,
                        ConstantExprOpcode::GetElementPtr,
                        operands,
                        [],
                        [],
                        ConstantExprOptions::new()
                            .source_ty(source_ty)
                            .flags(expr.flags.clone()),
                    )
                    .map(Some);
            }
            ConstantExprOpcode::InsertElement => {
                let [base, inserted, insert_index] = expr.operands.as_ref() else {
                    return Ok(None);
                };
                let module = vector.module;
                let Some(insert_index) = constant_from_id(module, *insert_index) else {
                    return Ok(None);
                };
                let Ok(insert_index) =
                    ConstantIntValue::<IntDyn, B, C>::try_from_admitted(insert_index)
                else {
                    return Ok(None);
                };
                let Some(inserted) = constant_from_id(module, *inserted) else {
                    return Ok(None);
                };
                if constant_int_same_unsigned_value(insert_index, index_constant) {
                    return Ok(Some(inserted));
                }
                let Some(base) = constant_from_id(module, *base) else {
                    return Ok(None);
                };
                return base
                    .module
                    .expressions(publication)
                    .create(
                        element_ty,
                        ConstantExprOpcode::ExtractElement,
                        [base.as_erased(), index_constant.as_erased()],
                        [],
                        [],
                        ConstantExprFlags::none(),
                    )
                    .map(Some);
            }
            _ => {}
        }
    }

    // `if (Constant *C = Val->getAggregateElement(CIdx)) return C;`, through
    // `getAggregateElement(Constant *)`: an index wider than 64 bits answers
    // `nullptr`, and the rest reaches `getAggregateElement(unsigned)` through
    // the implicit `uint64_t` to `unsigned` conversion, its low 32 bits. One
    // lane is read, so the cost does not depend on the lane count.
    if let Some(raw_index) = index_ap.try_zext_u64() {
        let Ok(index) = u32::try_from(raw_index & u64::from(u32::MAX)) else {
            unreachable!("invariant: a value masked to its low 32 bits fits u32")
        };
        if let Some(element) = vector.aggregate_element(index) {
            return Ok(Some(element));
        }
    }
    // `if (CIdx->getValue().ult(ValVTy->getElementCount().getKnownMinValue()))
    //   if (Constant *SplatVal = Val->getSplatValue()) return SplatVal;`
    // `getLimitedValue(N) < N` is `ult(N)`, at any width.
    let min_lanes = u64::from(lanes.get());
    if index_ap.limited_value(min_lanes) < min_lanes
        && let Some(splat) = vector.splat_value(false)
    {
        return Ok(Some(splat));
    }
    Ok(None)
}

/// Fold an `insertelement` with constant operands.
///
/// Errors with [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) if `value` or `index` belongs to a
/// module other than `vector`'s.
pub fn constant_fold_insert_element_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    vector: Constant<'ctx, B, C>,
    value: Constant<'ctx, B, C>,
    index: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(vector.module.id())?;
    // Boundary: the caller's element and index, admitted against `vector`'s
    // module.
    let owner = vector.module.id();
    value.slot_in(owner)?;
    index.slot_in(owner)?;
    if pending_operand(vector)? || unresolved(value) || unresolved(index) {
        return Ok(None);
    }
    constant_fold_insert_element_instruction_trusting_same_module(publication, vector, value, index)
}

/// [`constant_fold_insert_element_instruction`] for operands of one module.
pub(crate) fn constant_fold_insert_element_instruction_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    vector: Constant<'ctx, B, C>,
    value: Constant<'ctx, B, C>,
    index: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some((element_ty, lanes, scalable)) = vector.ty().data().as_vector() else {
        return Ok(None);
    };
    if value.ty().slot_trusting_same_module() != element_ty {
        return Ok(None);
    }
    if is_undef_or_poison(index) {
        return Ok(Some(poison_for(vector.ty())));
    }
    if Constant::is_null_value(vector) && Constant::is_null_value(value) {
        return Ok(Some(vector));
    }
    if scalable {
        return Ok(None);
    }
    let Ok(index) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(index) else {
        return Ok(None);
    };
    let raw_index = index.ap_int().limited_value(u64::from(lanes.get()));
    if raw_index == u64::from(lanes.get()) {
        return Ok(Some(poison_for(vector.ty())));
    }
    let Ok(index) = usize::try_from(raw_index) else {
        return Ok(None);
    };
    let element_ty = Type::new(element_ty, vector.module);
    // An insertion changes one lane, so its answer is never uniform.
    let Some(walk) = lane_walk(&[vector], lanes, false) else {
        return Ok(None);
    };
    let Some(mut elements) =
        fixed_vector_elements_for_rebuild(publication, vector, walk, element_ty)?
    else {
        return Ok(None);
    };
    let Some(slot) = elements.get_mut(index) else {
        return Ok(None);
    };
    *slot = value;
    constant_aggregate_from_elements(publication, vector.ty(), elements)
}

/// Fold a `shufflevector` with constant operands.
///
/// Errors with [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) if `rhs` belongs to a module other
/// than `lhs`'s.
pub fn constant_fold_shuffle_vector_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
    mask: &[ShuffleMaskElem],
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(lhs.module.id())?;
    // Boundary: the caller's operands, admitted against `lhs`'s module.
    rhs.slot_in(lhs.module.id())?;
    if pending_operand(lhs)? || unresolved(rhs) {
        return Ok(None);
    }
    constant_fold_shuffle_vector_instruction_trusting_same_module(publication, lhs, rhs, mask)
}

/// [`constant_fold_shuffle_vector_instruction`] for operands of one module.
pub(crate) fn constant_fold_shuffle_vector_instruction_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
    mask: &[ShuffleMaskElem],
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    // Upstream builds the result as `VectorType::get(EltTy, MaskEltCount)`,
    // which asserts a non-zero count. No `shufflevector` has an empty mask
    // (its mask is a vector constant), and llvmkit has no zero-lane result
    // type to build, so an empty mask folds to nothing, as a mask too long
    // for `u32` already does.
    let Some(mask_lanes) = u32::try_from(mask.len()).ok().and_then(NonZeroU32::new) else {
        return Ok(None);
    };
    fold_shuffle_vector(publication, lhs, rhs, ShuffleMask::Lanes(mask), mask_lanes)
}

/// `ConstantFoldShuffleVectorInstruction` for a `shufflevector` whose mask is
/// the constant `mask`, as a constant expression keeps it: a mask whose every
/// lane is one element (`undef` or `poison`, a zero, or a fixed splat of one
/// index) is folded from that element, and any other is decoded lane by lane
/// ([`shufflevector_mask_from_constant`]), as an element list stores its
/// lanes anyway. So a uniform mask of 4294967295 lanes, a few bytes as
/// `splat (i32 1)`, costs nothing per lane (`docs/divergences.md` D40).
pub(crate) fn constant_fold_shuffle_vector_with_mask_constant<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
    mask: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some((_, mask_lanes, _)) = mask.ty().data().as_vector() else {
        return Ok(None);
    };
    let uniform = if is_undef_or_poison(mask) {
        Some(Some(ShuffleMaskElem::Poison))
    } else if Constant::is_null_value(mask) {
        Some(Some(ShuffleMaskElem::Lane(0)))
    } else if let ValueKindData::Constant(ConstantData::Splat { .. }) =
        &mask.as_erased().data().kind
    {
        Some(mask.splat_value(false).and_then(decode_mask_lane))
    } else {
        None
    };
    match uniform {
        Some(Some(lane)) => fold_shuffle_vector(
            publication,
            lhs,
            rhs,
            ShuffleMask::Uniform(lane),
            mask_lanes,
        ),
        // A lane `getShuffleMask` cannot read, as the list decode refuses it.
        Some(None) => Ok(None),
        None => {
            let Some(mask) = decode_resolved_mask(mask) else {
                return Ok(None);
            };
            constant_fold_shuffle_vector_instruction_trusting_same_module(
                publication,
                lhs,
                rhs,
                &mask,
            )
        }
    }
}

/// A `shufflevector` mask for [`fold_shuffle_vector`]: its lanes, or the one
/// element every lane is.
#[derive(Clone, Copy)]
enum ShuffleMask<'m> {
    Lanes(&'m [ShuffleMaskElem]),
    Uniform(ShuffleMaskElem),
}

impl ShuffleMask<'_> {
    /// `all_of(Mask, [](int Elt) { return Elt == Wanted; })`.
    fn all(self, wanted: ShuffleMaskElem) -> bool {
        match self {
            Self::Lanes(lanes) => lanes.iter().all(|lane| *lane == wanted),
            Self::Uniform(lane) => lane == wanted,
        }
    }
}

/// Ports `ConstantFoldShuffleVectorInstruction` (`ConstantFold.cpp`) over a
/// mask of `mask_lanes` lanes. A uniform mask runs the same arms; its per-lane
/// loop would read one source lane for every mask lane, so that lane is read
/// once and the repeated list `ConstantVector::get` would build is its splat.
fn fold_shuffle_vector<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
    mask: ShuffleMask<'_>,
    mask_lanes: NonZeroU32,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some((element_ty, lanes, scalable)) = lhs.ty().data().as_vector() else {
        return Ok(None);
    };
    if rhs.ty() != lhs.ty() {
        return Ok(None);
    }
    let module = lhs.as_erased().module;
    let element_ty = Type::new(element_ty, module);
    let result_ty =
        vector_type_with_scalability(module, element_ty, mask_lanes, scalable).as_type();
    // `if (all_of(Mask, [](int Elt) { return Elt == PoisonMaskElem; }))
    //   return PoisonValue::get(VectorType::get(EltTy, MaskEltCount));`
    if mask.all(ShuffleMaskElem::Poison) {
        return Ok(Some(poison_for(result_ty)));
    }
    // `if (all_of(Mask, [](int Elt) { return Elt == 0; }))`: the splat of
    // lane 0, unless a scalable splat would fold back into a `shufflevector`.
    if mask.all(ShuffleMaskElem::Lane(0)) {
        let index = module.i32_type().const_zero().as_constant();
        if let Some(element) =
            constant_fold_extract_element_instruction_trusting_same_module(publication, lhs, index)?
            && (!scalable || Constant::is_null_value(element) || is_undef_or_poison(element))
        {
            return vector_splat_constant(publication, result_ty, element);
        }
    }
    // `if (isa<ScalableVectorType>(V1VTy)) return nullptr;`
    if scalable {
        return Ok(None);
    }
    // `for (unsigned i = 0; i != MaskNumElts; ++i)`: each mask lane reads one
    // source lane, through `ConstantExpr::getExtractElement` — `undef` for a
    // `-1` lane or one past both sources — so the walk costs the mask's
    // stored length, and never a source operand's lane count.
    let source_lane = |lane: ShuffleMaskElem| {
        let ShuffleMaskElem::Lane(index) = lane else {
            return Ok(element_ty.undef().as_constant());
        };
        if index < lanes.get() {
            extract_lane(publication, lhs, index, element_ty)
        } else if index - lanes.get() < lanes.get() {
            extract_lane(publication, rhs, index - lanes.get(), element_ty)
        } else {
            Ok(element_ty.undef().as_constant())
        }
    };
    match mask {
        ShuffleMask::Lanes(mask) => {
            let mut result = Vec::with_capacity(mask.len());
            for &lane in mask {
                result.push(source_lane(lane)?);
            }
            constant_aggregate_from_elements(publication, result_ty, result)
        }
        ShuffleMask::Uniform(lane) => {
            vector_splat_constant(publication, result_ty, source_lane(lane)?)
        }
    }
}

/// One mask lane as `ShuffleVectorInst::getShuffleMask` reads it: `undef` or
/// `poison` is `PoisonMaskElem`, and a `ConstantInt` its zero-extended value,
/// which llvmkit keeps as a `u32` lane and refuses (`None`) past that.
fn decode_mask_lane<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lane: Constant<'ctx, B, C>,
) -> Option<ShuffleMaskElem> {
    if is_undef_or_poison(lane) {
        return Some(ShuffleMaskElem::Poison);
    }
    let int = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(lane).ok()?;
    u32::try_from(int.ap_int().try_zext_u64()?)
        .ok()
        .map(ShuffleMaskElem::Lane)
}

/// Decode the vector constant operand spelling used by constant-expression
/// `shufflevector` into the instruction-style mask list.
///
/// Mirrors `ConstantFoldShuffleVectorInstruction`: `undef` mask elements become
/// poison mask lanes, while integer elements select from the concatenated
/// `lhs` / `rhs` lane space. An unresolved or retired mask, or one from an
/// interrupted module, cannot be decoded.
pub fn shufflevector_mask_from_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    mask: Constant<'ctx, B, C>,
) -> Option<Vec<ShuffleMaskElem>> {
    mask.module.module().require_coherent().ok()?;
    if unresolved(mask) {
        return None;
    }
    decode_resolved_mask(mask)
}

/// Admission of the mask covers all its lanes. Constant expression folding
/// already established this when resolving the expression's operands.
fn decode_resolved_mask<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    mask: Constant<'ctx, B, C>,
) -> Option<Vec<ShuffleMaskElem>> {
    let (_, lanes, scalable) = mask.ty().data().as_vector()?;
    let lane_count = usize::try_from(lanes.get()).ok()?;
    if is_undef_or_poison(mask) {
        return Some(vec![ShuffleMaskElem::Poison; lane_count]);
    }
    if Constant::is_null_value(mask) {
        return Some(vec![ShuffleMaskElem::Lane(0); lane_count]);
    }
    if scalable {
        return None;
    }
    // A splat mask is one lane, decoded once and repeated, as the zero mask
    // above is; it is read off the storage, since an element list is never a
    // splat. The instruction stores one entry per lane either way
    // (`ShuffleVectorInst::ShuffleMask` upstream).
    if let ValueKindData::Constant(ConstantData::Splat { .. }) = &mask.as_erased().data().kind
        && let Some(element) = mask.aggregate_element(0)
    {
        return Some(vec![decode_mask_lane(element)?; lane_count]);
    }
    let elements = aggregate_elements(mask)?;
    if elements.len() != lane_count {
        return None;
    }
    elements.into_iter().map(decode_mask_lane).collect()
}

/// Fold an `extractvalue` with a constant aggregate operand: the element at
/// `indices`, or `None` where it cannot be read out of the constant. Ports
/// `ConstantFoldExtractValueInstruction` (`lib/IR/ConstantFold.cpp`), which
/// answers a `Constant *` (null for no fold) and cannot fail.
///
/// It reads one element per index, through `getAggregateElement`
/// ([`Constant::aggregate_element`]), and walks nothing, so an element of a
/// long zero or `undef` is answered without building the others. An
/// interrupted owner, pending operand or retired identity yields [`None`].
pub fn constant_fold_extract_value_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    aggregate: Constant<'ctx, B, C>,
    indices: &[u32],
) -> Option<Constant<'ctx, B, C>> {
    aggregate.module.module().require_coherent().ok()?;
    if unresolved(aggregate) {
        return None;
    }
    fold_resolved_extract_value(aggregate, indices)
}

/// Instruction folds have already admitted the owner and every constant
/// operand, including nested aggregate elements.
pub(super) fn fold_resolved_extract_value<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    aggregate: Constant<'ctx, B, C>,
    indices: &[u32],
) -> Option<Constant<'ctx, B, C>> {
    indices.iter().try_fold(aggregate, |value, &index| {
        value.resolved_aggregate_element(index)
    })
}

/// Fold an `insertvalue` with constant operands.
///
/// Errors with [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) if `value` belongs to a module
/// other than `aggregate`'s.
pub fn constant_fold_insert_value_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    aggregate: Constant<'ctx, B, C>,
    value: Constant<'ctx, B, C>,
    indices: &[u32],
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(aggregate.module.id())?;
    // Boundary: the caller's inserted value, admitted against `aggregate`'s
    // module.
    value.slot_in(aggregate.module.id())?;
    if pending_operand(aggregate)? || unresolved(value) {
        return Ok(None);
    }
    constant_fold_insert_value_instruction_trusting_same_module(
        publication,
        aggregate,
        value,
        indices,
    )
}

/// [`constant_fold_insert_value_instruction`] for operands of one module.
pub(crate) fn constant_fold_insert_value_instruction_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    aggregate: Constant<'ctx, B, C>,
    value: Constant<'ctx, B, C>,
    indices: &[u32],
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if indices.is_empty() {
        return Ok(Some(value));
    }
    let Some(elements) = aggregate_elements_for_rebuild(aggregate) else {
        return Ok(None);
    };
    let Ok(index) = usize::try_from(indices[0]) else {
        return Ok(None);
    };
    let Some(current) = elements.get(index).copied() else {
        return Ok(None);
    };
    let Some(updated) = constant_fold_insert_value_instruction_trusting_same_module(
        publication,
        current,
        value,
        &indices[1..],
    )?
    else {
        return Ok(None);
    };
    let mut elements = elements;
    elements[index] = updated;
    constant_aggregate_from_elements(publication, aggregate.ty(), elements)
}

/// Fold a `getelementptr` with constant operands.
///
/// Errors with [`IrError::ForeignType`](crate::IrError::ForeignType) if `source_ty`, or
/// [`IrError::ForeignValueId`](crate::IrError::ForeignValueId) if an index, belongs to a module other than
/// `pointer`'s.
pub fn constant_fold_get_element_ptr<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    key: &mut LayoutToken<'ctx, B>,
    source_ty: Type<'ctx, B, C>,
    pointer: Constant<'ctx, B, C>,
    indices: &[Constant<'ctx, B, C>],
    in_range: Option<&ConstantExprInRange>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let publication = key.admit_fold(pointer.module.id())?;
    // Boundary: the caller's source type and indices, admitted against
    // `pointer`'s module.
    let owner = pointer.module.id();
    source_ty.slot_in(owner)?;
    for index in indices {
        index.slot_in(owner)?;
    }
    if pending_operand(pointer)? || indices.iter().copied().any(unresolved) {
        return Ok(None);
    }
    // `source_ty` is upstream's `PointeeTy`: `ConstantFoldGetElementPtr` takes
    // it and reads it in none of its folds (`ConstantFold.cpp`), so it is
    // admitted above and kept for the signature, not forwarded.
    constant_fold_get_element_ptr_trusting_same_module(publication, pointer, indices, in_range)
}

/// [`constant_fold_get_element_ptr`] for operands of one module.
pub(crate) fn constant_fold_get_element_ptr_trusting_same_module<
    'ctx,
    B: ModuleBrand + 'ctx,
    C: Capability,
>(
    publication: ConstantPublication<'_>,
    pointer: Constant<'ctx, B, C>,
    indices: &[Constant<'ctx, B, C>],
    in_range: Option<&ConstantExprInRange>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    // A GEP whose result type cannot be formed does not fold. The refusal is
    // a `GepConstantError` and nothing else, so every refusal declines.
    Ok(
        match fold_get_element_ptr(publication, pointer, indices, in_range)? {
            GepFold::Folded(folded) => Some(folded),
            GepFold::Unfolded { .. } | GepFold::NoResultType(_) => None,
        },
    )
}

/// What `ConstantFoldGetElementPtr` found for a constant `getelementptr`.
pub(crate) enum GepFold<'ctx, B: ModuleBrand, C: Capability> {
    /// The GEP folds to this constant.
    Folded(Constant<'ctx, B, C>),
    /// The GEP does not fold; an expression of it has this result type.
    Unfolded {
        /// The [`gep_result_type`] of the operands.
        result_ty: Type<'ctx, B, C>,
    },
    /// The operands form no result type.
    NoResultType(GepConstantError),
}

/// `ConstantFoldGetElementPtr`: the one copy of its folds, telling a caller
/// that builds the expression when nothing folds the result type it computed.
pub(crate) fn fold_get_element_ptr<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    pointer: Constant<'ctx, B, C>,
    indices: &[Constant<'ctx, B, C>],
    in_range: Option<&ConstantExprInRange>,
) -> IrResult<GepFold<'ctx, B, C>> {
    if indices.is_empty() {
        return Ok(GepFold::Folded(pointer));
    }
    let result_ty = match gep_result_type(pointer.ty(), indices) {
        Ok(result_ty) => result_ty,
        Err(error) => return Ok(GepFold::NoResultType(error)),
    };

    if is_poison(pointer) {
        return Ok(GepFold::Folded(poison_for(result_ty)));
    }
    if is_undef(pointer) {
        return Ok(GepFold::Folded(result_ty.undef().as_constant()));
    }

    let is_noop = in_range.is_none()
        && indices
            .iter()
            .copied()
            .all(|index| Constant::is_null_value(index) || is_undef_or_poison(index));
    if is_noop {
        if result_ty.data().as_vector().is_some() && pointer.ty().data().as_vector().is_none() {
            return Ok(
                match vector_splat_constant(publication, result_ty, pointer)? {
                    Some(splat) => GepFold::Folded(splat),
                    None => GepFold::Unfolded { result_ty },
                },
            );
        }
        return Ok(GepFold::Folded(pointer));
    }

    Ok(GepFold::Unfolded { result_ty })
}

/// The result type of a constant-expression `getelementptr`, i.e.
/// `ConstantExpr::getGetElementPtr`'s `ReqTy` — `getGEPReturnType` plus the
/// lane agreement that routine's caller asserts
/// (`"getelementptr index type missmatch"`, `Constants.cpp`). llvmkit ports
/// no crash: a base that is no pointer, or operands that disagree on their
/// lane count, form no result type and are refused with the
/// [`GepConstantError`] naming which, which is hardening rather than
/// divergence — the input is IR the Verifier rejects either way.
pub(crate) fn gep_result_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    pointer_ty: Type<'ctx, B, C>,
    indices: &[Constant<'ctx, B, C>],
) -> Result<Type<'ctx, B, C>, GepConstantError> {
    let Some(addr_space) = pointer_address_space(pointer_ty) else {
        return Err(GepConstantError::OperandTypes);
    };
    let scalar_ptr_ty = pointer_ty.module.ptr_type(addr_space).as_type();
    let lanes = gep_lane_count(
        pointer_ty.data().element_count(),
        indices
            .iter()
            .map(|index| index.ty().data().element_count()),
    )?;
    Ok(match lanes {
        None => scalar_ptr_ty,
        Some(count) => vector_type_with_scalability(
            pointer_ty.module,
            scalar_ptr_ty,
            count.min,
            count.scalable,
        )
        .as_type(),
    })
}

fn pointer_address_space<B: ModuleBrand, C: Capability>(
    ty: Type<'_, B, C>,
) -> Option<crate::AddressSpace> {
    match ty.data() {
        TypeData::Pointer { addr_space } => Some(*addr_space),
        TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => {
            pointer_address_space(Type::new(*elem, ty.module))
        }
        _ => None,
    }
}

/// The vector constant every lane of which is `scalar`:
/// `ConstantVector::getSplat(ElementCount, V)` at `ty`'s count, which stores
/// the one element whatever the lane count ([`VectorType::const_splat`]).
fn vector_splat_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    ty: Type<'ctx, B, C>,
    scalar: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Ok(vector_ty) = VectorType::<ElemDyn, LenDyn, _, C>::try_from(ty) else {
        return Ok(None);
    };
    if vector_ty.element() != scalar.ty() {
        return Ok(None);
    }
    vector_ty
        .fold_splat(publication, scalar)
        .map(|aggregate| Some(aggregate.as_constant()))
}

fn fold_undef_int_binary<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Option<Constant<'ctx, B, C>> {
    let lhs_undef = is_undef(lhs);
    let rhs_undef = is_undef(rhs);
    if !lhs_undef && !rhs_undef {
        return None;
    }
    if !is_scalar_int_or_scalable_int_vector_type(lhs.ty()) {
        return None;
    }
    let zero_constant = lhs.ty().null_value()?;
    let all_ones_constant = all_ones_constant_for_type(publication, lhs.ty())?;
    let undef = || lhs.ty().undef().as_constant();
    let zero = || zero_constant;
    let all_ones = || all_ones_constant;
    let poison = || poison_for(lhs.ty());

    let folded = match opcode {
        BinaryOpcode::Xor if lhs_undef && rhs_undef => zero(),
        BinaryOpcode::Add | BinaryOpcode::Sub | BinaryOpcode::Xor => undef(),
        BinaryOpcode::And if lhs_undef && rhs_undef => undef(),
        BinaryOpcode::And => zero(),
        BinaryOpcode::Mul if lhs_undef && rhs_undef => undef(),
        BinaryOpcode::Mul => {
            let known = if lhs_undef { rhs } else { lhs };
            if constant_has_low_bit_set(known) {
                undef()
            } else {
                zero()
            }
        }
        BinaryOpcode::Udiv | BinaryOpcode::Sdiv | BinaryOpcode::Urem | BinaryOpcode::Srem
            if rhs_undef || is_zero_int_constant(rhs) =>
        {
            poison()
        }
        BinaryOpcode::Udiv | BinaryOpcode::Sdiv | BinaryOpcode::Urem | BinaryOpcode::Srem => zero(),
        BinaryOpcode::Or if lhs_undef && rhs_undef => undef(),
        BinaryOpcode::Or => all_ones(),
        BinaryOpcode::Lshr | BinaryOpcode::Ashr | BinaryOpcode::Shl if rhs_undef => poison(),
        BinaryOpcode::Lshr | BinaryOpcode::Ashr | BinaryOpcode::Shl => zero(),
        BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem => return None,
    };
    Some(folded)
}

fn is_scalar_int_or_scalable_int_vector_type<B: ModuleBrand, C: Capability>(
    ty: Type<'_, B, C>,
) -> bool {
    if IntType::<IntDyn, B, C>::try_from(ty).is_ok() {
        return true;
    }
    let TypeData::ScalableVector { elem, .. } = ty.data() else {
        return false;
    };
    IntType::<IntDyn, B, C>::try_from(Type::new(*elem, ty.module)).is_ok()
}

fn is_i1_or_i1_vector_type<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> bool {
    match ty.data() {
        TypeData::Integer { bits } => *bits == 1,
        TypeData::FixedVector { elem, .. } | TypeData::ScalableVector { elem, .. } => {
            matches!(
                Type::new(*elem, ty.module).data(),
                TypeData::Integer { bits } if *bits == 1
            )
        }
        _ => false,
    }
}

fn constant_not<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    value: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some(all_ones) = all_ones_constant_for_type(publication, value.ty()) else {
        return Ok(None);
    };
    build_binary_constant_or_expr(publication, BinaryOpcode::Xor, value, all_ones)
}

fn constant_has_low_bit_set<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    // `match(C, m_APInt(CV)) && (*CV)[0]`: a `ConstantInt`, or a vector whose
    // `getSplatValue(/*AllowPoison=*/false)` is one.
    let splat = if constant.ty().is_vector() {
        constant.splat_value(false)
    } else {
        Some(constant)
    };
    splat
        .and_then(|splat| ConstantIntValue::<IntDyn, B, C>::try_from_admitted(splat).ok())
        .is_some_and(|value| value.ap_int().bit(0))
}

fn fold_i1_binary<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if !matches!(lhs.ty().data(), TypeData::Integer { bits: 1 }) {
        return Ok(None);
    }
    match opcode {
        BinaryOpcode::Add | BinaryOpcode::Sub => {
            build_binary_constant_or_expr(publication, BinaryOpcode::Xor, lhs, rhs)
        }
        BinaryOpcode::Shl
        | BinaryOpcode::Lshr
        | BinaryOpcode::Ashr
        | BinaryOpcode::Udiv
        | BinaryOpcode::Sdiv => Ok(Some(lhs)),
        BinaryOpcode::Urem | BinaryOpcode::Srem => Ok(lhs.ty().null_value()),
        BinaryOpcode::Mul
        | BinaryOpcode::And
        | BinaryOpcode::Or
        | BinaryOpcode::Xor
        | BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem => Ok(None),
    }
}

fn fold_global_pointer_and_mask<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Option<Constant<'ctx, B, C>> {
    if !matches!(opcode, BinaryOpcode::And) {
        return None;
    }
    let (pointer, mask) = if let Ok(mask) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(rhs)
        && ptr_to_int_global_operand(lhs).is_some()
    {
        (lhs, mask)
    } else if let Ok(mask) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(lhs)
        && ptr_to_int_global_operand(rhs).is_some()
    {
        (rhs, mask)
    } else {
        return None;
    };
    let global_id = ptr_to_int_global_operand(pointer)?;
    let align = global_pointer_alignment(pointer.as_erased().module(), global_id)?;
    if align.value() <= 1 {
        return None;
    }
    let dst_width = mask.bit_width();
    let src_width = dst_width.min(align.value().trailing_zeros());
    let bits_not_set = ApInt::low_bits_set(dst_width, src_width);
    if mask
        .ap_int()
        .bitand(&bits_not_set)
        .eq_ap_int(&mask.ap_int())
    {
        return Some(mask.ty().const_zero().as_constant());
    }
    None
}

fn ptr_to_int_global_operand<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> Option<ValueSlot> {
    let ValueKindData::Constant(ConstantData::Expr(expr)) = &constant.as_erased().data().kind
    else {
        return None;
    };
    if !matches!(
        expr.opcode,
        ConstantExprOpcode::PtrToInt | ConstantExprOpcode::PtrToAddr
    ) {
        return None;
    }
    let [operand] = expr.operands.as_ref() else {
        return None;
    };
    let module = constant.as_erased().module();
    global_value_ref_from_id(module, *operand)
}

fn global_pointer_alignment<B: ModuleBrand>(
    module: ModuleView<'_, B>,
    global_id: ValueSlot,
) -> Option<Align> {
    match &module.context().value_data(global_id).kind {
        ValueKindData::Function(data) => {
            let explicit = data.align().align().unwrap_or(Align::ONE);
            let dl = module.data_layout();
            if let Some(function_ptr_align) = dl.function_ptr_align() {
                return Some(match dl.function_ptr_align_type() {
                    FunctionPtrAlignType::Independent => function_ptr_align,
                    FunctionPtrAlignType::MultipleOfFunctionAlign => {
                        function_ptr_align.max(explicit)
                    }
                });
            }
            Align::new(4).ok()
        }
        ValueKindData::GlobalVariable(data) => {
            if let Some(explicit) = data.align().align() {
                return Some(explicit);
            }
            // Upstream's `if (!ObjectType->isSized()) return Align(1)`, kept as
            // the proof the size queries below take.
            let Some(value_ty) = erase_sized(Type::new(data.value_type, module)) else {
                return Some(Align::ONE);
            };
            let dl = module.data_layout();
            let linkage = data.properties().linkage;
            let has_initializer = data.initializer().is_some();
            if has_initializer
                && linkage != Linkage::AvailableExternally
                && !linkage_is_weak_for_linker(linkage)
            {
                let mut alignment = dl.pref_type_align(value_ty);
                let large_alignment = Align::new(16).ok()?;
                // `getTypeSizeInBits(ElemType) > 128` is the implicit `TypeSize`
                // conversion upstream, which is fatal on a scalable global (an
                // invalid one, but it parses). No alignment is claimed for it.
                if alignment < large_alignment
                    && dl.type_size_in_bits(value_ty).fixed_value()? > 128
                {
                    alignment = large_alignment;
                }
                Some(alignment)
            } else {
                Some(dl.abi_type_align(value_ty))
            }
        }
        _ => None,
    }
}
fn fold_int_binary<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Option<Constant<'ctx, B, C>> {
    let lhs = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(lhs).ok()?;
    let rhs = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(rhs).ok()?;
    let lhs_ap = lhs.ap_int();
    let rhs_ap = rhs.ap_int();
    let result = match opcode {
        BinaryOpcode::Add => Some(lhs_ap.wrapping_add(&rhs_ap)),
        BinaryOpcode::Sub => Some(lhs_ap.wrapping_sub(&rhs_ap)),
        BinaryOpcode::Mul => Some(lhs_ap.wrapping_mul(&rhs_ap)),
        BinaryOpcode::And => Some(lhs_ap.bitand(&rhs_ap)),
        BinaryOpcode::Or => Some(lhs_ap.bitor(&rhs_ap)),
        BinaryOpcode::Xor => Some(lhs_ap.bitxor(&rhs_ap)),
        BinaryOpcode::Shl => {
            fold_shift(&lhs_ap, &rhs_ap, |value, amount| value.checked_shl(amount))
        }
        BinaryOpcode::Lshr => {
            fold_shift(&lhs_ap, &rhs_ap, |value, amount| value.checked_lshr(amount))
        }
        BinaryOpcode::Ashr => {
            fold_shift(&lhs_ap, &rhs_ap, |value, amount| value.checked_ashr(amount))
        }
        BinaryOpcode::Udiv => lhs_ap.checked_udiv(&rhs_ap),
        BinaryOpcode::Sdiv => lhs_ap.checked_sdiv(&rhs_ap),
        BinaryOpcode::Urem => lhs_ap.checked_urem(&rhs_ap),
        BinaryOpcode::Srem => lhs_ap.checked_srem(&rhs_ap),
        BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem => return None,
    };

    let Some(result) = result else {
        return Some(poison_for(lhs.ty().as_type()));
    };
    Some(lhs.ty().const_ap_int_admitted(&result).as_constant())
}

fn fold_shift<F>(lhs: &ApInt, rhs: &ApInt, f: F) -> Option<ApInt>
where
    F: FnOnce(&ApInt, u32) -> Option<ApInt>,
{
    let amount = rhs.try_zext_u64()?;
    let amount = u32::try_from(amount).ok()?;
    f(lhs, amount)
}

fn fold_float_binary<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Ok(lhs) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(lhs) else {
        return Ok(None);
    };
    let Ok(rhs) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(rhs) else {
        return Ok(None);
    };
    let lhs_ap = lhs.ap_float();
    let rhs_ap = rhs.ap_float();
    if lhs_ap.semantics() != rhs_ap.semantics() {
        return Ok(None);
    }

    let (result, _) = match opcode {
        BinaryOpcode::Fadd => lhs_ap.add(&rhs_ap, RoundingMode::NearestTiesToEven),
        BinaryOpcode::Fsub => lhs_ap.subtract(&rhs_ap, RoundingMode::NearestTiesToEven),
        BinaryOpcode::Fmul => lhs_ap.multiply(&rhs_ap, RoundingMode::NearestTiesToEven),
        BinaryOpcode::Fdiv => lhs_ap.divide(&rhs_ap, RoundingMode::NearestTiesToEven),
        BinaryOpcode::Frem => lhs_ap.modulo(&rhs_ap),
        BinaryOpcode::Add
        | BinaryOpcode::Sub
        | BinaryOpcode::Mul
        | BinaryOpcode::Udiv
        | BinaryOpcode::Sdiv
        | BinaryOpcode::Urem
        | BinaryOpcode::Srem
        | BinaryOpcode::Shl
        | BinaryOpcode::Lshr
        | BinaryOpcode::Ashr
        | BinaryOpcode::And
        | BinaryOpcode::Or
        | BinaryOpcode::Xor => return Ok(None),
    };
    Ok(Some(lhs.ty().const_ap_float(&result)?.as_constant()))
}

fn fold_same_lane_vector_cast<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: CastOpcode,
    operand: Constant<'ctx, B, C>,
    dest_ty: Type<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let Some((src_element_ty, lanes, src_scalable)) = operand.ty().data().as_vector() else {
        return Ok(None);
    };
    let Some((dest_element_ty, dest_lanes, dest_scalable)) = dest_ty.data().as_vector() else {
        return Ok(None);
    };
    if lanes != dest_lanes || src_scalable != dest_scalable {
        return Ok(None);
    }
    let src_element_ty = Type::new(src_element_ty, operand.module);
    let dest_element_ty = Type::new(dest_element_ty, operand.module);
    if let Some(splat) = operand.splat_value(false) {
        let Some(folded) =
            fold_maybe_undesirable_cast(publication, opcode, splat, dest_element_ty)?
        else {
            return Ok(None);
        };
        return vector_splat_constant(publication, dest_ty, folded);
    }
    if src_scalable {
        return Ok(None);
    }
    let Some(walk) = lane_walk(&[operand], lanes, true) else {
        return Ok(None);
    };
    let Some(elements) =
        fixed_vector_elements_for_rebuild(publication, operand, walk, src_element_ty)?
    else {
        return Ok(None);
    };
    let mut folded = Vec::with_capacity(elements.len());
    for element in elements {
        let Some(result) =
            fold_maybe_undesirable_cast(publication, opcode, element, dest_element_ty)?
        else {
            return Ok(None);
        };
        folded.push(result);
    }
    walk.finish(publication, dest_ty, folded)
}

fn fold_bitcast<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    operand: Constant<'ctx, B, C>,
    dest_ty: Type<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if operand.ty() == dest_ty {
        return Ok(Some(operand));
    }
    if operand.is_all_ones_value()
        && let Some(all_ones) = all_ones_constant_for_type(publication, dest_ty)
    {
        return Ok(Some(all_ones));
    }
    if dest_ty.data().as_vector().is_some()
        && operand.ty().data().as_vector().is_none()
        && (ConstantIntValue::<IntDyn, B, C>::try_from_admitted(operand).is_ok()
            || ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(operand).is_ok())
    {
        // `ConstantVector::get(V)`'s type, `FixedVectorType::get(V->getType(), 1)`.
        let vector_ty = vector_type_with_scalability(
            operand.as_erased().module,
            operand.ty(),
            lanes::<1>(),
            false,
        );
        // The cast was checked valid on entry, and `<1 x T>` has `T`'s size,
        // so this `ConstantExpr::getBitCast` is valid too.
        let vector = vector_ty.fold_vector::<Constant<'ctx, B, C>, _>(publication, [operand])?;
        return operand
            .module
            .expressions(publication)
            .create(
                dest_ty,
                ConstantExprOpcode::BitCast,
                [vector.as_erased()],
                [],
                [],
                ConstantExprFlags::none(),
            )
            .map(Some);
    }
    if let Ok(src) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(operand)
        && let Ok(dst_ty) = IntType::<IntDyn, B, C>::try_from(dest_ty)
        && src.bit_width() == dst_ty.bit_width()
    {
        return Ok(Some(dst_ty.const_ap_int(&src.ap_int())?.as_constant()));
    }
    if let Ok(src) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(operand)
        && let Ok(dst_ty) = FloatType::<FloatDyn, B, C>::try_from(dest_ty)
        && dst_ty.semantics() != ApFloatSemantics::PpcDoubleDouble
        && src.bit_width() == dst_ty.semantics().bit_width()
    {
        let fp = crate::ApFloat::from_bits(dst_ty.semantics(), &src.ap_int())?;
        return Ok(Some(dst_ty.const_ap_float(&fp)?.as_constant()));
    }
    if let Ok(src) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(operand)
        && let Ok(dst_ty) = IntType::<IntDyn, B, C>::try_from(dest_ty)
        && src.ty().semantics() != ApFloatSemantics::PpcDoubleDouble
        && src.ty().semantics().bit_width() == dst_ty.bit_width()
    {
        return Ok(Some(
            dst_ty
                .const_ap_int(&src.ap_float().to_bits())?
                .as_constant(),
        ));
    }
    Ok(None)
}

fn fold_int_predicate(predicate: IntPredicate, lhs: &ApInt, rhs: &ApInt) -> bool {
    match predicate {
        IntPredicate::Eq => lhs.eq_ap_int(rhs),
        IntPredicate::Ne => !lhs.eq_ap_int(rhs),
        IntPredicate::Ugt => lhs.ugt(rhs),
        IntPredicate::Uge => lhs.uge(rhs),
        IntPredicate::Ult => lhs.ult(rhs),
        IntPredicate::Ule => lhs.ule(rhs),
        IntPredicate::Sgt => lhs.sgt(rhs),
        IntPredicate::Sge => lhs.sge(rhs),
        IntPredicate::Slt => lhs.slt(rhs),
        IntPredicate::Sle => lhs.sle(rhs),
    }
}

fn fold_float_predicate(predicate: FloatPredicate, cmp: ApFloatCmpResult) -> bool {
    let unordered = matches!(cmp, ApFloatCmpResult::Unordered);
    match predicate {
        FloatPredicate::False => false,
        FloatPredicate::Oeq => matches!(cmp, ApFloatCmpResult::Equal),
        FloatPredicate::Ogt => matches!(cmp, ApFloatCmpResult::GreaterThan),
        FloatPredicate::Oge => {
            matches!(cmp, ApFloatCmpResult::GreaterThan | ApFloatCmpResult::Equal)
        }
        FloatPredicate::Olt => matches!(cmp, ApFloatCmpResult::LessThan),
        FloatPredicate::Ole => matches!(cmp, ApFloatCmpResult::LessThan | ApFloatCmpResult::Equal),
        FloatPredicate::One => matches!(
            cmp,
            ApFloatCmpResult::LessThan | ApFloatCmpResult::GreaterThan
        ),
        FloatPredicate::Ord => !unordered,
        FloatPredicate::Uno => unordered,
        FloatPredicate::Ueq => unordered || matches!(cmp, ApFloatCmpResult::Equal),
        FloatPredicate::Ugt => unordered || matches!(cmp, ApFloatCmpResult::GreaterThan),
        FloatPredicate::Uge => {
            unordered || matches!(cmp, ApFloatCmpResult::GreaterThan | ApFloatCmpResult::Equal)
        }
        FloatPredicate::Ult => unordered || matches!(cmp, ApFloatCmpResult::LessThan),
        FloatPredicate::Ule => {
            unordered || matches!(cmp, ApFloatCmpResult::LessThan | ApFloatCmpResult::Equal)
        }
        FloatPredicate::Une => {
            unordered
                || matches!(
                    cmp,
                    ApFloatCmpResult::LessThan | ApFloatCmpResult::GreaterThan
                )
        }
        FloatPredicate::True => true,
    }
}

fn fold_undef_float_binary<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    let lhs_undef = is_undef(lhs);
    let rhs_undef = is_undef(rhs);
    if !lhs_undef && !rhs_undef {
        return Ok(None);
    }
    let (float_ty, vector_ty) =
        if let Ok(float_ty) = FloatType::<FloatDyn, B, C>::try_from(lhs.ty()) {
            (float_ty, None)
        } else {
            let TypeData::ScalableVector { elem, .. } = lhs.ty().data() else {
                return Ok(None);
            };
            let element_ty = Type::new(*elem, lhs.module);
            let Ok(float_ty) = FloatType::<FloatDyn, B, C>::try_from(element_ty) else {
                return Ok(None);
            };
            (float_ty, Some(lhs.ty()))
        };
    let undef = || lhs.ty().undef().as_constant();
    let nan_scalar = || {
        let value = crate::ApFloat::qnan(
            float_ty.semantics(),
            ApFloatSign::Positive,
            NanPayload::Absent,
        );
        float_ty
            .const_ap_float(&value)
            .map(|value| value.as_constant())
    };
    let nan = || -> IrResult<Constant<'ctx, B, C>> {
        let scalar = nan_scalar()?;
        match vector_ty {
            // `ty` is `lhs.ty()`, a scalable vector whose element type is
            // `float_ty`, and `scalar` is of `float_ty`, so the splat exists.
            Some(ty) => match vector_splat_constant(publication, ty, scalar)? {
                Some(splat) => Ok(splat),
                None => unreachable!(
                    "a scalable vector of `float_ty` splats a `float_ty` NaN (invariant)"
                ),
            },
            None => Ok(scalar),
        }
    };

    let folded = match opcode {
        BinaryOpcode::Fsub if rhs_undef && constant_matches_negative_zero_fp_pattern(lhs) => {
            undef()
        }
        BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem
            if lhs_undef && rhs_undef =>
        {
            undef()
        }
        BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem => nan()?,
        BinaryOpcode::Add
        | BinaryOpcode::Sub
        | BinaryOpcode::Mul
        | BinaryOpcode::Udiv
        | BinaryOpcode::Sdiv
        | BinaryOpcode::Urem
        | BinaryOpcode::Srem
        | BinaryOpcode::Shl
        | BinaryOpcode::Lshr
        | BinaryOpcode::Ashr
        | BinaryOpcode::And
        | BinaryOpcode::Or
        | BinaryOpcode::Xor => return Ok(None),
    };
    Ok(Some(folded))
}

fn compare_result_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    operand_ty: Type<'ctx, B, C>,
) -> Type<'ctx, B, C> {
    let module = operand_ty.module;
    let bool_ty = module.bool_type();
    if let Some((_, lanes, scalable)) = operand_ty.data().as_vector() {
        vector_type_with_scalability(module, bool_ty.as_type(), lanes, scalable).as_type()
    } else {
        bool_ty.as_type()
    }
}

fn fold_undef_compare<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    predicate: CmpPredicate,
    result_ty: Type<'ctx, B, C>,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if is_equality_predicate(predicate)
        || (matches!(predicate, CmpPredicate::Int(_)) && is_undef(lhs) && is_undef(rhs))
    {
        return Ok(Some(result_ty.undef().as_constant()));
    }
    match predicate {
        CmpPredicate::Int(predicate) => bool_constant_for_type(
            publication,
            result_ty,
            int_predicate_true_when_equal(predicate),
        ),
        CmpPredicate::Float(predicate) => bool_constant_for_type(
            publication,
            result_ty,
            float_predicate_is_unordered(predicate),
        ),
    }
}

fn bool_constant_for_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    ty: Type<'ctx, B, C>,
    value: bool,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if let Ok(bool_ty) = IntType::<bool, B, C>::try_from(ty) {
        return Ok(Some(bool_ty.const_int(value).as_constant()));
    }
    let Some((element_ty, _, _)) = ty.data().as_vector() else {
        return Ok(None);
    };
    let module = ty.module;
    let bool_ty: IntType<'ctx, bool, B, C> = IntType::new(module.context().int_type(1), module);
    if element_ty != bool_ty.as_type().slot_trusting_same_module() {
        return Ok(None);
    }
    let scalar = bool_ty.const_int(value).as_constant();
    let vector_ty = VectorType::<ElemDyn, LenDyn, _, C>::try_from(ty)?;
    vector_ty
        .fold_splat(publication, scalar)
        .map(|constant| Some(constant.as_constant()))
}

/// Mirrors `IcmpInst::isEquality`: true only for integer `eq`/`ne`.
/// `ConstantFoldCompareInstruction` (ConstantFold.cpp) calls this via
/// `IcmpInst::isEquality(Predicate)` even when `Predicate` may be an FP
/// predicate — `ICMP_EQ`/`ICMP_NE` and `FCMP_OEQ`/`FCMP_ONE`/`FCMP_UEQ`/
/// `FCMP_UNE` are distinct enumerators in the shared `CmpInst::Predicate`
/// space, so the check is always false for FP predicates. An FP compare
/// against undef therefore never takes the "either value could make it
/// pass or fail" undef shortcut below; it falls through to the concrete
/// `isUnordered(Predicate)` result instead.
fn is_equality_predicate(predicate: CmpPredicate) -> bool {
    matches!(
        predicate,
        CmpPredicate::Int(IntPredicate::Eq | IntPredicate::Ne)
    )
}

fn int_predicate_true_when_equal(predicate: IntPredicate) -> bool {
    matches!(
        predicate,
        IntPredicate::Eq
            | IntPredicate::Uge
            | IntPredicate::Ule
            | IntPredicate::Sge
            | IntPredicate::Sle
    )
}

fn float_predicate_is_unordered(predicate: FloatPredicate) -> bool {
    matches!(
        predicate,
        FloatPredicate::Uno
            | FloatPredicate::Ueq
            | FloatPredicate::Ugt
            | FloatPredicate::Uge
            | FloatPredicate::Ult
            | FloatPredicate::Ule
            | FloatPredicate::Une
            | FloatPredicate::True
    )
}

fn bool_constant_value<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> Option<bool> {
    let Ok(constant) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(constant) else {
        return None;
    };
    (constant.bit_width() == 1).then(|| !constant.ap_int().is_zero())
}

/// The most lanes a fold builds one by one out of an operand that stores
/// fewer lanes than its type has: a splat ([`ConstantData::Splat`]), a zero,
/// `undef`, `poison` or a constant expression. Not upstream's: upstream walks
/// every lane whatever the operand stores, so `<4294967295 x i32> splat (i32
/// 1)`, a few bytes of text, would cost billions of lanes. llvmkit declines
/// such a fold instead (the instruction or the constant expression is kept,
/// as for any fold that answers nothing); `docs/divergences.md` D40.
///
/// An operand that stores its lanes (an element list) is walked at any
/// length, and an answer as long as it is built at any length: that work
/// costs what was already stored. A longer answer than the operand stores
/// (a `bitcast` that splits each lane into several) is held to the cap.
pub(crate) const MAX_EXPANDED_LANES: u32 = 1 << 16;

/// Whether a fold may walk, or build, `lanes` lanes out of `constant`: there
/// are at most [`MAX_EXPANDED_LANES`], or `constant` is an element list that
/// stores at least that many, so the work costs no more than what was stored.
pub(crate) fn may_walk_lanes<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
    lanes: u64,
) -> bool {
    if lanes <= u64::from(MAX_EXPANDED_LANES) {
        return true;
    }
    match &constant.as_erased().data().kind {
        ValueKindData::Constant(ConstantData::Aggregate(elements)) => {
            u64::try_from(elements.len()).is_ok_and(|stored| lanes <= stored)
        }
        _ => false,
    }
}

/// `ConstantExpr::getExtractElement(V, ConstantInt::get(Int32Ty, Index))`:
/// the folded lane, or the `extractelement` expression where it does not
/// fold. `ConstantInt::get` takes the `unsigned` lane number into `i32`, so
/// every lane of a fixed vector has an index.
fn extract_lane<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    vector: Constant<'ctx, B, C>,
    lane: u32,
    element_ty: Type<'ctx, B, C>,
) -> IrResult<Constant<'ctx, B, C>> {
    // The fold's own answer for every operand that is no constant expression:
    // `poison` and `undef` answer their marker and everything else
    // `getAggregateElement`, which reads the stored lane. Read it here without
    // interning the index constant the fold would be asked with.
    if !matches!(
        &vector.as_erased().data().kind,
        ValueKindData::Constant(ConstantData::Expr(_))
    ) && let Some(element) = vector.aggregate_element(lane)
    {
        return Ok(element);
    }
    let index = vector
        .as_erased()
        .module
        .i32_type()
        .const_int_raw(u64::from(lane), crate::Signedness::Unsigned)?
        .as_constant();
    if let Some(folded) =
        constant_fold_extract_element_instruction_trusting_same_module(publication, vector, index)?
    {
        return Ok(folded);
    }
    vector.module.expressions(publication).create(
        element_ty,
        ConstantExprOpcode::ExtractElement,
        [vector.as_erased(), index.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )
}

/// How a fold that rebuilds a fixed vector lane by lane walks it: the
/// witness that the walk is bounded, asked once per fold ([`lane_walk`]) and
/// taken by [`fixed_vector_elements_for_rebuild`], so no rebuild runs without
/// it. Its fields are private to this module, so no other code mints one.
#[derive(Clone, Copy)]
struct LaneWalk {
    lanes: NonZeroU32,
    uniform: bool,
}

impl LaneWalk {
    /// The lanes the fold reads: lane 0 alone for a uniform walk.
    fn read_lanes(self) -> NonZeroU32 {
        if self.uniform {
            NonZeroU32::MIN
        } else {
            self.lanes
        }
    }

    /// The vector of type `ty` the folded `elements` stand for: their list,
    /// or, for a uniform walk, the splat of the one element. Every lane of a
    /// uniform walk folds the same inputs to the same answer, so upstream's
    /// per-lane list is that answer repeated, which `ConstantVector::get`
    /// canonicalises as `ConstantVector::getSplat` does.
    fn finish<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        self,
        publication: ConstantPublication<'_>,
        ty: Type<'ctx, B, C>,
        elements: Vec<Constant<'ctx, B, C>>,
    ) -> IrResult<Option<Constant<'ctx, B, C>>> {
        if !self.uniform {
            return constant_aggregate_from_elements(publication, ty, elements);
        }
        match elements.as_slice() {
            [element] => vector_splat_constant(publication, ty, *element),
            _ => Ok(None),
        }
    }
}

/// Whether, and how, a fold that rebuilds `lanes` lanes out of `operands` may
/// walk them (`docs/divergences.md` D40):
///
/// - every lane, when there are at most [`MAX_EXPANDED_LANES`] or one of the
///   operands stores that many ([`may_walk_lanes`]), so the walk costs no
///   more than the input: a long splat beside a stored list of as many lanes
///   is walked, as upstream walks it;
/// - lane 0 alone, when `uniform_answer` (the fold's lanes are independent)
///   and every operand stores one value for all its lanes
///   ([`Constant::has_uniform_lanes`]): every lane then folds alike;
/// - not at all otherwise (`None`), and the fold declines.
fn lane_walk<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    operands: &[Constant<'ctx, B, C>],
    lanes: NonZeroU32,
    uniform_answer: bool,
) -> Option<LaneWalk> {
    if operands
        .iter()
        .any(|operand| may_walk_lanes(*operand, u64::from(lanes.get())))
    {
        return Some(LaneWalk {
            lanes,
            uniform: false,
        });
    }
    (uniform_answer && operands.iter().all(|operand| operand.has_uniform_lanes())).then_some(
        LaneWalk {
            lanes,
            uniform: true,
        },
    )
}

/// The lanes of the fixed vector `vector` that `walk` reads, each as
/// `ConstantExpr::getExtractElement` answers it, for a fold that rebuilds the
/// vector lane by lane.
fn fixed_vector_elements_for_rebuild<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    vector: Constant<'ctx, B, C>,
    walk: LaneWalk,
    element_ty: Type<'ctx, B, C>,
) -> IrResult<Option<Vec<Constant<'ctx, B, C>>>> {
    let lanes = walk.read_lanes();
    let Ok(lane_count) = usize::try_from(lanes.get()) else {
        return Ok(None);
    };
    if !walk.uniform
        && let Some(elements) = aggregate_elements(vector)
    {
        if elements.len() == lane_count {
            return Ok(Some(elements));
        }
        return Ok(None);
    }
    let fill = if is_undef(vector) {
        Some(element_ty.undef().as_constant())
    } else if is_poison(vector) {
        Some(poison_for(element_ty))
    } else {
        None
    };
    if let Some(fill) = fill {
        return Ok(Some((0..lane_count).map(|_| fill).collect()));
    }

    let mut elements = Vec::with_capacity(lane_count);
    for lane in 0..lanes.get() {
        elements.push(extract_lane(publication, vector, lane, element_ty)?);
    }
    Ok(Some(elements))
}

fn aggregate_elements_for_rebuild<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    aggregate: Constant<'ctx, B, C>,
) -> Option<Vec<Constant<'ctx, B, C>>> {
    if let Some(elements) = aggregate_elements(aggregate) {
        return Some(elements);
    }
    let fill_for = |ty: Type<'ctx, B, C>| {
        if is_undef(aggregate) {
            Some(ty.undef().as_constant())
        } else if is_poison(aggregate) {
            Some(poison_for(ty))
        } else {
            None
        }
    };
    if let Ok(array_ty) = ArrayType::<ElemDyn, ArrLenDyn, _, C>::try_from(aggregate.ty()) {
        let fill = fill_for(array_ty.element())?;
        if !may_walk_lanes(aggregate, array_ty.len()) {
            return None;
        }
        let count = usize::try_from(array_ty.len()).ok()?;
        return Some((0..count).map(|_| fill).collect());
    }
    if let Ok(struct_ty) = StructType::try_from(aggregate.ty()) {
        let mut elements = Vec::with_capacity(struct_ty.field_count());
        for index in 0..struct_ty.field_count() {
            let field_ty = struct_ty.field_type(index)?;
            elements.push(fill_for(field_ty)?);
        }
        return Some(elements);
    }
    None
}

/// Mirrors `Constant::getAllOnesValue`, whose callers ask only of an integer or
/// a float, or a vector of either.
pub(crate) fn all_ones_constant_for_type<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    ty: Type<'ctx, B, C>,
) -> Option<Constant<'ctx, B, C>> {
    // `ConstantInt::get(Ty->getContext(), APInt::getAllOnes(…))`.
    if let Ok(int_ty) = IntType::<IntDyn, B, C>::try_from(ty) {
        return Some(int_ty.const_all_ones().as_constant());
    }
    // `ConstantFP::get(…, APFloat::getAllOnesValue(…))`: the all-ones bit
    // pattern at the format's own width.
    if let Ok(float_ty) = FloatType::<FloatDyn, B, C>::try_from(ty) {
        // `const_from_bits` keeps the format's own width of the pattern.
        return Some(float_ty.const_from_bits(u128::MAX).as_constant());
    }
    // `ConstantVector::getSplat(VTy->getElementCount(),
    // getAllOnesValue(VTy->getElementType()))`.
    if let Some((element_ty, _, _)) = ty.data().as_vector() {
        let module = ty.module;
        let element = all_ones_constant_for_type(publication, Type::new(element_ty, module))?;
        let id = crate::constants::intern_canonical_aggregate(
            publication,
            module.module(),
            ty.slot_trusting_same_module(),
            crate::constant::splat_canonical(
                module,
                element.as_erased().slot_trusting_same_module(),
            ),
        );
        return constant_from_id(module, id);
    }
    None
}

fn is_not_poison_for_select<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    match &constant.as_erased().data().kind {
        ValueKindData::Constant(
            ConstantData::Int(_)
            | ConstantData::Float(_)
            | ConstantData::GlobalValueRef { .. }
            | ConstantData::PointerNull,
        )
        | ValueKindData::Function(_)
        | ValueKindData::GlobalVariable(_) => true,
        // `if (isa<ConstantExpr>(C)) return false;` — a scalable splat is
        // upstream's `shufflevector` expression.
        ValueKindData::Constant(ConstantData::Splat { .. })
            if constant.ty().kind() == crate::TypeKind::ScalableVector =>
        {
            false
        }
        // `!C->containsPoisonElement() && !C->containsConstantExpression()`. A
        // fixed splat's lanes are all its element, so its one element answers
        // for them. A lane is an expression by its class (`Constant::kind`),
        // so llvmkit's compact `GepOffset` / `SymbolDelta` forms count.
        ValueKindData::Constant(
            data @ (ConstantData::Aggregate(_) | ConstantData::Splat { .. }),
        ) if constant.ty().data().as_vector().is_some() => {
            let module = constant.as_erased().module;
            data.lane_slots().into_iter().flatten().all(|element| {
                constant_from_id(module, *element).is_some_and(|lane| {
                    !is_poison(lane) && !matches!(lane.kind(), crate::ConstantKind::Expr(_))
                })
            })
        }
        // `!C->containsPoisonElement() && !C->containsConstantExpression()`
        // for a vector `ConstantAggregateZero`, which holds neither.
        ValueKindData::Constant(ConstantData::AggregateZero)
            if constant.ty().data().as_vector().is_some() =>
        {
            true
        }
        _ => false,
    }
}
pub(crate) fn constant_aggregate_from_elements<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    publication: ConstantPublication<'_>,
    ty: Type<'ctx, B, C>,
    elements: Vec<Constant<'ctx, B, C>>,
) -> IrResult<Option<Constant<'ctx, B, C>>> {
    if let Ok(vector_ty) = VectorType::<ElemDyn, LenDyn, _, C>::try_from(ty) {
        return vector_ty
            .fold_vector::<Constant<'ctx, B, C>, _>(publication, elements)
            .map(|aggregate| Some(aggregate.as_constant()));
    }
    if let Ok(array_ty) = ArrayType::<ElemDyn, ArrLenDyn, _, C>::try_from(ty) {
        return array_ty
            .fold_array::<Constant<'ctx, B, C>, _>(publication, elements)
            .map(|aggregate| Some(aggregate.as_constant()));
    }
    if let Ok(struct_ty) = StructType::try_from(ty) {
        return struct_ty
            .fold_struct::<Constant<'ctx, B, C>, _>(publication, elements)
            .map(|aggregate| Some(aggregate.as_constant()));
    }
    Ok(None)
}

/// The elements of an element list, or of a `ConstantAggregateZero`, which
/// the folds below walk as `getAggregateElement` hands them out. A zero's
/// elements are its type's per-element null values, counted as upstream
/// counts them, in `unsigned` (`aggregate_element_count`).
///
/// A zero array of 2^32 elements or more declines. The walking fold that can
/// reach one, `ConstantFoldInsertValueInstruction`, counts its elements in
/// `unsigned` (`NumElts` is `cast<ArrayType>(...)->getNumElements()`
/// converted), so it walks fewer elements than the type has and hands
/// `ConstantArray::get` a list shorter than the type. `ConstantArray::getImpl`
/// answers such a list in one of three ways. An empty list, or one that is all
/// `poison`, all `undef` or all null, gets the full type's constant. A list of
/// `ConstantInt`s or `ConstantFP`s of a `ConstantDataSequential`-compatible type
/// gets a `ConstantDataArray` of the list's own, shorter length, so the answer
/// has the wrong type. Any other list reaches the constructor's
/// `V.size() == T->getNumElements()` assert. Declining refuses all three
/// (`docs/divergences.md` D37). A fold that reads one element, as
/// `constant_fold_extract_value_instruction` does, does not come here.
///
/// A zero stores no elements, so past [`MAX_EXPANDED_LANES`] it declines too
/// (D40), and its rebuilding caller reads it lane by lane through
/// `extract_lane` only where the fold's operands together may be walked. A
/// splat is answered there the same way, so it has no arm here.
fn aggregate_elements<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> Option<Vec<Constant<'ctx, B, C>>> {
    let module = constant.module;
    match &constant.as_erased().data().kind {
        ValueKindData::Constant(ConstantData::Aggregate(elements)) => Some(
            elements
                .iter()
                .map(|id| {
                    let data = module.context().value_data(*id);
                    Constant::from_parts(crate::Value::from_parts(*id, module, data.ty))
                })
                .collect(),
        ),
        ValueKindData::Constant(ConstantData::AggregateZero) => {
            let data = constant.ty().data();
            let count = aggregate_element_count(data)?;
            if let Some((_, length)) = data.as_array()
                && u64::from(count) != length
            {
                return None;
            }
            // A zero array or vector stores no elements; a struct's type
            // stores every field, so walking its fields costs what was stored.
            if !matches!(data, TypeData::Struct(_)) && !may_walk_lanes(constant, u64::from(count)) {
                return None;
            }
            (0..count)
                .map(|index| constant.aggregate_element(index))
                .collect()
        }
        _ => None,
    }
}

fn constant_int_same_unsigned_value<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    lhs: ConstantIntValue<'ctx, IntDyn, B, C>,
    rhs: ConstantIntValue<'ctx, IntDyn, B, C>,
) -> bool {
    let width = lhs.bit_width().max(rhs.bit_width());
    lhs.ap_int()
        .zext_or_trunc(width)
        .eq_ap_int(&rhs.ap_int().zext_or_trunc(width))
}

fn binop_identity<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
    rhs: Constant<'ctx, B, C>,
) -> Option<Constant<'ctx, B, C>> {
    match opcode {
        BinaryOpcode::Add | BinaryOpcode::Or | BinaryOpcode::Xor => {
            if Constant::is_null_value(lhs) {
                Some(rhs)
            } else if Constant::is_null_value(rhs) {
                Some(lhs)
            } else {
                None
            }
        }
        BinaryOpcode::Mul => {
            if constant_is_one_value(lhs) {
                Some(rhs)
            } else if constant_is_one_value(rhs) {
                Some(lhs)
            } else {
                None
            }
        }
        BinaryOpcode::And => {
            if constant_is_all_ones_identity(lhs) {
                Some(rhs)
            } else if constant_is_all_ones_identity(rhs) {
                Some(lhs)
            } else {
                None
            }
        }
        BinaryOpcode::Fadd => {
            if constant_is_float_negative_zero(lhs) {
                Some(rhs)
            } else if constant_is_float_negative_zero(rhs) {
                Some(lhs)
            } else {
                None
            }
        }
        BinaryOpcode::Fmul => {
            if constant_is_one_value(lhs) {
                Some(rhs)
            } else if constant_is_one_value(rhs) {
                Some(lhs)
            } else {
                None
            }
        }
        BinaryOpcode::Sub
        | BinaryOpcode::Shl
        | BinaryOpcode::Lshr
        | BinaryOpcode::Ashr
        | BinaryOpcode::Fsub
            if Constant::is_null_value(rhs) =>
        {
            Some(lhs)
        }
        BinaryOpcode::Udiv | BinaryOpcode::Sdiv | BinaryOpcode::Fdiv
            if constant_is_one_value(rhs) =>
        {
            Some(lhs)
        }
        BinaryOpcode::Urem | BinaryOpcode::Srem | BinaryOpcode::Frem => None,
        BinaryOpcode::Sub
        | BinaryOpcode::Shl
        | BinaryOpcode::Lshr
        | BinaryOpcode::Ashr
        | BinaryOpcode::Fsub
        | BinaryOpcode::Udiv
        | BinaryOpcode::Sdiv
        | BinaryOpcode::Fdiv => None,
    }
}

fn binop_rhs_absorber<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    opcode: BinaryOpcode,
    rhs: Constant<'ctx, B, C>,
) -> Option<Constant<'ctx, B, C>> {
    if ConstantIntValue::<IntDyn, B, C>::try_from_admitted(rhs).is_err() {
        return None;
    }
    match opcode {
        BinaryOpcode::Or if rhs.is_all_ones_value() => Some(rhs),
        BinaryOpcode::And | BinaryOpcode::Mul if Constant::is_null_value(rhs) => Some(rhs),
        _ => None,
    }
}

fn binop_lhs_absorber<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    opcode: BinaryOpcode,
    lhs: Constant<'ctx, B, C>,
) -> Option<Constant<'ctx, B, C>> {
    if ConstantIntValue::<IntDyn, B, C>::try_from_admitted(lhs).is_err() {
        return None;
    }
    match opcode {
        BinaryOpcode::Or if lhs.is_all_ones_value() => Some(lhs),
        BinaryOpcode::And
        | BinaryOpcode::Mul
        | BinaryOpcode::Shl
        | BinaryOpcode::Lshr
        | BinaryOpcode::Ashr
        | BinaryOpcode::Sdiv
        | BinaryOpcode::Udiv
        | BinaryOpcode::Urem
        | BinaryOpcode::Srem
            if Constant::is_null_value(lhs) =>
        {
            Some(lhs)
        }
        _ => None,
    }
}

fn constant_is_one_value<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    // `C == ConstantExpr::getBinOpIdentity(...)` for `mul`, `fmul`, `udiv`,
    // `sdiv` and `fdiv`: `1` or `1.0`, or its splat ([`is_binop_identity`]).
    if constant.ty().is_vector() {
        return is_binop_identity(constant, constant_is_one_value);
    }
    if let Ok(value) = ConstantIntValue::<IntDyn, B, C>::try_from_admitted(constant) {
        return value.ap_int().is_one();
    }
    if let Ok(value) = ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(constant) {
        let one = crate::ApFloat::one(value.ap_float().semantics(), ApFloatSign::Positive);
        return value.ap_float().bitwise_is_equal(&one);
    }
    false
}

/// Whether the vector `constant` is the binary-operator identity whose scalar
/// `is_scalar_identity` names: the splat `ConstantVector::getSplat` builds of
/// it, which llvmkit stores as [`ConstantData::Splat`]. Upstream's test is
/// pointer equality with `getBinOpIdentity`'s uniqued splat, so a
/// `shufflevector` expression that merely splats the identity (an `undef`
/// base, an `i32` index) is another constant and no identity, though its
/// `getSplatValue` is the identity.
fn is_binop_identity<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
    is_scalar_identity: fn(Constant<'ctx, B, C>) -> bool,
) -> bool {
    match &constant.as_erased().data().kind {
        ValueKindData::Constant(ConstantData::Splat { element, .. }) => {
            constant_from_id(constant.as_erased().module, *element).is_some_and(is_scalar_identity)
        }
        _ => false,
    }
}

/// `C == ConstantExpr::getBinOpIdentity(Instruction::And, …)`: all ones, or
/// its stored splat ([`is_binop_identity`]), unlike
/// `Constant::isAllOnesValue`, which reads any splat value.
fn constant_is_all_ones_identity<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    if constant.ty().is_vector() {
        return is_binop_identity(constant, Constant::is_all_ones_value);
    }
    constant.is_all_ones_value()
}

fn constant_is_float_negative_zero<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    // `C == ConstantExpr::getBinOpIdentity(Instruction::FAdd, …)`: `-0.0`,
    // or its splat ([`is_binop_identity`]).
    if constant.ty().is_vector() {
        return is_binop_identity(constant, constant_is_float_negative_zero);
    }
    ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(constant)
        .is_ok_and(|value| value.ap_float().is_neg_zero())
}

fn constant_matches_negative_zero_fp_pattern<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    // `match(C, m_NegZeroFP())`: `cstval_pred_ty<is_neg_zero_fp, ConstantFP,
    // /*AllowPoison=*/true>::match_impl`, arm by arm.
    let is_neg_zero = |constant: Constant<'ctx, B, C>| {
        ConstantFloatValue::<FloatDyn, B, C>::try_from_admitted(constant)
            .ok()
            .map(|value| value.ap_float().is_neg_zero())
    };
    // `if (const auto *CV = dyn_cast<ConstantVal>(V)) return isValue(…);`
    if let Some(answer) = is_neg_zero(constant) {
        return answer;
    }
    // `if (const auto *VTy = dyn_cast<VectorType>(V->getType()))`
    let Some((_, lanes, scalable)) = constant.ty().data().as_vector() else {
        return false;
    };
    // `dyn_cast_or_null<ConstantVal>(C->getSplatValue())`, at its
    // `AllowPoison = false` default.
    if let Some(answer) = constant.splat_value(false).and_then(is_neg_zero) {
        return answer;
    }
    // `auto *FVTy = dyn_cast<FixedVectorType>(VTy); if (!FVTy) return false;`
    if scalable {
        return false;
    }
    // The non-splat walk. Every operand that does not store its lanes
    // answers `false` from it: `poison` after a walk of nothing but skipped
    // lanes, `undef` and a splat of a non-`ConstantFP` at their first lane,
    // a constant expression at its first `getAggregateElement`. Answering
    // that without the walk keeps its cost to what is stored (D40).
    if !may_walk_lanes(constant, u64::from(lanes.get())) {
        return false;
    }
    let mut has_non_poison_elements = false;
    for lane in 0..lanes.get() {
        // `Constant *Elt = C->getAggregateElement(i); if (!Elt) return false;`
        let Some(element) = constant.aggregate_element(lane) else {
            return false;
        };
        // `if (AllowPoison && isa<PoisonValue>(Elt)) continue;`
        if is_poison(element) {
            continue;
        }
        // `auto *CV = dyn_cast<ConstantVal>(Elt); if (!CV || !isValue(…))`
        if is_neg_zero(element) != Some(true) {
            return false;
        }
        has_non_poison_elements = true;
    }
    has_non_poison_elements
}

fn is_zero_int_constant<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    constant: Constant<'ctx, B, C>,
) -> bool {
    ConstantIntValue::<IntDyn, B, C>::try_from_admitted(constant)
        .is_ok_and(|value| value.ap_int().is_zero())
}

fn poison_for<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    ty: Type<'ctx, B, C>,
) -> Constant<'ctx, B, C> {
    ty.poison().as_constant()
}

/// Runtime-scalability choke point for the folder's vector rebuilds: parsed
/// or analyzed vectors carry `scalable` as data, so this dispatches on it.
///
/// This is the handle-level spelling of `VectorType::get(Type *ElementType,
/// unsigned NumElements, bool Scalable)` (`DerivedTypes.h`), minting at the
/// capability of the reference it is given, over the slot-level
/// `Context::vector_type_with_scalability` the builder uses. It skips the
/// checks [`ModuleView::vector_type`] runs because every caller already holds
/// their answer: `element` is `module`'s own and a valid vector element — the
/// element of a vector `module` interned, its `i1` or `ptr`, or the type of an
/// integer or floating-point constant — and `lanes` is a [`NonZeroU32`].
pub(crate) fn vector_type_with_scalability<'ctx, B: ModuleBrand + 'ctx, C: Capability, T>(
    module: ModuleRef<'ctx, B, C>,
    element: T,
    lanes: NonZeroU32,
    scalable: bool,
) -> VectorType<'ctx, ElemDyn, LenDyn, B, C>
where
    T: IrType<'ctx, B>,
{
    // Internal: `element` is `module`'s (see above).
    let slot = element.as_type().slot_trusting_same_module();
    VectorType::new(
        module
            .context()
            .vector_type_with_scalability(slot, lanes, scalable),
        module,
    )
}

#[cfg(test)]
mod tests {
    use super::{IrResult, ShuffleMaskElem, shufflevector_mask_from_constant};

    /// llvmkit-specific interruption check around ShuffleVectorInst::getShuffleMask
    /// in llvm/lib/IR/Instructions.cpp. The public decoder must admit the owner
    /// even when the retained mask has no pending lanes.
    #[test]
    fn public_mask_decode_rejects_an_interrupted_owner() -> IrResult<()> {
        let mut module = crate::Module::dynamic("mask-admission")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let ty = ir.i32_type();
        let mask = ir
            .vector_type_n::<i32, 2>()
            .const_vector(key.constants(), [ty.const_zero(), ty.const_int(1_i32)])?
            .as_constant();
        assert_eq!(
            shufflevector_mask_from_constant(mask),
            Some(vec![ShuffleMaskElem::Lane(0), ShuffleMaskElem::Lane(1)])
        );
        let _partial = ir.core_ref().begin_semantic_edit()?;
        assert!(shufflevector_mask_from_constant(mask).is_none());
        Ok(())
    }
}
