//! Direct-location paths of Local.cpp::salvageDebugInfoForDbgValues.

use std::collections::HashSet;

use super::{DebugUses, would_be_trivially_dead};

use crate::analysis::value_tracking::pointer_analysis::GepOperator;
use crate::capability::Capability;
use crate::di_expression_optimizer::{ExpressionOpcode, fold_constant_math};
use crate::instr_types::{BinaryOpcode, CastOpcode};
use crate::instruction::{
    Classified, InstructionKind, InstructionView, register_debug_record_uses,
};
use crate::metadata::{
    DebugMetadataOperand, DebugRecord, DebugVariableRecordKind, DwarfExpressionOperand, MetadataId,
    MetadataKind, SpecializedMetadataKind, SpecializedMetadataNode, StoredBrand,
    expression_operand_size,
};
use crate::module::{ModuleBrand, ModuleCore, PendingSemanticEdit};
use crate::r#type::Type;
use crate::value::{Value, ValueKindData, ValueSlot, ValueSlotAccess, ValueUse};
use crate::{Constant, ConstantIntValue, IcmpKind, IntDyn, IntPredicate, ValueId};

enum Salvage<'module, B: ModuleBrand, C: Capability> {
    Rewrite {
        base: Value<'module, B, C>,
        operations: Vec<DwarfExpressionOperand>,
    },
    Kill,
    NeedsOtherOperands,
}

/// Decide on the rewrite while the graph is coherent. In particular,
/// constant operands and GEP offsets must be inspected before arming
/// the publication guard. Nothing can call out between planning and
/// applying the rewrite in the editor.
pub(crate) struct DeadInstruction<'module, B: ModuleBrand, C: Capability> {
    value: Value<'module, B, C>,
    replacement: Salvage<'module, B, C>,
}

pub(crate) fn prepare_dead_instruction<'module, B: ModuleBrand, C: Capability>(
    instruction: &InstructionView<'module, B, C>,
) -> Option<DeadInstruction<'module, B, C>> {
    let value = instruction.to_erased();
    let uses = value
        .module
        .context()
        .use_list_of(value.slot_trusting_same_module())
        .borrow();
    if uses
        .iter()
        .any(|edge| !matches!(edge, ValueUse::DebugRecord { .. }))
    {
        return None;
    }
    if !would_be_trivially_dead(instruction, DebugUses::Salvage) {
        return None;
    }
    let replacement = if uses.is_empty() {
        Salvage::Kill
    } else {
        salvage(instruction)
    };
    if matches!(replacement, Salvage::NeedsOtherOperands) {
        return None;
    }
    Some(DeadInstruction { value, replacement })
}

// Local.cpp::salvageDebugInfoImpl and getSalvageOpsForBinOp. The typed
// outcome keeps a missing port distinct from LLVM's kill-location fallback.
fn salvage<'module, B: ModuleBrand, C: Capability>(
    instruction: &InstructionView<'module, B, C>,
) -> Salvage<'module, B, C> {
    let Classified::Inst(kind) = instruction.classify() else {
        return Salvage::Kill;
    };
    match kind {
        InstructionKind::Cast(cast) => {
            let base = cast.src();
            let source = base.ty();
            let destination = instruction.ty();
            let opcode = cast.opcode();
            let source_width = scalar_width(source);
            let destination_width = scalar_width(destination);
            let noop = match opcode {
                CastOpcode::BitCast => true,
                CastOpcode::PtrToInt | CastOpcode::PtrToAddr | CastOpcode::IntToPtr => {
                    source_width == destination_width
                }
                CastOpcode::Trunc
                | CastOpcode::Zext
                | CastOpcode::Sext
                | CastOpcode::FpTrunc
                | CastOpcode::FpExt
                | CastOpcode::UiToFp
                | CastOpcode::SiToFp
                | CastOpcode::FpToUi
                | CastOpcode::FpToSi
                | CastOpcode::AddrSpaceCast => false,
            };
            if noop {
                return Salvage::Rewrite {
                    base,
                    operations: Vec::new(),
                };
            }
            if destination.is_vector()
                || !matches!(
                    opcode,
                    CastOpcode::Trunc
                        | CastOpcode::Zext
                        | CastOpcode::Sext
                        | CastOpcode::IntToPtr
                        | CastOpcode::PtrToInt
                )
            {
                return Salvage::Kill;
            }
            let encoding = DwarfExpressionOperand::Operation(
                if opcode == CastOpcode::Sext {
                    "DW_ATE_signed"
                } else {
                    "DW_ATE_unsigned"
                }
                .into(),
            );
            return Salvage::Rewrite {
                base,
                operations: vec![
                    ExpressionOpcode::Convert.operand(),
                    DwarfExpressionOperand::Literal(source_width.into()),
                    encoding.clone(),
                    ExpressionOpcode::Convert.operand(),
                    DwarfExpressionOperand::Literal(destination_width.into()),
                    encoding,
                ],
            };
        }
        InstructionKind::Gep(_) => {
            let Some(gep) = GepOperator::of(instruction.to_erased()) else {
                return Salvage::Kill;
            };
            let base = gep.pointer_operand;
            let Some(space) = base.ty().pointer_address_space() else {
                return Salvage::NeedsOtherOperands;
            };
            let layout = instruction.module().data_layout();
            let index_width = layout.index_size_in_bits(space);
            let Some(offset) = gep.accumulate_constant_offset(index_width, &layout) else {
                return Salvage::NeedsOtherOperands;
            };
            let Some(offset) = offset.try_sext_i64() else {
                return Salvage::NeedsOtherOperands;
            };
            let mut operations = Vec::new();
            append_offset(&mut operations, offset);
            return Salvage::Rewrite { base, operations };
        }
        InstructionKind::Icmp(compare) => {
            let IcmpKind::ScalarInteger(compare) = compare else {
                return Salvage::NeedsOtherOperands;
            };
            let predicate = compare.predicate();
            let Some(constant) = integer_operand(compare.rhs().as_erased()) else {
                return Salvage::NeedsOtherOperands;
            };
            let integer = constant.ap_int();
            if integer.bit_width() > 64 {
                return Salvage::Kill;
            }
            let Some(signed) = integer.try_sext_i64() else {
                return Salvage::Kill;
            };
            let encoding = if predicate.is_signed() {
                ExpressionOpcode::SignedConstant
            } else {
                ExpressionOpcode::UnsignedConstant
            };
            let operation = match predicate {
                IntPredicate::Eq => ExpressionOpcode::Equal,
                IntPredicate::Ne => ExpressionOpcode::NotEqual,
                IntPredicate::Ugt | IntPredicate::Sgt => ExpressionOpcode::GreaterThan,
                IntPredicate::Uge | IntPredicate::Sge => ExpressionOpcode::GreaterOrEqual,
                IntPredicate::Ult | IntPredicate::Slt => ExpressionOpcode::LessThan,
                IntPredicate::Ule | IntPredicate::Sle => ExpressionOpcode::LessOrEqual,
            };
            return Salvage::Rewrite {
                base: compare.lhs().as_erased(),
                operations: vec![
                    encoding.operand(),
                    DwarfExpressionOperand::Literal(signed.cast_unsigned()),
                    operation.operand(),
                ],
            };
        }
        _ => {}
    }
    let Some(binary) = kind.as_binary_op() else {
        return Salvage::Kill;
    };
    let opcode = binary.opcode();
    let operation = match opcode {
        BinaryOpcode::Add => ExpressionOpcode::Add,
        BinaryOpcode::Sub => ExpressionOpcode::Subtract,
        BinaryOpcode::Mul => ExpressionOpcode::Multiply,
        BinaryOpcode::Sdiv => ExpressionOpcode::Divide,
        BinaryOpcode::Srem => ExpressionOpcode::Remainder,
        BinaryOpcode::Or => ExpressionOpcode::BitwiseOr,
        BinaryOpcode::And => ExpressionOpcode::BitwiseAnd,
        BinaryOpcode::Xor => ExpressionOpcode::BitwiseXor,
        BinaryOpcode::Shl => ExpressionOpcode::ShiftLeft,
        BinaryOpcode::Lshr => ExpressionOpcode::ShiftRight,
        BinaryOpcode::Ashr => ExpressionOpcode::ArithmeticShiftRight,
        BinaryOpcode::Udiv
        | BinaryOpcode::Urem
        | BinaryOpcode::Fadd
        | BinaryOpcode::Fsub
        | BinaryOpcode::Fmul
        | BinaryOpcode::Fdiv
        | BinaryOpcode::Frem => return Salvage::Kill,
    };
    let operands = binary.erased_operands();
    let Some(constant) = integer_operand(operands.rhs()) else {
        return Salvage::NeedsOtherOperands;
    };
    let integer = constant.ap_int();
    if integer.bit_width() > 64 {
        return Salvage::Kill;
    }
    let Some(signed) = integer.try_sext_i64() else {
        return Salvage::Kill;
    };
    let mut operations = Vec::new();
    match opcode {
        BinaryOpcode::Add => append_offset(&mut operations, signed),
        BinaryOpcode::Sub => append_offset(&mut operations, signed.wrapping_neg()),
        _ => {
            operations.push(ExpressionOpcode::UnsignedConstant.operand());
            operations.push(DwarfExpressionOperand::Literal(signed.cast_unsigned()));
            operations.push(operation.operand());
        }
    }
    Salvage::Rewrite {
        base: operands.lhs(),
        operations,
    }
}

fn scalar_width<B: ModuleBrand, C: Capability>(ty: Type<'_, B, C>) -> u32 {
    let scalar = ty
        .data()
        .as_vector()
        .map_or(ty, |(element, _, _)| Type::new(element, ty.module));
    scalar.pointer_address_space().map_or_else(
        || scalar.scalar_size_in_bits(),
        |space| scalar.module().data_layout().pointer_size_in_bits(space),
    )
}

fn integer_operand<B: ModuleBrand, C: Capability>(
    value: Value<'_, B, C>,
) -> Option<ConstantIntValue<'_, IntDyn, B, C>> {
    ConstantIntValue::try_from(Constant::try_from(value).ok()?).ok()
}

fn append_offset(operations: &mut Vec<DwarfExpressionOperand>, offset: i64) {
    let magnitude = DwarfExpressionOperand::Literal(offset.unsigned_abs());
    if offset > 0 {
        operations.extend([ExpressionOpcode::AddUnsignedConstant.operand(), magnitude]);
    } else if offset < 0 {
        operations.extend([
            ExpressionOpcode::UnsignedConstant.operand(),
            magnitude,
            ExpressionOpcode::Subtract.operand(),
        ]);
    }
}

fn record_users(core: &ModuleCore, value: ValueSlot) -> Vec<RecordUse> {
    let mut seen = HashSet::new();
    core.context()
        .use_list_of(value)
        .borrow()
        .iter()
        .filter_map(|edge| {
            let ValueUse::DebugRecord { inst, record } = edge else {
                return None;
            };
            seen.insert((inst, record)).then_some(RecordUse {
                anchor: inst,
                index: record,
            })
        })
        .collect()
}

struct RecordUse {
    anchor: ValueSlot,
    index: usize,
}

pub(crate) fn salvage_debug_info<B: ModuleBrand>(
    edit: &PendingSemanticEdit<'_>,
    plan: DeadInstruction<'_, B, crate::Mutable>,
) {
    let core = edit.core();
    let DeadInstruction { value, replacement } = plan;
    let from = value.slot_trusting_same_module();
    for user in record_users(core, from) {
        let ValueKindData::Instruction(anchor) = &core.context().value_data(user.anchor).kind
        else {
            continue;
        };
        let mut records = anchor.debug_records.write(edit);
        let Some(record @ DebugRecord::Variable(_)) = records.get_mut(user.index) else {
            continue;
        };
        let mut rewritten = record.clone();
        let DebugRecord::Variable(variable) = &mut rewritten else {
            continue;
        };
        let poison = || {
            let slot = value.ty().poison().as_erased().slot_trusting_same_module();
            DebugMetadataOperand::Value(ValueId::from_raw(core.id(), slot))
        };
        if variable
            .address_location()
            .and_then(DebugMetadataOperand::value_slot)
            == Some(from)
            && let Some(expression) = variable.address_expression()
        {
            // Local.cpp::salvageDbgAssignAddress leaves an address alone if
            // the rewrite fails. Erasure then replaces it with poison.
            if let Some(update) = rewrite(edit, &replacement, expression, ExpressionResult::Address)
            {
                variable.set_address(update.value, update.expression);
            } else {
                variable.set_address(poison(), expression);
            }
        }
        if variable.location().value_slot() == Some(from) {
            let expression = variable.expression();
            let result = if variable.kind() == DebugVariableRecordKind::Declare {
                ExpressionResult::Address
            } else {
                ExpressionResult::StackValue
            };
            if let Some(update) = rewrite(edit, &replacement, expression, result) {
                variable.set_location(update.value, update.expression);
            } else {
                variable.set_location(poison(), expression);
            }
        }
        if rewritten != *record {
            anchor.invalidate_match();
            let edge = ValueUse::DebugRecord {
                inst: user.anchor,
                record: user.index,
            };
            record.for_each_value(|value| edit.remove_use(value, edge));
            register_debug_record_uses(user.anchor, user.index, &rewritten, edit);
            *record = rewritten;
        }
    }
}

enum ExpressionResult {
    Address,
    StackValue,
}

struct LocationUpdate {
    value: DebugMetadataOperand<StoredBrand>,
    expression: MetadataId<StoredBrand>,
}

fn rewrite<B: ModuleBrand>(
    edit: &PendingSemanticEdit<'_>,
    replacement: &Salvage<'_, B, impl Capability>,
    expression: MetadataId<StoredBrand>,
    result: ExpressionResult,
) -> Option<LocationUpdate> {
    let core = edit.core();
    let Salvage::Rewrite { base, operations } = replacement else {
        return None;
    };
    let Some(MetadataKind::Specialized(existing)) = core.metadata_get(expression) else {
        return None;
    };
    // DIExpression::prependOpcodes puts stack_value before a fragment and
    // preserves an existing stack_value.
    let mut rewritten = operations.clone();
    let mut stack_value = !operations.is_empty() && matches!(result, ExpressionResult::StackValue);
    let mut cursor = existing.expression_operands();
    while let Some(operation) = cursor.first() {
        let element = operation.element()?;
        let length = expression_operand_size(element);
        let (current, rest) = cursor.split_at_checked(length)?;
        match ExpressionOpcode::from_encoding(element) {
            ExpressionOpcode::Argument => return None,
            ExpressionOpcode::Fragment if stack_value => {
                rewritten.push(ExpressionOpcode::StackValue.operand());
                stack_value = false;
            }
            ExpressionOpcode::StackValue => stack_value = false,
            _ => {}
        }
        rewritten.extend_from_slice(current);
        cursor = rest;
    }
    if stack_value {
        rewritten.push(ExpressionOpcode::StackValue.operand());
    }
    let rewritten = fold_constant_math(&rewritten)?;
    if rewritten.len() > 128 {
        return None;
    }
    let expression = edit.push_specialized(
        SpecializedMetadataNode::new(SpecializedMetadataKind::DiExpression)
            .with_expression_operands(rewritten),
    );
    let value = DebugMetadataOperand::Value(ValueId::from_raw(
        core.id(),
        base.slot_trusting_same_module(),
    ));
    Some(LocationUpdate { value, expression })
}
