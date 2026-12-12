//! Atomic load / store + bitcast coverage. Each `#[test]` cites the
//! upstream `.ll` fixture or `Verifier::visit*` arm it ports (D11).
//!
//! Tests that mirror `test/Bitcode/compatibility.ll` lock the AsmWriter
//! print form byte-for-byte against the upstream `; CHECK:` line. Tests
//! that mirror `lib/IR/Verifier.cpp::visit{Load,Store}Inst` exercise the
//! atomic-rule rejection paths.

use llvmkit_ir::{
    Align, AtomicOrdering, Constant, ConstantFloatValue, Dyn, IntValue, IrBuilder, IrError,
    Linkage, SyncScope, VerifierRule, module_new,
};

// --- Atomic load shapes (compatibility.ll's `@atomics`, `%ld.1`-`%ld.3`) ---

/// Mirrors `test/Bitcode/compatibility.ll`'s `@atomics` (`%ld.1`):
/// `%ld.1 = load atomic i32, ptr %word monotonic, align 4`.
/// Constructed through the [`llvmkit_ir::LoadBuilder`] chain
/// (`load_from(..).atomic(..)`), the single spelling for an atomic load.
#[test]
fn load_atomic_monotonic_align4() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let ld = b
        .load_from(word)
        .atomic(AtomicOrdering::Monotonic)
        .sync_scope(SyncScope::System)
        .align(Align::new(4).expect("align 4"))
        .int::<i32>("ld.1")?;
    b.ret(ld)?;
    let text = format!("{m}");
    assert!(
        text.contains("%ld.1 = load atomic i32, ptr %0 monotonic, align 4\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@atomics` (`%ld.2`):
/// `%ld.2 = load atomic volatile i32, ptr %word acquire, align 8`.
/// Constructed through the [`llvmkit_ir::LoadBuilder`] chain
/// (`load_from(..).volatile().atomic(..)`).
#[test]
fn load_atomic_volatile_acquire_align8() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let ld = b
        .load_from(word)
        .volatile()
        .atomic(AtomicOrdering::Acquire)
        .sync_scope(SyncScope::System)
        .align(Align::new(8).expect("align 8"))
        .int::<i32>("ld.2")?;
    b.ret(ld)?;
    let text = format!("{m}");
    assert!(
        text.contains("%ld.2 = load atomic volatile i32, ptr %0 acquire, align 8\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@atomics` (`%ld.3`):
/// `%ld.3 = load atomic volatile i32, ptr %word syncscope("singlethread") seq_cst, align 16`.
/// Constructed through the [`llvmkit_ir::LoadBuilder`] chain
/// (`load_from(..).volatile().atomic(..).sync_scope(..)`).
#[test]
fn load_atomic_volatile_singlethread_seq_cst_align16() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let ld = b
        .load_from(word)
        .volatile()
        .atomic(AtomicOrdering::SequentiallyConsistent)
        .sync_scope(SyncScope::SingleThread)
        .align(Align::new(16).expect("align 16"))
        .int::<i32>("ld.3")?;
    b.ret(ld)?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "%ld.3 = load atomic volatile i32, ptr %0 syncscope(\"singlethread\") seq_cst, align 16\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}

// --- Atomic store shapes (compatibility.ll's `@atomics` `store atomic`s) ---

/// Mirrors `test/Bitcode/compatibility.ll`'s `@atomics`
/// (`store atomic i32`):
/// `store atomic i32 23, ptr %word monotonic, align 4`.
/// Constructed through the [`llvmkit_ir::StoreBuilder`] chain
/// (`store_to(..).atomic(..)`), the single spelling for an atomic store.
#[test]
fn store_atomic_monotonic_align4() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let val = i32_ty.const_int(23_i32);
    b.store_to(val, word)
        .atomic(AtomicOrdering::Monotonic)
        .sync_scope(SyncScope::System)
        .align(Align::new(4).expect("align 4"))
        .build()?;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("store atomic i32 23, ptr %0 monotonic, align 4\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@atomics`
/// (`store atomic volatile i32`):
/// `store atomic volatile i32 24, ptr %word monotonic, align 4`.
/// Constructed through the [`llvmkit_ir::StoreBuilder`] chain
/// (`store_to(..).volatile().atomic(..)`).
#[test]
fn store_atomic_volatile_monotonic_align4() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let val = i32_ty.const_int(24_i32);
    b.store_to(val, word)
        .volatile()
        .atomic(AtomicOrdering::Monotonic)
        .sync_scope(SyncScope::System)
        .align(Align::new(4).expect("align 4"))
        .build()?;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("store atomic volatile i32 24, ptr %0 monotonic, align 4\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Mirrors `test/Bitcode/compatibility.ll`'s `@atomics`
/// (the syncscoped `store atomic volatile`):
/// `store atomic volatile i32 25, ptr %word syncscope("singlethread") monotonic, align 4`.
/// Constructed through the [`llvmkit_ir::StoreBuilder`] chain
/// (`store_to(..).volatile().atomic(..).sync_scope(..)`).
#[test]
fn store_atomic_volatile_singlethread_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let val = i32_ty.const_int(25_i32);
    b.store_to(val, word)
        .volatile()
        .atomic(AtomicOrdering::Monotonic)
        .sync_scope(SyncScope::SingleThread)
        .align(Align::new(4).expect("align 4"))
        .build()?;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "store atomic volatile i32 25, ptr %0 syncscope(\"singlethread\") monotonic, align 4\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}

// --- Verifier-rule rejections (Verifier.cpp visit{Load,Store}Inst) -----

/// Mirrors `Verifier::visitLoadInst` ("Load cannot have Release ordering").
/// Negative test: builder allows construction; verifier rejects.
/// Constructed through the [`llvmkit_ir::LoadBuilder`] chain.
#[test]
fn verifier_rejects_atomic_load_release_ordering() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let ld = b
        .load_from(word)
        .atomic(AtomicOrdering::Release)
        .sync_scope(SyncScope::System)
        .align(Align::new(4).expect("align 4"))
        .int::<i32>("ld")?;
    b.ret(ld)?;
    let err = m
        .verify_borrowed()
        .expect_err("verifier must reject release-ordered atomic load");
    let IrError::VerifierFailure { rule, .. } = err else {
        panic!("expected IrError::VerifierFailure, got {err:?}");
    };
    assert_eq!(rule, VerifierRule::AtomicLoadInvalidOrdering);
    Ok(())
}

/// Mirrors `Verifier::visitStoreInst` ("Store cannot have Acquire ordering").
/// Constructed through the [`llvmkit_ir::StoreBuilder`] chain.
#[test]
fn verifier_rejects_atomic_store_acquire_ordering() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let val = i32_ty.const_int(42_i32);
    b.store_to(val, word)
        .atomic(AtomicOrdering::Acquire)
        .sync_scope(SyncScope::System)
        .align(Align::new(4).expect("align 4"))
        .build()?;
    b.ret_void()?;
    let err = m
        .verify_borrowed()
        .expect_err("verifier must reject acquire-ordered atomic store");
    let IrError::VerifierFailure { rule, .. } = err else {
        panic!("expected IrError::VerifierFailure, got {err:?}");
    };
    assert_eq!(rule, VerifierRule::AtomicStoreInvalidOrdering);
    Ok(())
}

/// Mirrors `Verifier::checkAtomicMemAccessSize` ("atomic memory access'
/// operand must have a power-of-two size"): atomic load of `i17` (a width
/// neither byte-sized nor a power of two) must be rejected.
/// Constructed through the [`llvmkit_ir::LoadBuilder`] chain.
#[test]
fn verifier_rejects_atomic_load_non_power_of_two_size() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    // i17 is intentionally non-power-of-two: the marker `Width<17>` projects
    // through `StaticIntWidth::ir_type`, no separate type binding is needed.
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    // i17 → bit width 17, not power-of-two.
    let _ = b
        .load_from(word)
        .atomic(AtomicOrdering::Monotonic)
        .sync_scope(SyncScope::System)
        .align(Align::new(4).expect("align 4"))
        .int::<llvmkit_ir::Width<17>>("ld")?;
    b.ret_void()?;
    let err = m
        .verify_borrowed()
        .expect_err("verifier must reject non-power-of-two atomic size");
    let IrError::VerifierFailure { rule, .. } = err else {
        panic!("expected IrError::VerifierFailure, got {err:?}");
    };
    assert_eq!(rule, VerifierRule::AtomicLoadStoreInvalidSize);
    Ok(())
}

/// Mirrors `test/Verifier/atomics.ll` (`@foo` / `@bar`): an atomic load/store of a
/// struct type must be rejected with "atomic load/store operand must have
/// integer, pointer, floating point, or vector type!". Direct port of the
/// upstream `; CHECK:` negative-test fixture. Constructed through the
/// [`llvmkit_ir::LoadBuilder`] chain's erased terminal.
#[test]
fn verifier_rejects_atomic_load_struct_operand() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let struct_ty = m.struct_type([i32_ty.as_type()])?;
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let ptr: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let _ = b
        .load_from(ptr)
        .atomic(AtomicOrdering::Unordered)
        .sync_scope(SyncScope::System)
        .align(Align::new(8).expect("align 8"))
        .erased(struct_ty, "v")?;
    b.ret_void()?;
    let err = m
        .verify_borrowed()
        .expect_err("verifier must reject atomic load of struct type");
    let IrError::VerifierFailure { rule, .. } = err else {
        panic!("expected IrError::VerifierFailure, got {err:?}");
    };
    assert_eq!(rule, VerifierRule::AtomicLoadStoreInvalidType);
    Ok(())
}

// --- bitcast methods ---------------------------------------------------

/// Adaptation of `unittests/IR/PatternMatch.cpp::TEST_F(PatternMatchTest,
/// BitCast)`. Upstream exercises the `fp -> int` direction
/// (`IRB.CreateBitCast(OneDouble, IRB.getInt64Ty())`); we exercise the
/// inverse `int -> fp` direction here. llvmkit-specific scaffold for
/// the `int -> fp` arm of `Instruction::BitCast` (`lib/IR/Instructions.cpp`).
#[test]
fn bitcast_int_to_fp_emits_text() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type(f32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let n: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let bc = b.bitcast_int_to_fp(n, f32_ty, "bc")?;
    b.ret(bc)?;
    let text = format!("{m}");
    assert!(
        text.contains("%bc = bitcast i32 %0 to float\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific regression for
/// `ConstantFold.cpp::ConstantFoldCastInstruction`'s `bitcast` arm: typed
/// bitcast builder methods must fold all-constant operands through the shared
/// folder.
#[test]
fn default_constant_folder_folds_bitcast_int_to_fp() -> Result<(), IrError> {
    let mut module = module_new!("bitcast-fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type(f32_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let one_bits: IntValue<'_, i32, _> =
        i32_ty.const_int(0x3f80_0000_i32).as_erased().try_into()?;
    let result = b.bitcast_int_to_fp(one_bits, f32_ty, "bc")?;
    let folded = ConstantFloatValue::<f32, _>::try_from(Constant::try_from(
        b.resolve(result)?.as_erased(),
    )?)?;
    assert!(folded.ap_float().is_exactly_value_f64(1.0));
    Ok(())
}

/// Mirrors `unittests/IR/PatternMatch.cpp::TEST_F(PatternMatchTest, BitCast)`
/// — its `fp -> int` direction, `IRB.CreateBitCast(OneDouble,
/// IRB.getInt64Ty())`.
#[test]
fn bitcast_fp_to_int_emits_text() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let f64_ty = m.f64_type();
    let fn_ty = m.function_type(i64_ty, [f64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let n: llvmkit_ir::FloatValue<'_, f64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let bc = b.bitcast_fp_to_int(n, i64_ty, "bc")?;
    b.ret(bc)?;
    let text = format!("{m}");
    assert!(
        text.contains("%bc = bitcast double %0 to i64\n"),
        "got:\n{text}"
    );
    Ok(())
}
