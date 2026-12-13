use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, DynBrand, FunctionPhases, InstructionKind, IntValue, IrError, IrResult,
    RegionCloneError, iterative_function, run_function_pass,
};

const LOOP: &str = r"
define i32 @f(i1 noundef %select, i32 %input) {
entry:
  br label %header
header:
  %counter = phi i32 [ %input, %entry ], [ %next, %body ]
  br label %body
body:
  %next = add i32 %counter, 1
  %again = icmp ult i32 %next, 4
  br i1 %again, label %header, label %exit
exit:
  %result = phi i32 [ %next, %body ]
  ret i32 %result
}
";

/// No upstream test for the checked same-function dispatch interface. The
/// clone and remap phases follow `CloneBasicBlock`
/// (`llvm/lib/Transforms/Utils/CloneFunction.cpp`) and `RemapInstruction`
/// (`llvm/lib/Transforms/Utils/ValueMapper.cpp`).
#[test]
fn clones_a_loop_and_remaps_backedge_and_exit_phis() -> IrResult<()> {
    let module = parse_dynamic(LOOP).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let mut blocks = function.basic_blocks().expect("coherent function body");
            let dispatch = blocks.next().unwrap();
            let header = blocks.next().unwrap();
            let body = blocks.next().unwrap();
            let exit = blocks.next().unwrap();
            let old_next = body.instructions()?.next().unwrap().to_erased().id();
            let condition = editor
                .module()
                .resolve(function.id())
                .expect("live ID")
                .param(0)?
                .as_erased();
            let cloned = editor.clone_computation_region(
                &[header.id(), body.id()],
                dispatch.id(),
                IntValue::<bool, _, _>::try_from(condition)?.id(),
                ".clone",
            )?;
            let new_body = cloned.block(body.id()).unwrap();
            let new_next = cloned.instruction(old_next).unwrap();
            assert_ne!(old_next, new_next);
            let Some(InstructionKind::Phi(phi)) = exit.instructions()?.next().unwrap().kind()
            else {
                panic!("expected exit phi");
            };
            assert!(
                phi.incomings()
                    .any(|(value, block)| block == body.id() && value.id() == old_next)
            );
            assert!(
                phi.incomings()
                    .any(|(value, block)| block == new_body && value.id() == new_next)
            );
            Ok(())
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let printed = output.to_string();
    assert!(printed.contains("br i1 %select, label %header.clone, label %header"));
    assert!(
        printed
            .contains("%counter.clone = phi i32 [ %input, %entry ], [ %next.clone, %body.clone ]")
    );
    assert!(printed.contains("%next.clone = add i32 %counter.clone, 1"));
    Ok(())
}

/// No upstream test for atomic validation of a region clone. Existing uses
/// follow `DominatorTree::dominates` (`llvm/lib/IR/Dominators.cpp`).
#[test]
fn refuses_an_escaping_definition_without_changing_the_function() -> IrResult<()> {
    let input = LOOP.replace(
        "  %result = phi i32 [ %next, %body ]\n  ret i32 %result",
        "  ret i32 %next",
    );
    let module = parse_dynamic(input).unwrap().verify()?;
    let original = module.to_string();
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let mut blocks = function.basic_blocks().expect("coherent function body");
            let dispatch = blocks.next().unwrap().id();
            let region: Vec<_> = blocks.take(2).map(|block| block.id()).collect();
            let condition = editor
                .module()
                .resolve(function.id())
                .expect("live ID")
                .param(0)?
                .as_erased();
            assert!(matches!(
                editor.clone_computation_region(
                    &region,
                    dispatch,
                    IntValue::<bool, _, _>::try_from(condition)?.id(),
                    ".clone"
                ),
                Err(IrError::RegionClone(RegionCloneError::EscapingDefinition))
            ));
            assert!(!editor.is_dirty());
            assert_eq!(editor.pending_cfg_updates().len(), 0);
            Ok(())
        })
    });
    let output = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert_eq!(output.to_string(), original);
    Ok(())
}

/// llvmkit-specific topology reporting around CloneBasicBlock
/// (llvm/lib/Transforms/Utils/CloneFunction.cpp). Both cloned exits
/// feed the PHI but cfg::LegalizeUpdates sees one new path to the exit.
#[test]
fn cloned_parallel_exits_report_one_new_path() -> IrResult<()> {
    let source = r"
define i32 @f(i1 %condition, i32 %value) {
entry:
  br label %body
body:
  br i1 %condition, label %join, label %join
join:
  %result = phi i32 [ %value, %body ], [ %value, %body ]
  ret i32 %result
}
";
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.function_dyn("f").unwrap();
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| {
            let function = editor.function();
            let mut blocks = function.basic_blocks().expect("coherent function body");
            let dispatch = blocks.next().unwrap().id();
            let body = blocks.next().unwrap().id();
            let exit = blocks.next().unwrap();
            let module = editor.module();
            let source = module.resolve(function.id())?;
            let condition = source.param(0)?.as_erased();
            let value = source.param(1)?.as_erased();
            let destination = module.resolve(exit.id())?.to_erased();
            assert_eq!(destination.num_uses()?, 2);
            assert_eq!(value.num_uses()?, 2);
            let cloned = editor.clone_computation_region(
                &[body],
                dispatch,
                IntValue::<bool, _, _>::try_from(condition)?.id(),
                ".copy",
            )?;
            let copy = cloned.block(body).unwrap();
            assert_eq!(editor.pending_cfg_updates().len(), 2);
            let Some(InstructionKind::Phi(phi)) = exit.instructions()?.next().unwrap().kind()
            else {
                panic!("expected exit PHI");
            };
            assert_eq!(destination.num_uses()?, 4);
            assert_eq!(value.num_uses()?, 4);
            let result = exit.instructions()?.next().unwrap().to_erased();
            assert!(
                value
                    .users()?
                    .all(|user| user.to_erased().id() == result.id())
            );
            for block in [body, copy] {
                assert_eq!(module.resolve(block)?.to_erased().num_uses()?, 1);
                assert_eq!(
                    destination
                        .users()?
                        .filter(|u| u.parent().expect("live user") == Some(block))
                        .count(),
                    2
                );
                assert_eq!(
                    phi.incomings()
                        .filter(|(incoming, pred)| *pred == block && incoming.id() == value.id())
                        .count(),
                    2
                );
            }
            Ok(())
        })
    });
    run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    Ok(())
}
