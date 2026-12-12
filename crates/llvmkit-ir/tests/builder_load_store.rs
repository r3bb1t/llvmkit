//! `load` / `store` print form, plus a round-trip
//! load+add+store body, plus the `Align` invariant.
//!
//! ## Upstream provenance
//!
//! Positive print-form checks are llvmkit-specific subsets. The upstream
//! `test/Assembler/align-inst-load.ll` and `align-inst-store.ll` files are
//! negative alignment fixtures; IrBuilder load/store construction is exercised
//! throughout `unittests/IR/IRBuilderTest.cpp`.

use llvmkit_ir::{Align, Dyn, IrBuilder, IrError, Linkage, module_new};

/// llvmkit-specific: positive no-align `load <ty>, ptr %x` print-form check.
/// Upstream `align-inst-load.ll` is a negative alignment fixture.
#[test]
fn load_plain() -> Result<(), IrError> {
    let mut module = module_new!("ls")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ld", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let r = b.int_load::<i32, _, _>(p, "v")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%v = load i32, ptr %0, align 4\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific: positive explicit-align `load <ty>, ptr %x, align N`
/// print-form check; upstream `align-inst-load.ll` is a negative fixture.
#[test]
fn load_aligned() -> Result<(), IrError> {
    let mut module = module_new!("ls")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ld", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let r = b.int_load_with_align::<i32, _, _>(p, Align::new(4)?, "v")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%v = load i32, ptr %0, align 4\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific: positive no-align `store <ty> %v, ptr %x` print-form check.
/// Upstream `align-inst-store.ll` is a negative alignment fixture.
#[test]
fn store_plain() -> Result<(), IrError> {
    let mut module = module_new!("ls")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(
        m.void_type().as_type(),
        [i32_ty.as_type(), ptr_ty.as_type()],
    )?;
    let f = key
        .globals()
        .add_function_dyn("st", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let v: llvmkit_ir::IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(1)?.try_into()?;
    b.store(v, p)?;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("store i32 %0, ptr %1, align 4\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific: positive explicit-align `store <ty> %v, ptr %x, align N`
/// print-form check; upstream `align-inst-store.ll` is a negative fixture.
#[test]
fn store_aligned() -> Result<(), IrError> {
    let mut module = module_new!("ls")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(
        m.void_type().as_type(),
        [i32_ty.as_type(), ptr_ty.as_type()],
    )?;
    let f = key
        .globals()
        .add_function_dyn("st", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let v: llvmkit_ir::IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(1)?.try_into()?;
    b.store_with_align(v, p, Align::new(4)?)?;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("store i32 %0, ptr %1, align 4\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific: end-to-end load+add+store round-trip exercising the
/// builder. Closest upstream functional coverage:
/// `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, FastMathFlags)`
/// uses the same `CreateLoad` + arithmetic + ret pattern.
#[test]
fn load_add_store_round_trip() -> Result<(), IrError> {
    let mut module = module_new!("ls")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type().as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("inc", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let v = b.int_load::<i32, _, _>(p, "v")?;
    let n = b.int_add(v, 1_i32, "n")?;
    b.store(n, p)?;
    b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%v = load i32, ptr %0, align 4\n"),
        "got:\n{text}"
    );
    assert!(text.contains("%n = add i32 %v, 1\n"), "got:\n{text}");
    assert!(
        text.contains("store i32 %n, ptr %0, align 4\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific: enforces the `Align` newtype invariant (must be a
/// power of two and \u2265 1). No direct upstream test \u2014 LLVM's `Align`
/// invariant is enforced via `Align::isLegal` assertions in
/// `lib/Support/Alignment.cpp`.
#[test]
fn align_invariant() {
    assert!(Align::new(0).is_err());
    assert!(Align::new(3).is_err());
    assert!(Align::new(4).is_ok());
    assert_eq!(Align::new(8).unwrap().value(), 8);
}
