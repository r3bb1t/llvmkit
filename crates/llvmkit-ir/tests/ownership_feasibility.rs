use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::ir_builder::IntoPositionedIntValue;
use llvmkit_ir::{
    AddFlags, Analyses, AttrIndex, AttrKind, Attribute, AttributeStorage, Available, BinaryOpcode,
    BuilderError, CallingConv, Dominators, Dyn, DynBrand, FloatValue, FloatValueId, FnCx, FnReport,
    FunctionAnalysis, FunctionAnalysisManager, FunctionAnalysisQueries, FunctionAnalysisResult,
    FunctionPass, FunctionView, InFunction, InstructionView, IntValue, IntValueId, IrBuilder,
    IrBuilderFolder, IrError, IrResult, Linkage, MemorySsaRead, MetadataAttachmentKind, ModCx,
    ModReport, Module, ModuleAnalysis, ModuleAnalysisManager, ModuleAnalysisQueries,
    ModuleAnalysisResult, ModuleBrand, ModuleEditor, ModulePass, ModuleView, OverflowFlags,
    PatchBody, PointerValue, PointerValueId, Positioning, PrefetchableAnalysis, RecoveredModule,
    ReturnMarker, RewriteModule, Space, Value, inspect_function, inspect_then_rewrite,
    run_function_pass, run_function_pass_recover, run_module_pass_recover,
};
use std::cell::Cell;

struct RejectSecond<'a>(&'a Cell<u32>);

impl<'context> IrBuilderFolder<'context, DynBrand> for RejectSecond<'_> {
    fn fold_no_wrap_bin_op_dyn(
        &self,
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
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
    let mut module_owner = Module::dynamic("function-owner")?;
    let mut module_layout = module_owner.layout_token();
    let module = module_layout.module();
    let mut other = Module::dynamic("other")?;
    let id = module_layout.globals().add_function_dyn(
        "declaration",
        module.function_type_no_parameters(module.i32_type())?,
        Linkage::External,
    )?;
    assert!(matches!(
        other.set_function_dso_local(id, true),
        Err(IrError::ForeignValueId)
    ));
    assert!(!module.resolve(id)?.is_dso_local());
    module_owner.set_function_dso_local(id, true)?;
    assert!(module_owner.resolve(id)?.is_dso_local());
    Ok(())
}

/// llvmkit-specific admission and invalidation for Function::setCallingConv
/// and Value::setMetadata. A foreign function and a foreign attachment are
/// both refused before publication, even when their arena slots coincide.
#[test]
fn function_properties_publish_only_after_admission() -> IrResult<()> {
    let mut module = Module::dynamic("function-properties")?;
    let mut other = Module::dynamic("other")?;
    let mut key = module.layout_token();
    let mut foreign = other.layout_token();
    let ir = key.module();
    let id = key.globals().add_function_dyn(
        "declaration",
        ir.function_type(ir.i32_type(), [ir.ptr_type_in::<0>().as_type()])?,
        Linkage::External,
    )?;
    let other_ir = foreign.module();
    let foreign_id = foreign.globals().add_function_dyn(
        "declaration",
        other_ir.function_type(other_ir.i32_type(), [other_ir.ptr_type_in::<0>().as_type()])?,
        Linkage::External,
    )?;
    let kind = MetadataAttachmentKind::Custom("owner".into());
    let local = key.metadata_tuple([])?;
    let node = foreign.metadata_tuple([])?;
    let mut manager = FunctionAnalysisManager::new();
    manager.register_pass(ConfiguredValue(0));
    manager.result::<ConfiguredValue, _>(key.analysis_read(), id)?;
    assert!(matches!(
        foreign.globals().edit_function(id),
        Err(IrError::ForeignValueId)
    ));
    let mut edit = key.globals().edit_function(id)?;
    assert!(matches!(
        edit.set_metadata(kind.clone(), node),
        Err(IrError::ForeignMetadataId)
    ));
    assert!(matches!(
        edit.add_attribute(
            AttrIndex::Param(0),
            Attribute::type_attr(AttrKind::ByVal, other_ir.i32_type().as_type()).expect("byval"),
        ),
        Err(IrError::ForeignType)
    ));
    assert_eq!(other_ir.resolve(foreign_id)?.metadata()?.get(&kind), None);
    let function = ir.resolve(id)?;
    assert_eq!(function.metadata()?.get(&kind), None);
    edit.set_calling_conv(function.calling_conv())?;
    assert!(
        manager
            .cached_result::<ConfiguredValue, _>(key.analysis_read(), id)
            .is_some()
    );
    key.globals()
        .edit_function(id)?
        .set_calling_conv(CallingConv::FAST)?;
    assert_eq!(function.calling_conv(), CallingConv::FAST);
    assert!(
        manager
            .cached_result::<ConfiguredValue, _>(key.analysis_read(), id)
            .is_none()
    );
    key.globals()
        .edit_function(id)?
        .set_metadata(kind.clone(), local)?;
    assert_eq!(function.metadata()?.get(&kind), Some(local));
    Ok(())
}

/// llvmkit-specific reverse-use accounting for Function::setHungoffOperand.
/// Each function field contributes its own edge, even to a shared constant.
#[test]
fn function_operand_edits_keep_each_reverse_use() -> IrResult<()> {
    let mut module = Module::dynamic("function-operands")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let id = key.globals().add_function_dyn(
        "declaration",
        ir.function_type_no_parameters(ir.i32_type())?,
        Linkage::External,
    )?;
    let first = ir.i32_type().const_int(1i32);
    let next = ir.i32_type().const_int(2i32);
    let mut edit = key.globals().edit_function(id)?;
    edit.set_prefix_data(first)?;
    edit.set_prologue_data(first)?;
    assert_eq!(first.as_erased().num_uses()?, 2);
    edit.set_prefix_data(next)?;
    assert!(first.as_erased().has_one_use()?);
    assert!(next.as_erased().has_one_use()?);
    edit.clear_prefix_data()?;
    edit.clear_prologue_data()?;
    assert!(!first.as_erased().has_uses()?);
    assert!(!next.as_erased().has_uses()?);
    Ok(())
}

/// llvmkit-specific preflight for the group merge in
/// LLParser::validateEndOfModule. A malformed later alignment leaves
/// earlier function attributes and pending group references intact.
#[test]
fn resolving_attribute_groups_preflights_every_alignment() -> IrResult<()> {
    let mut module = Module::dynamic("groups")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.function_type_no_parameters(ir.i32_type())?;
    let alignment = |bytes| {
        let mut group = AttributeStorage::new();
        group.add(
            AttrIndex::Function,
            Attribute::<DynBrand>::Int(AttrKind::Alignment, bytes),
        );
        group
    };
    key.set_attribute_group(0, alignment(8))?;
    key.set_attribute_group(1, alignment(3))?;
    let first = key
        .globals()
        .add_function_dyn("first", ty, Linkage::External)?;
    let second = key
        .globals()
        .add_function_dyn("second", ty, Linkage::External)?;
    key.globals()
        .edit_function(first)?
        .add_function_attr_group(0)?;
    key.globals()
        .edit_function(second)?
        .add_function_attr_group(1)?;
    let before = ir.to_string();
    assert!(matches!(
        key.resolve_attribute_groups(),
        Err(IrError::InvalidOperation { .. })
    ));
    assert_eq!(ir.to_string(), before);
    key.set_attribute_group(1, alignment(16))?;
    key.resolve_attribute_groups()?;
    assert_eq!(
        ir.resolve(first)?
            .align()
            .align()
            .map(llvmkit_ir::Align::value),
        Some(8)
    );
    assert_eq!(
        ir.resolve(second)?
            .align()
            .align()
            .map(llvmkit_ir::Align::value),
        Some(16)
    );
    Ok(())
}

impl<'context> FunctionAnalysisResult<'context, DynBrand> for ConfiguredValueResult {}

impl<'context> FunctionAnalysis<'context, DynBrand> for ConfiguredValue {
    type Result = ConfiguredValueResult;

    fn run<'read>(
        &self,
        function: FunctionView<'read, DynBrand>,
        _: FunctionAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<ConfiguredValueResult>
    where
        'context: 'read,
    {
        Ok(ConfiguredValueResult(
            self.0 + u32::from(function.module().resolve(function.id())?.is_dso_local()),
        ))
    }
}

/// llvmkit-specific configuration isolation lock. The closest upstream
/// analysis lookup reference is `llvm/unittests/IR/PassManagerTest.cpp`.
#[test]
fn provider_replacement_expires_only_its_bundle() -> IrResult<()> {
    let mut module_owner = Module::dynamic("providers")?;
    let mut module_layout = module_owner.layout_token();
    let module = module_layout.module();
    let function = module_layout.globals().add_function_dyn(
        "declaration",
        module.function_type_no_parameters(module.i32_type())?,
        Linkage::External,
    )?;
    let module = module_owner.verify()?;
    let mut first = Analyses::new();
    let mut second = Analyses::new();
    first.register_function_analysis(ConfiguredValue(1));
    second.register_function_analysis(ConfiguredValue(2));
    let function_id = function;
    let function = module.resolve(function_id)?;
    assert_eq!(
        first
            .function_result::<ConfiguredValue, _>(module.analysis_read(), function)?
            .0,
        1
    );
    assert_eq!(
        second
            .function_result::<ConfiguredValue, _>(module.analysis_read(), function)?
            .0,
        2
    );
    first.register_function_analysis(ConfiguredValue(3));
    assert!(
        first
            .function_manager()
            .cached_result::<ConfiguredValue, _>(module.analysis_read(), function)
            .is_none()
    );
    assert_eq!(
        second
            .function_manager()
            .cached_result::<ConfiguredValue, _>(module.analysis_read(), function)
            .map(|result| result.0),
        Some(2)
    );
    assert_eq!(
        first
            .function_result::<ConfiguredValue, _>(module.analysis_read(), function)?
            .0,
        3
    );
    let mut module = module.unverify();
    module.set_function_dso_local(function_id, true)?;
    let layout = module.layout_token();
    assert!(
        second
            .function_manager()
            .cached_result::<ConfiguredValue, _>(layout.analysis_read(), function_id)
            .is_none()
    );
    assert_eq!(
        first
            .function_result::<ConfiguredValue, _>(layout.analysis_read(), function_id)?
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
    let mut module = Module::dynamic("immediate")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let signature = ir.function_type(integer, [integer.as_type()])?;
    let function = layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let input = IntValue::<i32, _>::try_from(ir.resolve(function)?.param(0)?.as_erased())?.id();
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let calls = Cell::new(0);
    let mut builder = IrBuilder::<_, _, _, Dyn>::with_folder(&mut layout, RejectSecond(&calls))
        .try_position_at_end(entry)?;
    let (sum, equal): (IntValueId<i32, _>, IntValueId<bool, _>) =
        builder.with_position(|position| {
            let input = position.available_value(input)?;
            let sum = position.int_add_with_flags(input, 1i32, AddFlags::new(), "sum")?;
            assert_eq!(calls.get(), 1);
            assert_eq!(
                position
                    .resolve(sum.id())
                    .expect("live ID")
                    .name()
                    .as_deref(),
                Some("sum")
            );
            assert!(matches!(
                position.int_add_with_flags(input, sum, AddFlags::new(), "rejected"),
                Err(IrError::ForeignValueId)
            ));
            let equal = position.icmp_eq(sum, input, "equal")?;
            assert!(matches!(
                position.icmp_eq(sum, input, "has\0nul"),
                Err(IrError::InvalidValueName { .. })
            ));
            Ok((sum.id(), equal.id()))
        })?;
    assert_eq!(builder.resolve(equal)?.name().as_deref(), Some("equal"));
    builder.ret(sum)?;
    let sum_users: Vec<_> = ir
        .resolve(sum)?
        .as_erased()
        .users()?
        .map(|instruction| instruction.opcode())
        .collect();
    assert_eq!(sum_users, [Opcode::Ret, Opcode::Icmp]);
    assert_eq!(ir.resolve(input)?.as_erased().num_uses()?, 2);
    assert_eq!(ir.resolve(equal)?.as_erased().num_uses()?, 0);

    fn inspect<'module, 'function>(
        dominators: Dominators<'_, DynBrand, InFunction<'module, 'function>>,
        memory: MemorySsaRead<'_, DynBrand, InFunction<'module, 'function>>,
    ) -> IrResult<()> {
        let entry = dominators.reachable_blocks().next().expect("definition");
        let views: llvmkit_ir::BlockInstructionViews<'_, DynBrand> = entry.instructions();
        assert_eq!(views.len(), entry.instruction_count());
        assert_eq!(entry.placed_instructions().len(), views.len());
        assert!(!entry.is_empty());
        assert!(entry.first_insertion_anchor().is_some());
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
        _: llvmkit_ir::FoldWriter<'_, DynBrand>,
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
    let mut module = Module::dynamic("custom")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let function = ir.resolve(function)?;
    let (input,) = function.params();
    let entry = function
        .as_function()
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let anchor = builder.int_add(input, 1i32, "anchor")?;
    let late = builder.int_add(anchor, 1i32, "late")?;
    builder.ret(late)?;

    let before = InstructionView::try_from(ir.resolve(anchor)?.as_erased())?
        .placed()
        .expect("anchor is linked");
    let mut builder = IrBuilder::<_, _, _, Dyn>::with_folder(
        &mut layout,
        Substitute(ir.resolve(late)?.as_erased()),
    )
    .position_before(before)?;
    assert!(matches!(
        builder.int_add(input, input, "refused"),
        Err(IrError::Builder(BuilderError::OperandUnavailable))
    ));
    builder.with_position(|position| {
        assert!(matches!(
            position.available_value(anchor),
            Err(IrError::Builder(BuilderError::OperandUnavailable))
        ));
        let input = position.available_value(input.id())?;
        assert!(matches!(
            position.int_add_with_flags(input, input, AddFlags::new(), "refused"),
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
    let mut module = Module::dynamic("musttail")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let callee = layout
        .globals()
        .add_typed_function::<i32, (), _>("callee", Linkage::External)?;
    let caller = layout
        .globals()
        .add_typed_function::<i32, (), _>("caller", Linkage::External)?;
    let entry = ir
        .resolve(caller)?
        .as_function()
        .append_basic_block(&mut layout, "entry")?;
    let mut builder = IrBuilder::at_end(&mut layout, entry)?;
    let call = builder.typed_call_builder(callee, ()).must_tail().build()?;
    let result = builder.resolve(call)?.result().id();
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
            let entry = editor
                .function()
                .entry_block()
                .expect("coherent function body")
                .expect("definition");
            let anchor = entry.placed_instructions()?.last().expect("terminator");
            let mut builder = editor.builder_before(anchor)?;
            builder.with_position(|position| {
                let input = position.available_value(self.input)?;
                let folded = position.int_add_with_flags(1i32, 2i32, AddFlags::new(), "sum")?;
                assert!(
                    position
                        .resolve(folded.id())
                        .expect("live ID")
                        .name()
                        .is_none()
                );
                let sum = position.int_add_with_flags(input, 1i32, AddFlags::new(), "sum")?;
                let _ = emit_comparison(position, sum)?;
                // Refuse the requested instrumentation after keeping its earlier steps.
                Err::<(), _>(BuilderError::OperandUnavailable.into())
            })?;
            Ok(editor.done())
        }
    }

    let mut module = Module::dynamic("recover").expect("create test module");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let function_view = ir.resolve(function)?;
    let (input,) = function_view.params();
    let entry = function_view
        .as_function()
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let baseline_flag = emit_comparison(&builder, input.id())?;
    assert_eq!(
        builder.resolve(baseline_flag)?.name().as_deref(),
        Some("zero")
    );
    builder.ret(input)?;
    let id = input.id();

    let mut foreign_owner = Module::dynamic("foreign").expect("create test module");
    let mut foreign_layout = foreign_owner.layout_token();
    let foreign = foreign_layout.module();
    let wrong = foreign_layout.globals().add_function_dyn(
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
    let mut independent = FunctionAnalysisManager::new();
    independent.register_pass(CountInstructions);
    let count = independent
        .result::<CountInstructions, _>(module.analysis_read(), function.as_function())?
        .0;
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
    let RecoveredModule::Modified(mut module) = failure.module else {
        panic!("the driver must return the actual edited module");
    };
    let layout = module.layout_token();
    let function = function.as_function();
    assert!(
        independent
            .cached_result::<CountInstructions, _>(layout.analysis_read(), function)
            .is_none()
    );
    assert_eq!(
        independent
            .result::<CountInstructions, _>(layout.analysis_read(), function)?
            .0,
        count + 2
    );
    let printed = format!("{}", module.verify()?);
    assert!(printed.contains("%sum = add i32 %0, 1"));
    assert!(printed.contains("%zero1 = icmp eq i32 %sum, 0"));
    assert!(printed.contains("ret i32 %0"));
    Ok(())
}

struct CountInstructions;
struct InstructionCount(usize);

impl<'context> FunctionAnalysisResult<'context, DynBrand> for InstructionCount {}
impl<'context> ModuleAnalysisResult<'context, DynBrand> for InstructionCount {}
impl<'context> PrefetchableAnalysis<'context, DynBrand> for CountInstructions {}

fn instruction_count(function: FunctionView<'_, DynBrand>) -> IrResult<usize> {
    function
        .basic_blocks()
        .expect("coherent function body")
        .map(|block| block.instruction_count())
        .sum()
}

impl<'context> FunctionAnalysis<'context, DynBrand> for CountInstructions {
    type Result = InstructionCount;

    fn run<'read>(
        &self,
        function: FunctionView<'read, DynBrand>,
        _: FunctionAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<InstructionCount>
    where
        'context: 'read,
    {
        Ok(InstructionCount(instruction_count(function)?))
    }
}

impl<'context> ModuleAnalysis<'context, DynBrand> for CountInstructions {
    type Result = InstructionCount;

    fn run<'read>(
        &self,
        module: ModuleView<'read, DynBrand>,
        _: ModuleAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<InstructionCount>
    where
        'context: 'read,
    {
        Ok(InstructionCount(
            module
                .functions()?
                .map(instruction_count)
                .sum::<IrResult<usize>>()?,
        ))
    }
}

/// llvmkit-specific cache stamp test. LLVM's corresponding cache coverage is
/// `llvm/unittests/IR/PassManagerTest.cpp`.
#[test]
fn each_checked_write_expires_independent_results() -> IrResult<()> {
    let mut module = Module::dynamic("revisions")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.resolve(function)?;
    let (param,) = view.params();
    let parameter = param.id();
    let block = view.append_basic_block(&mut layout, "entry")?;
    IrBuilder::at_end(&mut layout, block)?.ret(param)?;
    let mut function_cache = FunctionAnalysisManager::new();
    function_cache.register_pass(CountInstructions);
    let mut module_cache = ModuleAnalysisManager::new();
    module_cache.register_pass(CountInstructions);
    let verified = module.verify()?;
    assert_eq!(module_cache.result::<CountInstructions>(&verified)?.0, 1);
    let mut module = verified.unverify();
    let mut layout = module.layout_token();
    for (before, name) in [(1, "first"), (2, "second")] {
        assert_eq!(
            function_cache
                .result::<CountInstructions, _>(layout.analysis_read(), function.as_function())?
                .0,
            before
        );
        {
            let view = layout.module().resolve(function.as_function())?;
            let anchor = view
                .entry_block()
                .expect("coherent function body")
                .unwrap()
                .placed_instructions()?
                .last()
                .unwrap();
            let builder = IrBuilder::<_, _, _, Dyn>::new(&mut layout).position_before(anchor)?;
            builder.int_add(parameter, 1i32, name)?;
        }
        assert!(
            function_cache
                .cached_result::<CountInstructions, _>(
                    layout.analysis_read(),
                    function.as_function()
                )
                .is_none()
        );
        assert!(
            module_cache
                .cached_result::<CountInstructions>(layout.analysis_read())
                .is_none()
        );
        assert_eq!(
            function_cache
                .result::<CountInstructions, _>(layout.analysis_read(), function.as_function())?
                .0,
            before + 1
        );
    }
    let module = module.verify()?;
    assert_eq!(module_cache.result::<CountInstructions>(&module)?.0, 3);
    Ok(())
}

/// llvmkit-specific verification recovery lock for a missing requirement.
/// The closest LLVM driver tests are in `llvm/unittests/IR/PassManagerTest.cpp`.
#[test]
fn mutating_drivers_return_verified_owners_after_prefetch_refusal() -> IrResult<()> {
    struct MustPrefetch;

    impl FunctionPass<DynBrand> for MustPrefetch {
        type Access = PatchBody;
        type Requires = (CountInstructions,);
        const NAME: &'static str = "function-prefetch";

        fn run<'edit, 'context>(
            &mut self,
            _: FnCx<'edit, '_, 'context, DynBrand, PatchBody, Self::Requires>,
        ) -> IrResult<FnReport<DynBrand>>
        where
            'context: 'edit,
            Self: 'context,
        {
            unreachable!("the missing requirement refuses entry")
        }
    }

    // The module driver supplies defaults for its required providers.
    // Let a default provider request the missing configured dependency.
    #[derive(Default)]
    struct NeedsCount;

    impl<'context> ModuleAnalysis<'context, DynBrand> for NeedsCount {
        type Result = InstructionCount;

        fn run<'read>(
            &self,
            _: ModuleView<'read, DynBrand>,
            mut queries: ModuleAnalysisQueries<'_, 'context, DynBrand>,
        ) -> IrResult<InstructionCount>
        where
            'context: 'read,
        {
            Ok(InstructionCount(queries.result::<CountInstructions>()?.0))
        }
    }

    impl ModulePass<DynBrand> for MustPrefetch {
        type Access = RewriteModule;
        type Requires = (NeedsCount,);
        const NAME: &'static str = "module-prefetch";

        fn run<'edit, 'context>(
            &mut self,
            _: ModCx<'edit, '_, '_, 'context, DynBrand, RewriteModule, Self::Requires>,
        ) -> IrResult<ModReport>
        where
            'context: 'edit,
            Self: 'context,
        {
            unreachable!("the missing requirement refuses entry")
        }
    }

    let mut module = Module::dynamic("prefetch")?;
    let function = module
        .layout_token()
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let original = module.id();
    let mut analyses = Analyses::new();
    let error = run_function_pass_recover(
        MustPrefetch,
        module.verify()?,
        function.as_function(),
        &mut analyses,
    )
    .expect_err("missing function provider");
    assert!(matches!(
        *error.cause,
        IrError::AnalysisNotRegistered { .. }
    ));
    let RecoveredModule::Unchanged(module) = error.module else {
        panic!("prefetch refusal must preserve verification");
    };
    let error = run_module_pass_recover(MustPrefetch, module, &mut analyses)
        .expect_err("missing module provider");
    assert!(matches!(
        *error.cause,
        IrError::AnalysisNotRegistered { .. }
    ));
    let RecoveredModule::Unchanged(module) = error.module else {
        panic!("prefetch refusal must preserve verification");
    };
    assert_eq!(module.id(), original);

    // In a pipeline, a previous rewrite can invalidate the verifier witness
    // before either kind of hand-written member requests its providers.
    // Verifier::visitBasicBlock must reject this before the missing analysis.
    let malformed = || {
        inspect_then_rewrite(
            |module: ModuleView<'_, DynBrand>| {
                module
                    .functions()
                    .expect("coherent function list")
                    .next()
                    .map(FunctionView::id)
            },
            |editor, id| {
                editor.append_basic_block(id, "missing_terminator")?;
                Ok(())
            },
        )
    };
    let mut pipeline = llvmkit_ir::module_pipeline((malformed(), MustPrefetch));
    assert!(matches!(
        pipeline.run(module, &mut analyses),
        Err(IrError::VerifierFailure { .. })
    ));

    let mut module = Module::dynamic("function-member").expect("create test module");
    module
        .layout_token()
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let functions = llvmkit_ir::for_each_function(llvmkit_ir::function_pipeline((MustPrefetch,)));
    let mut pipeline = llvmkit_ir::module_pipeline((malformed(), functions));
    assert!(matches!(
        pipeline.run(module.verify()?, &mut analyses),
        Err(IrError::VerifierFailure { .. })
    ));
    Ok(())
}

/// llvmkit-specific lock for the typed availability projection. The closest
/// upstream placement rule is `llvm/lib/IR/Verifier.cpp::verifyDominatesUse`.
#[test]
fn available_values_keep_their_width_kind_and_address_space() -> IrResult<()> {
    let mut module = Module::dynamic("typed-availability")?;
    let other = Module::dynamic("foreign")?;
    let pointer = |module: &Module<DynBrand>| -> IrResult<PointerValueId<Space<5>, DynBrand>> {
        Ok(PointerValue::<Space<5>, _>::try_from(
            module.ptr_type_in::<5>().const_null().as_erased(),
        )?
        .id())
    };
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let function = ir.resolve(function)?;
    let (argument,) = function.params();
    let float = FloatValue::<f32, _>::try_from(ir.f32_type().const_float(1.0).as_erased())?.id();
    let pointer_id = pointer(ir)?;
    let foreign = pointer(&other)?;
    let block = function.append_basic_block(&mut layout, "entry")?;
    let mut builder = IrBuilder::at_end(&mut layout, block)?;
    let result = builder.with_position(|position| {
        let integer: Available<'_, IntValueId<i32, _>> = position.available_value(argument.id())?;
        let float_proof: Available<'_, FloatValueId<f32, _>> = position.available_value(float)?;
        let pointer_proof: Available<'_, PointerValueId<Space<5>, _>> =
            position.available_value(pointer_id)?;
        assert_eq!(float_proof.id(), float);
        assert_eq!(pointer_proof.id(), pointer_id);
        assert!(matches!(
            position.available_value(foreign),
            Err(IrError::ForeignValueId)
        ));
        Ok(position
            .int_add_with_flags(integer, 1i32, AddFlags::new(), "next")?
            .id())
    })?;
    builder.ret(result)?;
    module.verify()?;
    Ok(())
}

/// llvmkit-specific owner checks for LLVM's `GlobalValue::setDSOLocal`
/// and `Instruction::setMetadata` in the matching IR classes.
#[test]
fn global_writes_and_instruction_attachments_use_their_owner() -> IrResult<()> {
    let mut module = Module::dynamic("owner")?;
    let mut foreign = Module::dynamic("foreign")?;
    let global = module.layout_token().globals().add_global("target", 0i32)?;
    assert!(matches!(
        foreign.layout_token().globals().edit_global(global),
        Err(IrError::ForeignValueId)
    ));
    assert!(!module.resolve(global)?.is_dso_local());
    module
        .layout_token()
        .globals()
        .edit_global(global)?
        .set_dso_local(true)?;
    assert!(module.resolve(global)?.is_dso_local());

    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let block = ir
        .resolve(function)?
        .as_function()
        .as_dyn()
        .append_basic_block(&mut layout, "entry")?;
    let (_, instruction) = IrBuilder::at_end(&mut layout, block)?.ret_void()?;
    let target = instruction.to_erased().id();
    let kind = MetadataAttachmentKind::Custom("example".to_owned());
    let foreign_id = foreign.layout_token().metadata_tuple([])?;
    let owned_id = layout.metadata_tuple([])?;
    assert!(matches!(
        foreign.set_instruction_metadata(target, kind.clone(), foreign_id),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        layout.set_instruction_metadata(target, kind.clone(), foreign_id),
        Err(IrError::ForeignMetadataId)
    ));
    assert!(instruction.metadata()?.is_empty());
    layout.set_instruction_metadata(target, kind, owned_id)?;
    assert!(!instruction.metadata()?.is_empty());
    module.verify()?;
    Ok(())
}

struct CountAttachments;
struct AttachmentCount(usize);

impl<'context> FunctionAnalysisResult<'context, DynBrand> for AttachmentCount {}

impl<'context> FunctionAnalysis<'context, DynBrand> for CountAttachments {
    type Result = AttachmentCount;

    fn run<'read>(
        &self,
        function: FunctionView<'read, DynBrand>,
        _: FunctionAnalysisQueries<'_, 'context, DynBrand>,
    ) -> IrResult<AttachmentCount>
    where
        'context: 'read,
    {
        let mut count = 0;
        for block in function.basic_blocks().expect("coherent function body") {
            for instruction in block.instructions()? {
                count += instruction.metadata()?.iter().len();
            }
        }
        Ok(AttachmentCount(count))
    }
}

/// llvmkit-specific live acquisition and historical snapshot boundary.
/// The closest LLVM APIs are `AnalysisManager::getResult` in
/// `llvm/include/llvm/IR/PassManager.h` and `Instruction::setMetadata` in
/// `llvm/lib/IR/Metadata.cpp`.
#[test]
fn metadata_edit_expires_live_acquisitions_after_an_owned_snapshot() -> IrResult<()> {
    let mut module = Module::dynamic("attachment-revision")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let (_, instruction) = IrBuilder::at_end(&mut layout, entry)?.ret_void()?;
    let instruction = instruction.to_erased().id();
    let mut manager = FunctionAnalysisManager::new();
    manager.register_pass(CountAttachments);
    let snapshot = manager
        .result::<CountAttachments, _>(layout.analysis_read(), function.as_function())?
        .0;
    let node = layout.metadata_reserve()?;
    layout.set_instruction_metadata(
        instruction,
        MetadataAttachmentKind::Custom("review".to_owned()),
        node,
    )?;
    assert_eq!(snapshot, 0);
    assert!(
        manager
            .cached_result::<CountAttachments, _>(layout.analysis_read(), function.as_function())
            .is_none()
    );
    assert_eq!(
        manager
            .result::<CountAttachments, _>(layout.analysis_read(), function.as_function())?
            .0,
        1
    );
    module.verify()?;
    Ok(())
}

/// llvmkit-specific driver recovery lock. LLVM's in-place module pass
/// interface does not move verified ownership or return a failed owner.
/// The closest upstream driver coverage is `llvm/unittests/IR/PassManagerTest.cpp`.
#[test]
fn module_pass_failure_returns_the_actual_changed_module() -> IrResult<()> {
    fn edit(editor: &mut ModuleEditor<'_, DynBrand>, name: &str) -> IrResult<()> {
        editor.globals().add_global(name, 0i32)?;
        Err(BuilderError::OperandUnavailable.into())
    }

    let module = Module::dynamic("module-recovery")?.verify()?;
    let original_id = module.id();
    let failure = run_module_pass_recover(
        inspect_then_rewrite(|_: ModuleView<'_, DynBrand>| Some("marker"), edit),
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

/// llvmkit-specific. LLVM's in-place pass driver in
/// llvm/include/llvm/IR/PassManagerImpl.h has no verified owner to return.
/// A refused edit after lending a positioned builder still has its entry proof.
#[test]
fn unused_builder_recovers_the_verified_function_owner() -> IrResult<()> {
    fn refuse(editor: &mut llvmkit_ir::BodyEditor<'_, DynBrand>, (): ()) -> IrResult<()> {
        let block = editor
            .function()
            .entry_block()
            .expect("coherent function body")
            .expect("definition");
        let anchor = block.placed_instructions()?.last().expect("terminator");
        let _builder = editor.builder_before(anchor)?;
        Err(BuilderError::OperandUnavailable.into())
    }

    let mut module = Module::dynamic("unused-builder")?;
    let mut layout = module.layout_token();
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = layout
        .module()
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    IrBuilder::at_end(&mut layout, entry)?.ret_void()?;
    let module = module.verify()?;
    let original = module.id();
    let failure = run_function_pass_recover(
        llvmkit_ir::inspect_then_patch(|_: FunctionView<'_, DynBrand>| Some(()), refuse),
        module,
        function.as_function(),
        &mut Analyses::new(),
    )
    .expect_err("the editor declined after acquiring a builder");
    assert!(matches!(
        *failure.cause,
        IrError::Builder(BuilderError::OperandUnavailable)
    ));
    let RecoveredModule::Unchanged(module) = failure.module else {
        panic!("no edit was published");
    };
    assert_eq!(module.id(), original);
    Ok(())
}

/// llvmkit-specific ownership extension of llvm/lib/IR/PassManager.cpp.
/// A module editor loan is distinct from the first actual publication.
#[test]
fn unused_module_editor_recovers_the_verified_owner() -> IrResult<()> {
    fn refuse(editor: &mut ModuleEditor<'_, DynBrand>, (): ()) -> IrResult<()> {
        let _declarations = editor.globals();
        Err(BuilderError::OperandUnavailable.into())
    }
    let module = Module::dynamic("unused-globals")?.verify()?;
    let original = module.id();
    let failure = run_module_pass_recover(
        inspect_then_rewrite(|_: ModuleView<'_, DynBrand>| Some(()), refuse),
        module,
        &mut Analyses::new(),
    )
    .expect_err("the editor declined before a declaration");
    assert!(matches!(
        *failure.cause,
        IrError::Builder(BuilderError::OperandUnavailable)
    ));
    let RecoveredModule::Unchanged(module) = failure.module else {
        panic!("no edit was published");
    };
    assert_eq!(module.id(), original);
    Ok(())
}

/// llvmkit-specific. As in llvm/include/llvm/IR/PassManagerImpl.h,
/// instrumentation observes the analyses reported by each pass.
#[test]
fn empty_module_edits_report_no_invalidation() -> IrResult<()> {
    use llvmkit_ir::{
        ModulePhases, PassInstrumentationCallbacks, iterative_module, run_module_pass,
    };
    use std::rc::Rc;

    let empty = |editor: &mut ModuleEditor<'_, DynBrand>, (): ()| {
        let _functions = editor.patch_functions()?;
        Ok(())
    };
    let module = Module::dynamic("unused-pass")
        .expect("create test module")
        .verify()?;
    let mut analyses = Analyses::new();
    let events = Rc::new(Cell::new(0));
    let observed = Rc::clone(&events);
    let callbacks = PassInstrumentationCallbacks::new();
    callbacks.register_after_pass_callback(move |_, result| {
        assert!(result.are_all_preserved());
        observed.set(observed.get() + 1);
    });
    analyses.set_module_instrumentation(callbacks);
    let module = run_module_pass(
        inspect_then_rewrite(|_: ModuleView<'_, DynBrand>| Some(()), empty),
        module,
        &mut analyses,
    )?
    .verify()?;
    let pass = iterative_module(|phases: &mut ModulePhases<'_, '_, '_, DynBrand>| {
        phases.edit(|editor| empty(editor, ()))
    });
    run_module_pass(pass, module, &mut analyses)?.verify()?;
    assert_eq!(events.get(), 2);
    Ok(())
}
