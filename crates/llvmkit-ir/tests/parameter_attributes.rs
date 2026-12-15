//! AsmWriter coverage for parameter / return attribute slots, plus
//! the typed `i32` IrBuilder.
//!
//! ## Upstream provenance
//!
//! Mirrors `unittests/IR/AttributesTest.cpp` (`TEST(Attributes, AddAttributes)`,
//! `TEST(Attributes, OverflowGet)`) for the AttrKind plumbing, with AsmWriter
//! print-form locked against `test/Assembler/2008-09-29-RetAttr.ll` and
//! related `test/Assembler/*-attr*.ll` fixtures. Per-test citations below.

use llvmkit_ir::{
    AttrIndex, AttrKind, Attribute, AttributeFlagError, IntValue, IrBuilder, IrError, Linkage,
    ParameterAttributeFlag, ReturnAttributeFlag, StrBoolAttrKind, module_new,
};

/// llvmkit-specific reader-layer check with `Attribute::getValueAsBool`
/// (`lib/IR/Attributes.cpp`) as the functional reference: a `StrBoolAttr`
/// string attribute reads `Some(true)` exactly when its value text is
/// `"true"` (upstream asserts the stored text is `""`, `"false"`, or
/// `"true"`), and an absent attribute reads `None` (upstream folds absence
/// into `false`; the `Option` keeps it distinguishable). No upstream
/// unittest drives `getValueAsBool` directly.
#[test]
fn str_bool_attribute_reads_true_false_and_absent() -> Result<(), IrError> {
    let mut m_owner = module_new!("p")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let fn_ty = m.function_type_no_parameters(m.void_type())?;
    let f = m_layout
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;

    assert_eq!(
        m.resolve(f)?
            .str_bool_attribute(StrBoolAttrKind::NoNansFpMath),
        None,
        "absent attribute must read None, not false"
    );

    let mut edit = m_layout.globals().edit_function(f)?;
    edit.set_string_attribute(AttrIndex::Function, "no-nans-fp-math", "true")?;
    edit.set_string_attribute(AttrIndex::Function, "no-jump-tables", "false")?;
    // Empty text is one of the three states upstream's assert admits; it is
    // not `"true"`, so it reads `false`.
    edit.set_string_attribute(AttrIndex::Function, "use-sample-profile", "")?;

    assert_eq!(
        m.resolve(f)?
            .str_bool_attribute(StrBoolAttrKind::NoNansFpMath),
        Some(true)
    );
    assert_eq!(
        m.resolve(f)?
            .str_bool_attribute(StrBoolAttrKind::NoJumpTables),
        Some(false)
    );
    assert_eq!(
        m.resolve(f)?
            .str_bool_attribute(StrBoolAttrKind::UseSampleProfile),
        Some(false)
    );
    Ok(())
}

/// Mirrors `test/Assembler/2008-09-29-RetAttr.ll` for return-attribute
/// print form, with the AttrKind plumbing from
/// `unittests/IR/AttributesTest.cpp::TEST(Attributes, AddAttributes)`.
#[test]
fn function_with_noundef_param_and_return() -> Result<(), IrError> {
    let mut module = module_new!("p")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .function_builder::<i32, _>("identity", fn_ty)
        .linkage(Linkage::External)
        .return_attribute(ReturnAttributeFlag::NO_UNDEF)
        .param_attribute(0, ParameterAttributeFlag::NO_UNDEF)
        .param_name(0, "x")
        .build()?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    b.ret(x)?;

    let text = format!("{m}");
    let expected = "; ModuleID = 'p'\n\
        \n\
        define noundef i32 @identity(i32 noundef %x) {\n\
        entry:\n\
        \x20\x20ret i32 %x\n\
        }\n";
    assert_eq!(text, expected, "got:\n{text}");
    Ok(())
}

/// llvmkit-specific flag admission over the payload and attachment categories
/// declared in `llvm/include/llvm/IR/Attributes.td`.
#[test]
fn function_attribute_flags_admit_exact_flag_and_site_categories() {
    assert_eq!(
        ReturnAttributeFlag::try_from(AttrKind::NoUndef),
        Ok(ReturnAttributeFlag::NO_UNDEF)
    );
    assert_eq!(
        ParameterAttributeFlag::try_from(AttrKind::NoUndef),
        Ok(ParameterAttributeFlag::NO_UNDEF)
    );
    assert_eq!(
        ReturnAttributeFlag::try_from(AttrKind::ReadOnly),
        Err(AttributeFlagError::WrongAttachment {
            kind: AttrKind::ReadOnly,
            attachment: "return values",
        })
    );
    assert_eq!(
        ParameterAttributeFlag::try_from(AttrKind::NoInline),
        Err(AttributeFlagError::WrongAttachment {
            kind: AttrKind::NoInline,
            attachment: "parameters",
        })
    );
    assert_eq!(
        ReturnAttributeFlag::try_from(AttrKind::Alignment),
        Err(AttributeFlagError::RequiresPayload(AttrKind::Alignment))
    );
    assert_eq!(
        ParameterAttributeFlag::try_from(AttrKind::ByVal),
        Err(AttributeFlagError::RequiresPayload(AttrKind::ByVal))
    );
    assert_eq!(
        ParameterAttributeFlag::try_from(AttrKind::Captures),
        Err(AttributeFlagError::RequiresPayload(AttrKind::Captures))
    );
    assert!(Attribute::<llvmkit_ir::DynBrand>::enum_attr(AttrKind::Captures).is_none());
}

/// llvmkit-specific publication preflight for the argument slots paired with
/// signature parameters in `llvm/lib/IR/Verifier.cpp::Verifier::verifyFunctionAttrs`.
#[test]
fn nonexistent_parameter_attribute_does_not_publish_function() -> Result<(), IrError> {
    let mut module = module_new!("attributes")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let signature = ir.function_type_no_parameters(ir.i32_type())?;
    let before = ir.to_string();
    assert!(matches!(
        key.globals()
            .function_builder::<i32, _>("bad", signature)
            .param_attribute(0, ParameterAttributeFlag::NO_UNDEF)
            .build(),
        Err(IrError::ArgumentIndexOutOfRange { index: 0, count: 0 })
    ));
    assert_eq!(ir.to_string(), before);
    Ok(())
}

/// Mirrors `unittests/IR/AttributesTest.cpp::TEST(Attributes, AddAttributes)`
/// for the param-index `Attribute::get` path, asserting AsmWriter print form
/// (`zeroext` keyword) defined in `lib/IR/AsmWriter.cpp`.
#[test]
fn attribute_added_via_attribute_method_path() -> Result<(), IrError> {
    let mut module = module_new!("p")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .function_builder::<i32, _>("zext_arg", fn_ty)
        .attribute(
            AttrIndex::Param(0),
            Attribute::enum_attr(AttrKind::Zext).expect("enum"),
        )
        .param_name(0, "n")
        .build()?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<i32>(&mut key).position_at_end(entry)?;
    let n: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    b.ret(n)?;

    let text = format!("{m}");
    assert!(
        text.contains("define i32 @zext_arg(i32 zeroext %n)"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific encoding check for `llvm/include/llvm/Support/ModRef.h::MemoryEffectsBase`.
#[test]
fn memory_class_encoding() {
    use llvmkit_ir::{MemoryClass, MemoryEffects, ModRefInfo};

    for (index, class) in [
        MemoryClass::ArgMem,
        MemoryClass::InaccessibleMem,
        MemoryClass::ErrnoMem,
        MemoryClass::Other,
        MemoryClass::TargetMem0,
        MemoryClass::TargetMem1,
    ]
    .into_iter()
    .enumerate()
    {
        for (effect, bits) in [(ModRefInfo::Ref, 1), (ModRefInfo::Mod, 2)] {
            let effects = MemoryEffects::none().with_mod_ref(class, effect);
            assert_eq!(effects.mod_ref(class), effect);
            assert_eq!(effects.to_int_value(), bits << (index * 2));
        }
    }
    assert_eq!(MemoryEffects::none().to_int_value(), 0);
    assert_eq!(MemoryEffects::unknown().to_int_value(), 0xfff);
}

/// llvmkit-specific check of `llvm/lib/IR/Attributes.cpp::AttributeList::removeAttributeAtIndex`.
#[test]
fn removing_the_only_memory_attribute_leaves_no_required_index() {
    use llvmkit_ir::{AttributeStorage, DynBrand, MemoryEffects};

    let mut expected = AttributeStorage::new();
    expected.add(
        AttrIndex::Function,
        Attribute::<DynBrand>::memory(MemoryEffects::none()),
    );
    expected.remove(AttrIndex::Function, AttrKind::Memory);
    assert!(expected.is_subset_of(&AttributeStorage::new()));
}
