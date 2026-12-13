//! Resolve reaching definitions in an existing CFG before inserting PHIs.

use std::collections::{HashMap, HashSet};

use crate::phi_check::{check_incoming_availability, valid_phi_result_type};
use crate::r#type::TypeSlotAccess;
use crate::value::ValueSlotAccess;
use crate::{
    BlockError, BlockId, Branded, DominatorTree, Dyn, FunctionCfg, FunctionView, InstructionKind,
    InstructionView, IrError, IrResult, Module, ModuleBrand, PhiBatchIndex, PhiIncoming,
    PhiIncomingValue, PhiInsertion, PhiInsertionError, ReadOnly, TerminatorKind, Type, Unverified,
    ValueId, ViewIn,
};

/// A value supplied by a caller at the end of one block.
#[derive(Branded)]
#[branded(Clone, Copy, Debug)]
pub struct SsaDefinition<B: ModuleBrand> {
    block: BlockId<Dyn, B>,
    value: ValueId<B>,
}

impl<B: ModuleBrand> SsaDefinition<B> {
    /// State that `value` is available at the end of `block`.
    pub const fn new(block: BlockId<Dyn, B>, value: ValueId<B>) -> Self {
        Self { block, value }
    }
}

/// The program point for a reaching-definition query.
#[derive(Branded)]
#[branded(Clone, Copy, Debug)]
pub enum SsaPosition<B: ModuleBrand> {
    /// The point after the block's local definition, if it has one.
    EndOfBlock(BlockId<Dyn, B>),
    /// The value entering the block before its local definition.
    BeforeLocalDefinition(BlockId<Dyn, B>),
}

/// The value chosen by SSA repair and the PHIs inserted for that query.
#[derive(Branded)]
#[branded(Debug)]
pub struct SsaRepairResult<B: ModuleBrand> {
    value: ValueId<B>,
    inserted_phis: Vec<ValueId<B>>,
}

impl<B: ModuleBrand> SsaRepairResult<B> {
    /// The value available at the requested program point.
    pub fn value(&self) -> ValueId<B> {
        self.value
    }

    /// PHIs inserted while resolving the value.
    pub fn inserted_phis(&self) -> &[ValueId<B>] {
        &self.inserted_phis
    }
}

/// A definition cannot represent a value available at the end of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SsaRepairError {
    /// An invoke result is available through its normal edge.
    #[error("an invoke result cannot be registered at the end of its own block")]
    InvokeDefinitionRequiresEdge,
}

#[derive(Branded)]
#[branded(Clone, Copy, PartialEq, Eq)]
enum ReachingValue<B: ModuleBrand> {
    Existing(ValueId<B>),
    Planned(PhiBatchIndex),
}

impl<B: ModuleBrand> ReachingValue<B> {
    fn incoming(self) -> PhiIncomingValue<B> {
        match self {
            Self::Existing(value) => PhiIncomingValue::ExistingValue(value),
            Self::Planned(index) => PhiIncomingValue::BatchPhi(index),
        }
    }

    fn resolve(self, inserted: &[ValueId<B>]) -> ValueId<B> {
        match self {
            Self::Existing(value) => value,
            Self::Planned(index) => inserted[index.position()],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Node(usize);

#[derive(Clone, Copy)]
enum Traversal {
    Unvisited,
    Queued,
    Expanded,
    Numbered(usize),
}

struct BlockInformation<B: ModuleBrand> {
    block: Option<BlockId<Dyn, B>>,
    available: Option<ReachingValue<B>>,
    definition: Option<Node>,
    dominator: Option<Node>,
    traversal: Traversal,
    predecessors: Vec<Node>,
}

impl<B: ModuleBrand> BlockInformation<B> {
    fn new(
        block: Option<BlockId<Dyn, B>>,
        available: Option<ReachingValue<B>>,
        node: Node,
    ) -> Self {
        Self {
            block,
            available,
            definition: available.map(|_| node),
            dominator: None,
            traversal: Traversal::Unvisited,
            predecessors: Vec::new(),
        }
    }

    fn postorder(&self) -> usize {
        match self.traversal {
            Traversal::Numbered(number) => number,
            _ => unreachable!("dominance queries follow traversal"),
        }
    }
}

struct Solver<'edit, B: ModuleBrand> {
    cfg: FunctionCfg<'edit, B>,
    function: FunctionView<'edit, B>,
    available: HashMap<BlockId<Dyn, B>, ReachingValue<B>>,
    poison: ReachingValue<B>,
    result_type: Type<'edit, B, ReadOnly>,
    name: &'edit str,
    declarations: Vec<PhiInsertion<'edit, B>>,
}

impl<'edit, B: ModuleBrand> Solver<'edit, B> {
    fn block(
        &self,
        id: BlockId<Dyn, B>,
    ) -> IrResult<crate::BasicBlockLabel<'edit, Dyn, B, crate::BlockParamsDyn, ReadOnly>> {
        self.function.module().resolve(id)
    }

    /// SSAUpdaterTraits::FindPredecessorBlocks (SSAUpdater.cpp).
    fn predecessors(&self, id: BlockId<Dyn, B>) -> IrResult<Vec<BlockId<Dyn, B>>> {
        let block = self.block(id)?.to_block::<crate::Terminated>();
        if let Some(InstructionKind::Phi(phi)) = block
            .stored_instructions()
            .next()
            .and_then(|instruction| instruction.kind())
        {
            return Ok(phi.incomings().map(|(_, block)| block).collect());
        }
        Ok(self.cfg.predecessors(id).collect())
    }

    fn middle(&mut self, block: BlockId<Dyn, B>) -> IrResult<ReachingValue<B>> {
        // SSAUpdater::GetValueInMiddleOfBlock (SSAUpdater.cpp).
        if !self.available.contains_key(&block) {
            return self.end(block);
        }
        let incoming: Vec<_> = self
            .predecessors(block)?
            .into_iter()
            .map(|predecessor| Ok((predecessor, self.end(predecessor)?)))
            .collect::<IrResult<_>>()?;
        let Some(&(_, first)) = incoming.first() else {
            return Ok(self.poison);
        };
        if incoming.iter().all(|&(_, value)| value == first) {
            return Ok(first);
        }

        // IsEquivalentPHI uses a map, so parallel predecessors cannot match
        // an existing PHI via this particular fast path.
        let expected: HashMap<_, _> = incoming.iter().copied().collect();
        for (result, phi) in self.phis(block)? {
            if phi.incoming_count() == expected.len()
                && phi.incomings().all(|(value, predecessor)| {
                    expected.get(&predecessor) == Some(&ReachingValue::Existing(value.id()))
                })
            {
                return Ok(ReachingValue::Existing(result));
            }
        }

        let position = PhiBatchIndex::new(self.declarations.len());
        self.declarations.push(
            PhiInsertion::new(
                block,
                self.result_type,
                self.name,
                incoming
                    .into_iter()
                    .map(|(predecessor, value)| PhiIncoming::new(value.incoming(), predecessor))
                    .collect(),
            )
            .with_debug_location_from_body(),
        );
        Ok(ReachingValue::Planned(position))
    }

    fn phis(
        &self,
        block: BlockId<Dyn, B>,
    ) -> IrResult<
        impl Iterator<Item = (ValueId<B>, crate::PhiKind<'edit, B, ReadOnly>)> + use<'edit, B>,
    > {
        Ok(self
            .block(block)?
            .to_block::<crate::Terminated>()
            .stored_instructions()
            .map_while(|instruction| match instruction.kind() {
                Some(InstructionKind::Phi(phi)) => Some((instruction.to_erased().id(), phi)),
                _ => None,
            }))
    }

    fn end(&mut self, block: BlockId<Dyn, B>) -> IrResult<ReachingValue<B>> {
        if let Some(&available) = self.available.get(&block) {
            return Ok(available);
        }

        let mut graph = ReachingGraph {
            nodes: Vec::new(),
            by_block: HashMap::new(),
        };
        let traversal = graph.build(self, block)?;
        if traversal.postorder.is_empty() {
            self.available.insert(block, self.poison);
            return Ok(self.poison);
        }
        graph.find_dominators(self, traversal.entry, &traversal.postorder);
        graph.find_phi_placement(&traversal.postorder);
        graph.find_available_values(self, &traversal.postorder)?;
        Ok(graph.available_at(traversal.query))
    }
}

struct ReachingGraph<B: ModuleBrand> {
    nodes: Vec<BlockInformation<B>>,
    by_block: HashMap<BlockId<Dyn, B>, Node>,
}

struct TraversalResult {
    query: Node,
    entry: Node,
    postorder: Vec<Node>,
}

impl<B: ModuleBrand> core::ops::Index<Node> for ReachingGraph<B> {
    type Output = BlockInformation<B>;
    fn index(&self, node: Node) -> &Self::Output {
        &self.nodes[node.0]
    }
}

impl<B: ModuleBrand> core::ops::IndexMut<Node> for ReachingGraph<B> {
    fn index_mut(&mut self, node: Node) -> &mut Self::Output {
        &mut self.nodes[node.0]
    }
}

impl<B: ModuleBrand> ReachingGraph<B> {
    fn add(&mut self, block: Option<BlockId<Dyn, B>>, value: Option<ReachingValue<B>>) -> Node {
        let node = Node(self.nodes.len());
        self.nodes.push(BlockInformation::new(block, value, node));
        if let Some(block) = block {
            self.by_block.insert(block, node);
        }
        node
    }

    fn block(&self, node: Node) -> BlockId<Dyn, B> {
        self[node].block.expect("synthetic entry has no IR block")
    }

    /// SSAUpdaterImpl::BuildBlockList (SSAUpdaterImpl.h).
    fn build(
        &mut self,
        solver: &Solver<'_, B>,
        block: BlockId<Dyn, B>,
    ) -> IrResult<TraversalResult> {
        let query = self.add(Some(block), None);
        let mut work = vec![query];
        let mut roots = Vec::new();
        while let Some(node) = work.pop() {
            for block in solver.predecessors(self.block(node))? {
                let predecessor = match self.by_block.get(&block) {
                    Some(&predecessor) => predecessor,
                    None => {
                        let available = solver.available.get(&block).copied();
                        let predecessor = self.add(Some(block), available);
                        if available.is_some() {
                            roots.push(predecessor);
                        } else {
                            work.push(predecessor);
                        }
                        predecessor
                    }
                };
                self[node].predecessors.push(predecessor);
            }
        }
        let entry = self.add(None, None);
        for root in roots.into_iter().rev() {
            self[root].dominator = Some(entry);
            self[root].traversal = Traversal::Queued;
            work.push(root);
        }
        let mut next = 1;
        let mut postorder = Vec::new();
        while let Some(&node) = work.last() {
            if matches!(self[node].traversal, Traversal::Expanded) {
                self[node].traversal = Traversal::Numbered(next);
                next += 1;
                if self[node].available.is_none() {
                    postorder.push(node);
                }
                work.pop();
                continue;
            }
            self[node].traversal = Traversal::Expanded;
            for successor in solver.cfg.successors(self.block(node)) {
                if let Some(&successor) = self.by_block.get(&successor)
                    && matches!(self[successor].traversal, Traversal::Unvisited)
                {
                    self[successor].traversal = Traversal::Queued;
                    work.push(successor);
                }
            }
        }
        self[entry].traversal = Traversal::Numbered(next);
        Ok(TraversalResult {
            query,
            entry,
            postorder,
        })
    }

    /// SSAUpdaterImpl::IntersectDominators and FindDominators (SSAUpdaterImpl.h).
    fn intersect(&self, mut left: Node, mut right: Node) -> Node {
        while left != right {
            while self[left].postorder() < self[right].postorder() {
                let Some(parent) = self[left].dominator else {
                    return right;
                };
                left = parent;
            }
            while self[right].postorder() < self[left].postorder() {
                let Some(parent) = self[right].dominator else {
                    return left;
                };
                right = parent;
            }
        }
        left
    }

    fn find_dominators(&mut self, solver: &mut Solver<'_, B>, entry: Node, postorder: &[Node]) {
        loop {
            let mut changed = false;
            for &node in postorder.iter().rev() {
                let mut dominator = None;
                for index in 0..self[node].predecessors.len() {
                    let predecessor = self[node].predecessors[index];
                    if matches!(self[predecessor].traversal, Traversal::Unvisited) {
                        let block = self.block(predecessor);
                        solver.available.insert(block, solver.poison);
                        self[predecessor].available = Some(solver.poison);
                        self[predecessor].definition = Some(predecessor);
                        let next = self[entry].postorder();
                        self[predecessor].traversal = Traversal::Numbered(next);
                        self[entry].traversal = Traversal::Numbered(next + 1);
                    }
                    dominator = Some(match dominator {
                        None => predecessor,
                        Some(previous) => self.intersect(previous, predecessor),
                    });
                }
                if dominator.is_some() && self[node].dominator != dominator {
                    self[node].dominator = dominator;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// SSAUpdaterImpl::FindPHIPlacement (SSAUpdaterImpl.h).
    fn find_phi_placement(&mut self, postorder: &[Node]) {
        loop {
            let mut changed = false;
            for &node in postorder.iter().rev() {
                if self[node].definition == Some(node) {
                    continue;
                }
                let dominator = self[node]
                    .dominator
                    .expect("reachable node has a dominator");
                let mut definition = self[dominator].definition;
                for &predecessor in &self[node].predecessors {
                    let mut current = predecessor;
                    while current != dominator {
                        if self[current].definition == Some(current) {
                            definition = Some(node);
                            break;
                        }
                        current = self[current].dominator.expect("dominator chains meet");
                    }
                    if definition == Some(node) {
                        break;
                    }
                }
                if self[node].definition != definition {
                    self[node].definition = definition;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn available_at(&self, node: Node) -> ReachingValue<B> {
        self[self[node].definition.expect("resolved reaching definition")]
            .available
            .expect("resolved value")
    }

    /// SSAUpdaterImpl::FindAvailableVals (SSAUpdaterImpl.h). Batch references
    /// stand for CreateEmptyPHI until every operand has been computed.
    fn find_available_values(
        &mut self,
        solver: &mut Solver<'_, B>,
        postorder: &[Node],
    ) -> IrResult<()> {
        let mut new_phis = HashSet::new();
        let mut next = solver.declarations.len();
        // LLVM allocates the empty phis in this order but reports them in the
        // opposite order. The batch below also allocates in this order.
        for &node in postorder {
            if self[node].definition != Some(node) {
                continue;
            }
            let first = self[node].predecessors[0];
            let available = |pred: Node| self[pred].definition.and_then(|def| self[def].available);
            if let Some(value) = available(first)
                && self[node]
                    .predecessors
                    .iter()
                    .all(|&pred| available(pred) == Some(value))
            {
                self[node].definition = self[first].definition;
                self[node].available = Some(value);
                solver.available.insert(self.block(node), value);
                continue;
            }
            for (value, _) in solver.phis(self.block(node))? {
                if let Some(matched) = self.matches_phi(solver, node, value) {
                    for (node, value) in matched {
                        let value = ReachingValue::Existing(value);
                        self[node].available = Some(value);
                        solver.available.insert(self.block(node), value);
                    }
                    break;
                }
            }
            if self[node].available.is_none() {
                let value = ReachingValue::Planned(PhiBatchIndex::new(next));
                next += 1;
                self[node].available = Some(value);
                solver.available.insert(self.block(node), value);
                new_phis.insert(node);
            }
        }
        let mut declarations = Vec::new();
        for &node in postorder.iter().rev() {
            if self[node].definition != Some(node) {
                solver
                    .available
                    .insert(self.block(node), self.available_at(node));
            } else if new_phis.contains(&node) {
                declarations.push(PhiInsertion::new(
                    self.block(node),
                    solver.result_type,
                    solver.name,
                    self[node]
                        .predecessors
                        .iter()
                        .map(|&predecessor| {
                            PhiIncoming::new(
                                self.available_at(predecessor).incoming(),
                                self.block(predecessor),
                            )
                        })
                        .collect(),
                ));
            }
        }
        solver.declarations.extend(declarations.into_iter().rev());
        Ok(())
    }

    /// SSAUpdaterImpl::CheckIfPHIMatches and RecordMatchingPHIs.
    fn matches_phi(
        &self,
        solver: &Solver<'_, B>,
        node: Node,
        value: ValueId<B>,
    ) -> Option<Vec<(Node, ValueId<B>)>> {
        let mut tagged = HashMap::from([(node, value)]);
        let mut work = vec![value];
        while let Some(value) = work.pop() {
            let view = InstructionView::try_from(solver.function.module().try_view(value)?).ok()?;
            let InstructionKind::Phi(phi) = view.kind()? else {
                return None;
            };
            for (incoming, block) in phi.incomings() {
                let predecessor = self[*self.by_block.get(&block)?].definition?;
                if let Some(available) = self[predecessor].available {
                    if available != ReachingValue::Existing(incoming.id()) {
                        return None;
                    }
                    continue;
                }
                let incoming_phi = InstructionView::try_from(incoming).ok()?;
                if incoming_phi.stored_parent()? != self.block(predecessor)
                    || !matches!(incoming_phi.kind(), Some(InstructionKind::Phi(_)))
                {
                    return None;
                }
                if let Some(&previous) = tagged.get(&predecessor) {
                    if previous != incoming.id() {
                        return None;
                    }
                } else {
                    tagged.insert(predecessor, incoming.id());
                    work.push(incoming.id());
                }
            }
        }
        Some(tagged.into_iter().collect())
    }
}

pub(super) fn resolve<'edit, B: ModuleBrand>(
    module: &'edit Module<B, Unverified>,
    function: FunctionView<'edit, B>,
    position: SsaPosition<B>,
    result_type: Type<'edit, B, ReadOnly>,
    name: &'edit str,
    definitions: &[SsaDefinition<B>],
    insert: impl FnOnce(&[PhiInsertion<'edit, B>]) -> IrResult<Vec<ValueId<B>>>,
) -> IrResult<SsaRepairResult<B>> {
    module.core_ref().require_coherent()?;
    let owner = function.as_function().slot_trusting_same_module();
    let module_ref = module.capability_ref();
    let ty = result_type.slot_in(module.id())?;
    if !valid_phi_result_type(result_type) {
        return Err(PhiInsertionError::InvalidResultType {
            result_type: result_type.rendered(),
        }
        .into());
    }
    let cfg = FunctionCfg::from_admitted(function.as_function());
    let query = match position {
        SsaPosition::EndOfBlock(block) | SsaPosition::BeforeLocalDefinition(block) => block,
    };
    if !cfg.contains_block(query)? {
        return Err(BlockError::BlockNotInFunction.into());
    }
    let dominance = DominatorTree::from_admitted(function.as_function());
    let mut available = HashMap::with_capacity(definitions.len());
    for definition in definitions {
        if !cfg.contains_block(definition.block)? {
            return Err(BlockError::BlockNotInFunction.into());
        }
        let value = definition.value.resolve_checked(module_ref)?;
        if value.ty().slot_trusting_same_module() != ty {
            return Err(IrError::TypeIdentityMismatch {
                expected: result_type.rendered(),
                got: value.ty().rendered(),
            });
        }
        if let Ok(instruction) = InstructionView::try_from(value)
            && instruction.stored_parent() == Some(definition.block)
            && matches!(
                instruction.terminator_kind(),
                Some(TerminatorKind::Invoke(_))
            )
        {
            return Err(SsaRepairError::InvokeDefinitionRequiresEdge.into());
        }
        let block = definition.block.slot_in(module_ref)?;
        check_incoming_availability(&dominance, owner, value, block, block)?;
        available.insert(definition.block, ReachingValue::Existing(definition.value));
    }

    let mut solver = Solver {
        cfg,
        function,
        available,
        poison: ReachingValue::Existing(result_type.poison().as_erased().id()),
        result_type,
        name,
        declarations: Vec::new(),
    };
    let result = match position {
        SsaPosition::EndOfBlock(block) => solver.end(block)?,
        SsaPosition::BeforeLocalDefinition(block) => solver.middle(block)?,
    };
    let inserted_phis = insert(&solver.declarations)?;
    Ok(SsaRepairResult {
        value: result.resolve(&inserted_phis),
        inserted_phis,
    })
}
