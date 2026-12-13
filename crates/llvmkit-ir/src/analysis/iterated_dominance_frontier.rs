//! Forward iterated dominance frontiers for SSA construction.

use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::cfg::FunctionCfg;
use crate::dominators::DominatorTree;
use crate::error::BlockError;
use crate::{BlockId, Dyn, FunctionView, IrResult, ModuleBrand};

/// Forward iterated dominance frontier of the current function. Request this
/// as a read-handler parameter to acquire a verified CFG and the managed
/// dominator tree together.
///
/// Mirrors LLVM's `ForwardIDFCalculator` (`IteratedDominanceFrontier.h`).
/// Each call supplies its own definitions and optional liveness.
pub struct ForwardIdfCalculator<'read, B: ModuleBrand> {
    pub(crate) cfg: FunctionCfg<'read, B>,
    pub(crate) order: DominatorTraversal<B>,
}

impl<'read, B: ModuleBrand> ForwardIdfCalculator<'read, B> {
    pub(crate) fn new(function: FunctionView<'read, B>, dominators: &DominatorTree) -> Self {
        let cfg = FunctionCfg::from_admitted(function.as_function());
        let order = DominatorTraversal::new(function, dominators, &cfg);
        Self { cfg, order }
    }

    /// CFG snapshot from the same verified read as this calculator.
    pub fn cfg(&self) -> &FunctionCfg<'read, B> {
        &self.cfg
    }

    /// Compute the unpruned frontier in LLVM's calculation order.
    /// Definitions in unreachable blocks do not contribute to the frontier.
    ///
    /// # Errors
    ///
    /// Refuses IDs from another module or blocks outside the current function.
    pub fn calculate(
        &self,
        definitions: &HashSet<BlockId<Dyn, B>>,
    ) -> IrResult<Vec<BlockId<Dyn, B>>> {
        self.calculate_checked(definitions, None)
    }

    /// Compute the frontier in LLVM's calculation order, pruned by the
    /// supplied set of blocks where the value is live on entry.
    ///
    /// # Errors
    ///
    /// Refuses IDs from another module or blocks outside the current function.
    pub fn calculate_pruned(
        &self,
        definitions: &HashSet<BlockId<Dyn, B>>,
        live_in: &HashSet<BlockId<Dyn, B>>,
    ) -> IrResult<Vec<BlockId<Dyn, B>>> {
        self.calculate_checked(definitions, Some(live_in))
    }

    fn calculate_checked(
        &self,
        definitions: &HashSet<BlockId<Dyn, B>>,
        live_in: Option<&HashSet<BlockId<Dyn, B>>>,
    ) -> IrResult<Vec<BlockId<Dyn, B>>> {
        for &block in definitions.iter().chain(live_in.into_iter().flatten()) {
            if !self.cfg.contains_block(block)? {
                return Err(BlockError::BlockNotInFunction.into());
            }
        }
        Ok(self.calculate_in_function(definitions, live_in))
    }

    /// `IDFCalculatorBase::calculate` for the forward CFG.
    pub(crate) fn calculate_in_function(
        &self,
        definitions: &HashSet<BlockId<Dyn, B>>,
        live_in: Option<&HashSet<BlockId<Dyn, B>>>,
    ) -> Vec<BlockId<Dyn, B>> {
        let mut pending = BinaryHeap::new();
        let mut worklist = Vec::new();
        let capacity = live_in.map_or(0, HashSet::len);
        let mut seen_candidates = HashSet::with_capacity(capacity);
        let mut seen_children = HashSet::with_capacity(capacity);
        for definition in definitions {
            // The forward dominator tree has no node for an unreachable block.
            if let Some(&rank) = self.order.ranks.get(definition) {
                pending.push(rank);
                seen_children.insert(*definition);
            }
        }

        let mut frontier = Vec::new();
        while let Some(root) = pending.pop() {
            worklist.push(self.order.blocks[root.index]);
            while let Some(block) = worklist.pop() {
                for successor in self.cfg.successors(block) {
                    // LLVM dereferences getNode(Succ) here. A successor in a
                    // verified CFG of a reachable block is itself reachable.
                    let Some(&rank) = self.order.ranks.get(&successor) else {
                        continue;
                    };
                    if rank.depth > root.depth {
                        continue;
                    }
                    if !seen_candidates.insert(successor) {
                        continue;
                    }
                    if live_in.is_some_and(|blocks| !blocks.contains(&successor)) {
                        continue;
                    }
                    frontier.push(successor);
                    if !definitions.contains(&successor) {
                        pending.push(rank);
                    }
                }
                for &child in self.order.children(block) {
                    if seen_children.insert(child) {
                        worklist.push(child);
                    }
                }
            }
        }
        frontier
    }
}

pub(crate) struct DominatorTraversal<B: ModuleBrand> {
    parents: HashMap<BlockId<Dyn, B>, BlockId<Dyn, B>>,
    children: HashMap<BlockId<Dyn, B>, Vec<BlockId<Dyn, B>>>,
    ranks: HashMap<BlockId<Dyn, B>, DominanceRank>,
    pub(crate) blocks: Vec<BlockId<Dyn, B>>,
}

// LLVM orders the priority queue by tree level, then DFS-in number. Preorder
// has the same relative order as DFS-in and uniquely identifies reachable nodes.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct DominanceRank {
    depth: usize,
    preorder: usize,
    index: usize,
}

impl<B: ModuleBrand> DominatorTraversal<B> {
    fn new(
        function: FunctionView<'_, B>,
        dominators: &DominatorTree,
        cfg: &FunctionCfg<'_, B>,
    ) -> Self {
        let mut blocks = Vec::new();
        let mut parents = HashMap::new();
        let owner = function.module().id();
        for block in function.stored_basic_blocks() {
            let id = block.id();
            let slot = block.as_basic_block().slot_trusting_same_module();
            blocks.push((id, dominators.dominator_depth(slot)));
            if let Some(parent) = dominators.immediate_dominator(slot) {
                parents.insert(id, BlockId::from_raw(owner, parent));
            }
        }
        // SemiNCAInfo::runDFS and attachNewSubtree append dominator-tree
        // children in CFG discovery order.
        let entry = function
            .as_function()
            .stored_entry_block()
            .map(|block| block.id());
        let mut children = HashMap::<_, Vec<_>>::new();
        let mut pending: Vec<_> = entry.into_iter().collect();
        let mut visited = HashSet::new();
        while let Some(block) = pending.pop() {
            if !visited.insert(block) {
                continue;
            }
            if let Some(&parent) = parents.get(&block) {
                children.entry(parent).or_default().push(block);
            }
            pending.extend(cfg.successors(block).rev());
        }
        let mut preorder = HashMap::new();
        pending.extend(entry);
        while let Some(block) = pending.pop() {
            preorder.insert(block, preorder.len());
            if let Some(children) = children.get(&block) {
                pending.extend(children.iter().rev().copied());
            }
        }
        // Stable sort places reachable parents before children and retains
        // function order among unreachable blocks for MemorySSA renaming.
        blocks.sort_by_key(|(_, depth)| (depth.is_none(), *depth));
        let ranks = blocks
            .iter()
            .enumerate()
            .filter_map(|(index, &(id, depth))| {
                Some((
                    id,
                    DominanceRank {
                        depth: depth?,
                        preorder: *preorder.get(&id)?,
                        index,
                    },
                ))
            })
            .collect();
        Self {
            parents,
            children,
            ranks,
            blocks: blocks.into_iter().map(|(id, _)| id).collect(),
        }
    }

    pub(crate) fn parent(&self, block: BlockId<Dyn, B>) -> Option<BlockId<Dyn, B>> {
        self.parents.get(&block).copied()
    }

    pub(crate) fn children(&self, block: BlockId<Dyn, B>) -> &[BlockId<Dyn, B>] {
        self.children.get(&block).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn is_reachable(&self, block: BlockId<Dyn, B>) -> bool {
        self.ranks.contains_key(&block)
    }
}
