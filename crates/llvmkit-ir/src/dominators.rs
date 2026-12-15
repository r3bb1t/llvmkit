//! Recompute-on-demand dominance queries. Mirrors the observable
//! `llvm::DominatorTree` behavior needed by the verifier and the
//! analysis/pass-manager substrate. It implements the [`CfgIncremental`]
//! preservation hook by rebuilding from scratch (correct-by-recompute);
//! a genuinely sub-linear incremental update algorithm is deferred.
//!
//! [`CfgIncremental`]: crate::pass_manager::analysis_manager::CfgIncremental

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

use super::basic_block::{BasicBlock, BasicBlockLabel, block_label_sealed};
use super::block_params::BlockParamsDyn;
use super::block_state::BlockTerminationState;
use super::capability::Capability;
use super::cfg::{BasicBlockEdge, FunctionCfg};
use super::function::FunctionValue;
use super::instruction::{InstructionKindData, InstructionView};
use super::marker::{Dyn, ReturnMarker};
use super::module::{ModuleBrand, ModuleId};
use super::pass_context::{BasicBlockView, FunctionView};
use super::r#use::{OperandRole, Use};
use super::value::{IsValue, SealedValueSlot, Value, ValueKindData, ValueSlot, ValueSlotAccess};
use super::value_id::BlockId;
use crate::{CrateOnly, IrResult};

/// Analysis marker for caching a [`DominatorTree`] in the new-pass-manager
/// substrate. Its invalidation rule is wired in `analysis.rs`: preserved by
/// itself, `AllAnalysesOnFunction`, or `CfgAnalyses`, matching LLVM's
/// `DominatorTree::invalidate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DominatorTreeAnalysis;

/// Forward dominance for a captured function. Queries compare identities and
/// placement as recorded by this tree. A missing block or instruction cannot
/// participate in dominance, even when the use is unreachable. These historical
/// results do not grant present-day access to the IR.
#[derive(Debug, Clone)]
pub struct DominatorTree {
    owner: ModuleId,
    function: ValueSlot,
    reachable: HashSet<ValueSlot>,
    dominators: HashMap<ValueSlot, HashSet<ValueSlot>>,
    predecessors: HashMap<ValueSlot, Vec<ValueSlot>>,
    instructions: HashMap<ValueSlot, InstructionPosition>,
}

/// Capture the exceptional dominance cases with their positions. Looking
/// up a position proves membership and avoids consulting a later IR layout.
#[derive(Debug, Clone)]
pub(super) struct InstructionPosition {
    pub(super) block: ValueSlot,
    pub(super) index: usize,
    kind: DefinitionKind,
}

#[derive(Debug, Clone)]
enum DefinitionKind {
    Ordinary,
    Invoke { normal: ValueSlot },
    CallBr,
    Phi { incoming: Box<[ValueSlot]> },
}

/// A PHI uses its operand on an incoming edge, before entry to its block.
#[derive(Clone, Copy)]
struct UsePosition<'tree> {
    user: &'tree InstructionPosition,
    block: ValueSlot,
}

/// Basic-block identity accepted by dominator-tree block queries.
pub trait DominatorTreeBlock<'ctx>: block_label_sealed::Sealed {}

impl<'ctx, R, S, B, C> DominatorTreeBlock<'ctx> for BasicBlock<'ctx, R, S, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    S: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
}

impl<'ctx, R, S, B, C> DominatorTreeBlock<'ctx> for &BasicBlock<'ctx, R, S, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    S: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand> DominatorTreeBlock<'ctx> for BlockId<R, B> {}

impl<R: ReturnMarker, B: ModuleBrand> block_label_sealed::Sealed for &BlockId<R, B> {
    fn snapshot_block_slot(self, token: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot> {
        (*self).snapshot_block_slot(token, owner)
    }
}

impl<'ctx, R: ReturnMarker, B: ModuleBrand> DominatorTreeBlock<'ctx> for &BlockId<R, B> {}

impl<'ctx, R, B, C> DominatorTreeBlock<'ctx> for BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
}

impl<'ctx, R, B, C> block_label_sealed::Sealed for &BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    fn snapshot_block_slot(self, token: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot> {
        (*self).snapshot_block_slot(token, owner)
    }
}

impl<'ctx, R, B, C> DominatorTreeBlock<'ctx> for &BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
}

impl<'ctx, B: ModuleBrand + 'ctx> block_label_sealed::Sealed for BasicBlockView<'ctx, B> {
    fn snapshot_block_slot(self, token: CrateOnly, owner: ModuleId) -> Option<SealedValueSlot> {
        self.id().snapshot_block_slot(token, owner)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DominatorTreeBlock<'ctx> for BasicBlockView<'ctx, B> {}

impl DominatorTree {
    pub(super) fn refresh_instruction_maps<B: ModuleBrand>(
        &mut self,
        function: FunctionView<'_, B>,
    ) {
        self.instructions = compute_instruction_maps(function.as_function());
    }

    pub(crate) fn describes(&self, owner: ModuleId, function: ValueSlot) -> bool {
        self.owner == owner && self.function == function
    }

    /// Analysis clients that read live terminators need the context to be
    /// in the same module as the query value and still in its recorded block.
    pub(crate) fn context_block<B: ModuleBrand, C: Capability>(
        &self,
        context: Value<'_, B, C>,
        owner: ModuleId,
    ) -> Option<ValueSlot> {
        if self.owner != owner {
            return None;
        }
        let slot = context.slot_in(owner).ok()?;
        let block = self.instruction_position(slot)?.block;
        let ValueKindData::BasicBlock(data) = &context.module.live_value_data(block).ok()?.kind
        else {
            return None;
        };
        (data.parent_id() == Some(self.function) && data.instructions.borrow().contains(slot))
            .then_some(block)
    }

    fn block<'ctx, T: DominatorTreeBlock<'ctx>>(&self, block: T) -> Option<ValueSlot> {
        let slot = block.snapshot_block_slot(CrateOnly(()), self.owner)?.0;
        // The predecessor map has an entry even for unreachable blocks.
        self.predecessors.contains_key(&slot).then_some(slot)
    }

    fn edge<B: ModuleBrand>(&self, edge: BasicBlockEdge<B>) -> Option<(ValueSlot, ValueSlot)> {
        Some((self.block(edge.start())?, self.block(edge.end())?))
    }

    fn instruction<B: ModuleBrand, C: Capability>(
        &self,
        inst: &InstructionView<'_, B, C>,
    ) -> Option<&InstructionPosition> {
        let slot = inst.to_erased().id().snapshot_slot_in(self.owner)?;
        self.instruction_position(slot)
    }

    /// Capture current dominance for a live function of either capability.
    ///
    /// An owner with an interrupted publication cannot issue a fresh tree.
    pub fn new<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        function: FunctionValue<'ctx, Dyn, B, C>,
    ) -> IrResult<Self> {
        function.slot_in(function.module.id())?;
        Ok(Self::from_admitted(function))
    }

    /// The enclosing verifier, edit or operand admission has checked that
    /// the function belongs to a coherent owner.
    pub(super) fn from_admitted<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        function: FunctionValue<'ctx, Dyn, B, C>,
    ) -> Self {
        compute(function)
    }

    /// Recalculate this tree for a live function. On refusal the previous
    /// historical snapshot remains intact. Mirrors LLVM's `recalculate`.
    pub fn recalculate<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &mut self,
        function: FunctionValue<'ctx, Dyn, B, C>,
    ) -> IrResult<()> {
        *self = Self::new(function)?;
        Ok(())
    }

    /// Whether `block` is statically reachable from the entry block.
    pub fn is_reachable_from_entry<'ctx, B>(&self, block: B) -> bool
    where
        B: DominatorTreeBlock<'ctx>,
    {
        self.block(block)
            .is_some_and(|id| self.reachable.contains(&id))
    }

    /// Inclusive block dominance. A reachable block dominates an unreachable
    /// block in this function. An unreachable block dominates itself.
    pub fn dominates_block<'ctx, A, B>(&self, a: A, b: B) -> bool
    where
        A: DominatorTreeBlock<'ctx>,
        B: DominatorTreeBlock<'ctx>,
    {
        let (Some(a), Some(b)) = (self.block(a), self.block(b)) else {
            return false;
        };
        self.dominates_block_ids(a, b)
    }

    /// Strict block dominance.
    pub fn properly_dominates_block<'ctx, A, B>(&self, a: A, b: B) -> bool
    where
        A: DominatorTreeBlock<'ctx>,
        B: DominatorTreeBlock<'ctx>,
    {
        let (Some(a), Some(b)) = (self.block(a), self.block(b)) else {
            return false;
        };
        a != b && self.dominates_block_ids(a, b)
    }

    /// Whether instruction `def` dominates all ordinary uses in `user`.
    pub fn dominates_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability, C2: Capability>(
        &self,
        def: &InstructionView<'ctx, B, C>,
        user: &InstructionView<'ctx, B, C2>,
    ) -> bool {
        let (Some(def), Some(user)) = (self.instruction(def), self.instruction(user)) else {
            return false;
        };
        if !self.reachable.contains(&user.block) {
            return true;
        }
        if !self.reachable.contains(&def.block) {
            return false;
        }
        if def.block == user.block && def.index == user.index {
            return false;
        }
        if matches!(
            def.kind,
            DefinitionKind::Invoke { .. } | DefinitionKind::CallBr
        ) || matches!(user.kind, DefinitionKind::Phi { .. })
        {
            return self.dominates_reachable_block(def, user.block);
        }
        if def.block != user.block {
            return self.dominates_block_ids(def.block, user.block);
        }
        def.index < user.index
    }

    /// Whether instruction `def` dominates every possible use in `block`.
    pub fn dominates_instruction_block<'ctx, B, C, Block>(
        &self,
        def: &InstructionView<'ctx, B, C>,
        block: Block,
    ) -> bool
    where
        B: ModuleBrand + 'ctx,
        C: Capability,
        Block: DominatorTreeBlock<'ctx>,
    {
        let (Some(def), Some(block)) = (self.instruction(def), self.block(block)) else {
            return false;
        };
        if !self.reachable.contains(&block) {
            return true;
        }
        if !self.reachable.contains(&def.block) {
            return false;
        }
        self.dominates_reachable_block(def, block)
    }

    fn dominates_reachable_block(&self, def: &InstructionPosition, block: ValueSlot) -> bool {
        if def.block == block {
            return false;
        }
        if let DefinitionKind::Invoke { normal } = def.kind {
            return self.dominates_edge_slots(def.block, normal, block);
        }
        self.dominates_block_ids(def.block, block)
    }

    /// Whether `def` dominates this specific operand use. A local argument or
    /// a module-wide definition dominates any use in the captured function.
    pub fn dominates_use<'ctx, B: ModuleBrand + 'ctx, C: Capability, C2: Capability>(
        &self,
        def: Value<'ctx, B, C>,
        use_edge: Use<'ctx, B, C2>,
    ) -> bool {
        let Some(def_id) = def.id().snapshot_slot_in(self.owner) else {
            return false;
        };
        let Some(site) = self.use_position(use_edge) else {
            return false;
        };
        match &def.data().kind {
            ValueKindData::Instruction(_) => self
                .instruction_position(def_id)
                .is_some_and(|position| self.dominates_use_at(position, site)),
            ValueKindData::Argument { parent_fn, .. } => *parent_fn == self.function,
            ValueKindData::BasicBlock(_) => self.predecessors.contains_key(&def_id),
            ValueKindData::Constant(crate::constant::ConstantData::ForwardRefPlaceholder) => false,
            _ => true,
        }
    }

    fn use_position<B: ModuleBrand, C: Capability>(
        &self,
        edge: Use<'_, B, C>,
    ) -> Option<UsePosition<'_>> {
        let user = edge.user().id().snapshot_slot_in(self.owner)?;
        let site = self.operand_position(user, edge.index())?;
        if let OperandRole::PhiIncoming { predecessor, .. } = edge.role()
            && predecessor.snapshot_slot_in(self.owner) != Some(site.block)
        {
            return None;
        }
        Some(site)
    }

    fn operand_position(&self, user: ValueSlot, index: u32) -> Option<UsePosition<'_>> {
        let user = self.instruction_position(user)?;
        let block = if let DefinitionKind::Phi { incoming } = &user.kind {
            let &block = incoming.get(usize::try_from(index).ok()?)?;
            // An unverified PHI can still refer to a missing predecessor.
            self.predecessors.contains_key(&block).then_some(block)?
        } else {
            user.block
        };
        Some(UsePosition { user, block })
    }

    // The verifier already has a position in this tree and an operand
    // enumerated from the current instruction. Keep its membership proof.
    pub(super) fn dominates_operand(
        &self,
        def: &InstructionPosition,
        user: ValueSlot,
        index: u32,
    ) -> bool {
        self.operand_position(user, index)
            .is_some_and(|site| self.dominates_use_at(def, site))
    }

    fn dominates_use_at(&self, def: &InstructionPosition, site: UsePosition<'_>) -> bool {
        if !self.reachable.contains(&site.block) {
            return true;
        }
        if !self.reachable.contains(&def.block) {
            return false;
        }
        if let DefinitionKind::Invoke { normal } = def.kind {
            return self.dominates_edge_use_ids(def.block, normal, site);
        }
        if def.block != site.block {
            return self.dominates_block_ids(def.block, site.block);
        }
        if matches!(site.user.kind, DefinitionKind::Phi { .. }) {
            return true;
        }
        def.index < site.user.index
    }

    /// Whether edge `edge` dominates all uses in `block`.
    pub fn dominates_edge<'ctx, EB, B>(&self, edge: BasicBlockEdge<EB>, block: B) -> bool
    where
        EB: ModuleBrand + 'ctx,
        B: DominatorTreeBlock<'ctx>,
    {
        let (Some((start, end)), Some(block)) = (self.edge(edge), self.block(block)) else {
            return false;
        };
        self.dominates_edge_slots(start, end, block)
    }

    /// Whether edge `edge` dominates this specific use.
    pub fn dominates_edge_use<
        'ctx,
        EB: ModuleBrand + 'ctx,
        B: ModuleBrand + 'ctx,
        C: Capability,
    >(
        &self,
        edge: BasicBlockEdge<EB>,
        use_edge: Use<'ctx, B, C>,
    ) -> bool {
        let (Some((start, end)), Some(site)) = (self.edge(edge), self.use_position(use_edge))
        else {
            return false;
        };
        self.dominates_edge_use_ids(start, end, site)
    }

    fn dominates_edge_use_ids(
        &self,
        start: ValueSlot,
        end: ValueSlot,
        site: UsePosition<'_>,
    ) -> bool {
        if matches!(site.user.kind, DefinitionKind::Phi { .. })
            && site.user.block == end
            && site.block == start
        {
            return self
                .predecessors
                .get(&end)
                .is_some_and(|incoming| incoming.contains(&start));
        }
        self.dominates_edge_slots(start, end, site.block)
    }

    // DominatorTree::dominates(Value, Use) specialized to an incoming of a
    // phi that has not been inserted yet. A matching invoke normal edge
    // dominates the incoming even if the edge does not dominate the block.
    pub(super) fn dominates_phi_incoming(
        &self,
        definition: ValueSlot,
        definition_block: ValueSlot,
        predecessor: ValueSlot,
        target: ValueSlot,
    ) -> bool {
        if !self.reachable.contains(&predecessor) {
            return true;
        }
        if !self.reachable.contains(&definition_block) {
            return false;
        }
        if let Some(InstructionPosition {
            kind: DefinitionKind::Invoke { normal },
            ..
        }) = self.instruction_position(definition)
        {
            let normal = *normal;
            return (definition_block == predecessor && normal == target)
                || self.dominates_edge_slots(definition_block, normal, predecessor);
        }
        self.dominates_block_ids(definition_block, predecessor)
    }

    pub(super) fn dominates_planned_phi_incoming(
        &self,
        definition_block: ValueSlot,
        predecessor: ValueSlot,
    ) -> bool {
        !self.reachable.contains(&predecessor)
            || self.dominates_block_ids(definition_block, predecessor)
    }

    /// Edge dominance over raw slots. Ports the `BasicBlockEdge` overload of
    /// `DominatorTree::dominates` once the edge is already in hand.
    pub(crate) fn dominates_edge_slots(
        &self,
        start_id: ValueSlot,
        end_id: ValueSlot,
        use_bb_id: ValueSlot,
    ) -> bool {
        edge_dominates(
            start_id,
            end_id,
            use_bb_id,
            self.predecessors.get(&end_id).map_or(&[], Vec::as_slice),
            |definition, use_block| self.dominates_block_ids(definition, use_block),
        )
    }

    /// Every block that *strictly* dominates `block`.
    ///
    /// Upstream reaches the same set one step at a time, walking
    /// `DomTreeNode::getIDom` from `block` to the root — see the dominating-
    /// condition loop in `isGuaranteedNotToBeUndefOrPoison`
    /// (`ValueTracking.cpp`). llvmkit stores the dominator *sets* rather than
    /// an idom tree, so the walk is spelled as the set it enumerates.
    ///
    /// Order is therefore unspecified where upstream's is nearest-first. Every
    /// caller so far is a pure existential over the set — "does any dominating
    /// terminator branch on this value?" — for which the two agree; a caller
    /// that wants the *nearest* such block must not use this.
    ///
    /// Empty when `block` is unreachable, which is upstream's `if (!DNode)`.
    pub(crate) fn strictly_dominating_blocks(
        &self,
        block: ValueSlot,
    ) -> impl Iterator<Item = ValueSlot> + '_ {
        let reachable = self.reachable.contains(&block);
        self.dominators
            .get(&block)
            .filter(|_| reachable)
            .into_iter()
            .flatten()
            .copied()
            .filter(move |dominator| *dominator != block)
    }

    /// The closest strict dominator of a reachable block other than entry.
    pub(crate) fn immediate_dominator(&self, block: ValueSlot) -> Option<ValueSlot> {
        self.strictly_dominating_blocks(block)
            .max_by_key(|dominator| self.dominators.get(dominator).map_or(0, HashSet::len))
    }

    pub(crate) fn dominator_depth(&self, block: ValueSlot) -> Option<usize> {
        self.reachable
            .contains(&block)
            .then(|| self.dominators.get(&block).map_or(0, HashSet::len))
    }

    fn dominates_block_ids(&self, a_id: ValueSlot, b_id: ValueSlot) -> bool {
        block_dominates(&self.reachable, &self.dominators, a_id, b_id)
    }

    /// Recorded from the function's block lists, including unreachable blocks.
    pub(super) fn instruction_position(&self, id: ValueSlot) -> Option<&InstructionPosition> {
        self.instructions.get(&id)
    }
}

fn compute<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    function: FunctionValue<'ctx, Dyn, B, C>,
) -> DominatorTree {
    let cfg = FunctionCfg::from_admitted(function);
    let blocks: Vec<_> = function
        .stored_basic_blocks()
        .map(|block| block.to_erased().slot_trusting_same_module())
        .collect();
    let dominance = compute_block_dominance(
        &blocks,
        |block| cfg.successor_slots(block),
        |block| cfg.predecessor_slots(block),
    );
    let predecessors = compute_predecessors(function, &cfg);
    DominatorTree {
        owner: function.module.id(),
        function: function.slot_trusting_same_module(),
        reachable: dominance.reachable,
        dominators: dominance.dominators,
        predecessors,
        instructions: compute_instruction_maps(function),
    }
}

pub(super) struct BlockDominance<Block> {
    pub reachable: HashSet<Block>,
    dominators: HashMap<Block, HashSet<Block>>,
}

/// DominatorTree::dominates(BasicBlockEdge, BasicBlock) in Dominators.cpp.
pub(super) fn edge_dominates<Block: Copy + Eq>(
    source: Block,
    destination: Block,
    use_block: Block,
    incoming: &[Block],
    dominates: impl Fn(Block, Block) -> bool,
) -> bool {
    if !dominates(destination, use_block) {
        return false;
    }
    let mut source_seen = false;
    for &predecessor in incoming {
        if predecessor == source {
            if source_seen {
                return false;
            }
            source_seen = true;
        } else if !dominates(destination, predecessor) {
            return false;
        }
    }
    source_seen
}

impl<Block: Copy + Eq + Hash> BlockDominance<Block> {
    pub(super) fn dominates(&self, definition: Block, use_block: Block) -> bool {
        block_dominates(&self.reachable, &self.dominators, definition, use_block)
    }
}

// The same computation is used for a live function and for a projected CFG
// whose new blocks have no arena identities yet.
pub(super) fn compute_block_dominance<'graph, Block: Copy + Eq + Hash + 'graph>(
    blocks: &[Block],
    successors: impl Fn(Block) -> &'graph [Block],
    predecessors: impl Fn(Block) -> &'graph [Block],
) -> BlockDominance<Block> {
    let mut reachable = HashSet::new();
    let Some(&entry) = blocks.first() else {
        return BlockDominance {
            reachable,
            dominators: HashMap::new(),
        };
    };
    let mut worklist = VecDeque::from([entry]);
    while let Some(block_id) = worklist.pop_front() {
        if !reachable.insert(block_id) {
            continue;
        }
        for succ in successors(block_id) {
            if !reachable.contains(succ) {
                worklist.push_back(*succ);
            }
        }
    }
    let mut doms = HashMap::new();
    for &block in blocks {
        if reachable.contains(&block) {
            doms.insert(
                block,
                if block == entry {
                    HashSet::from([block])
                } else {
                    reachable.clone()
                },
            );
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for &block_id in blocks {
            if block_id == entry || !reachable.contains(&block_id) {
                continue;
            }
            let mut pred_sets = predecessors(block_id)
                .iter()
                .filter(|pred| reachable.contains(pred))
                .filter_map(|pred| doms.get(pred).cloned());
            let mut new_set = pred_sets.next().unwrap_or_default();
            for pred_set in pred_sets {
                new_set = new_set.intersection(&pred_set).copied().collect();
            }
            new_set.insert(block_id);
            if doms.get(&block_id) != Some(&new_set) {
                doms.insert(block_id, new_set);
                changed = true;
            }
        }
    }
    BlockDominance {
        reachable,
        dominators: doms,
    }
}

fn block_dominates<Block: Copy + Eq + Hash>(
    reachable: &HashSet<Block>,
    dominators: &HashMap<Block, HashSet<Block>>,
    definition: Block,
    use_block: Block,
) -> bool {
    if definition == use_block {
        return true;
    }
    if !reachable.contains(&use_block) {
        return reachable.contains(&definition);
    }
    reachable.contains(&definition)
        && dominators
            .get(&use_block)
            .is_some_and(|blocks| blocks.contains(&definition))
}

/// The predecessor map, read off [`FunctionCfg`] rather than re-derived by
/// transposing its edge list — `pred_iterator` is a use-list view and the
/// edge list is in block order, so the two answer in different orders.
fn compute_predecessors<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    function: FunctionValue<'ctx, Dyn, B, C>,
    cfg: &FunctionCfg<'ctx, B>,
) -> HashMap<ValueSlot, Vec<ValueSlot>> {
    function
        .stored_basic_blocks()
        .map(|bb| {
            let block_id = bb.to_erased().slot_trusting_same_module();
            (block_id, cfg.predecessor_slots(block_id).to_vec())
        })
        .collect()
}

fn compute_instruction_maps<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    function: FunctionValue<'ctx, Dyn, B, C>,
) -> HashMap<ValueSlot, InstructionPosition> {
    let mut positions = HashMap::new();
    for block in function.stored_basic_blocks() {
        let block_id = block.to_erased().slot_trusting_same_module();
        for (index, inst) in block.stored_instructions().enumerate() {
            let inst_id = inst.to_erased().slot_trusting_same_module();
            let ValueKindData::Instruction(data) = &inst.as_erased().data().kind else {
                continue;
            };
            let kind = match &data.kind {
                InstructionKindData::Invoke(invoke) => DefinitionKind::Invoke {
                    normal: invoke.normal_dest.get(),
                },
                InstructionKindData::CallBr(_) => DefinitionKind::CallBr,
                InstructionKindData::Phi(phi) => DefinitionKind::Phi {
                    incoming: phi.incoming.borrow().iter().map(|(_, b)| *b).collect(),
                },
                _ => DefinitionKind::Ordinary,
            };
            positions.insert(
                inst_id,
                InstructionPosition {
                    block: block_id,
                    index,
                    kind,
                },
            );
        }
    }
    positions
}
