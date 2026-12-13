//! Admission of types carried by unattached attribute lists.

use llvmkit_ir::{
    ApInt, AttrIndex, AttrKind, Attribute, AttributeStorage, CallAttributeData, CallInst,
    CallSiteConfig, Dyn, DynBrand, IrBuilder, IrError, IrResult, Linkage, Module, Type,
};

fn byval(ty: Type<'_, DynBrand>) -> AttributeStorage {
    let mut attrs = AttributeStorage::new();
    attrs.add(
        AttrIndex::Param(0),
        Attribute::type_attr(AttrKind::ByVal, ty).unwrap(),
    );
    attrs
}

fn range(ty: Type<'_, DynBrand>, index: AttrIndex) -> AttributeStorage {
    let mut attrs = AttributeStorage::new();
    attrs.add(
        index,
        Attribute::range(ty, ApInt::zero(8), ApInt::from_words(8, &[42])).unwrap(),
    );
    attrs
}

/// llvmkit-specific. LLVM unittests/IR/AttributesTest.cpp HasParentContext and
/// StringRepresentation use LLVMContext and type pointers. Dynamic modules
/// can assign equal slot numbers to types that have distinct identities.
#[test]
fn typed_lists_keep_the_owner_of_each_remaining_entry() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let right = Module::dynamic("right")?;
    let mut layout = left.layout_token();
    let ir = layout.module();
    let local = ir.i8_type().as_type();
    let foreign = right.i8_type().as_type();
    let local_byval = byval(local);
    let foreign_byval = byval(foreign);
    assert_eq!(local_byval, byval(local));
    assert_ne!(local_byval, foreign_byval);
    assert!(!local_byval.has_same_attributes(&foreign_byval));
    assert_ne!(
        range(local, AttrIndex::Return),
        range(foreign, AttrIndex::Return)
    );

    let signature = ir.function_type(local, [ir.ptr_type_in::<0>().as_type()])?;
    let mut attrs = local_byval.clone();
    attrs.merge_from(&range(foreign, AttrIndex::Return));
    let before = ir.to_string();
    assert!(matches!(
        layout
            .globals()
            .function_builder::<Dyn, _>("f", signature)
            .attribute_storage(attrs.clone())
            .build(),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        layout
            .globals()
            .function_builder::<Dyn, _>("f", signature)
            .attribute(
                AttrIndex::Param(0),
                Attribute::type_attr(AttrKind::ByVal, foreign).unwrap()
            )
            .build(),
        Err(IrError::ForeignType)
    ));
    assert_eq!(before, ir.to_string());

    attrs.remove(AttrIndex::Return, AttrKind::Range);
    assert_eq!(attrs, local_byval);
    attrs.merge_from(&foreign_byval);
    attrs.merge_from(&local_byval);
    attrs.merge_from(&range(local, AttrIndex::Return));
    layout
        .globals()
        .function_builder::<Dyn, _>("f", signature)
        .attribute_storage(attrs)
        .build()?;
    let text = ir.to_string();
    assert!(
        text.contains("range(i8 0, 42) i8 @f(ptr byval(i8)"),
        "{text}"
    );
    Ok(())
}

/// llvmkit-specific. LLVM unittests/IR/AttributesTest.cpp HasParentContext and
/// ConstantRangeAttributeCAPI exercise context identity and range bounds.
/// No call or callee use may be published on attribute admission failure.
#[test]
fn call_builders_check_inline_lists_before_publication() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let right = Module::dynamic("right")?;
    let mut layout = left.layout_token();
    let ir = layout.module();
    let local = ir.i8_type().as_type();
    let foreign = right.i8_type().as_type();
    let callee = layout
        .globals()
        .add_typed_function::<i8, (i8,), _>("callee", Linkage::External)?;
    let caller = layout
        .globals()
        .add_typed_function::<i8, (), _>("caller", Linkage::External)?;
    let entry = ir
        .resolve(caller)?
        .append_basic_block(&mut layout, "entry")?;
    let arg = ir.i8_type().const_int(7u8);
    let target = ir.resolve(callee)?.as_function();
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let before = ir.to_string();
    for attrs in [
        CallAttributeData::new(
            range(foreign, AttrIndex::Return),
            Box::new([]),
            AttributeStorage::new(),
        ),
        CallAttributeData::new(
            AttributeStorage::new(),
            Box::new([range(foreign, AttrIndex::Param(0))]),
            AttributeStorage::new(),
        ),
        CallAttributeData::new(AttributeStorage::new(), Box::new([]), byval(foreign)),
    ] {
        assert!(matches!(
            builder.call_with_config(
                callee,
                (arg,),
                CallSiteConfig::new("x").attrs(attrs.clone())
            ),
            Err(IrError::ForeignType)
        ));
        assert!(matches!(
            builder
                .typed_call_builder(callee, (arg,))
                .call_attributes(attrs.clone())
                .build(),
            Err(IrError::ForeignType)
        ));
        assert!(matches!(
            builder
                .call_builder(target)
                .arg(arg)
                .call_attributes(attrs)
                .build(),
            Err(IrError::ForeignType)
        ));
        assert_eq!(ir.to_string(), before);
        assert!(!target.as_erased().has_uses()?);
    }

    let attrs = CallAttributeData::new(
        range(local, AttrIndex::Return),
        Box::new([]),
        AttributeStorage::new(),
    );
    let call = builder.call_with_config(callee, (arg,), CallSiteConfig::new("x").attrs(attrs))?;
    builder.ret(ir.resolve(call)?.result())?;
    assert_eq!(target.as_erased().num_uses()?, 1);
    let text = ir.to_string();
    assert!(
        text.contains("call range(i8 0, 42) i8 @callee(i8 7)"),
        "{text}"
    );
    let replacement = CallAttributeData::new(
        range(foreign, AttrIndex::Return),
        Box::new([]),
        AttributeStorage::new(),
    );
    assert!(matches!(
        ir.resolve(call)?
            .as_call_inst()
            .set_attributes(&mut layout, replacement.clone()),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        CallInst::<Dyn, _>::create_detached(
            &mut layout,
            target.signature(),
            target.as_erased(),
            [arg],
            CallSiteConfig::new("detached").attrs(replacement),
        ),
        Err(IrError::ForeignType)
    ));
    assert_eq!(text, ir.to_string());
    assert_eq!(target.as_erased().num_uses()?, 1);
    Ok(())
}

/// llvmkit-specific. LLVM unittests/IR/AttributesTest.cpp HasParentContext
/// compares the identity of an attribute list with its context. A rejected
/// replacement here must also preserve the previous function and group lists.
#[test]
fn replacing_function_or_group_attributes_requires_the_destination_owner() -> IrResult<()> {
    let mut left = Module::dynamic("left")?;
    let right = Module::dynamic("right")?;
    let mut layout = left.layout_token();
    let ir = layout.module();
    let local = ir.i8_type().as_type();
    let foreign = right.i8_type().as_type();
    let function = layout
        .globals()
        .add_typed_function::<i8, (), _>("f", Linkage::External)?
        .as_function();
    layout
        .globals()
        .edit_function(function)?
        .set_attributes(range(local, AttrIndex::Return))?;
    let mut group = AttributeStorage::new();
    group.add(
        AttrIndex::Function,
        Attribute::<DynBrand>::string("owner", "first"),
    );
    layout.set_attribute_group(7, group.clone())?;

    let before = ir.to_string();
    assert!(matches!(
        layout
            .globals()
            .edit_function(function)?
            .set_attributes(range(foreign, AttrIndex::Return)),
        Err(IrError::ForeignType)
    ));
    assert!(matches!(
        layout.set_attribute_group(7, byval(foreign)),
        Err(IrError::ForeignType)
    ));
    assert_eq!(ir.attribute_group(7)?, Some(group));
    assert_eq!(ir.to_string(), before);

    layout
        .globals()
        .edit_function(function)?
        .set_attributes(AttributeStorage::new())?;
    layout.set_attribute_group(7, AttributeStorage::new())?;
    assert!(ir.attribute_group(7)?.unwrap().is_empty());
    assert!(!ir.to_string().contains("range("));
    Ok(())
}
