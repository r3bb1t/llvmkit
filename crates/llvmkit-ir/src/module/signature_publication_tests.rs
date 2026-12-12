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

/// llvmkit-specific. LLVM Function::Function takes a ready FunctionType.
/// Registration of an identified return type cannot spend the last
/// revision needed to create the requested function.
#[test]
fn typed_declarations_check_capacity_before_registering_the_return_type() -> IrResult<()> {
    for varargs in [false, true] {
        let mut module = Module::dynamic("return-type");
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
    let mut module = Module::dynamic("nested-layouts");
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

/// llvmkit-specific. Like BasicBlock::Create with IRBuilderBase::CreatePHI,
/// a typed block needs its name and a publication after its parameter types.
#[test]
fn typed_block_refuses_before_registering_a_parameter_type() -> IrResult<()> {
    let mut module = Module::dynamic("block-types");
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
    assert_eq!(f.basic_blocks().len(), 0);
    assert_eq!(core.edit_revision.get(), u64::MAX - 1);
    core.require_coherent()
}

/// llvmkit-specific. IRBuilderBase::CreateAlloca and CreateLoad require
/// a ready type. A rejected instruction cannot spend the last revision
/// on an implicit layout.
#[test]
fn typed_memory_checks_publication_before_registering_the_layout() -> IrResult<()> {
    let mut module = Module::dynamic("typed-memory");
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
        builder.load_from(ptr).typed::<Leaf>(""),
        Err(IrError::EditRevisionExhausted)
    ));
    assert!(ir.named_struct("Container").is_none());
    assert!(ir.named_struct("Leaf").is_none());
    assert_eq!(core.context().value_count(), count);
    assert_eq!(core.edit_revision.get(), u64::MAX - 1);
    builder.typed_alloca::<Other, _>("")?;
    assert_eq!(core.edit_revision.get(), u64::MAX);
    assert_eq!(builder.into_insert_block().instructions().count(), 2);
    core.require_coherent()
}

/// llvmkit-specific. A raw identified body has no schema witness yet.
/// A refused instruction must leave StructType::setName available.
#[test]
fn refused_typed_alloca_does_not_hold_an_existing_body() -> IrResult<()> {
    let mut module = Module::dynamic("schema-hold");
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
    let mut module = Module::dynamic("parameter-hold");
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
    assert_eq!(f.basic_blocks().len(), 0);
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

    let mut module = Module::dynamic("interrupted-types");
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
