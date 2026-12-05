use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, CfgBlockPlacement, CfgEdgeTarget, CfgEditPlan, CfgPlanError, CfgSwitchCase,
    CfgTarget, CfgTerminator, DominatorTree, Dominators, DynBrand, FunctionPhases, FunctionView,
    IntDyn, IntValue, IrError, IrResult, iterative_function, run_function_pass,
};

/// No upstream counterpart for projecting edits. Checks the rule in
/// `DominatorTree::dominates` (`llvm/lib/IR/Dominators.cpp`) against an
/// existing use whose dominance would change.
#[test]
fn rejected_cfg_plan_keeps_ir_and_analysis_updates_untouched() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %input) {
entry:
  br label %definition
definition:
  %value = add i32 %input, 1
  br label %use
use:
  ret i32 %value
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let before = module.to_string();
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let entry = function.entry_block().unwrap();
            let terminator = entry.instructions().last().unwrap();
            let target = function.basic_blocks().last().unwrap();
            let mut plan = CfgEditPlan::new();
            let forward = plan.reserve_block(CfgBlockPlacement::After(entry.id()), "forward");
            plan.terminate_block(
                forward,
                CfgTerminator::Branch(CfgEdgeTarget::new(
                    CfgTarget::Existing(target.id()),
                    Vec::new(),
                )),
            )?;
            plan.replace_terminator(
                &terminator,
                CfgTerminator::Branch(CfgEdgeTarget::new(CfgTarget::Planned(forward), Vec::new())),
            );
            assert!(matches!(
                editor.apply_cfg_edit(plan),
                Err(IrError::CfgPlan(CfgPlanError::UseNotDominated))
            ));
            assert!(!editor.is_dirty());
            assert_eq!(editor.pending_cfg_updates().len(), 0);
            assert_eq!(function.basic_blocks().len(), 3);
            Ok(())
        })
    });
    let after = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert_eq!(after.to_string(), before);
    Ok(())
}

/// No upstream counterpart for applying an owned edit plan. The new
/// parallel switch edges use the PHI rule in `Verifier::visitBasicBlock`
/// (`llvm/lib/IR/Verifier.cpp`).
#[test]
fn applies_cyclic_new_blocks_and_a_switch_with_duplicate_targets() -> IrResult<()> {
    let source = r"
define i32 @f(i7 %selector, i1 %repeat) {
entry:
  br label %result
result:
  %answer = phi i32 [ 42, %entry ]
  ret i32 %answer
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.read(|_: Dominators<'_, DynBrand>| ())?;
        let new_dispatch = phases.edit(|editor| {
            let function = editor.function();
            let entry = function.entry_block().unwrap();
            let old = entry.instructions().last().unwrap();
            let result = function.basic_blocks().last().unwrap();
            let handle = editor.module().view(function.id());
            let selector = IntValue::<IntDyn, _, _>::try_from(handle.param(0)?.as_erased())?;
            let repeat = IntValue::<bool, _, _>::try_from(handle.param(1)?.as_erased())?;
            let answer = editor.module().i32_type().const_int(42).as_erased().id();
            let mut plan = CfgEditPlan::new();
            let dispatch = plan.reserve_block(CfgBlockPlacement::After(entry.id()), "dispatch");
            let backedge = plan.reserve_block(CfgBlockPlacement::After(entry.id()), "backedge");
            let to_dispatch = || CfgEdgeTarget::new(CfgTarget::Planned(dispatch), Vec::new());
            let to_result = || CfgEdgeTarget::new(CfgTarget::Existing(result.id()), vec![answer]);
            plan.replace_terminator(&old, CfgTerminator::Branch(to_dispatch()));
            plan.terminate_block(
                dispatch,
                CfgTerminator::Switch {
                    condition: selector.id(),
                    default: CfgEdgeTarget::new(CfgTarget::Planned(backedge), Vec::new()),
                    cases: vec![
                        CfgSwitchCase::new(selector.ty().const_zero(), to_result()),
                        CfgSwitchCase::new(selector.ty().const_all_ones(), to_result()),
                    ],
                },
            )?;
            plan.terminate_block(
                backedge,
                CfgTerminator::Conditional {
                    condition: repeat.id(),
                    then_target: to_dispatch(),
                    else_target: to_result(),
                },
            )?;
            let edit = editor.apply_cfg_edit(plan)?;
            assert_eq!(
                function.basic_blocks().nth(1).unwrap().id(),
                edit.block(dispatch).unwrap()
            );
            assert_eq!(
                function.basic_blocks().nth(2).unwrap().id(),
                edit.block(backedge).unwrap()
            );
            Ok(edit.block(dispatch).unwrap())
        })?;
        phases.read(
            move |function: FunctionView<'_, DynBrand>, repaired: Dominators<'_, DynBrand>| {
                let fresh = DominatorTree::new(function.module().view(function.id()));
                assert!(repaired.result().is_reachable_from_entry(new_dispatch));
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
    let printed = output.to_string();
    assert!(printed.contains("switch i7 %selector"));
    assert!(printed.contains("[ 42, %dispatch ], [ 42, %dispatch ]"));
    assert!(printed.contains("[ 42, %backedge ]"));
    Ok(())
}

/// No upstream counterpart for rejecting a removal plan. The explicit
/// block-address use follows `BlockAddress::BlockAddress`
/// (`llvm/lib/IR/Constants.cpp`).
#[test]
fn removes_a_dead_predecessor_and_refuses_a_referenced_block() -> IrResult<()> {
    let module = parse_dynamic(
        r"
@address = global ptr blockaddress(@f, %exported)

define i32 @f() {
entry:
  br label %join
dead:
  br label %join
join:
  %value = phi i32 [ 1, %entry ], [ 2, %dead ]
  ret i32 %value
exported:
  unreachable
}
",
    )
    .unwrap()
    .verify()?;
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
            let mut rejected = CfgEditPlan::new();
            rejected.remove_dead_block(block("exported"));
            assert!(matches!(
                editor.apply_cfg_edit(rejected),
                Err(IrError::CfgPlan(CfgPlanError::LiveBlockReference))
            ));
            assert!(!editor.is_dirty());
            let mut plan = CfgEditPlan::new();
            plan.remove_dead_block(block("dead"));
            editor.apply_cfg_edit(plan)?;
            Ok(())
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let printed = output.to_string();
    assert!(printed.contains("%value = phi i32 [ 1, %entry ]"));
    assert!(printed.contains("blockaddress(@f, %exported)"));
    assert!(!printed.contains("%dead"));
    Ok(())
}

/// No upstream counterpart for owned plans. Pins attachment and ownership
/// checks before the structural work corresponding to `BasicBlock::Create`
/// (`llvm/lib/IR/BasicBlock.cpp`).
#[test]
fn rejects_stale_terminator_and_foreign_reservations() -> IrResult<()> {
    let source = r"
define void @f() {
entry:
  br label %original
original:
  ret void
replacement:
  ret void
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let foreign = parse_dynamic(source).unwrap().verify()?;
    let foreign_block = foreign
        .view(foreign.function_dyn("f").unwrap())
        .basic_blocks()
        .last()
        .unwrap()
        .id();
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let entry = function.entry_block().unwrap();
            let replacement = function.basic_blocks().last().unwrap().id();
            let observed = entry.instructions().last().unwrap();

            let mut foreign_plan = CfgEditPlan::<DynBrand>::new();
            let foreign_reservation = foreign_plan.reserve_block(CfgBlockPlacement::End, "foreign");
            let mut plan = CfgEditPlan::new();
            plan.replace_terminator(
                &observed,
                CfgTerminator::Branch(CfgEdgeTarget::new(
                    CfgTarget::Planned(foreign_reservation),
                    Vec::new(),
                )),
            );
            assert!(matches!(
                editor.apply_cfg_edit(plan),
                Err(IrError::CfgPlan(CfgPlanError::ForeignPlannedBlock))
            ));

            let mut plan = CfgEditPlan::new();
            plan.replace_terminator(
                &observed,
                CfgTerminator::Branch(CfgEdgeTarget::new(
                    CfgTarget::Existing(foreign_block),
                    Vec::new(),
                )),
            );
            assert!(matches!(
                editor.apply_cfg_edit(plan),
                Err(IrError::ForeignValueId)
            ));
            assert!(!editor.is_dirty());

            let mut stale = CfgEditPlan::new();
            stale.replace_terminator(
                &observed,
                CfgTerminator::Branch(CfgEdgeTarget::new(
                    CfgTarget::Existing(replacement),
                    Vec::new(),
                )),
            );
            editor.edit_br(entry.id())?.redirect(replacement, &[])?;
            let update_count = editor.pending_cfg_updates().len();
            assert!(matches!(
                editor.apply_cfg_edit(stale),
                Err(IrError::CfgPlan(CfgPlanError::StaleTerminator))
            ));
            assert_eq!(editor.pending_cfg_updates().len(), update_count);
            Ok(())
        })
    });
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}
