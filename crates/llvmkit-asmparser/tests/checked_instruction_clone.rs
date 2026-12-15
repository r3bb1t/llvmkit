use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    AddInst, Analyses, Capability, DynBrand, FunctionPhases, InstructionCloneError,
    InstructionKind, InstructionView, IntDyn, IrError, IrResult, OperandRole, PatchBody,
    ScalarOrVector, iterative_patch, run_function_pass,
};

fn scalar_add<C: Capability>(
    view: InstructionView<'_, DynBrand, C>,
) -> AddInst<'_, IntDyn, DynBrand, C> {
    let Some(InstructionKind::Add(ScalarOrVector::Scalar(add))) = view.kind() else {
        panic!("expected a scalar add");
    };
    add
}

/// No upstream counterpart for checked placement. The payload copy follows
/// `Instruction::clone` (`llvm/lib/IR/Instruction.cpp`), and the flags
/// follow `BinaryOperator::cloneImpl` (`llvm/lib/IR/Instructions.cpp`).
#[test]
fn clones_flagged_computation_and_keeps_each_operand_use_independent() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %input) {
entry:
  %base = add i32 %input, 1
  %original = add nuw nsw i32 %base, %base
  ret i32 %original
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let mut instructions = entry.instructions()?;
                let base = instructions.next().unwrap();
                let original = instructions.next().unwrap();
                let ret = instructions.next().unwrap();
                let computation = original.as_computation().unwrap();
                assert!(ret.as_computation().is_none());
                assert!(ret.replaceable_terminator().is_none());
                let base_value = base.to_erased();
                assert!(matches!(
                    editor.clone_computation_before(computation, base.placed().unwrap(), "early"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::OperandNotDominating { index: 0 }
                    ))
                ));
                assert!(!editor.is_dirty());
                assert_eq!(base_value.users()?.count(), 2);
                let cloned =
                    editor.clone_computation_before(computation, ret.placed().unwrap(), "copy")?;
                assert_ne!(cloned, original.to_erased().id());
                assert_eq!(base_value.users()?.count(), 4);
                let view =
                    InstructionView::try_from(editor.module().resolve(cloned).expect("live ID"))?;
                let zero = editor.module().i32_type().const_zero().as_erased().id();
                editor.replace_operand_erased(
                    &view.classify().operand_target(OperandRole::Right)?,
                    zero,
                )?;
                assert_eq!(base_value.users()?.count(), 3);
                assert_eq!(scalar_add(original).rhs().as_erased().id(), base_value.id());
                assert_eq!(scalar_add(view).rhs().as_erased().id(), zero);
                Ok(())
            })
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let printed = output.to_string();
    assert!(printed.contains("%original = add nuw nsw i32 %base, %base"));
    assert!(printed.contains("%copy = add nuw nsw i32 %base, 0"));
    Ok(())
}

/// No upstream counterpart for checked clone placement. The adjacency
/// invariant is `Verifier::verifyMustTailCall` (`llvm/lib/IR/Verifier.cpp`).
#[test]
fn clone_cannot_separate_a_musttail_call_from_its_return() -> IrResult<()> {
    let source = r"
declare i32 @callee(i32)

define i32 @f(i32 %input) {
entry:
  %base = add i32 %input, 1
  %result = musttail call i32 @callee(i32 %base)
  ret i32 %result
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let source = entry
                    .instructions()?
                    .next()
                    .unwrap()
                    .as_computation()
                    .unwrap();
                let anchor = entry.instructions()?.last().unwrap().placed().unwrap();
                assert!(matches!(
                    editor.clone_computation_before(source, anchor, "invalid"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::InvalidAnchor
                    ))
                ));
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific. LLVM Instruction::clone copies the current operands.
/// An owned edit target must notice a change even if the use is restored.
#[test]
fn targets_track_the_matched_computation_inside_one_edit() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %a, i32 %b) {
entry:
  %sum = add nuw i32 %a, %b
  %other = add i32 %a, %b
  ret i32 %sum
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let mut instructions = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?;
                let sum = instructions.next().unwrap();
                let other = instructions.next().unwrap();
                let ret = instructions.next().unwrap().placed().unwrap();
                let a = scalar_add(sum).lhs().as_erased().id();
                let b = scalar_add(sum).rhs().as_erased().id();
                editor.replace_operand_erased(
                    &sum.classify().operand_target(OperandRole::Left)?,
                    b,
                )?;
                let matched = sum.as_computation().unwrap().edit_target()?;
                editor.replace_operand_erased(
                    &other.classify().operand_target(OperandRole::Left)?,
                    b,
                )?;
                editor.clone_target_before(&matched, ret, "unrelated")?;
                editor.replace_operand_erased(
                    &sum.classify().operand_target(OperandRole::Left)?,
                    a,
                )?;
                editor.replace_operand_erased(
                    &sum.classify().operand_target(OperandRole::Left)?,
                    b,
                )?;
                assert!(matches!(
                    editor.clone_target_before(&matched, ret, "stale"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::StaleTarget
                    ))
                ));
                // Restoring the exact pair of neighbours must not revive
                // the old placement proof.
                let saved = sum.as_computation().unwrap().edit_target()?;
                let transient =
                    editor.clone_target_before(&saved, other.placed().unwrap(), "transient")?;
                let inserted = InstructionView::try_from(editor.module().resolve(transient)?)?;
                editor.erase(&inserted.as_non_terminator().unwrap())?;
                assert!(matches!(
                    editor.clone_target_before(&saved, ret, "restored"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::StaleTarget
                    ))
                ));
                let current = sum.as_computation().unwrap().edit_target()?;
                editor.clone_target_before(&current, other.placed().unwrap(), "adjacent")?;
                assert!(matches!(
                    editor.clone_target_before(&current, ret, "moved"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::StaleTarget
                    ))
                ));
                Ok(())
            })
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let text = output.to_string();
    assert!(text.contains("%unrelated = add nuw i32 %b, %b"));
    assert!(text.contains("%adjacent = add nuw i32 %b, %b"));
    assert!(!text.contains("%stale") && !text.contains("%moved"));
    Ok(())
}

/// llvmkit-specific target admission before Instruction::clone
/// (llvm/lib/IR/Instruction.cpp). Restoring the old attachment identity
/// cannot revive an observation made before the replacement.
#[test]
fn retained_target_expires_on_metadata_replacement() -> IrResult<()> {
    use llvmkit_ir::{MetadataAttachmentKind, MetadataKind};
    let mut module =
        parse_dynamic("define i32 @f(i32 %a) {\nentry:\n %v = add i32 %a, 1\n ret i32 %v\n}\n")
            .unwrap();
    let function = module.function_dyn("f").unwrap();
    let instruction = module
        .resolve(function)?
        .entry_block()
        .expect("coherent function body")
        .unwrap()
        .instructions()?
        .next()
        .unwrap()
        .to_erased()
        .id();
    let first = module.layout_token().metadata_node(MetadataKind::Tuple {
        distinct: true,
        operands: vec![],
    })?;
    let second = module.layout_token().metadata_node(MetadataKind::Tuple {
        distinct: true,
        operands: vec![],
    })?;
    let kind = MetadataAttachmentKind::Custom("test".into());
    module.set_instruction_metadata(instruction, kind.clone(), first)?;
    let target = InstructionView::try_from(module.resolve(instruction)?)?
        .as_computation()
        .unwrap()
        .edit_target()?;
    module.set_instruction_metadata(instruction, kind.clone(), second)?;
    module.set_instruction_metadata(instruction, kind, first)?;
    let module = module.verify()?;
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let ret = entry.instructions()?.last().unwrap().placed().unwrap();
                assert!(matches!(
                    editor.clone_target_before(&target, ret, "stale"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::StaleTarget
                    ))
                ));
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific target invalidation. The zext comes from
/// llvm/test/Transforms/InstCombine/assoc-cast-assoc.ll, AndZextAnd,
/// with its final mask removed so only the nneg flag changes.
#[test]
fn a_flag_edit_expires_the_match_without_replacing_the_instruction() -> IrResult<()> {
    check_demanded_bits_edit(
        r"
define i5 @f(i3 %a) {
entry:
  %masked = and i3 %a, 3
  %wide = zext i3 %masked to i5
  ret i5 %wide
}
",
        1,
        "zext i3",
        "zext nneg i3",
    )
}

/// llvmkit-specific. Use the or/trunc pair from
/// llvm/test/Transforms/InstCombine/cast.ll, test37. Keep a low bit in
/// the constant so SimplifyDemandedBits edits the operand in place.
#[test]
fn shrinking_a_constant_expires_the_match_and_analysis() -> IrResult<()> {
    check_demanded_bits_edit(
        r"
define i8 @f(i32 %b) {
entry:
  %c = or i32 %b, 513
  %d = trunc i32 %c to i8
  ret i8 %d
}
",
        0,
        "or i32 %b, 513",
        "or i32 %b, 1",
    )
}

fn check_demanded_bits_edit(
    source: &str,
    changed_index: usize,
    from: &str,
    to: &str,
) -> IrResult<()> {
    use llvmkit_ir::{
        DemandedBitsAnalysis, FunctionAnalysisManager, function_pipeline,
        simplify_demanded_bits_pass,
    };
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let mut analyses = Analyses::new();
    let entry = module
        .resolve(function)?
        .entry_block()
        .expect("coherent function body")
        .unwrap();
    let changed = entry.instructions()?.nth(changed_index).unwrap();
    let id = changed.to_erased().id();
    let target = changed.as_computation().unwrap().edit_target()?;
    let unchanged = entry
        .instructions()?
        .nth(1 - changed_index)
        .unwrap()
        .as_computation()
        .unwrap()
        .edit_target()?
        .with_analysis(module.verified_read())?;
    let mut independent = FunctionAnalysisManager::new();
    independent.register_pass(DemandedBitsAnalysis);
    independent.result::<DemandedBitsAnalysis, _>(module.analysis_read(), function)?;
    let before = module.to_string();
    // Keep the verification generation fixed so the unchanged instruction's
    // analysis premise depends on publication of the in-place edit.
    let check = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let ret = entry.instructions()?.last().unwrap().placed().unwrap();
                for stale in [&target, &unchanged] {
                    assert!(matches!(
                        editor.clone_target_before(stale, ret, "stale"),
                        Err(IrError::InstructionClone(
                            InstructionCloneError::StaleTarget
                        ))
                    ));
                }
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    let mut module = function_pipeline((simplify_demanded_bits_pass(), check)).run(
        module,
        function,
        &mut analyses,
    )?;
    assert!(
        independent
            .cached_result::<DemandedBitsAnalysis, _>(
                module.layout_token().analysis_read(),
                function
            )
            .is_none()
    );
    let module = module.verify()?;
    let after = module.to_string();
    assert_ne!(before, after, "{after}");
    assert_eq!(before.replace(from, to), after);
    assert_eq!(
        id,
        module
            .resolve(function)?
            .entry_block()
            .expect("coherent function body")
            .unwrap()
            .instructions()?
            .nth(changed_index)
            .unwrap()
            .to_erased()
            .id()
    );
    Ok(())
}

/// llvmkit-specific. An owned match must see MDNode::replaceOperandWith
/// (llvm/lib/IR/Metadata.cpp) through shared and cyclic attachments, even
/// when the changed node is subsequently restored.
#[test]
fn targets_track_reachable_metadata_contents() -> IrResult<()> {
    use llvmkit_ir::{MetadataAttachmentKind, MetadataKind};
    let mut module =
        parse_dynamic("define i32 @f(i32 %a) {\nentry:\n %v = add i32 %a, 1\n ret i32 %v\n}\n")
            .unwrap();
    let function = module.function_dyn("f").unwrap();
    let instruction = module
        .resolve(function)?
        .entry_block()
        .expect("coherent function body")
        .unwrap()
        .instructions()?
        .next()
        .unwrap()
        .to_erased()
        .id();
    let mut layout = module.layout_token();
    let leaf = layout.metadata_reserve()?;
    let other = layout.metadata_reserve()?;
    let root = layout.metadata_reserve()?;
    layout.metadata_set(
        root,
        MetadataKind::Tuple {
            distinct: true,
            operands: vec![root, leaf, leaf],
        },
    )?;
    layout.set_instruction_metadata(
        instruction,
        MetadataAttachmentKind::Custom("test".into()),
        root,
    )?;
    let computation = InstructionView::try_from(layout.module().resolve(instruction)?)?
        .as_computation()
        .unwrap();
    let original = layout.module().metadata_get(leaf).unwrap();
    let before = computation.edit_target()?;
    let operand = computation
        .instruction()
        .classify()
        .operand_target(OperandRole::Left)?;
    layout.metadata_set(leaf, MetadataKind::Null)?;
    let changed = computation.edit_target()?;
    layout.metadata_set(leaf, original)?;
    let current = computation.edit_target()?;
    layout.metadata_set(other, MetadataKind::Null)?;
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let ret = entry.instructions()?.last().unwrap().placed().unwrap();
                for stale in [&before, &changed] {
                    assert!(matches!(
                        editor.clone_target_before(stale, ret, "stale"),
                        Err(IrError::InstructionClone(
                            InstructionCloneError::StaleTarget
                        ))
                    ));
                }
                // The user and its direct attachment never changed. The
                // reachable node still invalidates the occurrence.
                assert!(matches!(
                    editor.replace_operand_erased(&operand, instruction),
                    Err(IrError::OperandEdit(llvmkit_ir::OperandEditError::StaleUse))
                ));
                // A fresh match gets as far as the attachment policy.
                assert!(matches!(
                    editor.clone_target_before(&current, ret, "current"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::MetadataRequiresRemapping
                    ))
                ));
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module.verify()?, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific. FCmpInst::cloneImpl (llvm/lib/IR/Instructions.cpp)
/// copies the predicate and operands. A rule relying on a comparison
/// behind a select can retain that premise separately from the result.
#[test]
fn targets_preserve_transitive_computation_dependencies() -> IrResult<()> {
    let source = r"
define i32 @f(float %x, float %y, i32 %a, i32 %b) {
entry:
  %alternate = fcmp ogt float %x, %y
  %cmp = fcmp olt float %x, %y
  %chosen = select i1 %cmp, i32 %a, i32 %b
  %sum = add i32 %chosen, %b
  %other = add i32 %a, %b
  ret i32 %sum
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let mut instructions = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?;
                let alternate = instructions.next().unwrap();
                let comparison = instructions.next().unwrap();
                let select = instructions.next().unwrap();
                let sum = instructions.next().unwrap();
                let other = instructions.next().unwrap();
                let ret = instructions.next().unwrap().placed().unwrap();
                let a = scalar_add(other).lhs().as_erased().id();
                let b = scalar_add(other).rhs().as_erased().id();
                editor.replace_operand_erased(
                    &other.classify().operand_target(OperandRole::Left)?,
                    b,
                )?;
                let condition = comparison.as_computation().unwrap().edit_target()?;
                let chosen = select
                    .as_computation()
                    .unwrap()
                    .edit_target()?
                    .depending_on(condition);
                let direct = sum.as_computation().unwrap().edit_target()?;
                let dependent = direct.clone().depending_on(chosen);
                let use_target = sum
                    .classify()
                    .operand_target(OperandRole::Left)?
                    .depending_on(dependent.clone());
                editor.replace_operand_erased(
                    &other.classify().operand_target(OperandRole::Left)?,
                    a,
                )?;
                editor.clone_target_before(&dependent, ret, "current")?;
                // Predicates are immutable on published comparisons.
                // Substitute a comparison with the same operands and the
                // opposite predicate, then restore the original condition.
                editor.replace_all_uses(&comparison, alternate.to_erased())?;
                let swapped = direct
                    .clone()
                    .depending_on(select.as_computation().unwrap().edit_target()?);
                editor.replace_all_uses(&alternate, comparison.to_erased())?;
                assert!(matches!(
                    editor.replace_operand_erased(&use_target, a),
                    Err(IrError::OperandEdit(llvmkit_ir::OperandEditError::StaleUse))
                ));
                for stale in [&dependent, &swapped] {
                    assert!(matches!(
                        editor.clone_target_before(stale, ret, "condition"),
                        Err(IrError::InstructionClone(
                            InstructionCloneError::StaleTarget
                        ))
                    ));
                }
                // A fresh dependency on the comparison itself must also
                // expire when its own operands change and are restored.
                let condition = comparison.as_computation().unwrap().edit_target()?;
                let dependent = direct.clone().depending_on(
                    select
                        .as_computation()
                        .unwrap()
                        .edit_target()?
                        .depending_on(condition),
                );
                let Some(InstructionKind::Fcmp(ScalarOrVector::Scalar(compare))) =
                    comparison.kind()
                else {
                    panic!("expected a scalar fcmp");
                };
                let x = compare.lhs().as_erased().id();
                let y = compare.rhs().as_erased().id();
                editor.replace_operand_erased(
                    &comparison.classify().operand_target(OperandRole::Left)?,
                    y,
                )?;
                editor.replace_operand_erased(
                    &comparison.classify().operand_target(OperandRole::Left)?,
                    x,
                )?;
                assert!(matches!(
                    editor.clone_target_before(&dependent, ret, "stale"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::StaleTarget
                    ))
                ));
                editor.clone_target_before(&direct, ret, "independent")?;
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific. AnalysisManager::invalidate
/// (llvm/include/llvm/IR/PassManagerImpl.h) tracks cached analyses.
/// A target that relied on a verified read must expire independently
/// of the instruction match, including after a prior edit in the pass.
#[test]
fn analysis_dependent_targets_expire_independently() -> IrResult<()> {
    use llvmkit_ir::{Dominators, FunctionView, VerifiedRead};
    let source = r"
define i32 @f(i32 %a, i32 %b) {
entry:
  %cmp = icmp slt i32 %a, %b
  %other = add i32 %a, %b
  ret i32 %other
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let foreign = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let mut instructions = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?;
                let other = instructions.nth(1).unwrap();
                editor.replace_operand_erased(
                    &other.classify().operand_target(OperandRole::Left)?,
                    scalar_add(other).rhs().as_erased().id(),
                )
            })?;
            let (direct, dependent, occurrence) = phases.read(
                |function: FunctionView<'_, DynBrand>,
                 read: VerifiedRead<'_, DynBrand>,
                 dominance: Dominators<'_, DynBrand>| {
                    let entry = function
                        .entry_block()
                        .expect("coherent function body")
                        .unwrap();
                    assert!(dominance.result().is_reachable_from_entry(entry));
                    let target = entry
                        .instructions()?
                        .next()
                        .unwrap()
                        .as_computation()
                        .unwrap()
                        .edit_target()?;
                    assert!(matches!(
                        target.clone().with_analysis(foreign.verified_read()),
                        Err(IrError::ForeignValueId)
                    ));
                    let dependent = target.clone().with_analysis(read)?;
                    let occurrence = entry
                        .instructions()?
                        .nth(1)
                        .unwrap()
                        .classify()
                        .operand_target(OperandRole::Left)?;
                    assert!(matches!(
                        occurrence.clone().with_analysis(foreign.verified_read()),
                        Err(IrError::ForeignValueId)
                    ));
                    IrResult::Ok((target, dependent, occurrence.with_analysis(read)?))
                },
            )??;
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let ret = entry.instructions()?.last().unwrap().placed().unwrap();
                editor.clone_target_before(&dependent, ret, "verified")?;
                let replacement = scalar_add(entry.instructions()?.nth(1).unwrap())
                    .lhs()
                    .as_erased()
                    .id();
                assert!(matches!(
                    editor.replace_operand_erased(&occurrence, replacement),
                    Err(IrError::OperandEdit(llvmkit_ir::OperandEditError::StaleUse))
                ));
                assert!(matches!(
                    editor.clone_target_before(&dependent, ret, "stale"),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::StaleTarget
                    ))
                ));
                editor.clone_target_before(&direct, ret, "independent")?;
                Ok(())
            })
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let text = output.to_string();
    assert!(text.contains("%verified = icmp slt i32 %a, %b"));
    assert!(text.contains("%independent = icmp slt i32 %a, %b"));
    Ok(())
}

/// llvmkit-specific. DIArgList::handleChangedOperand
/// (llvm/lib/IR/DebugInfoMetadata.cpp) updates debug record inputs
/// independently of the adjacent instruction's ordinary operands.
#[test]
fn targets_track_debug_record_argument_rewrites() -> IrResult<()> {
    let source = r#"
define i32 @f(i32 %a) !dbg !3 {
entry:
  %left = add i32 %a, 1
  %right = add i32 %a, 2
    #dbg_value(!DIArgList(i32 %left, i32 %left), !5, !DIExpression(DW_OP_LLVM_arg, 0, DW_OP_LLVM_arg, 1, DW_OP_plus, DW_OP_stack_value), !4)
  %sum = add i32 %a, 3
  ret i32 %sum
}
!0 = !DIFile(filename: "a.c", directory: "/tmp")
!1 = distinct !DICompileUnit(file: !0, language: DW_LANG_C, producer: "llvmkit")
!2 = !DISubroutineType(types: !{null})
!3 = distinct !DISubprogram(name: "f", file: !0, type: !2, unit: !1)
!4 = !DILocation(line: 1, column: 1, scope: !3)
!5 = !DILocalVariable(name: "x", file: !0, type: !6, scope: !3)
!6 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
"#;
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let mut instructions = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?;
                let left = instructions.next().unwrap();
                let right = instructions.next().unwrap();
                let sum = instructions.next().unwrap().as_computation().unwrap();
                let ret = instructions.next().unwrap().placed().unwrap();
                editor.replace_operand_erased(
                    &left.classify().operand_target(OperandRole::Left)?,
                    scalar_add(left).rhs().as_erased().id(),
                )?;
                let before = sum.edit_target()?;
                assert_eq!(left.to_erased().num_uses()?, 2);
                assert!(!right.to_erased().has_uses()?);
                editor.replace_all_uses(&left, right.to_erased())?;
                assert!(!left.to_erased().has_uses()?);
                assert_eq!(right.to_erased().num_uses()?, 2);
                let changed = sum.edit_target()?;
                editor.replace_all_uses(&right, left.to_erased())?;
                assert_eq!(left.to_erased().num_uses()?, 2);
                assert!(!right.to_erased().has_uses()?);
                for stale in [&before, &changed] {
                    assert!(matches!(
                        editor.clone_target_before(stale, ret, "stale"),
                        Err(IrError::InstructionClone(
                            InstructionCloneError::StaleTarget
                        ))
                    ));
                }
                editor.clone_target_before(&sum.edit_target()?, ret, "current")?;
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}
