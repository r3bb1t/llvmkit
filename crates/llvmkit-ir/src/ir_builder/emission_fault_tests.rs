use core::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::{
    Analyses, DynBrand, FunctionPhases, IrBuilder, IrError, IrResult, Linkage, Module, ModuleId,
    RecoveredModule, VerifiedRead, iterative_patch, run_function_pass_recover,
};

thread_local! {
    static INTERRUPT_MODULE: Cell<Option<ModuleId>> = const { Cell::new(None) };
}

#[derive(crate::IrStruct)]
#[llvmkit(crate = crate)]
struct Record {
    x: i32,
}

pub(super) fn interrupt_publication(id: ModuleId) {
    INTERRUPT_MODULE.with(|armed| {
        if armed.get() == Some(id) {
            armed.set(None);
            panic!("test interrupted checked instruction publication");
        }
    });
}

/// llvmkit-specific. An admitted stack field path still uses independent
/// interruption protection after the writer's earlier allocation.
#[test]
fn caught_field_gep_unwind_refuses_reuse_of_the_same_stack_address() -> IrResult<()> {
    let mut module = Module::dynamic("interrupted-field-gep")?;
    let id = module.id();
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let mut b = IrBuilder::at_end(&mut key, entry)?;
    let result = b.with_position(|emit| {
        let schema = emit.admit_alloca::<Record>()?;
        let stack = emit.alloca(schema)?;
        emit.field_gep(stack, RecordFields::X)?;
        INTERRUPT_MODULE.with(|armed| armed.set(Some(id)));
        let interrupted = catch_unwind(AssertUnwindSafe(|| emit.field_gep(stack, RecordFields::X)));
        let hook_ran = INTERRUPT_MODULE.with(|armed| armed.replace(None).is_none());
        assert!(interrupted.is_err() && hook_ran);
        assert!(matches!(
            emit.literal(crate::FieldLiteral::<i32>::from_layout(1)),
            Err(crate::MutationInterrupted)
        ));
        assert!(matches!(
            emit.field_gep(stack, RecordFields::X),
            Err(crate::PublicationError::Interrupted)
        ));
        Ok(())
    });
    assert!(matches!(result, Err(IrError::MutationInterrupted)));
    assert!(matches!(
        ir.instruction_count(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific recovery after an actual partial checked insertion.
/// The corresponding insertion hook is
/// `llvm/include/llvm/IR/IRBuilder.h::IRBuilderBase::Insert`.
#[test]
fn recovering_pass_cannot_verify_an_interrupted_publication() -> IrResult<()> {
    let mut module = Module::dynamic("interrupted-pass")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.resolve(function)?;
    let (param,) = view.params();
    let input = param.id();
    let entry = view.append_basic_block(&mut layout, "entry")?;
    IrBuilder::at_end(&mut layout, entry)?.ret(param)?;
    let module = module.verify()?;
    let id = module.id();
    let pass = iterative_patch(
        move |phases: &mut FunctionPhases<'_, '_, '_, DynBrand, crate::PatchBody>| {
            INTERRUPT_MODULE.with(|armed| armed.set(Some(id)));
            let interrupted = catch_unwind(AssertUnwindSafe(|| {
                phases.edit(|editor| {
                    let entry = editor.function().entry_block()?.expect("definition");
                    let anchor = entry.placed_instructions()?.last().expect("return");
                    let builder = editor.builder_before(anchor)?;
                    builder.int_add(input, 1i32, "interrupted")?;
                    Ok(())
                })
            }));
            let hook_ran = INTERRUPT_MODULE.with(|armed| armed.replace(None).is_none());
            assert!(interrupted.is_err() && hook_ran);
            let error = phases
                .read(|_: VerifiedRead<'_, DynBrand>| ())
                .expect_err("the read itself must refuse the interrupted module");
            assert!(matches!(error, IrError::MutationInterrupted));
            Err(error)
        },
    );
    let failure =
        run_function_pass_recover(pass, module, function.as_function(), &mut Analyses::new())
            .expect_err("the interrupted edit cannot publish another verified read");
    assert!(matches!(*failure.cause, IrError::MutationInterrupted));
    let RecoveredModule::Interrupted(module) = failure.module else {
        panic!("interrupted storage must stay restricted");
    };
    assert_eq!(module.id(), id);
    Ok(())
}

/// llvmkit-specific. Unlike LLVM IRBuilderBase::Insert, a protected
/// builder can see an unwind caught *inside* its position callback.
#[test]
fn caught_unwind_cannot_resume_position() -> IrResult<()> {
    let mut module = Module::dynamic("caught-in-position")?;
    let id = module.id();
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.resolve(function)?;
    let (param,) = view.params();
    let entry = view.append_basic_block(&mut layout, "entry")?;
    let function = view.as_function();
    let function_view = function.as_view();
    let membership = function.basic_blocks()?;
    let block_view = function_view.entry_block()?.expect("entry before emission");
    assert_eq!(ir.instruction_count()?, 0);
    assert_eq!(entry.instruction_count()?, 0);
    assert!(entry.is_empty()?);
    assert!(block_view.is_empty()?);
    assert!(block_view.first_insertion_anchor()?.is_none());
    let mut builder = IrBuilder::at_end(&mut layout, entry)?;
    let result = builder.with_position(|position| {
        let input = position.available_value(param.id())?;
        let dynamic = position.available_value(param.id().as_dyn())?;
        let one = crate::IntValue::<i32, _>::try_from(ir.i32_type().const_int(1i32).as_erased())?;
        let one = position.available_value(one.id().as_dyn())?;
        let body_pair = position.admit_integer_pair(dynamic, one)?;
        let fold_pair = position.admit_integer_pair(one, one)?;
        let first = position.int_add_with_flags(input, 1i32, crate::AddFlags::new(), "first")?;
        let first_value = position.resolve(first.id())?.as_erased();
        let first_view = crate::InstructionView::try_from(first_value)?;
        assert_eq!(first_view.parent()?, Some(block_view.id()));
        let mut historical_users = param.as_erased().users()?;
        assert_eq!(first_value.num_uses()?, 0);
        assert_eq!(ir.instruction_count()?, 1);
        assert_eq!(position.positioned_block().instruction_count()?, 1);
        assert_eq!(block_view.instruction_count()?, 1);
        INTERRUPT_MODULE.with(|armed| armed.set(Some(id)));
        let interrupted = catch_unwind(AssertUnwindSafe(|| {
            position.int_add_with_flags(first, 1i32, crate::AddFlags::new(), "partial")
        }));
        assert!(interrupted.is_err());
        assert!(INTERRUPT_MODULE.with(|armed| armed.replace(None).is_none()));
        // The rejected fresh reads cannot expose the partial add, even
        // though its operand use was already registered.
        assert_eq!(first_value.stored_use_count(), 1);
        assert!(matches!(
            first_value.users(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            first_value.num_uses(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            first_value.has_uses(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            first_value.has_one_use(),
            Err(IrError::MutationInterrupted)
        ));
        assert_eq!(
            historical_users
                .next()
                .and_then(|user| user.name())
                .as_deref(),
            Some("first")
        );
        assert!(historical_users.next().is_none());
        assert!(matches!(
            ir.instruction_count(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            position.positioned_block().instruction_count(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            position.positioned_block().is_empty(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            block_view.instruction_count(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            block_view.is_empty(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            position.positioned_block().instructions(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            block_view.instructions(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            block_view.first_insertion_anchor(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            position.positioned_block().parent_function(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            block_view.parent_function(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            first_view.parent(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(first_view.placed().is_none());
        assert!(matches!(
            function.basic_blocks(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            function.entry_block(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            function_view.entry_block(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            function_view.basic_blocks(),
            Err(IrError::MutationInterrupted)
        ));
        assert_eq!(membership.len(), 1);
        assert!(matches!(
            position.int_add(input, 1i32),
            Err(crate::PublicationError::Interrupted)
        ));
        // A folded result would not visit the instruction insertion path.
        assert!(matches!(
            position.int_add(1i32, 2i32),
            Err(crate::PublicationError::Interrupted)
        ));
        assert!(matches!(
            position.int_add_pair(body_pair),
            Err(crate::PublicationError::Interrupted)
        ));
        assert!(matches!(
            position.int_add_pair(fold_pair),
            Err(crate::PublicationError::Interrupted)
        ));
        assert!(matches!(
            position.available_value(first.id()),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            crate::check_function_phi_coherence(view.as_function().as_dyn()),
            Err(IrError::MutationInterrupted)
        ));
        assert!(position.try_view(first.id()).is_none());
        Ok(())
    });
    assert!(matches!(result, Err(IrError::MutationInterrupted)));
    assert!(matches!(
        module.verify_borrowed(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

fn catch_partial_insertion<T>(id: ModuleId, insert: impl FnOnce() -> T) {
    INTERRUPT_MODULE.with(|armed| armed.set(Some(id)));
    let interrupted = catch_unwind(AssertUnwindSafe(insert));
    let hook_ran = INTERRUPT_MODULE.with(|armed| armed.replace(None).is_none());
    assert!(interrupted.is_err() && hook_ran);
}

/// llvmkit-specific. An available address and value survive earlier writes
/// but cannot authorize publication after a caught interruption.
#[test]
fn caught_unwind_refuses_protected_load_and_store_retries() -> IrResult<()> {
    let mut module = Module::dynamic("caught-in-memory-position")?;
    let id = module.id();
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
    let mut b = IrBuilder::at_end(&mut layout, entry)?;
    let address = b.typed_alloca::<i64, _>("")?.id();
    let result = b.with_position(|emit| {
        let address = emit.admit_memory_address(address)?;
        let value = emit.load(address)?;
        let before = emit.positioned_block().instruction_count()?;
        emit.store(value, address)?;
        assert_eq!(emit.positioned_block().instruction_count()?, before + 1);
        catch_partial_insertion(id, || emit.store(value, address));
        assert!(matches!(
            emit.admit_alloca::<i64>(),
            Err(IrError::MutationInterrupted)
        ));
        assert!(matches!(
            emit.load(address),
            Err(crate::PublicationError::Interrupted)
        ));
        assert_eq!(
            emit.store(value, address),
            Err(crate::PublicationError::Interrupted)
        );
        Ok(())
    });
    assert!(matches!(result, Err(IrError::MutationInterrupted)));
    assert!(matches!(
        module.verify_borrowed(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific. A caller's field conversion may catch a partial
/// insertion before IRBuilderBase::CreateInsertValue reaches its folder.
#[test]
fn caught_unwind_during_field_lowering_refuses_trusted_fold() -> IrResult<()> {
    struct Reenter<F>(i32, F);
    impl<'ctx, B: crate::UniqueBrand, F: FnOnce()> crate::FieldArg<'ctx, i32, B> for Reenter<F> {
        fn lower(self, module: crate::ModuleRef<'ctx, B>) -> crate::LoweredField<'ctx, i32, B> {
            let lowered = <i32 as crate::FieldArg<'ctx, i32, B>>::lower(self.0, module);
            (self.1)();
            lowered
        }
    }

    let mut module = crate::module_new!("field-reentry")?;
    let id = module.id();
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let schema = layout.types().get_or_insert_struct_of::<Record>()?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let aggregate = builder.struct_poison(schema);
    let record = Record { x: 7 };
    let value = Reenter(record.x, || {
        catch_partial_insertion(id, || builder.alloca(ir.i32_type(), "partial"));
    });
    let context = ir.core_ref().context();
    let before = context.last_constant_user();
    let result = builder.write_field::<Record, 0, _, _>(aggregate, value, "");
    assert!(matches!(
        result,
        Err(crate::FieldEmissionError::Publication(
            crate::NamedPublicationError::Publication(crate::PublicationError::Interrupted)
        ))
    ));
    assert_eq!(context.last_constant_user(), before);
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific. Constant inputs supplied by an iterator may catch
/// an interruption through the matching body writer even at end of input.
#[test]
fn caught_unwind_during_constant_input_refuses_reverse_edges() -> IrResult<()> {
    #[derive(Debug)]
    enum Input {
        Array,
        Struct,
        Vector,
        Expression,
    }

    for input in [
        Input::Array,
        Input::Struct,
        Input::Vector,
        Input::Expression,
    ] {
        let mut module = Module::dynamic("constant-reentry")?;
        let id = module.id();
        let mut layout = module.layout_token();
        let ir = layout.module();
        let ty = ir.function_type_no_parameters(ir.i32_type())?;
        let function = layout
            .globals()
            .add_function_dyn("f", ty, Linkage::External)?;
        let function = ir.resolve(function)?;
        let mut writers = layout.into_function_body(function)?;
        let mut blocks = writers.body.writers();
        let entry = blocks.declarations.append("entry")?;
        let builder = blocks.emission.at_end(entry)?;
        let context = ir.core_ref().context();
        let before = context.last_constant_user();
        let end = std::iter::from_fn(|| {
            catch_partial_insertion(id, || builder.alloca(ir.i32_type(), "partial"));
            None
        });
        let writer = writers.operands.constants();
        let result = match input {
            Input::Array => ir
                .array_type_n::<i32, 1>()
                .const_array(writer, [7i32].into_iter().chain(end))
                .map(|_| ()),
            Input::Struct => ir
                .struct_type([ir.i32_type().as_type()])?
                .const_struct(writer, [7i32].into_iter().chain(end))
                .map(|_| ()),
            Input::Vector => ir
                .vector_type_n::<i32, 2>()
                .const_vector(writer, [7i32, 8].into_iter().chain(end))
                .map(|_| ()),
            Input::Expression => writer
                .constant_expr(
                    ir.i64_type().as_type(),
                    crate::ConstantExprOpcode::PtrToInt,
                    [function.as_global_constant_ptr().as_erased()],
                    [],
                    end,
                    crate::ConstantExprFlags::none(),
                )
                .map(|_| ()),
        };
        assert!(
            matches!(result, Err(IrError::MutationInterrupted)),
            "{input:?}"
        );
        assert_eq!(context.last_constant_user(), before, "{input:?}");
        assert!(matches!(
            ir.verify_borrowed(),
            Err(IrError::MutationInterrupted)
        ));
    }
    Ok(())
}

/// llvmkit-specific. LLVM DominatorTree::recalculate and
/// AssumptionCache::scanFunction assume a readable function body. A
/// partial instruction publication invalidates new analyses even when
/// the caller catches its unwind and still holds the writer.
#[test]
fn interrupted_body_refuses_fresh_analysis_snapshots() -> IrResult<()> {
    use crate::{AssumptionCache, DominatorTree};

    let mut module = crate::Module::dynamic("interrupted-analyses")?;
    let id = module.id();
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let function = ir.resolve(function)?.as_function().as_dyn();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let observed_entry = function.entry_block()?.expect("attached entry");
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let mut historical = DominatorTree::new(function)?;
    assert!(historical.is_reachable_from_entry(observed_entry.id()));
    AssumptionCache::new(function.into())?;

    catch_partial_insertion(id, || builder.alloca(ir.i32_type(), "partial"));
    assert!(matches!(
        crate::FunctionCfg::new(function),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        DominatorTree::new(function),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        historical.recalculate(function),
        Err(IrError::MutationInterrupted)
    ));
    assert!(historical.is_reachable_from_entry(observed_entry.id()));
    assert!(matches!(
        AssumptionCache::new(function.into()),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        observed_entry.instructions(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}
