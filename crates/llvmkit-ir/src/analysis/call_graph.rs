//! Read-only eager call graph from `llvm/lib/Analysis/CallGraph.cpp`.

use std::collections::HashMap;

use super::value_tracking::pointer_analysis::strip_pointer_casts;
use super::value_tracking::value_from_slot;
use crate::abstract_call_site::callback_callee_indices;
use crate::adt::scc_iterator::SccIterator;
use crate::attributes::AttrKind;
use crate::function::address_taken::{AddressTakenQuery, address_is_taken};
use crate::pass_manager::analysis_manager::{ModuleAnalysis, ModuleAnalysisResult};
use crate::{
    Branded, Dyn, FunctionId, FunctionValue, IrResult, ModuleAnalysisInput, ModuleAnalysisQueries,
    ModuleBrand, ModuleId, ModuleView, ReturnMarker, ValueId, VerifiedRead,
};

/// Target of a real call instruction in the eager graph.
#[derive(Branded)]
pub enum CallTarget<B: ModuleBrand> {
    /// The named function and call site have the same function type.
    Function(FunctionId<Dyn, B>),
    /// LLVM's `CallsExternalNode`. Includes indirect calls and calls via aliases.
    External,
}

/// A function or one of LLVM's two external call-graph nodes.
#[derive(Branded)]
pub enum CallGraphNode<B: ModuleBrand> {
    Function(FunctionId<Dyn, B>),
    ExternalCalling,
    CallsExternal,
}

/// Edges leaving a function. LLVM's abstract edges carry no call-site ID.
#[derive(Branded)]
pub enum CallGraphEdge<B: ModuleBrand> {
    /// An actual `call`, `invoke`, or `callbr` instruction.
    Call {
        site: ValueId<B>,
        target: CallTarget<B>,
    },
    /// An abstract edge to a callback identified by `!callback`.
    Callback(FunctionId<Dyn, B>),
    /// An external declaration that may call back into unknown code.
    ExternalDeclaration,
}

/// An owned snapshot of LLVM's eager module call graph. A direct edge records
/// a symbol, including declarations and interposable definitions. A consumer
/// must establish exact-definition semantics before inferring effects from a
/// callee's body. Edges cover every block, including unreachable blocks.
/// A snapshot made directly with [`Self::new`] stays tied to the IR it was
/// built from. Use [`CallGraphRead`] in a pass to have the manager enforce
/// freshness across edits.
#[derive(Branded)]
#[branded(Debug)]
pub struct CallGraph<B: ModuleBrand> {
    module: ModuleId,
    callees: HashMap<FunctionId<Dyn, B>, Vec<CallGraphEdge<B>>>,
    external_entries: Vec<FunctionId<Dyn, B>>,
}

impl<B: ModuleBrand> CallGraph<B> {
    /// Build the eager graph over a verified read.
    ///
    /// # Errors
    /// Refuses callback attachments whose callee operand cannot be decoded.
    pub fn new(read: VerifiedRead<'_, B>) -> IrResult<Self> {
        let mut callees = HashMap::new();
        let mut external_entries = Vec::new();
        for view in read.module().functions()? {
            let function = view.as_function();
            let id = view.id();
            // CallGraph::addToCallGraph.
            if !function.linkage().is_local()
                || address_is_taken(function, AddressTakenQuery::CallGraph)?
            {
                external_entries.push(id);
            }

            // CallGraph::populateCallGraphNode.
            let mut edges = Vec::new();
            if function.stored_entry_block().is_none()
                && !function.has_fn_attribute(AttrKind::NoCallback)
            {
                edges.push(CallGraphEdge::ExternalDeclaration);
            }
            for block in view.stored_basic_blocks() {
                for instruction in block.stored_instructions() {
                    let Some(call) = instruction.call_parts() else {
                        continue;
                    };
                    let module = instruction.module;
                    let value = instruction.to_erased();
                    let target = call
                        .called_function(module)
                        .map_or(CallTarget::External, |callee| {
                            CallTarget::Function(callee.id())
                        });
                    edges.push(CallGraphEdge::Call {
                        site: value.id(),
                        target,
                    });
                    for index in callback_callee_indices(call, module)? {
                        let operand = value_from_slot(value, call.args[index].get());
                        let callee = strip_pointer_casts(operand).resolve_global_reference();
                        if let Ok(callback) = FunctionValue::try_from(callee) {
                            edges.push(CallGraphEdge::Callback(callback.id()));
                        }
                    }
                }
            }
            callees.insert(id, edges);
        }
        Ok(Self {
            module: read.module().id(),
            callees,
            external_entries,
        })
    }

    /// Functions in the graph, including disconnected definitions and declarations.
    pub fn functions(&self) -> impl ExactSizeIterator<Item = FunctionId<Dyn, B>> + '_ {
        self.callees.keys().copied()
    }

    /// Edges leaving the function in upstream traversal order. Returns
    /// `Ok(None)` when the function is absent from the snapshot.
    ///
    /// # Errors
    /// Rejects a function ID from a different module.
    pub fn callees<R: ReturnMarker>(
        &self,
        function: FunctionId<R, B>,
    ) -> IrResult<Option<&[CallGraphEdge<B>]>> {
        function.check_module(self.module)?;
        Ok(self.function_callees(function.as_dyn()))
    }

    /// Edges for an ID obtained from this graph.
    pub(super) fn function_callees(
        &self,
        function: FunctionId<Dyn, B>,
    ) -> Option<&[CallGraphEdge<B>]> {
        self.callees.get(&function).map(Vec::as_slice)
    }

    /// Targets of LLVM's `ExternalCallingNode`, in module order.
    pub fn external_entries(&self) -> &[FunctionId<Dyn, B>] {
        &self.external_entries
    }

    /// Strongly connected components reachable from LLVM's external entry
    /// node, in reverse topological order (callees before callers).
    pub fn components(&self) -> impl Iterator<Item = Vec<CallGraphNode<B>>> + '_ {
        SccIterator::new(CallGraphNode::ExternalCalling, |node| self.successors(node))
    }

    /// Components reachable from a selected function, including a local
    /// function with no callers. Returns `Ok(None)` when the function is
    /// absent from the snapshot.
    ///
    /// # Errors
    /// Rejects a function ID from a different module.
    pub fn components_from<R: ReturnMarker>(
        &self,
        root: FunctionId<R, B>,
    ) -> IrResult<Option<impl Iterator<Item = Vec<CallGraphNode<B>>> + '_>> {
        root.check_module(self.module)?;
        let root = root.as_dyn();
        Ok(self
            .callees
            .contains_key(&root)
            .then(|| SccIterator::new(CallGraphNode::Function(root), |node| self.successors(node))))
    }

    fn successors(&self, node: CallGraphNode<B>) -> impl Iterator<Item = CallGraphNode<B>> + '_ {
        let entries = match node {
            CallGraphNode::ExternalCalling => self.external_entries(),
            CallGraphNode::Function(_) | CallGraphNode::CallsExternal => &[],
        };
        let edges = match node {
            CallGraphNode::Function(function) => {
                self.function_callees(function).unwrap_or_default()
            }
            CallGraphNode::ExternalCalling | CallGraphNode::CallsExternal => &[],
        };
        entries
            .iter()
            .copied()
            .map(CallGraphNode::Function)
            .chain(edges.iter().map(|edge| match *edge {
                CallGraphEdge::Call {
                    target: CallTarget::Function(function),
                    ..
                }
                | CallGraphEdge::Callback(function) => CallGraphNode::Function(function),
                CallGraphEdge::Call {
                    target: CallTarget::External,
                    ..
                }
                | CallGraphEdge::ExternalDeclaration => CallGraphNode::CallsExternal,
            }))
    }
}

/// The eager call graph in the existing module analysis manager.
#[derive(Debug, Clone, Copy, Default)]
pub struct CallGraphAnalysis;

/// A typed module handler input. Register [`CallGraphAnalysis`] with
/// [`Analyses`](crate::Analyses) before running the handler.
pub type CallGraphRead<'read, B> = ModuleAnalysisInput<'read, B, CallGraphAnalysis, CallGraph<B>>;

impl<'ctx, B: ModuleBrand> ModuleAnalysis<'ctx, B> for CallGraphAnalysis {
    type Result = CallGraph<B>;

    fn run<'read>(
        &self,
        module: ModuleView<'read, B>,
        _: ModuleAnalysisQueries<'_, 'ctx, B>,
    ) -> IrResult<Self::Result>
    where
        'ctx: 'read,
    {
        CallGraph::new(VerifiedRead::for_pass(module)?)
    }
}

// CallGraph::invalidate uses the ordinary module-analysis preservation rule.
impl<'ctx, B: ModuleBrand> ModuleAnalysisResult<'ctx, B> for CallGraph<B> {}
