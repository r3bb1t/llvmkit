//! Admission for typed identities recovered from retained views and names.

use super::*;

/// llvmkit-specific. The global list in llvm/unittests/IR/ModuleTest.cpp,
/// TEST(ModuleTest, GlobalList), preserves declaration order. A Rust
/// snapshot retains that membership across an interrupted publication.
/// Acquiring a new range requires a coherent owner.
#[test]
fn interrupted_globals_refuse_new_snapshots_and_preserve_old_membership() -> IrResult<()> {
    let mut module = Module::dynamic("global-snapshot")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let first = layout.globals().add_global("first", 1_i32)?;
    let mut old = ir.globals()?;
    let mut views = ir.as_view().globals()?;
    layout.globals().add_global("later", 2_i32)?;
    assert_eq!(ir.globals()?.len(), 2);
    assert_eq!(ir.as_view().globals()?.len(), 2);
    {
        let _unfinished = ir.core_ref().begin_semantic_edit()?;
    }
    assert_eq!(old.len(), 1);
    assert_eq!(old.next_back().expect("first global").id(), first);
    assert_eq!(views.len(), 1);
    assert_eq!(
        views.next().expect("first view").name().as_deref(),
        Some("first")
    );
    assert!(matches!(ir.globals(), Err(IrError::MutationInterrupted)));
    assert!(matches!(
        ir.as_view().globals(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific. Module::getNamedMetadata and Module::getModuleFlag in
/// llvm/lib/IR/Module.cpp consult mutable tables. A snapshot of old flags
/// survives interruption. New lookups and counts require a coherent table.
#[test]
fn interrupted_metadata_refuses_new_ids_and_flag_snapshots() -> IrResult<()> {
    let mut module = Module::dynamic("metadata")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let value = layout.metadata_constant(ir.i32_type().const_int(5_i32))?;
    layout.add_module_flag(
        ModuleFlagBehavior::Warning,
        ModuleFlagKey::DwarfVersion,
        value,
    )?;
    let numbered_count = ir.metadata_count()?;
    assert!(numbered_count > 0);
    assert_eq!(ir.named_metadata_count()?, 1);
    let module = module.verify()?;
    assert_eq!(module.metadata_count(), numbered_count);
    assert_eq!(module.named_metadata_count(), 1);
    let mut module = module.unverify();
    let layout = module.layout_token();
    let ir = layout.module();
    let name = NamedMetadataName::ModuleFlags;
    let flags = ir.named_metadata(&name).expect("flags");
    let old = ir.module_flags()?;
    assert_eq!(ir.as_view().named_metadata(&name), Some(flags));
    assert!(ir.named_metadata_get(flags).is_some());
    assert!(ir.metadata_get(value).is_some());
    assert_eq!(ir.module_flag(&ModuleFlagKey::DwarfVersion)?, Some(value));
    {
        let _unfinished = ir.core_ref().begin_semantic_edit()?;
    }
    assert_eq!(old.map(|entry| entry.value).collect::<Vec<_>>(), [value]);
    assert!(matches!(
        ir.metadata_count(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ir.named_metadata_count(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(ir.metadata_get(value).is_none());
    assert!(ir.named_metadata(&name).is_none());
    assert!(ir.as_view().named_metadata(&name).is_none());
    assert!(ir.named_metadata_get(flags).is_none());
    assert!(matches!(
        ir.module_flag(&ModuleFlagKey::DwarfVersion),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ir.module_flags(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific. LLVM StructType::getTypeByName and Module::getOrInsertComdat
/// use separate name indexes. Both require a coherent module, including a
/// COMDAT reached through its attached global.
#[test]
fn interrupted_type_and_comdat_indexes_refuse_new_lookups() -> IrResult<()> {
    let mut module = Module::dynamic("declarations")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = layout.types().get_or_insert_named_struct("T")?;
    let group = layout.globals().get_or_insert_comdat("group")?;
    let id = layout.globals().add_global("item", 1_i32)?;
    layout.globals().edit_global(id)?.set_comdat(group)?;
    let item = ir.resolve(id)?;
    let old = ir.as_view().comdats()?;
    assert_eq!(ir.named_struct("T"), Some(ty));
    assert!(ir.as_view().named_struct("T").is_some());
    assert_eq!(ir.comdat("group"), Some(group));
    assert_eq!(item.comdat(), Some(group));
    {
        let _unfinished = ir.core_ref().begin_semantic_edit()?;
    }
    assert_eq!(old.len(), 1);
    assert!(ir.named_struct("T").is_none());
    assert!(ir.as_view().named_struct("T").is_none());
    assert!(ir.comdat("group").is_none());
    assert!(item.comdat().is_none());
    assert!(matches!(
        ir.as_view().comdats(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        layout.globals().get_or_insert_comdat("group"),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific. LLVM Function::getReturnType and Function::isVarArg
/// inspect an immutable signature. Recovery of a new typed view also needs
/// a coherent owner, even for an empty parameter list.
#[test]
fn interrupted_owner_refuses_fresh_signature_evidence() -> IrResult<()> {
    let mut module = Module::dynamic("signature")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let fixed = key
        .globals()
        .add_typed_function::<i32, (), _>("fixed", Linkage::External)?;
    let variadic = key
        .globals()
        .add_typed_varargs_function::<i32, (), _>("variadic", Linkage::External)?;
    let dynamic = ir.resolve(ir.function_dyn("fixed").expect("declared"))?;
    let scalar = ir.i32_type().const_int(1_i32);
    let pointer = ir.ptr_type_in::<0>().const_null();
    let signature = ir.function_type_no_parameters(ir.i32_type())?;
    let id = key
        .globals()
        .function_builder::<Dyn, _>("data", signature)
        .prefix_data(scalar)
        .prologue_data(scalar)
        .personality_fn(pointer)
        .build()?;
    let data = ir.resolve(id)?;
    assert_eq!(data.prefix_data()?, Some(scalar.as_constant()));
    assert_eq!(data.prologue_data()?, Some(scalar.as_constant()));
    assert_eq!(data.personality_fn()?, Some(pointer.as_constant()));
    let snapshot = ir.as_view().functions()?;
    let f = ir.resolve(fixed.as_function())?;
    let v = ir.resolve(variadic.as_function())?;
    assert_eq!(dynamic.with_return_marker::<i32>()?.id(), f.id());
    assert_eq!(f.with_typed_params::<()>()?, fixed);
    assert_eq!(f.with_typed_signature::<fn() -> i32>()?, fixed);
    assert_eq!(
        TypedVarArgsFunctionValue::<i32, (), _>::try_from_function(v)?.id(),
        variadic
    );
    {
        let _unfinished = ir.core_ref().begin_semantic_edit()?;
    }
    assert_eq!(snapshot.len(), 3);
    assert!(matches!(
        ir.as_view().functions(),
        Err(IrError::MutationInterrupted)
    ));
    for attachment in [
        data.prefix_data(),
        data.prologue_data(),
        data.personality_fn(),
    ] {
        assert!(matches!(attachment, Err(IrError::MutationInterrupted)));
    }
    assert!(matches!(
        dynamic.with_return_marker::<i32>(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        f.with_typed_params::<()>(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        f.with_typed_signature::<fn() -> i32>(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        TypedVarArgsFunctionValue::<i32, (), _>::try_from_function(v),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ir.resolve(fixed),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ir.resolve(variadic),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific. Module::getNamedValue in llvm/lib/IR/Module.cpp reads
/// the shared symbol table. An interrupted table cannot issue fresh IDs
/// or distinguish a missing function from a failed lookup.
#[test]
fn interrupted_symbol_table_cannot_issue_named_ids() -> IrResult<()> {
    let mut module = Module::dynamic("names")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.i32_type();
    let f = key
        .globals()
        .add_typed_function::<i32, (), _>("f", Linkage::External)?;
    let g = key.globals().add_global_uninitialized("g", ty)?;
    let alias = key
        .globals()
        .alias_builder("a", ty.as_type(), ir.resolve(g)?)
        .build()?;
    let ifunc = key
        .globals()
        .ifunc_builder("i", ty.as_type(), ir.resolve(g)?)
        .build()?;
    assert_eq!(ir.function::<i32>("f")?, Some(f.as_function()));
    assert!(matches!(
        ir.function::<i64>("f"),
        Err(IrError::ReturnTypeMismatch { .. })
    ));
    assert!(ir.function::<i32>("g")?.is_none());
    assert!(ir.function::<i32>("missing")?.is_none());
    assert_eq!(ir.global("g"), Some(g));
    assert_eq!(ir.alias("a"), Some(alias));
    assert_eq!(ir.ifunc("i"), Some(ifunc));
    {
        let _unfinished = ir.core_ref().begin_semantic_edit()?;
    }
    assert!(ir.function_dyn("f").is_none());
    assert!(matches!(
        ir.function::<i32>("f"),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ir.function::<i32>("missing"),
        Err(IrError::MutationInterrupted)
    ));
    assert!(ir.global("g").is_none());
    assert!(ir.alias("a").is_none());
    assert!(ir.ifunc("i").is_none());
    Ok(())
}

/// llvmkit-specific. LLVM Instruction::removeFromParent keeps the instruction
/// alive. Once destroyed, its historical opcode cannot authorize a fresh
/// erasure or cloning handle.
#[test]
fn only_live_instructions_can_narrow_for_edits() -> IrResult<()> {
    let mut module = Module::dynamic("instruction")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let function = ir.resolve(f)?;
    let (arg,) = function.params();
    let entry = function.append_basic_block(&mut key, "entry")?;
    let builder = crate::IrBuilder::at_end(&mut key, entry)?;
    let _ = builder.int_add(arg, 1i32, "dead")?;
    let _ = builder.int_add(arg, 2i32, "live")?;
    let (dead, cursor) = crate::iter::BlockCursor::at_start(builder.into_insert_block())
        .step()
        .expect("first add");
    let (live, _) = cursor.step().expect("second add");
    let view = dead.as_view();
    let opcode = view.opcode();
    let block = function.as_function().entry_block()?.expect("definition");
    let before = block.instructions()?;
    assert_eq!(ir.instruction_count()?, 2);
    let detached = dead.detach_from_parent(&mut key)?;
    assert_eq!(ir.instruction_count()?, 1);
    assert_eq!(before.count(), 2);
    assert!(view.placed().is_none());
    assert!(view.as_non_terminator().is_some());
    assert!(view.as_computation().is_some());
    let mut list = crate::Worklist::new();
    list.push(view.to_erased().id());
    detached.drop_detached(&mut key)?;
    assert!(list.pop(ir.capability_ref())?.is_none());
    assert_eq!(view.opcode(), opcode);
    assert!(view.as_non_terminator().is_none());
    assert!(view.as_computation().is_none());
    let live = live.as_view();
    assert!(live.placed().is_some());
    let retained = function.as_function().entry_block()?.expect("definition");
    let history = retained.placed_instructions()?;
    assert!(retained.first_insertion_anchor()?.is_some());
    assert_eq!(
        retained.terminator()?.map(|last| last.opcode()),
        Some(crate::instr_types::Opcode::Add)
    );
    assert_eq!(retained.successors()?.len(), 0);
    list.push(live.to_erased().id());
    {
        let _unfinished = ir.core_ref().begin_semantic_edit()?;
    }
    assert!(matches!(
        list.pop(ir.capability_ref()),
        Err(IrError::MutationInterrupted)
    ));
    assert!(list.contains(live.to_erased().id()));
    assert!(live.placed().is_none());
    assert_eq!(history.count(), 1);
    assert!(matches!(
        retained.placed_instructions(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        retained.first_insertion_anchor(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        retained.terminator(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        retained.successors(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(live.as_non_terminator().is_none());
    assert!(live.as_computation().is_none());
    Ok(())
}

/// llvmkit-specific. Function::getFunctionType has no schema callbacks.
/// A custom validator can run user code before a typed ID is returned.
#[test]
fn interrupted_signature_callback_cannot_finish_narrowing() -> IrResult<()> {
    use crate::function_signature::{SignatureTypes, token::ValidatedFunctionParams};

    struct Interrupt;
    impl FunctionParamList for Interrupt {
        const ARITY: u32 = 0;
        type Values<'ctx, B: ModuleBrand + 'ctx, C: Capability> = ();

        fn ir_types<'ctx, B: ModuleBrand + 'ctx>(
            _module: &mut SignatureTypes<'_, 'ctx, B>,
        ) -> IrResult<Vec<Type<'ctx, B, ReadOnly>>> {
            Ok(Vec::new())
        }

        fn validate<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx>(
            function: FunctionValue<'ctx, R, B, ReadOnly>,
        ) -> IrResult<()> {
            let _unfinished = function.module.module().begin_semantic_edit()?;
            Ok(())
        }

        fn values<'ctx, R: ReturnMarker, B: ModuleBrand + 'ctx, C: Capability>(
            _validated: &ValidatedFunctionParams<Self, FunctionValue<'ctx, R, B, C>>,
        ) -> Self::Values<'ctx, B, C> {
        }

        fn values_from_phi_values<'ctx, B: ModuleBrand + 'ctx, C: Capability>(
            _validated: &ValidatedFunctionParams<Self, &[Value<'ctx, B, C>]>,
        ) -> Self::Values<'ctx, B, C> {
        }
    }

    let mut module = Module::dynamic("callback").expect("create test module");
    let mut key = module.layout_token();
    let ir = key.module();
    let id = key
        .globals()
        .add_typed_function::<i32, (), _>("f", Linkage::External)?;
    let f = ir.resolve(id.as_function())?;
    assert!(matches!(
        f.with_typed_params::<Interrupt>(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific. LLVM ConstantFoldExtractValueInstruction returns its
/// input for an empty index list. A retained input cannot bypass admission
/// through this shortcut or through a field of an interrupted aggregate.
#[test]
fn interrupted_aggregate_cannot_be_folded_by_projection() -> IrResult<()> {
    let mut module = Module::dynamic("projection")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let element = ir.i32_type().const_int(2_i32).as_constant();
    let splat = ir
        .vector_type_n::<i32, 2>()
        .const_splat(layout.constants(), element)?
        .as_constant();
    assert_eq!(splat.splat_value(false), Some(element));
    let array = ir
        .array_type_n::<i32, 1>()
        .const_array(layout.constants(), [element])?
        .as_constant();
    assert_eq!(
        crate::constant_fold_extract_value_instruction(array, &[]),
        Some(array)
    );
    assert_eq!(
        crate::constant_fold_extract_value_instruction(array, &[0]),
        Some(element)
    );
    {
        let _unfinished = ir.core_ref().begin_semantic_edit()?;
    }
    assert!(array.aggregate_element(0).is_none());
    assert!(splat.splat_value(false).is_none());
    assert!(crate::constant_fold_extract_value_instruction(array, &[]).is_none());
    assert!(crate::constant_fold_extract_value_instruction(array, &[0]).is_none());
    Ok(())
}

/// llvmkit-specific. LLVM InstructionWorklist::removeOne takes pointers.
/// A tagged work item for another module cannot select the local slot.
#[test]
fn worklist_skips_a_foreign_instruction_at_the_same_slot() -> IrResult<()> {
    fn seed(module: &mut Module<DynBrand, Unverified>) -> IrResult<ValueId<DynBrand>> {
        let mut key = module.layout_token();
        let ir = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
        let function = ir.resolve(f)?;
        let (arg,) = function.params();
        let entry = function.append_basic_block(&mut key, "entry")?;
        let builder = crate::IrBuilder::at_end(&mut key, entry)?;
        let sum = builder.int_add(arg, 1i32, "sum")?;
        Ok(ir.resolve(sum)?.as_erased().id())
    }

    let mut local = Module::dynamic("local")?;
    let mut foreign = Module::dynamic("foreign")?;
    let wanted = seed(&mut local)?;
    let other = seed(&mut foreign)?;
    assert_eq!(
        wanted.slot_in(local.capability_ref())?,
        other.slot_in(foreign.capability_ref())?,
    );
    let mut list = crate::Worklist::new();
    list.push(wanted);
    list.push(other);
    let popped = list.pop(local.capability_ref())?.expect("local add");
    assert_eq!(popped.to_erased().id(), wanted);
    assert!(list.is_empty());
    Ok(())
}

/// llvmkit-specific. LLVM verifyModule performs a complete traversal.
/// Managed driver exit can preserve a completed traversal across a move.
/// Public unverify and later edits must discard that evidence.
#[test]
fn verified_pass_exit_reuses_only_current_walks() -> IrResult<()> {
    use crate::verifier::MODULE_WALKS;
    let start = MODULE_WALKS.get();
    let module = Module::dynamic("walks")?.verify()?;
    let module = module.into_pass_token();
    module.core_ref().begin_semantic_edit()?.complete();
    module.as_view().verify_for_pass()?;
    assert_eq!(MODULE_WALKS.get(), start + 2);
    let module = module.verify()?;
    assert_eq!(MODULE_WALKS.get(), start + 2);
    let module = module.unverify().verify()?;
    assert_eq!(MODULE_WALKS.get(), start + 3);
    let module = module.into_pass_token();
    module.core_ref().begin_semantic_edit()?.complete();
    let module = module.verify()?;
    assert_eq!(MODULE_WALKS.get(), start + 4);
    module.verify_borrowed()?;
    assert_eq!(MODULE_WALKS.get(), start + 5);

    let mut module = module.into_pass_token();
    let mut key = module.layout_token();
    let ir = key.module();
    let id = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    ir.as_view().verify_for_pass()?;
    let _entry = ir.resolve(id)?.append_basic_block(&mut key, "unfinished")?;
    assert!(matches!(
        module.verify(),
        Err(IrError::VerifierFailure {
            rule: crate::VerifierRule::MissingTerminator,
            ..
        })
    ));
    assert_eq!(MODULE_WALKS.get(), start + 7);
    Ok(())
}

/// llvmkit-specific. LLVM ConstantArray::get may add an operand use without
/// any CFG change. A repeated lookup of the same array adds no new use.
#[test]
fn verifier_witness_includes_constant_users() -> IrResult<()> {
    use crate::verifier::MODULE_WALKS;
    let mut module = Module::dynamic("constant-users")?
        .verify()?
        .into_pass_token();
    let start = MODULE_WALKS.get();
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.array_type_n::<i32, 1>();
    assert!(ir.as_view().verified_for_pass());
    let _ = ty.const_array(key.constants(), [7i32])?;
    assert!(!ir.as_view().verified_for_pass());
    ir.as_view().verify_for_pass()?;
    assert_eq!(MODULE_WALKS.get(), start + 1);
    let _ = ty.const_array(key.constants(), [7i32])?;
    assert!(ir.as_view().verified_for_pass());
    let module = module.verify()?;
    assert_eq!(MODULE_WALKS.get(), start + 1);
    let mut module = module.into_pass_token();
    let mut key = module.layout_token();
    let _ = key
        .module()
        .array_type_n::<i32, 1>()
        .const_array(key.constants(), [8i32])?;
    let _ = module.verify()?;
    assert_eq!(MODULE_WALKS.get(), start + 2);
    Ok(())
}

/// llvmkit-specific interruption of GlobalAlias::setAliasee
/// (llvm/lib/IR/Globals.cpp) during Use::set. A saved list retains
/// membership, but even indirect pointer queries must stop at the alias.
#[test]
fn interrupted_alias_refuses_fresh_membership_and_target_reads() -> IrResult<()> {
    use crate::{pointer_base_with_constant_offset, underlying_object};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut module = Module::dynamic("alias-interruption")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    assert!(ir.global_empty()?);
    assert!(ir.alias_empty()?);
    let old = ir.resolve(layout.globals().add_global("old", 1_i32)?)?;
    let new = ir.resolve(layout.globals().add_global("new", 2_i32)?)?;
    let id = layout
        .globals()
        .alias_builder("a", ir.i32_type(), old)
        .linkage(Linkage::Internal)
        .build()?;
    let alias = ir.resolve(id)?;
    let mut saved = ir.as_view().aliases()?;
    layout
        .globals()
        .alias_builder("later", ir.i32_type(), new)
        .build()?;
    assert_eq!(ir.as_view().aliases()?.len(), 2);
    assert!(!ir.global_empty()?);
    assert!(!ir.alias_empty()?);
    assert_eq!(alias.aliasee()?, old.as_constant());
    assert_eq!(
        ir.as_view()
            .aliases()?
            .next()
            .unwrap()
            .aliasee()?
            .as_erased()
            .id(),
        old.as_erased().id()
    );
    let pointer = alias.as_erased();
    let data_layout = ir.data_layout();
    assert_eq!(underlying_object(pointer, 1), old.as_erased());
    assert_eq!(
        pointer_base_with_constant_offset(pointer, &data_layout, false),
        (old.as_erased(), 0)
    );
    assert!(old.as_erased().has_one_use()?);
    let mut edit = layout.globals().edit_alias(id)?;
    let slot = new.as_erased().slot_trusting_same_module();
    let held = ir.core_ref().context().use_list_of(slot).borrow();
    let result = catch_unwind(AssertUnwindSafe(|| edit.set_aliasee(new)));
    drop(held);
    assert!(result.is_err());
    assert_eq!(old.as_erased().stored_use_count(), 0);
    assert!(matches!(
        old.as_erased().num_uses(),
        Err(IrError::MutationInterrupted)
    ));
    let previous = saved.next_back().expect("saved alias");
    assert_eq!(previous.name().as_deref(), Some("a"));
    assert_eq!(saved.len(), 0);
    assert!(format!("{alias}").contains("@old"));
    assert_eq!(underlying_object(pointer, 1), pointer);
    assert_eq!(
        pointer_base_with_constant_offset(pointer, &data_layout, false),
        (pointer, 0)
    );
    assert!(matches!(
        ir.global_empty(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ir.alias_empty(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ir.as_view().aliases(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(alias.aliasee(), Err(IrError::MutationInterrupted)));
    assert!(matches!(
        previous.aliasee(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        edit.set_aliasee(old),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific interruption of GlobalIFunc::setResolver
/// (llvm/include/llvm/IR/GlobalIFunc.h) during Use::set. A retained
/// resolver view cannot be renewed from a partially rewritten field.
#[test]
fn interrupted_ifunc_refuses_fresh_membership_and_resolver_reads() -> IrResult<()> {
    use crate::IrBuilder;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut module = Module::dynamic("ifunc-interruption")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    assert!(ir.ifunc_empty()?);
    let pointer = ir.ptr_type_in::<0>();
    let signature = ir.function_type_no_parameters(pointer)?;
    let old = layout
        .globals()
        .add_function_dyn("old", signature, Linkage::Internal)?;
    let new = layout
        .globals()
        .add_function_dyn("new", signature, Linkage::Internal)?;
    for function in [old, new] {
        let entry = ir
            .resolve(function)?
            .append_basic_block(&mut layout, "entry")?;
        IrBuilder::at_end(&mut layout, entry)?.ret(pointer.const_null())?;
    }
    let old = ir.resolve(old)?.as_global_constant_ptr();
    let new = ir.resolve(new)?.as_global_constant_ptr();
    let ty = ir.function_type_no_parameters(ir.void_type())?;
    let id = layout.globals().ifunc_builder("i", ty, old).build()?;
    let ifunc = ir.resolve(id)?;
    let mut saved = ir.as_view().ifuncs()?;
    layout.globals().ifunc_builder("later", ty, new).build()?;
    assert_eq!(ir.as_view().ifuncs()?.len(), 2);
    assert!(!ir.ifunc_empty()?);
    assert_eq!(ifunc.resolver()?, old);
    assert_eq!(
        ir.as_view()
            .ifuncs()?
            .next()
            .unwrap()
            .resolver()?
            .as_erased()
            .id(),
        old.as_erased().id()
    );
    assert!(old.as_erased().has_one_use()?);
    ir.verify_borrowed()?;
    let mut edit = layout.globals().edit_ifunc(id)?;
    let slot = new.as_erased().slot_trusting_same_module();
    let held = ir.core_ref().context().use_list_of(slot).borrow();
    let result = catch_unwind(AssertUnwindSafe(|| edit.set_resolver(new)));
    drop(held);
    assert!(result.is_err());
    assert_eq!(old.as_erased().stored_use_count(), 0);
    assert!(matches!(
        old.as_erased().num_uses(),
        Err(IrError::MutationInterrupted)
    ));
    let previous = saved.next_back().expect("saved ifunc");
    assert_eq!(previous.name().as_deref(), Some("i"));
    assert_eq!(saved.len(), 0);
    assert!(format!("{ifunc}").contains("@old"));
    assert!(matches!(
        ir.ifunc_empty(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ir.as_view().ifuncs(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        ifunc.resolver(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        previous.resolver(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        edit.set_resolver(old),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}
