//! Round-trip the per-opcode wrap/exact flags through the typed
//! `*Flags` setters and inspect the resulting `Instruction` handle.
//!
//! ## Upstream provenance
//!
//! Direct port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, WrapFlags)`,
//! which builds `add` / `sub` / `mul` / `shl` with `Builder.CreateNSW*` /
//! `CreateNUW*` / `CreateShl(..., NUW, NSW)` and asserts the resulting
//! `BinaryOperator` reports `hasNoSignedWrap()` /
//! `hasNoUnsignedWrap()`. The `*_exact` extensions on `udiv` / `sdiv`
//! / `lshr` / `ashr` follow the same shape against `isExact()`.

use llvmkit_ir::{
    AddFlags, AshrFlags, Dyn, InstructionKind, InstructionView, IntValue, IrBuilder, IrError,
    Linkage, LshrFlags, MulFlags, SdivFlags, ShlFlags, SubFlags, UdivFlags, module_new,
};

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, WrapFlags)`
/// for the `add nuw nsw` case: builds the instruction with both flags
/// set and asserts both bits round-trip on the `Add` handle.
#[test]
fn add_nuw_nsw_flags_round_trip() -> Result<(), IrError> {
    let mut module = module_new!("flags")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("addf", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.int_add_with_flags(lhs, rhs, AddFlags::new().nuw().nsw(), "r")?;
    let inst = InstructionView::try_from(b.resolve(r)?.as_erased())?;
    let add = match inst.kind() {
        Some(InstructionKind::Add(llvmkit_ir::ScalarOrVector::Scalar(a))) => a,
        _ => panic!("expected Add"),
    };
    assert!(add.has_no_unsigned_wrap());
    assert!(add.has_no_signed_wrap());
    Ok(())
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, WrapFlags)`
/// for the `sub` / `mul` / `shl` `nuw` cases \u2014 each opcode runs its
/// own builder call with its own flag type, mirroring the per-opcode
/// `Builder.CreateNUW{Sub,Mul}` / `CreateShl(..., NUW=true, ...)`
/// branches in the upstream test.
#[test]
fn sub_mul_shl_flags_round_trip() -> Result<(), IrError> {
    // Each opcode runs its own builder call with its own flag type,
    // verifying the flags propagate to the per-opcode handle.
    let mut module = module_new!("f")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;

    let sub_fn = key
        .globals()
        .add_function_dyn("sub_f", fn_ty, Linkage::External)?;
    let entry = m.resolve(sub_fn)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(sub_fn)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(sub_fn)?.param(1)?.try_into()?;
    let r = b.int_sub_with_flags(lhs, rhs, SubFlags::new().nuw(), "r")?;
    let inst = InstructionView::try_from(b.resolve(r)?.as_erased())?;
    if let Some(InstructionKind::Sub(llvmkit_ir::ScalarOrVector::Scalar(s))) = inst.kind() {
        assert!(s.has_no_unsigned_wrap());
    } else {
        panic!("expected Sub");
    }
    b.ret(r)?;

    let mul_fn = key
        .globals()
        .add_function_dyn("mul_f", fn_ty, Linkage::External)?;
    let entry = m.resolve(mul_fn)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(mul_fn)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(mul_fn)?.param(1)?.try_into()?;
    let r = b.int_mul_with_flags(lhs, rhs, MulFlags::new().nuw(), "r")?;
    let inst = InstructionView::try_from(b.resolve(r)?.as_erased())?;
    if let Some(InstructionKind::Mul(llvmkit_ir::ScalarOrVector::Scalar(s))) = inst.kind() {
        assert!(s.has_no_unsigned_wrap());
    } else {
        panic!("expected Mul");
    }
    b.ret(r)?;

    let shl_fn = key
        .globals()
        .add_function_dyn("shl_f", fn_ty, Linkage::External)?;
    let entry = m.resolve(shl_fn)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(shl_fn)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(shl_fn)?.param(1)?.try_into()?;
    let r = b.int_shl_with_flags(lhs, rhs, ShlFlags::new().nuw(), "r")?;
    let inst = InstructionView::try_from(b.resolve(r)?.as_erased())?;
    if let Some(InstructionKind::Shl(llvmkit_ir::ScalarOrVector::Scalar(s))) = inst.kind() {
        assert!(s.has_no_unsigned_wrap());
    } else {
        panic!("expected Shl");
    }
    b.ret(r)?;
    Ok(())
}

/// llvmkit-specific extension of `IRBuilderTest::WrapFlags` to the
/// `exact` flag on `udiv` / `sdiv` / `lshr` / `ashr`. Upstream
/// `WrapFlags` covers nuw/nsw on `add`/`sub`/`mul`/`shl`; the `exact`
/// flag is exercised in upstream lit fixtures (`test/Assembler/flags.ll`)
/// rather than in `IRBuilderTest`. Closest IrBuilder analogue:
/// `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, WrapFlags)`.
#[test]
fn div_shr_exact_round_trip() -> Result<(), IrError> {
    let mut module = module_new!("e")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;

    let udiv_fn = key
        .globals()
        .add_function_dyn("udiv_f", fn_ty, Linkage::External)?;
    let entry = m.resolve(udiv_fn)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(udiv_fn)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(udiv_fn)?.param(1)?.try_into()?;
    let r = b.int_udiv_with_flags(lhs, rhs, UdivFlags::new().exact(), "r")?;
    let inst = InstructionView::try_from(b.resolve(r)?.as_erased())?;
    if let Some(InstructionKind::Udiv(llvmkit_ir::ScalarOrVector::Scalar(s))) = inst.kind() {
        assert!(s.is_exact());
    } else {
        panic!("expected Udiv");
    }
    b.ret(r)?;

    let sdiv_fn = key
        .globals()
        .add_function_dyn("sdiv_f", fn_ty, Linkage::External)?;
    let entry = m.resolve(sdiv_fn)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(sdiv_fn)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(sdiv_fn)?.param(1)?.try_into()?;
    let r = b.int_sdiv_with_flags(lhs, rhs, SdivFlags::new().exact(), "r")?;
    let inst = InstructionView::try_from(b.resolve(r)?.as_erased())?;
    if let Some(InstructionKind::Sdiv(llvmkit_ir::ScalarOrVector::Scalar(s))) = inst.kind() {
        assert!(s.is_exact());
    } else {
        panic!("expected Sdiv");
    }
    b.ret(r)?;

    let lshr_fn = key
        .globals()
        .add_function_dyn("lshr_f", fn_ty, Linkage::External)?;
    let entry = m.resolve(lshr_fn)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(lshr_fn)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(lshr_fn)?.param(1)?.try_into()?;
    let r = b.int_lshr_with_flags(lhs, rhs, LshrFlags::new().exact(), "r")?;
    let inst = InstructionView::try_from(b.resolve(r)?.as_erased())?;
    if let Some(InstructionKind::Lshr(llvmkit_ir::ScalarOrVector::Scalar(s))) = inst.kind() {
        assert!(s.is_exact());
    } else {
        panic!("expected Lshr");
    }
    b.ret(r)?;

    let ashr_fn = key
        .globals()
        .add_function_dyn("ashr_f", fn_ty, Linkage::External)?;
    let entry = m.resolve(ashr_fn)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let lhs: IntValue<'_, i32, _> = m.resolve(ashr_fn)?.param(0)?.try_into()?;
    let rhs: IntValue<'_, i32, _> = m.resolve(ashr_fn)?.param(1)?.try_into()?;
    let r = b.int_ashr_with_flags(lhs, rhs, AshrFlags::new().exact(), "r")?;
    let inst = InstructionView::try_from(b.resolve(r)?.as_erased())?;
    if let Some(InstructionKind::Ashr(llvmkit_ir::ScalarOrVector::Scalar(s))) = inst.kind() {
        assert!(s.is_exact());
    } else {
        panic!("expected Ashr");
    }
    b.ret(r)?;
    Ok(())
}
