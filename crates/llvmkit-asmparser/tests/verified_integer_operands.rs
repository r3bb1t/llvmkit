use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    AddInst, Analyses, BlockError, BuilderError, DynBrand, FunctionPhases, FunctionView,
    InstructionCloneError, InstructionKind, InstructionView, IntDyn, IntValueId, IrError, IrResult,
    OperandRole, PatchBody, ReadOnly, ScalarOrVector, VerifiedRead, Width, iterative_patch,
    run_function_pass,
};

fn scalar_add(
    view: InstructionView<'_, DynBrand, ReadOnly>,
) -> AddInst<'_, IntDyn, DynBrand, ReadOnly> {
    let Some(InstructionKind::Add(ScalarOrVector::Scalar(add))) = view.kind() else {
        panic!("expected a scalar add");
    };
    add
}

/// No upstream counterpart for lending a protected pair. The use and placement
/// rules follow `llvm/lib/IR/Verifier.cpp::Verifier::verifyDominatesUse` and
/// `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::SetInsertPoint`.
#[test]
fn verified_integer_roles_preserve_cross_block_availability_and_shape() -> IrResult<()> {
    let source = r"
define i37 @f(i37 %a, i37 %b) {
entry:
  %base = add i37 %a, %b
  br label %next
next:
  %sum = add i37 %base, %b
  ret i37 %sum
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            let (target, id, left, right) =
                phases.read(|function: FunctionView<'_, DynBrand>| {
                    let block = function.basic_blocks()?.nth(1).unwrap();
                    let add = scalar_add(block.instructions()?.next().unwrap());
                    Ok::<_, IrError>((
                        add.operands_target()?,
                        add.id(),
                        add.lhs().id(),
                        add.rhs().id(),
                    ))
                })??;
            let emitted = phases.edit(|editor| {
                editor.with_integer_operands(&target, |at, pair| {
                    assert_eq!(pair.lhs().id(), left);
                    assert_eq!(pair.rhs().id(), right);
                    // The ID alone still cannot prove cross-block availability.
                    assert!(matches!(
                        at.available_value(left),
                        Err(IrError::Builder(BuilderError::OperandUnavailable))
                    ));
                    let sum = at.int_add_pair(pair.swapped())?;
                    assert_eq!(sum.lhs().id(), right);
                    assert_eq!(at.resolve(sum.rhs().id())?.ty().bit_width(), 37);
                    Ok(sum.rhs().id())
                })
            })?;
            let refined = phases.read(|read: VerifiedRead<'_, DynBrand>| {
                read.module()
                    .resolve(id)?
                    .try_shape::<Width<37>>()
                    .unwrap()
                    .operands_target()
            })??;
            phases.edit(|editor| {
                assert!(matches!(
                    editor.with_integer_operands(&target, |_, _| Ok(())),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::StaleTarget
                    ))
                ));
                let block = editor.function().basic_blocks()?.nth(1).unwrap();
                let mut instructions = block.instructions()?;
                assert_eq!(
                    scalar_add(instructions.next().unwrap()).result().id(),
                    emitted
                );
                assert_eq!(scalar_add(instructions.next().unwrap()).id(), id);
                editor.with_integer_operands(&refined, |at, pair| {
                    let _: IntValueId<Width<37>, DynBrand> =
                        at.int_add(pair.lhs(), pair.rhs())?.id();
                    Ok(())
                })
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// No upstream counterpart for lending at a verified use in a dead block.
/// See `llvm/lib/IR/Dominators.cpp::DominatorTree::dominates` and
/// `llvm/lib/IR/Verifier.cpp::Verifier::verifyDominatesUse`.
#[test]
fn verified_integer_roles_keep_the_use_block_in_unreachable_code() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %a) {
entry:
  ret i32 0
dead.def:
  %base = add i32 %a, 1
  unreachable
dead.use:
  %sum = add i32 %base, %a
  ret i32 %sum
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            let target = phases.read(|function: FunctionView<'_, DynBrand>| {
                let block = function.basic_blocks()?.nth(2).unwrap();
                let add = scalar_add(block.instructions()?.next().unwrap())
                    .try_shape::<i32>()
                    .unwrap();
                add.operands_target()
            })??;
            phases.edit(|editor| {
                editor.with_integer_operands(&target, |at, pair| {
                    at.int_add(pair.lhs(), pair.rhs())?;
                    Ok(())
                })
            })
        },
    );
    let verified = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(verified.to_string().contains("add i32 %base, %a\n  %sum"));
    Ok(())
}

/// No upstream counterpart for target expiry. A verified instruction's operands
/// obey `llvm/lib/IR/Verifier.cpp::Verifier::verifyDominatesUse`.
#[test]
fn verified_integer_roles_require_fresh_placement_operands_and_premises() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %a, i32 %b) {
entry:
  %sum = add i32 %a, %b
  %other = add i32 %a, %b
  ret i32 %other
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            let (target, dependent, analyzed, id) = phases.read(
                |function: FunctionView<'_, DynBrand>, read: VerifiedRead<'_, DynBrand>| {
                    let mut instructions = function.entry_block()?.unwrap().instructions()?;
                    let sum = scalar_add(instructions.next().unwrap());
                    let other = instructions
                        .next()
                        .unwrap()
                        .as_computation()
                        .unwrap()
                        .edit_target()?;
                    let target = sum.operands_target()?;
                    let dependent = target.clone().depending_on(other);
                    let analyzed = target.clone().with_analysis(read)?;
                    Ok::<_, IrError>((target, dependent, analyzed, sum.id()))
                },
            )??;
            phases.edit(|editor| {
                let other = editor
                    .function()
                    .entry_block()?
                    .unwrap()
                    .instructions()?
                    .nth(1)
                    .unwrap();
                editor.replace_operand_erased(
                    &other.classify().operand_target(OperandRole::Left)?,
                    scalar_add(other).rhs().as_erased().id(),
                )?;
                // No current verification, even though the add's own match still holds.
                assert!(matches!(
                    editor.with_integer_operands(&target, |_, _| Ok(())),
                    Err(IrError::Builder(BuilderError::OperandUnavailable))
                ));
                Ok(())
            })?;
            phases.read(|_: VerifiedRead<'_, DynBrand>| ())?;
            phases.edit(|editor| {
                for stale in [&dependent, &analyzed] {
                    assert!(matches!(
                        editor.with_integer_operands(stale, |_, _| Ok(())),
                        Err(IrError::InstructionClone(
                            InstructionCloneError::StaleTarget
                        ))
                    ));
                }
                editor.with_integer_operands(&target, |_, _| Ok(()))?;
                assert!(!editor.is_dirty());
                let sum = editor.module().resolve(id)?;
                let a = sum.lhs().as_erased().id();
                let b = sum.rhs().as_erased().id();
                for replacement in [b, a] {
                    editor.replace_operand_erased(
                        &sum.as_view().classify().operand_target(OperandRole::Left)?,
                        replacement,
                    )?;
                }
                Ok(())
            })?;
            phases.read(|_: VerifiedRead<'_, DynBrand>| ())?;
            phases.edit(|editor| {
                assert!(matches!(
                    editor.with_integer_operands(&target, |_, _| Ok(())),
                    Err(IrError::InstructionClone(
                        InstructionCloneError::StaleTarget
                    ))
                ));
                let sum = editor.module().resolve(id)?;
                let current = sum.operands_target()?;
                editor.erase(&sum.as_view().as_non_terminator().unwrap())?;
                assert!(matches!(
                    editor.with_integer_operands(&current, |_, _| Ok(())),
                    Err(IrError::ErasedValueId)
                ));
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// No upstream counterpart for dynamic ownership and function-bound editor
/// loans. See `llvm/lib/IR/Verifier.cpp::Verifier::visitInstruction`.
#[test]
fn verified_integer_roles_reject_a_different_owner_or_function() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %a) {
entry:
  %sum = add i32 %a, 1
  ret i32 %sum
}
define i32 @g(i32 %a) {
entry:
  %sum = add i32 %a, 1
  ret i32 %sum
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let other = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let mut targets = Vec::new();
    for owner in [&module, &other] {
        let g = owner.resolve(owner.function_dyn("g").unwrap())?;
        let instruction = g.entry_block()?.unwrap().instructions()?.next().unwrap();
        targets.push(scalar_add(instruction).operands_target()?);
    }
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                assert!(matches!(
                    editor.with_integer_operands(&targets[0], |_, _| Ok(())),
                    Err(IrError::Block(BlockError::BlockNotInFunction))
                ));
                assert!(matches!(
                    editor.with_integer_operands(&targets[1], |_, _| Ok(())),
                    Err(IrError::ForeignValueId)
                ));
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// No upstream counterpart for the conservative exclusion of edge-defined
/// values. See `llvm/lib/IR/Dominators.cpp::DominatorTree::dominates` and
/// `llvm/lib/IR/Verifier.cpp::Verifier::verifyDominatesUse`.
#[test]
fn ordinary_integer_roles_do_not_lend_terminator_results() -> IrResult<()> {
    for source in [
        r"
declare i32 @callee()
declare i32 @personality(...)
define i32 @f() personality ptr @personality {
entry:
  %value = invoke i32 @callee() to label %target unwind label %unwind
target:
  %sum = add i32 %value, 1
  ret i32 %sum
unwind:
  %exception = landingpad { ptr, i32 } cleanup
  resume { ptr, i32 } %exception
}
",
        r#"
define i32 @f() {
entry:
  %value = callbr i32 asm "", "=r,!i"() to label %fallthrough [label %target]
target:
  %sum = add i32 1, %value
  ret i32 %sum
fallthrough:
  ret i32 0
}
"#,
    ] {
        let module = parse_dynamic(source).unwrap().verify()?;
        let function = module.function_dyn("f").unwrap();
        let pass = iterative_patch(
            |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
                let target = phases.read(|function: FunctionView<'_, DynBrand>| {
                    let block = function.basic_blocks()?.nth(1).unwrap();
                    scalar_add(block.instructions()?.next().unwrap()).operands_target()
                })??;
                phases.edit(|editor| {
                    assert!(matches!(
                        editor.with_integer_operands(&target, |_, _| Ok(())),
                        Err(IrError::Builder(BuilderError::OperandUnavailable))
                    ));
                    assert!(!editor.is_dirty());
                    Ok(())
                })
            },
        );
        run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    }
    Ok(())
}

/// No upstream counterpart for scoped shape retention. Integer vectors
/// obey `llvm/lib/IR/Verifier.cpp::Verifier::visitBinaryOperator`.
#[test]
fn verified_integer_roles_keep_a_scalable_vector_pair() -> IrResult<()> {
    use llvmkit_ir::{ScalableLen, VectorShape, VectorValueId};

    let source = r"
define <vscale x 4 x i37> @f(<vscale x 4 x i37> %a, <vscale x 4 x i37> %b) {
entry:
  %product = mul <vscale x 4 x i37> %a, %b
  ret <vscale x 4 x i37> %product
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            let (target, left, right) =
                phases.read(|function: FunctionView<'_, DynBrand>| {
                    let product = function
                        .entry_block()?
                        .unwrap()
                        .instructions()?
                        .next()
                        .unwrap();
                    let Some(InstructionKind::Mul(ScalarOrVector::Vector(mul))) = product.kind()
                    else {
                        panic!("expected a vector multiply");
                    };
                    let mul = mul
                        .try_shape::<VectorShape<Width<37>, ScalableLen<4>>>()
                        .unwrap();
                    Ok::<_, IrError>((mul.operands_target()?, mul.lhs().id(), mul.rhs().id()))
                })??;
            phases.edit(|editor| {
                editor.with_integer_operands(&target, |_, pair| {
                    let lhs: VectorValueId<Width<37>, ScalableLen<4>, DynBrand> = pair.lhs().id();
                    assert_eq!(lhs, left);
                    assert_eq!(pair.rhs().id(), right);
                    Ok(())
                })?;
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}
