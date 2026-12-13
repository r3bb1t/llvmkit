//! The constant-uniquing law.
//!
//! **No upstream counterpart.** In LLVM, uniquing is `Constant*` pointer
//! identity maintained by `LLVMContextImpl`'s per-kind maps, and no unit test
//! asserts it directly — every fold that writes `A == B` on two `Constant*`
//! depends on it silently. llvmkit reaches the same property through arena
//! ids, so the invariant is worth pinning explicitly: **two structurally equal
//! constants of the same kind are one arena node.** The nearest upstream
//! observation of the property is `TEST(ConstantsTest, UseCounts)`, which
//! builds one `ConstantInt` and hands it to two globals.
//!
//! One difference from LLVM that this file also pins: llvmkit constants are
//! uniqued **per module**, not per context, because a `Module` owns its
//! `Context` outright. Two modules never share a constant node.

use llvmkit_ir::{
    ConstantIntValue, DynBrand, IrError, Module, constant_fold_select_instruction, module_new,
};

/// Every kind that mints an interned constant answers with the same node when
/// asked twice for the same value.
#[test]
fn structurally_equal_constants_are_one_node() -> Result<(), IrError> {
    let mut module = module_new!("uniquing")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();

    // Scalars, already uniqued before this cycle — regression guard.
    assert_eq!(i32_ty.const_int(7_i32), i32_ty.const_int(7_i32));
    assert_ne!(i32_ty.const_int(7_i32), i32_ty.const_int(8_i32));
    assert_eq!(f32_ty.const_float(1.5_f32), f32_ty.const_float(1.5_f32));
    assert_eq!(ptr_ty.const_null(), ptr_ty.const_null());
    assert_eq!(i32_ty.as_type().undef(), i32_ty.as_type().undef());
    assert_eq!(i32_ty.as_type().poison(), i32_ty.as_type().poison());
    // Undef and poison are different constants of the same type — and are
    // separate Rust types, so the comparison is spelled on the erased handle.
    assert_ne!(
        i32_ty.as_type().undef().as_constant(),
        i32_ty.as_type().poison().as_constant()
    );

    // The four kinds this cycle added maps for.
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;
    let h = key
        .globals()
        .add_global_constant("h", i8_ty.const_int(0_i8))?;

    assert_eq!(
        m.resolve(g)?.as_global_constant_ptr(),
        m.resolve(g)?.as_global_constant_ptr(),
        "GlobalValueRef uniques on (type, global)"
    );
    assert_ne!(
        m.resolve(g)?.as_global_constant_ptr(),
        m.resolve(h)?.as_global_constant_ptr(),
        "different globals key differently"
    );

    assert_eq!(
        key.globals().ptr_offset(g, 4)?,
        key.globals().ptr_offset(g, 4)?,
        "GepOffset uniques on (type, global, offset)"
    );
    assert_ne!(
        key.globals().ptr_offset(g, 4)?,
        key.globals().ptr_offset(g, 8)?,
        "the offset is part of the key"
    );
    assert_ne!(
        key.globals().ptr_offset(g, 4)?,
        key.globals().ptr_offset(h, 4)?,
        "the base global is part of the key"
    );
    assert_ne!(
        key.globals()
            .as_global_constant_ptr_offset(g, 4, llvmkit_ir::AddressSpace::DEFAULT)?,
        key.globals()
            .as_global_constant_ptr_offset(g, 4, llvmkit_ir::address_space::<1>())?,
        "the pointer type — and so the address space — is part of the key"
    );

    assert_eq!(
        key.globals().try_delta_from(g, h)?,
        key.globals().try_delta_from(g, h)?,
        "SymbolDelta uniques on (type, hi, lo)"
    );
    assert_ne!(
        key.globals().try_delta_from(g, h)?,
        key.globals().try_delta_from(h, g)?,
        "the delta is not commutative, so operand order is part of the key"
    );

    assert_eq!(
        key.globals().try_delta_from_plus(g, h, 42)?,
        key.globals().try_delta_from_plus(g, h, 42)?,
        "SymbolDeltaPlus uniques on (type, hi, lo, addend)"
    );
    assert_ne!(
        key.globals().try_delta_from_plus(g, h, 42)?,
        key.globals().try_delta_from_plus(g, h, 43)?,
        "the addend is part of the key"
    );
    Ok(())
}

/// A forward-reference placeholder is the one constant kind deliberately
/// left un-uniqued: placeholders carry no payload, so uniquing would collapse
/// every pending forward reference in a module into one node and resolving the
/// first would resolve them all.
///
/// No upstream counterpart: upstream's sentinels are heap `Argument` /
/// `GlobalVariable` objects (`PerFunctionState::getVal`,
/// `createGlobalFwdRef`) whose distinctness is pointer identity, which
/// llvmkit's arena model has to establish deliberately instead.
#[test]
fn forward_ref_placeholders_stay_distinct() -> Result<(), IrError> {
    let mut m_owner = module_new!("uniquing-placeholder")?;
    let mut reference_layout = m_owner.layout_token();
    let m = reference_layout.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let first = reference_layout
        .constants()
        .forward_ref_value_placeholder(ptr_ty.as_type())?;
    let second = reference_layout
        .constants()
        .forward_ref_value_placeholder(ptr_ty.as_type())?;
    assert_ne!(
        first.as_constant(),
        second.as_constant(),
        "each pending forward reference must remain its own node"
    );
    Ok(())
}

/// Placeholders are minted at whatever type the first use demanded, not only
/// at pointer type — `%x = add i32 %fwd, 1` needs an `i32` sentinel, matching
/// upstream's `new Argument(Ty)` in `PerFunctionState::getVal`. Non-first-class
/// types are refused there too (`invalid use of a non-first-class type`).
///
/// No upstream counterpart: this pins the llvmkit arena representation that
/// stands in for upstream's typed sentinel objects.
#[test]
fn forward_ref_placeholders_take_any_first_class_type() -> Result<(), IrError> {
    let mut m_owner = module_new!("placeholder-types")?;
    let mut reference_layout = m_owner.layout_token();
    let m = reference_layout.module();
    let i32_ty = m.i32_type();
    let first = reference_layout
        .constants()
        .forward_ref_value_placeholder(i32_ty.as_type())?;
    let second = reference_layout
        .constants()
        .forward_ref_value_placeholder(i32_ty.as_type())?;
    assert_eq!(first.ty(), i32_ty.as_type());
    assert_ne!(
        first.as_constant(),
        second.as_constant(),
        "distinctness must not depend on the placeholder's type"
    );
    assert!(
        reference_layout
            .constants()
            .forward_ref_value_placeholder(m.void_type().as_type())
            .is_err(),
        "a non-first-class type has no valid sentinel"
    );
    Ok(())
}

/// Uniquing is per module, since a `Module` owns its `Context`. Two modules
/// hold independent constant tables — the identity that folds rely on is only
/// ever asked within one module, and a foreign id is rejected by the tag check
/// rather than silently matching.
#[test]
fn uniquing_does_not_cross_modules() {
    let first: Module<DynBrand> = Module::dynamic("first").expect("create test module");
    let second: Module<DynBrand> = Module::dynamic("second").expect("create test module");
    let a = first.i32_type().const_int(7_i32);
    let b = second.i32_type().const_int(7_i32);
    assert_ne!(
        a.as_constant(),
        b.as_constant(),
        "same value, different modules, different nodes"
    );
}

/// Two users that separately ask for the same constant end up naming one
/// operand — the shape LLVM has, where one `Constant*` is shared by every user
/// in the context.
#[test]
fn separate_users_name_one_constant() -> Result<(), IrError> {
    let mut module = module_new!("uniquing-uses")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;

    // Two globals whose initialiser is the same pointer-into-@g constant.
    let offset = key.globals().ptr_offset(g, 4)?;
    let first = key.globals().add_global("user0", offset)?;
    let offset = key.globals().ptr_offset(g, 4)?;
    let second = key.globals().add_global("user1", offset)?;

    let first_init = m
        .resolve(first)?
        .initializer()?
        .expect("initialised at birth");
    let second_init = m
        .resolve(second)?
        .initializer()?
        .expect("initialised at birth");
    assert_eq!(
        first_init, second_init,
        "both initialisers are the one uniqued constant"
    );
    Ok(())
}

/// The int-constant table keys on the type as well as the value, so the same
/// numeric bits at two widths stay two nodes.
#[test]
fn int_constants_key_on_width() -> Result<(), IrError> {
    let m = module_new!("uniquing-int-width")?;
    let narrow: ConstantIntValue<'_, i8, _> = m.i8_type().const_int(1_i8);
    let wide: ConstantIntValue<'_, i32, _> = m.i32_type().const_int(1_i32);
    assert_ne!(narrow.as_constant(), wide.as_constant());
    Ok(())
}

/// A behavioural consequence: `select c, X, X -> X` reaches its identity arm
/// when the two arms were built independently.
///
/// Upstream's arm is `if (V1 == V2) return V1;`
/// (`ConstantFold.cpp::ConstantFoldSelectInstruction`), sound there because
/// `Constant*` is uniqued. Before this cycle, two `ptr_offset(4)` calls on the
/// same global were two arena nodes, so the arm was unreachable for them and
/// the fold declined — an under-fold, never a wrong answer.
#[test]
fn select_with_independently_built_equal_arms_folds() -> Result<(), IrError> {
    let mut module = module_new!("uniquing-select")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;
    let left = key.globals().ptr_offset(g, 4)?;
    let right = key.globals().ptr_offset(g, 4)?;

    let folded = constant_fold_select_instruction(
        &mut key,
        m.bool_type().const_int(true).as_constant(),
        left,
        right,
    )?
    .expect("both arms are the same constant, so the select folds to it");
    assert_eq!(folded, left);
    Ok(())
}
