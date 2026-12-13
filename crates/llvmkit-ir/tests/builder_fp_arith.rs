//! Floating-point arithmetic: `fadd`, `fsub`, `fmul`, `fdiv`, `frem`.
//! Operand kind is statically pinned by the marker; mixing `f32` and
//! `f64` operands is a compile error.
//!
//! ## Upstream provenance
//!
//! Each `#[test]` ports the corresponding `Builder.CreateF*` case from
//! `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, FastMathFlags)`,
//! which exercises `CreateFAdd` / `CreateFSub` / `CreateFMul` /
//! `CreateFDiv` / `CreateFRem` against an `IrBuilder` and inspects the
//! resulting instruction. The fp arithmetic textual form is also
//! pinned by `test/Assembler/fast-math-flags.ll`. The shared
//! `build_f32_fn` helper above factors module setup.

use llvmkit_ir::{
    Constant, ConstantFloatValue, Dyn, FloatValue, IrBuilder, IrError, Linkage, Module, module_new,
};

fn build_f32_fn(op: &str) -> Result<String, IrError> {
    let mut module = Module::dynamic("fp")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type(f32_ty, [f32_ty.as_type(), f32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn(op, fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
    let x: FloatValue<'_, f32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let y: FloatValue<'_, f32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = match op {
        "fadd" => b.fp_add(x, y, "z")?,
        "fsub" => b.fp_sub(x, y, "z")?,
        "fmul" => b.fp_mul(x, y, "z")?,
        "fdiv" => b.fp_div(x, y, "z")?,
        "frem" => b.fp_rem(x, y, "z")?,
        _ => unreachable!(),
    };
    b.ret(r)?;
    Ok(format!("{m}"))
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, FastMathFlags)`
/// for the `CreateFAdd` case at `float` width.
#[test]
fn fadd_f32() -> Result<(), IrError> {
    let text = build_f32_fn("fadd")?;
    assert!(text.contains("%z = fadd float %0, %1"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, FastMathFlags)`
/// for the `CreateFSub` case.
#[test]
fn fsub_f32() -> Result<(), IrError> {
    let text = build_f32_fn("fsub")?;
    assert!(text.contains("%z = fsub float %0, %1"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, FastMathFlags)`
/// for the `CreateFMul` case.
#[test]
fn fmul_f32() -> Result<(), IrError> {
    let text = build_f32_fn("fmul")?;
    assert!(text.contains("%z = fmul float %0, %1"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, FastMathFlags)`
/// for the `CreateFDiv` case.
#[test]
fn fdiv_f32() -> Result<(), IrError> {
    let text = build_f32_fn("fdiv")?;
    assert!(text.contains("%z = fdiv float %0, %1"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, FastMathFlags)`
/// for the `CreateFRem` case.
#[test]
fn frem_f32() -> Result<(), IrError> {
    let text = build_f32_fn("frem")?;
    assert!(text.contains("%z = frem float %0, %1"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, FastMathFlags)`
/// for `CreateFAdd` at `double` width — verifies the operand-type
/// marker propagates correctly to the `fadd double` print form.
#[test]
fn fadd_f64() -> Result<(), IrError> {
    let mut module = module_new!("fp")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f64_ty = m.f64_type();
    let fn_ty = m.function_type(f64_ty, [f64_ty.as_type(), f64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("fadd", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: FloatValue<'_, f64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: FloatValue<'_, f64, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.fp_add(lhs, rhs, "z")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%z = fadd double %0, %1"), "got:\n{text}");
    Ok(())
}

/// llvmkit-specific APFloat regression for
/// `ConstantFold.cpp::ConstantFoldBinaryInstruction`'s floating `fadd` path:
/// the default builder folder delegates FP binops to the shared APFloat folder.
#[test]
fn default_constant_folder_folds_fadd_to_constant() -> Result<(), IrError> {
    let mut module = module_new!("fp-fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ty = m.f64_type();
    let fn_ty = m.function_type(ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("sum", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let result = b.fp_add::<f64, _, _, _>(ty.const_double(1.5), ty.const_double(2.25), "sum")?;
    let folded = ConstantFloatValue::<f64, _>::try_from(Constant::try_from(
        b.resolve(result)?.as_erased(),
    )?)?;
    assert!(folded.ap_float().is_exactly_value_f64(3.75));
    Ok(())
}
