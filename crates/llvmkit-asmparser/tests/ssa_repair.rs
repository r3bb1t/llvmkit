use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, DynBrand, FunctionPhases, InstructionKind, IrError, IrResult, OperandEditError,
    OperandRole, PatchBody, ScalarOrVector, SsaDefinition, SsaPosition, iterative_patch,
    run_function_pass,
};

/// No upstream counterpart for the checked batch interface. The reaching
/// definitions and matching PHI behavior come from `SSAUpdater::GetValueAtEndOfBlock`
/// (`llvm/lib/Transforms/Utils/SSAUpdater.cpp`) and `SSAUpdaterImpl::FindAvailableVals`
/// (`llvm/include/llvm/Transforms/Utils/SSAUpdaterImpl.h`).
#[test]
fn repairs_a_diamond_and_reuses_the_matching_phi() -> IrResult<()> {
    let source = r"
define i32 @f(i1 %condition, i32 %input) {
entry:
  br i1 %condition, label %left, label %right
left:
  %left.value = add i32 %input, 1
  br label %join
right:
  %right.value = add i32 %input, 2
  br label %join
join:
  %sum = add i32 %input, %input
  ret i32 %sum
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let function = editor.function();
                let block = |name| {
                    function
                        .basic_blocks()
                        .expect("coherent function body")
                        .find(|block| block.name().as_deref() == Some(name))
                        .unwrap()
                };
                let left = block("left");
                let right = block("right");
                let join = block("join");
                let left_value = left.instructions()?.next().unwrap().to_erased();
                let right_value = right.instructions()?.next().unwrap().to_erased();
                let user = join.instructions()?.next().unwrap();
                let definitions = [
                    SsaDefinition::new(left.id(), left_value.id()),
                    SsaDefinition::new(right.id(), right_value.id()),
                ];
                // The PHI changes the predecessor instruction of the sum.
                // Only the plan which relied on that placement should expire.
                let occurrence = user.classify().operand_target(OperandRole::Right)?;
                let placed = occurrence
                    .clone()
                    .depending_on(user.as_computation().unwrap().edit_target()?);
                let position = SsaPosition::EndOfBlock(join.id());
                let repaired =
                    editor.repair_ssa_erased(position, user.ty(), "merged", &definitions)?;
                assert_eq!(repaired.inserted_phis(), &[repaired.value()]);
                assert!(matches!(
                    editor.replace_operand_erased(&placed, repaired.value()),
                    Err(IrError::OperandEdit(OperandEditError::StaleUse))
                ));
                editor.replace_operand_erased(&occurrence, repaired.value())?;
                let repeated =
                    editor.repair_ssa_erased(position, user.ty(), "again", &definitions)?;
                assert_eq!(repeated.value(), repaired.value());
                assert!(repeated.inserted_phis().is_empty());
                Ok(())
            })
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(
        output
            .to_string()
            .contains("%sum = add i32 %input, %merged")
    );
    Ok(())
}

/// No upstream counterpart for the checked batch interface.
/// `SSAUpdater::GetValueInMiddleOfBlock` (SSAUpdater.cpp) obtains the
/// backedge's block-end definition. `SSAUpdaterImpl::GetValue`
/// (SSAUpdaterImpl.h) returns poison for an unreachable query.
#[test]
fn resolves_before_local_definition_and_handles_an_unreachable_cycle() -> IrResult<()> {
    let source = r"
define i32 @f(i1 %condition, i32 %input) {
entry:
  br label %loop
loop:
  %use = add i32 %input, 0
  %later = add i32 %use, 1
  br i1 %condition, label %loop, label %exit
exit:
  ret i32 %later
dead:
  br label %dead
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let function = editor.function();
                let entry = function
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let loop_block = function
                    .basic_blocks()
                    .expect("coherent function body")
                    .nth(1)
                    .unwrap();
                let dead = function
                    .basic_blocks()
                    .expect("coherent function body")
                    .last()
                    .unwrap();
                let mut instructions = loop_block.instructions()?;
                let first = instructions.next().unwrap();
                let local = instructions.next().unwrap().to_erased();
                let Some(InstructionKind::Add(ScalarOrVector::Scalar(add))) = first.kind() else {
                    panic!("expected a scalar add");
                };
                let initial = add.lhs().as_erased();
                let definitions = [
                    SsaDefinition::new(entry.id(), initial.id()),
                    SsaDefinition::new(loop_block.id(), local.id()),
                ];
                let result = editor.repair_ssa_erased(
                    SsaPosition::BeforeLocalDefinition(loop_block.id()),
                    first.ty(),
                    "loop.value",
                    &definitions,
                )?;
                assert_eq!(result.inserted_phis(), &[result.value()]);
                let Some(InstructionKind::Phi(phi)) =
                    loop_block.instructions()?.next().unwrap().kind()
                else {
                    panic!("expected loop phi");
                };
                assert!(
                    phi.incomings()
                        .any(|(value, block)| block == entry.id() && value.id() == initial.id())
                );
                assert!(
                    phi.incomings()
                        .any(|(value, block)| block == loop_block.id() && value.id() == local.id())
                );
                editor.replace_operand_erased(
                    &first.classify().operand_target(OperandRole::Left)?,
                    result.value(),
                )?;
                let no_definition = editor.repair_ssa_erased(
                    SsaPosition::EndOfBlock(dead.id()),
                    first.ty(),
                    "unreachable",
                    &definitions,
                )?;
                assert_eq!(no_definition.value(), first.ty().poison().as_erased().id());
                assert!(no_definition.inserted_phis().is_empty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// No upstream counterpart for checked symbolic PHIs. Pins the loop
/// placement and existing-cycle match in `SSAUpdaterImpl::FindPHIPlacement`
/// and `CheckIfPHIMatches` (`llvm/include/llvm/Transforms/Utils/SSAUpdaterImpl.h`).
#[test]
fn inserts_and_reuses_a_self_referencing_loop_phi() -> IrResult<()> {
    let source = r"
define i32 @f(i1 %condition, i1 %repeat) {
entry:
  br label %header
header:
  %sum = add i32 1, 0
  br i1 %condition, label %set, label %body
set:
  br label %header
body:
  br i1 %repeat, label %header, label %exit
exit:
  ret i32 %sum
}
";
    let module = parse_dynamic(source).expect("well-formed IR").verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let function = editor.function();
                let block = |name| {
                    function
                        .basic_blocks()
                        .expect("coherent function body")
                        .find(|block| block.name().as_deref() == Some(name))
                        .unwrap()
                };
                let header = block("header");
                let user = header.instructions()?.next().unwrap();
                let integer = editor.module().i32_type();
                let definitions = [
                    SsaDefinition::new(block("entry").id(), integer.const_int(1).as_erased().id()),
                    SsaDefinition::new(block("set").id(), integer.const_int(2).as_erased().id()),
                ];
                let result = editor.repair_ssa_erased(
                    SsaPosition::EndOfBlock(header.id()),
                    user.ty(),
                    "carried",
                    &definitions,
                )?;
                assert_eq!(result.inserted_phis(), &[result.value()]);
                let Some(InstructionKind::Phi(phi)) = header.instructions()?.next().unwrap().kind()
                else {
                    panic!("expected loop phi");
                };
                assert!(phi.incomings().any(|(value, predecessor)| {
                    predecessor == block("body").id() && value.id() == result.value()
                }));
                let reused = editor.repair_ssa_erased(
                    SsaPosition::EndOfBlock(block("body").id()),
                    user.ty(),
                    "extra",
                    &definitions,
                )?;
                assert_eq!(reused.value(), result.value());
                assert!(reused.inserted_phis().is_empty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}
