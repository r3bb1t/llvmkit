use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, BodyEditor, Dominators, DynBrand, FunctionPhases, FunctionView, InlineAsmOptions,
    InstructionView, IrError, IrResult, OperandRole, PatchBody, PhiBatchIndex,
    PhiCoherenceViolation, PhiIncoming, PhiIncomingValue, PhiInsertion, PhiInsertionError,
    iterative_patch, run_function_pass,
};

const CYCLIC_PHIS: &str =
    include_str!("fixtures/upstream/Transforms/SimplifyCFG/2009-01-18-PHIPropCrash.ll");

fn without_cyclic_phis() -> String {
    let mut source: String = CYCLIC_PHIS
        .split_inclusive('\n')
        .filter(|line| {
            !["%tmp10", "%tmp12", "%tmp14"]
                .iter()
                .any(|phi| line.trim_start().starts_with(phi))
        })
        .collect();
    source = source.replace("ret i32 %tmp12", "ret i32 0");
    source
}

fn cyclic_declarations<'edit>(
    editor: &BodyEditor<'edit, DynBrand>,
    self_edge: PhiBatchIndex,
) -> Vec<PhiInsertion<'edit, DynBrand>> {
    let block = |name| {
        editor
            .function()
            .basic_blocks()
            .expect("coherent function body")
            .find(|block| block.name().as_deref() == Some(name))
            .unwrap()
            .id()
    };
    let integer = editor.module().i32_type();
    let ty = integer.as_type();
    let zero = PhiIncomingValue::ExistingValue(integer.const_int(0).as_erased().id());
    let from_batch = |index, name| PhiIncoming::new(PhiIncomingValue::BatchPhi(index), block(name));
    vec![
        PhiInsertion::new(
            block("BB9"),
            ty,
            "tmp10",
            vec![
                PhiIncoming::new(zero, block("BB2")),
                from_batch(PhiBatchIndex::new(1), "BB11"),
            ],
        ),
        PhiInsertion::new(
            block("BB11"),
            ty,
            "tmp12",
            vec![
                PhiIncoming::new(zero, block("BB13")),
                from_batch(PhiBatchIndex::new(0), "BB9"),
            ],
        ),
        PhiInsertion::new(
            block("BB13"),
            ty,
            "tmp14",
            vec![
                PhiIncoming::new(zero, block("BB9")),
                from_batch(self_edge, "BB13"),
            ],
        ),
    ]
}

/// Recreates the forward, backward and self references in
/// `llvm/test/Transforms/SimplifyCFG/2009-01-18-PHIPropCrash.ll` using the
/// pass editor and compares the resulting IR against the fixture.
#[test]
fn inserts_mutually_recursive_phis() -> IrResult<()> {
    let module = parse_dynamic(without_cyclic_phis()).unwrap().verify()?;
    let function = module.function_dyn("func_105").unwrap();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.read(|_: Dominators<'_, DynBrand>| ())?;
            let results = phases.edit(|editor| {
                let declarations = cyclic_declarations(editor, PhiBatchIndex::new(2));
                let results = editor.insert_phi_batch_erased(&declarations)?;
                let names: Vec<_> = results
                    .iter()
                    .map(|&id| editor.module().resolve(id).expect("live ID").name())
                    .collect();
                assert_eq!(
                    names,
                    ["tmp10", "tmp12", "tmp14"].map(|name| Some(name.to_string()))
                );
                Ok(results)
            })?;
            phases.read(
                move |function: FunctionView<'_, DynBrand>,
                      dominators: Dominators<'_, DynBrand>| {
                    let module = function.module();
                    let definition = module.resolve(results[1]).expect("live ID");
                    let user =
                        InstructionView::try_from(module.resolve(results[0]).expect("live ID"))?;
                    let predecessor = function
                        .basic_blocks()?
                        .find(|block| block.name().as_deref() == Some("BB11"))
                        .expect("incoming predecessor")
                        .id();
                    let backedge = user
                        .classify()
                        .operand_occurrence(OperandRole::PhiIncoming {
                            predecessor,
                            index: 1,
                        })?
                        .expect("incoming value from BB11");
                    assert!(dominators.result().dominates_use(definition, backedge));
                    Ok(())
                },
            )?
        },
    );
    let inserted = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    let upstream = parse_dynamic(CYCLIC_PHIS).unwrap().verify()?;
    assert_eq!(
        inserted.to_string(),
        upstream.to_string().replace("ret i32 %tmp12", "ret i32 0"),
    );
    Ok(())
}

fn assert_rejected_batch(index: PhiBatchIndex, expected: IrError) -> IrResult<()> {
    let module = parse_dynamic(without_cyclic_phis()).unwrap().verify()?;
    let original = module.to_string();
    let function = module.function_dyn("func_105").unwrap();
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let declarations = cyclic_declarations(editor, index);
                assert_eq!(
                    editor.insert_phi_batch_erased(&declarations),
                    Err(expected.clone())
                );
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    let result = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert_eq!(result.to_string(), original);
    Ok(())
}

/// llvmkit-specific atomicity check using the CFG from
/// `llvm/test/Transforms/SimplifyCFG/2009-01-18-PHIPropCrash.ll`.
#[test]
fn rejects_unknown_batch_reference_before_insertion() -> IrResult<()> {
    assert_rejected_batch(
        PhiBatchIndex::new(3),
        IrError::PhiBatch(PhiInsertionError::UnknownReference { index: 3, count: 3 }),
    )
}

/// Checks a non-dominating incoming from BB11 in the CFG of
/// `llvm/test/Transforms/SimplifyCFG/2009-01-18-PHIPropCrash.ll`.
#[test]
fn rejects_non_dominating_phi_before_insertion() -> IrResult<()> {
    assert_rejected_batch(
        PhiBatchIndex::new(1),
        IrError::PhiIncomingNotDominating {
            value_block: "BB11".into(),
            pred_block: "BB13".into(),
        },
    )
}

/// Exercises the duplicate-predecessor rule from
/// `llvm/test/Verifier/AmbiguousPhi.ll` through the batch editor.
#[test]
fn rejects_conflicting_values_on_duplicate_edges() -> IrResult<()> {
    let source = include_str!("fixtures/upstream/Verifier/AmbiguousPhi.ll");
    // Use the fixture's CFG and arguments, then attempt the invalid phi edit.
    let baseline: String = source
        .split_inclusive('\n')
        .filter(|line| !line.trim_start().starts_with("%a ="))
        .collect();
    let mut module_owner = parse_dynamic(baseline.replace("ret i32 %a", "ret i32 %i")).unwrap();
    let mut reference_layout = module_owner.layout_token();
    let module = reference_layout.module();
    let unresolved = reference_layout
        .constants()
        .forward_ref_value_placeholder(module.i32_type().as_type())?
        .as_value()
        .id();
    let module = module_owner.verify()?;
    let original = module.to_string();
    let function = module.function_dyn("test").unwrap();
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let function = editor
                    .module()
                    .resolve(editor.function().id())
                    .expect("live ID");
                let mut blocks = editor
                    .function()
                    .basic_blocks()
                    .expect("coherent function body");
                let predecessor = blocks.next().unwrap().id();
                let target = blocks.next().unwrap().id();
                let mut arguments = function.params();
                let first = arguments.next().unwrap().as_erased();
                let second = arguments.next().unwrap().as_erased();
                // llvmkit-specific admission of a live parser sentinel. Both
                // parallel edges agree, yet neither has a valid definition.
                let pending = PhiInsertion::new(
                    target,
                    first.ty(),
                    "pending",
                    vec![
                        PhiIncoming::new(PhiIncomingValue::ExistingValue(unresolved), predecessor);
                        2
                    ],
                );
                assert!(matches!(
                    editor.insert_phi_batch_erased(&[pending]),
                    Err(IrError::UnresolvedForwardReference)
                ));
                assert!(!editor.is_dirty());
                let insertion = PhiInsertion::new(
                    target,
                    first.ty(),
                    "a",
                    vec![
                        PhiIncoming::new(PhiIncomingValue::ExistingValue(first.id()), predecessor),
                        PhiIncoming::new(PhiIncomingValue::ExistingValue(second.id()), predecessor),
                    ],
                );
                let error = editor.insert_phi_batch_erased(&[insertion]).unwrap_err();
                assert_eq!(
                    error,
                    IrError::PhiCoherence(PhiCoherenceViolation::AmbiguousValues {
                        block: "0".into(),
                    }),
                );
                assert_eq!(
                    error.to_string(),
                    "phi has multiple entries for block %0 with different values",
                );
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    let result = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert_eq!(result.to_string(), original);
    Ok(())
}

/// llvmkit-specific editor test for the inline assembly operand check in
/// `llvm/lib/IR/Verifier.cpp::Verifier::visitInstruction`.
#[test]
fn rejects_inline_assembly_as_a_phi_incoming_value() -> IrResult<()> {
    let mut module = parse_dynamic(CYCLIC_PHIS).unwrap();
    let mut layout = module.layout_token();
    let ir = layout.module();
    let signature = ir.function_type_no_parameters(ir.void_type())?;
    let assembly = layout
        .inline_asm(signature, "", "", InlineAsmOptions::new())?
        .as_erased()
        .id();
    let module = module.verify()?;
    let original = module.to_string();
    let function = module.function_dyn("func_105").unwrap();
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let mut blocks = editor
                    .function()
                    .basic_blocks()
                    .expect("coherent function body");
                let predecessor = blocks.next().unwrap().id();
                let target = blocks.next().unwrap().id();
                let insertion = PhiInsertion::new(
                    target,
                    editor.module().resolve(assembly).expect("live ID").ty(),
                    "invalid_asm",
                    vec![PhiIncoming::new(
                        PhiIncomingValue::ExistingValue(assembly),
                        predecessor,
                    )],
                );
                assert_eq!(
                    editor.insert_phi_batch_erased(&[insertion]),
                    Err(IrError::PhiCoherence(
                        PhiCoherenceViolation::InlineAssemblyOperand
                    )),
                );
                assert!(!editor.is_dirty());
                Ok(())
            })
        },
    );
    let result = run_function_pass(pass, module, function, &mut Analyses::new())?.verify()?;
    assert_eq!(result.to_string(), original);
    Ok(())
}
