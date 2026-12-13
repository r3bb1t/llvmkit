//! Phase C-cmp coverage. Covers `IrBuilder::int_cmp` with
//! representative integer predicates and the `i1` result type.
//!
//! ## Upstream provenance
//!
//! Each `#[test]` cites `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest,
//! CmpPredicate)` for predicate coverage. The IR-shape assertions (textual
//! `icmp <pred>` rendering) additionally mirror Assembler fixtures in
//! `test/Assembler/` exercising integer predicates.

use llvmkit_ir::{
    Constant, ConstantIntValue, Dyn, IcmpFlags, IntPredicate, IntValue, IntValueId, IrBuilder,
    IrError, Linkage, Module, module_new,
};

fn build_eq_module() -> Result<String, IrError> {
    let mut module = Module::dynamic("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(bool_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("is_zero", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
    let n: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.int_cmp::<i32, _, _, _>(IntPredicate::Eq, n, 0_i32, "r")?;
    b.ret(r)?;
    Ok(format!("{m}"))
}

/// Mirrors `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CmpPredicate)`
/// (`ICMP_EQ` arm) plus the AsmWriter rendering `icmp eq i32 ...`.
#[test]
fn build_int_cmp_eq_emits_icmp_eq() -> Result<(), IrError> {
    let text = build_eq_module()?;
    assert!(text.contains("%r = icmp eq i32 %0, 0"), "got:\n{text}");
    Ok(())
}

/// Mirrors `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CmpPredicate)`
/// (`ICMP_SLT` arm) plus the AsmWriter rendering `icmp slt i32 ...`.
#[test]
fn build_int_cmp_slt_emits_icmp_slt() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(bool_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("lt", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let bv: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_cmp::<i32, _, _, _>(IntPredicate::Slt, a, bv, "r")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%r = icmp slt i32 %0, %1"), "got:\n{text}");
    Ok(())
}

/// llvmkit-specific: typed-result invariant -- `int_cmp` returns
/// `IntValue<bool>` so the result is a typestate-checked `i1`. Closest upstream
/// coverage: `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest,
/// CmpPredicate)` (predicate -> i1 result type).
#[test]
fn build_int_cmp_returns_i1_for_chaining() -> Result<(), IrError> {
    // The result of `int_cmp` is `IntValue<bool>`, suitable for
    // `cond_br` and other `i1` consumers without further
    // narrowing.
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(bool_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ne", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let n: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r: IntValueId<bool, _> = b.int_cmp::<i32, _, _, _>(IntPredicate::Ne, n, 1_i32, "r")?;
    b.ret(r)?;
    Ok(())
}

/// Mirrors `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CmpPredicate)`
/// (`ICMP_ULE` arm) plus the AsmWriter rendering `icmp ule i32 ...`.
#[test]
fn build_int_cmp_ule_emits_icmp_ule() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(bool_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ule", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let bv: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_cmp::<i32, _, _, _>(IntPredicate::Ule, a, bv, "r")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%r = icmp ule i32 %0, %1"), "got:\n{text}");
    Ok(())
}

/// llvmkit-specific regression for
/// `ConstantFold.cpp::ConstantFoldCompareInstruction`: the default builder
/// folder must fold all-constant compares to an `i1` constant.
#[test]
fn default_constant_folder_folds_integer_compare() -> Result<(), IrError> {
    let mut module = module_new!("cmp-fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let fn_ty = m.function_type_no_parameters(bool_ty)?;
    let f = key
        .globals()
        .add_function_dyn("cmp", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let result = b.int_cmp::<i32, _, _, _>(IntPredicate::Ugt, 9_i32, 3_i32, "is_gt")?;
    let folded =
        ConstantIntValue::<bool, _>::try_from(Constant::try_from(b.resolve(result)?.as_erased())?)?;
    assert!(folded.ap_int().try_zext_u64() == Some(1));
    Ok(())
}

/// Mirrors `test/Assembler/flags.ll`'s `@test_icmp_samesign`:
/// `%res = icmp samesign ult i32 %a, %b`. Typed operands need no `_dyn`
/// erasure to spell the `samesign` flag. Upstream sets `samesign` post-hoc
/// via `IcmpInst::setSameSign` (landed in LLVM 20, `Instructions.h`; the
/// extracted `llvmorg-22.1.4` snapshot has no archived per-version release
/// notes to re-derive this locally -- re-verified against the session's
/// design doc `docs/superpowers/specs/2026-07-05-irbuilder-typed-calls-autossa-design.md:101`,
/// which cites the same web-verified "LLVM 20" fact); llvmkit's
/// construction-time flag is the deliberate Rust-side improvement.
#[test]
fn typed_icmp_samesign_prints_flag() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let bool_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(bool_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("test_icmp_samesign", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let bv: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_cmp_with_flags::<i32, _, _, _>(
        IntPredicate::Ult,
        a,
        bv,
        IcmpFlags::new().samesign(),
        "res",
    )?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%res = icmp samesign ult i32 %0, %1"),
        "got:\n{text}"
    );
    Ok(())
}
