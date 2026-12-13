//! DataLayout-aware analysis constant-folding tests.
//!
//! llvmkit-specific harnesses backed by `llvm/lib/Analysis/ConstantFolding.cpp`
//! and libcall availability behavior.

use llvmkit_ir::analysis::constant_folding::{
    can_constant_fold_call_to, constant_fold_call, constant_fold_cast_operand,
    constant_fold_instruction, constant_fold_load_from_const_ptr, flush_fp_constant,
};
use llvmkit_ir::instr_types::CastOpcode;
use llvmkit_ir::{
    ApFloat, ApFloatSemantics, ApInt, AttrIndex, Attribute, BinaryIntrinsic, BinaryOpcode,
    CmpPredicate, ConstantExprFlags, ConstantExprOpcode, ConstantExprOptions, ConstantFloatValue,
    ConstantIntValue, DataLayout, DenormalMode, DenormalModeKind, DenormalModeSide, DynBrand,
    FastMathFlags, FoldNonDeterminism, GepNoWrapFlags, GlobalValue, InstructionView, IntDyn,
    IntPredicate, IrBuilder, IrError, LibFunc, Linkage, NoFolder, PreservedCastFlags, RoundingMode,
    TargetLibraryInfo, UnaryOpcode, attributes::AttributeStorage, constant_fold_binary_intrinsic,
    constant_fold_binary_op_operands, constant_fold_compare_inst_operands, constant_fold_constant,
    constant_fold_extract_element_instruction, constant_fold_fp_inst_operands,
    constant_fold_inst_operands, constant_fold_integer_cast, constant_fold_load_from_const,
    constant_fold_load_from_uniform_value, constant_fold_load_through_bitcast,
    constant_fold_unary_op_operand, constant_offset_from_global, is_constant_offset_from_global,
    is_eliminable_cast_pair, lossless_inv_cast, lossless_signed_trunc, lossless_unsigned_trunc,
    module_new,
};
use llvmkit_ir::{ArrayType, Constant, Type, VectorType, lanes};
use llvmkit_ir::{
    ValueTrackingQuery, can_create_poison, can_create_undef_or_poison, is_known_not_poison,
    is_known_not_undef,
};

/// llvmkit-specific subset of `ConstantFolding.cpp::ConstantFoldLoadFromConstPtr`:
/// byte extraction from constant globals uses the module `DataLayout` endianness.
#[test]
fn load_from_const_ptr_uses_little_endian_layout() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-le")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i16_ty = m.i16_type();
    let arr_ty = ArrayType::of(i8_ty, 2);
    let init = arr_ty.const_array::<ConstantIntValue<'_, i8, _>, _>(
        key.constants(),
        [i8_ty.const_int(0x34_i8), i8_ty.const_int(0x12_i8)],
    )?;
    let g = key.globals().add_global_constant("bytes", init)?;

    let folded = constant_fold_load_from_const_ptr(
        &mut key,
        m.resolve(g)?.as_global_constant_ptr(),
        i16_ty.as_type(),
        ApInt::zero(64),
        &dl,
    )?
    .expect("constant load folds");
    let int = ConstantIntValue::<IntDyn, _>::try_from(folded)?;

    assert_eq!(int.ap_int(), ApInt::from_words(16, &[0x1234]));
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolding.cpp::FoldReinterpretLoadFromConst`:
/// a load that starts inside a constant and runs past its end folds, because
/// `ReadDataFromGlobal` leaves the bytes it cannot read zero. Upstream's answer
/// for `load i32` of `[1 x i8] [i8 7]` is `i32 7`.
#[test]
fn a_load_past_the_end_of_a_constant_reads_zero_bytes() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-oob")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let arr_ty = ArrayType::of(i8_ty, 1);
    let init = arr_ty
        .const_array::<ConstantIntValue<'_, i8, _>, _>(key.constants(), [i8_ty.const_int(7_i8)])?;
    let g = key.globals().add_global_constant("one", init)?;

    let folded = constant_fold_load_from_const_ptr(
        &mut key,
        m.resolve(g)?.as_global_constant_ptr(),
        i32_ty.as_type(),
        ApInt::zero(64),
        &dl,
    )?
    .expect("a load that starts inside the constant folds");

    assert_eq!(folded, i32_ty.const_int(7_i32).as_constant());
    Ok(())
}

/// Port of `TEST(InstructionsTest, isEliminableCastPair)`, on upstream's two
/// layouts, with `None` for its `0U`.
#[test]
fn is_eliminable_cast_pair_answers_as_upstream() -> Result<(), IrError> {
    use CastOpcode::{AddrSpaceCast, BitCast, IntToPtr, PtrToAddr, PtrToInt, Trunc, Zext};

    let m = module_new!("analysis-eliminable-cast-pair")?;
    let dl1 = DataLayout::parse("p1:32:32-p2:64:64:64:32")?;
    let int16_ty = m.i16_type().as_type();
    let int32_ty = m.i32_type().as_type();
    let int64_ty = m.i64_type().as_type();
    let ptr_ty64 = m.ptr_type_in::<0>().as_type();
    let ptr_ty32 = m.ptr_type_in::<1>().as_type();
    let ptr_ty64_32 = m.ptr_type_in::<2>().as_type();

    // Source and destination pointers have same size -> bitcast.
    assert_eq!(
        is_eliminable_cast_pair(PtrToInt, IntToPtr, ptr_ty32, int64_ty, ptr_ty32, Some(&dl1)),
        Some(BitCast)
    );

    // Source and destination have unknown sizes.
    assert_eq!(
        is_eliminable_cast_pair(PtrToInt, IntToPtr, ptr_ty32, int64_ty, ptr_ty32, None),
        None
    );

    // Middle pointer big enough -> bitcast.
    assert_eq!(
        is_eliminable_cast_pair(IntToPtr, PtrToInt, int64_ty, ptr_ty64, int64_ty, Some(&dl1)),
        Some(BitCast)
    );

    // Middle pointer too small -> fail.
    assert_eq!(
        is_eliminable_cast_pair(IntToPtr, PtrToInt, int64_ty, ptr_ty32, int64_ty, Some(&dl1)),
        None
    );

    // Destination larger than source. Pointer type same as destination.
    assert_eq!(
        is_eliminable_cast_pair(IntToPtr, PtrToInt, int16_ty, ptr_ty64, int64_ty, Some(&dl1)),
        Some(Zext)
    );

    // Destination larger than source. Pointer type different from destination.
    assert_eq!(
        is_eliminable_cast_pair(IntToPtr, PtrToInt, int16_ty, ptr_ty32, int64_ty, Some(&dl1)),
        Some(Zext)
    );

    // Destination smaller than source. Pointer type same as source.
    assert_eq!(
        is_eliminable_cast_pair(IntToPtr, PtrToInt, int64_ty, ptr_ty64, int16_ty, Some(&dl1)),
        Some(Trunc)
    );

    // Destination smaller than source. Pointer type different from source.
    assert_eq!(
        is_eliminable_cast_pair(IntToPtr, PtrToInt, int64_ty, ptr_ty32, int16_ty, Some(&dl1)),
        Some(Trunc)
    );

    // ptrtoaddr with address size != pointer size. Truncating case.
    assert_eq!(
        is_eliminable_cast_pair(
            IntToPtr,
            PtrToAddr,
            int64_ty,
            ptr_ty64_32,
            int32_ty,
            Some(&dl1)
        ),
        Some(Trunc)
    );

    // ptrtoaddr with address size != pointer size. Non-truncating case.
    assert_eq!(
        is_eliminable_cast_pair(
            IntToPtr,
            PtrToAddr,
            int32_ty,
            ptr_ty64_32,
            int32_ty,
            Some(&dl1)
        ),
        Some(BitCast)
    );

    // Test that we don't eliminate bitcasts between different address spaces,
    // or if we don't have available pointer size information.
    let dl2 = DataLayout::parse(
        "e-p:32:32:32-p1:16:16:16-p2:64:64:64-i1:8:8-i8:8:8-i16:16:16\
         -i32:32:32-i64:64:64-f32:32:32-f64:64:64-v64:64:64\
         -v128:128:128-a:0:64-s:64:64-f80:128:128-n8:16:32:64-S128",
    )?;
    let int64_ptr_ty_as1 = m.ptr_type_in::<1>().as_type();
    let int64_ptr_ty_as2 = m.ptr_type_in::<2>().as_type();

    // Cannot simplify inttoptr, addrspacecast
    assert_eq!(
        is_eliminable_cast_pair(
            IntToPtr,
            AddrSpaceCast,
            int16_ty,
            int64_ptr_ty_as1,
            int64_ptr_ty_as2,
            Some(&dl2)
        ),
        None
    );

    // Cannot simplify addrspacecast, ptrtoint
    assert_eq!(
        is_eliminable_cast_pair(
            AddrSpaceCast,
            PtrToInt,
            int64_ptr_ty_as1,
            int64_ptr_ty_as2,
            int16_ty,
            Some(&dl2)
        ),
        None
    );

    // Pass since the bitcast address spaces are the same
    assert_eq!(
        is_eliminable_cast_pair(
            IntToPtr,
            BitCast,
            int16_ty,
            int64_ptr_ty_as1,
            int64_ptr_ty_as1,
            None
        ),
        Some(IntToPtr)
    );
    Ok(())
}

/// Port of `CastInst::isEliminableCastPair` case 11 (`llvm/lib/IR/Instructions.cpp`):
/// the `ptrtoint(inttoptr x)` collapse is sized by the *pointer* size, not the
/// index size — even though this layout's index size (32) is narrower than
/// its pointer size (64), the round trip preserves the bit set above the
/// index-size boundary (bit 32), because case 11 sizes the collapse using
/// `getPointerTypeSizeInBits`, reached before the index-size arm of
/// `ConstantFoldCastOperand`.
#[test]
fn ptrtoint_of_inttoptr_uses_pointer_size() -> Result<(), IrError> {
    let mut module = module_new!("analysis-ptr-index")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64:32")?;
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let wide = i64_ty.const_ap_int(&ApInt::from_words(64, &[0x1_0000_0001]))?;
    let ptr = constant_fold_cast_operand(
        &mut key,
        CastOpcode::IntToPtr,
        wide.as_constant(),
        ptr_ty.as_type(),
        &dl,
    )?
    .expect("inttoptr folds through analysis layer");
    let folded =
        constant_fold_cast_operand(&mut key, CastOpcode::PtrToInt, ptr, i64_ty.as_type(), &dl)?
            .expect("ptrtoint folds through analysis layer");

    // Pointer size (64) equals both the i64 source and i64 destination
    // widths, so case 11 collapses the pair to a straight `BitCast` of
    // the original value: the round trip is a lossless identity, even
    // though the index size (32) would have masked off bit 32.
    assert_eq!(folded, wide.as_constant());
    Ok(())
}

/// llvmkit-specific pin for `CastInst::isEliminableCastPair` case 11 on a
/// fat-pointer/CHERI-like layout where pointer size (128) and index size (64)
/// genuinely differ: `ptrtoint(inttoptr x)` on an `i128` must collapse to `x`
/// unmasked. Sizing the collapse by index width instead of pointer width
/// would truncate the high 64 bits a real pointer round trip preserves.
#[test]
fn ptrtoint_of_inttoptr_i128_collapses_to_original_value() -> Result<(), IrError> {
    let mut module = module_new!("analysis-ptr-i128-pointer-size")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:128:128:128:64")?;
    let i128_ty = m.i128_type();
    let ptr_ty = m.ptr_type_in::<0>();
    // Bit 64 (above the 64-bit index boundary, within the 128-bit
    // pointer boundary) must survive the round trip.
    let x = i128_ty.const_ap_int(&ApInt::from_words(128, &[1, 1]))?;
    let ptr = constant_fold_cast_operand(
        &mut key,
        CastOpcode::IntToPtr,
        x.as_constant(),
        ptr_ty.as_type(),
        &dl,
    )?
    .expect("inttoptr folds through analysis layer");
    let folded =
        constant_fold_cast_operand(&mut key, CastOpcode::PtrToInt, ptr, i128_ty.as_type(), &dl)?
            .expect("ptrtoint folds through analysis layer");

    assert_eq!(folded, x.as_constant());
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolding.cpp::FoldBitCast`: a `ppc_fp128`
/// has no bitcast fold. `FoldBitCast` ends in `ConstantExpr::getBitCast`, whose
/// fold in `ConstantFold.cpp` answers null for `isPPC_FP128Ty`, because the two
/// doubles keep their memory order on every target and an `i128` does not. So
/// the answer is the `bitcast` constant expression, the one
/// `loads.ll::test_ppc_fp128` prints going the other way.
#[test]
fn a_ppc_fp128_bitcast_stays_a_constant_expression() -> Result<(), IrError> {
    let mut module = module_new!("analysis-ppc-bitcast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let ppc_ty = m.ppc_fp128_type();
    let i128_ty = m.i128_type();
    let bits = ApInt::from_words(128, &[0, 0x3ff0_0000_0000_0000]);
    let fp = ApFloat::from_bits(ApFloatSemantics::PpcDoubleDouble, &bits)?;
    let ppc = ppc_ty.const_ap_float(&fp)?.as_constant();

    let folded =
        constant_fold_cast_operand(&mut key, CastOpcode::BitCast, ppc, i128_ty.as_type(), &dl)?
            .expect("FoldBitCast always answers a constant");

    assert!(
        folded.to_string().starts_with("i128 bitcast (ppc_fp128 "),
        "{folded}"
    );
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolding.cpp::FlushFPConstant`: dynamic
/// denormal mode declines to choose a folded value for denormal inputs.
#[test]
fn dynamic_denormal_mode_declines_flush() -> Result<(), IrError> {
    let mut module = module_new!("analysis-denormal")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let denormal = ApFloat::from_bits(ApFloatSemantics::IeeeSingle, &ApInt::from_words(32, &[1]))?;
    let operand = f32_ty.const_ap_float(&denormal)?.as_constant();
    let mode = DenormalMode::new(DenormalModeKind::Dynamic, DenormalModeKind::Dynamic);

    assert_eq!(
        flush_fp_constant(&mut key, operand, mode, DenormalModeSide::Input)?,
        None
    );
    Ok(())
}

/// `FlushFPConstant`'s splat fast path flushes a scalable splat, and its
/// `isa<ConstantExpr>(Operand)` check returns a scalable splat of a
/// non-`ConstantFP` as it is.
///
/// **No upstream counterpart as a unit test.** The oracle is
/// `llvm/lib/Analysis/ConstantFolding.cpp::FlushFPConstant`: for any vector,
/// `if (auto *Splat = dyn_cast_or_null<ConstantFP>(Operand->getSplatValue()))`
/// flushes the splat value and returns `ConstantVector::getSplat` of it, and
/// only then `if (isa<ConstantExpr>(Operand)) return Operand;`, which a scalable
/// splat is upstream (a `shufflevector`). The smallest positive denormal
/// flushed with `preserve-sign` input is `+0.0`, so the flushed splat is the
/// zero vector. Before the fast path was ported, a scalable vector declined.
#[test]
fn a_scalable_splat_is_flushed_and_an_expression_is_kept() -> Result<(), IrError> {
    let mut module = module_new!("analysis-flush-splat")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let denormal = ApFloat::from_bits(ApFloatSemantics::IeeeSingle, &ApInt::from_words(32, &[1]))?;
    let element = f32_ty.const_ap_float(&denormal)?.as_constant();
    let splat = m
        .scalable_vector_type(f32_ty, lanes::<2>())?
        .const_splat(key.constants(), element)?
        .as_constant();
    let mode = DenormalMode::new(
        DenormalModeKind::PreserveSign,
        DenormalModeKind::PreserveSign,
    );
    let flushed = flush_fp_constant(&mut key, splat, mode, DenormalModeSide::Input)?
        .expect("a ConstantFP splat flushes");
    assert!(flushed.is_null_value(), "{flushed}");
    assert_eq!(flushed.ty(), splat.ty());

    let integers = m
        .scalable_vector_type(m.i32_type(), lanes::<2>())?
        .const_splat(key.constants(), m.i32_type().const_int(1_i32))?
        .as_constant();
    assert_eq!(
        flush_fp_constant(&mut key, integers, mode, DenormalModeSide::Input)?,
        Some(integers)
    );
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolding.cpp::FlushFPConstant`: FP
/// *vector* operands must flush and fold element-wise through the
/// DataLayout-aware analysis path (`constant_fold_fp_inst_operands`), not
/// just scalars — `flush_fp_constant`'s `ConstantVector`/`ConstantDataVector`
/// arms. The IR-builder `ConstantFolder` shell already folds FP vectors
/// element-wise through the target-independent core; this test is specific
/// to the analysis-layer entry point, which used to decline every FP vector.
#[test]
fn fp_vector_fadd_folds_elementwise_through_analysis_path() -> Result<(), IrError> {
    let mut module = module_new!("analysis-fp-vector")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::default();
    let f32_ty = m.f32_type();
    let i64_ty = m.i64_type();
    let vec_ty = VectorType::of(f32_ty, lanes::<2>());

    let lhs = vec_ty
        .const_vector::<ConstantFloatValue<'_, f32, _>, _>(
            key.constants(),
            [f32_ty.const_float(1.0), f32_ty.const_float(2.0)],
        )?
        .as_constant();
    let rhs = vec_ty
        .const_vector::<ConstantFloatValue<'_, f32, _>, _>(
            key.constants(),
            [f32_ty.const_float(3.0), f32_ty.const_float(4.0)],
        )?
        .as_constant();

    let folded = constant_fold_fp_inst_operands(
        &mut key,
        BinaryOpcode::Fadd,
        [lhs, rhs],
        &dl,
        DenormalMode::ieee(),
        FastMathFlags::empty(),
        FoldNonDeterminism::Allow,
    )?
    .expect("fp vector fadd folds elementwise through the analysis path");

    for (index, expected) in [(0_i64, 4.0_f64), (1, 6.0)] {
        let element = constant_fold_extract_element_instruction(
            &mut key,
            folded,
            i64_ty.const_int(index).as_constant(),
        )?
        .expect("lane extracts from the folded vector");
        let fp = ConstantFloatValue::<f32, _>::try_from(element)?;
        assert!(fp.ap_float().is_exactly_value_f64(expected));
    }
    Ok(())
}

/// Port of `ConstantFolding.cpp::ConstantFoldLoadFromConstPtr` +
/// `GlobalValue::hasDefinitiveInitializer`: an interposable (weak) constant
/// global's initializer is not authoritative — the linker may select another
/// definition — so the load declines to fold, while a strong definition folds.
#[test]
fn interposable_constant_global_load_declines_to_fold() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-interposable")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let weak = key
        .globals()
        .add_global_constant("weak_g", i32_ty.const_int(42_i32))?;
    key.globals()
        .edit_global(weak)?
        .set_linkage(Linkage::WeakAny)?;
    let strong = key
        .globals()
        .add_global_constant("strong_g", i32_ty.const_int(7_i32))?;

    assert_eq!(
        constant_fold_load_from_const_ptr(
            &mut key,
            m.resolve(weak)?.as_global_constant_ptr(),
            i32_ty.as_type(),
            ApInt::zero(64),
            &dl,
        )?,
        None,
        "interposable initializer must not fold"
    );
    let folded = constant_fold_load_from_const_ptr(
        &mut key,
        m.resolve(strong)?.as_global_constant_ptr(),
        i32_ty.as_type(),
        ApInt::zero(64),
        &dl,
    )?
    .expect("definitive initializer folds");
    assert_eq!(folded, i32_ty.const_int(7_i32).as_constant());
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolding.cpp::ConstantFoldScalarCall`:
/// modelled math libcalls can be folded when the target library reports support.
#[test]
fn foldable_libcall_sqrt_folds_constant() -> Result<(), IrError> {
    let m = module_new!("analysis-libcall")?;
    let tli = TargetLibraryInfo::default();
    let f64_ty = m.f64_type();
    let input = f64_ty
        .const_ap_float(
            &ApFloat::from_string(
                ApFloatSemantics::IeeeDouble,
                "4.0",
                RoundingMode::NearestTiesToEven,
            )?
            .0,
        )?
        .as_constant();

    assert!(can_constant_fold_call_to(LibFunc::Sqrt, &tli));
    let folded = constant_fold_call(
        LibFunc::Sqrt,
        &[input],
        f64_ty.as_type(),
        &tli,
        FoldNonDeterminism::Allow,
    )?
    .expect("sqrt(4.0) folds");
    let fp = ConstantFloatValue::<f64, _>::try_from(folded)?;

    assert!(fp.ap_float().is_exactly_value_f64(2.0));
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolding.cpp::ConstantFoldScalarCall`:
/// the `LibFunc_sqrt` arm requires non-negative APFloat input before folding.
#[test]
fn negative_sqrt_libcall_declines_without_nan() -> Result<(), IrError> {
    let m = module_new!("analysis-libcall-negative-sqrt")?;
    let tli = TargetLibraryInfo::default();
    let f64_ty = m.f64_type();
    let input = f64_ty
        .const_ap_float(
            &ApFloat::from_string(
                ApFloatSemantics::IeeeDouble,
                "-4.0",
                RoundingMode::NearestTiesToEven,
            )?
            .0,
        )?
        .as_constant();

    assert_eq!(
        constant_fold_call(
            LibFunc::Sqrt,
            &[input],
            f64_ty.as_type(),
            &tli,
            FoldNonDeterminism::Allow,
        )?,
        None
    );
    Ok(())
}

/// llvmkit-specific subset of `ConstantFolding.cpp::ConstantFoldScalarCall`:
/// an unavailable target-library entry declines the fold.
#[test]
fn llvm_null_libcall_case_declines_fold() -> Result<(), IrError> {
    let m = module_new!("analysis-libcall-null")?;
    let tli = TargetLibraryInfo::without(LibFunc::Sqrt);
    let f64_ty = m.f64_type();
    let input = f64_ty
        .const_ap_float(
            &ApFloat::from_string(
                ApFloatSemantics::IeeeDouble,
                "4.0",
                RoundingMode::NearestTiesToEven,
            )?
            .0,
        )?
        .as_constant();

    assert!(!can_constant_fold_call_to(LibFunc::Sqrt, &tli));
    assert_eq!(
        constant_fold_call(
            LibFunc::Sqrt,
            &[input],
            f64_ty.as_type(),
            &tli,
            FoldNonDeterminism::Allow,
        )?,
        None
    );
    Ok(())
}

/// llvmkit-specific subset of `TargetLibraryInfo.td` and
/// `ConstantFolding.cpp::ConstantFoldScalarCall`: every C libcall spelling
/// recognized by the analysis constant-folder switch maps to its `LibFunc`.
#[test]
fn libfunc_from_name_recognizes_constant_folding_switch_names() {
    let cases = [
        ("acos", LibFunc::Acos),
        ("acosf", LibFunc::Acosf),
        ("__acos_finite", LibFunc::AcosFinite),
        ("__acosf_finite", LibFunc::AcosfFinite),
        ("asin", LibFunc::Asin),
        ("asinf", LibFunc::Asinf),
        ("__asin_finite", LibFunc::AsinFinite),
        ("__asinf_finite", LibFunc::AsinfFinite),
        ("atan", LibFunc::Atan),
        ("atanf", LibFunc::Atanf),
        ("atan2", LibFunc::Atan2),
        ("atan2f", LibFunc::Atan2f),
        ("__atan2_finite", LibFunc::Atan2Finite),
        ("__atan2f_finite", LibFunc::Atan2fFinite),
        ("ceil", LibFunc::Ceil),
        ("ceilf", LibFunc::Ceilf),
        ("cos", LibFunc::Cos),
        ("cosf", LibFunc::Cosf),
        ("cosh", LibFunc::Cosh),
        ("coshf", LibFunc::Coshf),
        ("__cosh_finite", LibFunc::CoshFinite),
        ("__coshf_finite", LibFunc::CoshfFinite),
        ("exp", LibFunc::Exp),
        ("expf", LibFunc::Expf),
        ("__exp_finite", LibFunc::ExpFinite),
        ("__expf_finite", LibFunc::ExpfFinite),
        ("exp2", LibFunc::Exp2),
        ("exp2f", LibFunc::Exp2f),
        ("__exp2_finite", LibFunc::Exp2Finite),
        ("__exp2f_finite", LibFunc::Exp2fFinite),
        ("erf", LibFunc::Erf),
        ("erff", LibFunc::Erff),
        ("fabs", LibFunc::Fabs),
        ("fabsf", LibFunc::Fabsf),
        ("floor", LibFunc::Floor),
        ("floorf", LibFunc::Floorf),
        ("fmod", LibFunc::Fmod),
        ("fmodf", LibFunc::Fmodf),
        ("ilogb", LibFunc::Ilogb),
        ("ilogbf", LibFunc::Ilogbf),
        ("log", LibFunc::Log),
        ("logf", LibFunc::Logf),
        ("logl", LibFunc::Logl),
        ("log2", LibFunc::Log2),
        ("log2f", LibFunc::Log2f),
        ("__log2_finite", LibFunc::Log2Finite),
        ("__log2f_finite", LibFunc::Log2fFinite),
        ("log10", LibFunc::Log10),
        ("log10f", LibFunc::Log10f),
        ("__log_finite", LibFunc::LogFinite),
        ("__logf_finite", LibFunc::LogfFinite),
        ("__log10_finite", LibFunc::Log10Finite),
        ("__log10f_finite", LibFunc::Log10fFinite),
        ("logb", LibFunc::Logb),
        ("logbf", LibFunc::Logbf),
        ("log1p", LibFunc::Log1p),
        ("log1pf", LibFunc::Log1pf),
        ("nearbyint", LibFunc::Nearbyint),
        ("nearbyintf", LibFunc::Nearbyintf),
        ("pow", LibFunc::Pow),
        ("powf", LibFunc::Powf),
        ("__pow_finite", LibFunc::PowFinite),
        ("__powf_finite", LibFunc::PowfFinite),
        ("remainder", LibFunc::Remainder),
        ("remainderf", LibFunc::Remainderf),
        ("rint", LibFunc::Rint),
        ("rintf", LibFunc::Rintf),
        ("round", LibFunc::Round),
        ("roundf", LibFunc::Roundf),
        ("roundeven", LibFunc::Roundeven),
        ("roundevenf", LibFunc::Roundevenf),
        ("sin", LibFunc::Sin),
        ("sinf", LibFunc::Sinf),
        ("sinh", LibFunc::Sinh),
        ("sinhf", LibFunc::Sinhf),
        ("__sinh_finite", LibFunc::SinhFinite),
        ("__sinhf_finite", LibFunc::SinhfFinite),
        ("sqrt", LibFunc::Sqrt),
        ("sqrtf", LibFunc::Sqrtf),
        ("tan", LibFunc::Tan),
        ("tanf", LibFunc::Tanf),
        ("tanh", LibFunc::Tanh),
        ("tanhf", LibFunc::Tanhf),
        ("trunc", LibFunc::Trunc),
        ("truncf", LibFunc::Truncf),
    ];

    for (name, lib_func) in cases {
        assert_eq!(LibFunc::from_name(name), Some(lib_func), "{name}");
        assert_eq!(lib_func.name(), name);
    }
}

/// llvmkit-specific subset of `llvm/Analysis/ConstantFolding.h`: the
/// DataLayout-aware public analysis APIs are exported and usable from callers.
#[test]
fn public_analysis_constant_folding_api_surface_is_usable() -> Result<(), IrError> {
    let mut module = module_new!("analysis-api-surface")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let tli = TargetLibraryInfo::default();
    let bool_ty = m.bool_type();
    let i8_ty = m.i8_type();
    let i16_ty = m.i16_type();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let arr_ty = ArrayType::of(i8_ty, 1);
    let init = arr_ty
        .const_array::<ConstantIntValue<'_, i8, _>, _>(key.constants(), [i8_ty.const_int(0_i8)])?;
    let g = key.globals().add_global_constant("api_bytes", init)?;
    let c2_i = i32_ty.const_int(2_i32);
    let c5_i = i32_ty.const_int(5_i32);
    let c7_i = i32_ty.const_int(7_i32);
    let c2 = c2_i.as_constant();
    let c5 = c5_i.as_constant();
    let c7 = c7_i.as_constant();
    let one = f32_ty
        .const_ap_float(
            &ApFloat::from_string(
                ApFloatSemantics::IeeeSingle,
                "1.0",
                RoundingMode::NearestTiesToEven,
            )?
            .0,
        )?
        .as_constant();
    let two = f32_ty
        .const_ap_float(
            &ApFloat::from_string(
                ApFloatSemantics::IeeeSingle,
                "2.0",
                RoundingMode::NearestTiesToEven,
            )?
            .0,
        )?
        .as_constant();

    let offset = is_constant_offset_from_global(m.resolve(g)?.as_global_constant_ptr(), &dl)
        .expect("global pointer has a constant offset");
    assert_eq!(offset.offset(), &ApInt::zero(64));
    assert_eq!(constant_fold_constant(&mut key, c7, &dl, Some(&tli))?, c7);
    assert_eq!(
        constant_fold_binary_op_operands(&mut key, BinaryOpcode::Add, c2, c5, &dl)?,
        Some(c7)
    );
    assert_eq!(
        constant_fold_compare_inst_operands(
            &mut key,
            CmpPredicate::Int(IntPredicate::Eq),
            c7,
            c7,
            &dl,
            None,
        )?,
        Some(bool_ty.const_int(true).as_constant())
    );
    assert!(constant_fold_unary_op_operand(&mut key, UnaryOpcode::Fneg, one, &dl)?.is_some());
    assert!(
        constant_fold_fp_inst_operands(
            &mut key,
            BinaryOpcode::Fadd,
            [one, two],
            &dl,
            DenormalMode::ieee(),
            FastMathFlags::empty(),
            FoldNonDeterminism::Allow,
        )?
        .is_some()
    );
    assert_eq!(
        constant_fold_integer_cast(
            &mut key,
            c7,
            i16_ty.as_type(),
            llvmkit_ir::Signedness::Unsigned,
            &dl
        )?,
        Some(i16_ty.const_int(7_i16).as_constant())
    );
    assert_eq!(
        constant_fold_load_from_uniform_value(
            &mut key,
            i8_ty.const_all_ones().as_constant(),
            i16_ty.as_type(),
            &dl,
        )?,
        Some(i16_ty.const_all_ones().as_constant())
    );
    assert_eq!(
        constant_fold_binary_intrinsic(BinaryIntrinsic::Umax, c7, c7, i32_ty.as_type(), &dl)?,
        None
    );
    let one_bits = i32_ty
        .const_ap_int(&ApInt::from_words(32, &[0x3f80_0000]))?
        .as_constant();
    let bitcast = constant_fold_load_through_bitcast(&mut key, one_bits, f32_ty.as_type(), &dl)?
        .expect("equal-width integer to float load-through-bitcast folds");
    assert!(
        ConstantFloatValue::<f32, _>::try_from(bitcast)?
            .ap_float()
            .is_exactly_value_f64(1.0)
    );
    let (lossless_bitcast, bitcast_flags) = lossless_inv_cast(
        &mut key,
        one_bits,
        f32_ty.as_type(),
        CastOpcode::BitCast,
        &dl,
    )?
    .expect("bitcast is lossless");
    assert_eq!(lossless_bitcast, bitcast);
    assert_eq!(bitcast_flags, PreservedCastFlags::none());
    let (unsigned_trunc, unsigned_flags) =
        lossless_unsigned_trunc(&mut key, c7, i8_ty.as_type(), &dl)?
            .expect("small unsigned trunc fits");
    assert_eq!(unsigned_trunc, i8_ty.const_int(7_i8).as_constant());
    assert!(unsigned_flags.has_non_negative());
    let signed_source = i16_ty
        .const_ap_int(&ApInt::from_words(16, &[0x007f]))?
        .as_constant();
    let (signed_trunc, signed_flags) =
        lossless_signed_trunc(&mut key, signed_source, i8_ty.as_type(), &dl)?
            .expect("positive signed trunc preserves sign");
    assert_eq!(signed_trunc, i8_ty.const_int(127_i8).as_constant());
    assert_eq!(signed_flags, PreservedCastFlags::none());

    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("api_fold_inst", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let add = b.int_add::<i32, _, _, _>(c2_i, c5_i, "sum")?;
    let instruction = InstructionView::try_from(b.resolve(add)?.as_erased())?;
    assert_eq!(
        constant_fold_inst_operands(
            &mut key,
            &instruction,
            &[c2, c5],
            &dl,
            Some(&tli),
            FoldNonDeterminism::Allow,
        )?,
        Some(c7)
    );
    Ok(())
}

/// llvmkit-specific validation of `llvm/include/llvm/Analysis/ConstantFolding.h`:
/// the crate root exports `constant_offset_from_global` for Rust callers.
#[test]
fn crate_root_constant_offset_from_global_resolves_global_pointer() -> Result<(), IrError> {
    let mut module = module_new!("analysis-offset-root-export")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let g = key
        .globals()
        .add_global_constant("root_export", i8_ty.const_int(0_i8))?;

    let resolved = constant_offset_from_global(key.globals().ptr_offset(g, 3)?, &dl)
        .expect("global pointer plus constant offset resolves");

    assert_eq!(resolved.global(), GlobalValue::Variable(m.resolve(g)?));
    assert_eq!(resolved.offset(), &ApInt::from_words(64, &[3]));
    Ok(())
}

/// Mirrors `llvm/lib/Analysis/ConstantFolding.cpp::ConstantFoldInstOperands`
/// for `Instruction::Freeze`: only values guaranteed not to be undef or poison
/// fold through `isGuaranteedNotToBeUndefOrPoison`.
#[test]
fn freeze_folds_only_non_undef_non_poison_constants() -> Result<(), IrError> {
    let mut module = module_new!("analysis-freeze")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::default();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("freeze_fold", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let concrete = b.freeze(i32_ty.const_int(42_i32), "concrete")?;
    let undef = b.freeze(i32_ty.as_type().undef(), "undef")?;
    let poison = b.freeze(i32_ty.as_type().poison(), "poison")?;

    let concrete_inst = b.resolve(concrete)?.as_view();
    let undef_inst = b.resolve(undef)?.as_view();
    let poison_inst = b.resolve(poison)?.as_view();

    assert_eq!(
        constant_fold_instruction(&mut key, &concrete_inst, &dl, None)?,
        Some(i32_ty.const_int(42_i32).as_constant())
    );
    assert_eq!(
        constant_fold_instruction(&mut key, &undef_inst, &dl, None)?,
        None
    );
    assert_eq!(
        constant_fold_instruction(&mut key, &poison_inst, &dl, None)?,
        None
    );
    Ok(())
}

/// Pins the constant arm of `isGuaranteedNotToBeUndefOrPoison`, which
/// `ConstantFoldInstOperandsImpl`'s `case Instruction::Freeze:` asks with its
/// defaults. Among aggregates only a vector is analysed (`if
/// (C->getType()->isVectorTy())`): one folds when it holds no `undef`
/// (`containsUndefElement`), no `poison` and no constant expression
/// (`containsConstantExpression`), and a zero holds none. A struct or an array
/// of integers is no vector, falls through every later arm, and does not fold.
/// Regression: the folder kept its own copy of the routine, which walked
/// arrays and structs and counted a `getelementptr` lane as well defined.
/// llvmkit-specific (D11): no upstream fixture freezes these constants.
#[test]
fn freeze_folds_a_vector_constant_but_no_other_aggregate() -> Result<(), IrError> {
    let mut module = module_new!("analysis-freeze-aggregates")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::default();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i32_ty.const_int(0_i32))?;
    let fn_ty = m.function_type_no_parameters(m.void_type())?;
    let f = key
        .globals()
        .add_function_dyn("freeze_aggregates", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let one = i32_ty.const_int(1_i32).as_constant();
    let two = i32_ty.const_int(2_i32).as_constant();
    let undef = i32_ty.as_type().undef().as_constant();
    let pair = VectorType::of(i32_ty, lanes::<2>());
    let global = m.resolve(g)?.as_global_constant_ptr();
    let offset = key.globals().ptr_offset(g, 4)?;
    let record = m
        .struct_type([i32_ty.as_type(), i32_ty.as_type()])?
        .const_struct(key.constants(), [one, two])?
        .as_constant();
    let array = ArrayType::of(i32_ty, 2)
        .const_array(key.constants(), [one, two])?
        .as_constant();
    let pointer_pair = VectorType::of(ptr_ty, lanes::<2>());
    let cases = [
        (
            pair.const_vector(key.constants(), [one, two])?
                .as_constant(),
            true,
        ),
        (pair.as_type().null_value().expect("a zero vector"), true),
        (
            pair.const_vector(key.constants(), [undef, one])?
                .as_constant(),
            false,
        ),
        (
            pointer_pair
                .const_vector(key.constants(), [global, offset])?
                .as_constant(),
            false,
        ),
        (
            pointer_pair
                .const_vector(key.constants(), [global, global])?
                .as_constant(),
            true,
        ),
        (record, false),
        (array, false),
    ];
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let mut frozen = Vec::new();
    for (operand, expected) in cases {
        frozen.push((operand, expected, b.freeze(operand, "frozen")?));
    }
    b.ret_void()?;
    for (operand, expected, id) in frozen {
        let instruction = m.resolve(id)?.as_view();
        let folded = constant_fold_instruction(&mut key, &instruction, &dl, None)?;
        assert_eq!(folded == Some(operand), expected, "{operand}");
    }

    Ok(())
}

/// A `freeze` of one of llvmkit's compact constants folds as a `freeze` of the
/// constant expression it prints as. `isGuaranteedNotToBeUndefOrPoison` reaches
/// that expression through its `dyn_cast<Operator>` arm:
///
/// - `try_delta_from` prints as the operand
///   `test/Transforms/InstSimplify/freeze.ll::ptrdiff`'s `CHECK` block
///   returns, `sub (i64 ptrtoint (ptr @a to i64), i64 ptrtoint (ptr @b to
///   i64))`. A `sub` without `nuw` or `nsw` and two casts create nothing, and
///   the casts' operands are global variables, so it folds.
/// - `try_delta_from_plus` adds an `i64` to that `sub`, and an `add` without
///   flags creates nothing either. A zero addend is the `sub` itself
///   (`Constant::kind` classifies it so, after `getBinOpIdentity`'s fold).
/// - `ptr_offset` prints as `getelementptr inbounds (i8, ptr @a, i64 4)`.
///   `inbounds` is a poison-generating flag (`Operator::hasPoisonGeneratingFlags`),
///   so `canCreateUndefOrPoison` says it can create poison and the `freeze`
///   stays, as `test/Transforms/SCCP/freeze.ll::maybe_poison`'s `add nuw` does.
///   The flag says nothing about `undef`, so it is not `undef`.
///
/// llvmkit-specific (D11): no upstream fixture can spell a compact form.
/// Regression: at `beeaa68` the routine reached its operator arm only for an
/// instruction, so neither delta folded, where the folder's own copy of the
/// routine, deleted in that commit, had folded both.
#[test]
fn freeze_reads_a_compact_constant_as_the_expression_it_prints_as() -> Result<(), IrError> {
    let mut module = module_new!("analysis-freeze-compact")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::default();
    let i32_ty = m.i32_type();
    let a = key
        .globals()
        .add_global_constant("a", i32_ty.const_int(0_i32))?;
    let other = key
        .globals()
        .add_global_constant("b", i32_ty.const_int(0_i32))?;
    let fn_ty = m.function_type_no_parameters(m.void_type())?;
    let f = key
        .globals()
        .add_function_dyn("freeze_compact", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let query = ValueTrackingQuery::new(&dl);

    let delta = key.globals().try_delta_from(a, other)?.as_constant();
    assert_eq!(
        delta.to_string(),
        "i64 sub (i64 ptrtoint (ptr @a to i64), i64 ptrtoint (ptr @b to i64))"
    );
    assert!(!can_create_poison(delta.as_erased(), true));

    let delta_plus = key
        .globals()
        .try_delta_from_plus(a, other, 7)?
        .as_constant();
    assert!(!can_create_undef_or_poison(delta_plus.as_erased(), true));
    let delta_plus_zero = key
        .globals()
        .try_delta_from_plus(a, other, 0)?
        .as_constant();

    let offset = key.globals().ptr_offset(a, 4)?;
    assert_eq!(
        offset.to_string(),
        "ptr getelementptr inbounds (i8, ptr @a, i64 4)"
    );
    assert!(can_create_poison(offset.as_erased(), true));
    assert!(!can_create_poison(offset.as_erased(), false));
    assert!(!is_known_not_poison(offset.as_erased(), &query)?);
    assert!(is_known_not_undef(offset.as_erased(), &query)?);
    let cases = [
        (delta, true),
        (delta_plus, true),
        (delta_plus_zero, true),
        (offset, false),
    ];
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let mut frozen = Vec::new();
    for (operand, expected) in cases {
        frozen.push((operand, expected, b.freeze(operand, "frozen")?));
    }
    b.ret_void()?;
    for (operand, expected, id) in frozen {
        let instruction = m.resolve(id)?.as_view();
        let folded = constant_fold_instruction(&mut key, &instruction, &dl, None)?;
        assert_eq!(folded == Some(operand), expected, "{operand}");
    }

    Ok(())
}

/// llvmkit-specific subset of
/// `llvm/lib/Analysis/ConstantFolding.cpp::IsConstantOffsetFromGlobal`,
/// `ConstantFoldLoadFromConstPtr`, and `ConstantFoldLoadThroughBitcast`:
/// recursive GEP offsets into globals feed load-through-bitcast folding.
#[test]
fn recursive_gep_load_through_bitcast_from_global_folds() -> Result<(), IrError> {
    let mut module = module_new!("analysis-recursive-gep-load")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let f32_ty = m.f32_type();
    let arr_ty = ArrayType::of(i32_ty, 2);
    let init = arr_ty.const_array::<ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [
            i32_ty.const_int(0x3f80_0000_i32),
            i32_ty.const_int(0x4000_0000_i32),
        ],
    )?;
    let g = key.globals().add_global_constant("fp_bits", init)?;
    let zero = i64_ty.const_zero();
    let one = i64_ty.const_int(1_i64);
    let gep = key.constants().constant_expr_with_options(
        m.ptr_type_in::<0>().as_type(),
        ConstantExprOpcode::GetElementPtr,
        [
            m.resolve(g)?.as_global_constant_ptr().as_erased(),
            zero.as_erased(),
            one.as_erased(),
        ],
        [],
        [],
        ConstantExprOptions::new().source_ty(arr_ty.as_type()),
    )?;

    let resolved = constant_offset_from_global(gep, &dl)
        .expect("recursive GEP offset resolves to the base global");
    assert_eq!(resolved.global(), GlobalValue::Variable(m.resolve(g)?));
    assert_eq!(resolved.offset(), &ApInt::from_words(64, &[4]));

    let folded =
        constant_fold_load_from_const_ptr(&mut key, gep, f32_ty.as_type(), ApInt::zero(64), &dl)?
            .expect("GEP to i32 bits folds as a load-through-bitcast to f32");
    let fp = ConstantFloatValue::<f32, _>::try_from(folded)?;

    assert!(fp.ap_float().is_exactly_value_f64(2.0));
    Ok(())
}

/// Mirrors `llvm/lib/Analysis/ConstantFolding.cpp::ConstantFoldLoadThroughBitcast`:
/// non-integral pointer address spaces decline non-null pointer/int bitcasts.
#[test]
fn non_integral_pointer_load_through_bitcast_declines() -> Result<(), IrError> {
    let mut module = module_new!("analysis-non-integral-bitcast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64-p1:64:64:64-ni:1")?;
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let ptr1_ty = m.ptr_type_in::<1>();
    let g = key
        .globals()
        .global_builder("ni_global", i8_ty.as_type())
        .constant()
        .address_space(llvmkit_ir::address_space::<1>())
        .initializer(i8_ty.const_int(0_i8))
        .build()?;

    assert!(dl.is_non_integral_address_space(llvmkit_ir::address_space::<1>()));
    assert_eq!(
        constant_fold_load_through_bitcast(
            &mut key,
            m.resolve(g)?.as_global_constant_ptr(),
            i64_ty.as_type(),
            &dl
        )?,
        None
    );
    assert_eq!(
        constant_fold_load_through_bitcast(
            &mut key,
            i64_ty.const_int(1_i64).as_constant(),
            ptr1_ty.as_type(),
            &dl,
        )?,
        None
    );
    Ok(())
}

/// Mirrors `llvm/lib/Analysis/ConstantFolding.cpp::getInstrDenormalMode` and
/// `llvm/lib/IR/Function.cpp::Function::getDenormalMode`: function string
/// attributes supply denormal mode, and `denormal-fp-math-f32` overrides the
/// generic `denormal-fp-math` mode for f32 operations.
#[test]
fn function_denormal_f32_attribute_overrides_generic_mode() -> Result<(), IrError> {
    let mut module = module_new!("analysis-denormal-attrs")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::default();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type_no_parameters(f32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("denormal_attr", fn_ty, Linkage::External)?;
    let mut edit = key.globals().edit_function(f)?;
    edit.set_string_attribute(AttrIndex::Function, "denormal-fp-math", "ieee,ieee")?;
    edit.set_string_attribute(
        AttrIndex::Function,
        "denormal-fp-math-f32",
        "positive-zero,positive-zero",
    )?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let denormal = ApFloat::from_bits(ApFloatSemantics::IeeeSingle, &ApInt::from_words(32, &[1]))?;
    assert!(denormal.is_denormal());
    let lhs = f32_ty.const_ap_float(&denormal)?;
    let rhs = f32_ty.const_ap_float(&denormal)?;
    let add = b.fp_add::<f32, _, _, _>(lhs, rhs, "sum")?;
    let instruction = InstructionView::try_from(b.resolve(add)?.as_erased())?;

    let folded = constant_fold_instruction(&mut key, &instruction, &dl, None)?
        .expect("f32 denormal inputs fold after f32 attribute flush");
    let fp = ConstantFloatValue::<f32, _>::try_from(folded)?;

    assert!(fp.ap_float().is_pos_zero());
    Ok(())
}

/// Mirrors `llvm/lib/Analysis/ConstantFolding.cpp::getInstrDenormalMode` and
/// `llvm/lib/IR/Function.cpp::Function::getDenormalMode`: numbered function
/// attribute groups participate in the same denormal lookup as inline attrs.
#[test]
fn function_denormal_attribute_group_overrides_generic_mode() -> Result<(), IrError> {
    let mut module = module_new!("analysis-denormal-attr-group")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::default();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type_no_parameters(f32_ty)?;
    let mut group = AttributeStorage::new();
    group.add(
        AttrIndex::Function,
        Attribute::<DynBrand>::string("denormal-fp-math", "ieee,ieee"),
    );
    group.add(
        AttrIndex::Function,
        Attribute::<DynBrand>::string("denormal-fp-math-f32", "positive-zero,positive-zero"),
    );
    key.set_attribute_group(0, group)?;
    let f = key
        .globals()
        .function_builder::<f32, _>("denormal_attr", fn_ty)
        .linkage(Linkage::External)
        .function_attr_group(0)
        .build()?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let denormal = ApFloat::from_bits(ApFloatSemantics::IeeeSingle, &ApInt::from_words(32, &[1]))?;
    let lhs = f32_ty.const_ap_float(&denormal)?;
    let rhs = f32_ty.const_ap_float(&denormal)?;
    let add = b.fp_add::<f32, _, _, _>(lhs, rhs, "sum")?;
    let instruction = InstructionView::try_from(b.resolve(add)?.as_erased())?;

    let folded = constant_fold_instruction(&mut key, &instruction, &dl, None)?
        .expect("f32 denormal inputs fold after attribute-group f32 flush");
    let fp = ConstantFloatValue::<f32, _>::try_from(folded)?;

    assert!(fp.ap_float().is_pos_zero());
    Ok(())
}

/// llvmkit-specific subset of `llvm/lib/Analysis/ConstantFolding.cpp`:
/// host-libm-dependent libcalls decline under deterministic folding, while
/// APFloat-native libcalls such as sqrt remain foldable.
#[test]
fn determinism_deny_declines_host_libm_but_keeps_apfloat_sqrt() -> Result<(), IrError> {
    let m = module_new!("analysis-libm-determinism")?;
    let tli = TargetLibraryInfo::default();
    let f64_ty = m.f64_type();
    let zero = f64_ty
        .const_ap_float(
            &ApFloat::from_string(
                ApFloatSemantics::IeeeDouble,
                "0.0",
                RoundingMode::NearestTiesToEven,
            )?
            .0,
        )?
        .as_constant();
    let four = f64_ty
        .const_ap_float(
            &ApFloat::from_string(
                ApFloatSemantics::IeeeDouble,
                "4.0",
                RoundingMode::NearestTiesToEven,
            )?
            .0,
        )?
        .as_constant();

    assert!(can_constant_fold_call_to(LibFunc::Cos, &tli));
    assert_eq!(
        constant_fold_call(
            LibFunc::Cos,
            &[zero],
            f64_ty.as_type(),
            &tli,
            FoldNonDeterminism::Deny,
        )?,
        None
    );

    let folded = constant_fold_call(
        LibFunc::Sqrt,
        &[four],
        f64_ty.as_type(),
        &tli,
        FoldNonDeterminism::Deny,
    )?
    .expect("APFloat-native sqrt folds even when host libm folds are denied");
    let fp = ConstantFloatValue::<f64, _>::try_from(folded)?;

    assert!(fp.ap_float().is_exactly_value_f64(2.0));
    Ok(())
}

/// Mirrors `ConstantFoldFPInstOperands`'s non-determinism guard in
/// `llvm/lib/Analysis/ConstantFolding.cpp`: under `FoldNonDeterminism::Deny`,
/// an FP instruction carrying `nsz` must decline to fold even though its
/// operands are perfectly foldable constants — a later optimization pass
/// could change the answer once `nsz` is exploited. `Allow` still folds the
/// very same instruction, proving the decline is FMF-driven, not a general
/// failure to fold. Exercises `constant_fold_inst_operands`, the only
/// production path that threads a real instruction's fast-math flags to
/// `constant_fold_fp_inst_operands`.
#[test]
fn deny_declines_fp_binop_with_nsz_flag() -> Result<(), IrError> {
    let mut module = module_new!("analysis-fp-determinism-nsz")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::default();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type_no_parameters(f32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("nsz_fadd", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let one = f32_ty.const_float(1.0);
    let two = f32_ty.const_float(2.0);
    let add = b.fp_add_fmf::<f32, _, _, _>(one, two, FastMathFlags::NO_SIGNED_ZEROS, "sum")?;
    let instruction = InstructionView::try_from(b.resolve(add)?.as_erased())?;
    let operands = [one.as_constant(), two.as_constant()];

    assert_eq!(
        constant_fold_inst_operands(
            &mut key,
            &instruction,
            &operands,
            &dl,
            None,
            FoldNonDeterminism::Deny,
        )?,
        None,
        "an nsz FP op must decline to fold under deterministic folding"
    );
    let folded = constant_fold_inst_operands(
        &mut key,
        &instruction,
        &operands,
        &dl,
        None,
        FoldNonDeterminism::Allow,
    )?
    .expect("the same nsz FP op still folds when non-determinism is allowed");
    let fp = ConstantFloatValue::<f32, _>::try_from(folded)?;

    assert!(fp.ap_float().is_exactly_value_f64(3.0));
    Ok(())
}

// --------------------------------------------------------------------------
// `ConstantFoldCompareInstOperands` pointer/integer rewrites
// (`llvm/lib/Analysis/ConstantFolding.cpp::ConstantFoldCompareInstOperands`)
// --------------------------------------------------------------------------

/// fold #1: `icmp pred (inttoptr x), null` -> `icmp pred x, 0`
/// (`ConstantFolding.cpp::ConstantFoldCompareInstOperands`).
#[test]
fn inttoptr_vs_null_folds_via_integer_compare() -> Result<(), IrError> {
    let mut module = module_new!("analysis-inttoptr-vs-null")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let five = i64_ty.const_int(5_i64).as_constant();
    let lhs = key.constants().constant_expr(
        ptr_ty.as_type(),
        ConstantExprOpcode::IntToPtr,
        [five.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let null = ptr_ty.const_null().as_constant();

    let folded = constant_fold_compare_inst_operands(
        &mut key,
        CmpPredicate::Int(IntPredicate::Eq),
        lhs,
        null,
        &dl,
        None,
    )?
    .expect("inttoptr-vs-null rewrites to an integer compare that folds");

    assert_eq!(folded, m.bool_type().const_int(false).as_constant());
    Ok(())
}

/// fold #2: `icmp pred (ptrtoint x), 0` -> `icmp pred x, null`
/// (`ConstantFolding.cpp::ConstantFoldCompareInstOperands`). A non-weak, non-alias global's
/// address is provably non-null in address space 0, so the rewritten
/// pointer compare folds all the way to a concrete bool through the
/// target-independent `evaluateICmpRelation` port.
#[test]
fn ptrtoint_eq_null_folds_to_false_for_nonweak_global() -> Result<(), IrError> {
    let mut module = module_new!("analysis-ptrtoint-eq-null")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;
    let ptrtoint = key.constants().constant_expr(
        i64_ty.as_type(),
        ConstantExprOpcode::PtrToInt,
        [m.resolve(g)?.as_global_constant_ptr().as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let zero = i64_ty.const_zero().as_constant();

    let folded = constant_fold_compare_inst_operands(
        &mut key,
        CmpPredicate::Int(IntPredicate::Eq),
        ptrtoint,
        zero,
        &dl,
        None,
    )?
    .expect("ptrtoint-vs-zero rewrites to a pointer compare that folds");

    assert_eq!(folded, m.bool_type().const_int(false).as_constant());
    Ok(())
}

/// fold #3 (`inttoptr` branch): `icmp pred (inttoptr x), (inttoptr y)` ->
/// `icmp pred x, y` (`ConstantFolding.cpp::ConstantFoldCompareInstOperands`).
#[test]
fn inttoptr_pair_ult_folds_via_integer_compare() -> Result<(), IrError> {
    let mut module = module_new!("analysis-inttoptr-pair-ult")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let four = i64_ty.const_int(4_i64).as_constant();
    let eight = i64_ty.const_int(8_i64).as_constant();
    let lhs = key.constants().constant_expr(
        ptr_ty.as_type(),
        ConstantExprOpcode::IntToPtr,
        [four.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let rhs = key.constants().constant_expr(
        ptr_ty.as_type(),
        ConstantExprOpcode::IntToPtr,
        [eight.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;

    let folded = constant_fold_compare_inst_operands(
        &mut key,
        CmpPredicate::Int(IntPredicate::Ult),
        lhs,
        rhs,
        &dl,
        None,
    )?
    .expect("matching inttoptr pair rewrites to an integer compare that folds");

    assert_eq!(folded, m.bool_type().const_int(true).as_constant());
    Ok(())
}

/// fold #3 (`ptrtoint` branch): `icmp pred (ptrtoint x), (ptrtoint y)` ->
/// `icmp pred x, y` (`ConstantFolding.cpp::ConstantFoldCompareInstOperands`). Two distinct,
/// non-alias, non-interposable globals are never provably equal, so the
/// rewritten pointer compare folds to `false` for `eq`.
#[test]
fn ptrtoint_pair_eq_folds_via_pointer_operand_compare() -> Result<(), IrError> {
    let mut module = module_new!("analysis-ptrtoint-pair-eq")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let g1 = key
        .globals()
        .add_global_constant("g1", i8_ty.const_int(0_i8))?;
    let g2 = key
        .globals()
        .add_global_constant("g2", i8_ty.const_int(0_i8))?;
    let lhs = key.constants().constant_expr(
        i64_ty.as_type(),
        ConstantExprOpcode::PtrToInt,
        [m.resolve(g1)?.as_global_constant_ptr().as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;
    let rhs = key.constants().constant_expr(
        i64_ty.as_type(),
        ConstantExprOpcode::PtrToInt,
        [m.resolve(g2)?.as_global_constant_ptr().as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;

    let folded = constant_fold_compare_inst_operands(
        &mut key,
        CmpPredicate::Int(IntPredicate::Eq),
        lhs,
        rhs,
        &dl,
        None,
    )?
    .expect("matching ptrtoint pair rewrites to a pointer compare that folds");

    assert_eq!(folded, m.bool_type().const_int(false).as_constant());
    Ok(())
}

/// fold #4: base+offset stripping, `(base+off1) pred (base+off2)` ->
/// `off1 pred off2` (`ConstantFolding.cpp::ConstantFoldCompareInstOperands`). Unsigned
/// ordering predicates require every stripped GEP to be `inbounds` (upstream
/// passes `AllowNonInbounds = IsEqPred`, false here); both GEPs below are.
#[test]
fn same_base_inbounds_gep_ult_folds_via_offset_compare() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-base-offset-inbounds")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;
    let base = m.resolve(g)?.as_global_constant_ptr();
    let four = i64_ty.const_int(4_i64).as_constant();
    let eight = i64_ty.const_int(8_i64).as_constant();
    let inbounds = ConstantExprOptions::new()
        .source_ty(i8_ty.as_type())
        .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS));
    let lhs = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [base.as_erased(), four.as_erased()],
        [],
        [],
        inbounds.clone(),
    )?;
    let rhs = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [base.as_erased(), eight.as_erased()],
        [],
        [],
        inbounds,
    )?;

    let folded = constant_fold_compare_inst_operands(
        &mut key,
        CmpPredicate::Int(IntPredicate::Ult),
        lhs,
        rhs,
        &dl,
        None,
    )?
    .expect("same-base inbounds GEP offsets fold via offset comparison");

    assert_eq!(folded, m.bool_type().const_int(true).as_constant());
    Ok(())
}

/// fold #4, equality case: upstream allows stripping non-`inbounds` GEPs for
/// `eq`/`ne` (`AllowNonInbounds = IsEqPred = true`), unlike the ordering
/// case above.
#[test]
fn non_inbounds_same_base_gep_eq_still_folds() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-base-offset-noninbounds-eq")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;
    let base = m.resolve(g)?.as_global_constant_ptr();
    let four = i64_ty.const_int(4_i64).as_constant();
    let eight = i64_ty.const_int(8_i64).as_constant();
    let lhs = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [base.as_erased(), four.as_erased()],
        [],
        [],
        ConstantExprOptions::new().source_ty(i8_ty.as_type()),
    )?;
    let rhs = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [base.as_erased(), eight.as_erased()],
        [],
        [],
        ConstantExprOptions::new().source_ty(i8_ty.as_type()),
    )?;

    let folded = constant_fold_compare_inst_operands(
        &mut key,
        CmpPredicate::Int(IntPredicate::Eq),
        lhs,
        rhs,
        &dl,
        None,
    )?
    .expect("non-inbounds same-base GEP offsets still fold for eq");

    assert_eq!(folded, m.bool_type().const_int(false).as_constant());
    Ok(())
}

/// fold #4 soundness guard: unlike the `eq` case above, a non-`inbounds` GEP
/// pair must *not* fold under an unsigned ordering predicate — non-inbounds
/// pointer arithmetic can wrap, so raw offset order would not necessarily
/// match actual address order. Proves the port preserves upstream's
/// `AllowNonInbounds = IsEqPred` guard instead of over-folding.
#[test]
fn non_inbounds_same_base_gep_ult_declines_to_fold() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-base-offset-noninbounds-ult")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;
    let base = m.resolve(g)?.as_global_constant_ptr();
    let four = i64_ty.const_int(4_i64).as_constant();
    let eight = i64_ty.const_int(8_i64).as_constant();
    let lhs = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [base.as_erased(), four.as_erased()],
        [],
        [],
        ConstantExprOptions::new().source_ty(i8_ty.as_type()),
    )?;
    let rhs = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [base.as_erased(), eight.as_erased()],
        [],
        [],
        ConstantExprOptions::new().source_ty(i8_ty.as_type()),
    )?;

    assert_eq!(
        constant_fold_compare_inst_operands(
            &mut key,
            CmpPredicate::Int(IntPredicate::Ult),
            lhs,
            rhs,
            &dl,
            None,
        )?,
        None,
        "non-inbounds GEPs must not fold under an unsigned ordering predicate"
    );
    Ok(())
}

/// Same-base guard for llvmkit's compact `GepOffset` encoding. Unlike the
/// `Expr`-form GEP pair above (whose `base` operand is one shared `Constant`
/// handle reused for both sides), these two pointers are each built through
/// an independent `Globals::ptr_offset` call, so the fold has to reach
/// the shared `@g` by stripping rather than by being handed it.
///
/// This fixture has outlived one bug and one design change. The bug:
/// `strip_and_accumulate_constant_offset` could not resolve a `GepOffset`'s
/// `base_id` (it names the host global directly, never through a `Constant`
/// wrapper) and bailed with zero accumulated offset. The design change:
/// `intern_constant_gep_offset` now uniques on `(type, global, offset)`, so
/// two `ptr_offset(4)` calls on the same global are one arena node — which is
/// what makes the `==` base comparison here mean what upstream's
/// `Stripped0 == Stripped1` means.
#[test]
fn same_base_gep_offset_ult_folds_via_offset_compare() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-offset-base-offset-ult")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;
    let lhs = key.globals().ptr_offset(g, 4)?;
    let rhs = key.globals().ptr_offset(g, 8)?;

    let folded = constant_fold_compare_inst_operands(
        &mut key,
        CmpPredicate::Int(IntPredicate::Ult),
        lhs,
        rhs,
        &dl,
        None,
    )?
    .expect("same-base GepOffset pointers fold via offset comparison");

    assert_eq!(folded, m.bool_type().const_int(true).as_constant());
    Ok(())
}

/// Composed variant of the guard above: each side is a further `getelementptr`
/// constant expression over a separately-requested `ptr_offset` mid (`@g + 4`
/// on both sides). Exercises the `GepOffset` peel arm as reached mid-walk from
/// an outer `Expr::GetElementPtr` layer rather than as the top-level constant,
/// and proves the accumulated offset sums across both peeled layers
/// (4 + 1 = 5 vs. 4 + 2 = 6, not just the outer layer's 1 vs. 2).
///
/// The two `ptr_offset(4)` calls used to mint two arena-distinct mids, which
/// is what the peel had to see through; since constants are uniqued they are
/// one node, and that scenario is no longer representable. The layer-summing
/// property the fixture actually asserts is unaffected.
#[test]
fn nested_gep_over_gep_offset_mid_folds_via_offset_compare() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-offset-nested-mid-ult")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i8_ty.const_int(0_i8))?;
    let mid_lhs = key.globals().ptr_offset(g, 4)?;
    let mid_rhs = key.globals().ptr_offset(g, 4)?;
    let one = i64_ty.const_int(1_i64).as_constant();
    let two = i64_ty.const_int(2_i64).as_constant();
    let inbounds = ConstantExprOptions::new()
        .source_ty(i8_ty.as_type())
        .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS));
    let lhs = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [mid_lhs.as_erased(), one.as_erased()],
        [],
        [],
        inbounds.clone(),
    )?;
    let rhs = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [mid_rhs.as_erased(), two.as_erased()],
        [],
        [],
        inbounds,
    )?;

    let folded = constant_fold_compare_inst_operands(
        &mut key,
        CmpPredicate::Int(IntPredicate::Ult),
        lhs,
        rhs,
        &dl,
        None,
    )?
    .expect("nested GEPs over independently-built same-base mids fold");

    assert_eq!(folded, m.bool_type().const_int(true).as_constant());
    Ok(())
}

/// Soundness guard for the two fixtures above: uniquing must collapse only
/// what is genuinely the same constant. Two `ptr_offset` pointers into two
/// distinct globals key differently, so they stay distinct arena nodes and
/// must not fold.
#[test]
fn different_base_gep_offset_declines_to_fold() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-offset-different-base")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let g1 = key
        .globals()
        .add_global_constant("g1", i8_ty.const_int(0_i8))?;
    let g2 = key
        .globals()
        .add_global_constant("g2", i8_ty.const_int(0_i8))?;
    let lhs = key.globals().ptr_offset(g1, 4)?;
    let rhs = key.globals().ptr_offset(g2, 8)?;

    assert_eq!(
        constant_fold_compare_inst_operands(
            &mut key,
            CmpPredicate::Int(IntPredicate::Ult),
            lhs,
            rhs,
            &dl,
            None,
        )?,
        None,
        "pointers into two different globals must not fold"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// D9: `SymbolicallyEvaluateGEP` symbolic offset evaluation
// ---------------------------------------------------------------------------

/// Mirrors `llvm/lib/Analysis/ConstantFolding.cpp::SymbolicallyEvaluateGEP`
/// (`SymbolicallyEvaluateGEP`), the headline case: an all-constant-index GEP over a
/// sized element type canonicalises to a single `i8`-element GEP carrying
/// the total byte offset — `getelementptr i32, ptr @g, i64 4` folds to
/// `getelementptr inbounds (i8, ptr @g, i64 16)`, exactly the compact
/// `Globals::ptr_offset` encoding.
#[test]
fn gep_i32_index_canonicalizes_to_i8_offset() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-symbolic-i32")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i32_ty.const_int(0_i32))?;
    let four = i64_ty.const_int(4_i64).as_constant();
    let gep = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [
            m.resolve(g)?.as_global_constant_ptr().as_erased(),
            four.as_erased(),
        ],
        [],
        [],
        ConstantExprOptions::new()
            .source_ty(i32_ty.as_type())
            .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS)),
    )?;

    let folded = constant_fold_constant(&mut key, gep, &dl, None)?;

    assert_eq!(
        folded.to_string(),
        key.globals().ptr_offset(g, 16)?.to_string()
    );
    let resolved = constant_offset_from_global(folded, &dl)
        .expect("canonical i8 GEP resolves to base + offset");
    assert_eq!(resolved.global(), GlobalValue::Variable(m.resolve(g)?));
    assert_eq!(resolved.offset(), &ApInt::from_words(64, &[16]));
    Ok(())
}

/// Pins `ConstantFoldConstantImpl`'s opening `if (!isa<ConstantVector>(C) &&
/// !isa<ConstantExpr>(C)) return const_cast<Constant *>(C);`, and the
/// `ConstantVector::get(Ops)` it ends with. The `getelementptr i32` that
/// `gep_i32_index_canonicalizes_to_i8_offset` folds is left alone inside an
/// array and inside a struct, because neither is a `ConstantVector`, and is
/// folded inside a vector, which is. Regression: every element list was
/// folded. llvmkit-specific (D11): no upstream test isolates the gate.
#[test]
fn only_a_vector_or_an_expression_is_folded_as_a_constant() -> Result<(), IrError> {
    let mut module = module_new!("analysis-fold-constant-gate")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i32_ty.const_int(0_i32))?;
    let gep = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [
            m.resolve(g)?.as_global_constant_ptr().as_erased(),
            m.i64_type().const_int(4_i64).as_constant().as_erased(),
        ],
        [],
        [],
        ConstantExprOptions::new()
            .source_ty(i32_ty.as_type())
            .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS)),
    )?;
    let canonical = key.globals().ptr_offset(g, 16)?.to_string();
    assert_eq!(
        constant_fold_constant(&mut key, gep, &dl, None)?.to_string(),
        canonical
    );

    let array = ArrayType::of(ptr_ty, 1)
        .const_array(key.constants(), [gep])?
        .as_constant();
    assert_eq!(constant_fold_constant(&mut key, array, &dl, None)?, array);
    let pair = m.struct_type([ptr_ty.as_type()])?;
    let record = pair.const_struct(key.constants(), [gep])?.as_constant();
    assert_eq!(constant_fold_constant(&mut key, record, &dl, None)?, record);

    let vector = VectorType::of(ptr_ty, lanes::<1>())
        .const_vector(key.constants(), [gep])?
        .as_constant();
    let folded = constant_fold_constant(&mut key, vector, &dl, None)?;
    assert_ne!(folded, vector);
    assert_eq!(
        folded
            .aggregate_element(0)
            .expect("a one-lane vector")
            .to_string(),
        canonical
    );
    Ok(())
}

/// Mirrors `SymbolicallyEvaluateGEP`'s "if this is a GEP of a GEP, fold it
/// all into a single GEP" merge in `SymbolicallyEvaluateGEP`: two
/// nested inbounds GEPs (`ptr @g, i64 1` twice, over `i32`) collapse to one
/// canonical `i8` GEP carrying the combined offset (4 + 4 = 8).
#[test]
fn nested_gep_merges_into_single_i8_offset() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-symbolic-nested")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i32_ty.const_int(0_i32))?;
    let one = i64_ty.const_int(1_i64).as_constant();
    let inbounds = ConstantExprOptions::new()
        .source_ty(i32_ty.as_type())
        .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS));
    let inner = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [
            m.resolve(g)?.as_global_constant_ptr().as_erased(),
            one.as_erased(),
        ],
        [],
        [],
        inbounds.clone(),
    )?;
    let outer = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [inner.as_erased(), one.as_erased()],
        [],
        [],
        inbounds,
    )?;

    let folded = constant_fold_constant(&mut key, outer, &dl, None)?;

    assert_eq!(
        folded.to_string(),
        key.globals().ptr_offset(g, 8)?.to_string()
    );
    let resolved = constant_offset_from_global(folded, &dl)
        .expect("merged nested GEP resolves to base + offset");
    assert_eq!(resolved.global(), GlobalValue::Variable(m.resolve(g)?));
    assert_eq!(resolved.offset(), &ApInt::from_words(64, &[8]));
    Ok(())
}

/// D9 zero-offset case: `SymbolicallyEvaluateGEP`'s tail always builds
/// `getelementptr i8, ptr <base>, i64 <offset>` (`ConstantFolding.cpp` lines
/// 986-990), but that construction's own `ConstantFoldGetElementPtr`
/// (`IsNoOp`) collapses a zero total offset straight back to the base
/// pointer unchanged. Proven via two nested GEPs whose offsets cancel
/// (+4, -4) — neither individually a zero-index no-op the *pre-existing*
/// fold would already have caught at construction time, so this only
/// resolves to zero once the new offset arithmetic runs.
#[test]
fn nested_gep_cancelling_offsets_fold_to_base_pointer() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-symbolic-cancel")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i32_ty.const_int(0_i32))?;
    let g_ptr = m.resolve(g)?.as_global_constant_ptr();
    let one = i64_ty.const_int(1_i64).as_constant();
    let neg_one = i64_ty.const_int(-1_i64).as_constant();
    let inbounds = ConstantExprOptions::new()
        .source_ty(i32_ty.as_type())
        .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS));
    let inner = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [g_ptr.as_erased(), one.as_erased()],
        [],
        [],
        inbounds.clone(),
    )?;
    let outer = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [inner.as_erased(), neg_one.as_erased()],
        [],
        [],
        inbounds,
    )?;

    let folded = constant_fold_constant(&mut key, outer, &dl, None)?;

    // Compare printed form rather than the `Constant` handle directly:
    // llvmkit's `GlobalValueRef` constants are not interned/deduplicated
    // (each construction — including the fresh one this fold's merge
    // rewraps `g`'s id into — mints a distinct arena entry), so an
    // independently-obtained `g_ptr` handle is a *different* id from the
    // fold's result even though both denote the exact same value.
    assert_eq!(folded.to_string(), g_ptr.to_string());
    let resolved =
        constant_offset_from_global(folded, &dl).expect("cancelling GEP resolves to base");
    assert_eq!(resolved.global(), GlobalValue::Variable(m.resolve(g)?));
    assert_eq!(resolved.offset(), &ApInt::zero(64));
    Ok(())
}

// ---------------------------------------------------------------------------
// SymbolicallyEvaluateGEP merge-loop no-wrap-flag intersection (parity fix)
// ---------------------------------------------------------------------------

/// Mirrors `SymbolicallyEvaluateGEP`'s merge loop
/// (`ConstantFolding.cpp`): `NW &= GEP->getNoWrapFlags();` runs
/// *unconditionally* for every nested GEP the loop looks at, strictly
/// before the `AllConstantInt` check that decides whether
/// the loop can actually accumulate that level's offset and keep going. So
/// a nested GEP whose own index isn't a plain `ConstantInt` — which stops
/// the offset merge — must still have contributed its own no-wrap flags to
/// the running intersection first.
///
/// `getelementptr inbounds i32, ptr (getelementptr i32, ptr @g, i64
/// ptrtoint(ptr @h to i64)), i64 4`: the inner GEP is *not* inbounds and its
/// index (`ptrtoint(@h)`) is a constant expression rather than a
/// `ConstantInt`, so the merge cannot fold the inner level's offset in — but
/// per upstream, the inner level's (empty) no-wrap flags still get
/// intersected with the outer's `inbounds`, so the result carries no
/// no-wrap flags at all rather than inheriting `inbounds` from the outer
/// GEP alone.
#[test]
fn nested_gep_non_constant_index_intersects_inner_no_wrap_flags() -> Result<(), IrError> {
    let mut module = module_new!("analysis-gep-symbolic-nw-intersect")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let g = key
        .globals()
        .add_global_constant("g", i32_ty.const_int(0_i32))?;
    let h = key
        .globals()
        .add_global_constant("h", i32_ty.const_int(0_i32))?;
    let h_int = key.constants().constant_expr(
        i64_ty.as_type(),
        ConstantExprOpcode::PtrToInt,
        [m.resolve(h)?.as_global_constant_ptr().as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;

    // Inner GEP: deliberately *not* inbounds, and its index is a
    // constant expression rather than a plain `ConstantInt` so the merge
    // loop cannot accumulate its offset.
    let inner = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [
            m.resolve(g)?.as_global_constant_ptr().as_erased(),
            h_int.as_erased(),
        ],
        [],
        [],
        ConstantExprOptions::new().source_ty(i32_ty.as_type()),
    )?;
    let four = i64_ty.const_int(4_i64).as_constant();
    let outer = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [inner.as_erased(), four.as_erased()],
        [],
        [],
        ConstantExprOptions::new()
            .source_ty(i32_ty.as_type())
            .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS)),
    )?;

    let folded = constant_fold_constant(&mut key, outer, &dl, None)?;

    // Expected: `getelementptr i8, ptr <inner>, i64 16` with NO no-wrap
    // flags — `inbounds` (outer) intersected with empty (inner) is
    // empty. Built independently, through the same general-form
    // construction `build_canonical_i8_gep` falls back to, so the two
    // printed forms line up exactly if (and only if) no flag survived.
    let sixteen = i64_ty.const_int(16_i64).as_constant();
    let expected = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [inner.as_erased(), sixteen.as_erased()],
        [],
        [],
        ConstantExprOptions::new().source_ty(i8_ty.as_type()),
    )?;
    assert_eq!(folded.to_string(), expected.to_string());
    assert!(!folded.to_string().contains("inbounds"));

    // Non-vacuity: the pre-fix behavior kept the outer's `inbounds`
    // unconditionally (the inner level's flags were computed but
    // discarded when its offset failed to peel), which would print with
    // an `inbounds` keyword this construction never gets.
    let wrongly_inbounds = key.constants().constant_expr_with_options(
        ptr_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [inner.as_erased(), sixteen.as_erased()],
        [],
        [],
        ConstantExprOptions::new()
            .source_ty(i8_ty.as_type())
            .flags(ConstantExprFlags::gep(GepNoWrapFlags::IN_BOUNDS)),
    )?;
    assert_ne!(folded.to_string(), wrongly_inbounds.to_string());

    Ok(())
}

/// **No upstream counterpart**: no fixture loads from a scalable constant at a
/// non-zero offset (a global cannot hold one, `Verifier::visitGlobalVariable`).
/// Pins `ConstantFoldLoadFromConst`'s `!Size.isScalable()`, and that the uniform
/// fold after it then answers. A scalable constant's size is not known here, so
/// an offset past its known minimum is not out of bounds. The fixed vector of
/// the same known minimum is the positive control: there the offset is past
/// the end and the load is poison, even though the constant is uniform.
#[test]
fn a_load_past_the_known_minimum_of_a_scalable_constant_is_not_poison() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-scalable-bounds")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let scalable = VectorType::scalable_of(i32_ty, lanes::<4>());
    let fixed = VectorType::of(i32_ty, lanes::<4>());
    let sixteen = ApInt::from_words(64, &[16]);

    let scalable_zero = scalable.const_vector(key.constants(), [i32_ty.const_zero(); 4])?;
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            scalable_zero.as_constant(),
            i32_ty.as_type(),
            sixteen.clone(),
            &dl,
        )?,
        Some(i32_ty.const_zero().as_constant())
    );
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            scalable.as_type().undef().as_constant(),
            i32_ty.as_type(),
            sixteen.clone(),
            &dl,
        )?,
        Some(i32_ty.as_type().undef().as_constant())
    );

    let fixed_zero = fixed.const_vector(key.constants(), [i32_ty.const_zero(); 4])?;
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            fixed_zero.as_constant(),
            i32_ty.as_type(),
            sixteen,
            &dl
        )?,
        Some(i32_ty.as_type().poison().as_constant())
    );
    Ok(())
}

/// Pins `ConstantFoldLoadFromUniformValue`'s `Constant::getNullValue(Ty)`, one
/// assertion per type class no fixture loads from a uniform constant: an array,
/// a struct with a nested array, a token and a target type. Upstream's
/// `llvm_unreachable` for a type with no null constant, the assert in
/// `ConstantTargetNone::get` and the `isX86_AMXTy` guard each answer `None`. A
/// struct with no body is the `ConstantAggregateZero` `getNullValue` builds for
/// any `StructTyID`.
#[test]
fn a_uniform_zero_loads_as_the_null_of_any_type() -> Result<(), IrError> {
    let mut module = module_new!("analysis-uniform-null")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let zero = i32_ty.const_zero().as_constant();
    let opaque = key.types().opaque_struct("opaque")?;
    let mut load = |ty| -> Result<Option<String>, IrError> {
        Ok(constant_fold_load_from_uniform_value(&mut key, zero, ty, &dl)?.map(|c| c.to_string()))
    };

    let array = ArrayType::of(i8_ty, 2);
    assert_eq!(
        load(array.as_type())?.as_deref(),
        Some("[2 x i8] zeroinitializer")
    );
    let pair = m.struct_type([i32_ty.as_type(), array.as_type()])?;
    assert_eq!(
        load(pair.as_type())?.as_deref(),
        Some("{ i32, [2 x i8] } zeroinitializer")
    );
    assert_eq!(
        load(m.token_type().as_type())?.as_deref(),
        Some("token none")
    );
    let target = m.target_ext_type("spirv.Event", Vec::<Type<'_, _>>::new(), [])?;
    assert_eq!(
        load(target.as_type())?.as_deref(),
        Some("target(\"spirv.Event\") zeroinitializer")
    );

    let no_zero = m.target_ext_type("other", Vec::<Type<'_, _>>::new(), [])?;
    assert_eq!(load(no_zero.as_type())?, None);
    assert_eq!(load(m.x86_amx_type())?, None);
    assert_eq!(
        load(opaque.as_type())?.as_deref(),
        Some("%opaque zeroinitializer")
    );
    Ok(())
}

/// **No upstream counterpart**: a `ConstantAggregateZero` of any length costs
/// upstream nothing, and costs llvmkit nothing either, so a uniform zero loads
/// as the zero of an array too long to list. It used to be one element per
/// lane here, and this fold declined rather than abort on the allocation.
/// `a_uniform_zero_loads_as_the_null_of_any_type` covers the short types.
#[test]
fn a_zero_load_too_long_to_list_still_folds() -> Result<(), IrError> {
    let mut module = module_new!("analysis-uniform-null-length")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let too_long = ArrayType::of(m.i8_type(), u64::MAX);
    let zero = m.i32_type().const_zero().as_constant();
    assert_eq!(
        constant_fold_load_from_uniform_value(&mut key, zero, too_long.as_type(), &dl)?
            .map(|folded| folded.to_string())
            .as_deref(),
        Some("[18446744073709551615 x i8] zeroinitializer")
    );
    Ok(())
}

/// Pins `ConstantFoldLoadThroughBitcast`'s closing step at a scalable vector:
/// `if (auto *VT = dyn_cast<VectorType>(SrcTy)) if
/// (!DL.typeSizeEqualsStoreSize(VT->getElementType())) return nullptr; C =
/// C->getAggregateElement(0u);`, which `dyn_cast<VectorType>` lets a scalable
/// vector reach. A load of `x86_amx` gets there from a scalable zero, because
/// `ConstantFoldLoadFromUniformValue` refuses a null source for that type
/// (`!Ty->isX86_AMXTy()`), and the scalable and fixed sizes are not equal.
/// `getAggregateElement` answers a scalable `ConstantAggregateZero`, so the
/// drill reaches `i8192 0`, whose 8192 bits `CastInst::castIsValid` lets
/// bitcast to `x86_amx`; `FoldBitCast` has no fold for it and answers the
/// expression. A scalable splat of a non-zero value is the `shufflevector`
/// expression, whose `getAggregateElement` is `nullptr`, so its drill stops.
/// The fixed `<1 x i8192>` zero is the contrast: its size equals the load's, so
/// the step before, `if (SrcSize == DestSize && ...)`, casts it as it is and the
/// loop never drills. llvmkit-specific (D11): no upstream fixture loads
/// `x86_amx` from a constant.
#[test]
fn a_scalable_zero_drills_to_its_element_for_an_x86_amx_load() -> Result<(), IrError> {
    let mut module = module_new!("analysis-amx-scalable-zero")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let wide = m.custom_width_int_type(8192)?;
    let amx = m.x86_amx_type();
    let one = wide.const_int_arbitrary_precision(&[1])?.as_constant();
    let scalable_one = VectorType::scalable_of(wide, lanes::<1>())
        .const_vector(key.constants(), [one])?
        .as_constant();
    let mut drill = |source| -> Result<Option<String>, IrError> {
        Ok(constant_fold_load_through_bitcast(&mut key, source, amx, &dl)?.map(|c| c.to_string()))
    };

    let scalable = VectorType::scalable_of(wide, lanes::<1>()).as_type();
    let fixed = VectorType::of(wide, lanes::<1>()).as_type();
    assert_eq!(
        drill(scalable.null_value().expect("a vector has a null value"))?.as_deref(),
        Some("x86_amx bitcast (i8192 0 to x86_amx)")
    );
    assert_eq!(
        drill(fixed.null_value().expect("a vector has a null value"))?.as_deref(),
        Some("x86_amx bitcast (<1 x i8192> zeroinitializer to x86_amx)")
    );

    assert_eq!(drill(scalable_one)?, None);
    Ok(())
}

/// Pins `FoldReinterpretLoadFromConst`'s `InitializerSize.isScalable()`. The
/// splat is not uniform to the load, so the fold gets that far, and an offset
/// past the known minimum is not out of bounds there either: the next line's
/// `getFixedValue` would read the size as if it were fixed. The fixed vector is
/// the positive control. No fixture has a load at such an offset.
#[test]
fn a_reinterpreted_load_past_the_known_minimum_is_not_poison() -> Result<(), IrError> {
    let mut module = module_new!("analysis-reinterpret-scalable-bounds")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let sixteen = ApInt::from_words(64, &[16]);

    let scalable = VectorType::scalable_of(i32_ty, lanes::<4>());
    let splat = scalable.const_vector(key.constants(), [i32_ty.const_int(1_i32); 4])?;
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            splat.as_constant(),
            i32_ty.as_type(),
            sixteen.clone(),
            &dl,
        )?,
        None
    );

    let fixed = VectorType::of(i32_ty, lanes::<4>());
    let lanes_of_one = fixed.const_vector(key.constants(), [i32_ty.const_int(1_i32); 4])?;
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            lanes_of_one.as_constant(),
            i32_ty.as_type(),
            sixteen,
            &dl
        )?,
        Some(i32_ty.as_type().poison().as_constant())
    );
    Ok(())
}

/// Ports the default-configuration results of the `store` of a scalable splat
/// followed by a `load` in `test/Transforms/InstCombine/load-store-forward.ll`:
/// `load_i32_store_nxv4i32`, `load_i64_store_nxv8i8`, `load_i64_store_nxv4i32`,
/// `load_i8_store_nxv4i32`, `load_f32_store_nxv4f32`, `load_i32_store_nxv4f32`,
/// `load_v4i32_store_nxv4i32`, `load_v4i16_store_nxv4i32`,
/// `load_nxv4i8_store_nxv4i32`. Each stays a `load`, so each
/// `ConstantFoldLoadFromConst(C, AccessTy, DL)` that
/// `getAvailableLoadStore` (`Loads.cpp`) calls answers null.
/// `load_i64_store_nxv4i8` is left out because its `isKnownLE` fails, so that
/// fixture never reaches the routine. `load_v4i32_store_nxv4i32` is the one
/// `operator==` decides: a fixed and a scalable size of 128 are different sizes.
#[test]
fn a_load_from_a_scalable_splat_is_not_folded() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-scalable-splat")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i16_ty = m.i16_type();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let f32_ty = m.f32_type();
    let nxv4i32 = VectorType::scalable_of(i32_ty, lanes::<4>())
        .const_vector(key.constants(), [i32_ty.const_int(1_i32); 4])?
        .as_constant();
    let nxv8i8 = VectorType::scalable_of(i8_ty, lanes::<8>())
        .const_vector(key.constants(), [i8_ty.const_int(1_i8); 8])?
        .as_constant();
    let nxv4f32 = VectorType::scalable_of(f32_ty, lanes::<4>())
        .const_vector(key.constants(), [f32_ty.const_float(1.0); 4])?
        .as_constant();

    for (stored, load_ty) in [
        (nxv4i32, i32_ty.as_type()),
        (nxv8i8, i64_ty.as_type()),
        (nxv4i32, i64_ty.as_type()),
        (nxv4i32, i8_ty.as_type()),
        (nxv4f32, f32_ty.as_type()),
        (nxv4f32, i32_ty.as_type()),
        (nxv4i32, VectorType::of(i32_ty, lanes::<4>()).as_type()),
        (nxv4i32, VectorType::of(i16_ty, lanes::<4>()).as_type()),
        (
            nxv4i32,
            VectorType::scalable_of(i8_ty, lanes::<4>()).as_type(),
        ),
    ] {
        assert_eq!(
            constant_fold_load_from_const(&mut key, stored, load_ty, ApInt::zero(64), &dl)?,
            None,
            "load {load_ty} from {stored}"
        );
    }
    Ok(())
}

/// **No upstream counterpart for the routine**: the input and the expected
/// constant are `test/Transforms/GVN/vscale.ll`'s
/// `load_v16i8_store_v4i32_forward_constant`, but GVN reaches that constant
/// through `VNCoercion`, not `ConstantFoldLoadThroughBitcast`. Pins the routine's
/// `SrcSize == DestSize` and `isKnownGE` on two scalable sizes, and `FoldBitCast`'s
/// "`!isa<FixedVectorType>(C->getType())` returns `ConstantExpr::getBitCast`".
#[test]
fn a_scalable_splat_loads_through_a_bitcast_of_its_own_size() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-scalable-bitcast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let nxv16i8 = VectorType::scalable_of(i8_ty, lanes::<16>()).as_type();
    let splat = VectorType::scalable_of(i32_ty, lanes::<4>())
        .const_vector(key.constants(), [i32_ty.const_int(4_i32); 4])?;
    let expected = key.constants().constant_expr(
        nxv16i8,
        ConstantExprOpcode::BitCast,
        [splat.as_erased()],
        [],
        [],
        ConstantExprFlags::none(),
    )?;

    assert_eq!(
        constant_fold_load_through_bitcast(&mut key, splat.as_constant(), nxv16i8, &dl)?,
        Some(expected)
    );

    // `FoldBitCast`'s first step, "Catch the obvious splat cases": a uniform
    // operand answers as a constant of the new type, never as a `bitcast`.
    let i64_ty = m.i64_type();
    let nxv2i64 = VectorType::scalable_of(i64_ty, lanes::<2>());
    let all_ones = VectorType::scalable_of(i32_ty, lanes::<4>())
        .const_vector(key.constants(), [i32_ty.const_all_ones(); 4])?
        .as_constant();
    assert_eq!(
        constant_fold_cast_operand(
            &mut key,
            CastOpcode::BitCast,
            all_ones,
            nxv2i64.as_type(),
            &dl
        )?,
        Some(
            nxv2i64
                .const_vector(key.constants(), [i64_ty.const_all_ones(); 2])?
                .as_constant()
        )
    );
    Ok(())
}

/// **No upstream counterpart**: pins the order of `ConstantFoldLoadFromConst`, whose
/// uniform fold comes before `FoldReinterpretLoadFromConst` and so before any byte
/// is read. A zero constant reads as zero bytes either way, so the order shows
/// where the two disagree: a load ending before the constant, at offset `-4`,
/// which `FoldReinterpretLoadFromConst` calls poison. A partial overlap at each
/// end agrees. An offset past the end is the positive control: that check comes
/// first.
#[test]
fn a_uniform_constant_answers_before_its_bytes_are_read() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-uniform-order")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let zero = ArrayType::of(i8_ty, 4)
        .const_array(key.constants(), [i8_ty.const_zero(); 4])?
        .as_constant();
    let mut load = |offset: u64| {
        constant_fold_load_from_const(
            &mut key,
            zero,
            i32_ty.as_type(),
            ApInt::from_words(64, &[offset]),
            &dl,
        )
    };

    assert_eq!(load(2)?, Some(i32_ty.const_zero().as_constant()));
    assert_eq!(load(u64::MAX)?, Some(i32_ty.const_zero().as_constant()));
    assert_eq!(load(u64::MAX - 3)?, Some(i32_ty.const_zero().as_constant()));
    assert_eq!(load(4)?, Some(i32_ty.as_type().poison().as_constant()));
    Ok(())
}

/// **No upstream counterpart**: pins `ConstantFoldLoadThroughBitcast`'s
/// `TypeSize::isKnownGE(SrcSize, DestSize)`. A fixed 128 bits is not known to
/// hold a scalable 128 bits, whose run-time size can be larger, so the routine
/// stops before its uniform fold. `ConstantFoldLoadFromConst` carries on to its
/// own uniform fold, which does not read the load's size, and folds; that
/// second answer is the positive control, and the reverse direction (a
/// scalable source holds a fixed load) folds in the routine itself.
#[test]
fn a_fixed_constant_does_not_load_through_a_bitcast_to_a_scalable_type() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-known-ge")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let fixed_zero = VectorType::of(i32_ty, lanes::<4>())
        .const_vector(key.constants(), [i32_ty.const_zero(); 4])?
        .as_constant();
    let scalable = VectorType::scalable_of(i64_ty, lanes::<2>());
    let scalable_zero = scalable
        .const_vector(key.constants(), [i64_ty.const_zero(); 2])?
        .as_constant();

    assert_eq!(
        constant_fold_load_through_bitcast(&mut key, fixed_zero, scalable.as_type(), &dl)?,
        None
    );
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            fixed_zero,
            scalable.as_type(),
            ApInt::zero(64),
            &dl
        )?,
        Some(scalable_zero)
    );
    assert_eq!(
        constant_fold_load_through_bitcast(&mut key, scalable_zero, fixed_zero.ty(), &dl)?,
        Some(fixed_zero)
    );
    Ok(())
}

/// **No upstream counterpart**: pins `getElementIndex` (`DataLayout.cpp`), whose
/// "Skip over scalable or zero size elements" leaves an offset unsplit, so
/// `getConstantAtOffset` finds no element at any non-zero offset into an array
/// of scalable vectors. Offset 16 is element 1 only when `vscale` is 1. Offset 0
/// is the positive control: the routine walks to the first element from there.
#[test]
fn a_load_at_an_offset_into_an_array_of_scalable_vectors_is_not_folded() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-scalable-array")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let scalable = VectorType::scalable_of(i32_ty, lanes::<4>());
    let splat = scalable.const_vector(key.constants(), [i32_ty.const_int(1_i32); 4])?;
    let array = ArrayType::of(scalable, 2)
        .const_array(key.constants(), [splat, splat])?
        .as_constant();

    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            array,
            scalable.as_type(),
            ApInt::from_words(64, &[16]),
            &dl,
        )?,
        None
    );
    assert_eq!(
        constant_fold_load_from_const(&mut key, array, scalable.as_type(), ApInt::zero(64), &dl)?,
        Some(splat.as_constant())
    );
    Ok(())
}

/// **No upstream counterpart**: upstream cannot fold either input. The first
/// is a homogeneous struct of scalable vectors, which is sized:
/// `getGEPIndexForOffset` compares the offset with its scalable
/// `getSizeInBytes`, through the implicit `uint64_t` conversion of a scalable
/// `TypeSize`, a fatal error. The second, `{ i32, [0 x <vscale x 4 x i32>] }`,
/// is unsized (`StructType::isSized` refuses a field that is or holds a
/// scalable vector), and `ConstantFoldLoadFromConst` reads its
/// `getTypeAllocSize`, which asserts `isSized`, before anything else; a release
/// build went on to read a size the type does not have. llvmkit declines both
/// (Doctrine D10; `docs/divergences.md` D43 for the second): no load from the
/// unsized struct is folded, the `i128` that would cross into the scalable
/// array or the `i32` that would stop short of it.
#[test]
fn a_load_at_an_offset_into_a_scalable_struct_is_not_folded() -> Result<(), IrError> {
    let mut module = module_new!("analysis-load-scalable-struct")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let scalable = VectorType::scalable_of(i32_ty, lanes::<4>());
    let splat = scalable.const_vector(key.constants(), [i32_ty.const_int(1_i32); 4])?;
    let pair = m
        .struct_type([scalable.as_type(), scalable.as_type()])?
        .const_struct(key.constants(), [splat, splat])?
        .as_constant();

    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            pair,
            scalable.as_type(),
            ApInt::from_words(64, &[16]),
            &dl,
        )?,
        None
    );

    let empty_ty = ArrayType::of(scalable, 0);
    let empty = empty_ty.const_array::<Constant<'_, _>, _>(key.constants(), [])?;
    let trailing = m
        .struct_type([i32_ty.as_type(), empty_ty.as_type()])?
        .const_struct(
            key.constants(),
            [i32_ty.const_int(1_i32).as_constant(), empty.as_constant()],
        )?
        .as_constant();
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            trailing,
            m.i128_type().as_type(),
            ApInt::from_words(64, &[1]),
            &dl,
        )?,
        None
    );
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            trailing,
            i32_ty.as_type(),
            ApInt::from_words(64, &[1]),
            &dl,
        )?,
        None
    );
    Ok(())
}

/// **No upstream counterpart** (`docs/divergences.md` D43): a load from a
/// constant whose type, or whose leading field's type, holds an opaque struct
/// is not folded. Upstream asserts in `getTypeAllocSize` /
/// `getTypeSizeInBits` there; llvmkit's size queries answer `None` for an
/// unsized type, and each fold declines. They used to read a made-up size of
/// 0: the out-of-bounds check folded an `i32` load at offset 4 of
/// `{ %O } zeroinitializer` to `poison`, and the load-through-bitcast skipped
/// the "empty" leading `{ %O }` of `{ { %O }, i32 7 }` and answered `i32 7`
/// for offset 0, which lies inside `%O`. Once `%O` gets a body both answers
/// would be wrong.
#[test]
fn a_load_from_a_constant_of_unsized_type_is_not_folded() -> Result<(), IrError> {
    let mut module = module_new!("analysis-unsized-load")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let opaque = key.types().opaque_struct("O")?.as_type();
    let holder = m.struct_type([opaque])?;
    let zero = i32_ty.const_zero().as_constant();
    let holder_zero = constant_fold_load_from_uniform_value(&mut key, zero, holder.as_type(), &dl)?
        .expect("a uniform zero loads as the zero of any struct");
    assert_eq!(holder_zero.to_string(), "{ %O } zeroinitializer");
    assert_eq!(
        constant_fold_load_from_const(
            &mut key,
            holder_zero,
            i32_ty.as_type(),
            ApInt::from_words(64, &[4]),
            &dl
        )?,
        None
    );

    let pair = m.struct_type([holder.as_type(), i32_ty.as_type()])?;
    let seven = i32_ty.const_int(7_u32).as_constant();
    let constant = pair
        .const_struct(key.constants(), [holder_zero, seven])?
        .as_constant();
    assert_eq!(
        constant_fold_load_through_bitcast(&mut key, constant, i32_ty.as_type(), &dl)?,
        None
    );
    Ok(())
}

/// `ConstantFoldLoadFromConst` reaches a field through
/// `getConstantAtOffset`, whose `DataLayout::getGEPIndicesForOffset` asks
/// `getTypeAllocSize` and the struct layouts, none of which asserts `isSized`
/// of a struct with a layout. So an `i32` load at byte 8 of
/// `<{ i32 5, { [0 x <vscale x 4 x i32>], i32 7, i32 9 } }>` folds to
/// `i32 9` upstream, though both structs are unsized: the inner one holds a
/// scalable type beside others, and its zero-sized scalable field leaves it a
/// fixed size, its 8 bytes of fields padded to the alignment of that field
/// (`<vscale x 4 x i32>`'s, 16 bytes under `e-p:64:64:64`, which keeps the
/// default vector alignments), so the outer struct is 20 bytes and byte 8 is
/// the inner struct's byte 4, its last `i32`. The test asserts both sizes. Derived from those routines; **no upstream test** loads
/// through such a struct. llvmkit-specific regression (`docs/divergences.md`
/// D43): the folds asked for a `SizedType` before an alloc size, and declined.
/// Bytes 0 and 4 stay unfolded, as each is a load from an unsized constant
/// itself: `getConstantAtOffset` answers the outer constant for offset 0 and
/// the inner one for offset 4, and `ConstantFoldLoadThroughBitcast`'s
/// `getTypeSizeInBits` asserts `isSized` on either.
#[test]
fn a_load_through_an_unsized_struct_with_a_layout_is_folded() -> Result<(), IrError> {
    let mut module = module_new!("analysis-unsized-with-layout")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let empty_scalable = m
        .array_type(VectorType::scalable_of(i32_ty, lanes::<4>()), 0)?
        .as_type();
    let inner = m.struct_type([empty_scalable, i32_ty.as_type(), i32_ty.as_type()])?;
    assert!(!inner.as_type().is_sized());
    let outer = m.packed_struct_type([i32_ty.as_type(), inner.as_type()])?;
    // The sizes the offsets below rest on, asserted rather than assumed.
    assert_eq!(
        dl.try_type_alloc_size(inner),
        Some(llvmkit_ir::ByteSize::fixed(16))
    );
    assert_eq!(
        dl.try_type_alloc_size(outer),
        Some(llvmkit_ir::ByteSize::fixed(20))
    );
    let zero = i32_ty.const_zero().as_constant();
    let empty = constant_fold_load_from_uniform_value(&mut key, zero, empty_scalable, &dl)?
        .expect("a uniform zero loads as the zero of any array");
    let inner_constant = inner
        .const_struct(
            key.constants(),
            [
                empty,
                i32_ty.const_int(7_u32).as_constant(),
                i32_ty.const_int(9_u32).as_constant(),
            ],
        )?
        .as_constant();
    let constant = outer
        .const_struct(
            key.constants(),
            [i32_ty.const_int(5_u32).as_constant(), inner_constant],
        )?
        .as_constant();
    let mut load = |offset: u64| {
        constant_fold_load_from_const(
            &mut key,
            constant,
            i32_ty.as_type(),
            ApInt::from_words(64, &[offset]),
            &dl,
        )
        .map(|folded| folded.map(|folded| folded.to_string()))
    };
    assert_eq!(load(8)?, Some("i32 9".to_owned()));
    assert_eq!(load(0)?, None);
    assert_eq!(load(4)?, None);
    Ok(())
}
