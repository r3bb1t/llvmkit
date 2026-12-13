//! Structural counterparts to LLVM's eager call-graph printer checks.

use std::collections::HashSet;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, CallGraph, CallGraphAnalysis, CallGraphEdge, CallGraphNode, CallGraphRead,
    CallTarget, Dyn, DynBrand, FunctionId, IrResult, Module, ModulePhases, Verified,
    iterative_module, run_module_pass,
};

const CALLBACK: &str = include_str!("fixtures/upstream/Analysis/CallGraph/callback-calls.ll");

fn verified(source: &str) -> IrResult<Module<DynBrand, Verified>> {
    parse_dynamic(source).expect("upstream IR parses").verify()
}

fn function(module: &Module<DynBrand, Verified>, name: &str) -> FunctionId<Dyn, DynBrand> {
    module.function_dyn(name).expect("fixture function exists")
}

/// `llvm/test/Analysis/CallGraph/callback-calls.ll` checks the real broker
/// edge followed by the abstract callback edge.
#[test]
fn callback_edges_follow_the_broker_call() -> IrResult<()> {
    let module = verified(CALLBACK)?;
    let caller = function(&module, "caller");
    let broker = function(&module, "broker");
    let callback = function(&module, "callback");
    let site = module
        .resolve(caller)?
        .entry_block()
        .expect("coherent function body")
        .unwrap()
        .instructions()?
        .next()
        .unwrap();
    let graph = CallGraph::new(module.verified_read())?;
    assert_eq!(
        graph.callees(caller)?,
        Some(
            [
                CallGraphEdge::Call {
                    site: site.to_erased().id(),
                    target: CallTarget::Function(broker)
                },
                CallGraphEdge::Callback(callback),
            ]
            .as_slice()
        )
    );
    assert_eq!(
        graph.callees(broker)?,
        Some([CallGraphEdge::ExternalDeclaration].as_slice())
    );
    Ok(())
}

/// `llvm/test/Analysis/CallGraph/ignore-callback-uses.ll` checks that the
/// callback argument alone does not give the outlined function an external caller.
#[test]
fn callback_only_uses_are_not_external_entries() -> IrResult<()> {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/CallGraph/ignore-callback-uses.ll"
    ))?;
    let graph = CallGraph::new(module.verified_read())?;
    assert_eq!(
        graph.external_entries(),
        [
            function(&module, "f"),
            function(&module, "__kmpc_fork_call")
        ]
    );
    assert_eq!(
        graph.callees(function(&module, "f"))?.unwrap().last(),
        Some(&CallGraphEdge::Callback(function(&module, "f..omp_par")))
    );
    Ok(())
}

/// `llvm/test/Analysis/CallGraph/2008-09-09-DirectCall.ll` checks the two
/// edges created when the same function is both callee and argument.
#[test]
fn direct_callee_used_as_argument_can_be_called_externally() -> IrResult<()> {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/CallGraph/2008-09-09-DirectCall.ll"
    ))?;
    let callee = function(&module, "callee");
    let caller = function(&module, "caller");
    let graph = CallGraph::new(module.verified_read())?;
    assert_eq!(graph.external_entries(), [callee, caller]);
    assert!(
        matches!(graph.callees(caller)?, Some([CallGraphEdge::Call { target: CallTarget::Function(id), .. }]) if *id == callee)
    );
    Ok(())
}

/// `llvm/test/Analysis/CallGraph/ignore-assumelike-calls.ll` checks the
/// external-entry list and edges through lifetime and memory intrinsics.
#[test]
fn assume_like_calls_and_unused_pointer_casts_do_not_take_addresses() -> IrResult<()> {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/CallGraph/ignore-assumelike-calls.ll"
    ))?;
    let graph = CallGraph::new(module.verified_read())?;
    let lifetime = function(&module, "llvm.lifetime.start.p0");
    let memset_default = function(&module, "llvm.memset.p0.i64");
    let memset_first = function(&module, "llvm.memset.p1.i64");
    let memory_user = function(&module, "other_intrinsic_use");
    let cast_memory_user = function(&module, "other_cast_intrinsic_use");
    let entries = HashSet::from([
        memory_user,
        cast_memory_user,
        lifetime,
        memset_default,
        memset_first,
    ]);
    assert_eq!(
        graph
            .external_entries()
            .iter()
            .copied()
            .collect::<HashSet<_>>(),
        entries
    );
    // The parser materializes intrinsics on first use (divergence 37).
    // Keep the eager graph's ordering rule relative to the module it sees.
    let module_order = module
        .as_view()
        .functions()?
        .map(|view| view.id())
        .filter(|id| entries.contains(id))
        .collect::<Vec<_>>();
    assert_eq!(graph.external_entries(), module_order);
    for (caller, callee) in [
        (memory_user, memset_default),
        (cast_memory_user, memset_first),
        (function(&module, "used_by_lifetime"), lifetime),
    ] {
        assert!(
            matches!(graph.callees(caller)?, Some([CallGraphEdge::Call { target: CallTarget::Function(id), .. }]) if *id == callee)
        );
        assert_eq!(graph.callees(callee)?, Some([].as_slice()));
    }
    for name in ["addrspacecast_only", "bitcast_only"] {
        let id = function(&module, name);
        assert_eq!(graph.callees(id)?, Some([].as_slice()));
        assert_eq!(
            graph.components_from(id)?.unwrap().collect::<Vec<_>>(),
            [vec![CallGraphNode::Function(id)]]
        );
    }
    Ok(())
}

/// `llvm/test/Analysis/CallGraph/llvm-used.ll` keeps functions reached
/// through global initializers in the external entry list.
#[test]
fn global_initializer_references_are_external_entries() -> IrResult<()> {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/CallGraph/llvm-used.ll"
    ))?;
    let graph = CallGraph::new(module.verified_read())?;
    let expected =
        ["used1", "used2", "used_addrspace1", "unused"].map(|name| function(&module, name));
    assert_eq!(graph.external_entries(), expected);
    for id in expected {
        assert_eq!(graph.callees(id)?, Some([].as_slice()));
    }
    Ok(())
}

/// `llvm/test/Other/2002-01-31-CallGraph.ll` requires construction to succeed
/// on an indirect call. The typed graph exposes LLVM's external edge.
#[test]
fn indirect_call_targets_external_node() -> IrResult<()> {
    let module = verified(include_str!(
        "fixtures/upstream/Other/2002-01-31-CallGraph.ll"
    ))?;
    let graph = CallGraph::new(module.verified_read())?;
    assert!(matches!(
        graph.callees(function(&module, "invoke"))?,
        Some([CallGraphEdge::Call {
            target: CallTarget::External,
            ..
        }])
    ));
    Ok(())
}

/// `llvm/test/Analysis/CallGraph/printer.ll` checks SCC membership, member
/// order, and traversal order from the external entry.
#[test]
fn recursive_components_are_in_upstream_postorder() -> IrResult<()> {
    use CallGraphNode::{ExternalCalling, Function};
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/CallGraph/printer.ll"
    ))?;
    let f = Function(function(&module, "f"));
    let g = Function(function(&module, "g"));
    let h = Function(function(&module, "h"));
    let graph = CallGraph::new(module.verified_read())?;
    assert_eq!(
        graph.components().collect::<Vec<_>>(),
        [vec![g, f], vec![h], vec![ExternalCalling]]
    );
    Ok(())
}

/// llvmkit-specific freshness check using `callback-calls.ll` and upstream
/// `CallGraph::invalidate` as the preservation rule. The normal typed edit
/// path invalidates the broker and abstract callback edges together.
#[test]
fn editing_the_module_refreshes_handler_call_graph_queries() -> IrResult<()> {
    let module = verified(CALLBACK)?;
    let caller = function(&module, "caller");
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(CallGraphAnalysis);
    let pass = iterative_module(move |phases: &mut ModulePhases<'_, '_, '_, DynBrand>| {
        let query = |graph: CallGraphRead<'_, DynBrand>| -> IrResult<usize> {
            Ok(graph.result().callees(caller)?.unwrap().len())
        };
        assert_eq!(phases.read(query)??, 2);
        phases.edit(|editor| {
            let mut functions = editor.patch_functions()?;
            let mut body = functions.step()?.expect("caller is the first definition");
            assert_eq!(body.function().id(), caller);
            let call = body
                .function()
                .entry_block()
                .expect("coherent function body")
                .unwrap()
                .instructions()?
                .next()
                .unwrap()
                .as_non_terminator()
                .unwrap();
            body.erase(&call)
        })?;
        assert_eq!(phases.read(query)??, 0);
        Ok(())
    });
    run_module_pass(pass, module, &mut analyses)?.verify()?;
    Ok(())
}

/// llvmkit-specific typed classification of the outcomes of
/// `CallBase::getCalledFunction` in `llvm/include/llvm/IR/InstrTypes.h`.
/// The forward reference uses the parser representation exercised by the
/// late-declaration tests in `tests/speculation.rs`.
#[test]
fn discovered_call_targets_preserve_identity_signature_and_capability() -> IrResult<()> {
    use llvmkit_ir::{Callee, FunctionValue, InstructionKind, ReadOnly};
    let module = verified(
        "
        define void @caller(i32 %x) {
            %exact = call i32 @target(i32 %x)
            %different = call i64 @target(i32 %x)
            ret void
        }
        declare i32 @target(i32)
    ",
    )?;
    let target = function(&module, "target");
    let caller = module.resolve(function(&module, "caller"))?;
    let calls: Vec<_> = caller
        .entry_block()
        .expect("coherent function body")
        .unwrap()
        .instructions()?
        .filter_map(|instruction| match instruction.kind() {
            Some(InstructionKind::Call(call)) => Some(call.classify_callee()),
            _ => None,
        })
        .collect();
    let [Callee::Direct(exact), Callee::SignatureMismatch(different)] = &calls[..] else {
        panic!("expected an exact call and a call through a different signature");
    };
    assert_eq!(exact.id(), target);
    assert_eq!(different.id(), target);
    let narrowed: FunctionValue<'_, i32, _, ReadOnly> = exact.with_return_marker()?;
    assert_eq!(narrowed.id().as_dyn(), target);
    assert!(matches!(
        exact.with_return_marker::<i64>(),
        Err(llvmkit_ir::IrError::ReturnTypeMismatch { .. })
    ));
    Ok(())
}
