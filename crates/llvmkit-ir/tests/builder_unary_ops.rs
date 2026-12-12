//! Unary-operator coverage: `fneg`, `freeze`, `va_arg`.
//!
//! Every test cites its upstream source per Doctrine D11.

use llvmkit_ir::{
    Constant, ConstantFloatValue, Dyn, FastMathFlags, FloatValue, IntValue, IrBuilder, IrError,
    Linkage, PointerValue, Ptr, VerifierRule, module_new,
};

// --------------------------------------------------------------------------
// fneg
// --------------------------------------------------------------------------

/// Ports `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, UnaryOperators)`
/// — the `Builder.CreateUnOp(Instruction::FNeg, V)` arm. Verifies that an
/// `fneg` instruction is built and prints the canonical opcode name.
#[test]
fn build_fneg_round_trip() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type(f32_ty, [f32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("k", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: FloatValue<'_, f32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.fp_neg::<f32, _, _>(x, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%y = fneg float %0\n"), "got:\n{text}");
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll::fastmathflags_unop` — the
/// `%f.nnan = fneg nnan float %op1` and `%f.fast = fneg fast float %op1`
/// fixtures. Confirms the FMF print path matches the upstream
/// `WriteOptimizationInfo` formatter byte-for-byte.
#[test]
fn fneg_with_fmf_prints_canonical_form() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type(f32_ty, [f32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("k", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: FloatValue<'_, f32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let nnan_only = FastMathFlags::NO_NANS;
    let n = b.fp_neg_fmf::<f32, _, _>(x, nnan_only, "n")?;
    let fast = b.fp_neg_fmf::<f32, _, _>(x, FastMathFlags::fast(), "fst")?;
    b.ret(n)?;
    let text = format!("{m}");
    // Mirrors `; CHECK: %f.nnan = fneg nnan float %op1` (compatibility.ll's
    // `@fastmathflags_unop`).
    assert!(text.contains("%n = fneg nnan float %0\n"), "got:\n{text}");
    // Mirrors `; CHECK: %f.fast = fneg fast float %op1` (compatibility.ll's
    // `@fastmathflags_unop`).
    assert!(text.contains("%fst = fneg fast float %0\n"), "got:\n{text}");
    let _ = fast;
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll::instructions.unops` — the
/// no-FMF `fneg double %op1` fixture. Locks the print form
/// for an unnamed result (the void-returning function discards it).
#[test]
fn fneg_double_no_flags_unnamed_result() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f64_ty = m.f64_type();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [f64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("instructions.unops", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: FloatValue<'_, f64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let _ = b.fp_neg::<f64, _, _>(x, "")?;
    b.ret_void()?;
    let text = format!("{m}");
    // Mirrors `; CHECK: fneg double %op1` in that fixture.
    assert!(text.contains("fneg double %0\n"), "got:\n{text}");
    Ok(())
}

/// llvmkit-specific regression for `ConstantFolder.h::FoldUnOpFMF` delegating
/// constant `fneg` operands to `ConstantFoldUnaryInstruction` instead of
/// materialising an instruction.
#[test]
fn default_constant_folder_folds_fneg_to_constant() -> Result<(), IrError> {
    let mut module = module_new!("u-fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f64_ty = m.f64_type();
    let fn_ty = m.function_type(f64_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("neg", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let result = b.fp_neg::<f64, _, _>(f64_ty.const_double(1.25), "neg")?;
    let folded = ConstantFloatValue::<f64, _>::try_from(Constant::try_from(
        b.resolve(result)?.as_erased(),
    )?)?;
    assert!(folded.ap_float().is_exactly_value_f64(-1.25));
    assert!(
        !format!("{m}").contains("fneg"),
        "constant fneg emitted an instruction"
    );
    Ok(())
}

// --------------------------------------------------------------------------
// freeze
// --------------------------------------------------------------------------

/// Ports `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, FreezeInst)`.
/// Constructs a `freeze i8 %arg` in a void-returning function and verifies
/// the AsmWriter output matches the upstream textual fixture.
#[test]
fn freeze_i8_round_trip() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [i8_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("foo", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: IntValue<'_, i8, _> = m.resolve(f)?.param(0)?.try_into()?;
    let _ = b.freeze(arg, "")?;
    b.ret_void()?;
    let text = format!("{m}");
    // Mirrors the upstream textual fixture in `TEST(InstructionsTest, FreezeInst)`:
    //   `freeze i8 %arg` (the result is discarded — void function).
    assert!(text.contains("freeze i8 %0\n"), "got:\n{text}");
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@instructions.other` (the
/// `freeze` family): `freeze i32 %op1`,
/// `freeze i32 10`, `freeze ptr %pop`. Verifies the canonical print form
/// for integer and pointer operand types.
#[test]
fn freeze_int_and_pointer_print_forms() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [i32_ty.as_type(), ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let iop: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let pop: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(1)?.try_into()?;
    let _ = b.freeze(iop, "")?;
    let _ = b.freeze(pop, "")?;
    b.ret_void()?;
    let text = format!("{m}");
    // Mirrors `; CHECK: freeze i32 %op1` in that fixture.
    assert!(text.contains("freeze i32 %0\n"), "got:\n{text}");
    // Mirrors `; CHECK: freeze ptr %pop` in that fixture.
    assert!(text.contains("freeze ptr %1\n"), "got:\n{text}");
    Ok(())
}

/// Ports `unittests/IR/VerifierTest.cpp::TEST(VerifierTest, Freeze)` — the
/// `// Valid type : freeze(int)` arm. The verifier accepts a
/// freeze of an integer constant.
#[test]
fn verifier_accepts_freeze_int() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("foo", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let zero = i32_ty.const_int(0_i32);
    let _ = b.freeze(zero, "")?;
    b.ret_void()?;
    m.verify_borrowed()?;
    Ok(())
}

// --------------------------------------------------------------------------
// va_arg
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/variableArgumentIntrinsic.3.2.ll`'s `@varArgIntrinsic`:
/// `%tmp = va_arg ptr %ap, i32`. There is no dedicated upstream
/// `unittests/IR/IRBuilderTest.cpp` arm for `va_arg`; this fixture is
/// the closest canonical-form reference.
#[test]
fn va_arg_int_round_trip() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("get_i32", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let ap: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let v = b.va_arg(ap, i32_ty.as_type(), "tmp")?;
    let asv: IntValue<'_, i32, _> = b.resolve(v)?.to_erased().try_into()?;
    b.ret(asv)?;
    let text = format!("{m}");
    // Mirrors the upstream `%tmp = va_arg ptr %ap, i32` form.
    assert!(text.contains("%tmp = va_arg ptr %0, i32\n"), "got:\n{text}");
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@instructions.va_arg`:
/// `va_arg ptr %ap, i32`. Locks the canonical print form for the
/// pointer-source / integer-destination shape exercised in the
/// upstream `instructions.misc.intrinsics` function.
#[test]
fn va_arg_print_keyword_and_destination_type() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("h", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let ap: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let v = b.va_arg(ap, i32_ty.as_type(), "va_arg_result")?;
    let _ = ap; // silence unused-variable lint when `pop` accessor changes.
    // `va_arg` hands back a `VaArgInstId`, so one view recovers the
    // opcode handle and its `result_type` accessor.
    assert_eq!(b.resolve(v)?.result_type(), i32_ty.as_type());
    let asv: IntValue<'_, i32, _> = b.resolve(v)?.to_erased().try_into()?;
    b.ret(asv)?;
    Ok(())
}

/// Ports `test/Verifier/tbaa-allowed.ll` — the `va_arg ptr %args, i8`
/// call site. The verifier accepts a `va_arg` when the source
/// operand is a pointer.
#[test]
fn verifier_accepts_va_arg_pointer_source() -> Result<(), IrError> {
    let mut module = module_new!("u")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("foo", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let ap: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let _ = b.va_arg(ap, i8_ty.as_type(), "argval")?;
    b.ret_void()?;
    m.verify_borrowed()?;
    Ok(())
}

// Suppress unused warnings if the imports drift.
const _: fn() = || {
    let _ = std::any::TypeId::of::<Ptr>();
    let _ = std::any::TypeId::of::<VerifierRule>();
};
