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
                        .find(|block| block.name().as_deref() == Some(name))
                        .unwrap()
                };
                let parallel = block("parallel").id();
                let Some(InstructionKind::Phi(phi)) =
                    block("join").instructions().next().unwrap().kind()
                else {
                    panic!("expected phi");
                };
                assert!(matches!(
                    editor.replace_phi_incoming_erased(&phi, parallel, new.id(), old.id()),
                    Err(IrError::PhiEdit(PhiEditError::StaleIncomingValue))
                ));
                assert!(!editor.is_dirty());
                editor.replace_phi_incoming_erased(&phi, parallel, old.id(), new.id())?;
                assert_eq!(old.users().count(), 1);
                assert_eq!(new.users().count(), 2);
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
