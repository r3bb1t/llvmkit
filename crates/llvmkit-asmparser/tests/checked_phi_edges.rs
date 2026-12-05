use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::{
    Analyses, BranchReplacement, BranchSuccessor, CfgEditError, DominatorTree,
    DominatorTreeAnalysis, Dominators, DynBrand, FnCx, FnReport, FunctionPass, FunctionPhases,
    FunctionView, IntDyn, IntPredicate, IntValue, IrError, IrResult, ReshapeCfg, TerminatorKind,
    VerifierRule, iterative_function, run_function_pass,
};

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
        let entry = function.entry_block().unwrap();
        let value = entry.instructions().last().unwrap().to_erased();
        if let Some(unwind) = function
            .basic_blocks()
            .find(|block| block.name().as_deref() == Some("unwind"))
        {
            let instructions: Vec<_> = unwind
                .instructions()
                .map(|inst| inst.to_erased().id())
                .collect();
            let users: Vec<_> = value.users().map(|user| user.to_erased().id()).collect();
            assert!(matches!(
                editor.insert_phi_dyn(unwind.id(), value.ty(), &[(value.id(), entry.id())]),
                Err(IrError::PhiIncomingNotDominating { .. })
            ));
            assert!(!editor.is_dirty());
            assert!(
                unwind
                    .instructions()
                    .map(|inst| inst.to_erased().id())
                    .eq(instructions)
            );
            assert!(value.users().map(|user| user.to_erased().id()).eq(users));
        }
        let target = function
            .basic_blocks()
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
                    .find(|block| block.name().as_deref() == Some(name))
                    .unwrap()
            };
            let first = block("first");
            let value = first.instructions().last().unwrap().to_erased();
            let edit = editor.edit_invoke(first.id())?;
            assert!(matches!(
                edit.redirect_unwind(block("shared").id(), &[value.id()]),
                Err(IrError::PhiIncomingNotDominating { .. })
            ));
            assert!(!editor.is_dirty());
            edit.redirect_normal(block("join").id(), &[value.id()])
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
                    .find(|block| block.name().as_deref() == Some(name))
                    .unwrap()
                    .id()
            };
            let replacement = editor.module().i32_type().const_int(7).as_erased().id();
            editor.edit_switch(block("entry"))?.redirect_successor(
                block("old"),
                block("join"),
                &[replacement],
            )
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
                .find(|block| block.name().as_deref() == Some("header"))
                .unwrap();
            let terminator = header.instructions().last().unwrap();
            let Some(TerminatorKind::Switch(switch)) = terminator.terminator_kind() else {
                panic!("expected switch");
            };
            let (case, _) = switch.cases().next().unwrap();
            let condition = IntValue::<IntDyn, _, _>::try_from(switch.condition())?.id();
            let case = IntValue::<IntDyn, _, _>::try_from(case)?.id();
            let default = switch.default_destination();
            let rejected =
                editor.replace_with_branch(&terminator, BranchReplacement::Direct(default));
            assert!(matches!(
                rejected,
                Err(IrError::CfgEdit(CfgEditError::ReplacementChangesSuccessors))
            ));
            assert!(!editor.is_dirty());
            let forward = editor.split_branch_edge(
                &terminator,
                BranchSuccessor::SwitchCase(case),
                "forward",
            )?;
            let builder = editor.builder_before(terminator.placed().unwrap())?;
            let matches_case =
                builder.int_cmp(IntPredicate::Eq, condition, case, "matches.case")?;
            editor.replace_with_branch(
                &terminator,
                BranchReplacement::Conditional {
                    condition: matches_case,
                    then_target: forward,
                    else_target: default,
                },
            )?;
            Ok(forward)
        })?;
        phases.read(
            move |function: FunctionView<'_, DynBrand>, repaired: Dominators<'_, DynBrand>| {
                let fresh = DominatorTree::new(function.module().view(function.id()));
                assert!(repaired.result().is_reachable_from_entry(forward));
                for block in function.basic_blocks() {
                    for other in function.basic_blocks() {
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
        let forward = phases.edit(|editor| {
            let function = editor.function();
            let mut blocks = function.basic_blocks();
            let entry = blocks.next().unwrap();
            let call = blocks.next().unwrap();
            for block in blocks {
                assert_eq!(
                    block
                        .first_insertion_anchor()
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
            let forward = editor.edit_invoke(call.id())?.split_normal("normal.edge")?;
            assert_eq!(editor.pending_cfg_updates().len(), 3);
            Ok(forward)
        })?;
        phases.read(
            move |function: FunctionView<'_, DynBrand>, dominators: Dominators<'_, DynBrand>| {
                let mut blocks = function.basic_blocks();
                let _entry = blocks.next().unwrap();
                let invoke = blocks.next().unwrap().instructions().last().unwrap();
                let forwarding_block = blocks.next().unwrap();
                assert_eq!(forwarding_block.id(), forward);
                let branch = forwarding_block.instructions().last().unwrap();
                assert!(dominators.result().dominates_instruction(&invoke, &branch));
            },
        )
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
    let function = module.view(module.function_dyn("f").unwrap());
    let observed: Vec<_> = function
        .basic_blocks()
        .map(|block| {
            block
                .first_insertion_anchor()
                .map(|anchor| anchor.instruction().opcode())
        })
        .collect();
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
