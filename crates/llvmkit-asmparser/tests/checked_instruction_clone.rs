use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, DynBrand, FunctionPhases, InstructionCloneError, InstructionView, IrError, IrResult,
    PatchBody, User, iterative_patch, run_function_pass,
};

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
                let entry = editor.function().entry_block().unwrap();
                let mut instructions = entry.instructions();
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
                assert_eq!(base_value.users().count(), 2);
                let cloned =
                    editor.clone_computation_before(computation, ret.placed().unwrap(), "copy")?;
                assert_ne!(cloned, original.to_erased().id());
                assert_eq!(base_value.users().count(), 4);
                let view = InstructionView::try_from(editor.module().view(cloned))?;
                let zero = editor.module().i32_type().const_zero().as_erased().id();
                editor.replace_operand_erased(view.operand_use(1).unwrap(), zero)?;
                assert_eq!(base_value.users().count(), 3);
                assert_eq!(original.operand(1).unwrap().id(), base_value.id());
                assert_eq!(view.operand(1).unwrap().id(), zero);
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
                let entry = editor.function().entry_block().unwrap();
                let source = entry
                    .instructions()
                    .next()
                    .unwrap()
                    .as_computation()
                    .unwrap();
                let anchor = entry.instructions().last().unwrap().placed().unwrap();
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
                let mut instructions = editor.function().entry_block().unwrap().instructions();
                let sum = instructions.next().unwrap();
                let other = instructions.next().unwrap();
                let ret = instructions.next().unwrap().placed().unwrap();
                let a = sum.operand(0).unwrap().id();
                let b = sum.operand(1).unwrap().id();
                editor.replace_operand_erased(sum.operand_use(0).unwrap(), b)?;
                let matched = sum.as_computation().unwrap().edit_target()?;
                editor.replace_operand_erased(other.operand_use(0).unwrap(), b)?;
                editor.clone_target_before(&matched, ret, "unrelated")?;
                editor.replace_operand_erased(sum.operand_use(0).unwrap(), a)?;
                editor.replace_operand_erased(sum.operand_use(0).unwrap(), b)?;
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
        .unwrap()
        .instructions()
        .next()
        .unwrap()
        .to_erased()
        .id();
    let first = module.metadata_node(MetadataKind::Tuple {
        distinct: true,
        operands: vec![],
    })?;
    let second = module.metadata_node(MetadataKind::Tuple {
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
                let entry = editor.function().entry_block().unwrap();
                let ret = entry.instructions().last().unwrap().placed().unwrap();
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
    use llvmkit_ir::simplify_demanded_bits_pass;
    let module = parse_dynamic(
        r"
define i5 @f(i3 %a) {
entry:
  %masked = and i3 %a, 3
  %wide = zext i3 %masked to i5
  ret i5 %wide
}
",
    )
    .unwrap()
    .verify()?;
    let function = module.function_dyn("f").unwrap();
    let mut analyses = Analyses::new();
    let inst = module
        .resolve(function)?
        .entry_block()
        .unwrap()
        .instructions()
        .nth(1)
        .unwrap();
    let id = inst.to_erased().id();
    let target = inst.as_computation().unwrap().edit_target()?;
    let before = module.to_string();
    let module = run_function_pass(
        simplify_demanded_bits_pass(),
        module,
        function,
        &mut analyses,
    )?
    .verify()?;
    let after = module.to_string();
    assert_ne!(before, after, "{after}");
    assert_eq!(before.replace("zext i3", "zext nneg i3"), after);
    assert_eq!(
        id,
        module
            .resolve(function)?
            .entry_block()
            .unwrap()
            .instructions()
            .nth(1)
            .unwrap()
            .to_erased()
            .id()
    );
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor.function().entry_block().unwrap();
                let ret = entry.instructions().last().unwrap().placed().unwrap();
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
    run_function_pass(pass, module, function, &mut analyses)?.verify()?;
    Ok(())
}
