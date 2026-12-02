//! Function-scoped memory def-use graph from LLVM's `Analysis/MemorySSA.h`.

use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::analysis::{
    FunctionAnalysis, FunctionAnalysisInvalidator, FunctionAnalysisManager, FunctionAnalysisResult,
    PrefetchableAnalysis, PreservedAnalyses,
};
use crate::atomic_ordering::AtomicOrdering::{NotAtomic, Unordered};
use crate::cfg::FunctionCfg;
use crate::dominator_tree::{DominatorTree, DominatorTreeAnalysis};
use crate::instruction::{
    Classified::Inst,
    InstructionKind::{Load, Store},
};
use crate::intrinsics::IntrinsicId;
use crate::value::ValueSlotAccess;
use crate::{
    AAManager, AAResults, BlockId, Branded, Dyn, FunctionView, InstructionView, IrResult,
    ModRefInfo, ModuleBrand, ReadOnly, ValueCategory, ValueId, VerifiedRead,
};

/// A memory version established on entry, by a definition, or at a join.
#[derive(Branded)]
pub enum MemoryVersion<B: ModuleBrand> {
    /// State before the first instruction.
    LiveOnEntry,
    /// State after the instruction identified by this ID.
    Definition(ValueId<B>),
    /// State merged by the memory phi at this block's entry.
    Phi(BlockId<Dyn, B>),
}

/// One incoming CFG edge of a memory phi. Duplicate edges have separate entries.
#[derive(Branded)]
pub struct MemoryIncoming<B: ModuleBrand> {
    /// Source block of this edge.
    pub predecessor: BlockId<Dyn, B>,
    /// Memory version at the end of the source block.
    pub version: MemoryVersion<B>,
}

/// An instruction's role in the memory graph.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum MemoryAccessKind {
    /// Reads the incoming version.
    Use,
    /// Produces a new version, including instructions with ordering effects.
    Def,
}

/// A memory use or definition in instruction order.
#[derive(Branded)]
pub struct MemoryAccess<B: ModuleBrand> {
    /// The instruction represented by this node.
    pub instruction: ValueId<B>,
    /// Whether this node creates a version.
    pub kind: MemoryAccessKind,
    /// The structural version immediately before the instruction.
    pub defining: MemoryVersion<B>,
}

#[derive(Branded)]
#[branded(Debug)]
struct MemoryBlock<B: ModuleBrand> {
    phi: Option<Vec<MemoryIncoming<B>>>,
    accesses: Vec<MemoryAccess<B>>,
}

/// Cached graph storage. Request [`MemorySsaRead`] to query a current graph.
pub struct MemorySsa<B: ModuleBrand> {
    blocks: HashMap<BlockId<Dyn, B>, MemoryBlock<B>>,
    positions: HashMap<ValueId<B>, AccessPosition<B>>,
}

struct AccessPosition<B: ModuleBrand> {
    block: BlockId<Dyn, B>,
    index: usize,
}

/// The function analysis that computes MemorySSA with AA and dominators.
#[derive(Clone, Copy, Debug, Default)]
pub struct MemorySsaAnalysis;

impl<'ctx, B: ModuleBrand> FunctionAnalysis<'ctx, B> for MemorySsaAnalysis {
    type Result = MemorySsa<B>;

    fn run<'read>(
        &self,
        function: FunctionView<'read, B>,
        manager: &mut FunctionAnalysisManager<'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'read,
    {
        let read = VerifiedRead::for_pass(function.module())?;
        AAManager::ensure_registered(manager);
        let alias = manager
            .result::<AAManager, _>(function)?
            .for_read(&read, function.id())?;
        DominatorTreeAnalysis::ensure_registered(manager);
        let dominators = manager.result::<DominatorTreeAnalysis, _>(function)?;
        MemorySsa::build(&alias, dominators)
    }
}

impl<'ctx, B: ModuleBrand> PrefetchableAnalysis<'ctx, B> for MemorySsaAnalysis {
    fn ensure_registered(manager: &mut FunctionAnalysisManager<'ctx, B>) {
        manager.ensure_registered_default::<Self>();
    }
}

impl<'ctx, B: ModuleBrand> FunctionAnalysisResult<'ctx, B> for MemorySsa<B> {
    fn invalidate<'read>(
        &mut self,
        _: FunctionView<'read, B>,
        _: &PreservedAnalyses,
        invalidator: &mut FunctionAnalysisInvalidator<'_, 'ctx, B>,
    ) -> IrResult<bool>
    where
        'ctx: 'read,
    {
        Ok(!invalidator.consulted_result_preserved()
            || invalidator.invalidate::<AAManager>()?
            || invalidator.invalidate::<DominatorTreeAnalysis>()?)
    }
}

/// A verified function handler's live MemorySSA query.
pub struct MemorySsaRead<'read, B: ModuleBrand> {
    pub(crate) graph: &'read MemorySsa<B>,
    pub(crate) alias: AAResults<'read, B>,
    pub(crate) dominators: &'read DominatorTree,
}

impl<'read, B: ModuleBrand> MemorySsaRead<'read, B> {
    /// The function represented by this graph.
    pub fn function(&self) -> FunctionView<'read, B> {
        self.alias.function()
    }

    /// Ordered memory accesses for a block in this graph.
    pub fn accesses(&self, block: BlockId<Dyn, B>) -> Option<&[MemoryAccess<B>]> {
        self.graph
            .blocks
            .get(&block)
            .map(|data| data.accesses.as_slice())
    }

    /// Incoming edges of the block's memory phi, if present.
    pub fn phi(&self, block: BlockId<Dyn, B>) -> Option<&[MemoryIncoming<B>]> {
        self.graph.blocks.get(&block)?.phi.as_deref()
    }

    /// The memory node for this instruction ID, if present.
    pub fn access(&self, instruction: ValueId<B>) -> Option<&MemoryAccess<B>> {
        self.graph.access(instruction)
    }

    /// Check instruction order, def-use links and the incoming version for
    /// each CFG edge of every memory phi.
    pub fn verify(&self) -> IrResult<()> {
        self.graph.verify(&self.alias, self.dominators)
    }

    /// Find a conservative clobber for an ordinary load. A phi represents an
    /// unresolved merge. Ordered operations and unmodeled definitions stop
    /// the walk. Returns `None` for unreachable loads and other instructions
    /// outside the modeled read subset.
    pub fn load_clobber(
        &self,
        instruction: InstructionView<'read, B, ReadOnly>,
    ) -> IrResult<Option<MemoryVersion<B>>> {
        let memory = self.alias.memory_instruction(instruction)?;
        let Inst(Load(load)) = instruction.classify() else {
            return Ok(None);
        };
        if load.is_volatile()
            || load.ordering() != NotAtomic
            || instruction
                .parent_slot()
                .is_none_or(|block| self.dominators.dominator_depth(block).is_none())
        {
            return Ok(None);
        }
        let access = self
            .access(instruction.to_erased().id())
            .ok_or(MemorySsaViolation::InstructionOrder)?;
        let location = memory
            .single_access_location()
            .ok_or(MemorySsaViolation::InstructionOrder)?;
        let mut version = access.defining;
        // A structural def chain is acyclic until it reaches a phi. The
        // budget also bounds work if successive stores all prove disjoint.
        // The upstream walker stops on the definition that uses the final
        // budget unit, before attempting to skip it.
        for _ in 1..DEFAULT_WALK_LIMIT {
            let MemoryVersion::Definition(id) = version else {
                break;
            };
            let Some(defining) = self.graph.access(id) else {
                return Err(MemorySsaViolation::DefiningAccess.into());
            };
            if defining.kind != MemoryAccessKind::Def {
                return Err(MemorySsaViolation::DefiningAccess.into());
            }
            let Some(definition) = self.instruction(id) else {
                return Err(MemorySsaViolation::InstructionOrder.into());
            };
            let Inst(Store(store)) = definition.classify() else {
                break;
            };
            if store.is_volatile()
                || store.ordering() != NotAtomic
                || self
                    .alias
                    .mod_ref_at(&self.alias.memory_instruction(definition)?, &location)?
                    != ModRefInfo::NoModRef
            {
                break;
            }
            version = defining.defining;
        }
        Ok(Some(version))
    }

    pub(crate) fn instruction(
        &self,
        instruction: ValueId<B>,
    ) -> Option<InstructionView<'read, B, ReadOnly>> {
        let module = self.function().module();
        let value = module.try_view(instruction)?;
        (value.category() == ValueCategory::Instruction)
            .then(|| InstructionView::from_parts(value.slot_trusting_same_module(), value.module()))
    }
}

const DEFAULT_WALK_LIMIT: usize = 100;

/// Structural failures found by the MemorySSA verifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, thiserror::Error)]
pub enum MemorySsaViolation {
    /// The per-block list differs from the function's memory instructions.
    #[error("MemorySSA access list does not match instruction order")]
    InstructionOrder,
    /// A defining link skips a structural definition or fails to dominate.
    #[error("MemorySSA has an incorrect defining access")]
    DefiningAccess,
    /// A phi is missing, extra, or has an incorrect incoming edge.
    #[error("MemorySSA has an incorrect memory phi")]
    IncomingEdges,
}

struct DominanceOrder<B: ModuleBrand> {
    parents: HashMap<BlockId<Dyn, B>, BlockId<Dyn, B>>,
    ranks: HashMap<BlockId<Dyn, B>, DominanceRank>,
    blocks: Vec<BlockId<Dyn, B>>,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct DominanceRank {
    depth: usize,
    index: usize,
}

impl<B: ModuleBrand> DominanceOrder<B> {
    fn new(function: FunctionView<'_, B>, dominators: &DominatorTree) -> Self {
        let mut blocks = Vec::new();
        let mut parents = HashMap::new();
        let owner = function.module().id();
        for block in function.basic_blocks() {
            let id = block.id();
            let slot = block
                .as_basic_block()
                .to_erased()
                .slot_trusting_same_module();
            blocks.push((id, dominators.dominator_depth(slot)));
            if let Some(parent) = dominators.immediate_dominator(slot) {
                parents.insert(id, BlockId::from_raw(owner, parent));
            }
        }
        blocks.sort_by_key(|(_, depth)| depth.unwrap_or(usize::MAX));
        let ranks = blocks
            .iter()
            .enumerate()
            .filter_map(|(index, &(id, depth))| {
                Some((
                    id,
                    DominanceRank {
                        depth: depth?,
                        index,
                    },
                ))
            })
            .collect();
        Self {
            parents,
            ranks,
            blocks: blocks.into_iter().map(|(id, _)| id).collect(),
        }
    }

    // IDFCalculatorBase::calculate for forward, unpruned SSA. Use the
    // function's block order to break ties since the graph exposes block IDs
    // rather than the transient placement order.
    fn phi_blocks(
        &self,
        cfg: &FunctionCfg<'_, B>,
        definitions: HashSet<BlockId<Dyn, B>>,
    ) -> HashSet<BlockId<Dyn, B>> {
        if definitions.is_empty() {
            return HashSet::new();
        }
        let mut children = HashMap::<_, Vec<_>>::new();
        for &block in &self.blocks {
            if let Some(&parent) = self.parents.get(&block) {
                children.entry(parent).or_default().push(block);
            }
        }
        let mut pending = BinaryHeap::from_iter(
            definitions
                .iter()
                .filter_map(|block| self.ranks.get(block).copied()),
        );
        let mut visited = definitions.clone();
        let mut worklist = Vec::new();
        let mut phis = HashSet::new();
        while let Some(root) = pending.pop() {
            worklist.push(self.blocks[root.index]);
            while let Some(block) = worklist.pop() {
                for successor in cfg.successors(block) {
                    if let Some(&rank) = self.ranks.get(&successor)
                        && rank.depth <= root.depth
                        && phis.insert(successor)
                        && !definitions.contains(&successor)
                    {
                        pending.push(rank);
                    }
                }
                worklist.extend(
                    children
                        .get(&block)
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|child| visited.insert(*child)),
                );
            }
        }
        phis
    }

    fn incoming(
        &self,
        ends: &HashMap<BlockId<Dyn, B>, MemoryVersion<B>>,
        block: BlockId<Dyn, B>,
    ) -> MemoryVersion<B> {
        self.parents
            .get(&block)
            .and_then(|parent| ends.get(parent))
            .copied()
            .unwrap_or(MemoryVersion::LiveOnEntry)
    }

    fn phi_predecessors(
        &self,
        cfg: &FunctionCfg<'_, B>,
        entry: Option<BlockId<Dyn, B>>,
        phis: &HashSet<BlockId<Dyn, B>>,
    ) -> HashMap<BlockId<Dyn, B>, Vec<BlockId<Dyn, B>>> {
        if phis.is_empty() {
            return HashMap::new();
        }

        // SemiNCAInfo::runDFS and attachNewSubtree
        // (GenericDomTreeConstruction.h) append dominator-tree children in
        // CFG discovery order. The existing tree supplies the parent links.
        let mut children = HashMap::<_, Vec<_>>::new();
        let mut pending: Vec<_> = entry.into_iter().collect();
        let mut visited = HashSet::new();
        while let Some(block) = pending.pop() {
            if !visited.insert(block) {
                continue;
            }
            if let Some(&parent) = self.parents.get(&block) {
                children.entry(parent).or_default().push(block);
            }
            pending.extend(cfg.successors(block).rev());
        }

        let mut predecessors = HashMap::<_, Vec<_>>::new();
        let mut append_edges = |block| {
            for successor in cfg.successors(block).filter(|target| phis.contains(target)) {
                predecessors.entry(successor).or_default().push(block);
            }
        };
        // MemorySSA::renamePass fills successor phis in dominator preorder.
        // markUnreachableAsLiveOnEntry then appends the remaining edges in
        // function order, which the stable depth sort retains.
        pending.extend(entry);
        while let Some(block) = pending.pop() {
            append_edges(block);
            if let Some(children) = children.get(&block) {
                pending.extend(children.iter().rev().copied());
            }
        }
        for &block in &self.blocks {
            if !visited.contains(&block) {
                append_edges(block);
            }
        }
        predecessors
    }
}

impl<B: ModuleBrand> MemorySsa<B> {
    fn access(&self, instruction: ValueId<B>) -> Option<&MemoryAccess<B>> {
        let position = self.positions.get(&instruction)?;
        self.blocks
            .get(&position.block)?
            .accesses
            .get(position.index)
    }

    fn build(alias: &AAResults<'_, B>, dominators: &DominatorTree) -> IrResult<Self> {
        let function = alias.function();
        let cfg = FunctionCfg::new(function.as_function());
        let order = DominanceOrder::new(function, dominators);
        let mut blocks = HashMap::new();
        let mut positions = HashMap::new();
        let mut definitions = HashSet::new();
        for block in function.basic_blocks() {
            let id = block.id();
            let mut accesses = Vec::new();
            let mut defines = false;
            for instruction in block.instructions() {
                if let Some(kind) = classify_access(alias, instruction)? {
                    defines |= kind == MemoryAccessKind::Def;
                    let instruction = instruction.to_erased().id();
                    positions.insert(
                        instruction,
                        AccessPosition {
                            block: id,
                            index: accesses.len(),
                        },
                    );
                    accesses.push(MemoryAccess {
                        instruction,
                        kind,
                        defining: MemoryVersion::LiveOnEntry,
                    });
                }
            }
            if defines && order.ranks.contains_key(&id) {
                definitions.insert(id);
            }
            blocks.insert(
                id,
                MemoryBlock {
                    phi: None,
                    accesses,
                },
            );
        }
        let phis = order.phi_blocks(&cfg, definitions);
        let mut ends = HashMap::new();
        // Rename in dominator order. Unreachable instructions keep liveOnEntry.
        for &id in &order.blocks {
            if !order.ranks.contains_key(&id) {
                continue;
            }
            let data = blocks
                .get_mut(&id)
                .ok_or(MemorySsaViolation::InstructionOrder)?;
            let mut current = if phis.contains(&id) {
                MemoryVersion::Phi(id)
            } else {
                order.incoming(&ends, id)
            };
            for access in &mut data.accesses {
                access.defining = current;
                if access.kind == MemoryAccessKind::Def {
                    current = MemoryVersion::Definition(access.instruction);
                }
            }
            ends.insert(id, current);
        }
        let entry = function.entry_block().map(|block| block.id());
        let mut predecessors = order.phi_predecessors(&cfg, entry, &phis);
        for id in phis {
            let data = blocks
                .get_mut(&id)
                .ok_or(MemorySsaViolation::IncomingEdges)?;
            data.phi = Some(
                predecessors
                    .remove(&id)
                    .ok_or(MemorySsaViolation::IncomingEdges)?
                    .into_iter()
                    .map(|predecessor| MemoryIncoming {
                        predecessor,
                        version: ends
                            .get(&predecessor)
                            .copied()
                            .unwrap_or(MemoryVersion::LiveOnEntry),
                    })
                    .collect(),
            );
        }
        Ok(Self { blocks, positions })
    }

    fn verify(&self, alias: &AAResults<'_, B>, dominators: &DominatorTree) -> IrResult<()> {
        let function = alias.function();
        let cfg = FunctionCfg::new(function.as_function());
        let order = DominanceOrder::new(function, dominators);
        let mut definitions = HashSet::new();
        let mut seen = 0;
        if self.blocks.len() != order.blocks.len() {
            return Err(MemorySsaViolation::InstructionOrder.into());
        }
        for block in function.basic_blocks() {
            let id = block.id();
            let data = self
                .blocks
                .get(&id)
                .ok_or(MemorySsaViolation::InstructionOrder)?;
            let mut accesses = data.accesses.iter();
            let mut defines = false;
            for instruction in block.instructions() {
                let Some(kind) = classify_access(alias, instruction)? else {
                    continue;
                };
                let instruction = instruction.to_erased().id();
                let access = accesses
                    .next()
                    .ok_or(MemorySsaViolation::InstructionOrder)?;
                let position = self
                    .positions
                    .get(&instruction)
                    .ok_or(MemorySsaViolation::InstructionOrder)?;
                if access.instruction != instruction
                    || access.kind != kind
                    || position.block != id
                    || position.index != data.accesses.len() - accesses.len() - 1
                {
                    return Err(MemorySsaViolation::InstructionOrder.into());
                }
                seen += 1;
                defines |= kind == MemoryAccessKind::Def;
            }
            if accesses.next().is_some() {
                return Err(MemorySsaViolation::InstructionOrder.into());
            }
            if defines && order.ranks.contains_key(&id) {
                definitions.insert(id);
            }
        }
        if seen != self.positions.len() {
            return Err(MemorySsaViolation::InstructionOrder.into());
        }
        let phis = order.phi_blocks(&cfg, definitions);
        let mut ends = HashMap::new();
        for &id in &order.blocks {
            let data = self
                .blocks
                .get(&id)
                .ok_or(MemorySsaViolation::InstructionOrder)?;
            if data.phi.is_some() != phis.contains(&id) {
                return Err(MemorySsaViolation::IncomingEdges.into());
            }
            let reachable = order.ranks.contains_key(&id);
            let mut current = if data.phi.is_some() {
                MemoryVersion::Phi(id)
            } else {
                order.incoming(&ends, id)
            };
            for access in &data.accesses {
                if access.defining != current {
                    return Err(MemorySsaViolation::DefiningAccess.into());
                }
                if reachable && access.kind == MemoryAccessKind::Def {
                    current = MemoryVersion::Definition(access.instruction);
                }
            }
            ends.insert(id, current);
        }
        let entry = function.entry_block().map(|block| block.id());
        let mut predecessors = order.phi_predecessors(&cfg, entry, &phis);
        for id in phis {
            let incoming = self
                .blocks
                .get(&id)
                .and_then(|data| data.phi.as_deref())
                .ok_or(MemorySsaViolation::IncomingEdges)?;
            let predecessors = predecessors
                .remove(&id)
                .ok_or(MemorySsaViolation::IncomingEdges)?;
            if incoming.len() != predecessors.len()
                || incoming
                    .iter()
                    .zip(predecessors)
                    .any(|(incoming, predecessor)| {
                        incoming.predecessor != predecessor
                            || ends.get(&predecessor) != Some(&incoming.version)
                    })
            {
                return Err(MemorySsaViolation::IncomingEdges.into());
            }
        }
        Ok(())
    }
}

fn classify_access<B: ModuleBrand>(
    alias: &AAResults<'_, B>,
    instruction: InstructionView<'_, B, ReadOnly>,
) -> IrResult<Option<MemoryAccessKind>> {
    // MemorySSA::createNewAccess omits these control and annotation intrinsics.
    if matches!(
        instruction.called_intrinsic(),
        Some(
            IntrinsicId::ALLOW_RUNTIME_CHECK
                | IntrinsicId::ALLOW_UBSAN_CHECK
                | IntrinsicId::ASSUME
                | IntrinsicId::EXPERIMENTAL_NOALIAS_SCOPE_DECL
                | IntrinsicId::PSEUDOPROBE
        )
    ) {
        return Ok(None);
    }
    if instruction.memory_mod_ref() == ModRefInfo::NoModRef {
        return Ok(None);
    }
    let ordered = match instruction.classify() {
        Inst(Load(load)) => load.is_volatile() || !matches!(load.ordering(), NotAtomic | Unordered),
        Inst(Store(store)) => {
            store.is_volatile() || !matches!(store.ordering(), NotAtomic | Unordered)
        }
        _ => false,
    };
    let effect = alias.mod_ref(&alias.memory_instruction(instruction)?)?;
    if ordered || matches!(effect, ModRefInfo::Mod | ModRefInfo::ModRef) {
        Ok(Some(MemoryAccessKind::Def))
    } else if effect == ModRefInfo::Ref {
        Ok(Some(MemoryAccessKind::Use))
    } else {
        Ok(None)
    }
}

#[cfg(all(test, feature = "macros"))]
mod tests {
    use super::*;
    use crate::{IrBuilder, IrError, Linkage, module_new};

    /// llvmkit-specific negative test for
    /// `llvm/lib/Analysis/MemorySSA.cpp::MemorySSA::verifyMemorySSA`.
    #[test]
    fn verifier_rejects_a_load_link_that_skips_a_definition() -> IrResult<()> {
        let mut module = module_new!("memory-ssa-verifier")?;
        let mut layout = module.layout_token();
        let context = layout.module();
        let function = context.add_typed_function::<i32, (), _>("f", Linkage::External)?;
        let block = context.view(function).append_basic_block(context, "entry");
        let builder = IrBuilder::at_end(&mut layout, block)?;
        let slot = builder.alloca(context.i32_type(), "slot")?;
        builder.store(context.i32_type().const_int(7_u32), slot)?;
        let loaded = builder.int_load::<i32, _, _>(slot, "loaded")?;
        builder.ret(loaded)?;

        let module = module.verify()?;
        let read = module.verified_read();
        let function = function.as_function().as_dyn();
        let dominators = DominatorTree::new(module.view(function));
        let alias = AAResults::with_basic_aa(&read, function)?;
        let mut graph = MemorySsa::build(&alias, &dominators)?;
        graph.verify(&alias, &dominators)?;

        let block = alias.function().entry_block().unwrap().id();
        let last = graph
            .blocks
            .get_mut(&block)
            .unwrap()
            .accesses
            .last_mut()
            .unwrap();
        last.defining = MemoryVersion::LiveOnEntry;
        assert_eq!(
            graph.verify(&alias, &dominators),
            Err(IrError::MemorySsaVerification(
                MemorySsaViolation::DefiningAccess
            ))
        );
        Ok(())
    }
}
