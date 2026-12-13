//! Forward-reference substrate: the un-uniqued placeholder constant and the
//! RAUW that retires it.
//!
//! **No upstream counterpart** (Doctrine D11). Upstream's forward-reference
//! sentinels are heap objects — `new Argument(Ty)` in
//! `LLParser::PerFunctionState::getVal`, `createGlobalFwdRef` for a
//! `@`-reference — whose distinctness is pointer identity and whose
//! retirement is `Value::replaceAllUsesWith` followed by `deleteValue`.
//! llvmkit has neither raw pointers nor deletion, so the same protocol is
//! rebuilt on an arena slot plus a linear handle. That representation choice
//! is what these tests pin. The *parser behaviour* the sentinels exist for —
//! which `.ll` texts are accepted, and with what diagnostics — is covered by
//! the ported fixtures in `llvmkit-asmparser`.

use llvmkit_ir::{BinaryOpcode, IntBinOpFlags, IrBuilder, IrError, Linkage, NoFolder, module_new};

/// A placeholder standing in an instruction operand is repointed at the real
/// definition when it arrives. This is the shape `%a = add i32 %b, 1` takes
/// when `%b` is defined further down the block: the instruction is built
/// eagerly against the sentinel, exactly as upstream builds it against the
/// `Argument` that `PerFunctionState::getVal` minted.
#[test]
fn rauw_repoints_instruction_operands() -> Result<(), IrError> {
    let mut module = module_new!("fwd-instruction")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let placeholder = key
        .constants()
        .forward_ref_value_placeholder(i32_ty.as_type())?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let sum = b.int_binop_erased(
        BinaryOpcode::Add,
        placeholder.as_value(),
        i32_ty.const_int(1),
        IntBinOpFlags::new(),
        "sum",
    )?;
    assert!(
        format!("{m}").contains("%sum = add i32 <forward reference>, 1"),
        "the unresolved operand must be visible before RAUW:\n{m}"
    );

    let sum_value = b.resolve(sum)?;
    b.ret(sum_value)?;
    placeholder.replace_all_uses_with(&mut key, m.resolve(f)?.param(0)?.as_erased())?;

    assert!(
        format!("{m}").contains("%sum = add i32 %0, 1"),
        "the operand must now name the argument:\n{m}"
    );
    Ok(())
}

/// A placeholder embedded in a *uniqued* constant cannot be rewritten in
/// place without breaking that constant's structural identity, so the
/// aggregate is re-interned and the aggregate's own users are repointed at
/// the new node. Mirrors the `ConstantExpr::getWithOperands` discipline
/// upstream applies when RAUW reaches a constant user.
#[test]
fn rauw_reinterns_constant_users() -> Result<(), IrError> {
    let mut module = module_new!("fwd-constant")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let array_ty = m.array_type_n::<i32, 2>();
    let fn_ty = m.function_type(array_ty.as_type(), [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let placeholder = key
        .constants()
        .forward_ref_value_placeholder(i32_ty.as_type())?;
    let aggregate = array_ty.const_array(
        key.constants(),
        [placeholder.as_constant(), i32_ty.const_int(7).into()],
    )?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    b.ret(aggregate)?;
    assert!(
        format!("{m}").contains("ret [2 x i32] [i32 <forward reference>, i32 7]"),
        "the unresolved element must be visible before RAUW:\n{m}"
    );

    placeholder.replace_all_uses_with(&mut key, i32_ty.const_int(5).as_erased())?;

    assert!(
        format!("{m}").contains("ret [2 x i32] [i32 5, i32 7]"),
        "the return operand must follow the re-interned aggregate:\n{m}"
    );
    assert_eq!(
        array_ty.const_array(key.constants(), [i32_ty.const_int(5), i32_ty.const_int(7)])?,
        array_ty.const_array(key.constants(), [i32_ty.const_int(5), i32_ty.const_int(7)])?,
        "re-interning must not have minted a second node for [5, 7]"
    );
    Ok(())
}

/// The replacement may itself be a user of the placeholder. Upstream reaches
/// this whenever a value forward-references itself —
/// `%x = phi i32 [ 0, %entry ], [ %x, %loop ]`, where `setInstName` RAUWs the
/// sentinel to the very instruction that consumed it. The walker must survive
/// rewriting a use-list entry into a self-reference rather than looping.
#[test]
fn rauw_survives_a_self_reference() -> Result<(), IrError> {
    let mut module = module_new!("fwd-self")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let placeholder = key
        .constants()
        .forward_ref_value_placeholder(i32_ty.as_type())?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let sum = b.int_binop_erased(
        BinaryOpcode::Add,
        placeholder.as_value(),
        i32_ty.const_int(1),
        IntBinOpFlags::new(),
        "sum",
    )?;
    let sum_value = b.resolve(sum)?;
    b.ret(sum_value)?;
    placeholder.replace_all_uses_with(&mut key, sum_value)?;

    assert!(
        format!("{m}").contains("%sum = add i32 %sum, 1"),
        "the instruction must now reference itself:\n{m}"
    );
    Ok(())
}

/// A sentinel carries the type its first use demanded, so resolving it to a
/// definition of a different type is a type error rather than a silent
/// retype. Upstream reports the same disagreement as
/// `instruction forward referenced with type '<T>'`
/// (`PerFunctionState::setInstName`); the parser renders that text on top of
/// this check.
#[test]
fn rauw_rejects_a_type_mismatch() -> Result<(), IrError> {
    let mut m_owner = module_new!("fwd-mismatch")?;
    let mut reference_layout = m_owner.layout_token();
    let m = reference_layout.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let placeholder = reference_layout
        .constants()
        .forward_ref_value_placeholder(i32_ty.as_type())?;
    assert!(
        placeholder
            .replace_all_uses_with(&mut reference_layout, i64_ty.const_int(1).as_erased())
            .is_err(),
        "a differently typed definition must not silently retype the sentinel"
    );
    Ok(())
}

/// A global's initializer is a use. Upstream it is an ordinary `Use` edge on
/// a `GlobalVariable`, which is a `User`, so `getNumUses` counts it and RAUW
/// finds it. llvmkit stores it in a bare `Cell`, so the edge has to be
/// registered explicitly — this is what `ValueUse::GlobalField` exists for.
///
/// No upstream counterpart: upstream gets this for free from `User`, and
/// tests it only indirectly. The nearest observation is
/// `llvm/unittests/IR/ConstantsTest.cpp::TEST(ConstantsTest, UseCounts)`.
#[test]
fn a_global_initializer_is_a_use() -> Result<(), IrError> {
    let mut module = module_new!("global-field-use")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let seven = i32_ty.const_int(7);
    assert_eq!(seven.as_erased().num_uses()?, 0);

    let g = key.globals().add_global("g", seven)?;
    assert_eq!(
        seven.as_erased().num_uses()?,
        1,
        "the initializer edge must be registered at construction"
    );

    let eight = i32_ty.const_int(8);
    key.globals().edit_global(g)?.set_initializer(eight)?;
    assert_eq!(
        seven.as_erased().num_uses()?,
        0,
        "replacing the initializer must retire the old edge"
    );
    assert_eq!(eight.as_erased().num_uses()?, 1);

    key.globals().edit_global(g)?.clear_initializer()?;
    assert_eq!(eight.as_erased().num_uses()?, 0);
    Ok(())
}

/// Because the initializer is a registered use, RAUW reaches it: resolving a
/// forward-referenced global rewrites the initializer cell of every global
/// that named it. This is the edge `@a = global ptr @b` depends on when `@b`
/// is defined further down the file.
///
/// No upstream counterpart at this layer; upstream's `Use` machinery makes it
/// structural.
#[test]
fn rauw_reaches_a_global_initializer() -> Result<(), IrError> {
    let mut module = module_new!("global-field-rauw")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let placeholder = key
        .constants()
        .forward_ref_value_placeholder(ptr_ty.as_type())?;
    let holder = key
        .globals()
        .add_global("holder", placeholder.as_constant())?;

    let target = key
        .globals()
        .add_global("target", m.i32_type().const_int(1))?;
    let target_ptr = m.resolve(target)?.as_global_constant_ptr();
    placeholder.replace_all_uses_with(&mut key, target_ptr.as_erased())?;

    assert_eq!(
        m.resolve(holder)?.initializer()?.map(|c| c.as_erased()),
        Some(target_ptr.as_erased()),
        "the initializer cell must follow the resolution"
    );
    assert!(
        format!("{m}").contains("@holder = global ptr @target"),
        "{m}"
    );
    Ok(())
}

/// The same edge on an alias's aliasee — the field `@a = alias i32, ptr @b`
/// writes, and the one `GlobalEditor::set_aliasee` has to keep honest.
///
/// No upstream counterpart at this layer; see
/// `test/Assembler/2007-09-10-AliasFwdRef.ll` for the parser-level behaviour
/// this enables.
#[test]
fn rauw_reaches_an_alias_target() -> Result<(), IrError> {
    let mut module = module_new!("alias-field-rauw")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let placeholder = key
        .constants()
        .forward_ref_value_placeholder(ptr_ty.as_type())?;
    let alias = key
        .globals()
        .alias_builder("a", i32_ty.as_type(), placeholder.as_constant())
        .build()?;

    let target = key.globals().add_global("target", i32_ty.const_int(1))?;
    let target_ptr = m.resolve(target)?.as_global_constant_ptr();
    placeholder.replace_all_uses_with(&mut key, target_ptr.as_erased())?;

    assert_eq!(
        m.resolve(alias)?.aliasee()?.as_erased(),
        target_ptr.as_erased(),
        "the aliasee cell must follow the resolution"
    );
    Ok(())
}

/// Constants may only be built from constants, so a placeholder that some
/// constant embeds cannot be resolved to an instruction result. Upstream
/// cannot reach this state at all — its function-local sentinel is an
/// `Argument`, which no constant can name — so llvmkit reports it rather
/// than interning a constant with a non-constant operand.
#[test]
fn rauw_inside_a_constant_rejects_a_non_constant_replacement() -> Result<(), IrError> {
    let mut module = module_new!("fwd-constant-mismatch")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let array_ty = m.array_type_n::<i32, 2>();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;

    let placeholder = key
        .constants()
        .forward_ref_value_placeholder(i32_ty.as_type())?;
    let _aggregate = array_ty.const_array(
        key.constants(),
        [placeholder.as_constant(), i32_ty.const_int(7).into()],
    )?;
    // A later direct edge precedes the constant in the use list.
    // Refusal must not change the instruction or lose its reverse edge.
    let pending = placeholder.as_value();
    IrBuilder::at_end(&mut key, entry)?.ret(pending)?;
    let before = m.to_string();
    let argument = m.resolve(f)?.param(0)?.as_erased();
    assert!(
        placeholder
            .replace_all_uses_with(&mut key, argument)
            .is_err(),
        "an argument cannot stand in a constant aggregate"
    );
    assert_eq!(before, m.to_string());
    assert!(!argument.has_uses()?);
    assert!(matches!(
        m.verify_borrowed(),
        Err(IrError::UnresolvedForwardReference)
    ));
    Ok(())
}

/// A placeholder resolved to the other lane of a `ConstantVector` makes the
/// list a splat, and the vector is updated where it stands: its users keep
/// their order. Upstream's `ConstantVector::handleOperandChangeImpl` asks
/// `getImpl`, which answers `nullptr` for `ptr` lanes, so
/// `replaceOperandsInPlace` updates the vector in place (no equal vector
/// exists) and no user moves. llvmkit stores the result as a one-operand
/// splat, so the in-place test must see past the operand count.
///
/// **No upstream counterpart** at this layer (see the module comment).
#[test]
fn a_vector_made_a_splat_by_rauw_keeps_its_users_in_order() -> Result<(), IrError> {
    let mut module = module_new!("fwd-splat")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let target = key
        .globals()
        .add_global("target", m.i32_type().const_int(1))?;
    let target_ptr = m.resolve(target)?.as_global_constant_ptr();
    let placeholder = key
        .constants()
        .forward_ref_value_placeholder(ptr_ty.as_type())?;
    let vector_ty = m.vector_type(ptr_ty.as_type(), llvmkit_ir::lanes::<2>())?;
    let list = vector_ty
        .const_vector(key.constants(), [target_ptr, placeholder.as_constant()])?
        .as_constant();
    let no_params: [llvmkit_ir::Type<'_, _>; 0] = [];
    let fn_ty = m.function_type(vector_ty.as_type(), no_params)?;
    for name in ["first", "second", "third"] {
        let f = key
            .globals()
            .add_function_dyn(name, fn_ty, Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        IrBuilder::with_folder(&mut key, NoFolder)
            .position_at_end(entry)?
            .ret(list)?;
    }
    let before: Vec<_> = list
        .as_erased()
        .users()?
        .map(|user| user.parent())
        .collect::<Result<_, IrError>>()?;

    placeholder.replace_all_uses_with(&mut key, target_ptr.as_erased())?;

    let splat = vector_ty
        .const_splat(key.constants(), target_ptr)?
        .as_constant();
    let after: Vec<_> = splat
        .as_erased()
        .users()?
        .map(|user| user.parent())
        .collect::<Result<_, IrError>>()?;
    assert_eq!(after, before);
    assert!(
        format!("{m}").contains("ret <2 x ptr> <ptr @target, ptr @target>"),
        "{m}"
    );
    Ok(())
}

/// LLVM Value::doRAUW and LLParser::PerFunctionState::setInstName.
/// llvmkit-specific retained IDs must stop resolving after replacement.
#[test]
fn resolving_a_sentinel_retires_nested_constants_and_unused_ids() -> Result<(), IrError> {
    let mut module = module_new!("retire")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let reference = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let old = reference.as_constant();
    let array = ir.array_type_n::<i32, 2>();
    let nested = array
        .const_array(layout.constants(), [old, old])?
        .as_constant();
    let outer = ir
        .array_type(array.as_type(), 1)?
        .const_array(layout.constants(), [nested])?
        .as_constant();
    let pending = [
        reference.as_value().id(),
        nested.as_erased().id(),
        outer.as_erased().id(),
    ];
    for id in pending {
        ir.resolve(id)?;
    }
    layout.globals().add_global("table", outer)?;
    reference.replace_all_uses_with(&mut layout, ty.const_zero().as_erased())?;
    for id in pending {
        assert!(matches!(ir.resolve(id), Err(IrError::ErasedValueId)));
    }
    assert!(matches!(
        array.const_array(layout.constants(), [old, old]),
        Err(IrError::ErasedValueId)
    ));
    let unused = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let id = unused.as_value().id();
    unused.replace_all_uses_with(&mut layout, ty.const_zero().as_erased())?;
    assert!(matches!(ir.resolve(id), Err(IrError::ErasedValueId)));
    assert!(module.verify()?.to_string().contains("zeroinitializer"));
    Ok(())
}

/// LLVM Value::doRAUW refuses a constant replacement containing the old
/// reference. The use list and the old identity remain available on refusal.
#[test]
fn recursive_constant_replacement_refuses_before_mutation() -> Result<(), IrError> {
    let mut module = module_new!("recursive")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let reference = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let old = reference.as_value();
    let expr = layout.constants().constant_expr(
        ty.as_type(),
        llvmkit_ir::ConstantExprOpcode::Add,
        [old, ty.const_int(1_i32).as_erased()],
        [],
        [],
        llvmkit_ir::ConstantExprFlags::none(),
    )?;
    let count = old.num_uses()?;
    assert!(matches!(
        reference.replace_all_uses_with(&mut layout, expr.as_erased()),
        Err(IrError::Constant(
            llvmkit_ir::ConstantError::RecursiveReplacement
        ))
    ));
    assert_eq!(ir.resolve(old.id())?.num_uses()?, count);
    Ok(())
}

/// LLVM Value::doRAUW drains the live list. After resolving the second
/// sentinel into the first, the expression precedes their shared aggregate.
#[test]
fn nested_rewrites_follow_the_current_constant_user() -> Result<(), IrError> {
    use llvmkit_ir::{ConstantExprFlags, ConstantExprOpcode, Module};
    let mut owner = Module::dynamic("rebuild")?;
    let mut layout = owner.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let first = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let second = layout
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let expr = layout.constants().constant_expr(
        ty.as_type(),
        ConstantExprOpcode::Add,
        [second.as_value(), ty.const_int(1_i32).as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let aggregate = ir
        .array_type_n::<i32, 2>()
        .const_array(layout.constants(), [first.as_constant(), expr])?
        .as_constant();
    layout.globals().add_global("table", aggregate)?;
    let saved = [
        first.as_value().id(),
        second.as_value().id(),
        expr.as_erased().id(),
        aggregate.as_erased().id(),
    ];
    second.replace_all_uses_with(&mut layout, first.as_value())?;
    assert_eq!(first.as_value().num_uses()?, 2);
    first.replace_all_uses_with(&mut layout, ty.const_int(2_i32).as_erased())?;
    for id in saved {
        assert!(matches!(ir.resolve(id), Err(IrError::ErasedValueId)));
    }
    assert_eq!(ty.const_int(2_i32).as_erased().num_uses()?, 1);
    assert_eq!(ty.const_int(3_i32).as_erased().num_uses()?, 1);
    assert!(owner.verify()?.to_string().contains("[i32 2, i32 3]"));
    Ok(())
}

/// llvmkit-specific (D11). A placeholder can be narrowed until its retirement
/// after Value::doRAUW (llvm/lib/IR/Value.cpp). Keeping a more precise handle
/// cannot extend that lifetime, even though the type still agrees.
#[test]
fn fresh_narrowings_reject_retired_placeholders() -> Result<(), IrError> {
    use llvmkit_ir::{Constant, ConstantIntValue, IntDyn, IntValue, UndefValue, Width};

    let mut module = module_new!("retired-narrowing")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.i32_type();
    let forward = key
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let value = forward.as_value();
    let constant = Constant::try_from(value)?;
    let dynamic = IntValue::<IntDyn, _>::try_from(constant)?;
    let replacement = ty.const_int(9_i32);
    forward.replace_all_uses_with(&mut key, replacement.as_erased())?;

    assert!(matches!(
        Constant::try_from(value),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        UndefValue::try_from(constant),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        ConstantIntValue::<IntDyn, _>::try_from(constant),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        IntValue::<IntDyn, _>::try_from(value),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        IntValue::<i32, _>::try_from(dynamic),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        IntValue::<Width<32>, _>::try_from(constant),
        Err(IrError::ErasedValueId)
    ));
    let live = IntValue::<i32, _>::try_from(replacement.as_erased())?;
    assert_eq!(live.as_erased(), replacement.as_erased());
    Ok(())
}
