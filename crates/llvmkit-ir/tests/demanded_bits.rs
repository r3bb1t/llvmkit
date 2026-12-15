use llvmkit_ir::{
    Analyses, ApInt, BlockError, BlockId, CallInst, Constant, ConstantIntValue,
    DemandedBitsAnalysis, Dyn, DynBrand, FunctionAnalysisManager, FunctionId, InstructionView,
    IntDyn, IntValue, IrBuilder, IrError, KnownBits, LayoutToken, Linkage, Module, ModuleBrand,
    NoFolder, OperandEditError, OperandRole, PointerValue, SpaceDyn, TypeKindLabel, Use,
    ValueTrackingQuery, VectorType, Width, ZextFlags, iter::BlockCursor, lanes, module_new,
    run_function_pass, simplify_demanded_bits, simplify_demanded_bits_pass,
};

fn bits(value: ApInt) -> String {
    KnownBits::from_ap_int(value).to_string()
}

fn occurrence<'ctx, B: ModuleBrand>(
    user: InstructionView<'ctx, B>,
    role: OperandRole<BlockId<Dyn, B>>,
) -> Result<Use<'ctx, B>, IrError> {
    Ok(user
        .classify()
        .operand_occurrence(role)?
        .expect("the fixture instruction has this operand role"))
}

fn call_argument<'ctx, B: ModuleBrand>(
    call: CallInst<'ctx, Dyn, B>,
    argument: usize,
) -> Result<Use<'ctx, B>, IrError> {
    occurrence(call.as_view(), OperandRole::CallArgument(argument))
}

/// Port of `llvm/test/Analysis/DemandedBits/basic.ll::test_mul`.
#[test]
fn demanded_bits_basic_trunc_zext_chain() -> Result<(), IrError> {
    let mut module = module_new!("demanded-basic")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i8_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("test_mul", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let b_arg: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;

    let add = b.int_add::<i32, _, _, _>(a, i32_ty.const_int(5_u32), "add")?;
    let mul = b.int_mul::<i32, _, _, _>(add, b_arg, "mul")?;
    let trunc_i8 = b.trunc(mul, i8_ty, "lo8")?;
    let trunc_i1 = b.trunc(mul, i1_ty, "lo1")?;
    let zext = b.zext(trunc_i1, i8_ty, "wide")?;
    let sum = b.int_add::<i8, _, _, _>(trunc_i8, zext, "sum")?;
    b.ret(sum)?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), f)?;

    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(add)?.as_erased())?),
        "00000000000000000000000011111111"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(mul)?.as_erased())?),
        "00000000000000000000000011111111"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(trunc_i8)?.as_erased())?),
        "11111111"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(trunc_i1)?.as_erased())?),
        "1"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(zext)?.as_erased())?),
        "11111111"
    );
    assert_eq!(
        bits(demanded.operand_demanded_bits(occurrence(
            InstructionView::try_from(m.resolve(trunc_i1)?.as_erased())?,
            OperandRole::Source,
        )?)?),
        "00000000000000000000000000000001"
    );
    assert_eq!(
        bits(demanded.operand_demanded_bits(occurrence(
            InstructionView::try_from(m.resolve(zext)?.as_erased())?,
            OperandRole::Source,
        )?)?),
        "1"
    );
    Ok(())
}

/// Port of `llvm/test/Analysis/DemandedBits/add.ll::test_add`.
#[test]
fn demanded_bits_add_and_or_carry_propagation() -> Result<(), IrError> {
    let mut module = module_new!("demanded-add")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(
        i32_ty,
        [
            i32_ty.as_type(),
            i32_ty.as_type(),
            i32_ty.as_type(),
            i32_ty.as_type(),
        ],
    )?;
    let f = key
        .globals()
        .add_function_dyn("test_add", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let b_arg: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let c: IntValue<'_, i32, _> = m.resolve(f)?.param(2)?.try_into()?;
    let d: IntValue<'_, i32, _> = m.resolve(f)?.param(3)?.try_into()?;

    let and_a = b.int_and::<i32, _, _, _>(a, i32_ty.const_int(9_u32), "and.a")?;
    let and_b = b.int_and::<i32, _, _, _>(b_arg, i32_ty.const_int(9_u32), "and.b")?;
    let and_c = b.int_and::<i32, _, _, _>(c, i32_ty.const_int(13_u32), "and.c")?;
    let and_d = b.int_and::<i32, _, _, _>(d, i32_ty.const_int(4_u32), "and.d")?;
    let or_bc = b.int_or::<i32, _, _, _>(and_b, and_c, "or.bc")?;
    let or_dbc = b.int_or::<i32, _, _, _>(and_d, or_bc, "or.dbc")?;
    let add = b.int_add::<i32, _, _, _>(and_a, or_dbc, "add")?;
    let mask = b.int_and::<i32, _, _, _>(add, i32_ty.const_int(16_u32), "mask")?;
    b.ret(mask)?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), f)?;

    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(and_a)?.as_erased())?),
        "00000000000000000000000000011110"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(and_b)?.as_erased())?),
        "00000000000000000000000000011010"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(and_c)?.as_erased())?),
        "00000000000000000000000000011010"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(and_d)?.as_erased())?),
        "00000000000000000000000000011010"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(or_bc)?.as_erased())?),
        "00000000000000000000000000011010"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(or_dbc)?.as_erased())?),
        "00000000000000000000000000011010"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(add)?.as_erased())?),
        "00000000000000000000000000010000"
    );
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(mask)?.as_erased())?),
        "11111111111111111111111111111111"
    );
    let left = occurrence(
        InstructionView::try_from(m.resolve(and_d)?.as_erased())?,
        OperandRole::Left,
    )?;
    assert_eq!(
        bits(demanded.operand_demanded_bits(left)?),
        "00000000000000000000000000000000"
    );
    assert!(demanded.is_use_dead(left)?);
    Ok(())
}

/// Port of `llvm/lib/Analysis/DemandedBits.cpp::determineLiveOperandBits`
/// intrinsic arms for `bitreverse`, `bswap`, `fshl` / `fshr` value and amount
/// masks (including modulo amounts), and all represented min/max variants.
#[test]
fn demanded_bits_intrinsic_operand_masks_match_upstream() -> Result<(), IrError> {
    let mut module = module_new!("demanded-intrinsics")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i16_ty = m.i16_type();
    let i128_ty = m.i128_type();

    let rev_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.bitreverse.i8")?;
    let rev_host_ty = m.function_type(i8_ty, [i8_ty.as_type()])?;
    let rev_host = key
        .globals()
        .add_function_dyn("rev_host", rev_host_ty, Linkage::External)?;
    let rev_entry = m.resolve(rev_host)?.append_basic_block(&mut key, "entry")?;
    let rev_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(rev_entry)?;
    let rev_x: IntValue<'_, i8, _> = m.resolve(rev_host)?.param(0)?.try_into()?;
    let rev_call = rev_b
        .call_builder(m.resolve(rev_fn)?)
        .arg(rev_x)
        .name("rev")
        .build()?;
    let rev: IntValue<'_, i8, _> = rev_b
        .resolve(rev_call)?
        .return_value()
        .expect("bitreverse returns value")
        .try_into()?;
    let rev_mask = rev_b.int_and::<i8, _, _, _>(rev, i8_ty.const_int(0x0f_u8), "mask")?;
    rev_b.ret(rev_mask)?;

    let swap_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.bswap.i16")?;
    let swap_host_ty = m.function_type(i16_ty, [i16_ty.as_type()])?;
    let swap_host = key
        .globals()
        .add_function_dyn("swap_host", swap_host_ty, Linkage::External)?;
    let swap_entry = m
        .resolve(swap_host)?
        .append_basic_block(&mut key, "entry")?;
    let swap_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(swap_entry)?;
    let swap_x: IntValue<'_, i16, _> = m.resolve(swap_host)?.param(0)?.try_into()?;
    let swap_call = swap_b
        .call_builder(m.resolve(swap_fn)?)
        .arg(swap_x)
        .name("swap")
        .build()?;
    let swap: IntValue<'_, i16, _> = swap_b
        .resolve(swap_call)?
        .return_value()
        .expect("bswap returns value")
        .try_into()?;
    let swap_mask = swap_b.int_and::<i16, _, _, _>(swap, i16_ty.const_int(0x00ff_u16), "mask")?;
    swap_b.ret(swap_mask)?;

    let fshl_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.fshl.i8")?;
    let fshl_host_ty = m.function_type(i8_ty, [i8_ty.as_type(), i8_ty.as_type()])?;
    let fshl_host = key
        .globals()
        .add_function_dyn("fshl_host", fshl_host_ty, Linkage::External)?;
    let fshl_entry = m
        .resolve(fshl_host)?
        .append_basic_block(&mut key, "entry")?;
    let fshl_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(fshl_entry)?;
    let fshl_x: IntValue<'_, i8, _> = m.resolve(fshl_host)?.param(0)?.try_into()?;
    let fshl_y: IntValue<'_, i8, _> = m.resolve(fshl_host)?.param(1)?.try_into()?;
    let fshl_call = fshl_b
        .call_builder(m.resolve(fshl_fn)?)
        .arg(fshl_x)
        .arg(fshl_y)
        .arg(i8_ty.const_int(4_u8))
        .name("fshl")
        .build()?;
    let fshl: IntValue<'_, i8, _> = fshl_b
        .resolve(fshl_call)?
        .return_value()
        .expect("fshl returns value")
        .try_into()?;
    let fshl_mask = fshl_b.int_and::<i8, _, _, _>(fshl, i8_ty.const_int(0x0f_u8), "mask")?;
    fshl_b.ret(fshl_mask)?;

    let fshr_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.fshr.i8")?;
    let fshr_host_ty = m.function_type(i8_ty, [i8_ty.as_type(), i8_ty.as_type()])?;
    let fshr_host = key
        .globals()
        .add_function_dyn("fshr_host", fshr_host_ty, Linkage::External)?;
    let fshr_entry = m
        .resolve(fshr_host)?
        .append_basic_block(&mut key, "entry")?;
    let fshr_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(fshr_entry)?;
    let fshr_x: IntValue<'_, i8, _> = m.resolve(fshr_host)?.param(0)?.try_into()?;
    let fshr_y: IntValue<'_, i8, _> = m.resolve(fshr_host)?.param(1)?.try_into()?;
    let fshr_call = fshr_b
        .call_builder(m.resolve(fshr_fn)?)
        .arg(fshr_x)
        .arg(fshr_y)
        .arg(i8_ty.const_int(2_u8))
        .name("fshr")
        .build()?;
    let fshr: IntValue<'_, i8, _> = fshr_b
        .resolve(fshr_call)?
        .return_value()
        .expect("fshr returns value")
        .try_into()?;
    let fshr_mask = fshr_b.int_and::<i8, _, _, _>(fshr, i8_ty.const_int(0x0f_u8), "mask")?;
    fshr_b.ret(fshr_mask)?;

    let fshr_zero_host_ty = m.function_type(i8_ty, [i8_ty.as_type(), i8_ty.as_type()])?;
    let fshr_zero_host =
        key.globals()
            .add_function_dyn("fshr_zero_host", fshr_zero_host_ty, Linkage::External)?;
    let fshr_zero_entry = m
        .resolve(fshr_zero_host)?
        .append_basic_block(&mut key, "entry")?;
    let fshr_zero_b =
        IrBuilder::with_folder(&mut key, NoFolder).position_at_end(fshr_zero_entry)?;
    let fshr_zero_x: IntValue<'_, i8, _> = m.resolve(fshr_zero_host)?.param(0)?.try_into()?;
    let fshr_zero_y: IntValue<'_, i8, _> = m.resolve(fshr_zero_host)?.param(1)?.try_into()?;
    let fshr_zero_call = fshr_zero_b
        .call_builder(m.resolve(fshr_fn)?)
        .arg(fshr_zero_x)
        .arg(fshr_zero_y)
        .arg(i8_ty.const_int(8_u8))
        .name("fshr.zero")
        .build()?;
    let fshr_zero: IntValue<'_, i8, _> = fshr_zero_b
        .resolve(fshr_zero_call)?
        .return_value()
        .expect("fshr returns value")
        .try_into()?;
    let fshr_zero_mask =
        fshr_zero_b.int_and::<i8, _, _, _>(fshr_zero, i8_ty.const_int(0x0f_u8), "mask")?;
    fshr_zero_b.ret(fshr_zero_mask)?;

    let wide_fshl_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.fshl.i128")?;
    let wide_fshl_host_ty = m.function_type(i128_ty, [i128_ty.as_type(), i128_ty.as_type()])?;
    let wide_fshl_host =
        key.globals()
            .add_function_dyn("wide_fshl_host", wide_fshl_host_ty, Linkage::External)?;
    let wide_fshl_entry = m
        .resolve(wide_fshl_host)?
        .append_basic_block(&mut key, "entry")?;
    let wide_fshl_b =
        IrBuilder::with_folder(&mut key, NoFolder).position_at_end(wide_fshl_entry)?;
    let wide_fshl_x: IntValue<'_, i128, _> = m.resolve(wide_fshl_host)?.param(0)?.try_into()?;
    let wide_fshl_y: IntValue<'_, i128, _> = m.resolve(wide_fshl_host)?.param(1)?.try_into()?;
    let wide_fshl_amount = i128_ty.const_ap_int(&ApInt::from_words(128, &[1, 1]))?;
    let wide_fshl_call = wide_fshl_b
        .call_builder(m.resolve(wide_fshl_fn)?)
        .arg(wide_fshl_x)
        .arg(wide_fshl_y)
        .arg(wide_fshl_amount)
        .name("wide.fshl")
        .build()?;
    let wide_fshl: IntValue<'_, i128, _> = wide_fshl_b
        .resolve(wide_fshl_call)?
        .return_value()
        .expect("fshl returns value")
        .try_into()?;
    let wide_fshl_mask = i128_ty.const_ap_int(&ApInt::from_words(128, &[0xff]))?;
    let wide_fshl_masked =
        wide_fshl_b.int_and::<i128, _, _, _>(wide_fshl, wide_fshl_mask, "mask")?;
    wide_fshl_b.ret(wide_fshl_masked)?;

    let umax_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.umax.i8")?;
    let umax_host_ty = m.function_type(i8_ty, [i8_ty.as_type(), i8_ty.as_type()])?;
    let umax_host = key
        .globals()
        .add_function_dyn("umax_host", umax_host_ty, Linkage::External)?;
    let umax_entry = m
        .resolve(umax_host)?
        .append_basic_block(&mut key, "entry")?;
    let umax_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(umax_entry)?;
    let umax_x: IntValue<'_, i8, _> = m.resolve(umax_host)?.param(0)?.try_into()?;
    let umax_y: IntValue<'_, i8, _> = m.resolve(umax_host)?.param(1)?.try_into()?;
    let umax_call = umax_b
        .call_builder(m.resolve(umax_fn)?)
        .arg(umax_x)
        .arg(umax_y)
        .name("umax")
        .build()?;
    let umax: IntValue<'_, i8, _> = umax_b
        .resolve(umax_call)?
        .return_value()
        .expect("umax returns value")
        .try_into()?;
    let umax_mask = umax_b.int_and::<i8, _, _, _>(umax, i8_ty.const_int(0xf0_u8), "mask")?;
    umax_b.ret(umax_mask)?;

    let umin_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.umin.i8")?;
    let umin_host_ty = m.function_type(i8_ty, [i8_ty.as_type(), i8_ty.as_type()])?;
    let umin_host = key
        .globals()
        .add_function_dyn("umin_host", umin_host_ty, Linkage::External)?;
    let umin_entry = m
        .resolve(umin_host)?
        .append_basic_block(&mut key, "entry")?;
    let umin_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(umin_entry)?;
    let umin_x: IntValue<'_, i8, _> = m.resolve(umin_host)?.param(0)?.try_into()?;
    let umin_y: IntValue<'_, i8, _> = m.resolve(umin_host)?.param(1)?.try_into()?;
    let umin_call = umin_b
        .call_builder(m.resolve(umin_fn)?)
        .arg(umin_x)
        .arg(umin_y)
        .name("umin")
        .build()?;
    let umin: IntValue<'_, i8, _> = umin_b
        .resolve(umin_call)?
        .return_value()
        .expect("umin returns value")
        .try_into()?;
    let umin_mask = umin_b.int_and::<i8, _, _, _>(umin, i8_ty.const_int(0xf0_u8), "mask")?;
    umin_b.ret(umin_mask)?;

    let smax_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.smax.i8")?;
    let smax_host_ty = m.function_type(i8_ty, [i8_ty.as_type(), i8_ty.as_type()])?;
    let smax_host = key
        .globals()
        .add_function_dyn("smax_host", smax_host_ty, Linkage::External)?;
    let smax_entry = m
        .resolve(smax_host)?
        .append_basic_block(&mut key, "entry")?;
    let smax_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(smax_entry)?;
    let smax_x: IntValue<'_, i8, _> = m.resolve(smax_host)?.param(0)?.try_into()?;
    let smax_y: IntValue<'_, i8, _> = m.resolve(smax_host)?.param(1)?.try_into()?;
    let smax_call = smax_b
        .call_builder(m.resolve(smax_fn)?)
        .arg(smax_x)
        .arg(smax_y)
        .name("smax")
        .build()?;
    let smax: IntValue<'_, i8, _> = smax_b
        .resolve(smax_call)?
        .return_value()
        .expect("smax returns value")
        .try_into()?;
    let smax_mask = smax_b.int_and::<i8, _, _, _>(smax, i8_ty.const_int(0xf0_u8), "mask")?;
    smax_b.ret(smax_mask)?;

    let smin_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.smin.i8")?;
    let smin_host_ty = m.function_type(i8_ty, [i8_ty.as_type(), i8_ty.as_type()])?;
    let smin_host = key
        .globals()
        .add_function_dyn("smin_host", smin_host_ty, Linkage::External)?;
    let smin_entry = m
        .resolve(smin_host)?
        .append_basic_block(&mut key, "entry")?;
    let smin_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(smin_entry)?;
    let smin_x: IntValue<'_, i8, _> = m.resolve(smin_host)?.param(0)?.try_into()?;
    let smin_y: IntValue<'_, i8, _> = m.resolve(smin_host)?.param(1)?.try_into()?;
    let smin_call = smin_b
        .call_builder(m.resolve(smin_fn)?)
        .arg(smin_x)
        .arg(smin_y)
        .name("smin")
        .build()?;
    let smin: IntValue<'_, i8, _> = smin_b
        .resolve(smin_call)?
        .return_value()
        .expect("smin returns value")
        .try_into()?;
    let smin_mask = smin_b.int_and::<i8, _, _, _>(smin, i8_ty.const_int(0xf0_u8), "mask")?;
    smin_b.ret(smin_mask)?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);

    let rev_demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), rev_host)?;
    assert_eq!(
        bits(rev_demanded.operand_demanded_bits(call_argument(m.resolve(rev_call)?, 0)?)?),
        "11110000"
    );

    let swap_demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), swap_host)?;
    assert_eq!(
        bits(swap_demanded.operand_demanded_bits(call_argument(m.resolve(swap_call)?, 0)?)?),
        "1111111100000000"
    );

    let fshl_demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), fshl_host)?;
    assert_eq!(
        bits(fshl_demanded.operand_demanded_bits(call_argument(m.resolve(fshl_call)?, 0)?)?),
        "00000000"
    );
    assert_eq!(
        bits(fshl_demanded.operand_demanded_bits(call_argument(m.resolve(fshl_call)?, 1)?)?),
        "11110000"
    );
    assert_eq!(
        bits(fshl_demanded.operand_demanded_bits(call_argument(m.resolve(fshl_call)?, 2)?)?),
        "00000111"
    );

    let fshr_demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), fshr_host)?;
    assert_eq!(
        bits(fshr_demanded.operand_demanded_bits(call_argument(m.resolve(fshr_call)?, 0)?)?),
        "00000000"
    );
    assert_eq!(
        bits(fshr_demanded.operand_demanded_bits(call_argument(m.resolve(fshr_call)?, 1)?)?),
        "00111100"
    );
    assert_eq!(
        bits(fshr_demanded.operand_demanded_bits(call_argument(m.resolve(fshr_call)?, 2)?)?),
        "00000111"
    );

    let fshr_zero_demanded =
        fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), fshr_zero_host)?;
    assert_eq!(
        bits(
            fshr_zero_demanded
                .operand_demanded_bits(call_argument(m.resolve(fshr_zero_call)?, 0)?)?
        ),
        "00001111"
    );
    assert_eq!(
        bits(
            fshr_zero_demanded
                .operand_demanded_bits(call_argument(m.resolve(fshr_zero_call)?, 1)?)?
        ),
        "00000000"
    );
    assert_eq!(
        bits(
            fshr_zero_demanded
                .operand_demanded_bits(call_argument(m.resolve(fshr_zero_call)?, 2)?)?
        ),
        "00000111"
    );

    let wide_fshl_demanded =
        fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), wide_fshl_host)?;
    assert_eq!(
        wide_fshl_demanded.operand_demanded_bits(call_argument(m.resolve(wide_fshl_call)?, 0)?)?,
        ApInt::from_words(128, &[0x7f])
    );
    assert_eq!(
        wide_fshl_demanded.operand_demanded_bits(call_argument(m.resolve(wide_fshl_call)?, 1)?)?,
        ApInt::one_bit_set(128, 127)
    );
    assert_eq!(
        wide_fshl_demanded.operand_demanded_bits(call_argument(m.resolve(wide_fshl_call)?, 2)?)?,
        ApInt::from_words(128, &[127])
    );

    let umax_demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), umax_host)?;
    assert_eq!(
        bits(umax_demanded.operand_demanded_bits(call_argument(m.resolve(umax_call)?, 0)?)?),
        "11110000"
    );
    assert_eq!(
        bits(umax_demanded.operand_demanded_bits(call_argument(m.resolve(umax_call)?, 1)?)?),
        "11110000"
    );

    let umin_demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), umin_host)?;
    assert_eq!(
        bits(umin_demanded.operand_demanded_bits(call_argument(m.resolve(umin_call)?, 0)?)?),
        "11110000"
    );
    assert_eq!(
        bits(umin_demanded.operand_demanded_bits(call_argument(m.resolve(umin_call)?, 1)?)?),
        "11110000"
    );

    let smax_demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), smax_host)?;
    assert_eq!(
        bits(smax_demanded.operand_demanded_bits(call_argument(m.resolve(smax_call)?, 0)?)?),
        "11110000"
    );
    assert_eq!(
        bits(smax_demanded.operand_demanded_bits(call_argument(m.resolve(smax_call)?, 1)?)?),
        "11110000"
    );

    let smin_demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), smin_host)?;
    assert_eq!(
        bits(smin_demanded.operand_demanded_bits(call_argument(m.resolve(smin_call)?, 0)?)?),
        "11110000"
    );
    assert_eq!(
        bits(smin_demanded.operand_demanded_bits(call_argument(m.resolve(smin_call)?, 1)?)?),
        "11110000"
    );
    Ok(())
}

/// Defensive regression for `llvm/lib/IR/Intrinsics.cpp::getIntrinsicInfoTableEntries`
/// and `llvm/lib/Analysis/DemandedBits.cpp::determineLiveOperandBits`:
/// intrinsic operand masks require a generated intrinsic callee; ordinary
/// lookalike functions stay conservative.
#[test]
fn demanded_bits_ignore_mismatched_intrinsic_declarations() -> Result<(), IrError> {
    let mut module = module_new!("demanded-intrinsic-mismatch")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i16_ty = m.i16_type();
    let fn_ty = m.function_type(i16_ty, [i16_ty.as_type()])?;
    let malformed =
        key.globals()
            .add_function_dyn("not.llvm.bitreverse.i8", fn_ty, Linkage::External)?;
    let host_ty = m.function_type(i16_ty, [i16_ty.as_type()])?;
    let host = key
        .globals()
        .add_function_dyn("host", host_ty, Linkage::External)?;
    let entry = m.resolve(host)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x: IntValue<'_, i16, _> = m.resolve(host)?.param(0)?.try_into()?;
    let call_call = b
        .call_builder(m.resolve(malformed)?)
        .arg(x)
        .name("rev")
        .build()?;
    let call: IntValue<'_, i16, _> = b
        .resolve(call_call)?
        .return_value()
        .expect("lookalike returns value")
        .try_into()?;
    let masked = b.int_and::<i16, _, _, _>(call, i16_ty.const_int(0x00ff_u16), "mask")?;
    b.ret(masked)?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), host)?;
    assert_eq!(
        bits(demanded.operand_demanded_bits(call_argument(m.resolve(call_call)?, 0)?)?),
        "1111111111111111"
    );
    Ok(())
}

/// Regression for `llvm/lib/Analysis/DemandedBits.cpp::isUseDead`: operands of
/// unreachable dead integer users have no demanded bits.
#[test]
fn operands_of_dead_integer_instruction_are_dead() -> Result<(), IrError> {
    let mut module = module_new!("demanded-dead-use")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("dead", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let dead = b.int_and::<i32, _, _, _>(a, i32_ty.const_int(15_u32), "dead")?;
    b.ret(i32_ty.const_int(0_u32))?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), f)?;

    assert!(demanded.is_instruction_dead(m.resolve(dead)?.as_erased()));
    let left = occurrence(
        InstructionView::try_from(m.resolve(dead)?.as_erased())?,
        OperandRole::Left,
    )?;
    assert!(demanded.is_use_dead(left)?);
    assert_eq!(
        bits(demanded.operand_demanded_bits(left)?),
        "00000000000000000000000000000000"
    );
    Ok(())
}

/// llvmkit-specific check for an observed use retained across an edit.
/// `llvm/lib/Analysis/DemandedBits.cpp::DemandedBits::getDemandedBits(Use *)`
/// and `isUseDead` inspect the current operand through LLVM's in-place use.
#[test]
fn demanded_bits_refuses_a_changed_occurrence() -> Result<(), IrError> {
    let mut module = module_new!("demanded-historical-use")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let signature = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let function = key
        .globals()
        .add_function_dyn("f", signature, Linkage::External)?;
    let entry = m.resolve(function)?.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let input: IntValue<'_, i32, _> = m.resolve(function)?.param(0)?.try_into()?;
    let source = builder.int_add::<i32, _, _, _>(input, i32_ty.const_int(1_u32), "source")?;
    let masked = builder.int_and::<i32, _, _, _>(source, i32_ty.const_int(15_u32), "masked")?;
    let masked_view = InstructionView::try_from(m.resolve(masked)?.as_erased())?;
    let observed = occurrence(masked_view, OperandRole::Left)?;

    let (definition, cursor) = BlockCursor::at_start(builder.into_insert_block())
        .step()
        .expect("the source is the first instruction");
    definition.replace_all_uses_with(&mut key, i32_ty.const_int(16_u32))?;
    IrBuilder::with_folder(&mut key, NoFolder)
        .position_at_end(cursor.into_block())?
        .ret(masked)?;

    let mut manager = FunctionAnalysisManager::new();
    manager.register_pass(DemandedBitsAnalysis);
    let demanded = manager.result::<DemandedBitsAnalysis, _>(key.analysis_read(), function)?;
    assert_eq!(
        demanded.operand_demanded_bits(observed),
        Err(IrError::OperandEdit(OperandEditError::StaleUse))
    );
    assert_eq!(
        demanded.is_use_dead(observed),
        Err(IrError::OperandEdit(OperandEditError::StaleUse))
    );
    let current = occurrence(masked_view, OperandRole::Left)?;
    assert!(!demanded.is_use_dead(current)?);
    assert_eq!(
        demanded.operand_demanded_bits(current)?,
        ApInt::low_bits_set(32, 4)
    );
    Ok(())
}

/// llvmkit-specific subject admission for the per-function analysis in
/// `llvm/lib/Analysis/DemandedBits.cpp::DemandedBits::performAnalysis`.
#[test]
fn demanded_bits_refuses_uses_outside_the_analyzed_function() -> Result<(), IrError> {
    fn body<'ctx>(
        layout: &mut LayoutToken<'ctx, DynBrand>,
        name: &str,
    ) -> Result<(FunctionId<Dyn, DynBrand>, Use<'ctx, DynBrand>), IrError> {
        let ir = layout.module();
        let ty = ir.i32_type();
        let signature = ir.function_type(ty, [ty.as_type()])?;
        let function = layout
            .globals()
            .add_function_dyn(name, signature, Linkage::External)?;
        let handle = ir.resolve(function)?;
        let entry = handle.append_basic_block(layout, "entry")?;
        let builder = IrBuilder::at_end(layout, entry)?;
        let input: IntValue<'_, i32, _> = handle.param(0)?.try_into()?;
        let masked = builder.int_and::<i32, _, _, _>(input, ty.const_int(15_u32), "masked")?;
        let user = InstructionView::try_from(ir.resolve(masked)?.as_erased())?;
        builder.ret(masked)?;
        Ok((function, occurrence(user, OperandRole::Left)?))
    }

    let mut home = Module::dynamic("home")?;
    let mut foreign = Module::dynamic("foreign")?;
    let mut home_layout = home.layout_token();
    let mut foreign_layout = foreign.layout_token();
    let (function, local) = body(&mut home_layout, "f")?;
    let (_, foreign_use) = body(&mut foreign_layout, "f")?;
    let (_, other_function_use) = body(&mut home_layout, "g")?;

    let mut manager = FunctionAnalysisManager::new();
    manager.register_pass(DemandedBitsAnalysis);
    let demanded =
        manager.result::<DemandedBitsAnalysis, _>(home_layout.analysis_read(), function)?;
    assert_eq!(
        demanded.operand_demanded_bits(local)?,
        ApInt::low_bits_set(32, 4)
    );
    assert!(!demanded.is_use_dead(local)?);
    for (observed, expected) in [
        (foreign_use, IrError::ForeignValueId),
        (
            other_function_use,
            IrError::Block(BlockError::BlockNotInFunction),
        ),
    ] {
        assert_eq!(
            demanded.operand_demanded_bits(observed),
            Err(expected.clone())
        );
        assert_eq!(demanded.is_use_dead(observed), Err(expected));
    }
    Ok(())
}

/// Port of `llvm/lib/Transforms/InstCombine/InstCombineSimplifyDemanded.cpp`:
/// demanded bits that are all known can produce a replacement constant while
/// the demanded mask is narrower than the full scalar width.
#[test]
fn simplify_demanded_bits_replaces_known_demanded_low_bits() -> Result<(), IrError> {
    let mut module = module_new!("demanded-simplify")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i8_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let lhs = i32_ty.const_int(0xffff_0000_u32);
    let high = b.int_and::<i32, _, _, _>(lhs, i32_ty.const_int(0x0000_00ff_u32), "high")?;
    let lo = b.trunc(high, i8_ty, "lo")?;
    b.ret(lo)?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), f)?;
    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    let simplified = simplify_demanded_bits(m.resolve(high)?.as_erased(), demanded, &query)?;

    assert!(simplified.demanded_bits_changed());
    assert_eq!(
        bits(simplified.demanded_bits().clone()),
        "00000000000000000000000011111111"
    );
    // The result hands back a storable id; view it to read the constant.
    let replacement = simplified.replacement().expect("replacement");
    // The result hands back a storable id; view + narrow it to read the
    // constant's bits.
    let replacement: Constant<'_, _> = m
        .resolve(replacement)?
        .as_erased()
        .try_into()
        .expect("the replacement is a constant");
    let replacement: ConstantIntValue<'_, IntDyn, _> = replacement
        .try_into()
        .expect("the replacement is an integer constant");
    assert_eq!(
        bits(replacement.ap_int()),
        "00000000000000000000000000000000"
    );
    Ok(())
}

/// Port of `llvm/lib/Transforms/InstCombine/InstCombineSimplifyDemanded.cpp`
/// as a real function transform: proven demanded constants are RAUW'd and erased.
#[test]
fn simplify_demanded_bits_pass_folds_known_demanded_low_bits() -> Result<(), IrError> {
    let mut module = module_new!("demanded-pass")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i8_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let lhs = i32_ty.const_int(0xffff_0000_u32);
    let high = b.int_and::<i32, _, _, _>(lhs, i32_ty.const_int(0x0000_00ff_u32), "high")?;
    let lo = b.trunc(high, i8_ty, "lo")?;
    b.ret(lo)?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    analyses.register_function_analysis(DemandedBitsAnalysis);
    analyses.function_result::<DemandedBitsAnalysis, _>(verified.analysis_read(), f)?;

    let mut unverified =
        run_function_pass(simplify_demanded_bits_pass(), verified, f, &mut analyses)?;
    assert!(
        analyses
            .function_manager()
            .cached_result::<DemandedBitsAnalysis, _>(unverified.layout_token().analysis_read(), f)
            .is_none(),
        "rewriting a value must evict the earlier demanded bits"
    );
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert!(text.contains("ret i8 0"), "{text}");
    assert!(!text.contains(" and "), "{text}");
    assert!(!text.contains("trunc "), "{text}");
    Ok(())
}

/// Port of `llvm/test/Transforms/InstCombine/assoc-cast-assoc.ll::AndZextAnd`:
/// this is the upstream fixture called out as being handled by
/// SimplifyDemandedBits / ShrinkDemandedConstant.
#[test]
fn simplify_demanded_bits_pass_ports_and_zext_and() -> Result<(), IrError> {
    let mut module = module_new!("assoc-cast-assoc")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i3_ty = m.int_type_n::<3>();
    let i5_ty = m.int_type_n::<5>();
    let fn_ty = m.function_type(i5_ty, [i3_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("AndZextAnd", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let a: IntValue<'_, Width<3>, _> = m.resolve(f)?.param(0)?.try_into()?;
    let op1_rhs = i3_ty.const_ap_int(&ApInt::from_words(3, &[3]))?;
    let op2_rhs = i5_ty.const_ap_int(&ApInt::from_words(5, &[14]))?;
    let op1 = b.int_and::<Width<3>, _, _, _>(a, op1_rhs, "op1")?;
    let cast = b.zext_dyn(b.resolve(op1)?.as_dyn(), i5_ty.as_dyn(), "cast")?;
    let op2 = b.int_and_dyn(b.resolve(cast)?.as_erased(), op2_rhs.as_erased(), "op2")?;
    b.ret(op2)?;

    let before = format!("{m}");
    assert!(before.contains("%op1 = and i3 %0, 3"), "{before}");
    assert!(before.contains("%op2 = and i5 %cast, 14"), "{before}");

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let unverified = run_function_pass(simplify_demanded_bits_pass(), verified, f, &mut analyses)?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert_eq!(
        text,
        concat!(
            "; ModuleID = 'assoc-cast-assoc'\n",
            "\n",
            "define i5 @AndZextAnd(i3 %0) {\n",
            "entry:\n",
            "  %op1 = and i3 %0, 2\n",
            "  %cast = zext nneg i3 %op1 to i5\n",
            "  ret i5 %cast\n",
            "}\n",
        )
    );
    Ok(())
}

/// Port of `llvm/lib/Transforms/InstCombine/InstCombineSimplifyDemanded.cpp`
/// `SimplifyDemandedUseBits` zext arm: when simplifying the zext operand or
/// mutating its old proof in place, LLVM drops poison-generating flags because
/// the old non-negative proof may be removed.
#[test]
fn simplify_demanded_bits_pass_drops_stale_zext_nneg_after_operand_replacement()
-> Result<(), IrError> {
    let mut module = module_new!("demanded-zext-nneg")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i3_ty = m.int_type_n::<3>();
    let i5_ty = m.int_type_n::<5>();
    let fn_ty = m.function_type(i5_ty, [i3_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("DropStaleZextNNeg", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let a: IntValue<'_, Width<3>, _> = m.resolve(f)?.param(0)?.try_into()?;
    let proof_mask = i3_ty.const_ap_int(&ApInt::from_words(3, &[3]))?;
    let proof = b.int_and::<Width<3>, _, _, _>(a, proof_mask, "proof")?;
    let cast = b.zext_with_flags_dyn(
        b.resolve(proof)?.as_dyn(),
        i5_ty.as_dyn(),
        ZextFlags::new().nneg(),
        "cast",
    )?;
    let low_mask = i5_ty.const_ap_int(&ApInt::from_words(5, &[3]))?;
    let low = b.int_and_dyn(b.resolve(cast)?.as_erased(), low_mask.as_erased(), "low")?;
    b.ret(low)?;

    let mutate_fn_ty = m.function_type(i5_ty, [i3_ty.as_type()])?;
    let mutate_f = key.globals().add_function_dyn(
        "DropStaleZextNNegMutate",
        mutate_fn_ty,
        Linkage::External,
    )?;
    let mutate_entry = m.resolve(mutate_f)?.append_basic_block(&mut key, "entry")?;
    let mutate_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(mutate_entry)?;
    let mutate_arg: IntValue<'_, Width<3>, _> = m.resolve(mutate_f)?.param(0)?.try_into()?;
    let sign_bit = i3_ty.const_ap_int(&ApInt::from_words(3, &[4]))?;
    let sign_mut = mutate_b.int_or::<Width<3>, _, _, _>(mutate_arg, sign_bit, "sign.mut")?;
    let proof_mut = mutate_b.int_xor::<Width<3>, _, _, _>(sign_mut, sign_bit, "proof.mut")?;
    let cast_mut = mutate_b.zext_with_flags_dyn(
        mutate_b.resolve(proof_mut)?.as_dyn(),
        i5_ty.as_dyn(),
        ZextFlags::new().nneg(),
        "cast.mut",
    )?;
    let low_mut = mutate_b.int_and_dyn(
        mutate_b.resolve(cast_mut)?.as_erased(),
        low_mask.as_erased(),
        "low.mut",
    )?;
    let zero_i3 = i3_ty.const_ap_int(&ApInt::zero(3))?;
    let _extra_mut = mutate_b.int_add::<Width<3>, _, _, _>(proof_mut, zero_i3, "extra.mut")?;
    mutate_b.ret(low_mut)?;

    let before = format!("{m}");
    assert!(before.contains("%proof = and i3 %0, 3"), "{before}");
    assert!(
        before.contains("%cast = zext nneg i3 %proof to i5"),
        "{before}"
    );
    assert!(
        before.contains("%proof.mut = xor i3 %sign.mut, -4"),
        "{before}"
    );
    assert!(
        before.contains("%cast.mut = zext nneg i3 %proof.mut to i5"),
        "{before}"
    );

    // Both functions are named by **id**, so nothing borrows the module
    // across the `verify` move.
    let verified = module.verify()?;
    // The module has two definitions; the retired adaptor visited both, so
    // the single-pass driver runs over each in module order, re-verifying
    // between (a mutating pass downgrades the module).
    let mut analyses = Analyses::new();
    let after_f = run_function_pass(simplify_demanded_bits_pass(), verified, f, &mut analyses)?;
    let reverified_f = after_f.verify()?;
    let unverified = run_function_pass(
        simplify_demanded_bits_pass(),
        reverified_f,
        mutate_f,
        &mut analyses,
    )?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert!(!text.contains("zext nneg"), "{text}");
    assert!(text.contains("%cast = zext i3 %0 to i5"), "{text}");
    assert!(text.contains("%low = and i5 %cast, 3"), "{text}");
    assert!(text.contains("%low.mut = and i5 %cast.mut, 3"), "{text}");
    assert!(!text.contains("%proof ="), "{text}");
    Ok(())
}

/// Port of `llvm/lib/Transforms/InstCombine/InstCombineSimplifyDemanded.cpp`:
/// unused integer instruction chains with no demanded bits are erased by the
/// transform.
#[test]
fn simplify_demanded_bits_pass_erases_dead_integer_chain() -> Result<(), IrError> {
    let mut module = module_new!("demanded-pass-dead")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let dead0 = b.int_and::<i32, _, _, _>(x, i32_ty.const_int(15_u32), "dead0")?;
    let _dead1 = b.int_xor::<i32, _, _, _>(dead0, i32_ty.const_int(3_u32), "dead1")?;
    b.ret(i32_ty.const_int(0_u32))?;

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let unverified = run_function_pass(simplify_demanded_bits_pass(), verified, f, &mut analyses)?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert!(!text.contains("dead0"), "{text}");
    assert!(!text.contains("dead1"), "{text}");
    assert!(text.contains("ret i32 0"), "{text}");
    Ok(())
}

/// Port of `llvm/lib/Analysis/DemandedBits.cpp`: variable shifts must demand
/// every source bit that may move into a demanded result bit.
#[test]
fn variable_lshr_demands_source_bits_that_can_reach_low_result() -> Result<(), IrError> {
    let mut module = module_new!("demanded-variable-shift")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i1_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let amount: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let masked = b.int_and::<i32, _, _, _>(a, i32_ty.const_int(256_u32), "masked")?;
    let shifted = b.int_lshr::<i32, _, _, _>(masked, amount, "shifted")?;
    let lo = b.trunc(shifted, i1_ty, "lo")?;
    b.ret(lo)?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), f)?;
    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(masked)?.as_erased())?),
        "11111111111111111111111111111111"
    );

    let verified = module.verify()?;
    let mut analyses = Analyses::new();
    let unverified = run_function_pass(simplify_demanded_bits_pass(), verified, f, &mut analyses)?;
    let reverified = unverified.verify()?;
    let text = format!("{reverified}");

    assert!(text.contains("and i32 %0, 256"), "{text}");
    assert!(text.contains("lshr i32 %masked, %1"), "{text}");
    Ok(())
}

/// Port of `llvm/lib/Analysis/DemandedBits.cpp::GetShiftedRange`: known
/// variable-shift ranges only demand source bits that can reach demanded output
/// bits.
#[test]
fn variable_lshr_with_known_amount_range_demands_reachable_source_bits() -> Result<(), IrError> {
    let mut module = module_new!("demanded-variable-shift-range")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i1_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let a: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let amount: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let amount_range =
        b.int_and::<i32, _, _, _>(amount, i32_ty.const_int(3_u32), "amount.range")?;
    let shifted = b.int_lshr::<i32, _, _, _>(a, amount_range, "shifted")?;
    let lo = b.trunc(shifted, i1_ty, "lo")?;
    b.ret(lo)?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), f)?;
    assert_eq!(
        bits(demanded.operand_demanded_bits(occurrence(
            InstructionView::try_from(m.resolve(shifted)?.as_erased())?,
            OperandRole::Left,
        )?)?),
        "00000000000000000000000000001111"
    );
    Ok(())
}

/// **No upstream counterpart**: pins `DemandedBits::getDemandedBits`'s
/// `DL.getTypeSizeInBits(I->getType()->getScalarType())`. A non-integer value is
/// reported all-ones at its scalar's width, fixed or scalable: not at the
/// width of the whole vector, and not at a scalable vector's known minimum.
#[test]
fn a_vector_of_floats_is_demanded_at_its_scalar_width() -> Result<(), IrError> {
    let mut module = module_new!("demanded-scalar-width")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let fixed = VectorType::of(f32_ty, lanes::<4>());
    let scalable = VectorType::scalable_of(f32_ty, lanes::<4>());
    let fn_ty = m.function_type(
        m.void_type(),
        [fixed.as_type(), scalable.as_type(), f32_ty.as_type()],
    )?;
    let f = key
        .globals()
        .add_function_dyn("floats", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    b.ret_void()?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), f)?;

    for index in 0..3 {
        let value = m.resolve(f)?.param(index)?.as_erased();
        assert_eq!(
            demanded.demanded_bits(value)?.bit_width(),
            32,
            "parameter {index}"
        );
    }
    Ok(())
}

/// `DemandedBits::getDemandedBits(Instruction *)` answers an untracked value
/// with `APInt::getAllOnes(DL.getTypeSizeInBits(T->getScalarType()))`, and
/// `getDemandedBits(Use *)` asks it of the use's user. Each way that line
/// fails upstream is a typed refusal here: a `void` user (the `store` of an
/// integer) is the `isSized` assert, a homogeneous struct of scalable vectors
/// (sized, at a scalable size) the fatal `TypeSize::operator ScalarTy`, and an
/// array of 2^35 bits the narrowing to `unsigned`. No upstream test reaches
/// any of them, since upstream's callers ask only of integer instructions.
/// llvmkit-specific regression: each answered a zero-width mask, on which
/// every predicate is vacuously true. Positive control: the `add` the store
/// reads demands all 32 bits.
#[test]
fn a_value_with_no_bit_width_is_refused_with_its_reason() -> Result<(), IrError> {
    let mut module = module_new!("demanded-no-width")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let scalable = VectorType::scalable_of(i32_ty, lanes::<4>()).as_type();
    let tuple = m.struct_type([scalable, scalable])?.as_type();
    let wide = m.array_type(m.i64_type(), 1 << 29)?.as_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(
        m.void_type(),
        [i32_ty.as_type(), ptr_ty.as_type(), tuple, wide],
    )?;
    let f = key
        .globals()
        .add_function_dyn("no_width", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let p: PointerValue<'_, SpaceDyn, _> = m.resolve(f)?.param(1)?.try_into()?;
    let sum = b.int_add::<i32, _, _, _>(x, i32_ty.const_int(1_u32), "sum")?;
    let store = b.store(sum, p)?;
    b.ret_void()?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DemandedBitsAnalysis);
    let demanded = fam.result::<DemandedBitsAnalysis, _>(key.analysis_read(), f)?;

    assert_eq!(
        bits(demanded.demanded_bits(m.resolve(sum)?.as_erased())?),
        "11111111111111111111111111111111"
    );
    assert_eq!(
        demanded.demanded_bits(store.to_erased()),
        Err(IrError::UnsizedType {
            kind: TypeKindLabel::Void
        })
    );
    assert_eq!(
        demanded.operand_demanded_bits(occurrence(store.as_view(), OperandRole::StoredValue)?),
        Err(IrError::UnsizedType {
            kind: TypeKindLabel::Void
        })
    );
    assert_eq!(
        demanded.demanded_bits(m.resolve(f)?.param(2)?.as_erased()),
        Err(IrError::ScalableBitWidth {
            kind: TypeKindLabel::Struct
        })
    );
    assert_eq!(
        demanded.demanded_bits(m.resolve(f)?.param(3)?.as_erased()),
        Err(IrError::BitWidthTooWide {
            kind: TypeKindLabel::Array,
            bits: 1 << 35
        })
    );
    Ok(())
}
