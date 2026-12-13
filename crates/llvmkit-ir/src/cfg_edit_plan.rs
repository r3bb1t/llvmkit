//! Project and validate a CFG edit before allocating or changing IR.

use crate::publication_cell::PublicationCell;
use core::cell::Cell;
use core::marker::PhantomData;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::cfg::{FunctionCfg, instruction_successor_ids};
use crate::dominators::{BlockDominance, compute_block_dominance, edge_dominates};
use crate::function::BlockPlacement;
use crate::instr_types::{BranchInstData, BranchKind, SwitchInstData};
use crate::instruction::{
    InstructionKindData, TargetDependencies, TerminatorMatch, copy_debug_location,
    push_instruction, state,
};
use crate::layout_token::LayoutToken;
use crate::phi_check::check_phi_operand_kind;
use crate::support::cfg_update::CfgUpdate;
use crate::r#type::TypeSlotAccess;
use crate::value::{ValueKindData, ValueSlot, ValueSlotAccess, ValueUse};
use crate::{
    BasicBlock, BlockError, BlockId, Branded, Capability, ComputationTarget, ConstantIntValue, Dyn,
    FunctionView, Instruction, InstructionView, IntDyn, IntValueId, IrError, IrResult,
    MetadataAttachmentKind, Module, ModuleBrand, ReplaceableTerminator, TerminatorKind, Unverified,
    ValueId, VerifiedRead, ViewIn,
};

/// A copyable edge target reserved by a particular CFG plan.
#[derive(Branded)]
#[branded(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlannedBlock<B: ModuleBrand> {
    plan: u64,
    position: usize,
    brand: PhantomData<fn(B) -> B>,
}

/// A reservation that can be given a terminator once.
///
/// Use [`Self::id`] to refer to the block from edges before its terminator
/// is known.
#[derive(Branded)]
#[branded(Debug)]
#[must_use = "pass the reservation to CfgEditPlan::terminate_block"]
pub struct UnterminatedPlannedBlock<B: ModuleBrand> {
    id: PlannedBlock<B>,
}

impl<B: ModuleBrand> UnterminatedPlannedBlock<B> {
    /// The copyable identity for edges targeting this block.
    pub fn id(&self) -> PlannedBlock<B> {
        self.id
    }
}

/// A reservation passed to the wrong CFG plan.
#[derive(Branded, thiserror::Error)]
#[branded(Debug)]
#[error("block reservation belongs to another CFG plan")]
pub struct ForeignBlockReservation<B: ModuleBrand> {
    reservation: UnterminatedPlannedBlock<B>,
}

impl<B: ModuleBrand> ForeignBlockReservation<B> {
    /// Recover the reservation to use it with its own plan.
    pub fn into_reservation(self) -> UnterminatedPlannedBlock<B> {
        self.reservation
    }
}

impl<B: ModuleBrand> From<ForeignBlockReservation<B>> for IrError {
    fn from(_: ForeignBlockReservation<B>) -> Self {
        CfgPlanError::ForeignPlannedBlock.into()
    }
}

/// A planned successor and the values it carries to existing PHIs.
#[derive(Branded)]
#[branded(Debug)]
pub enum CfgEdgeTarget<B: ModuleBrand> {
    /// An existing block and its incoming values in PHI order.
    Existing {
        /// Destination in the function being edited.
        block: BlockId<Dyn, B>,
        /// One incoming value per existing PHI.
        incoming: Vec<ValueId<B>>,
    },
    /// A block reserved by this plan. New blocks have no PHIs.
    Planned(PlannedBlock<B>),
}

/// Placement of a new block relative to the function's existing layout.
#[derive(Branded)]
#[branded(Debug, Clone, Copy)]
pub enum CfgBlockPlacement<B: ModuleBrand> {
    /// Append to the function.
    End,
    /// Insert before a non-entry block of the function.
    Before(BlockId<Dyn, B>),
    /// Insert after a block of the function.
    After(BlockId<Dyn, B>),
}

/// A case of a planned switch.
#[derive(Branded)]
#[branded(Debug)]
pub struct CfgSwitchCase<B: ModuleBrand> {
    value: ValueId<B>,
    destination: CfgEdgeTarget<B>,
}

impl<B: ModuleBrand> CfgSwitchCase<B> {
    /// Describe a case. Its value must be an integer constant of the condition's type.
    pub fn new<C: Capability>(
        value: ConstantIntValue<'_, IntDyn, B, C>,
        destination: CfgEdgeTarget<B>,
    ) -> Self {
        Self {
            value: value.as_erased().id(),
            destination,
        }
    }
}

/// A complete terminator to install through the checked CFG plan.
pub enum CfgTerminator<B: ModuleBrand> {
    /// An unconditional branch.
    Branch(CfgEdgeTarget<B>),
    /// A conditional branch with a scalar `i1` condition.
    Conditional {
        /// The branch condition.
        condition: IntValueId<bool, B>,
        /// Destination when true.
        then_target: CfgEdgeTarget<B>,
        /// Destination when false.
        else_target: CfgEdgeTarget<B>,
    },
    /// A switch on a scalar integer with dynamically checked width.
    Switch {
        /// The switch condition.
        condition: IntValueId<IntDyn, B>,
        /// Destination for values outside the cases.
        default: CfgEdgeTarget<B>,
        /// Cases in instruction order.
        cases: Vec<CfgSwitchCase<B>>,
    },
}

struct BlockDeclaration<B: ModuleBrand> {
    name: String,
    placement: CfgBlockPlacement<B>,
    terminator: Option<CfgTerminator<B>>,
}

struct TerminatorReplacement<B: ModuleBrand> {
    expected: ValueId<B>,
    parent: BlockId<Dyn, B>,
    observed: Option<TerminatorMatch>,
    terminator: CfgTerminator<B>,
}

/// An owned description of a set of block additions and terminator changes.
/// A plan is consumed by [`FnReshape::apply_cfg_edit`](crate::FnReshape::apply_cfg_edit).
pub struct CfgEditPlan<B: ModuleBrand> {
    identity: u64,
    blocks: Vec<BlockDeclaration<B>>,
    replacements: Vec<TerminatorReplacement<B>>,
    removals: Vec<BlockId<Dyn, B>>,
    dependencies: TargetDependencies<B>,
}

/// Every process-wide CFG plan identifier has already been issued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("CFG plan identifiers exhausted")]
pub struct CfgPlanIdentityExhausted;

impl From<CfgPlanIdentityExhausted> for IrError {
    fn from(error: CfgPlanIdentityExhausted) -> Self {
        CfgPlanError::IdentityExhausted(error).into()
    }
}

fn reserve_identity(counter: &AtomicU64) -> Result<u64, CfgPlanIdentityExhausted> {
    counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .map_err(|_| CfgPlanIdentityExhausted)
}

impl<B: ModuleBrand> CfgEditPlan<B> {
    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty() && self.replacements.is_empty() && self.removals.is_empty()
    }

    /// Start a fresh edit. Reservation identities never wrap, even after
    /// dropping or applying the plan that issued them.
    pub fn new() -> Result<Self, CfgPlanIdentityExhausted> {
        static NEXT_PLAN: AtomicU64 = AtomicU64::new(0);
        Ok(Self {
            identity: reserve_identity(&NEXT_PLAN)?,
            blocks: Vec::new(),
            replacements: Vec::new(),
            removals: Vec::new(),
            dependencies: TargetDependencies::new(),
        })
    }

    /// Require a matched computation and its transitive premises when the
    /// editor applies this plan. A changed operand, placement or attachment
    /// expires the match even if the terminator itself is unchanged.
    #[must_use]
    pub fn depending_on(mut self, target: ComputationTarget<B>) -> Self {
        self.dependencies.include(target);
        self
    }

    /// Retain the IR revision that supplied a verified analysis. The
    /// editor checks the owner and revision before applying any changes.
    /// Each call adds a prerequisite, so a newer read cannot refresh an
    /// older premise. External analysis settings remain the caller's concern.
    pub fn with_analysis(mut self, read: VerifiedRead<'_, B>) -> IrResult<Self> {
        self.dependencies
            .include_analysis(read, CfgPlanError::StalePremise)?;
        Ok(self)
    }

    /// Reserve a block's identity before describing edges, including cycles.
    pub fn reserve_block(
        &mut self,
        placement: CfgBlockPlacement<B>,
        name: impl Into<String>,
    ) -> UnterminatedPlannedBlock<B> {
        let block = PlannedBlock {
            plan: self.identity,
            position: self.blocks.len(),
            brand: PhantomData,
        };
        self.blocks.push(BlockDeclaration {
            name: name.into(),
            placement,
            terminator: None,
        });
        UnterminatedPlannedBlock { id: block }
    }

    /// Consume the reservation and provide the new block's terminator.
    pub fn terminate_block(
        &mut self,
        reservation: UnterminatedPlannedBlock<B>,
        terminator: CfgTerminator<B>,
    ) -> Result<(), ForeignBlockReservation<B>> {
        let block = reservation.id;
        if block.plan != self.identity {
            return Err(ForeignBlockReservation { reservation });
        }
        self.blocks[block.position].terminator = Some(terminator);
        Ok(())
    }

    /// Replace the observed branch or switch. Application rejects a terminator
    /// that has moved or changed since this request, including changes to
    /// reachable debug metadata, even if a later edit restored the old value.
    pub fn replace_terminator<C: Capability>(
        &mut self,
        expected: ReplaceableTerminator<'_, B, C>,
        terminator: CfgTerminator<B>,
    ) {
        let observed = expected.observe_match();
        let placed = expected.placed();
        let expected = placed.instruction();
        self.replacements.push(TerminatorReplacement {
            expected: expected.to_erased().id(),
            parent: placed.block(),
            observed,
            terminator,
        });
    }

    /// Remove a block with no incoming edge from a retained block and no
    /// surviving references. The entry block and EH pads are ineligible.
    pub fn remove_dead_block(&mut self, block: BlockId<Dyn, B>) {
        self.removals.push(block);
    }
}

/// The block identities created by applying a CFG edit.
pub struct CfgEditResult<B: ModuleBrand> {
    identity: u64,
    blocks: Vec<BlockId<Dyn, B>>,
}

impl<B: ModuleBrand> CfgEditResult<B> {
    /// Get the block created for this reservation, if it belongs to this edit.
    pub fn block(&self, planned: PlannedBlock<B>) -> Option<BlockId<Dyn, B>> {
        (planned.plan == self.identity).then(|| self.blocks[planned.position])
    }
}

/// A CFG plan that failed creation or validation before editing the function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum CfgPlanError {
    /// The plan could not obtain a new identity.
    #[error(transparent)]
    IdentityExhausted(CfgPlanIdentityExhausted),
    /// A block is modified or used as an insertion anchor after it was scheduled for removal.
    #[error("CFG plan edits or refers to a block scheduled for removal")]
    RemovedBlock,
    /// A retained edge, value, or metadata node still references a removed block or instruction.
    #[error("CFG plan cannot remove a block with a surviving reference")]
    LiveBlockReference,
    /// A block's EH or debug information requires a specialized deletion.
    #[error("removing this block requires EH or debug record repair")]
    UnsupportedBlockRemoval,
    /// The block belongs to another plan.
    #[error("block reservation belongs to another CFG plan")]
    ForeignPlannedBlock,
    /// A reservation is missing its terminator.
    #[error("planned block has no terminator")]
    UnterminatedBlock,
    /// Two edits try to install a terminator in the same block.
    #[error("multiple terminators specified for the same block")]
    RepeatedTerminator,
    /// The observed terminator moved or its payload changed.
    #[error("expected terminator or its successor occurrences changed")]
    StaleTerminator,
    /// A computation or analysis required by the plan no longer matches.
    #[error("a CFG plan prerequisite no longer holds")]
    StalePremise,
    /// Only ordinary branch and switch terminators can be replaced.
    #[error("CFG plan can replace only an ordinary branch or switch")]
    UnsupportedTerminator,
    /// The existing terminator has attachments other than a debug location.
    #[error("existing terminator has attachments that require metadata remapping")]
    TerminatorMetadata,
    /// The plan targets, removes, or would place a block before the entry.
    #[error("CFG plan must preserve the predecessor-free entry block")]
    EntryBlock,
    /// An ordinary branch or switch cannot transfer control to an EH pad.
    #[error("an ordinary edge cannot enter an exception handling pad")]
    ExceptionHandlingTarget,
    /// A switch condition and case value have different integer types.
    #[error("switch case type differs from its condition type")]
    SwitchCaseType,
    /// Two cases have the same constant value.
    #[error("switch case value is repeated")]
    RepeatedSwitchCase,
    /// Parallel edges from a source disagree about a PHI incoming.
    #[error("parallel edges carry different values to the same phi")]
    InconsistentIncoming,
    /// A PHI would lose its last incoming.
    #[error("CFG plan would leave an existing phi without incoming values")]
    EmptyPhi,
    /// An existing or newly introduced use lacks a dominating definition.
    #[error("a value does not dominate its use in the planned CFG")]
    UseNotDominated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Block {
    Existing(ValueSlot),
    Planned(usize),
}

enum Terminator {
    Branch(Block),
    Conditional {
        condition: ValueSlot,
        then_target: Block,
        else_target: Block,
    },
    Switch {
        condition: ValueSlot,
        default: Block,
        cases: Vec<SwitchCase>,
    },
}

struct SwitchCase {
    value: ValueSlot,
    destination: Block,
}

enum BlockEntry {
    Ordinary(Vec<ValueSlot>),
    ExceptionPad,
}

struct RewrittenPhi {
    instruction: ValueSlot,
    incoming: Vec<(ValueSlot, Block)>,
}

struct Projection {
    successors: HashMap<Block, Vec<Block>>,
    predecessors: HashMap<Block, Vec<Block>>,
    terminators: HashMap<Block, Terminator>,
    phi_incoming: HashMap<ValueSlot, Vec<(ValueSlot, Block)>>,
    entries: HashMap<Block, BlockEntry>,
}

impl Projection {
    fn edge<'m, B: ModuleBrand>(
        &mut self,
        validation: &Validation<'m, B>,
        source: Block,
        destination: CfgEdgeTarget<B>,
    ) -> IrResult<Block> {
        let (target, incoming) = match destination {
            CfgEdgeTarget::Existing { block, incoming } => {
                (Block::Existing(validation.block(block)?), incoming)
            }
            CfgEdgeTarget::Planned(block) => {
                if block.plan != validation.identity {
                    return Err(CfgPlanError::ForeignPlannedBlock.into());
                }
                (Block::Planned(block.position), Vec::new())
            }
        };
        if target == validation.entry {
            return Err(CfgPlanError::EntryBlock.into());
        }
        if let Block::Existing(slot) = target
            && validation.removed.contains(&slot)
        {
            return Err(CfgPlanError::RemovedBlock.into());
        }
        let phis = match self.entries.get(&target) {
            Some(BlockEntry::ExceptionPad) => {
                return Err(CfgPlanError::ExceptionHandlingTarget.into());
            }
            Some(BlockEntry::Ordinary(phis)) => phis.as_slice(),
            None => &[],
        };
        if phis.len() != incoming.len() {
            return Err(IrError::PhiArgArityMismatch {
                expected: phis.len(),
                got: incoming.len(),
            });
        }
        for (&phi, incoming) in phis.iter().zip(incoming) {
            let value = validation.value(incoming)?;
            let module = validation.module.capability_ref();
            let expected = module.value_data(phi).ty;
            let actual = module.value_data(value).ty;
            if expected != actual {
                return Err(IrError::TypeIdentityMismatch {
                    expected: crate::Type::new(expected, module).rendered(),
                    got: crate::Type::new(actual, module).rendered(),
                });
            }
            let entries = self.phi_incoming.entry(phi).or_default();
            if entries
                .iter()
                .any(|&(old, predecessor)| predecessor == source && old != value)
            {
                return Err(CfgPlanError::InconsistentIncoming.into());
            }
            crate::instr_types::HungOffOperands::Phi.require_room(entries.len(), 1)?;
            entries.push((value, source));
        }
        self.successors.entry(source).or_default().push(target);
        self.predecessors.entry(target).or_default().push(source);
        Ok(target)
    }

    fn terminate<B: ModuleBrand>(
        &mut self,
        validation: &Validation<'_, B>,
        source: Block,
        plan: CfgTerminator<B>,
    ) -> IrResult<()> {
        let module = validation.module.capability_ref();
        let terminator = match plan {
            CfgTerminator::Branch(destination) => {
                Terminator::Branch(self.edge(validation, source, destination)?)
            }
            CfgTerminator::Conditional {
                condition,
                then_target,
                else_target,
            } => {
                let condition = condition.resolve_checked(module)?;
                Terminator::Conditional {
                    condition: validation.value(condition.as_erased().id())?,
                    then_target: self.edge(validation, source, then_target)?,
                    else_target: self.edge(validation, source, else_target)?,
                }
            }
            CfgTerminator::Switch {
                condition,
                default,
                cases,
            } => {
                let condition = condition.resolve_checked(module)?;
                let value = validation.value(condition.as_erased().id())?;
                let default = self.edge(validation, source, default)?;
                let mut seen = HashSet::new();
                crate::instr_types::HungOffOperands::Switch.require_room(0, cases.len())?;
                let mut resolved_cases = Vec::with_capacity(cases.len());
                for case in cases {
                    let case_value = case.value.slot_in(module)?;
                    if module.value_data(value).ty != module.value_data(case_value).ty {
                        return Err(CfgPlanError::SwitchCaseType.into());
                    }
                    if !seen.insert(case_value) {
                        return Err(CfgPlanError::RepeatedSwitchCase.into());
                    }
                    resolved_cases.push(SwitchCase {
                        value: case_value,
                        destination: self.edge(validation, source, case.destination)?,
                    });
                }
                Terminator::Switch {
                    condition: value,
                    default,
                    cases: resolved_cases,
                }
            }
        };
        self.terminators.insert(source, terminator);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Definition {
    block: Block,
    order: usize,
    invoke_normal: Option<Block>,
}

enum UseSite {
    Instruction { block: Block, order: usize },
    Incoming { predecessor: Block, target: Block },
}

struct Validation<'m, B: ModuleBrand> {
    module: &'m Module<B, Unverified>,
    function: FunctionView<'m, B>,
    cfg: FunctionCfg<'m, B>,
    identity: u64,
    entry: Block,
    removed: HashSet<ValueSlot>,
}

impl<B: ModuleBrand> Validation<'_, B> {
    fn block(&self, id: BlockId<Dyn, B>) -> IrResult<ValueSlot> {
        if !self.cfg.contains_block(id)? {
            return Err(BlockError::BlockNotInFunction.into());
        }
        id.slot_in(self.module.capability_ref())
    }

    fn value(&self, id: ValueId<B>) -> IrResult<ValueSlot> {
        let module = self.module.capability_ref();
        let value = id.resolve_checked(module)?;
        let slot = value.slot_trusting_same_module();
        check_phi_operand_kind(module, slot)?;
        let function = self.function.as_function().slot_trusting_same_module();
        value.require_operand_owner(function)?;
        Ok(slot)
    }
}

fn check_use(
    dominance: &BlockDominance<Block>,
    predecessors: &HashMap<Block, Vec<Block>>,
    definition: Definition,
    site: UseSite,
) -> IrResult<()> {
    let use_block = match site {
        UseSite::Instruction { block, .. } => block,
        UseSite::Incoming { predecessor, .. } => predecessor,
    };
    if !dominance.reachable.contains(&use_block) {
        return Ok(());
    }
    if !dominance.reachable.contains(&definition.block) {
        return Err(CfgPlanError::UseNotDominated.into());
    }
    let dominates = if let Some(normal) = definition.invoke_normal {
        // DominatorTree::dominates(Value, Use) and its BasicBlockEdge overload
        // (Dominators.cpp). The normal edge defines the invoke result.
        matches!(site, UseSite::Incoming { predecessor, target } if predecessor == definition.block && target == normal)
            || edge_dominates(
                definition.block,
                normal,
                use_block,
                predecessors.get(&normal).map_or(&[], Vec::as_slice),
                |definition, use_block| dominance.dominates(definition, use_block),
            )
    } else if definition.block != use_block {
        dominance.dominates(definition.block, use_block)
    } else {
        match site {
            UseSite::Instruction { order, .. } => definition.order < order,
            UseSite::Incoming { .. } => true,
        }
    };
    if dominates {
        Ok(())
    } else {
        Err(CfgPlanError::UseNotDominated.into())
    }
}

struct ValidatedBlock {
    name: String,
    placement: BlockPlacement,
}

struct ValidatedEdit {
    identity: u64,
    blocks: Vec<ValidatedBlock>,
    terminators: Vec<(Block, Terminator)>,
    phis: Vec<RewrittenPhi>,
    removals: Vec<ValueSlot>,
}

impl<B: ModuleBrand> CfgEditPlan<B> {
    fn validate(self, validation: &Validation<'_, B>) -> IrResult<ValidatedEdit> {
        let module = validation.module.capability_ref();
        let function = validation.function;
        let cfg = &validation.cfg;
        let mut projection = Projection {
            successors: HashMap::new(),
            predecessors: HashMap::new(),
            terminators: HashMap::new(),
            phi_incoming: HashMap::new(),
            entries: HashMap::new(),
        };
        let mut replacements = HashMap::new();
        for replacement in self.replacements {
            let value = replacement.expected.resolve_checked(module)?;
            let instruction =
                InstructionView::try_from(value).map_err(|_| CfgPlanError::StaleTerminator)?;
            let parent = instruction
                .stored_parent()
                .ok_or(CfgPlanError::StaleTerminator)?;
            if replacement.parent != parent
                || !replacement
                    .observed
                    .as_ref()
                    .is_some_and(TerminatorMatch::is_current)
            {
                return Err(CfgPlanError::StaleTerminator.into());
            }
            let block = validation.block(parent)?;
            if validation.removed.contains(&block) {
                return Err(CfgPlanError::RemovedBlock.into());
            }
            let block_handle = parent
                .resolve_checked(module)?
                .to_block::<crate::Terminated>();
            if block_handle
                .stored_last_instruction()
                .is_none_or(|current| current.to_erased().id() != replacement.expected)
            {
                return Err(CfgPlanError::StaleTerminator.into());
            }
            if !matches!(
                instruction.terminator_kind(),
                Some(TerminatorKind::Br(_) | TerminatorKind::Switch(_))
            ) {
                return Err(CfgPlanError::UnsupportedTerminator.into());
            }
            if instruction.to_erased().stored_use_count() != 0 {
                return Err(crate::IrError::InstructionStillUsed);
            }
            if instruction
                .metadata_stored()
                .iter()
                .any(|(kind, _)| *kind != MetadataAttachmentKind::Dbg)
            {
                return Err(CfgPlanError::TerminatorMetadata.into());
            }
            if replacements.insert(block, replacement.terminator).is_some() {
                return Err(CfgPlanError::RepeatedTerminator.into());
            }
        }

        let mut blocks = Vec::new();
        let mut definitions = HashMap::new();
        // The forward scan below projects instruction uses in this function.
        // Detached instructions and instructions in orphans or other functions
        // are outside that projection. They would retain the retired identity.
        let owner = function.as_function().slot_trusting_same_module();
        let outside_projection = |edge| {
            let ValueUse::Instruction(user) = edge else {
                return true;
            };
            let data = module.value_data(user);
            crate::Value::from_parts(user, module, data.ty).local_parent_function_id()
                != Some(owner)
        };
        let mut removed_values = HashSet::new();
        let mut removals = Vec::new();
        for block in function.stored_basic_blocks() {
            let raw = block.as_basic_block().slot_trusting_same_module();
            if validation.removed.contains(&raw) {
                let context = validation.module.core_ref().context();
                if context
                    .value_data(raw)
                    .use_list
                    .borrow()
                    .iter()
                    .any(outside_projection)
                {
                    return Err(CfgPlanError::LiveBlockReference.into());
                }
                for instruction in block.stored_instructions() {
                    let slot = instruction.slot_trusting_same_module();
                    let data = context.value_data(slot);
                    let ValueKindData::Instruction(instruction) = &data.kind else {
                        unreachable!("instructions in a function block");
                    };
                    if matches!(
                        instruction.kind,
                        InstructionKindData::LandingPad(_)
                            | InstructionKindData::CatchPad(_)
                            | InstructionKindData::CleanupPad(_)
                            | InstructionKindData::CatchSwitch(_)
                            | InstructionKindData::CatchReturn(_)
                            | InstructionKindData::CleanupReturn(_)
                            | InstructionKindData::Resume(_)
                    ) || !instruction.debug_records.borrow().is_empty()
                    {
                        return Err(CfgPlanError::UnsupportedBlockRemoval.into());
                    }
                    if data.use_list.borrow().iter().any(outside_projection) {
                        return Err(CfgPlanError::LiveBlockReference.into());
                    }
                    removed_values.insert(slot);
                }
                removals.push(raw);
                continue;
            }
            let from = Block::Existing(raw);
            blocks.push(from);
            if !replacements.contains_key(&raw) {
                for &successor in cfg.successor_slots(raw) {
                    if validation.removed.contains(&successor) {
                        return Err(CfgPlanError::LiveBlockReference.into());
                    }
                    let target = Block::Existing(successor);
                    projection.successors.entry(from).or_default().push(target);
                    projection
                        .predecessors
                        .entry(target)
                        .or_default()
                        .push(from);
                }
            }
            let mut entry = BlockEntry::Ordinary(Vec::new());
            for (order, instruction) in block.stored_instructions().enumerate() {
                let slot = instruction.slot_trusting_same_module();
                let ValueKindData::Instruction(data) = &module.value_data(slot).kind else {
                    unreachable!("instructions in a function block");
                };
                let invoke_normal = match &data.kind {
                    InstructionKindData::Invoke(invoke) => {
                        Some(Block::Existing(invoke.normal_dest.get()))
                    }
                    _ => None,
                };
                definitions.insert(
                    slot,
                    Definition {
                        block: from,
                        order,
                        invoke_normal,
                    },
                );
                match &data.kind {
                    InstructionKindData::Phi(phi) => {
                        if let BlockEntry::Ordinary(phis) = &mut entry {
                            phis.push(slot);
                        }
                        projection.phi_incoming.insert(
                            slot,
                            phi.incoming
                                .borrow()
                                .iter()
                                .filter(|(_, predecessor)| {
                                    !replacements.contains_key(predecessor)
                                        && !validation.removed.contains(predecessor)
                                })
                                .map(|(value, predecessor)| {
                                    (value.get(), Block::Existing(*predecessor))
                                })
                                .collect(),
                        );
                    }
                    InstructionKindData::LandingPad(_)
                    | InstructionKindData::CatchPad(_)
                    | InstructionKindData::CleanupPad(_)
                    | InstructionKindData::CatchSwitch(_) => {
                        entry = BlockEntry::ExceptionPad;
                    }
                    _ => {}
                }
            }
            projection.entries.insert(from, entry);
        }

        let mut declarations = Vec::with_capacity(self.blocks.len());
        for (index, declaration) in self.blocks.into_iter().enumerate() {
            let source = Block::Planned(index);
            blocks.push(source);
            let placement = match declaration.placement {
                CfgBlockPlacement::End => BlockPlacement::End,
                CfgBlockPlacement::Before(anchor) => {
                    let anchor = validation.block(anchor)?;
                    if validation.removed.contains(&anchor) {
                        return Err(CfgPlanError::RemovedBlock.into());
                    }
                    if Block::Existing(anchor) == validation.entry {
                        return Err(CfgPlanError::EntryBlock.into());
                    }
                    BlockPlacement::Before(anchor)
                }
                CfgBlockPlacement::After(anchor) => {
                    let anchor = validation.block(anchor)?;
                    if validation.removed.contains(&anchor) {
                        return Err(CfgPlanError::RemovedBlock.into());
                    }
                    BlockPlacement::After(anchor)
                }
            };
            declarations.push(ValidatedBlock {
                name: declaration.name,
                placement,
            });
            projection.terminate(
                validation,
                source,
                declaration
                    .terminator
                    .ok_or(CfgPlanError::UnterminatedBlock)?,
            )?;
        }
        // Walk in layout order so rejection and PHI entry ordering are stable.
        for &source in &blocks {
            if let Block::Existing(raw) = source
                && let Some(replacement) = replacements.remove(&raw)
            {
                projection.terminate(validation, source, replacement)?;
            }
        }
        let dominance = compute_block_dominance(
            &blocks,
            |block| projection.successors.get(&block).map_or(&[], Vec::as_slice),
            |block| {
                projection
                    .predecessors
                    .get(&block)
                    .map_or(&[], Vec::as_slice)
            },
        );
        let check = |value, site| {
            if removed_values.contains(&value) {
                return Err(CfgPlanError::LiveBlockReference.into());
            }
            if let Some(&definition) = definitions.get(&value) {
                check_use(&dominance, &projection.predecessors, definition, site)?;
            }
            Ok::<_, IrError>(())
        };
        let mut phis = Vec::new();
        for block in function.stored_basic_blocks() {
            let raw = block.as_basic_block().slot_trusting_same_module();
            if validation.removed.contains(&raw) {
                continue;
            }
            let from = Block::Existing(raw);
            for (order, instruction) in block.stored_instructions().enumerate() {
                let slot = instruction.slot_trusting_same_module();
                let ValueKindData::Instruction(data) = &module.value_data(slot).kind else {
                    unreachable!("instructions in a function block");
                };
                if let InstructionKindData::Phi(phi) = &data.kind {
                    let incoming = projection
                        .phi_incoming
                        .remove(&slot)
                        .expect("projected PHI");
                    let existing = phi.incoming.borrow();
                    if incoming.is_empty() && !existing.is_empty() {
                        return Err(CfgPlanError::EmptyPhi.into());
                    }
                    for &(value, predecessor) in &incoming {
                        check(
                            value,
                            UseSite::Incoming {
                                predecessor,
                                target: from,
                            },
                        )?;
                    }
                    if !incoming.iter().copied().eq(existing
                        .iter()
                        .map(|(value, block)| (value.get(), Block::Existing(*block))))
                    {
                        phis.push(RewrittenPhi {
                            instruction: slot,
                            incoming,
                        });
                    }
                } else if instruction.is_terminator() && projection.terminators.contains_key(&from)
                {
                    if let Some(condition) = projection.terminators[&from].condition() {
                        check(condition, UseSite::Instruction { block: from, order })?;
                    }
                } else {
                    for value in data.kind.operand_ids() {
                        check(value, UseSite::Instruction { block: from, order })?;
                    }
                }
            }
        }
        for index in 0..declarations.len() {
            let source = Block::Planned(index);
            if let Some(condition) = projection.terminators[&source].condition() {
                check(
                    condition,
                    UseSite::Instruction {
                        block: source,
                        order: 0,
                    },
                )?;
            }
        }
        let terminators = blocks
            .into_iter()
            .filter_map(|block| {
                projection
                    .terminators
                    .remove(&block)
                    .map(|terminator| (block, terminator))
            })
            .collect();
        Ok(ValidatedEdit {
            identity: self.identity,
            blocks: declarations,
            terminators,
            phis,
            removals,
        })
    }
}

impl Terminator {
    fn condition(&self) -> Option<ValueSlot> {
        match *self {
            Self::Branch(_) => None,
            Self::Conditional { condition, .. } | Self::Switch { condition, .. } => Some(condition),
        }
    }

    fn lower(self, resolve: impl Fn(Block) -> ValueSlot) -> InstructionKindData {
        match self {
            Self::Branch(target) => InstructionKindData::Br(BranchInstData {
                kind: crate::publication_cell::PublicationStorage::new(BranchKind::Unconditional(
                    resolve(target),
                )),
            }),
            Self::Conditional {
                condition,
                then_target,
                else_target,
            } => InstructionKindData::Br(BranchInstData {
                kind: crate::publication_cell::PublicationStorage::new(BranchKind::Conditional {
                    cond: crate::publication_cell::PublicationCell::new(condition),
                    then_bb: resolve(then_target),
                    else_bb: resolve(else_target),
                }),
            }),
            Self::Switch {
                condition,
                default,
                cases,
            } => {
                let mut payload = SwitchInstData::new(condition, resolve(default));
                *payload.cases.get_mut() = cases
                    .into_iter()
                    .map(|case| (PublicationCell::new(case.value), resolve(case.destination)))
                    .collect();
                InstructionKindData::Switch(payload)
            }
        }
    }
}

pub(super) fn apply<B: ModuleBrand>(
    layout: &mut LayoutToken<'_, B>,
    function: FunctionView<'_, B>,
    plan: CfgEditPlan<B>,
    updates: &mut Vec<CfgUpdate<B>>,
    writer_revision: &Cell<u64>,
) -> IrResult<CfgEditResult<B>> {
    let module = layout.module();
    module.core_ref().require_coherent()?;
    plan.dependencies
        .admit(module.capability_ref(), CfgPlanError::StalePremise)?;
    if plan.is_empty() {
        return Ok(CfgEditResult {
            identity: plan.identity,
            blocks: Vec::new(),
        });
    }
    let function = function
        .as_function()
        .admitted_at(module.capability_ref())?;
    let entry = function
        .stored_entry_block()
        .ok_or(BlockError::BlockNotInFunction)?;
    let mut validation = Validation {
        module,
        function: FunctionView::new(function),
        cfg: FunctionCfg::from_admitted(function),
        entry: Block::Existing(entry.slot_trusting_same_module()),
        identity: plan.identity,
        removed: HashSet::new(),
    };
    for &block in &plan.removals {
        let slot = validation.block(block)?;
        if Block::Existing(slot) == validation.entry {
            return Err(CfgPlanError::EntryBlock.into());
        }
        validation.removed.insert(slot);
    }
    if module
        .core_ref()
        .unplaced_phi_refers_to(&validation.removed)
    {
        return Err(CfgPlanError::LiveBlockReference.into());
    }
    let plan = plan.validate(&validation)?;
    let names = function
        .data()
        .symbol_table
        .prepare_local_names(plan.blocks.iter().map(|block| block.name.as_str()))?;

    // Nothing below can reject caller input. Allocate all block identities
    // before installing the terminators so that cycles need no placeholders.
    let mut staged = Vec::new();
    let edit = layout
        .publication_authority()
        .begin_publication(Some(writer_revision))?;
    let mut created = Vec::with_capacity(plan.blocks.len());
    let mut after = HashMap::new();
    for (declaration, name) in plan.blocks.into_iter().zip(names) {
        let insertion = match declaration.placement {
            BlockPlacement::After(anchor) => {
                BlockPlacement::After(*after.get(&anchor).unwrap_or(&anchor))
            }
            placement => placement,
        };
        let block = function.insert_basic_block_unchecked(&edit, insertion, name);
        if let BlockPlacement::After(anchor) = declaration.placement {
            after.insert(anchor, block.slot_trusting_same_module());
        }
        created.push(block);
    }
    let resolve = |block| match block {
        Block::Existing(raw) => raw,
        Block::Planned(index) => created[index].slot_trusting_same_module(),
    };
    let module_ref = module.capability_ref();
    let label = module.label_type().as_type().slot_trusting_same_module();
    let void = module.void_type().as_type().slot_trusting_same_module();
    let context = edit.core().context();
    for (source, terminator) in plan.terminators {
        let source = resolve(source);
        let block =
            BasicBlock::<Dyn, crate::Unterminated, B>::from_parts(source, module_ref, label);
        let previous = block.stored_last_instruction();
        let kind = terminator.lower(resolve);
        let old_successors = previous
            .as_ref()
            .map(instruction_successor_ids)
            .unwrap_or_default();
        let new_successors = crate::cfg::kind_successor_ids(&kind);
        let replacement = push_instruction(&edit, void, Some(source), kind, None);
        block.append_instruction(&edit, replacement);
        if let Some(previous) = previous {
            let old = previous.slot_trusting_same_module();
            copy_debug_location(&edit, old, replacement);
            Instruction::<state::Attached, B>::from_parts(old, module_ref)
                .erase_from_parent_in(&edit);
        }
        let id = |slot| BlockId::from_raw(module.id(), slot);
        let mut unmatched = crate::cfg::distinct_successors(new_successors);
        for target in crate::cfg::distinct_successors(old_successors) {
            if let Some(index) = unmatched.iter().position(|&candidate| candidate == target) {
                unmatched.remove(index);
            } else {
                staged.push(CfgUpdate::delete(id(source), id(target)));
            }
        }
        for target in unmatched {
            staged.push(CfgUpdate::insert(id(source), id(target)));
        }
    }
    for phi in plan.phis {
        let ValueKindData::Instruction(data) = &context.value_data(phi.instruction).kind else {
            unreachable!("validated phi instruction");
        };
        data.invalidate_match();
        let InstructionKindData::Phi(data) = &data.kind else {
            unreachable!("validated phi payload");
        };
        let use_edge = ValueUse::Instruction(phi.instruction);
        let incoming: Vec<_> = phi
            .incoming
            .into_iter()
            .map(|(value, predecessor)| (PublicationCell::new(value), resolve(predecessor)))
            .collect();
        let mut existing = data.incoming.write(&edit);
        // PHI predecessor labels are not use edges. Keep the existing use
        // list positions when a value merely changes predecessor.
        let mut unmatched: Vec<_> = incoming.iter().map(|(value, _)| value.get()).collect();
        for (value, _) in existing.iter() {
            if let Some(index) = unmatched
                .iter()
                .position(|&candidate| candidate == value.get())
            {
                unmatched.remove(index);
            } else {
                edit.remove_use(value.get(), use_edge);
            }
        }
        for value in unmatched {
            edit.add_use(value, use_edge);
        }
        *existing = incoming;
    }
    for slot in plan.removals {
        let block = BasicBlock::<Dyn, crate::Unterminated, B>::from_parts(slot, module_ref, label);
        for successor in crate::cfg::distinct_successors(crate::cfg::successor_ids(&block)) {
            let id = |slot| BlockId::from_raw(module.id(), slot);
            staged.push(CfgUpdate::delete(id(slot), id(successor)));
        }
        for instruction in block.instruction_ids() {
            Instruction::<state::Attached, B>::from_parts(instruction, module_ref)
                .erase_from_parent_in(&edit);
        }
        function.remove_local_value_name(&edit, slot);
        function.data().basic_blocks.write(&edit).remove(slot);
        let ValueKindData::BasicBlock(data) = &context.value_data(slot).kind else {
            unreachable!("validated block removal");
        };
        data.retire(&edit);
    }
    edit.complete_cfg_changes(updates, staged);
    Ok(CfgEditResult {
        identity: plan.identity,
        blocks: created.iter().map(BasicBlock::id).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{IrBuilder, Linkage};

    /// llvmkit-specific. No upstream counterpart to persistent plan IDs.
    /// Exhaustion must never alias a prior reservation or reset the counter.
    #[test]
    fn cfg_plan_exhaustion_never_reuses_a_reservation() {
        let counter = AtomicU64::new(u64::MAX - 1);
        assert_eq!(reserve_identity(&counter), Ok(u64::MAX - 1));
        for _ in 0..2 {
            let error = reserve_identity(&counter).unwrap_err();
            assert_eq!(
                IrError::from(error),
                IrError::CfgPlan(CfgPlanError::IdentityExhausted(CfgPlanIdentityExhausted))
            );
            assert_eq!(counter.load(Ordering::Relaxed), u64::MAX);
        }
    }

    /// llvmkit-specific. A DebugRecord can name the old branch even though
    /// Instruction::eraseFromParent (llvm/lib/IR/Instruction.cpp) sees no
    /// ordinary SSA user. Replacement must leave that identity live.
    #[test]
    fn retained_debug_use_prevents_terminator_replacement() -> IrResult<()> {
        use crate::metadata::{
            DebugMetadataOperand, DebugRecord, DebugVariableRecord, DebugVariableRecordKind,
            MetadataId,
        };

        let mut module = Module::dynamic("retained-branch")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let function = ir.resolve(f)?;
        let entry = function.append_basic_block(&mut key, "entry")?;
        let exit = function.append_basic_block(&mut key, "exit")?;
        let target = exit.id().as_dyn();
        let (_, branch) = IrBuilder::at_end(&mut key, entry)?.br(exit.id())?;
        let (_, ret) = IrBuilder::at_end(&mut key, exit)?.ret_void()?;
        let md = key.metadata_tuple(Vec::<MetadataId<_>>::new())?;
        let id = branch.to_erased().id();
        key.push_instruction_debug_record(
            ret.to_erased().id(),
            DebugRecord::Variable(DebugVariableRecord::new(
                DebugVariableRecordKind::Value,
                DebugMetadataOperand::Value(id),
                md,
                md,
                md,
            )),
        )?;

        let mut plan = CfgEditPlan::new()?;
        plan.replace_terminator(
            branch.as_view().replaceable_terminator().unwrap(),
            CfgTerminator::Branch(CfgEdgeTarget::Existing {
                block: target,
                incoming: Vec::new(),
            }),
        );
        let revision = ir.as_view().analysis_revision();
        let mut updates = Vec::new();
        let result = apply(
            &mut key,
            function.as_function().as_view(),
            plan,
            &mut updates,
            &Cell::new(0),
        );
        assert!(matches!(result, Err(IrError::InstructionStillUsed)));
        assert!(updates.is_empty());
        assert!(ir.as_view().matches_analysis_revision(revision));
        assert_eq!(ir.resolve(id)?.num_uses()?, 1);
        Ok(())
    }

    /// llvmkit-specific preflight before BasicBlock::eraseFromParent.
    /// The orphan branch is absent from the function's projected CFG.
    #[test]
    fn orphan_users_prevent_block_retirement() -> IrResult<()> {
        let mut module = Module::dynamic("orphan-branch")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let function = ir.resolve(f)?;
        let entry = function.append_basic_block(&mut key, "entry")?;
        let dead = function.append_basic_block(&mut key, "dead")?;
        let target = dead.id().as_dyn();
        IrBuilder::at_end(&mut key, entry)?.ret_void()?;
        IrBuilder::at_end(&mut key, dead)?.ret_void()?;
        let orphan = BasicBlock::<Dyn, _, _>::create_orphan(&mut key, "orphan")?;
        IrBuilder::new_for::<Dyn>(&mut key)
            .try_position_at_end(orphan)?
            .br(target)?;
        let mut plan = CfgEditPlan::new()?;
        plan.remove_dead_block(target);
        let mut updates = Vec::new();
        let revision = ir.as_view().analysis_revision();
        let before = ir.to_string();
        let result = apply(
            &mut key,
            function.as_function().as_view(),
            plan,
            &mut updates,
            &Cell::new(0),
        );
        assert!(matches!(
            result,
            Err(IrError::CfgPlan(CfgPlanError::LiveBlockReference))
        ));
        assert!(updates.is_empty());
        assert_eq!(ir.to_string(), before);
        assert!(ir.as_view().matches_analysis_revision(revision));
        assert!(ir.try_view(target).is_some());
        Ok(())
    }

    /// llvmkit-specific. As in PHINode::getIncomingBlock, predecessor
    /// labels are outside the SSA use list. A live PHI outside the function
    /// still needs its predecessor until erasure or explicit edge removal.
    #[test]
    fn orphan_and_detached_phi_labels_survive_until_erasure() -> IrResult<()> {
        let mut module = Module::dynamic("phi-label")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let function = ir.resolve(f)?;
        let entry = function.append_basic_block(&mut key, "entry")?;
        let dead = function.append_basic_block(&mut key, "dead")?;
        let target = dead.id().as_dyn();
        IrBuilder::at_end(&mut key, entry)?.ret_void()?;
        let (dead, _) = IrBuilder::at_end(&mut key, dead)?.ret_void()?;
        let orphan = BasicBlock::<Dyn, _, _>::create_orphan(&mut key, "orphan")?;
        let builder = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(orphan)?;
        let phi = builder.phi_dyn(ir.i32_type().as_type(), "x")?;
        let value = builder.resolve(phi)?.to_erased();
        builder.phi_add_incoming_from_value(value, ir.i32_type().const_zero(), target)?;
        assert!(!dead.to_erased().has_uses()?);
        let remove = |layout: &mut LayoutToken<'_, _>| {
            let mut plan = CfgEditPlan::new()?;
            plan.remove_dead_block(target);
            apply(
                layout,
                function.as_function().as_view(),
                plan,
                &mut Vec::new(),
                &Cell::new(0),
            )
        };
        assert!(matches!(
            remove(&mut key),
            Err(IrError::CfgPlan(CfgPlanError::LiveBlockReference))
        ));
        let attached = Instruction::<state::Attached, _>::from_parts(
            value.slot_trusting_same_module(),
            ir.capability_ref(),
        );
        let detached = attached.detach_from_parent(&mut key)?;
        assert!(matches!(
            remove(&mut key),
            Err(IrError::CfgPlan(CfgPlanError::LiveBlockReference))
        ));
        detached.drop_detached(&mut key)?;
        remove(&mut key)?;
        assert!(ir.try_view(phi).is_none());
        assert!(ir.try_view(target).is_none());
        Ok(())
    }

    /// llvmkit-specific. BasicBlock::eraseFromParent (llvm/lib/IR/BasicBlock.cpp)
    /// also retires the block's instructions. Neither a saved insertion point
    /// nor a retained erased value can acquire a fresh view after removal.
    #[test]
    fn removed_block_and_terminator_reject_narrowing_and_restore() -> IrResult<()> {
        let mut module = Module::dynamic("removed-anchor")?;
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let function = ir.resolve(f)?;
        let entry = function.append_basic_block(&mut key, "entry")?;
        let dead = function.append_basic_block(&mut key, "dead")?;
        let target = dead.id().as_dyn();
        let block_value = dead.to_erased();
        IrBuilder::at_end(&mut key, entry)?.ret_void()?;
        let (dead, ret) = IrBuilder::at_end(&mut key, dead)?.ret_void()?;
        let view = function
            .as_function()
            .as_view()
            .basic_blocks()?
            .last()
            .expect("dead block is present");
        assert_eq!(view.id(), target);
        assert_eq!(dead.instruction_count()?, 1);
        assert_eq!(view.instruction_count()?, 1);
        assert!(!dead.is_empty()?);
        assert!(!view.is_empty()?);
        let membership = function.as_function().basic_blocks()?;
        assert_eq!(membership.len(), 2);
        let mut snapshot = view.instructions()?;
        let instruction_value = ret.to_erased();
        let saved = IrBuilder::new_for::<()>(&mut key)
            .position_before(ret.placed().expect("attached return"))?
            .save_insert_point();
        let mut plan = CfgEditPlan::new()?;
        plan.remove_dead_block(target);
        apply(
            &mut key,
            function.as_function().as_view(),
            plan,
            &mut Vec::new(),
            &Cell::new(0),
        )?;
        assert!(matches!(
            crate::BasicBlockLabel::try_from(block_value),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(
            InstructionView::try_from(instruction_value),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(
            IrBuilder::new_for::<()>(&mut key).restore_insert_point(saved),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(
            dead.instruction_count(),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(dead.is_empty(), Err(IrError::ErasedValueId)));
        assert!(matches!(
            view.instruction_count(),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(view.is_empty(), Err(IrError::ErasedValueId)));
        assert!(matches!(
            dead.parent_function(),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(
            view.parent_function(),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(
            ret.as_view().parent(),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(dead.instructions(), Err(IrError::ErasedValueId)));
        assert!(matches!(view.instructions(), Err(IrError::ErasedValueId)));
        assert!(matches!(dead.terminator(), Err(IrError::ErasedValueId)));
        assert!(matches!(dead.successors(), Err(IrError::ErasedValueId)));
        assert!(matches!(
            dead.first_insertion_anchor(),
            Err(IrError::ErasedValueId)
        ));
        assert!(matches!(
            view.first_insertion_anchor(),
            Err(IrError::ErasedValueId)
        ));
        assert_eq!(function.as_function().basic_blocks()?.len(), 1);
        assert_eq!(
            membership.last().expect("prior membership").id().as_dyn(),
            target
        );
        let historical = snapshot.next().expect("prior snapshot contains return");
        assert_eq!(historical.opcode(), crate::instr_types::Opcode::Ret);
        assert!(matches!(
            ir.resolve(historical.to_erased().id()),
            Err(IrError::ErasedValueId)
        ));
        module.verify().map(|_| ())
    }
}
