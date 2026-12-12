use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, CfgBlockPlacement, CfgEdgeTarget, CfgEditPlan, CfgPlanError, CfgSwitchCase,
    CfgTerminator, DominatorTree, Dominators, DynBrand, FunctionPhases, FunctionView, IntDyn,
    IntValue, IrError, IrResult, iterative_function, run_function_pass,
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
            let terminator = entry
                .instructions()
                .last()
                .unwrap()
                .replaceable_terminator()
                .unwrap();
            let target = function.basic_blocks().last().unwrap();
            let mut plan = CfgEditPlan::new()?;
            let forward = plan.reserve_block(CfgBlockPlacement::After(entry.id()), "forward");
            let forward_id = forward.id();
            plan.terminate_block(
                forward,
                CfgTerminator::Branch(CfgEdgeTarget::Existing {
                    block: target.id(),
                    incoming: Vec::new(),
                }),
            )?;
            plan.replace_terminator(
                terminator,
                CfgTerminator::Branch(CfgEdgeTarget::Planned(forward_id)),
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
            let old = entry
                .instructions()
                .last()
                .unwrap()
                .replaceable_terminator()
                .unwrap();
            let result = function.basic_blocks().last().unwrap();
            let handle = editor.module().resolve(function.id())?;
            let selector = IntValue::<IntDyn, _, _>::try_from(handle.param(0)?.as_erased())?;
            let repeat = IntValue::<bool, _, _>::try_from(handle.param(1)?.as_erased())?;
            let answer = editor.module().i32_type().const_int(42).as_erased().id();
            let mut plan = CfgEditPlan::new()?;
            let dispatch = plan.reserve_block(CfgBlockPlacement::After(entry.id()), "dispatch");
            let backedge = plan.reserve_block(CfgBlockPlacement::After(entry.id()), "backedge");
            let dispatch_id = dispatch.id();
            let backedge_id = backedge.id();
            let to_dispatch = || CfgEdgeTarget::Planned(dispatch_id);
            let to_result = || CfgEdgeTarget::Existing {
                block: result.id(),
                incoming: vec![answer],
            };
            plan.replace_terminator(old, CfgTerminator::Branch(to_dispatch()));
            plan.terminate_block(
                dispatch,
                CfgTerminator::Switch {
                    condition: selector.id(),
                    default: CfgEdgeTarget::Planned(backedge_id),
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
            // Both switch cases reach the same block. cfg::LegalizeUpdates
            // requires one insertion for that pair of endpoints.
            assert_eq!(editor.pending_cfg_updates().len(), 6);
            assert_eq!(
                function.basic_blocks().nth(1).unwrap().id(),
                edit.block(dispatch_id).unwrap()
            );
            assert_eq!(
                function.basic_blocks().nth(2).unwrap().id(),
                edit.block(backedge_id).unwrap()
            );
            Ok(edit.block(dispatch_id).unwrap())
        })?;
        phases.read(
            move |function: FunctionView<'_, DynBrand>, repaired: Dominators<'_, DynBrand>| {
                let fresh = DominatorTree::new(
                    function
                        .module()
                        .resolve(function.id())
                        .expect("live function"),
                );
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
            let mut rejected = CfgEditPlan::new()?;
            rejected.remove_dead_block(block("exported"));
            assert!(matches!(
                editor.apply_cfg_edit(rejected),
                Err(IrError::CfgPlan(CfgPlanError::LiveBlockReference))
            ));
            assert!(!editor.is_dirty());
            let mut plan = CfgEditPlan::new()?;
            let dead = block("dead");
            let term = function
                .basic_blocks()
                .find(|bb| bb.id() == dead)
                .unwrap()
                .instructions()
                .next()
                .unwrap()
                .to_erased()
                .id();
            plan.remove_dead_block(dead);
            editor.apply_cfg_edit(plan)?;
            assert!(editor.module().try_view(term).is_none());
            assert!(editor.module().try_view(dead).is_none());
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
        .resolve(foreign.function_dyn("f").unwrap())?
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
            let observed = entry
                .instructions()
                .last()
                .unwrap()
                .replaceable_terminator()
                .unwrap();

            let mut foreign_plan = CfgEditPlan::<DynBrand>::new()?;
            let foreign_reservation = foreign_plan.reserve_block(CfgBlockPlacement::End, "foreign");
            let mut plan = CfgEditPlan::new()?;
            let foreign_id = foreign_reservation.id();
            let failure = plan
                .terminate_block(
                    foreign_reservation,
                    CfgTerminator::Branch(CfgEdgeTarget::Planned(foreign_id)),
                )
                .unwrap_err();
            foreign_plan.terminate_block(
                failure.into_reservation(),
                CfgTerminator::Branch(CfgEdgeTarget::Planned(foreign_id)),
            )?;
            plan.replace_terminator(
                observed,
                CfgTerminator::Branch(CfgEdgeTarget::Planned(foreign_id)),
            );
            assert!(matches!(
                editor.apply_cfg_edit(plan),
                Err(IrError::CfgPlan(CfgPlanError::ForeignPlannedBlock))
            ));

            let mut plan = CfgEditPlan::new()?;
            plan.replace_terminator(
                observed,
                CfgTerminator::Branch(CfgEdgeTarget::Existing {
                    block: foreign_block,
                    incoming: Vec::new(),
                }),
            );
            assert!(matches!(
                editor.apply_cfg_edit(plan),
                Err(IrError::ForeignValueId)
            ));
            assert!(!editor.is_dirty());

            let mut stale = CfgEditPlan::new()?;
            stale.replace_terminator(
                observed,
                CfgTerminator::Branch(CfgEdgeTarget::Existing {
                    block: replacement,
                    incoming: Vec::new(),
                }),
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

/// llvmkit-specific. BasicBlock::splitBasicBlock in llvm/lib/IR/BasicBlock.cpp
/// assumes a current iterator. The editor must reject a retired split point
/// even after converting the name supplied by the caller.
#[test]
fn split_observes_layout_after_name_conversion() -> IrResult<()> {
    struct Name<F>(F);
    impl<F: FnOnce() -> String> From<Name<F>> for String {
        fn from(name: Name<F>) -> Self {
            (name.0)()
        }
    }

    let source = r"
define void @f(i32 %x) {
entry:
  %unused = add i32 %x, 1
  ret void
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let entry = editor.function().entry_block().unwrap();
            let before = entry.instructions().next().unwrap();
            let unused = before.as_non_terminator().unwrap();
            editor.erase(&unused)?;
            let converted = std::cell::Cell::new(false);
            let name = Name(|| {
                converted.set(true);
                String::from("tail")
            });
            assert!(matches!(
                editor.split_block(entry.id(), &before, name),
                Err(IrError::ErasedValueId)
            ));
            assert!(converted.get());
            assert_eq!(editor.pending_cfg_updates().len(), 0);
            assert_eq!(editor.function().basic_blocks().count(), 1);
            assert_eq!(entry.instructions().count(), 1);
            Ok(())
        })
    });
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific retained plans around BranchInst::setSuccessor
/// (llvm/include/llvm/IR/Instructions.h). Restoring the previous destination
/// must leave the observation expired.
#[test]
fn restoring_branch_destination_does_not_refresh_a_plan() -> IrResult<()> {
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
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let entry = function.entry_block().unwrap();
            let original = function.basic_blocks().nth(1).unwrap().id();
            let replacement = function.basic_blocks().last().unwrap().id();
            let observed = entry
                .instructions()
                .last()
                .unwrap()
                .replaceable_terminator()
                .unwrap();
            let mut plan = CfgEditPlan::new()?;
            plan.replace_terminator(
                observed,
                CfgTerminator::Branch(CfgEdgeTarget::Existing {
                    block: replacement,
                    incoming: Vec::new(),
                }),
            );
            editor.edit_br(entry.id())?.redirect(replacement, &[])?;
            editor.edit_br(entry.id())?.redirect(original, &[])?;
            let count = editor.pending_cfg_updates().len();
            assert!(matches!(
                editor.apply_cfg_edit(plan),
                Err(IrError::CfgPlan(CfgPlanError::StaleTerminator))
            ));
            assert_eq!(editor.pending_cfg_updates().len(), count);
            Ok(())
        })
    });
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific edit tracking around Value::doRAUW in llvm/lib/IR/Value.cpp.
/// Neither a self replacement nor an empty use list rewrites any operand.
#[test]
fn empty_replacements_leave_the_editor_clean() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %x) {
entry:
  %unused = add i32 %x, 1
  %live = add i32 %x, 2
  ret i32 %live
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let entry = editor.function().entry_block().unwrap();
            let mut instructions = entry.instructions();
            let unused = instructions.next().unwrap();
            let live = instructions.next().unwrap();
            editor.replace_all_uses(&live, live)?;
            editor.replace_all_uses(&unused, live)?;
            assert!(!editor.is_dirty());
            Ok(())
        })
    });
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific retained plans around Value::doRAUW (llvm/lib/IR/Value.cpp).
/// Rewriting the branch condition preserves every successor occurrence.
#[test]
fn rewriting_a_condition_expires_the_observed_branch() -> IrResult<()> {
    let source = r"
define void @f(i32 %x) {
entry:
  %alt = icmp eq i32 %x, 1
  %cond = icmp eq i32 %x, 2
  br i1 %cond, label %left, label %right
left:
  ret void
right:
  ret void
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let entry = function.entry_block().unwrap();
            let mut instructions = entry.instructions();
            let alternate = instructions.next().unwrap();
            let condition = instructions.next().unwrap();
            let observed = instructions
                .next()
                .unwrap()
                .replaceable_terminator()
                .unwrap();
            let mut plan = CfgEditPlan::new()?;
            plan.replace_terminator(
                observed,
                CfgTerminator::Branch(CfgEdgeTarget::Existing {
                    block: function.basic_blocks().last().unwrap().id(),
                    incoming: Vec::new(),
                }),
            );
            editor.replace_all_uses(&condition, alternate)?;
            assert!(matches!(
                editor.apply_cfg_edit(plan),
                Err(IrError::CfgPlan(CfgPlanError::StaleTerminator))
            ));
            assert_eq!(editor.pending_cfg_updates().len(), 0);
            Ok(())
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(output.to_string().contains("br i1 %alt,"));
    Ok(())
}
