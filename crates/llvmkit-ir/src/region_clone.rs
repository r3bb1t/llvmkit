//! Checked same-function cloning of a single-entry computation region.

use crate::publication_cell::PublicationCell;
use std::collections::{HashMap, HashSet};

use super::cfg::{FunctionCfg, kind_successor_ids, replace_successor_with, successor_ids};
use super::dominators::DominatorTree;
use super::function::BlockPlacement;
use super::instr_types::{BranchInstData, BranchKind, Opcode};
use super::instruction::{
    InstructionKindData, build_instruction_value, copy_debug_location, push_instruction,
    register_debug_record_uses, register_instruction_uses, rewrite_operand_cells, state,
};
use super::layout_token::LayoutToken;
use super::metadata::{DebugMetadataOperand, DebugRecord, DebugVariableRecordKind};
use super::support::cfg_update::CfgUpdate;
use super::r#type::TypeSlotAccess;
use super::value::{ValueKindData, ValueSlot, ValueSlotAccess, ValueUse};
use crate::{
    BasicBlock, BlockError, BlockId, Dyn, FunctionView, Instruction, InstructionView, IntValueId,
    IrResult, MetadataAttachmentKind, Module, ModuleBrand, Mutable, Unterminated, Unverified,
    ValueId, ViewIn,
};

/// Branded identities of the newly cloned blocks and instructions.
pub struct ClonedRegion<B: ModuleBrand> {
    blocks: HashMap<BlockId<Dyn, B>, BlockId<Dyn, B>>,
    values: HashMap<ValueId<B>, ValueId<B>>,
}

impl<B: ModuleBrand> ClonedRegion<B> {
    /// Find a cloned block by its original ID.
    pub fn block(&self, original: BlockId<Dyn, B>) -> Option<BlockId<Dyn, B>> {
        self.blocks.get(&original).copied()
    }

    /// Find a cloned instruction by its original ID.
    pub fn instruction(&self, original: ValueId<B>) -> Option<ValueId<B>> {
        self.values.get(&original).copied()
    }
}

/// A checked region clone was refused before allocating any IR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RegionCloneError {
    /// The entry edge is not a direct branch from outside the region.
    #[error("region must have an unconditional branch coming from outside")]
    InvalidEntryEdge,
    /// The selected blocks are not reachable from the selected entry within the region.
    #[error("region is empty or contains blocks disconnected from its entry")]
    DisconnectedRegion,
    /// Another edge enters the region from outside.
    #[error("region has another incoming edge")]
    AdditionalEntryEdge,
    /// The dispatch condition is unavailable at the incoming branch.
    #[error("dispatch condition must dominate the region's incoming branch")]
    ConditionNotDominating,
    /// Instructions outside the region use a definition that requires SSA repair.
    #[error("region value escapes through a use other than an exit phi")]
    EscapingDefinition,
    /// A source instruction requires specialized cloning.
    #[error("region instruction {opcode:?} requires specialized cloning")]
    UnsupportedOpcode {
        /// The first unsupported source opcode in layout order.
        opcode: Opcode,
    },
    /// A source has debug records or attachments requiring a metadata mapper.
    #[error("region has metadata or debug records requiring remapping")]
    MetadataRequiresRemapping,
    /// A block's identity is referenced by a value such as blockaddress.
    #[error("region block has a reference outside ordinary CFG edges")]
    ReferencedBlock,
}

pub(super) fn is_computation(opcode: Opcode) -> bool {
    opcode.is_binary_op()
        || opcode.is_cast()
        || matches!(
            opcode,
            Opcode::Fneg
                | Opcode::Icmp
                | Opcode::Fcmp
                | Opcode::Select
                | Opcode::Freeze
                | Opcode::ExtractValue
                | Opcode::InsertValue
                | Opcode::ExtractElement
                | Opcode::InsertElement
                | Opcode::ShuffleVector
        )
}

struct ValidatedRegion<'m, B: ModuleBrand> {
    blocks: Vec<BasicBlock<'m, Dyn, Unterminated, B>>,
    entry: ValueSlot,
    dispatch: BasicBlock<'m, Dyn, Unterminated, B>,
    branch: ValueSlot,
    condition: ValueSlot,
}

impl<'m, B: ModuleBrand> ValidatedRegion<'m, B> {
    fn new(
        module: &'m Module<B, Unverified>,
        function: FunctionView<'m, B>,
        blocks: &[BlockId<Dyn, B>],
        dispatch: BlockId<Dyn, B>,
        condition: IntValueId<bool, B>,
    ) -> IrResult<Self> {
        let module_ref = module.capability_ref();
        let function = function.as_function();
        let graph = FunctionCfg::from_admitted(function);
        let admit = |block| {
            if graph.contains_block(block)? {
                block.slot_in(module_ref)
            } else {
                Err(BlockError::BlockNotInFunction.into())
            }
        };
        let dispatch_slot = admit(dispatch)?;
        let selected = blocks
            .iter()
            .copied()
            .map(admit)
            .collect::<IrResult<HashSet<_>>>()?;
        let dispatch = module.resolve(dispatch)?.to_block::<Unterminated>();
        let branch = dispatch
            .stored_last_instruction()
            .ok_or(RegionCloneError::InvalidEntryEdge)?;
        let ValueKindData::Instruction(branch_data) = &module_ref
            .value_data(branch.slot_trusting_same_module())
            .kind
        else {
            unreachable!("terminator view");
        };
        let InstructionKindData::Br(branch_kind) = &branch_data.kind else {
            return Err(RegionCloneError::InvalidEntryEdge.into());
        };
        let BranchKind::Unconditional(entry) = *branch_kind.kind.borrow() else {
            return Err(RegionCloneError::InvalidEntryEdge.into());
        };
        if branch.to_erased().stored_use_count() != 0 {
            return Err(crate::IrError::InstructionStillUsed);
        }
        if selected.contains(&dispatch_slot) || !selected.contains(&entry) {
            return Err(RegionCloneError::InvalidEntryEdge.into());
        }
        let condition = condition.resolve_checked(module_ref)?.as_erased();
        condition.require_operand_owner(function.slot_trusting_same_module())?;
        if let Ok(definition) = InstructionView::try_from(condition)
            && (definition.parent_slot().is_none()
                || !DominatorTree::from_admitted(function)
                    .dominates_instruction(&definition, &branch))
        {
            return Err(RegionCloneError::ConditionNotDominating.into());
        }
        if branch
            .metadata_stored()
            .iter()
            .any(|(kind, _)| *kind != MetadataAttachmentKind::Dbg)
        {
            return Err(RegionCloneError::MetadataRequiresRemapping.into());
        }
        let mut reached = HashSet::new();
        let mut work = vec![entry];
        while let Some(block) = work.pop() {
            if reached.insert(block) {
                work.extend(
                    graph
                        .successor_slots(block)
                        .iter()
                        .copied()
                        .filter(|target| selected.contains(target)),
                );
            }
        }
        if reached != selected {
            return Err(RegionCloneError::DisconnectedRegion.into());
        }
        let blocks: Vec<_> = module
            .resolve(function.id())?
            .stored_basic_blocks()
            .filter(|block| selected.contains(&block.slot_trusting_same_module()))
            .map(BasicBlock::retag_termination::<Unterminated>)
            .collect();
        for block in &blocks {
            let slot = block.slot_trusting_same_module();
            if graph.predecessor_slots(slot).iter().any(|predecessor| {
                !(selected.contains(predecessor) || slot == entry && *predecessor == dispatch_slot)
            }) {
                return Err(RegionCloneError::AdditionalEntryEdge.into());
            }
            if module_ref
                .value_data(slot)
                .use_list
                .borrow()
                .iter()
                .any(|edge| !matches!(edge, ValueUse::Instruction(_)))
            {
                return Err(RegionCloneError::ReferencedBlock.into());
            }
            for instruction in block.stored_instructions() {
                let opcode = instruction.opcode();
                if !is_computation(opcode)
                    && !matches!(
                        opcode,
                        Opcode::Phi
                            | Opcode::Br
                            | Opcode::Switch
                            | Opcode::Ret
                            | Opcode::Unreachable
                    )
                {
                    return Err(RegionCloneError::UnsupportedOpcode { opcode }.into());
                }
                if instruction
                    .debug_records_stored()
                    .iter()
                    .any(|record| match record {
                        DebugRecord::Label { .. } => false,
                        DebugRecord::Variable(record) => {
                            record.kind() == DebugVariableRecordKind::Assign
                                || !matches!(record.location(), DebugMetadataOperand::Value(_))
                        }
                    })
                    || instruction
                        .metadata_stored()
                        .iter()
                        .any(|(kind, _)| *kind != MetadataAttachmentKind::Dbg)
                {
                    return Err(RegionCloneError::MetadataRequiresRemapping.into());
                }
                let value = instruction.slot_trusting_same_module();
                for edge in module_ref.value_data(value).use_list.borrow().iter() {
                    let user = match edge {
                        ValueUse::Instruction(user) => user,
                        ValueUse::DebugRecord { inst, .. } => {
                            if instruction_data(module_ref, inst)
                                .parent
                                .get()
                                .is_some_and(|parent| selected.contains(&parent))
                            {
                                continue;
                            }
                            return Err(RegionCloneError::EscapingDefinition.into());
                        }
                        _ => return Err(RegionCloneError::EscapingDefinition.into()),
                    };
                    let ValueKindData::Instruction(user) = &module_ref.value_data(user).kind else {
                        unreachable!("instruction use");
                    };
                    if user
                        .parent
                        .get()
                        .is_some_and(|parent| selected.contains(&parent))
                    {
                        continue;
                    }
                    let InstructionKindData::Phi(phi) = &user.kind else {
                        return Err(RegionCloneError::EscapingDefinition.into());
                    };
                    if phi.incoming.borrow().iter().any(|(incoming, predecessor)| {
                        incoming.get() == value && !selected.contains(predecessor)
                    }) {
                        return Err(RegionCloneError::EscapingDefinition.into());
                    }
                }
            }
        }
        // Every external successor gains a second copy of each incoming
        // from the region. Check the combined growth once per exit PHI.
        let exits: HashSet<_> = selected
            .iter()
            .flat_map(|&source| graph.successor_slots(source).iter().copied())
            .filter(|target| !selected.contains(target))
            .collect();
        for exit in exits {
            for phi in crate::basic_block::block_parameter_phis(module_ref, exit) {
                let incoming = phi.payload.incoming.borrow();
                let extra = incoming
                    .iter()
                    .filter(|(_, source)| selected.contains(source))
                    .count();
                crate::instr_types::HungOffOperands::Phi.require_room(incoming.len(), extra)?;
            }
        }
        Ok(Self {
            blocks,
            entry,
            dispatch,
            branch: branch.slot_trusting_same_module(),
            condition: condition.slot_trusting_same_module(),
        })
    }
}

pub(super) struct RegionSelection<'a, B: ModuleBrand> {
    pub(super) blocks: &'a [BlockId<Dyn, B>],
    pub(super) dispatch: BlockId<Dyn, B>,
    pub(super) condition: IntValueId<bool, B>,
}

pub(super) fn clone_region<'m, B: ModuleBrand>(
    layout: &mut LayoutToken<'m, B>,
    function: FunctionView<'m, B>,
    selection: RegionSelection<'_, B>,
    suffix: &str,
    updates: &mut Vec<CfgUpdate<B>>,
    writer_revision: &core::cell::Cell<u64>,
) -> IrResult<ClonedRegion<B>> {
    let module = layout.module();
    module.core_ref().require_coherent()?;
    let region = ValidatedRegion::new(
        module,
        function,
        selection.blocks,
        selection.dispatch,
        selection.condition,
    )?;
    let function = module.resolve(function.id())?;
    let core = module.core_ref();
    let context = core.context();
    let module_ref = module.capability_ref();
    let mut block_map = HashMap::with_capacity(region.blocks.len());
    let mut value_map = HashMap::new();
    let mut instructions = Vec::new();

    // CloneBasicBlock requests names in block order, with the cloned
    // instructions after their block. A late name conflict must not
    // leave a partially cloned region or consume a suffix.
    let mut names = function.data().symbol_table.local_name_plan();
    let mut planned = Vec::with_capacity(region.blocks.len());
    for source in &region.blocks {
        let name = source.name().map_or_else(String::new, |name| name + suffix);
        let block = names.prepare(&name)?;
        let mut body = Vec::new();
        for instruction in source.stored_instructions() {
            let name = instruction
                .name()
                .map(|name| names.prepare(&(name + suffix)))
                .transpose()?;
            body.push((instruction.slot_trusting_same_module(), name));
        }
        planned.push((source.slot_trusting_same_module(), block, body));
    }

    let mut staged = Vec::with_capacity(region.blocks.len());
    let edit = layout
        .publication_authority()
        .begin_publication(Some(writer_revision))?;
    // CloneBasicBlock (CloneFunction.cpp): clone the payloads and assign
    // fresh identities first. Register uses after the remap pass, so a
    // forward reference never enters an original value's reverse-use list.
    for (source, name, body) in planned {
        let cloned = function.insert_basic_block_unchecked(&edit, BlockPlacement::End, name);
        let cloned_slot = cloned.slot_trusting_same_module();
        block_map.insert(source, cloned_slot);
        for (origin, name) in body {
            let data = context.value_data(origin);
            let ValueKindData::Instruction(payload) = &data.kind else {
                unreachable!("source was validated");
            };
            let id = edit.push_value(build_instruction_value(
                data.ty,
                Some(cloned_slot),
                payload.kind.clone(),
                None,
            ));
            cloned.append_instruction(&edit, id);
            if let Some(name) = name {
                name.publish(&edit, id);
            }
            value_map.insert(origin, id);
            instructions.push((origin, id));
        }
    }

    // RemapInstruction (ValueMapper.cpp) for same-function operands and CFG
    // references. Clone targets have new slots and cannot match any old slot.
    for (origin, cloned) in instructions {
        let payload = instruction_data(module_ref, cloned);
        let operands: HashSet<_> = payload.kind.operand_ids().into_iter().collect();
        for old in operands {
            if let Some(&mapped) = value_map.get(&old) {
                rewrite_operand_cells(&edit, payload, old, mapped);
            }
        }
        let successors: HashSet<_> = kind_successor_ids(&payload.kind).into_iter().collect();
        for old in successors {
            if let Some(&mapped) = block_map.get(&old) {
                replace_successor_with(&edit, payload, old, mapped);
            }
        }
        if let InstructionKindData::Phi(phi) = &payload.kind {
            for (_, predecessor) in phi.incoming.write(&edit).iter_mut() {
                if let Some(&mapped) = block_map.get(predecessor) {
                    *predecessor = mapped;
                }
            }
        }
        register_instruction_uses(&edit, cloned, &payload.kind);
        copy_debug_location(&edit, origin, cloned);
        // Same-function records share their variable, expression and location
        // metadata. Remap their direct value operands as in RemapDbgRecord.
        let records = instruction_data(module_ref, origin).debug_records.borrow();
        let mut copied = payload.debug_records.write(&edit);
        for (index, record) in records.iter().enumerate() {
            let mut record = record.clone();
            let mut operands = Vec::new();
            record.for_each_value(|value| operands.push(value));
            for value in operands {
                if let Some(&mapped) = value_map.get(&value) {
                    record.replace_value_slot(value, mapped);
                }
            }
            register_debug_record_uses(cloned, index, &record, &edit);
            copied.push(record);
        }
    }

    let raw_block = |slot| BlockId::from_raw(module.id(), slot);
    let label = module.label_type().as_type().slot_trusting_same_module();
    for source in &region.blocks {
        let origin = source.slot_trusting_same_module();
        let cloned = block_map[&origin];
        for target in crate::cfg::distinct_successors(successor_ids(source)) {
            let new_target = block_map.get(&target).copied().unwrap_or(target);
            staged.push(CfgUpdate::insert(raw_block(cloned), raw_block(new_target)));
            if new_target != target {
                continue;
            }
            let destination =
                BasicBlock::<Dyn, Unterminated, B>::from_parts(target, module_ref, label);
            for result in destination.instruction_ids() {
                let instruction = instruction_data(module_ref, result);
                let InstructionKindData::Phi(phi) = &instruction.kind else {
                    break;
                };
                let mut incoming = phi.incoming.write(&edit);
                let cloned_values: Vec<_> = incoming
                    .iter()
                    .filter(|(_, source)| *source == origin)
                    .map(|(incoming, _)| {
                        value_map
                            .get(&incoming.get())
                            .copied()
                            .unwrap_or(incoming.get())
                    })
                    .collect();
                if !cloned_values.is_empty() {
                    instruction.invalidate_match();
                }
                for value in cloned_values {
                    incoming.push((PublicationCell::new(value), cloned));
                    edit.add_use(value, ValueUse::Instruction(result));
                }
            }
        }
    }
    let cloned_entry = block_map[&region.entry];
    let dispatch = region.dispatch.slot_trusting_same_module();
    let branch = push_instruction(
        &edit,
        module.void_type().as_type().slot_trusting_same_module(),
        Some(dispatch),
        InstructionKindData::Br(BranchInstData {
            kind: crate::publication_cell::PublicationStorage::new(BranchKind::Conditional {
                cond: crate::publication_cell::PublicationCell::new(region.condition),
                then_bb: cloned_entry,
                else_bb: region.entry,
            }),
        }),
        None,
    );
    copy_debug_location(&edit, region.branch, branch);
    region.dispatch.append_instruction(&edit, branch);
    Instruction::<state::Attached, B>::from_parts(region.branch, module_ref)
        .erase_from_parent_in(&edit);
    staged.push(CfgUpdate::insert(
        raw_block(dispatch),
        raw_block(cloned_entry),
    ));
    edit.complete_cfg_changes(updates, staged);
    let raw_value = |slot| ValueId::from_raw(module.id(), slot);
    Ok(ClonedRegion {
        blocks: block_map
            .into_iter()
            .map(|(old, new)| (raw_block(old), raw_block(new)))
            .collect(),
        values: value_map
            .into_iter()
            .map(|(old, new)| (raw_value(old), raw_value(new)))
            .collect(),
    })
}

fn instruction_data<'m, B: ModuleBrand>(
    module: crate::ModuleRef<'m, B, Mutable>,
    slot: ValueSlot,
) -> &'m super::instruction::InstructionData {
    let ValueKindData::Instruction(instruction) = &module.value_data(slot).kind else {
        unreachable!("validated instruction");
    };
    instruction
}
