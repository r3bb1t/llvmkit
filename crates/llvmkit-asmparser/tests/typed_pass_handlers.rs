use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    AAResults, AddFlags, AliasResult, Analyses, BlockError, BodyEditor, CfgEditor,
    DominatorTreeAnalysis, Dominators, Dyn, DynBrand, FunctionAnalysisManager, FunctionId,
    FunctionPhases, FunctionView, Inspect, IrError, IrResult, ModRefInfo, Module, ModuleAnalysis,
    ModuleAnalysisInput, ModuleAnalysisQueries, ModuleAnalysisResult, ModuleEditor, ModulePhases,
    ModuleView, PassInstrumentationCallbacks, PatchBody, ValueId, Verified, VerifiedRead,
    function_pipeline, inspect_function, inspect_module, inspect_module_with_functions,
    inspect_then_patch, inspect_then_reshape, inspect_then_rewrite, iterative_function,
    iterative_module, iterative_patch, module_pipeline, require_dominator_tree, run_function_pass,
    run_module_pass,
};
use llvmkit_transforms::parse_function_pass_pipeline;

const SOURCE: &str = "define i32 @f(i32 %x) { entry: %dead = add i32 %x, 1\n ret i32 %x\n }";

/// Adapts `llvm/test/Verifier/callbr.ll`'s
/// `test_callbr_landingpad_not_first_inst`: begin with the invalid first
/// call removed. Exercise llvmkit's insertion proof at each side of the
/// mandatory landing-pad call.
#[test]
fn protected_position_preserves_the_callbr_landingpad_prefix() -> IrResult<()> {
    let source = "
declare i32 @llvm.callbr.landingpad.i32(i32)
define i32 @test_callbr_landingpad_not_first_inst() {
entry:
  %0 = callbr i32 asm \"\", \"=r,!i\"()
          to label %asm.fallthrough [label %landingpad]

asm.fallthrough:
  ret i32 42

landingpad:
  %out = call i32 @llvm.callbr.landingpad.i32(i32 %0)
  ret i32 %out
}";
    let mut module = parse_dynamic(source).expect("upstream fixture parses");
    let mut key = module.layout_token();
    let block = key
        .module()
        .as_view()
        .functions()?
        .last()
        .unwrap()
        .basic_blocks()
        .expect("coherent function body")
        .last()
        .unwrap();
    let (landingpad, ret) = {
        let mut sites = block.placed_instructions()?;
        (sites.next().unwrap(), sites.next().unwrap())
    };
    let folder = llvmkit_ir::NoFolder;
    let mut builder = llvmkit_ir::IrBuilder::<_, _, _, Dyn>::with_folder(&mut key, folder)
        .position_before(landingpad)?;
    assert!(matches!(
        builder.with_position(|position| position
            .int_add_with_flags(1i32, 2i32, AddFlags::new(), "invalid")
            .map(|_| ())),
        Err(IrError::Builder(
            llvmkit_ir::BuilderError::IllegalInsertionPosition
        ))
    ));
    let mut builder = llvmkit_ir::IrBuilder::<_, _, _, Dyn>::with_folder(&mut key, folder)
        .position_before(ret)?;
    builder.with_position(|position| {
        position
            .int_add_with_flags(1i32, 2i32, AddFlags::new(), "valid")
            .map(|_| ())
    })?;
    let ir = module.verify()?.to_string();
    assert!(ir.contains("%out = call i32 @llvm.callbr.landingpad.i32(i32 %0)\n  %valid = add"));
    Ok(())
}

fn fixture() -> (Module<DynBrand, Verified>, FunctionId<Dyn, DynBrand>) {
    let module = parse_dynamic(SOURCE).unwrap().verify().unwrap();
    let function = module
        .as_view()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap()
        .id();
    (module, function)
}

fn count_analyses(analyses: &mut Analyses<'_, DynBrand>) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let observed = Rc::clone(&count);
    let callbacks = PassInstrumentationCallbacks::new();
    callbacks.register_before_analysis_callback(move |_| observed.set(observed.get() + 1));
    analyses.set_function_instrumentation(callbacks);
    count
}

/// llvmkit-specific parameter inference and duplicate requirement check,
/// anchored at `llvm/include/llvm/IR/PassManager.h::AnalysisManager::getResult`.
#[test]
fn handler_parameters_infer_and_share_the_analysis() -> IrResult<()> {
    fn inspect(
        function: FunctionView<'_, DynBrand>,
        first: Dominators<'_, DynBrand>,
        second: Dominators<'_, DynBrand>,
    ) {
        assert!(
            first.result().is_reachable_from_entry(
                function
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
            )
        );
        assert!(
            second.result().is_reachable_from_entry(
                function
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
            )
        );
    }

    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    let count = count_analyses(&mut analyses);
    let _: Module<_, Verified> =
        function_pipeline((inspect_function(inspect),)).run(module, function, &mut analyses)?;
    assert_eq!(count.get(), 1);
    Ok(())
}

/// Subset of LLVM's `llvm/test/Other/new-pass-manager.ll` `require<domtree>` run.
#[test]
fn require_domtree_runs_through_both_pipeline_forms() -> IrResult<()> {
    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    let count = Rc::new(Cell::new(0));
    let observed = Rc::clone(&count);
    let callbacks = PassInstrumentationCallbacks::new();
    callbacks.register_before_pass_callback(|_, required| {
        assert!(required);
        false
    });
    callbacks.register_before_analysis_callback(move |_| observed.set(observed.get() + 1));
    analyses.set_function_instrumentation(callbacks);
    let _: Module<_, Verified> =
        function_pipeline((require_dominator_tree(),)).run(module, function, &mut analyses)?;
    assert_eq!(count.get(), 1);

    let (module, function) = fixture();
    let mut textual = parse_function_pass_pipeline("require<domtree>,require<domtree>")?;
    assert_eq!(
        textual.pass_names().collect::<Vec<_>>(),
        ["require<domtree>"; 2]
    );
    textual.run(module, function, &mut analyses)?;
    assert_eq!(count.get(), 2);
    Ok(())
}

fn find_dead(
    function: FunctionView<'_, DynBrand>,
    dom: Dominators<'_, DynBrand>,
) -> IrResult<Option<ValueId<DynBrand>>> {
    let Some(entry) = function.entry_block().expect("coherent function body") else {
        return Ok(None);
    };
    assert!(dom.result().is_reachable_from_entry(entry));
    Ok(entry
        .instructions()?
        .find(|inst| inst.name().as_deref() == Some("dead"))
        .map(|inst| inst.to_erased().id()))
}

fn find_non_terminator<'read>(
    function: FunctionView<'read, DynBrand>,
    id: ValueId<DynBrand>,
) -> IrResult<llvmkit_ir::NonTerminator<'read, DynBrand, llvmkit_ir::ReadOnly>> {
    for block in function.basic_blocks().expect("coherent function body") {
        if let Some(instruction) = block
            .instructions()?
            .find(|inst| inst.to_erased().id() == id)
        {
            return instruction
                .as_non_terminator()
                .ok_or(IrError::ForeignValueId);
        }
    }
    Err(IrError::ForeignValueId)
}

fn erase_dead(editor: &mut BodyEditor<'_, DynBrand>, id: ValueId<DynBrand>) -> IrResult<()> {
    let inst = find_non_terminator(editor.function(), id)?;
    editor.erase(&inst)
}

/// llvmkit-specific split-phase analogue of `llvm/lib/Transforms/Scalar/DCE.cpp::DCEInstruction`.
#[test]
fn inspect_then_patch_lends_an_editor_after_the_read() -> IrResult<()> {
    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    let out = run_function_pass(
        inspect_then_patch(find_dead, erase_dead),
        module,
        function,
        &mut analyses,
    )?;
    assert!(!format!("{out}").contains("%dead"));
    let out = out.verify()?;
    let out = run_function_pass(
        inspect_then_patch(find_dead, |_, _| panic!("the plan is absent")),
        out,
        function,
        &mut analyses,
    )?;
    out.verify()?;
    Ok(())
}

fn split(editor: &mut CfgEditor<'_, DynBrand>) -> IrResult<()> {
    let entry = editor
        .function()
        .entry_block()
        .expect("coherent function body")
        .unwrap();
    let before = entry.instructions()?.last().unwrap();
    editor.split_block(entry.id(), &before, "split")?;
    Ok(())
}

/// llvmkit-specific two-phase CFG edit check for
/// `llvm/include/llvm/Analysis/GenericDomTreeUpdaterImpl.h::GenericDomTreeUpdater::applyUpdates`.
#[test]
fn two_phase_cfg_edits_repair_cached_dominators() -> IrResult<()> {
    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    let count = count_analyses(&mut analyses);
    let pass = inspect_then_reshape(
        |_: Dominators<'_, DynBrand>| Some(()),
        |editor, ()| split(editor),
    );
    let output = function_pipeline((pass, inspect_function(check_split))).run(
        module,
        function,
        &mut analyses,
    )?;
    assert_eq!(count.get(), 1);
    output.verify()?;
    Ok(())
}

fn check_split(function: FunctionView<'_, DynBrand>, dominators: Dominators<'_, DynBrand>) {
    let last = function
        .basic_blocks()
        .expect("coherent function body")
        .last()
        .unwrap();
    assert_eq!(
        function
            .basic_blocks()
            .expect("coherent function body")
            .count(),
        2
    );
    assert!(dominators.result().is_reachable_from_entry(last));
}

/// llvmkit-specific admission check for the function scope described by
/// `llvm/include/llvm/IR/PassManager.h::ModuleToFunctionPassAdaptor`.
#[test]
fn body_edits_refuse_instructions_from_another_function() -> IrResult<()> {
    let input = format!("{SOURCE}\n{}", SOURCE.replacen("@f", "@g", 1));
    let module = parse_dynamic(&input).unwrap().verify()?;
    let function = module.as_view().functions()?.next().unwrap().id();
    let mut analyses = Analyses::new();
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            phases.edit(|editor| {
                let other = editor
                    .module()
                    .functions()
                    .expect("coherent function list")
                    .find(|candidate| candidate.id() != editor.function().id())
                    .unwrap();
                let target = other
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?
                    .next()
                    .unwrap();
                let local = editor
                    .function()
                    .entry_block()
                    .expect("coherent function body")
                    .unwrap()
                    .instructions()?
                    .next()
                    .unwrap();
                assert!(matches!(
                    editor.erase(&target.as_non_terminator().unwrap()),
                    Err(IrError::Block(BlockError::BlockNotInFunction))
                ));
                assert!(matches!(
                    editor.replace_all_uses(&target, local.to_erased()),
                    Err(IrError::Block(BlockError::BlockNotInFunction))
                ));
                assert!(matches!(
                    editor.replace_all_uses(&local, target.to_erased()),
                    Err(IrError::Block(BlockError::BlockNotInFunction))
                ));
                Ok(())
            })
        },
    );
    let before = format!("{module}");
    let after = run_function_pass(pass, module, function, &mut analyses)?.verify()?;
    assert_eq!(format!("{after}"), before);
    Ok(())
}

/// llvmkit-specific preservation check for
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::invalidate`.
#[test]
fn iterative_body_edits_preserve_cfg_analyses() -> IrResult<()> {
    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    let count = count_analyses(&mut analyses);
    let pass = iterative_patch(
        |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| {
            let dead = phases.read(find_dead)??.unwrap();
            phases.edit(|editor| erase_dead(editor, dead))?;
            assert!(phases.read(find_dead)??.is_none());
            Ok(())
        },
    );
    let mut pipeline = function_pipeline((pass, require_dominator_tree()));
    let output = pipeline.run(module, function, &mut analyses)?;
    assert_eq!(count.get(), 1);
    output.verify()?;
    Ok(())
}

/// llvmkit-specific AA freshness check for
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::invalidate`.
#[test]
fn typed_alias_analysis_refreshes_after_a_pointer_operand_edit() -> IrResult<()> {
    fn query(
        function: FunctionView<'_, DynBrand>,
        alias: AAResults<'_, DynBrand>,
        _: Dominators<'_, DynBrand>,
    ) -> IrResult<AliasResult> {
        let accesses = function
            .entry_block()
            .expect("coherent function body")
            .unwrap()
            .instructions()?
            .filter_map(|instruction| {
                alias
                    .memory_instruction(instruction)
                    .unwrap()
                    .single_access_location()
            })
            .collect::<Vec<_>>();
        let [store, load] = accesses.as_slice() else {
            panic!("the fixture contains one store and one load");
        };
        alias.alias(store, load)
    }

    let module = parse_dynamic(
        "define i8 @f() {
          %first = alloca i8
          %second = alloca i8
          store i8 1, ptr %first
          %loaded = load i8, ptr %second
          ret i8 %loaded
        }",
    )
    .unwrap()
    .verify()?;
    let function = module
        .as_view()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap()
        .id();
    let mut analyses = Analyses::new();
    let count = count_analyses(&mut analyses);
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, PatchBody>| -> IrResult<()> {
            assert_eq!(phases.read(query)??, AliasResult::No);
            assert_eq!(phases.read(query)??, AliasResult::No);
            assert_eq!(count.get(), 2);
            phases.edit(|editor| {
                let mut instructions = editor.body_instructions()?;
                let first = instructions.next().unwrap();
                let second = instructions.next().unwrap();
                editor.replace_all_uses(&first.as_view(), second.to_erased())
            })?;
            assert_eq!(phases.read(query)??, AliasResult::Must);
            assert_eq!(count.get(), 3, "AA reruns while dominators are preserved");
            Ok(())
        },
    );
    run_function_pass(pass, module, function, &mut analyses)?.verify()?;
    Ok(())
}

/// llvmkit-specific interrupted-edit check for
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::invalidate`.
#[test]
fn caught_unwind_during_an_edit_evicts_its_cached_result() -> IrResult<()> {
    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    let count = count_analyses(&mut analyses);
    let pass = iterative_function(|phases: &mut FunctionPhases<'_, '_, '_, DynBrand>| {
        phases.read(|_: Dominators<'_, DynBrand>| ())?;
        let result = catch_unwind(AssertUnwindSafe(|| {
            phases.edit::<()>(|editor| {
                split(editor)?;
                panic!("interrupted after mutating the CFG");
            })
        }));
        assert!(result.is_err());
        phases.read(check_split)?;
        Ok(())
    });
    run_function_pass(pass, module, function, &mut analyses)?.verify()?;
    assert_eq!(count.get(), 2);
    Ok(())
}

/// llvmkit-specific failed-edit check for `llvm/include/llvm/IR/PassManager.h::AnalysisManager::invalidate`.
#[test]
fn failed_edit_recomputes_before_the_next_read() -> IrResult<()> {
    fn count_reachable(
        function: FunctionView<'_, DynBrand>,
        dom: Dominators<'_, DynBrand>,
    ) -> usize {
        function
            .basic_blocks()
            .expect("coherent function body")
            .filter(|block| dom.result().is_reachable_from_entry(*block))
            .count()
    }

    fn iterate(phases: &mut FunctionPhases<'_, '_, '_, DynBrand>) -> IrResult<()> {
        assert_eq!(phases.read(count_reachable)?, 1);
        let failed = phases.edit(|editor| {
            split(editor)?;
            Err::<(), _>(IrError::ForeignValueId)
        });
        assert!(matches!(failed, Err(IrError::ForeignValueId)));
        assert_eq!(phases.read(count_reachable)?, 2);
        phases.edit(split)?;
        assert_eq!(phases.read(count_reachable)?, 3);
        Ok(())
    }

    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    let count = count_analyses(&mut analyses);
    let out = run_function_pass(iterative_function(iterate), module, function, &mut analyses)?;
    assert_eq!(
        count.get(),
        2,
        "failed edit evicts, successful split repairs"
    );
    out.verify()?;
    Ok(())
}

/// llvmkit-specific verification generation check anchored at
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::getCachedResult`.
#[test]
fn direct_manager_cache_expires_when_module_is_reverified() -> IrResult<()> {
    let (module, function) = fixture();
    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DominatorTreeAnalysis);
    let view = FunctionView::from(module.resolve(function)?);
    fam.result::<DominatorTreeAnalysis, _>(module.analysis_read(), view)?;
    assert!(
        fam.cached_result::<DominatorTreeAnalysis, _>(module.analysis_read(), view)
            .is_some()
    );
    let module = module.unverify().verify()?;
    let view = FunctionView::from(module.resolve(function)?);
    assert!(
        fam.cached_result::<DominatorTreeAnalysis, _>(module.analysis_read(), view)
            .is_none()
    );
    fam.result::<DominatorTreeAnalysis, _>(module.analysis_read(), view)?;
    Ok(())
}

struct InstructionCount;
struct Count(usize);

impl<'ctx> ModuleAnalysisResult<'ctx, DynBrand> for Count {}

impl<'ctx> ModuleAnalysis<'ctx, DynBrand> for InstructionCount {
    type Result = Count;

    fn run<'read>(
        &self,
        module: ModuleView<'read, DynBrand>,
        _: ModuleAnalysisQueries<'_, 'ctx, DynBrand>,
    ) -> IrResult<Count>
    where
        'ctx: 'read,
    {
        Ok(Count(
            module
                .functions()?
                .flat_map(|f| f.basic_blocks().expect("coherent function body"))
                .map(|block| block.instruction_count())
                .sum::<IrResult<_>>()?,
        ))
    }
}

type ModuleCount<'read> = ModuleAnalysisInput<'read, DynBrand, InstructionCount, Count>;

/// llvmkit-specific read-only cross-scope dispatch check for
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::getResult`.
#[test]
fn read_only_module_handler_can_request_selected_function_analyses() -> IrResult<()> {
    let (module, function) = fixture();
    let (_, foreign) = fixture();
    let mut analyses = Analyses::new();
    let count = count_analyses(&mut analyses);
    analyses.register_module_analysis(InstructionCount);
    let pass = inspect_module_with_functions(
        move |phases: &mut ModulePhases<'_, '_, '_, DynBrand, Inspect>| {
            let selected =
                phases.read(|module: ModuleView<'_, DynBrand>, count: ModuleCount<'_>| {
                    assert_eq!(count.result().0, 2);
                    module
                        .functions()
                        .expect("coherent function list")
                        .next()
                        .unwrap()
                        .id()
                })?;
            assert_eq!(selected, function);
            assert!(phases.read_function(selected, find_dead)??.is_some());
            assert!(matches!(
                phases.read_function(foreign, find_dead),
                Err(IrError::ForeignValueId)
            ));
            assert!(phases.read_function(selected, find_dead)??.is_some());
            Ok(())
        },
    );
    let _: Module<_, Verified> = run_module_pass(pass, module, &mut analyses)?;
    assert_eq!(count.get(), 1);
    Ok(())
}

fn inspect_count(
    module: ModuleView<'_, DynBrand>,
    count: ModuleCount<'_>,
    duplicate: ModuleCount<'_>,
) {
    assert_eq!(
        module.functions().expect("coherent function list").count(),
        1
    );
    assert_eq!(count.result().0, 2);
    assert_eq!(duplicate.result().0, 2);
}

fn erase_in_module(editor: &mut ModuleEditor<'_, DynBrand>, id: ValueId<DynBrand>) -> IrResult<()> {
    let mut functions = editor.patch_functions()?;
    let mut body = functions.step()?.ok_or(IrError::ForeignValueId)?;
    let dead = find_non_terminator(body.function(), id)?;
    body.erase(&dead)
}

/// llvmkit-specific typed module analysis check for
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::getResult`.
#[test]
fn module_handlers_infer_requirements_and_apply_owned_plans() -> IrResult<()> {
    fn plan(
        module: ModuleView<'_, DynBrand>,
        count: ModuleCount<'_>,
    ) -> IrResult<Option<ValueId<DynBrand>>> {
        assert_eq!(count.result().0, 2);
        for block in module
            .functions()?
            .flat_map(|function| function.basic_blocks().expect("coherent function body"))
        {
            if let Some(inst) = block
                .instructions()?
                .find(|inst| inst.name().as_deref() == Some("dead"))
            {
                return Ok(Some(inst.to_erased().id()));
            }
        }
        Ok(None)
    }

    let (module, _) = fixture();
    let mut analyses = Analyses::new();
    assert!(matches!(
        run_module_pass(inspect_module(inspect_count), module, &mut analyses),
        Err(IrError::AnalysisNotRegistered { .. })
    ));

    let (module, _) = fixture();
    analyses.register_module_analysis(InstructionCount);
    let mut output = module_pipeline((
        inspect_module(inspect_count),
        inspect_then_rewrite(plan, erase_in_module),
    ))
    .run(module, &mut analyses)?;
    assert!(
        analyses
            .module_manager()
            .cached_result::<InstructionCount>(output.layout_token().analysis_read())
            .is_none()
    );
    assert!(!format!("{output}").contains("%dead"));
    output.verify()?;
    Ok(())
}

/// llvmkit-specific scope and freshness check for
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::invalidate`.
#[test]
fn iterative_module_reads_refresh_both_analysis_scopes_after_a_failed_edit() -> IrResult<()> {
    fn instruction(
        function: FunctionView<'_, DynBrand>,
        read: VerifiedRead<'_, DynBrand>,
    ) -> IrResult<ValueId<DynBrand>> {
        let inst = function
            .entry_block()
            .expect("coherent function body")
            .unwrap()
            .instructions()?
            .next()
            .unwrap();
        assert_eq!(
            read.memory_instruction(inst)?.effects(),
            ModRefInfo::NoModRef
        );
        Ok(inst.to_erased().id())
    }

    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(InstructionCount);
    let count = count_analyses(&mut analyses);
    let pass = iterative_module(move |phases: &mut ModulePhases<'_, '_, '_, DynBrand>| {
        let id = phases.read_function(function, instruction)??;
        phases.read_function(function, |_: Dominators<'_, DynBrand>| ())?;
        assert_eq!(phases.read(|count: ModuleCount<'_>| count.result().0)?, 2);
        let failed = phases.edit(|editor| {
            erase_in_module(editor, id)?;
            Err::<(), _>(IrError::ForeignValueId)
        });
        assert!(matches!(failed, Err(IrError::ForeignValueId)));
        assert_eq!(phases.read(|count: ModuleCount<'_>| count.result().0)?, 1);
        assert_ne!(phases.read_function(function, instruction)??, id);
        phases.read_function(function, |_: Dominators<'_, DynBrand>| ())?;
        Ok(())
    });
    run_module_pass(pass, module, &mut analyses)?.verify()?;
    assert_eq!(count.get(), 2);
    Ok(())
}

/// llvmkit-specific verification boundary check for
/// `llvm/lib/IR/Verifier.cpp::Verifier::visitFunction`.
#[test]
fn module_read_rejects_invalid_ir_after_a_rewrite() {
    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    let pass = iterative_module(move |phases: &mut ModulePhases<'_, '_, '_, DynBrand>| {
        phases.read(|_: VerifiedRead<'_, DynBrand>| ())?;
        phases.edit(|editor| {
            editor.append_basic_block(function, "missing_terminator")?;
            Ok(())
        })?;
        phases.read(|_: VerifiedRead<'_, DynBrand>| panic!("the verifier must reject the rewrite"))
    });
    assert!(matches!(
        run_module_pass(pass, module, &mut analyses),
        Err(IrError::VerifierFailure { .. })
    ));
}

/// llvmkit-specific cross-scope invalidation check for
/// `llvm/include/llvm/IR/PassManager.h::AnalysisManager::invalidate`.
#[test]
fn function_pipeline_edit_expires_module_summary() -> IrResult<()> {
    let (module, function) = fixture();
    let mut analyses = Analyses::new();
    analyses.register_module_analysis(InstructionCount);
    assert_eq!(analyses.module_result::<InstructionCount>(&module)?.0, 2);
    let module: Module<_, Verified> =
        function_pipeline((require_dominator_tree(),)).run(module, function, &mut analyses)?;
    assert!(
        analyses
            .module_manager()
            .cached_result::<InstructionCount>(module.analysis_read())
            .is_some()
    );

    let mut module = function_pipeline((inspect_then_patch(find_dead, erase_dead),)).run(
        module,
        function,
        &mut analyses,
    )?;
    assert!(
        analyses
            .module_manager()
            .cached_result::<InstructionCount>(module.layout_token().analysis_read())
            .is_none()
    );

    let module = module.verify()?;
    assert_eq!(analyses.module_result::<InstructionCount>(&module)?.0, 1);
    Ok(())
}

/// llvmkit-specific ordering check anchored at
/// `llvm/include/llvm/IR/PassInstrumentation.h::PassInstrumentation`.
#[test]
fn observers_enter_in_order_and_finish_in_reverse() -> IrResult<()> {
    let (module, function) = fixture();
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut analyses = Analyses::new();
    let callbacks = PassInstrumentationCallbacks::new();
    for label in ["a", "b"] {
        let start = Rc::clone(&events);
        callbacks.register_before_pass_callback(move |_, _| {
            start.borrow_mut().push((label, "before"));
            true
        });
        let finish = Rc::clone(&events);
        callbacks.register_after_pass_callback(move |_, _| {
            finish.borrow_mut().push((label, "after"));
        });
        let failed = Rc::clone(&events);
        callbacks.register_failed_pass_callback(move |_, _| {
            failed.borrow_mut().push((label, "error"));
        });
    }
    analyses.set_function_instrumentation(callbacks);
    let module = run_function_pass(require_dominator_tree(), module, function, &mut analyses)?;
    let failing = inspect_then_patch(find_dead, |editor, id| {
        erase_dead(editor, id)?;
        Err(IrError::ForeignValueId)
    });
    let outcome = run_function_pass(failing, module, function, &mut analyses);
    assert!(matches!(outcome, Err(IrError::ForeignValueId)));
    assert_eq!(
        *events.borrow(),
        [
            ("a", "before"),
            ("b", "before"),
            ("b", "after"),
            ("a", "after"),
            ("a", "before"),
            ("b", "before"),
            ("b", "error"),
            ("a", "error"),
        ],
    );
    Ok(())
}

/// llvmkit-specific admission check anchored at
/// `llvm/lib/IR/Verifier.cpp::Verifier::visitInstruction`.
#[test]
fn function_handler_refuses_a_foreign_function_with_the_same_brand() {
    let (module, _) = fixture();
    let (_other, foreign) = fixture();
    let mut analyses = Analyses::new();
    let result = run_function_pass(require_dominator_tree(), module, foreign, &mut analyses);
    assert!(matches!(result, Err(IrError::ForeignValueId)));
}

/// llvmkit-specific pass reporting for llvm/lib/Analysis/ConstantFolding.cpp,
/// SymbolicallyEvaluateGEP and llvm/include/llvm/IR/PassManagerImpl.h,
/// PassManager::run. Materializing a GEP constant adds a use of the global
/// even though the original instruction remains in the function.
#[test]
fn a_new_constant_user_expires_preservation_once() -> IrResult<()> {
    use llvmkit_ir::{FnPatch, InstructionKind};

    fn module() -> Module<DynBrand, Verified> {
        parse_dynamic(
            r#"
            target datalayout = "e-p:64:64:64"
            @g = global i32 42
            define ptr @f() {
            entry:
              %p = getelementptr i32, ptr @g, i64 1
              ret ptr %p
            }
        "#,
        )
        .unwrap()
        .verify()
        .unwrap()
    }

    fn fold(patch: &mut FnPatch<'_, '_, '_, DynBrand, ()>, prior: usize) -> IrResult<()> {
        let gep = patch
            .function()
            .entry_block()
            .expect("coherent function body")
            .unwrap()
            .instructions()?
            .next()
            .unwrap();
        let Some(InstructionKind::Gep(address)) = gep.kind() else {
            panic!("expected a GEP");
        };
        let global = address.pointer().as_erased();
        assert_eq!(global.num_uses()?, prior);
        let layout = patch.module().data_layout();
        patch
            .constant_fold_instruction(&gep, &layout, None)?
            .expect("global GEP folds");
        assert_eq!(global.num_uses()?, 2);
        Ok(())
    }

    let reports = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&reports);
    let callbacks = PassInstrumentationCallbacks::new();
    callbacks.register_after_pass_callback(move |_, pa| {
        record.borrow_mut().push(pa.are_all_preserved());
    });
    let mut analyses = Analyses::new();
    analyses.set_function_instrumentation(callbacks.clone());
    analyses.set_module_instrumentation(callbacks);
    let input = module();
    let function = input
        .as_view()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap()
        .id();
    let patch =
        |prior: usize| inspect_then_patch(move |_: FunctionView<'_, DynBrand>| Some(prior), fold);
    function_pipeline((patch(1), patch(2)))
        .run(input, function, &mut analyses)?
        .verify()?;
    assert_eq!(&*reports.borrow(), &[false, true]);

    reports.borrow_mut().clear();
    let rewrite = inspect_then_rewrite(
        |_: ModuleView<'_, DynBrand>| Some(()),
        |editor, ()| {
            let mut cursor = editor.patch_functions()?;
            let mut patch = cursor.step()?.expect("definition");
            fold(&mut patch, 1)?;
            assert!(patch.is_dirty());
            fold(&mut patch, 2)?;
            assert!(patch.is_dirty());
            Ok(())
        },
    );
    run_module_pass(rewrite, module(), &mut analyses)?.verify()?;
    assert_eq!(&*reports.borrow(), &[false]);
    Ok(())
}
