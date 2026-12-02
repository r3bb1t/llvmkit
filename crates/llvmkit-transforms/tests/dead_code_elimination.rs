use std::cell::RefCell;
use std::rc::Rc;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::{
    Analyses, Classified, Constant, ConstantIntValue, DynBrand, FunctionView, IntDyn, IrResult,
    Module, PassInstrumentationCallbacks, ReadOnly, RetInst, TerminatorKind, Verified,
    run_function_pass,
};
use llvmkit_transforms::{dce, parse_module_pass_pipeline};

fn optimized(source: &str) -> IrResult<Module<DynBrand, Verified>> {
    let module = parse_dynamic(source)
        .expect("upstream fixture parses")
        .verify()?;
    parse_module_pass_pipeline("dce")?
        .run(module, &mut Analyses::new())?
        .verify()
}

fn opcodes(function: FunctionView<'_, DynBrand>) -> Vec<Opcode> {
    function
        .basic_blocks()
        .flat_map(|block| block.instructions())
        .map(|instruction| instruction.opcode())
        .collect()
}

fn sole_return(function: FunctionView<'_, DynBrand>) -> RetInst<'_, DynBrand, ReadOnly> {
    let mut blocks = function.basic_blocks();
    let mut instructions = blocks.next().expect("entry block").instructions();
    assert!(blocks.next().is_none());
    let instruction = instructions.next().expect("return instruction");
    let Classified::Term(TerminatorKind::Ret(ret)) = instruction.classify() else {
        panic!("expected return, found {instruction:?}");
    };
    assert!(instructions.next().is_none());
    ret
}

/// Mirrors `llvm/test/Transforms/DCE/guards.ll`.
#[test]
fn eliminates_a_true_guard_and_its_deopt_argument() -> IrResult<()> {
    let module = optimized(include_str!("fixtures/guards.ll"))?;
    let function = module.function_dyn("f").unwrap();
    assert!(
        sole_return(module.view(function).into())
            .return_value()
            .is_none()
    );
    Ok(())
}

/// Subset of `llvm/test/Assembler/debug-label-bitcode.ll`. The same fixture
/// keeps its labels in place after LLVM 22.1.4 `opt -passes=dce -S`.
#[test]
fn preserves_debug_labels_during_dead_code_elimination() -> IrResult<()> {
    let module = optimized(include_str!("fixtures/debug-label-bitcode.ll"))?;
    let output = module.to_string();
    for label in ["top:", "done:"] {
        let mut lines = output.lines().skip_while(|line| !line.starts_with(label));
        assert!(lines.next().is_some(), "{label}");
        let location = lines
            .next()
            .expect("debug location at the block start")
            .trim();
        assert!(
            location.starts_with("call void @llvm.dbg.label(metadata ")
                || location.starts_with("#dbg_label("),
            "{location}"
        );
    }
    assert!(output.lines().any(|line| {
        line.contains("!DILabel(") && line.contains("name: \"top\"") && line.contains("line: 4")
    }));
    Ok(())
}

/// Subset of `llvm/test/Transforms/DCE/basic.ll::test_lifetime_alloca` with
/// the same input and removal checks, before the separate debugify setup.
#[test]
fn eliminates_lifetime_only_allocations() -> IrResult<()> {
    let module = parse_dynamic(include_str!("fixtures/lifetime-alloca.ll"))
        .unwrap()
        .verify()?;
    let function = module.function_dyn("test_lifetime_alloca").unwrap();
    let module = run_function_pass(dce(), module, function, &mut Analyses::new())?.verify()?;
    let value = sole_return(module.view(function).into())
        .return_value()
        .expect("integer return value");
    let zero = ConstantIntValue::<IntDyn, _, _>::try_from(Constant::try_from(value)?)?;
    assert!(zero.ap_int().is_zero());
    Ok(())
}

/// Mirrors `llvm/test/Transforms/DCE/op_bundles.ll`.
#[test]
fn revisits_a_definition_used_by_a_removed_operand_bundle() -> IrResult<()> {
    let module = optimized(include_str!("fixtures/op-bundles.ll"))?;
    let function = module
        .function_dyn("dead_readfirstlane_convergencetoken")
        .unwrap();
    assert!(
        sole_return(module.view(function).into())
            .return_value()
            .is_none()
    );
    assert!(module.to_string().lines().any(|line| {
        line == "define void @dead_readfirstlane_convergencetoken(<2 x i32> %src) convergent {"
    }));
    Ok(())
}

/// LLVM 22.1.4 `opt -passes=dce -S` oracle for explicit allocation
/// contracts in `Local.cpp::wouldInstructionBeTriviallyDead`.
/// The fixture has no upstream file counterpart.
#[test]
fn respects_explicit_allocation_contracts() -> IrResult<()> {
    let module = optimized(include_str!("fixtures/allocation-contracts.ll"))?;
    let function = module.function_dyn("allocation_contracts").unwrap();
    assert_eq!(
        opcodes(module.view(function).into()),
        [Opcode::Call, Opcode::Ret]
    );
    assert!(module.to_string().contains("call void @release(ptr %keep)"));
    Ok(())
}

/// LLVM 22.1.4 `opt -passes=dce -S` oracle for constrained floating-point
/// calls in `Local.cpp::wouldInstructionBeTriviallyDead`.
/// The fixture has no upstream file counterpart.
#[test]
fn respects_constrained_fp_exception_behavior() -> IrResult<()> {
    let module = optimized(include_str!("fixtures/constrained-calls.ll"))?;
    let function = module.function_dyn("constrained_calls").unwrap();
    assert_eq!(
        opcodes(module.view(function).into()),
        [Opcode::Call, Opcode::Ret]
    );
    assert!(module.to_string().contains("metadata !\"fpexcept.strict\""));
    Ok(())
}

/// LLVM 22.1.4 `opt -passes='function(function(dce,require<domtree>))'
/// -debug-pass-manager -S` oracle for `OptNoneInstrumentation::shouldRun`.
/// The fixture has no upstream file counterpart.
#[test]
fn optimizer_pipeline_skips_optional_passes_on_optnone() -> IrResult<()> {
    let module = parse_dynamic(include_str!("fixtures/opt-none.ll"))
        .unwrap()
        .verify()?;
    let function = module.function_dyn("f").unwrap();
    let mut analyses = Analyses::new();
    let callbacks = PassInstrumentationCallbacks::new();
    let ran = Rc::new(RefCell::new(Vec::new()));
    let observed = Rc::clone(&ran);
    callbacks.register_after_pass_callback(move |name, _| {
        observed.borrow_mut().push(name.to_owned());
    });
    analyses
        .function_manager_mut()
        .set_instrumentation(callbacks);

    let module = parse_module_pass_pipeline("function(function(dce,require<domtree>))")?
        .run(module, &mut analyses)?
        .verify()?;
    assert_eq!(
        opcodes(module.view(function).into()),
        [Opcode::Add, Opcode::Ret]
    );
    assert_eq!(*ran.borrow(), ["require<domtree>"]);

    let module = run_function_pass(dce(), module, function, &mut analyses)?.verify()?;
    assert_eq!(opcodes(module.view(function).into()), [Opcode::Ret]);
    Ok(())
}
