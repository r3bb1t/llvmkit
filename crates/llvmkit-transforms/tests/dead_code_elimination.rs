use std::cell::RefCell;
use std::rc::Rc;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::{
    Analyses, DynBrand, FunctionView, IrResult, Module, PassInstrumentationCallbacks, Verified,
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

/// Subset of `llvm/test/Assembler/debug-label-bitcode.ll`. The same fixture
/// keeps its labels in place after LLVM 22.1.4 `opt -passes=dce -S`.
#[test]
fn preserves_debug_labels_during_dead_code_elimination() -> IrResult<()> {
    let module = optimized(include_str!("fixtures/debug-label-bitcode.ll"))?;
    let output = module.to_string();
    for (name, line_number) in [("top", 4), ("done", 7)] {
        let block = format!("{name}:");
        let line = output
            .lines()
            .skip_while(|line| !line.starts_with(&block))
            .nth(1)
            .expect("debug location at the block start")
            .trim();
        let (label, location) = line
            .strip_prefix("call void @llvm.dbg.label(metadata ")
            .and_then(|operands| operands.split_once("), !dbg "))
            .or_else(|| {
                line.strip_prefix("#dbg_label(")?
                    .strip_suffix(')')?
                    .split_once(", ")
            })
            .expect("debug label and its location");
        let label_definition = format!("{label} = !DILabel(");
        let location_definition = format!("{location} = !DILocation(line: {line_number},");
        assert!(
            output
                .lines()
                .any(|line| line.starts_with(&label_definition)
                    && line.contains(&format!("name: \"{name}\""))
                    && line.ends_with(&format!("line: {line_number})")))
        );
        assert!(
            output
                .lines()
                .any(|line| line.starts_with(&location_definition))
        );
    }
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
