//! Validation and insertion of mutually referring phis in an existing CFG.

use super::asm_writer::block_slot_label;
use super::basic_block::require_no_block_parameters;
use super::capability::ReadOnly;
use super::cfg::FunctionCfg;
use super::error::{BlockError, IrError, IrResult, PhiInsertionError};
use super::instruction::{InstructionKindData, InstructionView};
use super::ir_builder::IrBuilder;
use super::layout_token::LayoutToken;
use super::marker::Dyn;
use super::module::ModuleBrand;
use super::pass_context::FunctionView;
use super::phi_check::{
    check_incoming_dominance, check_phi_incoming, check_phi_operand_kind, describe_phi_violation,
    valid_phi_result_type,
};
use super::r#type::{Type, TypeSlot, TypeSlotAccess};
use super::value::{ValueKindData, ValueSlot, ValueSlotAccess};
use super::value_id::{BlockId, ValueId, ViewIn};
use crate::Branded;
use crate::dominators::DominatorTree;

/// A zero-based declaration index within a single phi insertion batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhiBatchIndex(usize);

impl PhiBatchIndex {
    /// Refer to the declaration at `index` in the slice given to
    /// [`FnPatch::insert_phi_batch_erased`](super::pass_context::FnPatch::insert_phi_batch_erased).
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    pub(super) const fn position(self) -> usize {
        self.0
    }
}

/// The value carried by an incoming phi edge.
#[derive(Branded)]
pub enum PhiIncomingValue<B: ModuleBrand> {
    /// A value that already exists in the module.
    ExistingValue(ValueId<B>),
    /// A declaration in this batch, including this phi itself or a later phi.
    BatchPhi(PhiBatchIndex),
}

/// An incoming value and the predecessor edge that carries it.
#[derive(Branded)]
pub struct PhiIncoming<B: ModuleBrand> {
    value: PhiIncomingValue<B>,
    predecessor: BlockId<Dyn, B>,
}

impl<B: ModuleBrand> PhiIncoming<B> {
    /// Describe a value on an incoming edge from `predecessor`.
    pub const fn new(value: PhiIncomingValue<B>, predecessor: BlockId<Dyn, B>) -> Self {
        Self { value, predecessor }
    }
}

/// One phi to create in an existing block during a body edit.
pub struct PhiInsertion<'edit, B: ModuleBrand> {
    block: BlockId<Dyn, B>,
    result_type: Type<'edit, B, ReadOnly>,
    name: String,
    incoming: Vec<PhiIncoming<B>>,
    debug_location: PhiDebugLocation,
}

#[derive(Clone, Copy)]
enum PhiDebugLocation {
    Unknown,
    FirstNonPhi,
}

impl<'edit, B: ModuleBrand> PhiInsertion<'edit, B> {
    /// Specify a phi and its incoming edges in the order to emit them.
    pub fn new<Name: Into<String>>(
        block: BlockId<Dyn, B>,
        result_type: Type<'edit, B, ReadOnly>,
        name: Name,
        incoming: Vec<PhiIncoming<B>>,
    ) -> Self {
        Self {
            block,
            result_type,
            name: name.into(),
            incoming,
            debug_location: PhiDebugLocation::Unknown,
        }
    }

    pub(super) fn with_debug_location_from_body(mut self) -> Self {
        self.debug_location = PhiDebugLocation::FirstNonPhi;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operand {
    Existing {
        slot: ValueSlot,
        block: Option<ValueSlot>,
        ty: TypeSlot,
    },
    Planned {
        index: PhiBatchIndex,
        block: ValueSlot,
        ty: TypeSlot,
    },
}

impl Operand {
    fn ty(self) -> TypeSlot {
        match self {
            Self::Existing { ty, .. } | Self::Planned { ty, .. } => ty,
        }
    }
}

struct ValidatedPhi {
    block: ValueSlot,
    ty: TypeSlot,
    incoming: Vec<(Operand, ValueSlot)>,
}

pub(super) fn insert_phi_batch<'edit, 'ctx: 'edit, B: ModuleBrand>(
    layout: &mut LayoutToken<'ctx, B>,
    function: FunctionView<'edit, B>,
    declarations: &[PhiInsertion<'edit, B>],
    writer_revision: &core::cell::Cell<u64>,
) -> IrResult<Vec<ValueId<B>>> {
    layout.admit(function.module().id())?;
    let module = layout.module();
    module.core_ref().require_coherent()?;
    if declarations.is_empty() {
        return Ok(Vec::new());
    }
    let owner = function.as_function().slot_trusting_same_module();
    let module_ref = module.capability_ref();
    let cfg = FunctionCfg::from_admitted(function.as_function());
    let dominators = DominatorTree::from_admitted(function.as_function());
    let mut validated = Vec::with_capacity(declarations.len());

    // Validate types and target blocks first so forward references can use the
    // exact same type and ownership checks as references to earlier phis.
    for declaration in declarations {
        let block = declaration.block.slot_in(module_ref)?;
        if !cfg.contains_block(declaration.block)? {
            return Err(BlockError::BlockNotInFunction.into());
        }
        require_no_block_parameters(module_ref, block)?;
        let result_type = declaration.result_type;
        let ty = result_type.slot_in(module.id())?;
        if !valid_phi_result_type(result_type) {
            return Err(PhiInsertionError::InvalidResultType {
                result_type: result_type.rendered(),
            }
            .into());
        }
        validated.push(ValidatedPhi {
            block,
            ty,
            incoming: Vec::new(),
        });
    }

    for (index, declaration) in declarations.iter().enumerate() {
        let target = &validated[index];
        crate::instr_types::HungOffOperands::Phi.require_room(0, declaration.incoming.len())?;
        let mut incoming = Vec::with_capacity(declaration.incoming.len());
        for edge in &declaration.incoming {
            let predecessor = edge.predecessor.slot_in(module_ref)?;
            let operand = match edge.value {
                PhiIncomingValue::ExistingValue(id) => {
                    let value = id.resolve_checked(module_ref)?;
                    value.require_operand_owner(owner)?;
                    let block = match InstructionView::try_from(value) {
                        Ok(instruction) => Some(
                            instruction
                                .parent_slot()
                                .ok_or(IrError::InstructionHasNoParent)?,
                        ),
                        Err(_) => None,
                    };
                    Operand::Existing {
                        slot: value.slot_trusting_same_module(),
                        block,
                        ty: value.ty().slot_trusting_same_module(),
                    }
                }
                PhiIncomingValue::BatchPhi(index) => {
                    let phi =
                        validated
                            .get(index.0)
                            .ok_or(PhiInsertionError::UnknownReference {
                                index: index.0,
                                count: declarations.len(),
                            })?;
                    Operand::Planned {
                        index,
                        block: phi.block,
                        ty: phi.ty,
                    }
                }
            };
            incoming.push((operand, predecessor));
        }

        if let Err(violation) = check_phi_incoming(
            target.ty,
            &incoming,
            cfg.predecessor_slots(target.block),
            &Operand::ty,
        ) {
            return Err(describe_phi_violation(violation, target.ty, module.module_ref()).into());
        }

        for &(operand, predecessor) in &incoming {
            if let Operand::Existing { slot, .. } = operand {
                check_phi_operand_kind(module_ref, slot)?;
            }
            match operand {
                Operand::Existing { block: None, .. } => {}
                Operand::Existing {
                    slot,
                    block: Some(block),
                    ..
                } => check_incoming_dominance(
                    &dominators,
                    module_ref,
                    slot,
                    block,
                    predecessor,
                    target.block,
                )?,
                Operand::Planned { block, .. } => {
                    if !dominators.dominates_planned_phi_incoming(block, predecessor) {
                        return Err(IrError::PhiIncomingNotDominating {
                            value_block: block_slot_label(module_ref, block),
                            pred_block: block_slot_label(module_ref, predecessor),
                        });
                    }
                }
            }
        }
        validated[index].incoming = incoming;
    }

    // QueuePhiNode prepends each declaration. Allocate the results in that
    // order, then wire their operands. No caller can observe an open phi.
    let builder = IrBuilder::new(layout);
    let label = module.label_type().as_type().slot_trusting_same_module();
    let names = function
        .as_function()
        .data()
        .symbol_table
        .prepare_local_names(
            declarations
                .iter()
                .map(|declaration| declaration.name.as_str()),
        )?;
    let edit = builder
        .publication_authority()
        .begin_publication(Some(writer_revision))?;
    let values: Vec<_> = validated
        .iter()
        .zip(declarations)
        .zip(names)
        .map(|((phi, declaration), name)| {
            let value = builder.prepend_phi_in_block(&edit, phi.block, phi.ty, name);
            if matches!(declaration.debug_location, PhiDebugLocation::FirstNonPhi) {
                let block = crate::BasicBlock::<Dyn, crate::Terminated, B>::from_parts(
                    phi.block, module_ref, label,
                );
                if let Some(first) = block
                    .stored_instructions()
                    .find(|view| !matches!(view.kind(), Some(crate::InstructionKind::Phi(_))))
                {
                    crate::instruction::copy_debug_location(
                        &edit,
                        first.slot_trusting_same_module(),
                        value.slot_trusting_same_module(),
                    );
                }
            }
            value
        })
        .collect();
    for (phi, value) in validated.into_iter().zip(&values) {
        let result = value.slot_trusting_same_module();
        let ValueKindData::Instruction(instruction) = &value.data().kind else {
            unreachable!("the phi builder creates an instruction");
        };
        let InstructionKindData::Phi(payload) = &instruction.kind else {
            unreachable!("the phi builder creates a phi payload");
        };
        for (operand, predecessor) in phi.incoming {
            let slot = match operand {
                Operand::Existing { slot, .. } => slot,
                // Every index was checked against the declaration slice, from
                // which values was built without skipping any declarations.
                Operand::Planned { index, .. } => values[index.0].slot_trusting_same_module(),
            };
            edit.append_checked_phi_incoming(payload, result, slot, predecessor);
        }
    }
    edit.complete();
    Ok(values.into_iter().map(|value| value.id()).collect())
}
