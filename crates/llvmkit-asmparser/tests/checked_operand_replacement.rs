use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, DynBrand, FunctionPhases, IrError, IrResult, OperandEditError, PatchBody, User,
    iterative_patch, run_function_pass,
};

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
                let entry = editor.function().entry_block().unwrap();
                let mut instructions = entry.instructions();
                let sum = instructions.next().unwrap();
                let late = instructions.next().unwrap().to_erased();
                let observed = sum.operand_use(1).unwrap();
                let old = observed.operand();
                let new = editor
                    .module()
                    .resolve(editor.function().id())
                    .expect("live ID")
                    .param(1)?
                    .as_erased();
                assert!(matches!(
                    editor.replace_operand_erased(observed, late.id()),
                    Err(IrError::OperandEdit(OperandEditError::NotDominating))
                ));
                assert!(matches!(
                    editor.replace_operand_erased(observed, unresolved),
                    Err(IrError::UnresolvedForwardReference)
                ));
                assert!(matches!(
                    editor.erase(&sum.as_non_terminator().unwrap()),
                    Err(IrError::InstructionStillUsed)
                ));
                assert!(!editor.is_dirty());
                assert_eq!(old.users().count(), 2);

                editor.replace_operand_erased(observed, new.id())?;
                assert_eq!(sum.operand(0).unwrap().id(), old.id());
                assert_eq!(sum.operand(1).unwrap().id(), new.id());
                assert_eq!(old.users().count(), 1);
                assert_eq!(new.users().count(), 1);
                assert!(matches!(
                    editor.replace_operand_erased(observed, new.id()),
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
                let mut instructions = editor.function().entry_block().unwrap().instructions();
                let load = instructions.next().unwrap();
                let store = instructions.next().unwrap();
                editor.replace_operand_erased(load.operand_use(0).unwrap(), address.id())?;
                editor.replace_operand_erased(store.operand_use(0).unwrap(), input.id())?;
                editor.replace_operand_erased(store.operand_use(1).unwrap(), address.id())?;
                assert_eq!(old.num_uses(), 0);
                assert_eq!(address.num_uses(), 2);
                assert_eq!(input.num_uses(), 1);
                assert_eq!(load.to_erased().num_uses(), 1);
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
                let mut instructions = editor.function().entry_block().unwrap().instructions();
                let allocated = instructions.next().unwrap().to_erased();
                let store = instructions.next().unwrap();
                let swift_store = instructions.next().unwrap();
                for swift in [argument, allocated] {
                    assert!(matches!(
                        editor.replace_operand_erased(store.operand_use(0).unwrap(), swift.id()),
                        Err(IrError::OperandEdit(
                            OperandEditError::SwiftErrorStoreOperand
                        ))
                    ));
                }
                assert!(matches!(
                    editor
                        .replace_operand_erased(swift_store.operand_use(1).unwrap(), ordinary.id()),
                    Err(IrError::OperandEdit(
                        OperandEditError::SwiftErrorStoreOperand
                    ))
                ));
                assert_eq!(argument.num_uses(), 0);
                assert_eq!(allocated.num_uses(), 2);
                assert_eq!(ordinary.num_uses(), 2);
                assert!(!editor.is_dirty());
                editor.replace_operand_erased(store.operand_use(1).unwrap(), argument.id())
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
