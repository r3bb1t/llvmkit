//! Floating-point casts: `fpext`, `fptrunc`, `fptoui`, `fptosi`,
//! `uitofp`, `sitofp`. The fp/fp width casts are pinned at compile
//! time by the `FloatWiderThan` trait (compile-error test cases
//! documented inline as comments).
//!
//! ## Upstream provenance
//!
//! Each `#[test]` ports a cast-opcode case from
//! `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`,
//! which builds a representative instance of every cast opcode and
//! checks shape / type correctness.

use llvmkit_ir::{Constant, ConstantIntValue, Dyn, IrBuilder, IrError, Linkage, module_new};

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `FPExtInst` case).
#[test]
fn fpext_f32_to_f64() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let f64_ty = m.f64_type();
    let fn_ty = m.function_type(f64_ty, [f32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ext", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::FloatValue<'_, f32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.fp_ext(arg, f64_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%y = fpext float %0 to double"),
        "got:\n{text}"
    );
    Ok(())
}

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `FPTruncInst` case).
#[test]
fn fptrunc_f64_to_f32() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let f64_ty = m.f64_type();
    let fn_ty = m.function_type(f32_ty, [f64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("tr", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::FloatValue<'_, f64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.fp_trunc(arg, f32_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%y = fptrunc double %0 to float"),
        "got:\n{text}"
    );
    Ok(())
}

// `b.fp_ext::<f64, f32, _>(...)` is a compile error: `f32` is not
// `FloatWiderThan<f64>`.
// `b.fp_trunc::<f32, f64, _>(...)` is a compile error: `f32` is not
// `FloatWiderThan<f64>` (the source must be wider than the
// destination).
// `b.fp_ext::<Fp128, PpcFp128, _>(...)` is a compile error even
// though both are 128-bit non-IEEE layouts: `castIsValid` requires a
// STRICT `getScalarSizeInBits` inequality, so neither is
// `FloatWiderThan` the other (see `compile_fail/fp_ext_equal_width.rs`).

/// Non-IEEE layout coverage for `castIsValid`'s FPExt arm
/// (`lib/IR/Instructions.cpp::CastInst::castIsValid`, the `FPExt` case:
/// `SrcScalarBitSize < DstScalarBitSize`, no restriction on which
/// `FloatKind` participates). `f64` (64 bits) -> `x86_fp80` (80 bits)
/// satisfies the strict inequality, so the non-IEEE `X86Fp80` layout
/// must be reachable through the typed `fp_ext` path.
#[test]
fn fpext_f64_to_x86_fp80() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f64_ty = m.f64_type();
    let x86_ty = m.x86_fp80_type();
    let fn_ty = m.function_type(x86_ty, [f64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ext", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::FloatValue<'_, f64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.fp_ext(arg, x86_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%y = fpext double %0 to x86_fp80"),
        "got:\n{text}"
    );
    Ok(())
}

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `FPToSIInst` case).
#[test]
fn fptosi_f32_to_i32() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [f32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("toi", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::FloatValue<'_, f32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.fp_to_si(arg, i32_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%y = fptosi float %0 to i32"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `FPToUIInst` case).
#[test]
fn fptoui_f32_to_i32() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [f32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("tou", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::FloatValue<'_, f32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.fp_to_ui(arg, i32_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%y = fptoui float %0 to i32"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `SIToFPInst` case).
#[test]
fn sitofp_i32_to_f32() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(f32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("sif", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.si_to_fp(arg, f32_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%y = sitofp i32 %0 to float"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `UIToFPInst` case).
#[test]
fn uitofp_i32_to_f32() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(f32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("uif", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.ui_to_fp(arg, f32_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%y = uitofp i32 %0 to float"), "got:\n{text}");
    Ok(())
}

/// llvmkit-specific regression for
/// `ConstantFold.cpp::ConstantFoldCastInstruction`: the default builder
/// folder must fold all-constant floating-point-to-integer casts.
#[test]
fn default_constant_folder_folds_fptosi_to_constant() -> Result<(), IrError> {
    let mut module = module_new!("fptosi-fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("toi", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let value: llvmkit_ir::FloatValue<'_, f32, _> =
        f32_ty.const_float(42.0).as_erased().try_into()?;
    let result = b.fp_to_si(value, i32_ty, "y")?;
    let folded =
        ConstantIntValue::<i32, _>::try_from(Constant::try_from(b.resolve(result)?.as_erased())?)?;
    assert_eq!(folded.ap_int().try_zext_u64(), Some(42));
    Ok(())
}
