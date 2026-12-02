use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    Analyses, BodyEditor, Dominators, DynBrand, FunctionPhases, FunctionView, InstructionView,
    IrError, IrResult, PatchBody, PhiBatchIndex, PhiIncoming, PhiIncomingValue, PhiInsertion,
    PhiInsertionError, User, iterative_patch, run_function_pass,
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
                    .map(|&id| editor.module().view(id).name())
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
                    let definition = module.view(results[1]);
                    let user = InstructionView::try_from(module.view(results[0]))?;
                    let backedge = user.operand_use(1).unwrap();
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
