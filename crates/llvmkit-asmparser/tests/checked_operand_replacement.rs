use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    AddInst, Analyses, Capability, DynBrand, FunctionPhases, InstructionKind, InstructionView,
    IntDyn, IrError, IrResult, OperandEditError, OperandRole, PatchBody, ScalarOrVector,
    iterative_patch, run_function_pass,
};

fn scalar_add<C: Capability>(
    view: InstructionView<'_, DynBrand, C>,
) -> AddInst<'_, IntDyn, DynBrand, C> {
    let Some(InstructionKind::Add(ScalarOrVector::Scalar(add))) = view.kind() else {
        panic!("expected a scalar add");
    };
    add
}

/// No upstream counterpart for a checked observed use. Uses `Use::set`
/// (`llvm/include/llvm/IR/Use.h`) as the operand update contract and
/// `DominatorTree::dominates` (`llvm/lib/IR/Dominators.cpp`) for availability.
#[test]
fn replaces_exactly_one_operand_and_refuses_a_stale_or_non_dominating_use() -> IrResult<()> {
    let source = r"
define i32 @f(i32 %original, i32 %replacement) {
entry:
  %sum = add i32 %original, %original
  %late = add i32 %sum, 1
  ret i32 %late
}
";
    // A parser placeholder outside the verified body is still a live
    // identity. A checked editor must not introduce it into the function.
    let mut module_owner = parse_dynamic(source).unwrap();
    let mut reference_layout = module_owner.layout_token();
    let module = reference_layout.module();
    let unresolved = reference_layout
        .constants()
        .forward_ref_value_placeholder(module.i32_type().as_type())?
        .as_value()
        .id();
    let module = module_owner.verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap();
                let mut instructions = entry.instructions()?;
                let sum = instructions.next().unwrap();
                let late = instructions.next().unwrap().to_erased();
                let classified = sum.classify();
                let mut operands = classified.operand_occurrences()?;
                let left = operands.next().expect("left occurrence");
                let right = operands.next_back().expect("right occurrence");
                assert!(operands.next().is_none());
                assert_eq!(left.role(), OperandRole::Left);
                assert_eq!(right.role(), OperandRole::Right);
                assert_eq!(left.operand_id(), right.operand_id());
                let observed = classified.operand_target(OperandRole::Right)?;
                let old = right.erased_operand();
                let new = editor
                    .module()
                    .resolve(editor.function().id())
                    .expect("live ID")
                    .param(1)?
                    .as_erased();
                assert!(matches!(
                    editor.replace_operand_erased(&observed, late.id()),
                    Err(IrError::OperandEdit(OperandEditError::NotDominating))
                ));
                assert!(matches!(
                    editor.replace_operand_erased(&observed, unresolved),
                    Err(IrError::UnresolvedForwardReference)
                ));
                assert!(matches!(
                    editor.erase(&sum.as_non_terminator().unwrap()),
                    Err(IrError::InstructionStillUsed)
                ));
                assert!(!editor.is_dirty());
                assert_eq!(old.users()?.count(), 2);

                editor.replace_operand_erased(&observed, new.id())?;
                let add = scalar_add(sum);
                assert_eq!(add.lhs().as_erased().id(), old.id());
                assert_eq!(add.rhs().as_erased().id(), new.id());
                assert_eq!(old.users()?.count(), 1);
                assert_eq!(new.users()?.count(), 1);
                assert!(matches!(
                    editor.replace_operand_erased(&observed, new.id()),
                    Err(IrError::OperandEdit(OperandEditError::StaleUse))
                ));
                Ok(())
            })
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(
        output
            .to_string()
            .contains("add i32 %original, %replacement")
    );
    Ok(())
}

/// LLVM's getIndexedType uses the struct index value, so equal LLVM index
/// types do not guarantee that the current path selects the same field.
#[test]
fn parsed_gep_projection_follows_current_struct_index() -> IrResult<()> {
    let source = r"
define ptr @f(ptr %base) {
entry:
  %address = getelementptr { i32, i64 }, ptr %base, i32 0, i32 0
  %unused = getelementptr { i32, i64 }, ptr %base, i32 0, i32 0
  ret ptr %address
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let entry = editor.function().entry_block()?.unwrap();
                let mut instructions = entry.instructions()?;
                let instruction = instructions.next().unwrap();
                let unused = instructions.next().unwrap();
                let Some(InstructionKind::Gep(gep)) = instruction.kind() else {
                    panic!("expected a GEP");
                };
                let Some(InstructionKind::Gep(unused_gep)) = unused.kind() else {
                    panic!("expected an unused GEP");
                };
                let original = gep.indexed_element_type()?;
                assert!(matches!(
                    instruction.classify().operand_target(OperandRole::Address),
                    Err(IrError::OperandEdit(
                        OperandEditError::UnsupportedRole { .. }
                    ))
                ));
                let module = editor.module();
                let i32_ty = module.i32_type();
                let second = i32_ty.const_int(1i32).as_erased().id();
                let invalid = i32_ty.const_int(2i32).as_erased().id();
                let expected = module.i64_type().as_type();
                let field = OperandRole::GepIndex(1);
                let target = instruction.classify().operand_target(field)?;
                editor.replace_operand_erased(&target, second)?;
                assert_eq!(gep.indexed_element_type()?, expected);
                assert_eq!(unused_gep.indexed_element_type()?, original);
                editor.erase(&unused.as_non_terminator().unwrap())?;
                assert!(matches!(
                    unused_gep.indexed_element_type(),
                    Err(IrError::ErasedValueId)
                ));
                assert_eq!(original, i32_ty.as_type());

                let target = instruction.classify().operand_target(field)?;
                assert!(matches!(
                    editor.replace_operand_erased(&target, invalid),
                    Err(IrError::GepInvalidIndices)
                ));
                assert_eq!(gep.indexed_element_type()?, expected);
                let first = i32_ty.const_int(0i32).as_erased().id();
                editor.replace_operand_erased(&target, first)?;
                assert_eq!(gep.indexed_element_type()?, original);
                let target = instruction.classify().operand_target(field)?;
                editor.replace_operand_erased(&target, second)?;
                assert_eq!(gep.indexed_element_type()?, expected);
                Ok(())
            })
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(
        output
            .to_string()
            .contains("getelementptr { i32, i64 }, ptr %base, i32 0, i32 1")
    );
    Ok(())
}

/// No upstream counterpart for the checked editor. The use-list updates
/// follow the `Use::set` contract (`llvm/include/llvm/IR/Use.h`).
#[test]
fn replaces_load_address_and_both_store_operands() -> IrResult<()> {
    let source = r"
define i32 @f(ptr %old, ptr %new, i32 %input) {
entry:
  %loaded = load volatile i32, ptr %old, align 4
  store volatile i32 %loaded, ptr %old, align 4
  ret i32 %loaded
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let signature = editor
                    .module()
                    .resolve(editor.function().id())
                    .expect("live ID");
                let old = signature.param(0)?.as_erased();
                let address = signature.param(1)?.as_erased();
                let input = signature.param(2)?.as_erased();
                let mut instructions = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?;
                let load = instructions.next().unwrap();
                let store = instructions.next().unwrap();
                editor.replace_operand_erased(
                    &load.classify().operand_target(OperandRole::Address)?,
                    address.id(),
                )?;
                editor.replace_operand_erased(
                    &store.classify().operand_target(OperandRole::StoredValue)?,
                    input.id(),
                )?;
                editor.replace_operand_erased(
                    &store.classify().operand_target(OperandRole::Address)?,
                    address.id(),
                )?;
                assert_eq!(old.num_uses()?, 0);
                assert_eq!(address.num_uses()?, 2);
                assert_eq!(input.num_uses()?, 1);
                assert_eq!(load.to_erased().num_uses()?, 1);
                Ok(())
            })
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let text = output.to_string();
    assert!(text.contains("load volatile i32, ptr %new, align 4"));
    assert!(text.contains("store volatile i32 %input, ptr %new, align 4"));
    Ok(())
}

/// No upstream checked operand editor. The usage rule comes from
/// `Verifier::verifySwiftErrorValue` (`llvm/lib/IR/Verifier.cpp`).
#[test]
fn refuses_to_lose_the_address_use_of_a_swifterror_store_operand() -> IrResult<()> {
    let source = r"
define void @f(ptr %ordinary, ptr swifterror %argument) {
entry:
  %allocated = alloca swifterror ptr
  store ptr %ordinary, ptr %ordinary
  store ptr %allocated, ptr %allocated
  ret void
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let signature = editor
                    .module()
                    .resolve(editor.function().id())
                    .expect("live ID");
                let ordinary = signature.param(0)?.as_erased();
                let argument = signature.param(1)?.as_erased();
                let mut instructions = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?;
                let allocated = instructions.next().unwrap().to_erased();
                let store = instructions.next().unwrap();
                let swift_store = instructions.next().unwrap();
                for swift in [argument, allocated] {
                    assert!(matches!(
                        editor.replace_operand_erased(
                            &store.classify().operand_target(OperandRole::StoredValue)?,
                            swift.id()
                        ),
                        Err(IrError::OperandEdit(
                            OperandEditError::SwiftErrorStoreOperand
                        ))
                    ));
                }
                assert!(matches!(
                    editor.replace_operand_erased(
                        &swift_store
                            .classify()
                            .operand_target(OperandRole::Address)?,
                        ordinary.id()
                    ),
                    Err(IrError::OperandEdit(
                        OperandEditError::SwiftErrorStoreOperand
                    ))
                ));
                assert_eq!(argument.num_uses()?, 0);
                assert_eq!(allocated.num_uses()?, 2);
                assert_eq!(ordinary.num_uses()?, 2);
                assert!(!editor.is_dirty());
                editor.replace_operand_erased(
                    &store.classify().operand_target(OperandRole::Address)?,
                    argument.id(),
                )
            })
        },
    );
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert!(
        output
            .to_string()
            .contains("store ptr %ordinary, ptr %argument")
    );
    Ok(())
}

/// llvmkit-specific read-to-edit handoff for User::getOperandUse and
/// User::setOperand (llvm/include/llvm/IR/User.h). An edit and its inverse
/// cannot restore the authority of the original observation.
#[test]
fn owned_operand_survives_another_user_but_not_restoration() -> IrResult<()> {
    use llvmkit_ir::{FunctionView, instr_types::Opcode};
    let source = r"
define i32 @f(i32 %a, i32 %b) {
entry:
  %sum = add i32 %a, %b
  %other = add i32 %a, %b
  %cmp = icmp eq i32 %a, %b
  ret i32 %sum
}
";
    let foreign = {
        let module = parse_dynamic(source).unwrap().verify()?;
        let function = module.function_dyn("f").unwrap();
        let sum = module
            .resolve(function)?
            .entry_block()
            .expect("coherent function body")
            .unwrap()
            .instructions()?
            .next()
            .unwrap();
        sum.classify().operand_target(OperandRole::Left)?
    };
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            let (target, unrelated, a, b) =
                phases.read(|function: FunctionView<'_, DynBrand>| {
                    let mut body = function
                        .entry_block()
                        .expect("coherent function body")
                        .unwrap()
                        .instructions()?;
                    let sum = body.next().unwrap();
                    let other = body.next().unwrap();
                    let cmp = body.next().unwrap();
                    assert!(matches!(
                        cmp.classify().operand_target(OperandRole::Left),
                        Err(IrError::OperandEdit(OperandEditError::UnsupportedOpcode {
                            opcode: Opcode::Icmp
                        }))
                    ));
                    assert!(matches!(
                        sum.classify().operand_target(OperandRole::Source),
                        Err(IrError::OperandEdit(OperandEditError::MissingRole {
                            opcode: Opcode::Add
                        }))
                    ));
                    let add = scalar_add(sum);
                    IrResult::Ok((
                        sum.classify().operand_target(OperandRole::Left)?,
                        other.classify().operand_target(OperandRole::Left)?,
                        add.lhs().as_erased().id(),
                        add.rhs().as_erased().id(),
                    ))
                })??;
            phases.edit(|editor| {
                assert!(matches!(
                    editor.replace_operand_erased(&foreign, a),
                    Err(IrError::ForeignValueId)
                ));
                editor.replace_operand_erased(&target, a)?;
                assert!(!editor.is_dirty());
                editor.replace_operand_erased(&unrelated, b)?;
                let mut body = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?;
                let sum = body.next().unwrap();
                let other = body.next().unwrap().as_non_terminator().unwrap();
                // Observing a neighbour-sensitive computation must not change
                // the invalidation policy for a payload-only occurrence.
                let _placement = sum.as_computation().unwrap().edit_target()?;
                let retired = other
                    .as_view()
                    .classify()
                    .operand_target(OperandRole::Left)?;
                editor.erase(&other)?;
                assert!(matches!(
                    editor.replace_operand_erased(&retired, a),
                    Err(IrError::ErasedValueId)
                ));
                assert!(matches!(
                    other.as_view().classify().operand_target(OperandRole::Left),
                    Err(IrError::ErasedValueId)
                ));
                let historical = sum
                    .classify()
                    .operand_occurrence(OperandRole::Left)?
                    .unwrap();
                editor.replace_operand_erased(&target, b)?;
                let restore = sum.classify().operand_target(OperandRole::Left)?;
                editor.replace_operand_erased(&restore, a)?;
                assert_eq!(
                    historical.erased_operand().id(),
                    scalar_add(sum).lhs().as_erased().id()
                );
                Ok(())
            })?;
            phases.edit(|editor| {
                assert!(matches!(
                    editor.replace_operand_erased(&target, b),
                    Err(IrError::OperandEdit(OperandEditError::StaleUse))
                ));
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}

/// llvmkit-specific maintenance of an active checked editor worklist.
/// InstructionWorklist (llvm/include/llvm/Transforms/Utils/InstructionWorklist.h)
/// revisits users and definitions affected by Use::set.
#[test]
fn active_worklist_revisits_the_edited_user_and_previous_operand() -> IrResult<()> {
    let module = parse_dynamic(
        r"
define i32 @f(i32 %x) {
entry:
  %def = add i32 %x, 1
  %sum = add i32 %def, %def
  ret i32 %sum
}
",
    )
    .unwrap()
    .verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let mut worklist = editor.worklist()?;
                let sum = worklist.step()?.unwrap();
                let def = worklist.step()?.unwrap();
                assert!(worklist.step()?.is_none());
                let x = scalar_add(def.as_view()).lhs().as_erased().id();
                let target = sum
                    .as_view()
                    .classify()
                    .operand_target(OperandRole::Right)?;
                worklist.replace_operand_erased(&target, x)?;
                assert_eq!(
                    worklist.step()?.unwrap().to_erased().id(),
                    sum.to_erased().id()
                );
                assert_eq!(
                    worklist.step()?.unwrap().to_erased().id(),
                    def.to_erased().id()
                );
                assert!(worklist.step()?.is_none());
                assert!(matches!(
                    worklist.replace_operand_erased(&target, x),
                    Err(IrError::OperandEdit(OperandEditError::StaleUse))
                ));
                assert!(worklist.step()?.is_none());
                Ok(())
            })
        },
    );
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}
