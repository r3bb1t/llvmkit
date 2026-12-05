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
