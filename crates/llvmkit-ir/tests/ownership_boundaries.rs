//! Admission and verification at the M5 ownership boundary.

use llvmkit_ir::{
    BlockError, BuilderError, IntValue, IrBuilder, IrError, IrResult, Linkage, MetadataKind,
    Module, NoFolder,
};

/// LLVM unittests/IR/VerifierTest.cpp, VerifierTest.CrossFunctionRef.
#[test]
fn cross_function_instruction() -> IrResult<()> {
    let mut module = Module::dynamic("M")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let signature = ir.function_type(
        ir.void_type(),
        std::iter::empty::<llvmkit_ir::Type<'_, _>>(),
    )?;
    let first = layout
        .globals()
        .add_function_dyn("foo1", signature, Linkage::External)?;
    let second = layout
        .globals()
        .add_function_dyn("foo2", signature, Linkage::External)?;
    let entry = ir
        .resolve(first)?
        .append_basic_block(&mut layout, "entry")?;
    let other = ir
        .resolve(second)?
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let address = builder.alloca_in::<0, _, _>(ir.i32_type(), "alloca")?;
    builder.ret_void()?;
    let builder = IrBuilder::at_end(&mut layout, other)?;
    builder.store(ir.i32_type().const_zero(), address)?;
    builder.ret_void()?;
    let error = module.verify_borrowed().unwrap_err();
    assert!(
        matches!(error, IrError::VerifierFailure { ref message, .. }
        if message.starts_with("Referring to an instruction in another function!")),
        "{error}"
    );
    Ok(())
}

/// LLVM Verifier::visitInstruction checks argument membership separately
/// from dominance. CrossFunctionRef only exercises the instruction case.
#[test]
fn cross_function_argument() -> IrResult<()> {
    let mut module = Module::dynamic("M")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let signature = ir.function_type(integer, [integer.as_type()])?;
    let first = layout
        .globals()
        .add_function_dyn("foo1", signature, Linkage::External)?;
    let second = layout
        .globals()
        .add_function_dyn("foo2", signature, Linkage::External)?;
    let input = ir.resolve(first)?.param(0)?.as_erased();
    // An expression must not disguise a function-local definition as
    // a universally available constant. LLVM ConstantExpr::get requires
    // Constant operands even when the physical types happen to agree.
    let invalid = layout.constants().constant_expr(
        integer.as_type(),
        llvmkit_ir::ConstantExprOpcode::Add,
        [input, integer.const_int(1).as_erased()],
        [],
        [],
        llvmkit_ir::ConstantExprFlags::none(),
    );
    assert!(matches!(
        invalid,
        Err(IrError::Constant(
            llvmkit_ir::ConstantError::NonConstantOperand
        ))
    ));
    assert!(!input.has_uses()?);
    let entry = ir
        .resolve(first)?
        .append_basic_block(&mut layout, "entry")?;
    IrBuilder::at_end(&mut layout, entry)?.ret(input)?;
    let other = ir
        .resolve(second)?
        .append_basic_block(&mut layout, "entry")?;
    IrBuilder::at_end(&mut layout, other)?.ret(input)?;
    let error = module.verify_borrowed().unwrap_err();
    assert!(
        matches!(error, IrError::VerifierFailure { ref message, .. }
        if message.starts_with("Referring to an argument in another function!")),
        "{error}"
    );
    Ok(())
}

/// llvmkit-specific analogue of LLParser::PerFunctionState::getVal.
/// A parser sentinel is legal during construction but has no definition.
#[test]
fn placeholder_has_no_protected_availability() -> IrResult<()> {
    let mut module = Module::dynamic("incomplete")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let signature = ir.function_type(integer, std::iter::empty::<llvmkit_ir::Type<'_, _>>())?;
    let function = layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let placeholder = layout
        .constants()
        .forward_ref_value_placeholder(integer.as_type())?;
    let id = IntValue::<i32, _>::try_from(placeholder.as_value())?.id();
    let mut builder = IrBuilder::at_end(&mut layout, entry)?;
    assert!(matches!(
        builder.with_position(|position| position.available_value(id).map(|_| ())),
        Err(IrError::Builder(BuilderError::OperandUnavailable))
    ));
    builder.ret(placeholder.as_value())?;
    assert!(matches!(
        module.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    Ok(())
}

/// llvmkit-specific. LLVM Verifier::visitConstantExprsRecursively walks
/// instruction constants. A retired parser sentinel can remain in an
/// unreferenced constant after Value::replaceAllUsesWith.
#[test]
fn unresolved_nested_instruction_constant() -> IrResult<()> {
    let mut module = Module::dynamic("nested")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let pair = ir.array_type_n::<i32, 2>();
    let signature = ir.function_type(
        pair.as_type(),
        std::iter::empty::<llvmkit_ir::Type<'_, _>>(),
    )?;
    let function = layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let placeholder = layout
        .constants()
        .forward_ref_value_placeholder(integer.as_type())?;
    let data = pair.const_array(
        layout.constants(),
        [placeholder.as_constant(), integer.const_int(7).into()],
    )?;
    IrBuilder::with_folder(&mut layout, NoFolder)
        .try_position_at_end(entry)?
        .ret(data)?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    placeholder.replace_all_uses_with(&mut layout, integer.const_int(5).as_erased())?;
    module.verify().map(|_| ())
}

/// LLVM LLParser::parseDebugRecord models a direct ValueAsMetadata.
/// A parser sentinel cannot escape through this llvmkit-specific edge.
#[test]
fn unresolved_debug_operand_requires_resolution() -> IrResult<()> {
    use llvmkit_ir::metadata::{
        DebugMetadataOperand, DebugRecord, DebugVariableRecord, DebugVariableRecordKind, MetadataId,
    };
    let mut module = Module::dynamic("debug")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let (_, ret) = IrBuilder::at_end(&mut key, entry)?.ret_void()?;
    let pending = key
        .constants()
        .forward_ref_value_placeholder(ir.i32_type().as_type())?;
    let md = key.metadata_tuple(Vec::<MetadataId<_>>::new())?;
    let record = DebugRecord::Variable(DebugVariableRecord::new(
        DebugVariableRecordKind::Value,
        DebugMetadataOperand::Value(pending.as_value().id()),
        key.metadata_string("pending")?,
        md,
        md,
    ));
    key.push_instruction_debug_record(ret.to_erased().id(), record)?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    pending.replace_all_uses_with(&mut key, ir.i32_type().const_zero().as_erased())?;
    ir.verify_borrowed()?;
    // Verifier::visitValueAsMetadata rejects a metadata-to-value cycle.
    let wrapped = key.metadata_as_value(md)?;
    key.metadata_set(md, MetadataKind::Constant(wrapped.id()))?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::VerifierFailure {
            rule: llvmkit_ir::VerifierRule::MetadataValueRoundTrip,
            ..
        })
    ));
    key.metadata_set(md, MetadataKind::Null)?;
    module.verify().map(|_| ())
}

/// LLVM Instruction::removeFromParent vs Instruction::eraseFromParent.
/// A storable ID and its previously issued views are llvmkit-specific.
#[test]
fn erased_and_detached_identities() -> IrResult<()> {
    let mut module = Module::dynamic("identity")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.resolve(f)?;
    let (param,) = view.params();
    let entry = view.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let id = builder.int_add(param, 1i32, "temporary")?;
    let old = ir.resolve(id)?;
    let erased = old.as_erased().id();
    let mut prior_users = param.as_erased().users()?;
    assert_eq!(prior_users.len(), 1);
    let (instruction, cursor) =
        llvmkit_ir::iter::BlockCursor::at_start(builder.into_insert_block())
            .step()
            .expect("emitted temporary");
    let block = cursor.into_block();
    let detached = instruction.detach_from_parent(&mut key)?;
    assert_eq!(old.as_erased().num_uses()?, 0);
    assert!(ir.try_view(id).is_some());
    let mut builder = IrBuilder::at_end(&mut key, block)?;
    assert!(matches!(
        builder.with_position(|p| p.available_value(id).map(|_| ())),
        Err(IrError::Builder(BuilderError::OperandUnavailable))
    ));
    let block = builder.into_insert_block();
    let placed = detached.append_to(&mut key, &block)?;
    placed.erase_from_parent(&mut key)?;
    assert!(ir.try_view(id).is_none());
    assert!(matches!(ir.resolve(id), Err(IrError::ErasedValueId)));
    assert!(matches!(
        ir.as_view().resolve(erased),
        Err(IrError::ErasedValueId)
    ));
    assert!(ir.as_view().try_view(erased).is_none());
    let stale_value = old.as_erased();
    assert!(matches!(stale_value.users(), Err(IrError::ErasedValueId)));
    assert!(matches!(
        stale_value.num_uses(),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        stale_value.has_uses(),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        stale_value.has_one_use(),
        Err(IrError::ErasedValueId)
    ));
    assert_eq!(param.as_erased().users()?.len(), 0);
    let former_user = prior_users.next().expect("prior snapshot contains add");
    assert_eq!(former_user.to_erased().id(), erased);
    drop(prior_users);
    let original = MetadataKind::ArgList {
        arguments: vec![param.as_erased().id()],
    };
    let node = key.metadata_node(original)?;
    let count = ir.metadata_count()?;
    assert!(matches!(
        key.metadata_node(MetadataKind::Constant(erased)),
        Err(IrError::ErasedValueId)
    ));
    assert_eq!(ir.metadata_count()?, count);
    assert!(matches!(
        key.metadata_set(
            node,
            MetadataKind::ArgList {
                arguments: vec![param.as_erased().id(), erased],
            }
        ),
        Err(IrError::ErasedValueId)
    ));
    assert!(
        matches!(ir.metadata_get(node), Some(MetadataKind::ArgList { arguments }) if arguments == [param.as_erased().id()])
    );
    assert_eq!(param.as_erased().num_uses()?, 1);
    let builder = IrBuilder::at_end(&mut key, block)?;
    assert!(builder.try_view(id).is_none());
    assert!(matches!(builder.resolve(id), Err(IrError::ErasedValueId)));
    assert!(builder.int_add(id, 1i32, "stale-id").is_err());
    assert!(builder.int_add(old, 1i32, "stale-view").is_err());
    let new = builder.int_add(param, 2i32, "temporary")?;
    assert_eq!(builder.resolve(new)?.id(), new);
    assert_ne!(id, new);
    assert!(builder.try_view(id).is_none());
    builder.ret(new)?;
    module.verify().map(|_| ())
}

/// LLVM Verifier::visitInstruction and Verifier::verifyDominatesUse.
/// A PHI use is on a predecessor edge in the receiving function.
#[test]
fn foreign_argument_on_phi_edge() -> IrResult<()> {
    let mut module = Module::dynamic("phi")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let ty = ir.i32_type();
    let signature = ir.function_type(ty, [ty.as_type()])?;
    let first = key
        .globals()
        .add_function_dyn("first", signature, Linkage::External)?;
    let second = key
        .globals()
        .add_function_dyn("second", signature, Linkage::External)?;
    let input = IntValue::<i32, _>::try_from(ir.resolve(first)?.param(0)?.as_erased())?;
    let second = ir.resolve(second)?;
    let entry = second.append_basic_block(&mut key, "entry")?;
    let entry_id = entry.id();
    let join = second.append_basic_block(&mut key, "join")?;
    let mut builder = IrBuilder::at_end(&mut key, entry)?;
    assert!(matches!(
        builder.with_position(|position| position.available_value(input.id()).map(|_| ())),
        Err(IrError::Builder(BuilderError::OperandUnavailable))
    ));
    builder.br(join.id())?;
    // The parser bridge can construct unverified IR for the verifier. The
    // block-argument builder now refuses this operand before publication.
    let builder = IrBuilder::at_end(&mut key, join)?;
    let phi = builder.int_phi_dyn(ty.as_dyn(), "incoming")?;
    builder.phi_add_incoming_from_value(phi, input, entry_id)?;
    builder.ret(ir.resolve(phi)?.as_int_value())?;
    assert!(matches!(
        module.verify_borrowed(),
        Err(IrError::VerifierFailure {
            rule: llvmkit_ir::VerifierRule::ForeignFunctionOperand,
            ..
        })
    ));
    Ok(())
}

/// LLVM Value::~Value requires an empty use list. A failed public erase
/// must leave the attached definition and its user intact.
#[test]
fn erase_requires_retargeting_uses() -> IrResult<()> {
    let mut module = Module::dynamic("live")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.resolve(f)?;
    let (param,) = view.params();
    let entry = view.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let id = builder.int_add(param, 1i32, "live")?;
    let user = builder.int_add(id, 1i32, "user")?;
    let (instruction, cursor) =
        llvmkit_ir::iter::BlockCursor::at_start(builder.into_insert_block())
            .step()
            .expect("definition");
    let before = ir.to_string();
    assert!(instruction.erase_from_parent(&mut key).is_err());
    assert_eq!(before, ir.to_string());
    assert!(ir.try_view(id).is_some());
    IrBuilder::at_end(&mut key, cursor.into_block())?.ret(user)?;
    module.verify().map(|_| ())
}

/// LLVM DIArgList::handleChangedOperand and ValueAsMetadata::handleRAUW.
/// Every argument tracks the replaced value, including duplicate uses.
#[test]
fn metadata_tracks_all_occurrences() -> IrResult<()> {
    let mut owner = Module::dynamic("metadata")?;
    let mut key = owner.layout_token();
    let module = key.module();
    let placeholder = key
        .constants()
        .forward_ref_value_placeholder(module.i32_type().as_type())?;
    let before = placeholder.as_value().id();
    let constant = module.i32_type().const_int(42).as_erased();
    let after = constant.id();
    let node = key.metadata_node(MetadataKind::ArgList {
        arguments: vec![before, after, before],
    })?;
    placeholder.replace_all_uses_with(&mut key, constant)?;
    assert!(
        matches!(module.metadata_get(node), Some(MetadataKind::ArgList { arguments }) if arguments == [after, after, after])
    );
    assert_eq!(constant.num_uses()?, 3);
    key.metadata_set(node, MetadataKind::Null)?;
    assert!(!constant.has_uses()?);
    Ok(())
}

/// LLVM Verifier::visitValueAsMetadata and visitDIArgList. A shared
/// metadata node cannot borrow membership from a previous user.
#[test]
fn debug_argument_membership_is_per_function() -> IrResult<()> {
    use llvmkit_ir::metadata::{
        DebugMetadataOperand, DebugRecord, DebugVariableRecord, DebugVariableRecordKind, MetadataId,
    };
    let mut module = Module::dynamic("debug-membership")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (i32,), _>("f", Linkage::External)?;
    let g = key
        .globals()
        .add_typed_function::<(), (i32,), _>("g", Linkage::External)?;
    let (local,) = ir.resolve(f)?.params();
    let args = key.metadata_node(MetadataKind::ArgList {
        arguments: vec![local.as_erased().id()],
    })?;
    let md = key.metadata_tuple(Vec::<MetadataId<_>>::new())?;
    let record = DebugRecord::Variable(DebugVariableRecord::new(
        DebugVariableRecordKind::Value,
        DebugMetadataOperand::Metadata(args),
        key.metadata_string("local")?,
        md,
        md,
    ));
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let (_, ret) = IrBuilder::at_end(&mut key, entry)?.ret_void()?;
    key.push_instruction_debug_record(ret.to_erased().id(), record.clone())?;
    ir.verify_borrowed()?;
    let entry = ir.resolve(g)?.append_basic_block(&mut key, "entry")?;
    let (_, ret) = IrBuilder::at_end(&mut key, entry)?.ret_void()?;
    key.push_instruction_debug_record(ret.to_erased().id(), record)?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::VerifierFailure {
            rule: llvmkit_ir::VerifierRule::ForeignFunctionOperand,
            ..
        })
    ));
    Ok(())
}

/// LLVM Verifier::visitMDNode permits cycles. The forward-reference leaf
/// behind a constant in such a cycle is specific to llvmkit.
#[test]
fn cyclic_metadata_reaches_nested_constant() -> IrResult<()> {
    // Exercise both the inline visit set and sparse slots. Both must
    // follow the cycle through to the unresolved operand.
    for padding in [0, 63, 64, 257] {
        check_metadata_cycle(padding)?;
    }
    Ok(())
}

fn check_metadata_cycle(padding: usize) -> IrResult<()> {
    let mut module = Module::dynamic("debug-cycle")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut key, "entry")?;
    let (_, ret) = IrBuilder::at_end(&mut key, entry)?.ret_void()?;
    let pending = key
        .constants()
        .forward_ref_value_placeholder(ir.i32_type().as_type())?;
    let aggregate = ir
        .array_type_n::<i32, 1>()
        .const_array(key.constants(), [pending.as_constant()])?;
    for _ in 0..padding {
        key.metadata_node(MetadataKind::Null)?;
    }
    let constant = key.metadata_constant(aggregate)?;
    let cycle = key.metadata_reserve()?;
    key.metadata_set(
        cycle,
        MetadataKind::Tuple {
            distinct: true,
            operands: vec![cycle, constant],
        },
    )?;
    key.set_instruction_metadata(
        ret.to_erased().id(),
        llvmkit_ir::MetadataAttachmentKind::Custom("test".into()),
        cycle,
    )?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    pending.replace_all_uses_with(&mut key, ir.i32_type().const_zero().as_erased())?;
    module.verify().map(|_| ())
}

/// llvmkit-specific. LLVM IRBuilderBase::CreateBr takes block pointers.
/// A saved typed edge carries slots from the target's module, which may
/// have more values than the module receiving the edge.
#[test]
fn typed_edges_admit_the_target_before_using_its_slots() -> IrResult<()> {
    let mut other = Module::dynamic("other")?;
    let mut foreign = other.layout_token();
    let source = foreign.module();
    let f = foreign
        .globals()
        .add_typed_function::<i32, (), _>("other", Linkage::External)?;
    let (remote, _) = IrBuilder::new_for::<i32>(&mut foreign)
        .append_block_typed::<(i32,), _, _>(source.resolve(f.as_function())?, "remote")?;
    for i in 1..=32 {
        let _ = source.i32_type().const_int(i);
    }
    let first = remote.call((42i32,));
    let second = remote.call((43i32,));

    let mut module = Module::dynamic("local")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let g = key
        .globals()
        .add_typed_function::<i32, (), _>("local", Linkage::External)?;
    let view = ir.resolve(g.as_function())?;
    let entry = view.append_basic_block(&mut key, "entry")?;
    let other_entry = view.append_basic_block(&mut key, "other_entry")?;
    let (head, _) =
        IrBuilder::new_for::<i32>(&mut key).append_block_typed::<(i32,), _, _>(view, "head")?;
    let local_edge = head.call((1i32,));
    let original = ir.to_string();
    assert!(matches!(
        IrBuilder::at_end(&mut key, entry)?.br_call(first),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        IrBuilder::at_end(&mut key, other_entry)?.cond_br_call(true, local_edge, second),
        Err(IrError::ForeignValueId)
    ));
    assert_eq!(ir.to_string(), original);
    Ok(())
}

/// llvmkit-specific retained edge. LLVM PHINode::addIncoming assumes a
/// live operand. Erasing an argument after lowering invalidates the edge.
#[test]
fn erased_edge_argument_is_rejected_before_seeding_either_arm() -> IrResult<()> {
    let mut module = Module::dynamic("retained")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.resolve(f)?;
    let (param,) = view.params();
    let entry = view.append_basic_block(&mut key, "entry")?;
    let blocks = IrBuilder::new_for::<i32>(&mut key);
    let (head, _) = blocks.append_block_typed::<(i32,), _, _>(view.as_function(), "head")?;
    let (tail, _) = blocks.append_block_typed::<(i32,), _, _>(view.as_function(), "tail")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let temp = builder.int_add(param, 1i32, "temp")?;
    let valid = head.call((param,));
    let stale = tail.call((temp,));
    let (inst, cursor) = llvmkit_ir::iter::BlockCursor::at_start(builder.into_insert_block())
        .step()
        .expect("emitted temporary");
    inst.erase_from_parent(&mut key)?;
    let before = ir.to_string();
    assert!(matches!(
        IrBuilder::at_end(&mut key, cursor.into_block())?.cond_br_call(true, valid, stale),
        Err(IrError::ErasedValueId)
    ));
    assert_eq!(ir.to_string(), before);
    assert!(!param.as_erased().has_uses()?);
    Ok(())
}

/// LLVM Verifier::visitTerminator. The unconsumed handle establishes its
/// original state, but an independent BlockId can finish the same block.
#[test]
fn retained_open_blocks_cannot_reopen_after_termination_by_id() -> IrResult<()> {
    let mut module = llvmkit_ir::module_new!("retained")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let handle = ir.resolve(function)?;
    let entry = handle.append_basic_block(&mut layout, "entry")?;
    let other = handle.append_basic_block(&mut layout, "other")?;
    for block in [entry.id(), other.id()] {
        IrBuilder::new_for::<()>(&mut layout)
            .position_at_end_dyn(block)?
            .ret_void()?;
    }
    let before = ir.to_string();
    assert!(matches!(
        IrBuilder::at_end(&mut layout, entry),
        Err(IrError::Builder(BuilderError::PositionAfterTerminator))
    ));
    assert!(matches!(
        IrBuilder::new_for::<()>(&mut layout).position_at_end(other),
        Err(IrError::Builder(BuilderError::PositionAfterTerminator))
    ));
    assert_eq!(before, ir.to_string());
    ir.verify_borrowed()
}

/// LLVM lib/IR/Verifier.cpp, Verifier::visitReturnInst. Category admission
/// does not establish exact equality with the function signature.
#[test]
fn erased_return_categories_preserve_exact_signature() -> IrResult<()> {
    use llvmkit_ir::{FloatDyn, FloatValue, IntDyn};

    let mut module = Module::dynamic("returns")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let integer = ir.function_type(ir.i32_type(), [ir.i64_type().as_type()])?;
    let float = ir.function_type(ir.f32_type(), [ir.f64_type().as_type()])?;
    let one = layout
        .globals()
        .add_function_dyn("integer", integer, Linkage::External)?;
    let two = layout
        .globals()
        .add_function_dyn("float", float, Linkage::External)?;
    let one = ir.resolve(one)?.with_return_marker::<IntDyn>()?;
    let two = ir.resolve(two)?.with_return_marker::<FloatDyn>()?;
    let integer = IntValue::<IntDyn, _>::try_from(one.param(0)?.as_erased())?;
    let float = FloatValue::<FloatDyn, _>::try_from(two.param(0)?.as_erased())?;
    let start = one.append_basic_block(&mut layout, "entry")?;
    let other = two.append_basic_block(&mut layout, "entry")?;
    assert!(matches!(
        IrBuilder::at_end(&mut layout, start)?.ret(integer),
        Err(IrError::ReturnTypeMismatch { .. })
    ));
    assert!(matches!(
        IrBuilder::at_end(&mut layout, other)?.ret(float),
        Err(IrError::ReturnTypeMismatch { .. })
    ));
    assert!(!integer.as_erased().has_uses()?);
    assert!(!float.as_erased().has_uses()?);
    Ok(())
}

/// LLVM's `Verifier::visitInstruction` checks local operands belong to the
/// same function. The block-argument API must refuse a known contradiction
/// before publishing any incoming PHI operands, including an earlier arm.
#[test]
fn seeded_edges_reject_known_foreign_function_membership_before_either_arm() -> IrResult<()> {
    let mut module = Module::dynamic("seeded-edge-membership")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let g = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("g", Linkage::External)?;
    let f = ir.resolve(f)?;
    let g = ir.resolve(g)?;
    let (param,) = f.params();
    let (foreign_param,) = g.params();
    let entry = f.append_basic_block(&mut key, "entry")?;
    let entry_id = entry.id();
    let blocks = IrBuilder::new_for::<i32>(&mut key);
    let (local, _) = blocks.append_block_typed::<(i32,), _, _>(f.as_function(), "local")?;
    let (foreign, _) = blocks.append_block_typed::<(i32,), _, _>(g.as_function(), "foreign")?;
    let local_call = local.call((param,));
    let foreign_call = foreign.call((param,));
    let before = ir.to_string();

    assert!(matches!(
        IrBuilder::at_end(&mut key, entry)?.cond_br_call(true, local_call, foreign_call),
        Err(IrError::Block(BlockError::BlockNotInFunction))
    ));
    assert_eq!(ir.to_string(), before);
    assert!(!param.as_erased().has_uses()?);

    let builder = IrBuilder::new_for::<i32>(&mut key).position_at_end_dyn(entry_id)?;
    assert!(matches!(
        builder.br_with_args(local.id(), &[foreign_param.as_erased()]),
        Err(IrError::Block(BlockError::BlockNotInFunction))
    ));
    assert_eq!(ir.to_string(), before);
    assert!(!foreign_param.as_erased().has_uses()?);
    Ok(())
}

/// LLVM's LLParser uses placeholders which may become local operands after
/// construction. A seeded edge can publish a pending value without
/// establishing verified membership or availability.
#[test]
fn seeded_edges_keep_ordinary_forward_values_until_resolution() -> IrResult<()> {
    let mut module = Module::dynamic("seeded-edge-forward")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let f = ir.resolve(f)?;
    let (param,) = f.params();
    let entry = f.append_basic_block(&mut key, "entry")?;
    let (target, (phi,)) = IrBuilder::new_for::<i32>(&mut key)
        .append_block_typed::<(i32,), _, _>(f.as_function(), "target")?;
    let pending = key
        .constants()
        .forward_ref_value_placeholder(ir.i32_type().as_type())?;

    IrBuilder::at_end(&mut key, entry)?.br_with_args(target.id(), &[pending.as_value()])?;
    IrBuilder::at_end(&mut key, target)?.ret(phi)?;
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    pending.replace_all_uses_with(&mut key, param.as_erased())?;
    module.verify().map(|_| ())
}
