use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, DynBrand, FunctionPhases, InstructionKind, IrError, IrResult, PatchBody,
    PhiEditError, iterative_patch, run_function_pass,
};

/// No upstream counterpart for a checked PHI editor. The paired-edge rule is
/// `Verifier::visitBasicBlock` in `llvm/lib/IR/Verifier.cpp`, and the operand
/// update follows `PHINode::setIncomingValue` and `Use::set`.
#[test]
fn replaces_parallel_incomings_without_touching_other_predecessors() -> IrResult<()> {
    let source = r"
define i32 @f(i1 %condition, i32 %old, i32 %new) {
entry:
  br i1 %condition, label %parallel, label %other
parallel:
  br i1 %condition, label %join, label %join
other:
  br label %join
join:
  %result = phi i32 [ %old, %parallel ], [ %old, %parallel ], [ %old, %other ]
  ret i32 %result
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let function = editor.function();
                let value = editor.module().resolve(function.id()).expect("live ID");
                let old = value.param(1).unwrap().as_erased();
                let new = value.param(2).unwrap().as_erased();
                let block = |name| {
                    function
                        .basic_blocks()
                        .expect("coherent function body")
                        .find(|block| block.name().as_deref() == Some(name))
                        .unwrap()
                };
                let parallel = block("parallel").id();
                let Some(InstructionKind::Phi(phi)) =
                    block("join").instructions()?.next().unwrap().kind()
                else {
                    panic!("expected phi");
                };
                assert!(matches!(
                    phi.incoming_target(block("join").id(), old.id()),
                    Err(IrError::PhiEdit(PhiEditError::MissingPredecessor))
                ));
                assert!(matches!(
                    phi.incoming_target(parallel, new.id()),
                    Err(IrError::PhiEdit(PhiEditError::StaleIncomingValue))
                ));
                assert!(!editor.is_dirty());
                let observed = phi.incoming_target(parallel, old.id())?;
                editor.replace_phi_incoming_erased(&observed, new.id())?;
                assert_eq!(old.users()?.count(), 1);
                assert_eq!(new.users()?.count(), 2);
                assert_eq!(
                    phi.incomings()
                        .map(|(value, _)| value.id())
                        .collect::<Vec<_>>(),
                    [new.id(), new.id(), old.id()],
                );
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific ownership of a selected predecessor's contribution.
/// PHINode::setIncomingValue in llvm/include/llvm/IR/Instructions.h and
/// Verifier::visitBasicBlock in llvm/lib/IR/Verifier.cpp govern the update.
#[test]
fn owned_phi_incoming_rejects_restored_parallel_values() -> IrResult<()> {
    use llvmkit_ir::{FunctionView, VerifiedRead};

    let module = parse_dynamic(
        r"
define i32 @f(i1 %cond, i32 %a, i32 %b) {
entry:
  br i1 %cond, label %join, label %join
join:
  %result = phi i32 [ %a, %entry ], [ %a, %entry ]
  ret i32 %result
}
",
    )
    .unwrap()
    .verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            let (target, pred, a, b) = phases.read(
                |function: FunctionView<'_, DynBrand>, read: VerifiedRead<'_, DynBrand>| {
                    let pred = function
                        .entry_block()
                        .expect("coherent function body")
                        .unwrap()
                        .id();
                    let block = function
                        .basic_blocks()
                        .expect("coherent function body")
                        .nth(1)
                        .unwrap();
                    let Some(InstructionKind::Phi(phi)) =
                        block.instructions()?.next().unwrap().kind()
                    else {
                        panic!("expected phi");
                    };
                    let original = phi.incoming(0)?.0.id();
                    let alternate = function
                        .module()
                        .resolve(function.id())?
                        .param(2)?
                        .as_erased()
                        .id();
                    IrResult::Ok((
                        phi.incoming_target(pred, original)?.with_analysis(read)?,
                        pred,
                        original,
                        alternate,
                    ))
                },
            )??;
            phases.edit(|editor| {
                editor.replace_phi_incoming_erased(&target, a)?;
                assert!(!editor.is_dirty());
                {
                    let mut worklist = editor.worklist()?;
                    let phi = worklist.step()?.unwrap().to_erased().id();
                    assert!(worklist.step()?.is_none());
                    worklist.replace_phi_incoming_erased(&target, b)?;
                    assert_eq!(worklist.step()?.unwrap().to_erased().id(), phi);
                    assert!(worklist.step()?.is_none());
                }
                let block = editor
                    .function()
                    .basic_blocks()
                    .expect("coherent function body")
                    .nth(1)
                    .unwrap();
                let Some(InstructionKind::Phi(phi)) = block.instructions()?.next().unwrap().kind()
                else {
                    panic!("expected phi");
                };
                assert!(phi.incomings().all(|(value, _)| value.id() == b));
                let restore = phi.incoming_target(pred, b)?;
                editor.replace_phi_incoming_erased(&restore, a)?;
                assert!(phi.incomings().all(|(value, _)| value.id() == a));
                Ok(())
            })?;
            phases.edit(|editor| {
                assert!(matches!(
                    editor.replace_phi_incoming_erased(&target, b),
                    Err(IrError::PhiEdit(PhiEditError::StaleIncomingValue))
                ));
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific. A rule using PHINode::setIncomingValue
/// (llvm/include/llvm/IR/Instructions.h) or User::setOperand
/// (llvm/include/llvm/IR/User.h) can depend on both a comparison's
/// placement and an earlier dominance result.
#[test]
fn occurrences_recheck_indirect_premises_after_cfg_and_placement_edits() -> IrResult<()> {
    use llvmkit_ir::{
        Dominators, FunctionView, InstructionView, OperandEditError, VerifiedRead,
        iterative_function,
    };
    let source = r"
define i32 @f(i32 %a, i32 %b) {
entry:
  %sum = add i32 %a, %b
  %cmp = icmp eq i32 %sum, %b
  br i1 %cmp, label %left, label %right
left:
  br label %join
right:
  br label %old
join:
  %result = phi i32 [ %a, %left ]
  %out = add i32 %result, %a
  ret i32 %out
old:
  ret i32 %a
exit:
  ret i32 %b
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        let analyzed = phases.read(
            |function: FunctionView<'_, DynBrand>,
             read: VerifiedRead<'_, DynBrand>,
             dominance: Dominators<'_, DynBrand>| {
                let entry = function
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                assert!(dominance.result().is_reachable_from_entry(entry));
                entry
                    .instructions()?
                    .next()
                    .unwrap()
                    .as_computation()
                    .unwrap()
                    .edit_target()?
                    .with_analysis(read)
            },
        )??;
        phases.edit(|editor| {
            let function = editor.function();
            let mut blocks = function.basic_blocks().expect("coherent function body");
            let mut entry = blocks.next().unwrap().instructions()?;
            let sum = entry.next().unwrap();
            let cmp = entry.next().unwrap().as_computation().unwrap();
            let left = blocks.next().unwrap().id();
            let right = blocks.next().unwrap().id();
            let mut join = blocks.next().unwrap().instructions()?;
            let exit = blocks.last().unwrap().id();
            let Some(InstructionKind::Phi(phi)) = join.next().unwrap().kind() else {
                panic!("expected phi");
            };
            let Some(InstructionKind::Add(llvmkit_ir::ScalarOrVector::Scalar(add))) = sum.kind()
            else {
                panic!("expected add")
            };
            let a = add.lhs().as_erased().id();
            let b = add.rhs().as_erased().id();
            let incoming = phi.incoming_target(left, a)?;
            let operand = join
                .next()
                .unwrap()
                .as_non_terminator()
                .unwrap()
                .operand_target(1)?;
            let stale = cmp.edit_target()?.depending_on(analyzed);
            editor.edit_br(right)?.redirect(exit, &[])?;
            assert!(matches!(
                editor
                    .replace_phi_incoming_erased(&incoming.clone().depending_on(stale.clone()), b),
                Err(IrError::PhiEdit(PhiEditError::StaleIncomingValue))
            ));
            assert!(matches!(
                editor.replace_operand_erased(&operand.clone().depending_on(stale), b),
                Err(IrError::OperandEdit(OperandEditError::StaleUse))
            ));

            // Capture after publication. Only the sum's previous neighbour
            // changes, and erasing the temporary restores even that link.
            let source = sum.as_computation().unwrap();
            let rule = cmp.edit_target()?.depending_on(source.edit_target()?);
            let held_phi = incoming.clone().depending_on(rule.clone());
            let held_operand = operand.clone().depending_on(rule);
            editor.replace_phi_incoming_erased(&held_phi, a)?;
            editor.replace_operand_erased(&held_operand, a)?;
            let temporary =
                editor.clone_computation_before(source, sum.placed().unwrap(), "temporary")?;
            let inserted = InstructionView::try_from(editor.module().resolve(temporary)?)?;
            editor.erase(&inserted.as_non_terminator().unwrap())?;
            assert!(matches!(
                editor.replace_phi_incoming_erased(&held_phi, b),
                Err(IrError::PhiEdit(PhiEditError::StaleIncomingValue))
            ));
            assert!(matches!(
                editor.replace_operand_erased(&held_operand, b),
                Err(IrError::OperandEdit(OperandEditError::StaleUse))
            ));
            editor.replace_phi_incoming_erased(&incoming, b)?;
            editor.replace_operand_erased(&operand, b)
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(output.to_string().contains("%out = add i32 %result, %b"));
    Ok(())
}
