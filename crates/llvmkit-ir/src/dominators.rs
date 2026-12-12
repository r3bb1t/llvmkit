//! Recompute-on-demand dominance queries. Mirrors the observable
//! `llvm::DominatorTree` behavior needed by the verifier and the
//! analysis/pass-manager substrate. It implements the [`CfgIncremental`]
//! preservation hook by rebuilding from scratch (correct-by-recompute);
//! a genuinely sub-linear incremental update algorithm is deferred.
//!
//! [`CfgIncremental`]: crate::pass_manager::analysis_manager::CfgIncremental

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

use super::basic_block::{BasicBlock, BasicBlockLabel};
use super::block_params::BlockParamsDyn;
use super::block_state::BlockTerminationState;
use super::capability::Capability;
use super::cfg::{BasicBlockEdge, FunctionCfg};
use super::function::FunctionValue;
use super::instruction::{InstructionKindData, InstructionView};
use super::marker::{Dyn, ReturnMarker};
use super::module::ModuleBrand;
use super::pass_context::{BasicBlockView, FunctionView};
use super::r#use::Use;
use super::value::{IsValue, SealedValueSlot, Value, ValueKindData, ValueSlot, ValueSlotAccess};
use super::value_id::BlockId;

/// Analysis marker for caching a [`DominatorTree`] in the new-pass-manager
/// substrate. Its invalidation rule is wired in `analysis.rs`: preserved by
/// itself, `AllAnalysesOnFunction`, or `CfgAnalyses`, matching LLVM's
/// `DominatorTree::invalidate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DominatorTreeAnalysis;

/// Forward dominator tree for one function. The tree stores only value IDs, so
/// cached analysis results do not borrow the module; query methods accept typed
/// handles and compare their stable IDs.
#[derive(Debug, Clone)]
pub struct DominatorTree {
    reachable: HashSet<ValueSlot>,
    dominators: HashMap<ValueSlot, HashSet<ValueSlot>>,
    predecessors: HashMap<ValueSlot, Vec<ValueSlot>>,
    normal_dest: HashMap<ValueSlot, ValueSlot>,
    phi_incoming_blocks: HashMap<ValueSlot, Vec<ValueSlot>>,
    instruction_parent: HashMap<ValueSlot, ValueSlot>,
    instruction_order: HashMap<ValueSlot, (ValueSlot, usize)>,
}

mod dominator_block_sealed {
    use crate::CrateOnly;
    use crate::value::SealedValueSlot;

    /// Seals [`DominatorTreeBlock`](super::DominatorTreeBlock), and carries the
    /// one method the tree needs from a block: its arena slot, compared with
    /// the slots the tree keyed its maps by. It lives here, behind the
    /// crate-only token (a `DominatorTreeBlock` bound in downstream code
    /// brings this module's supertrait methods into scope even though the
    /// trait cannot be named there, so without the token the method would be
    /// callable), and hands the slot back in a wrapper only llvmkit can open,
    /// so no public route hands out a block's bare slot.
    pub trait Sealed {
        fn dominator_block_id(self, _: CrateOnly) -> SealedValueSlot;
    }
}

use crate::CrateOnly;

/// Basic-block identity accepted by dominator-tree block queries.
pub trait DominatorTreeBlock<'ctx>: dominator_block_sealed::Sealed {}

impl<'ctx, R, S, B, C> dominator_block_sealed::Sealed
    for BasicBlock<'ctx, R, S, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    S: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    #[inline]
    fn dominator_block_id(self, _: CrateOnly) -> SealedValueSlot {
        // boundary (F2): Task 27
        // Compared with slots the tree stored for its own function; nothing
        // proves this block belongs to that function's module.
        SealedValueSlot(self.slot_trusting_same_module())
    }
}

impl<'ctx, R, S, B, C> DominatorTreeBlock<'ctx> for BasicBlock<'ctx, R, S, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    S: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
}

impl<'ctx, R, S, B, C> dominator_block_sealed::Sealed
    for &BasicBlock<'ctx, R, S, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    S: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    #[inline]
    fn dominator_block_id(self, _: CrateOnly) -> SealedValueSlot {
        // boundary (F2): Task 27
        SealedValueSlot(self.slot_trusting_same_module())
    }
}

impl<'ctx, R, S, B, C> DominatorTreeBlock<'ctx> for &BasicBlock<'ctx, R, S, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    S: BlockTerminationState,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
}

impl<R, B> dominator_block_sealed::Sealed for BlockId<R, B>
where
    R: ReturnMarker,
    B: ModuleBrand,
{
    #[inline]
    fn dominator_block_id(self, _: CrateOnly) -> SealedValueSlot {
        // boundary (F2): Task 27
        // The caller's block id, compared with slots the tree stored for its
        // own function; nothing proves the id belongs to that function's
        // module — the same read as the `BasicBlock` impls above.
        SealedValueSlot(self.slot_unchecked_at_marked_boundary())
    }
}

impl<'ctx, R, B> DominatorTreeBlock<'ctx> for BlockId<R, B>
where
    R: ReturnMarker,
    B: ModuleBrand,
{
}

impl<R, B> dominator_block_sealed::Sealed for &BlockId<R, B>
where
    R: ReturnMarker,
    B: ModuleBrand,
{
    #[inline]
    fn dominator_block_id(self, _: CrateOnly) -> SealedValueSlot {
        // boundary (F2): Task 27
        SealedValueSlot((*self).slot_unchecked_at_marked_boundary())
    }
}

impl<'ctx, R, B> DominatorTreeBlock<'ctx> for &BlockId<R, B>
where
    R: ReturnMarker,
    B: ModuleBrand,
{
}

impl<'ctx, R, B, C> dominator_block_sealed::Sealed
    for BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    #[inline]
    fn dominator_block_id(self, _: CrateOnly) -> SealedValueSlot {
        // boundary (F2): Task 27
        SealedValueSlot(self.slot_trusting_same_module())
    }
}

impl<'ctx, R, B, C> DominatorTreeBlock<'ctx> for BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
}

impl<'ctx, R, B, C> dominator_block_sealed::Sealed
    for &BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
    #[inline]
    fn dominator_block_id(self, _: CrateOnly) -> SealedValueSlot {
        // boundary (F2): Task 27
        SealedValueSlot(self.slot_trusting_same_module())
    }
}

impl<'ctx, R, B, C> DominatorTreeBlock<'ctx> for &BasicBlockLabel<'ctx, R, B, BlockParamsDyn, C>
where
    R: ReturnMarker,
    B: ModuleBrand + 'ctx,
    C: Capability,
{
}

impl<'ctx, B: ModuleBrand + 'ctx> dominator_block_sealed::Sealed for BasicBlockView<'ctx, B> {
    #[inline]
    fn dominator_block_id(self, _: CrateOnly) -> SealedValueSlot {
        // boundary (F2): Task 27
        SealedValueSlot(self.as_basic_block().slot_trusting_same_module())
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> DominatorTreeBlock<'ctx> for BasicBlockView<'ctx, B> {}

impl DominatorTree {
    pub(super) fn refresh_instruction_maps<B: ModuleBrand>(
        &mut self,
        function: FunctionView<'_, B>,
    ) {
        (
            self.instruction_parent,
            self.instruction_order,
            self.normal_dest,
            self.phi_incoming_blocks,
        ) = compute_instruction_maps(function.as_function());
    }

    /// Recompute dominance for `function` — a function of either capability:
    /// the tree only reads it.
    pub fn new<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        function: FunctionValue<'ctx, Dyn, B, C>,
    ) -> Self {
        compute(function)
    }

    /// Recalculate this tree for a function. Mirrors LLVM's `recalculate`.
    pub fn recalculate<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
        &mut self,
        function: FunctionValue<'ctx, Dyn, B, C>,
    ) {
        *self = compute(function);
    }

    /// Whether `block` is statically reachable from the entry block.
    pub fn is_reachable_from_entry<'ctx, B>(&self, block: B) -> bool
    where
        B: DominatorTreeBlock<'ctx>,
    {
        self.reachable
            .contains(&block.dominator_block_id(CrateOnly(())).0)
    }

    /// Inclusive block dominance. For an unreachable use block, LLVM answers
    /// as if every reachable block dominates it; an unreachable block only
    /// dominates itself.
    pub fn dominates_block<'ctx, A, B>(&self, a: A, b: B) -> bool
    where
        A: DominatorTreeBlock<'ctx>,
        B: DominatorTreeBlock<'ctx>,
    {
        let a_id = a.dominator_block_id(CrateOnly(())).0;
        let b_id = b.dominator_block_id(CrateOnly(())).0;
        if a_id == b_id {
            return true;
        }
        let a_reachable = self.reachable.contains(&a_id);
        let b_reachable = self.reachable.contains(&b_id);
        if !b_reachable {
            return a_reachable;
        }
        if !a_reachable {
            return false;
        }
        self.dominators
            .get(&b_id)
            .is_some_and(|doms| doms.contains(&a_id))
    }

    /// Strict block dominance.
    pub fn properly_dominates_block<'ctx, A, B>(&self, a: A, b: B) -> bool
    where
        A: DominatorTreeBlock<'ctx>,
        B: DominatorTreeBlock<'ctx>,
    {
        let a_id = a.dominator_block_id(CrateOnly(())).0;
        let b_id = b.dominator_block_id(CrateOnly(())).0;
        a_id != b_id && self.dominates_block_ids(a_id, b_id)
    }

    /// Whether instruction `def` dominates all ordinary uses in `user`.
    pub fn dominates_instruction<'ctx, B: ModuleBrand + 'ctx, C: Capability, C2: Capability>(
        &self,
        def: &InstructionView<'ctx, B, C>,
        user: &InstructionView<'ctx, B, C2>,
    ) -> bool {
        let use_bb = user.parent();
        let def_bb = def.parent();
        // boundary (F2): Task 27
        // `def` and `user` are the caller's; the tree's maps hold its own
        // function's slots, and nothing proves the three share a module.
        let def_id = def.slot_trusting_same_module();
        // boundary (F2): Task 27
        let user_id = user.slot_trusting_same_module();

        // `isReachableFromEntry(nullptr)` is false, since `getNode(nullptr)`
        // is null: an instruction in no block is in no reachable block, so a
        // use there is dominated ("any unreachable use is dominated") and a
        // definition there dominates nothing.
        let Some(use_bb) = use_bb else {
            return true;
        };
        if !self.is_reachable_from_entry(use_bb) {
            return true;
        }
        let Some(def_bb) = def_bb else {
            return false;
        };
        if !self.is_reachable_from_entry(def_bb) {
            return false;
        }
        if def_id == user_id {
            return false;
        }
        if is_invoke(def) || is_callbr(def) || is_phi(user) {
            return self.dominates_instruction_block(def, use_bb);
        }
        // boundary (F2): Task 27
        // Two ids' raw slots: `def` and `user` are the caller's, and nothing
        // proves they come from the same module.
        if def_bb.slot_unchecked_at_marked_boundary() != use_bb.slot_unchecked_at_marked_boundary()
        {
            return self.dominates_block(def_bb, use_bb);
        }
        self.instruction_comes_before(def_id, user_id)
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
        let use_bb_id = block.dominator_block_id(CrateOnly(())).0;
        let def_bb = def.parent();
        // boundary (F2): Task 27
        let def_id = def.slot_trusting_same_module();
        if !self.reachable.contains(&use_bb_id) {
            return true;
        }
        // As in `dominates_instruction`: a definition in no block is in no
        // reachable block, and `isReachableFromEntry(nullptr)` is false.
        let Some(def_bb) = def_bb else {
            return false;
        };
        if !self.is_reachable_from_entry(def_bb) {
            return false;
        }
        // boundary (F2): Task 27
        let def_bb_id = def_bb.slot_unchecked_at_marked_boundary();
        if def_bb_id == use_bb_id {
            return false;
        }
        if let Some(normal_dest) = self.normal_dest.get(&def_id).copied() {
            return self.dominates_edge_slots(def_bb_id, normal_dest, use_bb_id);
        }
        self.dominates_block_ids(def_bb_id, use_bb_id)
    }

    /// Whether `def` dominates this specific operand use. Non-instruction
    /// values (arguments, constants, globals, functions) dominate all uses.
    pub fn dominates_use<'ctx, B: ModuleBrand + 'ctx, C: Capability, C2: Capability>(
        &self,
        def: Value<'ctx, B, C>,
        use_edge: Use<'ctx, B, C2>,
    ) -> bool {
        let Ok(def_inst) = InstructionView::try_from(def) else {
            return true;
        };
        let Ok(user_inst) = InstructionView::try_from(use_edge.user()) else {
            return true;
        };
        // boundary (F2): Task 27
        let def_id = def_inst.slot_trusting_same_module();
        // boundary (F2): Task 27
        let user_id = user_inst.slot_trusting_same_module();
        let Some(def_bb_id) = self.instruction_parent.get(&def_id).copied() else {
            return false;
        };
        let use_bb_id = self.use_block_id(user_id, use_edge.index());

        if !self.reachable.contains(&use_bb_id) {
            return true;
        }
        if !self.reachable.contains(&def_bb_id) {
            return false;
        }
        if let Some(normal_dest) = self.normal_dest.get(&def_id).copied() {
            return self.dominates_edge_use_ids(def_bb_id, normal_dest, user_id, use_edge.index());
        }
        if def_bb_id != use_bb_id {
            return self.dominates_block_ids(def_bb_id, use_bb_id);
        }
        if self.phi_incoming_blocks.contains_key(&user_id) {
            return true;
        }
        self.instruction_comes_before(def_id, user_id)
    }

    /// Whether edge `edge` dominates all uses in `block`.
    pub fn dominates_edge<'ctx, EB, B>(&self, edge: BasicBlockEdge<EB>, block: B) -> bool
    where
        EB: ModuleBrand + 'ctx,
        B: DominatorTreeBlock<'ctx>,
    {
        self.dominates_edge_slots(
            // boundary (F2): Task 27
            // The caller's edge: its two block ids are looked up in the tree's
            // maps, and nothing proves they come from the tree's module.
            edge.start().slot_unchecked_at_marked_boundary(),
            // boundary (F2): Task 27
            edge.end().slot_unchecked_at_marked_boundary(),
            block.dominator_block_id(CrateOnly(())).0,
        )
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
        let Ok(user_inst) = InstructionView::try_from(use_edge.user()) else {
            return true;
        };
        // boundary (F2): Task 27
        let user_id = user_inst.slot_trusting_same_module();
        self.dominates_edge_use_ids(
            // boundary (F2): Task 27
            // As in `dominates_edge`: the caller's edge.
            edge.start().slot_unchecked_at_marked_boundary(),
            // boundary (F2): Task 27
            edge.end().slot_unchecked_at_marked_boundary(),
            user_id,
            use_edge.index(),
        )
    }

    fn dominates_edge_use_ids(
        &self,
        start_id: ValueSlot,
        end_id: ValueSlot,
        user_id: ValueSlot,
        use_index: u32,
    ) -> bool {
        if self
            .phi_incoming_blocks
            .get(&user_id)
            .is_some_and(|blocks| {
                let Some(index) = usize::try_from(use_index).ok() else {
                    return false;
                };
                blocks
                    .get(index)
                    .is_some_and(|incoming| *incoming == start_id)
                    && self.instruction_parent.get(&user_id).copied() == Some(end_id)
            })
        {
            return true;
        }
        let use_bb_id = self.use_block_id(user_id, use_index);
        self.dominates_edge_slots(start_id, end_id, use_bb_id)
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
        if let Some(&normal) = self.normal_dest.get(&definition) {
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

    fn use_block_id(&self, user_id: ValueSlot, use_index: u32) -> ValueSlot {
        if let Some(blocks) = self.phi_incoming_blocks.get(&user_id)
            && let Some(index) = usize::try_from(use_index).ok()
            && let Some(block_id) = blocks.get(index)
        {
            return *block_id;
        }
        self.instruction_parent
            .get(&user_id)
            .copied()
            .unwrap_or(user_id)
    }

    /// Recorded from the function's actual block lists, including
    /// unreachable blocks. Only valid for the body this tree describes.
    pub(super) fn instruction_position(&self, id: ValueSlot) -> Option<(ValueSlot, usize)> {
        self.instruction_order.get(&id).copied()
    }

    fn instruction_comes_before(&self, def: ValueSlot, user: ValueSlot) -> bool {
        let Some((def_bb, def_index)) = self.instruction_order.get(&def) else {
            return false;
        };
        let Some((user_bb, user_index)) = self.instruction_order.get(&user) else {
            return false;
        };
        def_bb == user_bb && def_index < user_index
    }
}

fn compute<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    function: FunctionValue<'ctx, Dyn, B, C>,
) -> DominatorTree {
    let cfg = FunctionCfg::new(function);
    let blocks: Vec<_> = function
        .basic_blocks()
        .map(|block| block.to_erased().slot_trusting_same_module())
        .collect();
    let dominance = compute_block_dominance(
        &blocks,
        |block| cfg.successor_slots(block),
        |block| cfg.predecessor_slots(block),
    );
    let predecessors = compute_predecessors(function, &cfg);
    let (instruction_parent, instruction_order, normal_dest, phi_incoming_blocks) =
        compute_instruction_maps(function);
    DominatorTree {
        reachable: dominance.reachable,
        dominators: dominance.dominators,
        predecessors,
        normal_dest,
        phi_incoming_blocks,
        instruction_parent,
        instruction_order,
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
        .basic_blocks()
        .map(|bb| {
            let block_id = bb.to_erased().slot_trusting_same_module();
            (block_id, cfg.predecessor_slots(block_id).to_vec())
        })
        .collect()
}

type InstructionMaps = (
    HashMap<ValueSlot, ValueSlot>,
    HashMap<ValueSlot, (ValueSlot, usize)>,
    HashMap<ValueSlot, ValueSlot>,
    HashMap<ValueSlot, Vec<ValueSlot>>,
);

fn compute_instruction_maps<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
    function: FunctionValue<'ctx, Dyn, B, C>,
) -> InstructionMaps {
    let mut parent = HashMap::new();
    let mut order = HashMap::new();
    let mut normal_dest = HashMap::new();
    let mut phi_incoming_blocks = HashMap::new();
    for block in function.basic_blocks() {
        let block_id = block.to_erased().slot_trusting_same_module();
        for (index, inst) in block.instructions().enumerate() {
            let inst_id = inst.to_erased().slot_trusting_same_module();
            parent.insert(inst_id, block_id);
            order.insert(inst_id, (block_id, index));
            if let ValueKindData::Instruction(data) = &inst.as_erased().data().kind {
                match &data.kind {
                    InstructionKindData::Invoke(invoke) => {
                        normal_dest.insert(inst_id, invoke.normal_dest.get());
                    }
                    InstructionKindData::Phi(phi) => {
                        phi_incoming_blocks.insert(
                            inst_id,
                            phi.incoming.borrow().iter().map(|(_, b)| *b).collect(),
                        );
                    }
                    _ => {}
                }
            }
        }
    }
    (parent, order, normal_dest, phi_incoming_blocks)
}

fn is_phi<B: ModuleBrand, C: Capability>(inst: &InstructionView<'_, B, C>) -> bool {
    matches!(
        &inst.as_erased().data().kind,
        ValueKindData::Instruction(data) if matches!(data.kind, InstructionKindData::Phi(_))
    )
}

fn is_invoke<B: ModuleBrand, C: Capability>(inst: &InstructionView<'_, B, C>) -> bool {
    matches!(
        &inst.as_erased().data().kind,
        ValueKindData::Instruction(data) if matches!(data.kind, InstructionKindData::Invoke(_))
    )
}

fn is_callbr<B: ModuleBrand, C: Capability>(inst: &InstructionView<'_, B, C>) -> bool {
    matches!(
        &inst.as_erased().data().kind,
        ValueKindData::Instruction(data) if matches!(data.kind, InstructionKindData::CallBr(_))
    )
}
