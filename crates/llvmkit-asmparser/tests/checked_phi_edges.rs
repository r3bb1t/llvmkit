use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::{
    Analyses, BranchReplacement, CfgEditError, Constant, ConstantIntValue, DominatorTree,
    DominatorTreeAnalysis, Dominators, DynBrand, FnCx, FnReport, FunctionCfg, FunctionPass,
    FunctionPhases, FunctionView, IntDyn, IntPredicate, IntValue, IrError, IrResult,
    ParallelPredecessors, ReshapeCfg, TerminatorKind, VerifierRule, iterative_function,
    run_function_pass,
};

/// No upstream unit test names the two predecessor policies directly.
/// Covers the branches of `isCriticalEdge` in `llvm/lib/Analysis/CFG.cpp`.
#[test]
fn critical_edges_distinguish_parallel_and_distinct_predecessors() -> IrResult<()> {
    let source = r"
define void @f(i1 %condition, i8 %selector) {
entry:
  br i1 %condition, label %parallel, label %alternate
parallel:
  switch i8 %selector, label %only [
    i8 1, label %only
    i8 2, label %join
    i8 3, label %join
  ]
alternate:
  br label %join
only:
  ret void
join:
  ret void
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.resolve(module.function_dyn("f").unwrap())?;
    let cfg = FunctionCfg::new(function)?;
    let [_, parallel, _, only, join] = function
        .basic_blocks()
        .expect("coherent function body")
        .map(|block| block.id())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    assert_eq!(module.resolve(only)?.to_erased().num_uses()?, 2);
    assert_eq!(module.resolve(join)?.to_erased().num_uses()?, 3);
    let edges = |policy| {
        cfg.critical_edges(policy)
            .map(|edge| (edge.start(), edge.end()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        edges(ParallelPredecessors::CountOccurrences),
        [
            (parallel, only),
            (parallel, only),
            (parallel, join),
            (parallel, join)
        ]
    );
    assert_eq!(
        edges(ParallelPredecessors::CountBlocks),
        [(parallel, join), (parallel, join)]
    );
    Ok(())
}

/// No upstream test for the typed editor. The critical indirect edge shape
/// follows `llvm/test/Transforms/Reg2Mem/callbr-crash.ll`. The PHI retargeting
/// follows `SplitKnownCriticalEdge` in `llvm/lib/Transforms/Utils/BreakCriticalEdges.cpp`.
#[test]
fn splits_callbr_edges_and_preserves_phi_inputs() -> IrResult<()> {
    let input = r#"
define i32 @f(i1 %skip) {
entry:
  br i1 %skip, label %join, label %assembly
assembly:
  %value = callbr i32 asm "", "=r,!i"() to label %fallthrough [label %join]
fallthrough:
  ret i32 %value
join:
  %result = phi i32 [ 0, %entry ], [ %value, %assembly ]
  ret i32 %result
}
"#;
    let module = parse_dynamic(input).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let assembly = function
                .basic_blocks()
                .expect("coherent function body")
                .nth(1)
                .unwrap();
            assert!(matches!(
                editor
                    .edit_callbr(assembly.id())?
                    .split_indirect(1, "absent"),
                Err(IrError::CfgEdit(CfgEditError::MissingSuccessorOccurrence))
            ));
            assert!(!editor.is_dirty());
            let mut call = editor.edit_callbr(assembly.id())?;
            call.split_default("forward.fallthrough")?;
            call.split_indirect(0, "forward.indirect")?;
            assert_eq!(editor.pending_cfg_updates().len(), 6);
            Ok(())
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let text = output.to_string();
    assert!(text.contains("to label %forward.fallthrough [label %forward.indirect]"));
    assert!(text.contains("phi i32 [ 0, %entry ], [ %value, %forward.indirect ]"));
    Ok(())
}

/// No upstream test for atomic rejection at this editor boundary. The
/// placement constraints come from `Verifier::visitCallBrInst` and
/// `Verifier::visitIntrinsicCall` in `llvm/lib/IR/Verifier.cpp`.
#[test]
fn refuses_callbr_edges_with_intrinsic_placement_requirements() -> IrResult<()> {
    let landingpad = r#"
declare i32 @llvm.callbr.landingpad.i32(i32)
define i32 @f() {
entry:
  %value = callbr i32 asm "", "=r,!i"() to label %fallthrough [ label %indirect ]
fallthrough:
  ret i32 1
indirect:
  %result = call i32 @llvm.callbr.landingpad.i32(i32 %value)
  ret i32 %result
}
"#;
    let shared_landingpad = landingpad.replace(
        "to label %fallthrough [ label %indirect ]",
        "to label %indirect [ label %indirect ]",
    );
    let target_intrinsic = r"
declare void @llvm.amdgcn.kill(i1)
define void @f(i1 %condition) {
entry:
  callbr void @llvm.amdgcn.kill(i1 %condition) to label %fallthrough [label %indirect]
fallthrough:
  ret void
indirect:
  unreachable
}
";
    enum Edge {
        Fallthrough,
        Indirect,
    }
    for (input, edge, expected) in [
        (
            landingpad,
            Edge::Indirect,
            CfgEditError::SplitCallBrLandingPadEdge,
        ),
        (
            shared_landingpad.as_str(),
            Edge::Fallthrough,
            CfgEditError::SplitCallBrLandingPadEdge,
        ),
        (
            target_intrinsic,
            Edge::Indirect,
            CfgEditError::SplitCallBrIntrinsicEdge,
        ),
    ] {
        let module = parse_dynamic(input).unwrap().verify()?;
        let original = module.to_string();
        let function = module.function_dyn("f").unwrap();
        let pass = iterative_function(move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let mut call = editor.edit_callbr(entry.id())?;
                let result = match edge {
                    Edge::Fallthrough => call.split_default("rejected"),
                    Edge::Indirect => call.split_indirect(0, "rejected"),
                };
                assert!(matches!(
                    result,
                    Err(IrError::CfgEdit(error)) if error == expected
                ));
                assert!(!editor.is_dirty());
                assert_eq!(editor.pending_cfg_updates().len(), 0);
                if matches!(edge, Edge::Fallthrough) {
                    let indirect = editor
                        .function()
                        .basic_blocks()
                        .expect("coherent function body")
                        .find(|block| block.name().as_deref() == Some("indirect"))
                        .unwrap();
                    assert_eq!(
                        editor
                            .module()
                            .resolve(indirect.id())?
                            .to_erased()
                            .num_uses()?,
                        2
                    );
                }
                Ok(())
            })
        });
        let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
        assert_eq!(output.to_string(), original);
    }
    Ok(())
}

/// Focused regression for `Verifier::visitFunction` in `llvm/lib/IR/Verifier.cpp`.
#[test]
fn entry_predecessor_is_rejected_by_verifier() {
    let module =
        parse_dynamic("define void @f() { entry: br label %backedge\nbackedge: br label %entry }")
            .expect("parses before verification");
    let error = module.verify().expect_err("entry must be predecessor-free");
    assert!(matches!(
        error,
        IrError::VerifierFailure {
            rule: VerifierRule::EntryBlockHasPredecessors,
            ..
        }
    ));
    assert!(
        error
            .to_string()
            .contains("Entry block to function must not have predecessors!")
    );
}

struct InsertTerminatorResult;

impl FunctionPass<DynBrand> for InsertTerminatorResult {
    type Access = ReshapeCfg;
    type Requires = (DominatorTreeAnalysis,);
    const NAME: &'static str = "insert-terminator-result";

    fn run<'m, 'ctx>(
        &mut self,
        context: FnCx<'m, '_, 'ctx, DynBrand, ReshapeCfg, Self::Requires>,
    ) -> IrResult<FnReport<DynBrand>>
    where
        'ctx: 'm,
    {
        let mut editor = context.mutate();
        let function = editor.function();
        let entry = function
            .entry_block()
            .expect("coherent function body")
            .unwrap();
        let value = entry.instructions()?.last().unwrap().to_erased();
        if let Some(unwind) = function
            .basic_blocks()
            .expect("coherent function body")
            .find(|block| block.name().as_deref() == Some("unwind"))
        {
            let instructions: Vec<_> = unwind
                .instructions()?
                .map(|inst| inst.to_erased().id())
                .collect();
            let users: Vec<_> = value.users()?.map(|user| user.to_erased().id()).collect();
            assert!(matches!(
                editor.insert_phi_dyn(unwind.id(), value.ty(), &[(value.id(), entry.id())]),
                Err(IrError::PhiIncomingNotDominating { .. })
            ));
            assert!(!editor.is_dirty());
            assert!(
                unwind
                    .instructions()?
                    .map(|inst| inst.to_erased().id())
                    .eq(instructions)
            );
            assert!(value.users()?.map(|user| user.to_erased().id()).eq(users));
        }
        let target = function
            .basic_blocks()
            .expect("coherent function body")
            .find(|block| block.name().as_deref() == Some("target"))
            .unwrap();
        editor.insert_phi_dyn(target.id(), value.ty(), &[(value.id(), entry.id())])?;
        Ok(editor.done())
    }
}

/// No upstream counterpart for rejection at the editor boundary. The
/// availability rules come from `DominatorTree::dominates` in
/// `llvm/lib/IR/Dominators.cpp` and `llvm/test/Verifier/dominates.ll`.
#[test]
fn terminator_result_phi_obeys_incoming_edge_availability() -> IrResult<()> {
    let sources = [
        r"
declare i32 @callee()
declare i32 @personality(...)
define i32 @f() personality ptr @personality {
entry:
  %value = invoke i32 @callee() to label %target unwind label %unwind
target:
  ret i32 %value
unwind:
  %exception = landingpad { ptr, i32 } cleanup
  resume { ptr, i32 } %exception
}
",
        r#"
define i32 @f() {
entry:
  %value = callbr i32 asm "", "=r,!i"() to label %fallthrough [label %target]
fallthrough:
  ret i32 0
target:
  ret i32 %value
}
"#,
    ];
    for source in sources {
        let module = parse_dynamic(source).expect("well-formed IR").verify()?;
        let function = module.function_dyn("f").unwrap();
        let edited = run_function_pass(
            InsertTerminatorResult,
            module,
            function,
            &mut Analyses::new(),
        )?;
        let verified = edited.verify()?;
        assert!(verified.to_string().contains("phi i32 [ %value, %entry ]"));
    }
    Ok(())
}

/// No upstream editor test. The normal-edge availability rule is
/// `DominatorTree::dominates` in `llvm/lib/IR/Dominators.cpp`.
#[test]
fn redirect_validates_phi_value_on_the_selected_invoke_edge() -> IrResult<()> {
    let source = r"
declare i32 @callee()
declare i32 @personality(...)
define i32 @f(i1 %condition) personality ptr @personality {
entry:
  br i1 %condition, label %first, label %other
first:
  %value = invoke i32 @callee() to label %ok unwind label %unwind
other:
  %fallback = invoke i32 @callee() to label %join unwind label %shared
ok:
  ret i32 %value
join:
  %result = phi i32 [ %fallback, %other ]
  ret i32 %result
unwind:
  %exception = landingpad { ptr, i32 } cleanup
  resume { ptr, i32 } %exception
shared:
  %code = phi i32 [ -1, %other ]
  %shared_exception = landingpad { ptr, i32 } cleanup
  ret i32 %code
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let block = |name| {
                function
                    .basic_blocks()
                    .expect("coherent function body")
                    .find(|block| block.name().as_deref() == Some(name))
                    .unwrap()
            };
            let first = block("first");
            let value = first.instructions()?.last().unwrap().to_erased();
            assert!(matches!(
                editor
                    .edit_invoke(first.id())?
                    .redirect_unwind(block("shared").id(), &[value.id()]),
                Err(IrError::PhiIncomingNotDominating { .. })
            ));
            assert!(!editor.is_dirty());
            editor
                .edit_invoke(first.id())?
                .redirect_normal(block("join").id(), &[value.id()])
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let assembly = output.to_string();
    assert!(assembly.contains("to label %join unwind label %unwind"));
    assert!(assembly.contains("[ %value, %first ]"));
    Ok(())
}

/// No upstream counterpart for grouped case redirects. The PHI multiplicity
/// contract is `Verifier::visitBasicBlock` in `llvm/lib/IR/Verifier.cpp`.
#[test]
fn redirect_seeds_one_phi_incoming_per_switch_case() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %condition) {
entry:
  switch i32 %condition, label %other [
    i32 1, label %old
    i32 2, label %old
  ]
old:
  ret i32 7
other:
  br label %join
join:
  %result = phi i32 [ 0, %other ]
  ret i32 %result
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let block = |name| {
                function
                    .basic_blocks()
                    .expect("coherent function body")
                    .find(|block| block.name().as_deref() == Some(name))
                    .unwrap()
                    .id()
            };
            let module = editor.module();
            let replacement = module.i32_type().const_int(7).as_erased();
            let old = module.resolve(block("old"))?.to_erased();
            let join = module.resolve(block("join"))?.to_erased();
            assert_eq!(old.num_uses()?, 2);
            assert_eq!(join.num_uses()?, 1);
            editor.edit_switch(block("entry"))?.redirect_successor(
                block("old"),
                block("join"),
                &[replacement.id()],
            )?;
            assert_eq!(old.num_uses()?, 0);
            assert_eq!(join.num_uses()?, 3);
            // The same constant also appears in the return in %old.
            assert_eq!(replacement.num_uses()?, 3);
            assert_eq!(
                replacement
                    .users()?
                    .filter(|user| user.opcode() == Opcode::Phi)
                    .count(),
                2
            );
            Ok(())
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(output.to_string().contains("[ 7, %entry ], [ 7, %entry ]"));
    Ok(())
}

/// No upstream counterpart for the composition of checked editor methods.
/// The underlying PHI rule is `Verifier::visitBasicBlock` in
/// `llvm/lib/IR/Verifier.cpp`.
#[test]
fn replaces_parsed_single_case_switch_after_splitting_duplicate_edge() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %condition) {
entry:
  br label %header
header:
  %counter = phi i32 [ 0, %entry ], [ %next, %body ]
  switch i32 %condition, label %body [ i32 1, label %body ]
body:
  %current = phi i32 [ %counter, %header ], [ %counter, %header ]
  %next = add i32 %current, 1
  %again = icmp ult i32 %next, 3
  br i1 %again, label %header, label %exit
exit:
  ret i32 %next
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.read(|_: Dominators<'_, DynBrand>| ())?;
        let forward = phases.edit(|editor| {
            let header = editor
                .function()
                .basic_blocks()
                .expect("coherent function body")
                .find(|block| block.name().as_deref() == Some("header"))
                .unwrap();
            let terminator = header.instructions()?.last().unwrap();
            let Some(TerminatorKind::Switch(switch)) = terminator.terminator_kind() else {
                panic!("expected switch");
            };
            let (case, _) = switch.cases().next().unwrap();
            let condition = IntValue::<IntDyn, _, _>::try_from(switch.condition())?.id();
            let case_constant =
                ConstantIntValue::<IntDyn, _, _>::try_from(Constant::try_from(case)?)?;
            let case = IntValue::<IntDyn, _, _>::try_from(case)?.id();
            let default = switch.default_destination();
            let body = editor.module().resolve(default)?.to_erased();
            let counter = header.instructions()?.next().unwrap().to_erased();
            assert_eq!(body.num_uses()?, 2);
            assert_eq!(counter.num_uses()?, 2);
            let replaceable = terminator.replaceable_terminator().unwrap();
            let rejected =
                editor.replace_with_branch(replaceable, BranchReplacement::Direct(default));
            assert!(matches!(
                rejected,
                Err(IrError::CfgEdit(CfgEditError::ReplacementChangesSuccessors))
            ));
            assert!(!editor.is_dirty());
            let absent_case = editor.module().i32_type().const_zero();
            assert!(matches!(
                editor
                    .edit_switch(header.id())?
                    .split_case(absent_case, "absent"),
                Err(IrError::CfgEdit(CfgEditError::MissingSuccessorOccurrence))
            ));
            assert!(!editor.is_dirty());
            let forward = editor
                .edit_switch(header.id())?
                .split_case(case_constant, "forward")?
                .block();
            let builder = editor.builder_before(terminator.placed().unwrap())?;
            let matches_case =
                builder.int_cmp(IntPredicate::Eq, condition, case, "matches.case")?;
            editor.replace_with_branch(
                replaceable,
                BranchReplacement::Conditional {
                    condition: matches_case,
                    then_target: forward,
                    else_target: default,
                },
            )?;
            let forwarding = editor.module().resolve(forward)?.to_erased();
            assert_eq!(forwarding.num_uses()?, 1);
            assert_eq!(body.num_uses()?, 2);
            assert_eq!(
                body.users()?
                    .filter(|u| u.parent().expect("live user") == Some(forward))
                    .count(),
                1
            );
            assert_eq!(
                body.users()?
                    .filter(|u| u.parent().expect("live user") == Some(header.id()))
                    .count(),
                1
            );
            assert_eq!(counter.num_uses()?, 2);
            Ok(forward)
        })?;
        phases.read(
            move |function: FunctionView<'_, DynBrand>, repaired: Dominators<'_, DynBrand>| {
                let fresh =
                    DominatorTree::new(function.module().resolve(function.id()).expect("live ID"))
                        .expect("coherent fixture function");
                assert!(repaired.result().is_reachable_from_entry(forward));
                for block in function.basic_blocks().expect("coherent function body") {
                    for other in function.basic_blocks().expect("coherent function body") {
                        assert_eq!(
                            repaired.result().dominates_block(block, other),
                            fresh.dominates_block(block, other),
                        );
                    }
                }
            },
        )
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let assembly = output.to_string();
    assert!(assembly.contains("br i1 %matches.case, label %forward, label %body"));
    assert!(assembly.contains("phi i32 [ %counter, %forward ], [ %counter, %header ]"));
    assert!(assembly.contains("[ %next, %body ]"));
    Ok(())
}

/// No upstream test for the typed editor. The rewrite follows the forwarding
/// block and PHI retargeting in `SplitKnownCriticalEdge`
/// (`llvm/lib/Transforms/Utils/BreakCriticalEdges.cpp`).
#[test]
fn splitting_invoke_normal_keeps_the_result_and_unwind_phi_available() -> IrResult<()> {
    let source = r"
declare i32 @callee()
declare i32 @personality(...)
define i32 @f(i1 %condition) personality ptr @personality {
entry:
  br i1 %condition, label %call, label %join
call:
  %value = invoke i32 @callee() to label %join unwind label %unwind
join:
  %result = phi i32 [ %value, %call ], [ 7, %entry ]
  ret i32 %result
unwind:
  %code = phi i32 [ -1, %call ]
  %exception = landingpad { ptr, i32 } cleanup
  ret i32 %code
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.read(|_: Dominators<'_, DynBrand>| ())?;
        let (forward, branch_id) = phases.edit(|editor| {
            let function = editor.function();
            let mut blocks = function.basic_blocks().expect("coherent function body");
            let entry = blocks.next().unwrap();
            let call = blocks.next().unwrap();
            for block in blocks {
                assert_eq!(
                    block
                        .first_insertion_anchor()?
                        .unwrap()
                        .instruction()
                        .opcode(),
                    Opcode::Ret
                );
            }
            assert!(matches!(
                editor.edit_invoke(entry.id()),
                Err(IrError::CfgEdit(
                    CfgEditError::TerminatorKindMismatch { .. }
                ))
            ));
            assert!(!editor.is_dirty());
            let anchor = editor.edit_invoke(call.id())?.split_normal("normal.edge")?;
            let branch = anchor.instruction();
            assert_eq!(branch.opcode(), Opcode::Br);
            assert_eq!(branch.parent()?, Some(anchor.block()));
            assert_eq!(editor.pending_cfg_updates().len(), 3);
            Ok((anchor.block(), branch.to_erased().id()))
        })?;
        phases.read(
            move |function: FunctionView<'_, DynBrand>, dominators: Dominators<'_, DynBrand>| {
                let mut blocks = function.basic_blocks().expect("coherent function body");
                let _entry = blocks.next().unwrap();
                let invoke = blocks.next().unwrap().instructions()?.last().unwrap();
                let forwarding_block = blocks.next().unwrap();
                assert_eq!(forwarding_block.id(), forward);
                let branch = forwarding_block.instructions()?.last().unwrap();
                assert_eq!(branch.to_erased().id(), branch_id);
                assert!(dominators.result().dominates_instruction(&invoke, &branch));
                Ok(())
            },
        )?
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let text = output.to_string();
    assert!(text.contains("to label %normal.edge unwind label %unwind"));
    assert!(text.contains("phi i32 [ %value, %normal.edge ], [ 7, %entry ]"));
    assert!(text.contains("phi i32 [ -1, %call ]"));
    Ok(())
}

/// The returned instruction (if any) follows `getFirstInsertionPt`
/// (`llvm/lib/IR/BasicBlock.cpp`) for Windows EH pads.
#[test]
fn first_insertion_anchor_respects_funclet_heads_and_catchswitch() -> IrResult<()> {
    let source = r"
declare void @callee()
declare i32 @__CxxFrameHandler3(...)

define void @f() personality ptr @__CxxFrameHandler3 {
entry:
  invoke void @callee() to label %exit unwind label %cleanup
cleanup:
  %cl = cleanuppad within none []
  cleanupret from %cl unwind label %dispatch
dispatch:
  %cs = catchswitch within none [label %handler] unwind to caller
handler:
  %cp = catchpad within %cs [ptr null, i32 64, ptr null]
  catchret from %cp to label %exit
exit:
  ret void
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.resolve(module.function_dyn("f").unwrap())?;
    let observed: Vec<_> = function
        .basic_blocks()
        .expect("coherent function body")
        .map(|block| {
            Ok(block
                .first_insertion_anchor()?
                .map(|anchor| anchor.instruction().opcode()))
        })
        .collect::<IrResult<_>>()?;
    assert_eq!(
        observed,
        [
            Some(Opcode::Invoke),
            Some(Opcode::CleanupReturn),
            None,
            Some(Opcode::CatchReturn),
            Some(Opcode::Ret),
        ]
    );
    Ok(())
}

/// BreakCriticalEdges.cpp::SplitKnownCriticalEdge records the deletion
/// only when the old destination no longer occurs among the successors.
/// The PHI and use list still count each branch arm separately.
#[test]
fn parallel_edits_log_only_changes_in_block_adjacency() -> IrResult<()> {
    #[derive(Clone, Copy)]
    enum Edit {
        SplitEdge,
        SplitBlock,
        Remove,
        Redirect,
    }
    let source = r"
define i32 @f(i1 %condition, i32 %value) {
entry:
  br i1 %condition, label %join, label %join
join:
  %result = phi i32 [ %value, %entry ], [ %value, %entry ]
  ret i32 %result
other:
  ret i32 0
}
";
    for operation in [
        Edit::SplitEdge,
        Edit::SplitBlock,
        Edit::Remove,
        Edit::Redirect,
    ] {
        let module = parse_dynamic(source).unwrap().verify()?;
        let function = module.function_dyn("f").unwrap();
        let pass = iterative_function(move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
            phases.edit(|editor| {
                let function = editor.function();
                let mut blocks = function.basic_blocks().expect("coherent function body");
                let entry = blocks.next().unwrap();
                let start = entry.id();
                let join = blocks.next().unwrap().id();
                let other = blocks.next().unwrap().id();
                let observed = editor.pending_cfg_updates();
                let module = editor.module();
                let destination = module.resolve(join)?.to_erased();
                let value = module.resolve(function.id())?.param(1)?.as_erased();
                assert_eq!(destination.num_uses()?, 2);
                assert_eq!(value.num_uses()?, 2);
                match operation {
                    Edit::SplitEdge => {
                        let forward = editor.edit_cond_br(start)?.split_then("edge")?.block();
                        let mut changes = editor.pending_cfg_updates();
                        assert_eq!(changes.len(), 2);
                        assert!(changes.all(|update| update.is_insert()));
                        assert!(
                            function
                                .basic_blocks()
                                .expect("coherent function body")
                                .any(|block| block.id() == forward)
                        );
                        assert_eq!(module.resolve(forward)?.to_erased().num_uses()?, 1);
                        assert_eq!(
                            destination
                                .users()?
                                .filter(|u| u.parent().expect("live user") == Some(forward))
                                .count(),
                            1
                        );
                    }
                    Edit::SplitBlock => {
                        let term = entry.instructions()?.next().unwrap();
                        let forward = editor.split_block(start, &term, "body")?;
                        assert_eq!(module.resolve(forward)?.to_erased().num_uses()?, 1);
                        let mut users = destination.users()?;
                        assert!(users.all(|u| u.parent().expect("live user") == Some(forward)));
                        let changes: Vec<_> = editor
                            .pending_cfg_updates()
                            .map(|u| (u.is_insert(), u.edge().from(), u.edge().to()))
                            .collect();
                        assert_eq!(
                            changes,
                            [
                                (false, start, join),
                                (true, forward, join),
                                (true, start, forward)
                            ]
                        );
                    }
                    Edit::Remove => {
                        editor.edit_cond_br(start)?.remove_then()?;
                        assert_eq!(editor.pending_cfg_updates().len(), 0);
                    }
                    Edit::Redirect => {
                        editor.edit_cond_br(start)?.redirect_then(other, &[])?;
                        let mut changes = editor.pending_cfg_updates();
                        assert_eq!(changes.len(), 1);
                        let update = changes.next().unwrap();
                        assert!(update.is_insert());
                        assert_eq!(update.edge().to(), other);
                    }
                }
                let remaining = match operation {
                    Edit::SplitEdge | Edit::SplitBlock => 2,
                    Edit::Remove | Edit::Redirect => 1,
                };
                assert_eq!(destination.num_uses()?, remaining);
                assert_eq!(value.num_uses()?, remaining);
                assert_eq!(
                    destination
                        .users()?
                        .filter(|u| u.parent().expect("live user") == Some(start))
                        .count(),
                    usize::from(!matches!(operation, Edit::SplitBlock))
                );
                assert!(value.users()?.all(|u| {
                    let parent = u.parent().expect("live user");
                    u.opcode() == Opcode::Phi && parent == Some(join)
                }));
                assert_eq!(
                    module.resolve(other)?.to_erased().num_uses()?,
                    usize::from(matches!(operation, Edit::Redirect))
                );
                assert!(editor.is_dirty());
                assert_eq!(observed.len(), 0);
                Ok(())
            })
        });
        run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    }
    Ok(())
}

/// llvmkit-specific. Forwarding and branch replacement require explicit
/// handling of loop metadata. Use the annotated loop from
/// llvm/test/Transforms/LoopSimplify/preserve-llvm-loop-metadata.ll and check
/// the additional dominance and entry-block rules from Verifier::visitInstruction
/// and Verifier::visitFunction in llvm/lib/IR/Verifier.cpp.
#[test]
fn cfg_edge_refusals_preserve_the_annotated_loop() -> IrResult<()> {
    let source =
        include_str!("fixtures/upstream/Transforms/LoopSimplify/preserve-llvm-loop-metadata.ll");
    let module = parse_dynamic(source)
        .expect("upstream fixture parses")
        .verify()?;
    let function = module.function_dyn("test2").expect("fixture function");
    let before = module.to_string();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let block = |name| -> IrResult<_> {
                Ok(function
                    .basic_blocks()?
                    .find(|candidate| candidate.name().as_deref() == Some(name))
                    .expect("fixture block"))
            };
            let entry = block("entry")?;
            let latch = block("for.cond")?;
            let entry_term = entry.instructions()?.last().expect("entry terminator");
            let latch_term = latch.instructions()?.last().expect("latch terminator");
            let Some(TerminatorKind::Br(latch_branch)) = latch_term.terminator_kind() else {
                panic!("fixture latch branches");
            };
            let condition = IntValue::<bool, _, _>::try_from(
                latch_branch.condition().expect("latch condition"),
            )?
            .id();
            let entry_branch = entry_term.replaceable_terminator().expect("entry branch");
            let latch_branch = latch_term.replaceable_terminator().expect("latch branch");

            assert!(matches!(
                editor.edit_cond_br(latch.id())?.split_then("forward"),
                Err(IrError::CfgEdit(CfgEditError::SplitEdgeWithLoopMetadata))
            ));
            assert!(matches!(
                editor.replace_with_branch(
                    latch_branch,
                    BranchReplacement::Conditional {
                        condition,
                        then_target: block("cleanup.loopexit")?.id(),
                        else_target: block("for.body")?.id(),
                    },
                ),
                Err(IrError::CfgEdit(
                    CfgEditError::ReplacementRequiresMetadataRemapping
                ))
            ));
            assert!(matches!(
                editor.replace_with_branch(
                    entry_branch,
                    BranchReplacement::Conditional {
                        condition,
                        then_target: block("for.body.preheader")?.id(),
                        else_target: block("cleanup")?.id(),
                    },
                ),
                Err(IrError::CfgEdit(
                    CfgEditError::ReplacementConditionNotDominating
                ))
            ));
            assert!(matches!(
                editor
                    .edit_cond_br(entry.id())?
                    .redirect_then(entry.id(), &[]),
                Err(IrError::CfgEdit(CfgEditError::EntryBlockTarget))
            ));
            assert!(!editor.is_dirty());
            assert_eq!(editor.pending_cfg_updates().len(), 0);
            Ok(())
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert_eq!(output.to_string(), before);
    Ok(())
}
