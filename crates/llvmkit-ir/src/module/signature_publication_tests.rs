//! Admission for the separate schema and value publications of one operation.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, crate::IrStruct)]
#[llvmkit(crate = crate)]
struct Leaf {}

#[derive(PartialEq, crate::IrStruct)]
#[llvmkit(crate = crate)]
struct Container {
    leaf: Leaf,
    // This reuse occurs while registering the containing layout.
    same: Leaf,
}

#[derive(crate::IrStruct)]
#[llvmkit(crate = crate)]
struct Other {}

/// LLVM's `ConstantFoldBinaryInstruction` reassociates scalar additions and
/// lowers symbolic i1 addition to Xor. The protected builder must publish
/// those constant users even with no remaining body revision.
#[test]
fn protected_add_folds_symbolic_operands_at_body_revision_exhaustion() -> IrResult<()> {
    use crate::{ConstantExprFlags, ConstantExprOpcode, ConstantKind, IntValue, PublicationError};

    let mut module = Module::dynamic("protected-add-revisions")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let global = layout.globals().add_global("symbol", 0i64)?;
    let pointer = ir.resolve(global)?.as_global_constant_ptr();
    let symbol = layout.constants().constant_expr(
        ir.i64_type().as_type(),
        ConstantExprOpcode::PtrToInt,
        [pointer.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let flag = layout.constants().constant_expr(
        ir.bool_type().as_type(),
        ConstantExprOpcode::PtrToInt,
        [pointer.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let symbol_id = IntValue::<i64, _>::try_from(symbol)?.id();
    let flag_id = IntValue::<bool, _>::try_from(flag)?.id();
    let seven = IntValue::<i64, _>::try_from(ir.i64_type().const_int(7i64).as_erased())?
        .id()
        .as_dyn();
    let f = layout
        .globals()
        .add_typed_function::<(), (i64,), _>("f", Linkage::External)?;
    let f = ir.resolve(f)?;
    let (param,) = f.params();
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let mut builder = crate::IrBuilder::at_end(&mut layout, entry)?;
    let core = ir.core_ref();
    core.edit_revision.set(u64::MAX);
    let before = ir.as_view().analysis_revision();
    let symbol_uses = symbol.as_erased().num_uses()?;
    let (sum, parity) = builder.with_position(|emit| {
        let param = emit.available_value(param.id())?;
        let symbol = emit.available_value(symbol_id)?;
        let flag = emit.available_value(flag_id)?;
        let count = core.context().value_count();
        core.with_assembly_observation(|| {
            assert!(matches!(
                emit.int_add(param, 21i64),
                Err(PublicationError::PrintingAssembly)
            ));
            assert!(matches!(
                emit.int_add(symbol, 22i64),
                Err(PublicationError::PrintingAssembly)
            ));
            Ok(())
        })
        .expect("assertions write no assembly");
        assert!(matches!(
            emit.int_add(param, 23i64),
            Err(PublicationError::RevisionExhausted)
        ));
        assert_eq!(core.context().value_count(), count);
        assert!(before == ir.as_view().analysis_revision());

        let wrapping = emit.int_add(i64::MAX, 1u64)?;
        assert_eq!(
            emit.resolve(wrapping.id())?.as_erased().id(),
            ir.i64_type().const_int(i64::MIN).as_erased().id()
        );
        assert!(before == ir.as_view().analysis_revision());
        let first = emit.int_add(symbol, 3i64)?;
        let sum = emit.int_add(first, 5u64)?;
        let parity = emit.int_add(flag, true)?;
        Ok((sum.id(), parity.id()))
    })?;
    assert_eq!(core.edit_revision.get(), u64::MAX);
    assert!(before != ir.as_view().analysis_revision());
    assert_eq!(symbol.as_erased().num_uses()?, symbol_uses + 2);
    assert_eq!(sum, builder.int_add(symbol_id, 8i64, "folded")?);
    let parity = crate::Constant::try_from(ir.resolve(parity)?.as_erased())?;
    assert!(matches!(
        parity.kind(),
        ConstantKind::Expr(ConstantExprOpcode::Xor)
    ));
    let before_dynamic = ir.as_view().analysis_revision();
    let dynamic = builder.with_position(|emit| {
        let pair = emit.admit_integer_pair(
            emit.available_value(symbol_id.as_dyn())?,
            emit.available_value(seven)?,
        )?;
        Ok(emit.int_add_pair(pair)?.rhs().id())
    })?;
    assert_eq!(core.edit_revision.get(), u64::MAX);
    assert!(before_dynamic != ir.as_view().analysis_revision());
    assert_eq!(symbol.as_erased().num_uses()?, symbol_uses + 3);
    assert_eq!(
        dynamic,
        builder.int_add(symbol_id, 7i64, "folded")?.as_dyn()
    );
    assert_eq!(builder.into_insert_block().instruction_count()?, 0);
    Ok(())
}

/// llvmkit-specific. An admitted stack layout can be reused. A published
/// analysis identity ends first-write revision reuse, even in one writer.
#[test]
fn protected_stack_reuses_layout_and_checks_each_publication() -> IrResult<()> {
    let mut module = Module::dynamic("stack-writer")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
    let mut b = crate::IrBuilder::at_end(&mut layout, entry)?;
    let core = ir.core_ref();
    b.with_position(|emit| {
        let schema = emit.admit_alloca::<Container>()?;
        core.edit_revision.set(u64::MAX - 1);
        emit.alloca(schema)?;
        assert_eq!(core.edit_revision.get(), u64::MAX);
        emit.alloca(schema)?;
        let revision = ir.as_view().analysis_revision();
        assert!(matches!(
            emit.alloca(schema),
            Err(crate::PublicationError::RevisionExhausted)
        ));
        assert!(ir.as_view().matches_analysis_revision(revision));
        Ok(())
    })?;
    assert!(ir.named_struct("Container").is_some());
    assert_eq!(b.insert_block().instruction_count()?, 2);
    core.require_coherent()
}

/// llvmkit-specific. A field GEP is a separate publication, even after
/// allocation has established the source layout and availability.
#[test]
fn protected_stack_field_refuses_an_exhausted_revision_before_publication() -> IrResult<()> {
    let mut module = Module::dynamic("stack-field-revision")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let mut b = crate::IrBuilder::at_end(&mut key, entry)?;
    let core = ir.core_ref();
    b.with_position(|emit| {
        let schema = emit.admit_alloca::<Container>()?;
        core.edit_revision.set(u64::MAX - 1);
        let stack = emit.alloca(schema)?;
        emit.field_gep(stack, ContainerFields::LEAF)?;
        let revision = ir.as_view().analysis_revision();
        let stack_view = emit.resolve(stack.id())?;
        assert_eq!(stack_view.as_erased().num_uses()?, 1);
        assert!(matches!(
            emit.field_gep(stack, ContainerFields::SAME),
            Err(crate::PublicationError::RevisionExhausted)
        ));
        assert_eq!(stack_view.as_erased().num_uses()?, 1);
        assert!(ir.as_view().matches_analysis_revision(revision));
        Ok(())
    })?;
    assert_eq!(b.insert_block().instruction_count()?, 2);
    core.require_coherent()
}

/// llvmkit-specific. Refusal of the store precedes even scalar literal
/// interning. Earlier publication in this position remains visible.
#[test]
fn protected_literal_store_refuses_before_interning() -> IrResult<()> {
    let mut module = Module::dynamic("literal-store-revision")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let mut builder = crate::IrBuilder::at_end(&mut key, entry)?;
    let core = ir.core_ref();
    builder.with_position(|emit| {
        let schema = emit.admit_alloca::<i64>()?;
        core.edit_revision.set(u64::MAX - 1);
        let address = emit.alloca(schema)?;
        emit.store(1i64, address)?;
        let revision = ir.as_view().analysis_revision();
        let value_count = core.context().value_count();
        assert!(matches!(
            emit.store(42i64, address),
            Err(crate::PublicationError::RevisionExhausted)
        ));
        assert_eq!(core.context().value_count(), value_count);
        assert!(ir.as_view().matches_analysis_revision(revision));
        Ok(())
    })?;
    assert_eq!(builder.insert_block().instruction_count()?, 2);
    core.require_coherent()
}

/// llvmkit-specific. LLVM Function::Function takes a ready FunctionType.
/// Registration of an identified return type cannot spend the last
/// revision needed to create the requested function.
#[test]
fn typed_declarations_check_capacity_before_registering_the_return_type() -> IrResult<()> {
    for varargs in [false, true] {
        let mut module = Module::dynamic("return-type")?;
        let mut layout = module.layout_token();
        let ir = layout.module();
        let core = ir.core_ref();
        core.edit_revision.set(u64::MAX - 1);
        let before = ir.to_string();
        let result = if varargs {
            layout
                .globals()
                .add_typed_varargs_function::<Leaf, (), _>("f", Linkage::External)
                .map(|_| ())
        } else {
            layout
                .globals()
                .add_typed_function::<Leaf, (), _>("f", Linkage::External)
                .map(|_| ())
        };
        assert!(matches!(result, Err(IrError::EditRevisionExhausted)));
        assert!(ir.named_struct("Leaf").is_none());
        assert_eq!(core.edit_revision.get(), u64::MAX - 1);
        assert!(ir.function_dyn("f").is_none());
        assert_eq!(ir.to_string(), before);
        layout
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        core.require_coherent()?;
    }
    Ok(())
}

/// llvmkit-specific. LLVM StructType::create and setBodyOrError are
/// separate from FunctionType::get. Nested layouts share their parent's
/// publication. A repeated parameter type is a lookup.
#[test]
fn signature_preflight_counts_new_top_level_registrations_only() -> IrResult<()> {
    let mut module = Module::dynamic("nested-layouts")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let core = ir.core_ref();
    core.edit_revision.set(u64::MAX - 1);
    assert!(matches!(
        layout
            .types()
            .typed_varargs_function_type::<Container, (Leaf, Other)>(),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(ir.named_struct("Container").is_none());
    assert!(ir.named_struct("Leaf").is_none());
    assert!(ir.named_struct("Other").is_none());
    assert_eq!(core.edit_revision.get(), u64::MAX - 1);
    layout
        .types()
        .typed_function_type::<Container, (Leaf, Leaf)>()?;
    assert_eq!(core.edit_revision.get(), u64::MAX);
    assert!(!ir.named_struct("Container").unwrap().is_opaque());
    assert!(!ir.named_struct("Leaf").unwrap().is_opaque());
    layout
        .types()
        .typed_function_type::<Container, (Leaf, Leaf)>()?;
    core.require_coherent()
}

/// llvmkit-specific. The nested body already matches, so the parent
/// registration is the first edit in StructType::setBodyOrError. Refusal
/// must leave StructType::setName available on that child.
#[test]
fn exhausted_parent_registration_leaves_the_child_renameable() -> IrResult<()> {
    let mut module = Module::dynamic("child")?;
    let mut layout = module.layout_token();
    let owner = layout.module();
    let child = layout.types().get_or_insert_named_struct("Leaf")?;
    layout
        .types()
        .set_struct_body_dyn(child, std::iter::empty::<Type<'_, DynBrand>>(), false)?;
    owner.core_ref().edit_revision.set(u64::MAX);
    assert!(matches!(
        layout.types().get_or_insert_struct_of::<Container>(),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(owner.named_struct("Container").is_none());
    // A rename still reaches publication admission. A held name would
    // already have failed with SchemaStructNameNotSettable.
    assert!(matches!(
        layout.types().set_struct_name(child, "Available"),
        Err(IrError::EditRevisionExhausted)
    ));
    owner.core_ref().require_coherent()
}

/// llvmkit-specific. IRBuilderBase::CreateExtractValue can emit a field
/// read from a raw argument. Refusing its result name leaves no schema
/// witness that could prevent StructType::setName.
#[test]
fn refused_field_extraction_leaves_the_field_type_renameable() -> IrResult<()> {
    let mut module = Module::dynamic("field-name")?;
    let mut layout = module.layout_token();
    let owner = layout.module();
    let child = layout.types().get_or_insert_named_struct("Leaf")?;
    layout
        .types()
        .set_struct_body_dyn(child, std::iter::empty::<Type<'_, DynBrand>>(), false)?;
    let container = layout.types().get_or_insert_named_struct("Container")?;
    layout
        .types()
        .set_struct_body_dyn(container, [child, child], false)?;
    let signature = owner.function_type(owner.void_type(), [container.as_type()])?;
    let id = layout
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let function = owner.resolve(id)?;
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let builder = crate::IrBuilder::at_end(&mut layout, entry)?;
    let argument = function.param(0)?;
    assert!(matches!(
        builder.extract_field::<Container, Leaf, _, _>(argument, 0, "bad\0field"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert!(!argument.as_erased().has_uses()?);
    builder.ret_void()?;
    layout.types().set_struct_name(child, "Available")?;
    assert_eq!(child.name(), Some("Available"));
    owner.verify_borrowed()
}

struct NameCallback<F>(F);

impl<F: Fn()> AsRef<str> for NameCallback<F> {
    fn as_ref(&self) -> &str {
        (self.0)();
        "result"
    }
}

/// llvmkit-specific. ConstantFolder::FoldGEP declines a nonconstant
/// pointer or index. Only the emitted path needs a name and a separate
/// revision after registering its source type.
#[test]
fn typed_gep_preflights_emission_and_leaves_folded_names_unused() -> IrResult<()> {
    let mut module = Module::dynamic("gep")?;
    let mut layout = module.layout_token();
    let owner = layout.module();
    let id = layout
        .globals()
        .add_typed_function::<(), (i32,), _>("f", Linkage::External)?;
    let function = owner.resolve(id)?;
    let (index,) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let builder = crate::IrBuilder::at_end(&mut layout, entry)?;
    let slot = owner
        .resolve(builder.alloca(owner.i32_type(), "slot")?)?
        .with_pointee::<Container>();
    let null = crate::PointerValue::<crate::Space<0>, _>::try_from(
        owner.ptr_type_in::<0>().const_null().as_erased(),
    )?
    .with_pointee::<Container>();
    let core = owner.core_ref();
    let before = core.edit_revision.get();
    assert!(matches!(
        builder.field_gep(slot, ContainerFields::LEAF, "bad\0field"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert!(matches!(
        builder.element_gep(null, index, "bad\0index"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert!(owner.named_struct("Container").is_none());
    assert!(owner.named_struct("Leaf").is_none());
    assert_eq!(core.edit_revision.get(), before);
    core.edit_revision.set(u64::MAX - 1);
    assert!(matches!(
        builder.inbounds_element_gep(slot, 1_i32, "index"),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(owner.named_struct("Container").is_none());
    assert_eq!(core.edit_revision.get(), u64::MAX - 1);
    let folded = builder.field_gep(
        null,
        ContainerFields::LEAF,
        NameCallback(|| panic!("a folded GEP has no result name")),
    )?;
    assert_eq!(folded.as_pointer_value(), null.as_pointer_value());
    assert_eq!(
        folded.access_type(),
        owner.named_struct("Leaf").unwrap().as_type()
    );
    assert!(owner.named_struct("Container").is_some());
    assert_eq!(core.edit_revision.get(), u64::MAX);
    assert_eq!(builder.into_insert_block().instructions()?.count(), 1);
    core.require_coherent()
}

/// llvmkit-specific. NoFolder::FoldGEP always requests insertion. The
/// result name can itself emit an instruction through the same builder.
#[test]
fn typed_gep_accounts_for_a_reentrant_name_before_registering_types() -> IrResult<()> {
    let mut module = Module::dynamic("reentrant-gep")?;
    let mut layout = module.layout_token();
    let owner = layout.module();
    let id = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = owner
        .resolve(id)?
        .append_basic_block(&mut layout, "entry")?;
    let builder =
        crate::IrBuilder::with_folder(&mut layout, crate::NoFolder).try_position_at_end(entry)?;
    let null = crate::PointerValue::<crate::Space<0>, _>::try_from(
        owner.ptr_type_in::<0>().const_null().as_erased(),
    )?
    .with_pointee::<Container>();
    let core = owner.core_ref();
    core.edit_revision.set(u64::MAX - 2);
    let name = NameCallback(|| {
        builder
            .alloca(owner.i32_type(), "nested")
            .expect("nested edit");
    });
    assert!(matches!(
        builder.element_gep(null, 0_i32, name),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(owner.named_struct("Container").is_none());
    assert!(owner.named_struct("Leaf").is_none());
    assert_eq!(core.edit_revision.get(), u64::MAX - 1);
    assert_eq!(builder.into_insert_block().instructions()?.count(), 1);
    core.require_coherent()
}

/// llvmkit-specific. Like BasicBlock::Create with IRBuilderBase::CreatePHI,
/// a typed block needs its name and a publication after its parameter types.
#[test]
fn typed_block_refuses_before_registering_a_parameter_type() -> IrResult<()> {
    let mut module = Module::dynamic("block-types")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let id = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let f = ir.resolve(id.as_function())?;
    let builder = crate::IrBuilder::new_for::<()>(&mut layout);
    assert!(matches!(
        builder.append_block_typed::<(Leaf,), _, _>(f, "bad\0name"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert!(ir.named_struct("Leaf").is_none());
    let core = ir.core_ref();
    core.edit_revision.set(u64::MAX - 1);
    assert!(matches!(
        builder.append_block_typed::<(Leaf,), _, _>(f, "head"),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(ir.named_struct("Leaf").is_none());
    assert_eq!(f.basic_blocks()?.len(), 0);
    assert_eq!(core.edit_revision.get(), u64::MAX - 1);
    core.require_coherent()
}

/// llvmkit-specific. IRBuilderBase::CreateAlloca and CreateLoad require
/// a ready type. A rejected instruction cannot spend the last revision
/// on an implicit layout.
#[test]
fn typed_memory_checks_publication_before_registering_the_layout() -> IrResult<()> {
    let mut module = Module::dynamic("typed-memory")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    layout.types().get_or_insert_struct_of::<Other>()?;
    let id = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(id)?.append_basic_block(&mut layout, "entry")?;
    let builder = crate::IrBuilder::at_end(&mut layout, entry)?;
    let slot = builder.typed_alloca::<i64, _>("slot")?;
    let ptr = slot.as_pointer_value().with_pointee::<Leaf>();
    let core = ir.core_ref();
    let count = core.context().value_count();
    core.edit_revision.set(u64::MAX - 1);
    assert!(matches!(
        builder.typed_alloca::<Container, _>(""),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(ir.named_struct("Container").is_none());
    assert!(ir.named_struct("Leaf").is_none());
    assert!(matches!(
        builder.typed_load(ptr, ""),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(matches!(
        builder.typed_load_with_align(ptr, crate::Align::ONE, ""),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(matches!(
        builder.load_from(ptr.as_pointer_value()).typed::<Leaf>(""),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(ir.named_struct("Container").is_none());
    assert!(ir.named_struct("Leaf").is_none());
    assert_eq!(core.context().value_count(), count);
    assert_eq!(core.edit_revision.get(), u64::MAX - 1);
    builder.typed_alloca::<Other, _>("")?;
    assert_eq!(core.edit_revision.get(), u64::MAX);
    assert_eq!(builder.into_insert_block().instructions()?.count(), 2);
    core.require_coherent()
}

/// llvmkit-specific. A raw identified body has no schema witness yet.
/// A refused instruction must leave StructType::setName available.
#[test]
fn refused_typed_alloca_does_not_hold_an_existing_body() -> IrResult<()> {
    let mut module = Module::dynamic("schema-hold")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let raw = layout.types().get_or_insert_named_struct("Leaf")?;
    layout.types().set_struct_body_dyn(
        raw,
        std::iter::empty::<crate::Type<'_, crate::DynBrand>>(),
        false,
    )?;
    let id = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(id)?.append_basic_block(&mut layout, "entry")?;
    let builder = crate::IrBuilder::at_end(&mut layout, entry)?;
    let before = ir.core_ref().edit_revision.get();
    assert!(matches!(
        builder.typed_alloca::<Leaf, _>("bad\0name"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert!(matches!(
        builder.typed_alloca::<Other, _>("bad\0name"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert!(ir.named_struct("Other").is_none());
    assert_eq!(ir.core_ref().edit_revision.get(), before);
    builder.ret_void()?;
    layout.types().set_struct_name(raw, "Renamed")?;
    assert_eq!(raw.name(), Some("Renamed"));
    ir.core_ref().require_coherent()
}

/// llvmkit-specific. A typed block with a rejected name cannot permanently
/// bind a matching StructType to the parameter schema.
#[test]
fn rejected_typed_block_keeps_the_parameter_type_renameable() -> IrResult<()> {
    let mut module = Module::dynamic("parameter-hold")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let raw = layout.types().get_or_insert_named_struct("Leaf")?;
    layout.types().set_struct_body_dyn(
        raw,
        std::iter::empty::<crate::Type<'_, crate::DynBrand>>(),
        false,
    )?;
    let id = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let f = ir.resolve(id.as_function())?;
    let builder = crate::IrBuilder::new_for::<()>(&mut layout);
    assert!(matches!(
        builder.append_block_typed::<(Leaf,), _, _>(f, "bad\0name"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert_eq!(f.basic_blocks()?.len(), 0);
    layout.types().set_struct_name(raw, "Renamed")?;
    assert_eq!(raw.name(), Some("Renamed"));
    Ok(())
}

/// llvmkit-specific. An unwind inside StructType::setBodyOrError leaves
/// the owner interrupted. A cached type or an unchanged name must not
/// grant a successful writer result on that owner.
#[test]
fn interrupted_type_definition_rejects_cached_writer_requests() -> IrResult<()> {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut module = Module::dynamic("interrupted-types")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let owner = ir.core_ref();
    let mut types = layout.types();
    types.get_or_insert_struct_of::<Leaf>()?;
    let target = types.get_or_insert_named_struct("Target")?;
    let data = owner
        .context()
        .type_data(target.slot_in(owner.id())?)
        .as_struct()
        .unwrap();
    let held = data.body.borrow();
    let result = catch_unwind(AssertUnwindSafe(|| {
        types.set_struct_body_dyn(target, [ir.i32_type()], false)
    }));
    drop(held);
    assert!(result.is_err());
    assert!(matches!(
        types.get_or_insert_named_struct("Target"),
        Err(crate::PublicationError::Interrupted)
    ));
    assert!(matches!(
        types.set_struct_name(target, "Target"),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        types.get_or_insert_struct_of::<Leaf>(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        types.typed_function_type::<Leaf, ()>(),
        Err(IrError::MutationInterrupted)
    ));
    assert!(matches!(
        types.get_or_insert_named_struct("New"),
        Err(crate::PublicationError::Interrupted)
    ));
    assert!(matches!(
        ir.verify_borrowed(),
        Err(IrError::MutationInterrupted)
    ));
    Ok(())
}

/// llvmkit-specific preflight of IRBuilderBase::CreateCall. The failure
/// corresponding to Value::setNameImpl's embedded NUL assertion must
/// precede both creating an identified type and holding an existing name.
#[test]
fn rejected_indirect_call_name_preserves_the_return_schema() -> IrResult<()> {
    let mut module = Module::dynamic("indirect")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let raw = layout.types().get_or_insert_named_struct("Leaf")?;
    layout.types().set_struct_body_dyn(
        raw,
        std::iter::empty::<crate::Type<'_, crate::DynBrand>>(),
        false,
    )?;
    let id = layout
        .globals()
        .add_typed_function::<(), (crate::Ptr,), _>("f", Linkage::External)?;
    let function = ir.resolve(id)?;
    let (callee,) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let builder = crate::IrBuilder::at_end(&mut layout, entry)?;
    let before = ir.core_ref().edit_revision.get();
    assert!(matches!(
        builder.indirect_call::<fn() -> Leaf, _, _, _>(callee, (), "bad\0name"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert!(matches!(
        builder.indirect_call::<fn() -> Other, _, _, _>(callee, (), "bad\0name"),
        Err(IrError::InvalidValueName { .. })
    ));
    assert!(ir.named_struct("Other").is_none());
    assert_eq!(ir.core_ref().edit_revision.get(), before);
    assert!(!callee.as_erased().has_uses()?);
    builder.indirect_call::<fn() -> Other, _, _, _>(callee, (), "result")?;
    assert!(callee.as_erased().has_one_use()?);
    builder.ret_void()?;
    layout.types().set_struct_name(raw, "Renamed")?;
    assert_eq!(raw.name(), Some("Renamed"));
    module.verify().map(|_| ())
}

/// llvmkit-specific. The name conversion for IRBuilderBase::CreateCall
/// can reenter the builder. Preserve that emission and check the space
/// left for the function type and call before registering the schema.
#[test]
fn indirect_call_checks_capacity_after_name_conversion() -> IrResult<()> {
    struct Name<F>(F);
    impl<F: Fn()> AsRef<str> for Name<F> {
        fn as_ref(&self) -> &str {
            (self.0)();
            "result"
        }
    }

    let mut module = Module::dynamic("name").expect("create test module");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let id = layout
        .globals()
        .add_typed_function::<(), (crate::Ptr,), _>("f", Linkage::External)?;
    let function = ir.resolve(id)?;
    let (callee,) = function.params();
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let builder = crate::IrBuilder::at_end(&mut layout, entry)?;
    let core = ir.core_ref();
    core.edit_revision.set(u64::MAX - 2);
    let name = Name(|| {
        builder.typed_alloca::<i32, _>("slot").unwrap();
    });
    assert!(matches!(
        builder.indirect_call::<fn() -> Leaf, _, _, _>(callee, (), name),
        Err(IrError::EditRevisionExhausted)
    ));
    assert_eq!(ir.instruction_count()?, 1);
    assert!(ir.named_struct("Leaf").is_none());
    assert!(!callee.as_erased().has_uses()?);
    assert_eq!(core.edit_revision.get(), u64::MAX - 1);
    builder.ret_void()?;
    core.require_coherent()
}

/// llvmkit-specific. StructType::setBodyOrError takes a type in one
/// context. A registration loan must belong to that same owner, even
/// when both modules share the dynamic brand.
#[test]
fn schema_registration_requires_its_own_writer() -> IrResult<()> {
    let mut source = Module::dynamic("issuer")?;
    let writer = source.layout_token();
    let target = Module::dynamic("target")?;
    let owner = writer.module().core_ref();
    let other = target.core_ref();
    let before = (owner.edit_revision.get(), other.edit_revision.get());
    assert!(matches!(
        crate::SignatureTypes::new(target.capability_ref(), writer.publication_authority()),
        Err(IrError::ForeignLayoutToken)
    ));
    assert!(matches!(
        target
            .capability_ref()
            .mint_layout::<Container>(writer.publication_authority()),
        Err(IrError::ForeignLayoutToken)
    ));
    assert_eq!(
        before,
        (owner.edit_revision.get(), other.edit_revision.get())
    );
    assert!(target.named_struct("Container").is_none());
    assert!(target.named_struct("Leaf").is_none());
    owner.require_coherent()?;
    other.require_coherent()
}
