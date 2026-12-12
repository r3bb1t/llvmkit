//! Integer shift opcodes: `shl`, `lshr`, `ashr` plus the `nuw`/`nsw`
//! variants on `shl` and the `exact` variant on `lshr`/`ashr`.
//!
//! ## Upstream provenance
//!
//! Print-form fixtures locked from `test/Assembler/flags.ll`. The
//! flagged variants additionally mirror the `Builder.CreateShl(..., NUW, NSW)`
//! path of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, WrapFlags)`.

use llvmkit_ir::{
    AshrFlags, Dyn, IntValue, IrBuilder, IrError, Linkage, LshrFlags, ShlFlags, module_new,
};

/// Mirrors `test/Assembler/flags.ll` for `shl` print form.
#[test]
fn shl_plain() -> Result<(), IrError> {
    let mut module = module_new!("shifts")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(i64_ty, [i64_ty.as_type(), i64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("shl_plain", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i64, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_shl(lhs, rhs, "z")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%z = shl i64 %0, %1"), "got:\n{text}");
    Ok(())
}

/// Mirrors `test/Assembler/flags.ll` for `lshr` print form.
#[test]
fn lshr_plain() -> Result<(), IrError> {
    let mut module = module_new!("shifts")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(i64_ty, [i64_ty.as_type(), i64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("lshr_plain", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i64, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_lshr(lhs, rhs, "z")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%z = lshr i64 %0, %1"), "got:\n{text}");
    Ok(())
}

/// Mirrors `test/Assembler/flags.ll` for `ashr` print form.
#[test]
fn ashr_plain() -> Result<(), IrError> {
    let mut module = module_new!("shifts")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(i64_ty, [i64_ty.as_type(), i64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ashr_plain", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i64, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_ashr(lhs, rhs, "z")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%z = ashr i64 %0, %1"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, WrapFlags)`
/// for the `Builder.CreateShl(..., NUW=true, NSW=true)` case.
#[test]
fn shl_nuw_nsw() -> Result<(), IrError> {
    let mut module = module_new!("shifts")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(i64_ty, [i64_ty.as_type(), i64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("shl_both", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i64, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_shl_with_flags(lhs, rhs, ShlFlags::new().nuw().nsw(), "z")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%z = shl nuw nsw i64 %0, %1"), "got:\n{text}");
    Ok(())
}

/// Mirrors `test/Assembler/flags.ll` for the `lshr exact` variant.
#[test]
fn lshr_exact() -> Result<(), IrError> {
    let mut module = module_new!("shifts")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(i64_ty, [i64_ty.as_type(), i64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("lshr_exact", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i64, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_lshr_with_flags(lhs, rhs, LshrFlags::new().exact(), "z")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%z = lshr exact i64 %0, %1"), "got:\n{text}");
    Ok(())
}

/// Mirrors `test/Assembler/flags.ll` for the `ashr exact` variant.
#[test]
fn ashr_exact() -> Result<(), IrError> {
    let mut module = module_new!("shifts")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(i64_ty, [i64_ty.as_type(), i64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ashr_exact", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i64, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_ashr_with_flags(lhs, rhs, AshrFlags::new().exact(), "z")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%z = ashr exact i64 %0, %1"), "got:\n{text}");
    Ok(())
}

// `add` / `sub` / `mul` / `shl` accept only `nuw`/`nsw`; they have no
// `.exact()` setter on their flag types. `ashr`/`lshr`/`udiv`/`sdiv`
// accept only `.exact()`; their flag types have no `.nuw()`/`.nsw()`
// setter. The previous `exact_on_add_rejected` runtime test is replaced
// by the type system: `AddFlags::new().exact()` is a method-not-found
// compile error.
