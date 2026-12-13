use super::ValueSymbolTable;
use crate::value::ValueSlot;
use crate::{BuilderError, IrError, IrResult};

/// llvmkit-specific. LLVM's `ValueSymbolTable::makeUniqueName` in
/// `llvm/lib/IR/ValueSymbolTable.cpp` wraps `LastUnique` and keeps searching.
/// The checked writer must refuse a full cycle before publishing an edit.
#[test]
fn a_full_suffix_cycle_refuses_insertion_without_changing_bindings() {
    let mut owner = crate::Module::dynamic("last-suffix").expect("create test module");
    let layout = owner.layout_token();
    let core = layout.module().core_ref();
    let table = ValueSymbolTable {
        test_suffix_mask: super::PublicationCell::new(Some(0b11)),
        ..ValueSymbolTable::new()
    };
    for (index, name) in ["sum", "sum0", "sum1", "sum2", "sum3"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            table.create_value_name(core, name, ValueSlot::from_index(index), false),
            name
        );
    }
    let edit = core.begin_semantic_edit().expect("test suffix");
    table.last_unique.set(&edit, 2);
    edit.complete();
    let before = table.by_name.borrow().clone();
    let result = table.insert_local_name::<(), IrError>(
        layout.publication_authority(),
        None,
        "sum",
        |_, _| panic!("no spelling is available for publication"),
    );
    assert!(matches!(
        result,
        Err(IrError::Builder(BuilderError::InstructionNameExhausted))
    ));
    assert_eq!(*table.by_name.borrow(), before);
    assert_eq!(table.last_unique.get(), 2);

    // The starting suffix is the last candidate before exhaustion.
    let edit = core.begin_semantic_edit().expect("fresh revision");
    table.remove_value_name(&edit, "sum2", ValueSlot::from_index(3));
    edit.complete();
    let slot = ValueSlot::from_index(5);
    let name = table
        .insert_local_name(layout.publication_authority(), None, "sum", |_, name| {
            Ok::<_, IrError>((slot, name))
        })
        .expect("reuse the last vacancy in the cycle");
    assert_eq!(name, "sum2");
    assert_eq!(table.lookup("sum2"), Some(slot));
}

/// llvmkit-specific preflight of a parameter block. LLVM's
/// `llvm/lib/IR/Value.cpp::Value::setNameImpl` asserts on embedded NUL.
/// A rejected head PHI must leave the preceding block and counter intact.
#[test]
fn rejected_head_phi_name_preserves_prior_block_and_suffix() -> IrResult<()> {
    let mut module = crate::Module::dynamic("phi-names")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.i32_type().as_type();
    let f = key.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ir.void_type())?,
        crate::Linkage::External,
    )?;
    let function = ir.resolve(f)?;
    let table = &function.data().symbol_table;
    let builder = crate::IrBuilder::new_for::<crate::Dyn>(&mut key);
    let (entry, _) = builder.append_block_with_params(function, &[ty], "head")?;
    let before = ir.as_view().analysis_revision();
    let count = ir.core_ref().context().value_count();
    assert!(matches!(
        builder.append_block_with_named_params(function, [(ty, "head"), (ty, "bad\0phi")], "head"),
        Err(IrError::InvalidValueName { name, reason: crate::InvalidValueNameReason::ContainsNul })
            if name == "bad\0phi"
    ));
    assert!(ir.as_view().analysis_revision() == before);
    assert_eq!(ir.core_ref().context().value_count(), count);
    assert_eq!(function.basic_blocks()?.len(), 1);
    assert_eq!(entry.name().as_deref(), Some("head"));
    assert_eq!(table.lookup("head1"), None);
    assert_eq!(table.last_unique.get(), 0);

    let (next, params) = builder.append_block_with_named_params(
        function,
        [(ty, "head"), (ty, "head1"), (ty, "")],
        "head",
    )?;
    assert_eq!(next.name().as_deref(), Some("head1"));
    assert_eq!(params[0].name().as_deref(), Some("head2"));
    assert_eq!(params[1].name().as_deref(), Some("head13"));
    assert_eq!(params[2].name(), None);
    assert_eq!(table.last_unique.get(), 3);
    assert_eq!(function.basic_blocks()?.len(), 2);
    ir.core_ref().require_coherent()
}

/// llvmkit-specific. A block name that `llvm/lib/IR/Value.cpp::Value::setNameImpl`
/// would assert against must be refused before `BasicBlock::Create` on
/// both erased and typed block-argument paths.
#[test]
fn parameter_block_names_are_checked_before_insertion() -> IrResult<()> {
    let mut module = crate::Module::dynamic("block-name")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.i32_type().as_type();
    let f = key.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ir.void_type())?,
        crate::Linkage::External,
    )?;
    let function = ir.resolve(f)?;
    let builder = crate::IrBuilder::new_for::<crate::Dyn>(&mut key);
    let before = ir.as_view().analysis_revision();
    let count = ir.core_ref().context().value_count();
    assert!(matches!(
        builder.append_block_with_params(function, &[ty], "bad\0block"),
        Err(IrError::InvalidValueName {
            reason: crate::InvalidValueNameReason::ContainsNul,
            ..
        })
    ));
    assert!(matches!(
        builder.append_block_typed::<(i32,), _, _>(function, "bad\0block"),
        Err(IrError::InvalidValueName {
            reason: crate::InvalidValueNameReason::ContainsNul,
            ..
        })
    ));
    assert!(matches!(
        builder.append_block_with_named_params(function, [(ty, "arg")], "bad\0block"),
        Err(IrError::InvalidValueName {
            reason: crate::InvalidValueNameReason::ContainsNul,
            ..
        })
    ));
    assert!(ir.as_view().analysis_revision() == before);
    assert_eq!(ir.core_ref().context().value_count(), count);
    assert_eq!(function.basic_blocks()?.len(), 0);
    ir.core_ref().require_coherent()
}

/// llvmkit-specific. An earlier declaration in the batch can occupy
/// the last spelling in the `llvm/lib/IR/ValueSymbolTable.cpp`
/// `ValueSymbolTable::makeUniqueName` cycle.
#[test]
fn suffix_exhaustion_inside_a_parameter_batch_is_atomic() -> IrResult<()> {
    let mut module = crate::Module::dynamic("phi-exhaustion")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.i32_type().as_type();
    let f = key.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ir.void_type())?,
        crate::Linkage::External,
    )?;
    let function = ir.resolve(f)?;
    let table = &function.data().symbol_table;
    let edit = ir.core_ref().begin_semantic_edit()?;
    table.test_suffix_mask.set(&edit, Some(1));
    edit.complete();
    let builder = crate::IrBuilder::new_for::<crate::Dyn>(&mut key);
    let before = ir.as_view().analysis_revision();
    let count = ir.core_ref().context().value_count();
    assert!(matches!(
        builder.append_block_with_named_params(function, [(ty, "x"), (ty, "x"), (ty, "x")], "x"),
        Err(IrError::Builder(BuilderError::InstructionNameExhausted))
    ));
    assert!(ir.as_view().analysis_revision() == before);
    assert_eq!(ir.core_ref().context().value_count(), count);
    assert_eq!(function.basic_blocks()?.len(), 0);
    assert!(table.by_name.borrow().is_empty());
    assert_eq!(table.last_unique.get(), 0);
    let (block, params) =
        builder.append_block_with_named_params(function, [(ty, "x"), (ty, "x")], "x")?;
    assert_eq!(block.name().as_deref(), Some("x"));
    assert_eq!(params[0].name().as_deref(), Some("x1"));
    assert_eq!(params[1].name().as_deref(), Some("x0"));
    let (other, _) = builder.append_block_with_params(function, &[ty], "other")?;
    let before = ir.as_view().analysis_revision();
    assert!(matches!(
        other.set_name(&mut key, "x"),
        Err(IrError::Builder(BuilderError::InstructionNameExhausted))
    ));
    assert!(ir.as_view().analysis_revision() == before);
    assert_eq!(other.name().as_deref(), Some("other"));
    assert!(table.lookup("other").is_some());
    params[0].clear_name(&mut key)?;
    other.set_name(&mut key, "x")?;
    assert_eq!(other.name().as_deref(), Some("x1"));
    assert_eq!(table.lookup("other"), None);
    ir.core_ref().require_coherent()
}

/// llvmkit-specific. Interrupt `Value::setNameImpl` after block and
/// PHI allocation but before binding the PHI in the function table.
#[test]
fn interrupted_parameter_binding_restricts_the_owner() -> IrResult<()> {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut module = crate::Module::dynamic("phi-interruption")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.i32_type().as_type();
    let id = key.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ir.void_type())?,
        crate::Linkage::External,
    )?;
    let function = ir.resolve(id)?;
    let builder = crate::IrBuilder::new_for::<crate::Dyn>(&mut key);
    let (entry, _) = builder.append_block_with_params(function, &[ty], "entry")?;
    let count = ir.core_ref().context().value_count();
    let table = &function.data().symbol_table;
    // Preflight can read the occupied names. An anonymous block has
    // no binding, so the first table write is at the head PHI.
    let held = table.by_name.borrow();
    let result = catch_unwind(AssertUnwindSafe(|| {
        builder.append_block_with_named_params(function, [(ty, "x")], "")
    }));
    drop(held);
    assert!(result.is_err());
    assert_eq!(ir.core_ref().context().value_count(), count + 2);
    assert_eq!(entry.name().as_deref(), Some("entry"));
    assert_eq!(table.lookup("x"), None);
    assert!(matches!(
        builder.append_block_with_params(function, &[ty], "retry"),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        function.clear_name(&mut key),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(ir.resolve(id), Err(IrError::MutationInterrupted)));
    assert!(matches!(module.verify(), Err(IrError::MutationInterrupted)));
    Ok(())
}

/// llvmkit-specific. The ownership revision for a successful
/// `llvm/lib/IR/Value.cpp::Value::setNameImpl` must distinguish the
/// new symbol table from the old one.
#[test]
fn rename_publishes_a_revision() -> IrResult<()> {
    let mut module = crate::Module::dynamic("rename")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ir.void_type())?,
        crate::Linkage::External,
    )?;
    let function = ir.resolve(f)?;
    let before = ir.as_view().analysis_revision();
    let mut foreign = crate::Module::dynamic("other")?;
    assert!(matches!(
        function.set_name(&mut foreign.layout_token(), "g"),
        Err(IrError::ForeignLayoutToken)
    ));
    assert!(matches!(
        function.clear_name(&mut foreign.layout_token()),
        Err(IrError::ForeignLayoutToken)
    ));
    assert!(before == ir.as_view().analysis_revision());
    assert_eq!(ir.function_dyn("f"), Some(f));
    function.set_name(&mut key, "g")?;
    assert!(ir.as_view().analysis_revision() != before);
    assert_eq!(ir.function_dyn("f"), None);
    assert_eq!(ir.function_dyn("g"), Some(f));
    ir.core_ref().require_coherent()
}

/// llvmkit-specific. An invalid argument name or index supplied to the
/// builder must be refused before `llvm/lib/IR/Function.cpp`'s
/// `Function::Function` would install the function.
#[test]
fn argument_name_errors_leave_no_function_declaration() -> IrResult<()> {
    let mut ir_owner = crate::Module::dynamic("function-names")?;
    let mut ir_layout = ir_owner.layout_token();
    let ir = ir_layout.module();
    let ty = ir.i32_type().as_type();
    let signature = ir.function_type(ir.void_type(), [ty, ty])?;
    let before = ir.as_view().analysis_revision();
    let count = ir.core_ref().context().value_count();
    let mut build = |slot, name: &str| {
        ir_layout
            .globals()
            .function_builder::<crate::Dyn, _>("f", signature)
            .param_name(0, "x")
            .param_name(slot, name)
            .build()
    };
    assert!(matches!(
        build(1, "bad\0name"),
        Err(IrError::InvalidValueName {
            reason: crate::InvalidValueNameReason::ContainsNul,
            ..
        })
    ));
    assert!(matches!(
        build(2, "x"),
        Err(IrError::ArgumentIndexOutOfRange { .. })
    ));
    assert!(ir.function_dyn("f").is_none());
    assert_eq!(ir.core_ref().context().value_count(), count);
    assert!(ir.as_view().analysis_revision() == before);
    let id = ir_layout
        .globals()
        .function_builder::<crate::Dyn, _>("f", signature)
        .param_name(0, "x")
        .param_name(1, "x")
        .param_name(0, "y")
        .param_name(1, "x")
        .build()?;
    let f = ir.resolve(id)?;
    assert_eq!(f.param(0)?.name().as_deref(), Some("y"));
    assert_eq!(f.param(1)?.name().as_deref(), Some("x"));
    assert_eq!(f.data().symbol_table.last_unique.get(), 1);
    Ok(())
}

/// llvmkit-specific. Validate parameter PHIs against the result-type
/// rules of `llvm/lib/IR/Verifier.cpp::Verifier::visitPHINode` before
/// the block is installed. A void result cannot accept a name.
#[test]
fn invalid_head_phi_type_refuses_block_publication() -> IrResult<()> {
    let mut module = crate::Module::dynamic("phi-type")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.void_type().as_type();
    let f = key.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ir.void_type())?,
        crate::Linkage::External,
    )?;
    let function = ir.resolve(f)?;
    let builder = crate::IrBuilder::new_for::<crate::Dyn>(&mut key);
    let before = ir.as_view().analysis_revision();
    assert!(matches!(
        builder.append_block_with_named_params(function, [(ty, "bad")], "head"),
        Err(IrError::PhiBatch(
            crate::PhiInsertionError::InvalidResultType { .. }
        ))
    ));
    assert!(matches!(
        builder.append_block_with_params(function, &[ty], "head"),
        Err(IrError::PhiBatch(
            crate::PhiInsertionError::InvalidResultType { .. }
        ))
    ));
    assert!(ir.as_view().analysis_revision() == before);
    assert_eq!(function.basic_blocks()?.len(), 0);
    assert!(function.data().symbol_table.lookup("head").is_none());
    Ok(())
}

/// llvmkit-specific. LLVM ValueSymbolTable::createValueName inserts the
/// selected spelling before it returns. While the Rust builder assigns a
/// fresh slot to that spelling, a nested edit cannot claim the same name.
#[test]
fn inserting_a_name_excludes_a_second_publication() -> IrResult<()> {
    let mut owner = crate::Module::dynamic("nested-name")?;
    let layout = owner.layout_token();
    let core = layout.module().core_ref();
    let table = ValueSymbolTable::new();
    let original = ValueSlot::from_index(0);
    let next = ValueSlot::from_index(1);
    table.create_value_name(core, "x", original, false);
    let spelling = table.insert_local_name(
        layout.publication_authority(),
        None,
        "x",
        |_, spelling| -> IrResult<_> {
            assert_eq!(spelling, "x1");
            assert!(matches!(
                table.insert_local_name::<(), IrError>(
                    layout.publication_authority(),
                    None,
                    "x1",
                    |_, _| { panic!("reentrant insertion must not reach the allocation") }
                ),
                Err(IrError::MutationInterrupted)
            ));
            assert_eq!(table.lookup("x1"), None);
            Ok((next, spelling))
        },
    )?;
    assert_eq!(table.lookup("x"), Some(original));
    assert_eq!(table.lookup(&spelling), Some(next));
    assert_eq!(table.last_unique.get(), 1);
    core.require_coherent()
}

/// llvmkit-specific. Iterating named parameters can reenter a Rust builder. As in
/// ValueSymbolTable::makeUniqueName, the outer insertion searches the
/// namespace that exists when it requests the spelling.
#[test]
fn named_parameter_iteration_precedes_suffix_selection() -> IrResult<()> {
    let mut module = crate::Module::dynamic("callback-name")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let id = layout.globals().add_function_dyn(
        "f",
        ir.function_type_no_parameters(ir.void_type())?,
        crate::Linkage::External,
    )?;
    let function = ir.resolve(id)?;
    let table = &function.data().symbol_table;
    let builder = crate::IrBuilder::new_for::<crate::Dyn>(&mut layout);
    let ty = ir.i32_type().as_type();
    let params = core::iter::once_with(|| {
        let (first, _) = builder
            .append_block_with_params(function, &[ty], "head")
            .expect("nested block");
        assert_eq!(first.name().as_deref(), Some("head"));
        (ty, "head")
    });
    let (outer, phis) = builder.append_block_with_named_params(function, params, "head")?;
    assert_eq!(outer.name().as_deref(), Some("head1"));
    assert_eq!(phis[0].name().as_deref(), Some("head2"));
    assert_eq!(table.last_unique.get(), 2);
    assert!(table.lookup("head").is_some());
    assert!(table.lookup("head1").is_some());
    assert!(table.lookup("head2").is_some());
    ir.core_ref().require_coherent()
}
