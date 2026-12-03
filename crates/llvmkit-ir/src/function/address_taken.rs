//! Shared `Function::hasAddressTaken` checks from `IR/Function.cpp`.

use std::collections::HashSet;

use crate::abstract_call_site::callback_callee_indices;
use crate::analysis::value_tracking::speculation::is_assume_like_intrinsic;
use crate::constant::{ConstantData, ConstantExprOpcode};
use crate::instr_types::{CallBaseParts, CastOpcode, Opcode, OperandBundleTag};
use crate::instruction::{InstructionKindData, InstructionView};
use crate::module::ModuleRef;
use crate::value::{ValueKindData, ValueSlot, ValueSlotAccess};
use crate::{Dyn, FunctionValue, IrResult, ModuleBrand, ReadOnly};

/// The two upstream policies used by the verifier and the eager call graph.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AddressTakenQuery {
    IntrinsicVerifier,
    CallGraph,
}

/// Both callers ignore assume-like uses, count `llvm.used` references and
/// require the callee signature to match. The call graph exempts callback
/// arguments, while the verifier exempts ARC attached-call bundle operands.
pub(crate) fn address_is_taken<B: ModuleBrand>(
    function: FunctionValue<'_, Dyn, B, ReadOnly>,
    query: AddressTakenQuery,
) -> IrResult<bool> {
    let module: ModuleRef<'_, B, ReadOnly> = function.module().into();
    let context = module.context();
    let function_slot = function.slot_trusting_same_module();
    // The reverse use list names a user. Inspect each of its matching operand
    // roles once, even if it uses this function as both callee and argument.
    let mut visited = HashSet::new();
    let edges = context.use_list_of(function_slot).borrow().to_vec();
    for user in edges.into_iter().filter_map(|edge| edge.user()) {
        if !visited.insert(user) {
            continue;
        }
        let data = context.value_data(user);
        let call = match &data.kind {
            ValueKindData::Instruction(instruction) => {
                CallBaseParts::of(context, &instruction.kind)
            }
            _ => None,
        };
        let Some(call) = call else {
            if query == AddressTakenQuery::CallGraph
                && constant_cast_used_as_callback(module, user)?
            {
                continue;
            }
            let pointer_cast = match &data.kind {
                ValueKindData::Instruction(instruction) => matches!(
                    &instruction.kind,
                    InstructionKindData::Cast(cast)
                        if matches!(cast.kind, CastOpcode::BitCast | CastOpcode::AddrSpaceCast)
                ),
                ValueKindData::Constant(ConstantData::Expr(expr)) => matches!(
                    expr.opcode,
                    ConstantExprOpcode::BitCast | ConstantExprOpcode::AddrSpaceCast
                ),
                _ => false,
            };
            if pointer_cast
                && data
                    .use_list
                    .borrow()
                    .iter()
                    .filter_map(|edge| edge.user())
                    .all(|user| {
                        matches!(&context.value_data(user).kind,
                            ValueKindData::Instruction(instruction)
                                if matches!(instruction.kind, InstructionKindData::Call(_)))
                            && is_assume_like_intrinsic(
                                &InstructionView::<B, ReadOnly>::from_parts(user, module),
                            )
                    })
            {
                continue;
            }
            return Ok(true);
        };

        let names_function = |operand| context.use_edge_target(operand) == function_slot;
        let callbacks = match query {
            AddressTakenQuery::CallGraph => callback_callee_indices(call, module)?,
            AddressTakenQuery::IntrinsicVerifier => Vec::new(),
        };
        if call.opcode == Opcode::Call
            && is_assume_like_intrinsic(&InstructionView::<B, ReadOnly>::from_parts(user, module))
        {
            continue;
        }
        if (names_function(call.callee) && call.called_function(module).is_none())
            || call.args.iter().enumerate().any(|(index, operand)| {
                names_function(operand.get()) && !callbacks.contains(&index)
            })
            || call.operand_bundles.iter().any(|bundle| {
                !(query == AddressTakenQuery::IntrinsicVerifier
                    && bundle.tag() == &OperandBundleTag::ClangArcAttachedCall)
                    && bundle.inputs().any(names_function)
            })
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The `AbstractCallSite` constructor looks through a constant cast with
/// a single LLVM use. Only the matching argument role qualifies.
fn constant_cast_used_as_callback<B: ModuleBrand>(
    module: ModuleRef<'_, B, ReadOnly>,
    cast: ValueSlot,
) -> IrResult<bool> {
    let context = module.context();
    let data = context.value_data(cast);
    if !matches!(&data.kind, ValueKindData::Constant(ConstantData::Expr(expr)) if expr.opcode.is_cast())
    {
        return Ok(false);
    }
    let edges = data.use_list.borrow();
    let mut users = edges.iter().filter_map(|edge| edge.user());
    let Some(user) = users.next().filter(|_| users.next().is_none()) else {
        return Ok(false);
    };
    let ValueKindData::Instruction(instruction) = &context.value_data(user).kind else {
        return Ok(false);
    };
    let Some(call) = CallBaseParts::of(context, &instruction.kind) else {
        return Ok(false);
    };
    Ok(callback_callee_indices(call, module)?
        .into_iter()
        .any(|index| call.args[index].get() == cast))
}
