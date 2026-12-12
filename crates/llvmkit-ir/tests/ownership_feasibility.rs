use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::ir_builder::IntoPositionedIntValue;
use llvmkit_ir::{
    Analyses, BinaryOpcode, BuilderError, Dominators, Dyn, DynBrand, FnCx, FnReport,
    FunctionAnalysis, FunctionAnalysisManager, FunctionAnalysisResult, FunctionPass, FunctionView,
    InFunction, InstructionView, IntValue, IntValueId, IrBuilder, IrBuilderFolder, IrError,
    IrResult, Linkage, MemorySsaRead, Module, ModuleBrand, ModuleEditor, ModuleView, OverflowFlags,
    PatchBody, Positioning, RecoveredModule, ReturnMarker, Value, inspect_function,
    inspect_then_rewrite, run_function_pass, run_function_pass_recover, run_module_pass_recover,
};
use std::cell::Cell;

struct RejectSecond<'a>(&'a Cell<u32>);

impl<'context> IrBuilderFolder<'context, DynBrand> for RejectSecond<'_> {
    fn fold_no_wrap_bin_op_dyn(
        &self,
        _: BinaryOpcode,
        _: Value<'context, DynBrand>,
        _: Value<'context, DynBrand>,
        _: OverflowFlags,
    ) -> IrResult<Option<Value<'context, DynBrand>>> {
        let count = self.0.get() + 1;
        self.0.set(count);
        if count == 2 {
            return Err(IrError::ForeignValueId);
        }
        Ok(None)
    }
}

struct ConfiguredValue(u32);

struct ConfiguredValueResult(u32);

/// llvmkit-specific receiver admission lock for `GlobalValue::setDSOLocal`.
#[test]
fn function_dso_local_is_edited_through_its_owner() -> IrResult<()> {
    let mut module = Module::dynamic("function-owner");
    let mut other = Module::dynamic("other");
    let id = module.add_function_dyn(
        "declaration",
        module.function_type_no_parameters(module.i32_type())?,
        Linkage::External,
    )?;
    assert!(matches!(
        other.set_function_dso_local(id, true),
        Err(IrError::ForeignValueId)
    ));
    assert!(!module.view(id).is_dso_local());
    module.set_function_dso_local(id, true)?;
    assert!(module.view(id).is_dso_local());
    Ok(())
}

impl<'context> FunctionAnalysisResult<'context, DynBrand> for ConfiguredValueResult {}

impl<'context> FunctionAnalysis<'context, DynBrand> for ConfiguredValue {
    type Result = ConfiguredValueResult;

    fn run<'read>(
        &self,
        function: FunctionView<'read, DynBrand>,
        _: &mut FunctionAnalysisManager<'context, DynBrand>,
    ) -> IrResult<ConfiguredValueResult>
    where
        'context: 'read,
    {
        Ok(ConfiguredValueResult(
            self.0 + u32::from(function.module().view(function.id()).is_dso_local()),
        ))
    }
}

/// llvmkit-specific configuration isolation lock. The closest upstream
/// analysis lookup reference is `llvm/unittests/IR/PassManagerTest.cpp`.
#[test]
fn provider_replacement_expires_only_its_bundle() -> IrResult<()> {
    let module = Module::dynamic("providers");
    let function = module.add_function_dyn(
        "declaration",
        module.function_type_no_parameters(module.i32_type())?,
        Linkage::External,
    )?;
    let module = module.verify()?;
    let mut first = Analyses::new();
    let mut second = Analyses::new();
    first.register_function_analysis(ConfiguredValue(1));
    second.register_function_analysis(ConfiguredValue(2));
    let function_id = function;
    let function = module.view(function_id);
    assert_eq!(
        first
            .function_manager_mut()
            .result::<ConfiguredValue, _>(function)?
            .0,
        1
    );
    assert_eq!(
        second
            .function_manager_mut()
            .result::<ConfiguredValue, _>(function)?
            .0,
        2
    );
    first.register_function_analysis(ConfiguredValue(3));
    assert!(
        first
            .function_manager()
            .cached_result::<ConfiguredValue, _>(function)
            .is_none()
    );
    assert_eq!(
        second
            .function_manager()
            .cached_result::<ConfiguredValue, _>(function)
            .map(|result| result.0),
        Some(2)
    );
    assert_eq!(
        first
            .function_manager_mut()
            .result::<ConfiguredValue, _>(function)?
            .0,
        3
    );
    let mut module = module.unverify();
    module.set_function_dso_local(function_id, true)?;
    let function = module.view(function_id);
    assert!(
        second
            .function_manager()
            .cached_result::<ConfiguredValue, _>(function)
            .is_none()
    );
    assert_eq!(
        first
            .function_manager_mut()
            .result::<ConfiguredValue, _>(function)?
            .0,
        4
    );
    Ok(())
}

/// llvmkit-specific D4 and D10 lock. The generative position and custom
/// folder rejection have no upstream equivalent. The closest lowering
/// reference is `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::CreateAdd`.
#[test]
fn scoped_emission_publishes_values_before_the_next_operation() -> IrResult<()> {
    let mut module = Module::dynamic("immediate");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let signature = ir.function_type(integer, [integer.as_type()])?;
    let function = ir.add_function_dyn("f", signature, Linkage::External)?;
    let input = IntValue::<i32, _>::try_from(ir.view(function).param(0)?.as_erased())?.id();
    let entry = ir.view(function).append_basic_block(ir, "entry");
    let calls = Cell::new(0);
    let mut builder = IrBuilder::<_, _, _, Dyn>::with_folder(&mut layout, RejectSecond(&calls))
        .try_position_at_end(entry)?;
    let (sum, equal): (IntValueId<i32, _>, IntValueId<bool, _>) =
        builder.with_position(|position| {
            let input = position.admit(input)?;
            let sum = position.int_add(input, 1i32, "sum")?;
            assert_eq!(calls.get(), 1);
            assert_eq!(position.view(sum.id()).name().as_deref(), Some("sum"));
            assert!(matches!(
                position.int_add(input, sum, "rejected"),
                Err(IrError::ForeignValueId)
            ));
            let equal = position.icmp_eq(sum, input, "equal")?;
            assert!(matches!(
                position.icmp_eq(sum, input, "has\0nul"),
                Err(IrError::InvalidValueName { .. })
            ));
            Ok((sum.id(), equal.id()))
        })?;
    assert_eq!(builder.view(equal).name().as_deref(), Some("equal"));
    builder.ret(sum)?;
    let sum_users: Vec<_> = ir
        .view(sum)
        .as_erased()
        .users()
        .map(|instruction| instruction.opcode())
        .collect();
    assert_eq!(sum_users, [Opcode::Ret, Opcode::Icmp]);
    assert_eq!(ir.view(input).as_erased().num_uses(), 2);
    assert_eq!(ir.view(equal).as_erased().num_uses(), 0);

    fn inspect<'module, 'function>(
        dominators: Dominators<'_, DynBrand, InFunction<'module, 'function>>,
        memory: MemorySsaRead<'_, DynBrand, InFunction<'module, 'function>>,
    ) -> IrResult<()> {
        let entry = dominators.reachable_blocks().next().expect("definition");
        assert!(memory.accesses(entry).is_some());
        memory.verify()
    }
    let module = run_function_pass(
        inspect_function(inspect),
        module.verify()?,
        function,
        &mut Analyses::new(),
    )?;
    let printed = format!("{module}");
    assert!(printed.contains("%sum = add i32 %0, 1"));
    assert!(printed.contains("%equal = icmp eq i32 %sum, %0"));
    assert!(!printed.contains("rejected"));
    Ok(())
}

fn emit_comparison<'context, B, F, S, R, Operand>(
    builder: &IrBuilder<'_, 'context, B, F, S, R>,
    value: Operand,
) -> IrResult<S::Output<IntValueId<bool, B>>>
where
    B: ModuleBrand,
    F: IrBuilderFolder<'context, B>,
    S: Positioning,
    R: ReturnMarker,
    Operand: IntoPositionedIntValue<'context, i32, B, S>,
{
    builder.icmp_eq(value, 0i32, "zero")
}

struct Substitute<'context>(Value<'context, DynBrand>);

impl<'context> IrBuilderFolder<'context, DynBrand> for Substitute<'context> {
    fn fold_no_wrap_bin_op_dyn(
        &self,
        _: BinaryOpcode,
        _: Value<'context, DynBrand>,
        _: Value<'context, DynBrand>,
        _: OverflowFlags,
    ) -> IrResult<Option<Value<'context, DynBrand>>> {
        Ok(Some(self.0))
    }
}

/// llvmkit-specific admission lock. The closest LLVM reference is
/// `llvm/lib/IR/Verifier.cpp::Verifier::verifyDominatesUse`.
#[test]
fn scoped_admission_checks_where_a_custom_fold_result_is_defined() -> IrResult<()> {
    let mut module = Module::dynamic("custom");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let function = ir.view(function);
    let (input,) = function.params();
    let entry = function.as_function().append_basic_block(ir, "entry");
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let anchor = builder.int_add(input, 1i32, "anchor")?;
    let late = builder.int_add(anchor, 1i32, "late")?;
    builder.ret(late)?;

    let before = InstructionView::try_from(ir.view(anchor).as_erased())?
        .placed()
        .expect("anchor is linked");
    let mut builder =
        IrBuilder::<_, _, _, Dyn>::with_folder(&mut layout, Substitute(ir.view(late).as_erased()))
            .position_before(before)?;
    builder.with_position(|position| {
        assert!(matches!(
            position.admit(anchor),
            Err(IrError::Builder(BuilderError::OperandUnavailable))
        ));
        let input = position.admit(input.id())?;
        assert!(matches!(
            position.int_add(input, input, "refused"),
            Err(IrError::Builder(BuilderError::OperandUnavailable))
        ));
        Ok(())
    })?;
    assert!(!format!("{}", module.verify()?).contains("refused"));
    Ok(())
}

/// llvmkit-specific insertion proof test with LLVM semantics from
/// `llvm/lib/IR/Verifier.cpp::Verifier::verifyMustTailCall`.
#[test]
fn scoped_emission_preserves_a_musttail_suffix() -> IrResult<()> {
    let mut module = Module::dynamic("musttail");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let callee = ir.add_typed_function::<i32, (), _>("callee", Linkage::External)?;
    let caller = ir.add_typed_function::<i32, (), _>("caller", Linkage::External)?;
    let entry = ir
        .view(caller)
        .as_function()
        .append_basic_block(ir, "entry");
    let mut builder = IrBuilder::at_end(&mut layout, entry)?;
    let result = builder.with_position(|position| {
        let call = position
            .typed_call_builder(callee, ())
            .must_tail()
            .build()?;
        let result = position.view(call).result().id();
        let operand = position.admit(result)?;
        assert!(matches!(
            position.int_add(operand, 1i32, "refused"),
            Err(IrError::Builder(BuilderError::IllegalInsertionPosition))
        ));
        Ok(result)
    })?;
    assert!(matches!(
        builder.with_position(|_| Ok(())),
        Err(IrError::Builder(BuilderError::IllegalInsertionPosition))
    ));
    builder.ret(result)?;
    let ir = format!("{}", module.verify()?);
    assert!(ir.contains("musttail call i32 @callee()"));
    assert!(!ir.contains("refused"));
    Ok(())
}

/// llvmkit-specific D4 and D10 lock. The closest upstream hook and ordering
/// reference is `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::CreateICmp`.
#[test]
fn scoped_pass_builds_before_an_anchor_and_recovers_completed_edits() -> IrResult<()> {
    struct Instrument {
        function_calls: u32,
        input: IntValueId<i32, DynBrand>,
    }

    impl FunctionPass<DynBrand> for Instrument {
        type Access = PatchBody;
        type Requires = ();
        const NAME: &'static str = "instrument";

        fn run<'edit, 'context>(
            &mut self,
            context: FnCx<'edit, '_, 'context, DynBrand, PatchBody, ()>,
        ) -> IrResult<FnReport<DynBrand>>
        where
            'context: 'edit,
            Self: 'context,
        {
            self.function_calls += 1;
            let mut editor = context.mutate();
            let entry = editor.function().entry_block().expect("definition");
            let anchor = entry.placed_instructions().last().expect("terminator");
            let mut builder = editor.builder_before(anchor)?;
            builder.with_position(|position| {
                let input = position.admit(self.input)?;
                let folded = position.int_add(1i32, 2i32, "sum")?;
                assert!(position.view(folded.id()).name().is_none());
                let sum = position.int_add(input, 1i32, "sum")?;
                let _ = emit_comparison(position, sum)?;
                // Refuse the requested instrumentation after keeping its earlier steps.
                Err::<(), _>(BuilderError::OperandUnavailable.into())
            })?;
            Ok(editor.done())
        }
    }

    let mut module = Module::dynamic("recover");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = ir.add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let function_view = ir.view(function);
    let (input,) = function_view.params();
    let entry = function_view.as_function().append_basic_block(ir, "entry");
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let baseline_flag = emit_comparison(&builder, input.id())?;
    assert_eq!(builder.view(baseline_flag).name().as_deref(), Some("zero"));
    builder.ret(input)?;
    let id = input.id();

    let foreign = Module::dynamic("foreign");
    let wrong = foreign.add_function_dyn(
        "declaration",
        foreign.function_type_no_parameters(foreign.i32_type())?,
        Linkage::External,
    )?;
    let module_id = module.id();
    let mut analyses = Analyses::new();
    let refused = run_function_pass_recover(
        Instrument {
            function_calls: 0,
            input: id,
        },
        module.verify()?,
        wrong,
        &mut analyses,
    )
    .expect_err("foreign function");
    let RecoveredModule::Unchanged(module) = refused.module else {
        panic!("foreign admission must return a verified module");
    };
    assert_eq!(module.id(), module_id);
    let failure = run_function_pass_recover(
        Instrument {
            function_calls: 0,
            input: id,
        },
        module,
        function.as_function(),
        &mut analyses,
    )
    .expect_err("the instrumentation rejects after emission");
    let RecoveredModule::Modified(module) = failure.module else {
        panic!("the driver must return the actual edited module");
    };
    let printed = format!("{}", module.verify()?);
    assert!(printed.contains("%sum = add i32 %0, 1"));
    assert!(printed.contains("%zero1 = icmp eq i32 %sum, 0"));
    assert!(printed.contains("ret i32 %0"));
    Ok(())
}

/// llvmkit-specific driver recovery lock. LLVM's in-place module pass
/// interface does not move verified ownership or return a failed owner.
/// The closest upstream driver coverage is `llvm/unittests/IR/PassManagerTest.cpp`.
#[test]
fn module_pass_failure_returns_the_actual_changed_module() -> IrResult<()> {
    fn select(_: ModuleView<'_, DynBrand>) -> Option<&'static str> {
        Some("marker")
    }

    fn edit(editor: &mut ModuleEditor<'_, DynBrand>, name: &str) -> IrResult<()> {
        editor.module_mut().add_global(name, 0i32)?;
        Err(BuilderError::OperandUnavailable.into())
    }

    let module = Module::dynamic("module-recovery").verify()?;
    let original_id = module.id();
    let failure = run_module_pass_recover(
        inspect_then_rewrite(select, edit),
        module,
        &mut Analyses::new(),
    )
    .expect_err("the editor returns a failure after adding the marker");
    let RecoveredModule::Modified(module) = failure.module else {
        panic!("the driver must return the actual edited module");
    };
    assert_eq!(module.id(), original_id);
    assert!(matches!(
        *failure.cause,
        IrError::Builder(BuilderError::OperandUnavailable)
    ));
    assert!(
        module
            .verify()?
            .to_string()
            .contains("@marker = global i32 0")
    );
    Ok(())
}
