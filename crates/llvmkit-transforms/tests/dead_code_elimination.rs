use std::cell::RefCell;
use std::rc::Rc;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::{
    Analyses, Classified, DynBrand, FunctionView, InstructionKind, IrResult, Module,
    OperandBundleTag, PassInstrumentationCallbacks, Verified, run_function_pass,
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

fn opcodes(function: FunctionView<'_, DynBrand>) -> IrResult<Vec<Opcode>> {
    let mut opcodes = Vec::new();
    for block in function.basic_blocks().expect("coherent function body") {
        opcodes.extend(
            block
                .instructions()?
                .map(|instruction| instruction.opcode()),
        );
    }
    Ok(opcodes)
}

/// The debugify + DCE pipeline in llvm/test/Transforms/DCE/basic.ll.
/// Debug uses must be salvaged before the definitions can be retired.
#[test]
fn salvages_debug_uses_before_retiring_definitions() -> IrResult<()> {
    let source = include_str!("upstream/Transforms/DCE/basic.ll");
    let module = parse_dynamic(source)
        .expect("upstream fixture parses")
        .verify()?;
    let result = parse_module_pass_pipeline("module(debugify),function(dce)")?
        .run(module, &mut Analyses::new())?
        .verify()?;
    let body = result.to_string();
    assert!(body.contains("DW_OP_plus_uconst, 2, DW_OP_constu, 1, DW_OP_minus, DW_OP_stack_value"));
    for name in ["test", "test_lifetime_alloca"] {
        let function = result
            .resolve(result.function_dyn(name).expect("fixture function"))?
            .into();
        assert_eq!(opcodes(function)?, [Opcode::Ret]);
    }
    Ok(())
}

/// Checks the bundle in `llvm/test/Transforms/InstCombine/assume.ll::bundle2`
/// through the typed parser and the DCE caller of `isAssumeWithEmptyBundle`.
#[test]
fn ignored_assumption_bundle_has_a_typed_tag() -> IrResult<()> {
    let source = r#"
declare void @llvm.assume(i1)

define i32 @bundle2(ptr %P) {
  tail call void @llvm.assume(i1 true) ["ignore"(ptr undef)]
  %load = load i32, ptr %P
  ret i32 %load
}
"#;
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.resolve(module.function_dyn("bundle2").unwrap())?;
    let entry = function
        .entry_block()
        .expect("coherent function body")
        .unwrap();
    let call = entry.instructions()?.next().unwrap();
    let Classified::Inst(InstructionKind::Call(call)) = call.classify() else {
        panic!("expected llvm.assume as the first instruction");
    };
    assert_eq!(
        call.operand_bundles().next().unwrap().tag(),
        &OperandBundleTag::Ignore
    );
    assert!(module.to_string().contains("[ \"ignore\"(ptr undef) ]"));
    let module = optimized(source)?;
    let function = module
        .resolve(module.function_dyn("bundle2").unwrap())?
        .into();
    assert_eq!(opcodes(function)?, [Opcode::Load, Opcode::Ret]);
    Ok(())
}

/// Subset of `llvm/test/Assembler/debug-label-bitcode.ll`. The same fixture
/// keeps its labels in place after LLVM 22.1.4 `opt -passes=dce -S`.
#[test]
fn preserves_debug_labels_during_dead_code_elimination() -> IrResult<()> {
    let module = optimized(include_str!("fixtures/Assembler/debug-label-bitcode.ll"))?;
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
    let module = optimized(include_str!(
        "fixtures/Transforms/DCE/allocation-contracts.ll"
    ))?;
    let function = module.function_dyn("allocation_contracts").unwrap();
    assert_eq!(
        opcodes(module.resolve(function)?.into())?,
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
    let module = optimized(include_str!("fixtures/Transforms/DCE/constrained-calls.ll"))?;
    let function = module.function_dyn("constrained_calls").unwrap();
    assert_eq!(
        opcodes(module.resolve(function)?.into())?,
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
    let module = parse_dynamic(include_str!("fixtures/Transforms/DCE/opt-none.ll"))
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
    analyses.set_function_instrumentation(callbacks);

    let module = parse_module_pass_pipeline("function(function(dce,require<domtree>))")?
        .run(module, &mut analyses)?
        .verify()?;
    assert_eq!(
        opcodes(module.resolve(function)?.into())?,
        [Opcode::Add, Opcode::Ret]
    );
    assert_eq!(*ran.borrow(), ["require<domtree>"]);

    let module = run_function_pass(dce(), module, function, &mut analyses)?.verify()?;
    assert_eq!(opcodes(module.resolve(function)?.into())?, [Opcode::Ret]);
    Ok(())
}
