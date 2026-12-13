use llvmkit_ir::DataLayout;
use llvmkit_ir::{
    Align, ApInt, AttrIndex, AttrKind, Attribute, AttributeStorage, CallAttributeData, CfgAnalyses,
    ConstantExprOpcode, ConstantExprOptions, DominatorTreeAnalysis, Dyn, DynBrand,
    FunctionAnalysisManager, InstructionView, IntValue, IrBuilder, IrError, KnownBits,
    KnownBitsAnalysis, Linkage, LshrFlags, MetadataAttachmentKind, ModuleBrand, MulFlags, NoFolder,
    PointerValue, PreservedAnalyses, ShuffleMaskElem, TypeKindLabel, Value, ValueTrackingQuery,
    Width, compute_known_bits, is_known_non_zero, is_known_not_poison, is_known_one, is_known_zero,
    known_bits_from_operator, module_new,
};
use llvmkit_ir::{GepNoWrapFlags, VectorType, lanes, pointer_base_with_constant_offset};

fn zeros(width: usize) -> String {
    "0".repeat(width)
}

fn known<'a, B: ModuleBrand + 'a>(
    value: Value<'a, B>,
    query: &ValueTrackingQuery<'_, 'a, B>,
) -> Result<KnownBits, IrError> {
    compute_known_bits(value, query)
}

/// Port of `llvm/unittests/Analysis/ValueTrackingTest.cpp::TEST_F(ComputeKnownBitsTest, ComputeKnownBits)`
/// and `llvm/test/Analysis/ValueTracking/known-bits.ll` integer-operator cases.
#[test]
fn constants_and_integer_operators_compute_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-int")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let fn_ty = m.function_type_no_parameters(i8_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let c_aa = i8_ty.const_int(0xaa_u8);
    let c_0f = i8_ty.const_int(0x0f_u8);
    let c_03 = i8_ty.const_int(0x03_u8);
    let c_04 = i8_ty.const_int(0x04_u8);
    let c_08 = i8_ty.const_int(0x08_u8);
    let c_01 = i8_ty.const_int(0x01_u8);

    let and_v = b.int_and::<i8, _, _, _>(c_aa, c_0f, "and")?;
    let or_v = b.int_or::<i8, _, _, _>(c_aa, c_0f, "or")?;
    let xor_v = b.int_xor::<i8, _, _, _>(c_aa, c_0f, "xor")?;
    let add_v = b.int_add::<i8, _, _, _>(c_aa, c_01, "add")?;
    let mul_v = b.int_mul::<i8, _, _, _>(c_03, c_04, "mul")?;
    let shl_v = b.int_shl::<i8, _, _, _>(c_03, c_01, "shl")?;
    let lshr_v = b.int_lshr::<i8, _, _, _>(c_08, c_01, "lshr")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);

    assert_eq!(known(c_aa.as_erased(), &query)?.to_string(), "10101010");
    assert_eq!(
        known(b.resolve(and_v)?.as_erased(), &query)?.to_string(),
        "00001010"
    );
    assert_eq!(
        known(b.resolve(or_v)?.as_erased(), &query)?.to_string(),
        "10101111"
    );
    assert_eq!(
        known(b.resolve(xor_v)?.as_erased(), &query)?.to_string(),
        "10100101"
    );
    assert_eq!(
        known(b.resolve(add_v)?.as_erased(), &query)?.to_string(),
        "10101011"
    );
    assert_eq!(
        known(b.resolve(mul_v)?.as_erased(), &query)?.to_string(),
        "00001100"
    );
    assert_eq!(
        known(b.resolve(shl_v)?.as_erased(), &query)?.to_string(),
        "00000110"
    );
    assert_eq!(
        known(b.resolve(lshr_v)?.as_erased(), &query)?.to_string(),
        "00000100"
    );
    assert!(is_known_non_zero(c_aa.as_erased(), &query)?);
    assert!(!is_known_zero(c_aa.as_erased(), &query)?);
    assert!(is_known_one(c_aa.as_erased(), 7, &query)?);
    Ok(())
}

/// Port of `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromOperator`
/// signed `sdiv` / `srem` arms.
#[test]
fn signed_division_and_remainder_compute_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-signed-div-rem")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let fn_ty = m.function_type_no_parameters(i8_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let sdiv = b.int_sdiv::<i8, _, _, _>(i8_ty.const_int(-64_i8), i8_ty.const_int(2_i8), "sd")?;
    let srem = b.int_srem::<i8, _, _, _>(i8_ty.const_int(7_i8), i8_ty.const_int(4_i8), "sr")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert_eq!(
        known(b.resolve(sdiv)?.as_erased(), &query)?.to_string(),
        "111?????"
    );
    assert_eq!(
        known(b.resolve(srem)?.as_erased(), &query)?.to_string(),
        "00000011"
    );
    Ok(())
}

/// Port of `llvm/unittests/Analysis/ValueTrackingTest.cpp::TEST_F(ComputeKnownBitsTest, ComputeKnownBits)`
/// cast/select/phi/freeze/icmp propagation shape.
#[test]
fn casts_select_phi_freeze_and_icmp_compute_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-flow")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i8_ty = m.i8_type();
    let i16_ty = m.i16_type();
    let fn_ty = m.function_type(i8_ty, [i1_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let other = m.resolve(f)?.append_basic_block(&mut key, "other")?;
    // join(%p: i8): the phi is the block's head-phi parameter, seeded from
    // each predecessor by a block-argument `br`.
    let bwp = IrBuilder::new_for::<Dyn>(&mut key);
    let (join, params) = bwp.append_block_with_params(m.resolve(f)?, &[i8_ty.as_type()], "join")?;
    let join_label = join.id();

    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let cond: IntValue<'_, bool, _> = m.resolve(f)?.param(0)?.try_into()?;
    let c_aa = i8_ty.const_int(0xaa_u8);
    let c_ae = i8_ty.const_int(0xae_u8);
    let c_aa_val: IntValue<'_, i8, _> = c_aa.as_constant().try_into()?;
    let c_ae_val: IntValue<'_, i8, _> = c_ae.as_constant().try_into()?;
    let select = b.select(cond, c_aa_val, c_ae_val, "sel")?;
    b.br_with_args(join_label, &[i8_ty.const_int(0x03_u8).as_erased()])?;

    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(other)?;
    b.br_with_args(join_label, &[i8_ty.const_int(0x07_u8).as_erased()])?;

    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(join)?;
    let phi = params[0];
    let trunc_src: IntValue<'_, i16, _> = i16_ty.const_int(0x00f0_u16).as_constant().try_into()?;
    let zext_src: IntValue<'_, i8, _> = c_aa.as_constant().try_into()?;
    let sext_src: IntValue<'_, i8, _> = c_aa.as_constant().try_into()?;
    let bitcast_src: IntValue<'_, i8, _> = i8_ty.const_int(0x5a_u8).as_constant().try_into()?;
    let trunc = b.trunc::<i16, i8, _, _>(trunc_src, i8_ty, "tr")?;
    let zext = b.zext::<i8, i16, _, _>(zext_src, i16_ty, "zext")?;
    let sext = b.sext::<i8, i16, _, _>(sext_src, i16_ty, "sext")?;
    let bitcast = b.bitcast_int_to_int(bitcast_src, m.int_type_n::<8>(), "bc")?;
    let freeze = b.freeze(c_aa, "fr")?;
    let cmp = b.icmp_eq::<i8, _, _, _>(c_aa, c_aa, "cmp")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);

    assert_eq!(
        known(b.resolve(select)?.as_erased(), &query)?.to_string(),
        "10101?10"
    );
    assert_eq!(known(phi, &query)?.to_string(), "00000?11");
    assert_eq!(
        known(b.resolve(trunc)?.as_erased(), &query)?.to_string(),
        "11110000"
    );
    assert_eq!(
        known(b.resolve(zext)?.as_erased(), &query)?.to_string(),
        "0000000010101010"
    );
    assert_eq!(
        known(b.resolve(sext)?.as_erased(), &query)?.to_string(),
        "1111111110101010"
    );
    assert_eq!(
        known(b.resolve(bitcast)?.as_erased(), &query)?.to_string(),
        "01011010"
    );
    assert_eq!(
        known(b.resolve(freeze)?.to_erased(), &query)?.to_string(),
        "10101010"
    );
    assert_eq!(known(b.resolve(cmp)?.as_erased(), &query)?.to_string(), "1");
    Ok(())
}

/// Port of `llvm/lib/Analysis/ValueTracking.cpp::getKnownBitsFromAndXorOr`
/// low-bit refinements for `and`/`or`/`xor` with `x +/- odd`.
#[test]
fn bitwise_with_self_plus_odd_refines_low_bit() -> Result<(), IrError> {
    let mut module = module_new!("vt-bitwise-odd")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let fn_ty = m.function_type(i8_ty, [i8_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x: IntValue<'_, i8, _> = m.resolve(f)?.param(0)?.try_into()?;
    let x_plus_one = b.int_add::<i8, _, _, _>(x, i8_ty.const_int(1_u8), "x1")?;
    let and_v = b.int_and::<i8, _, _, _>(x, x_plus_one, "and")?;
    let or_v = b.int_or::<i8, _, _, _>(x, x_plus_one, "or")?;
    let xor_v = b.int_xor::<i8, _, _, _>(x, x_plus_one, "xor")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert!(known(b.resolve(and_v)?.as_erased(), &query)?.is_known_zero(0));
    assert!(known(b.resolve(or_v)?.as_erased(), &query)?.is_known_one(0));
    assert!(known(b.resolve(xor_v)?.as_erased(), &query)?.is_known_one(0));
    Ok(())
}

/// Port of `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsMul`: `mul nsw`
/// with the same operand on both sides has a non-negative result.
#[test]
fn mul_nsw_self_product_is_non_negative() -> Result<(), IrError> {
    let mut module = module_new!("vt-mul-nsw")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let fn_ty = m.function_type(i8_ty, [i8_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x: IntValue<'_, i8, _> = m.resolve(f)?.param(0)?.try_into()?;
    let square = b.int_mul_with_flags(x, x, MulFlags::new().nsw(), "square")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert!(known(b.resolve(square)?.as_erased(), &query)?.is_known_zero(7));
    Ok(())
}

/// Port of `llvm/test/Analysis/ValueTracking/dereferenceable-and-aligned.ll`
/// alignment low-zero-bit reasoning, plus null-pointer all-zero facts.
#[test]
fn pointer_null_and_alloca_alignment_compute_low_zero_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-ptr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(ptr_ty.as_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let alloca = b.alloca_with_align(i32_ty, Align::new(16)?, "slot")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    let null_bits = known(ptr_ty.const_null().as_erased(), &query)?;
    let ptr_width = usize::try_from(dl.pointer_size_in_bits(llvmkit_ir::address_space::<0>()))
        .expect("u32 fits usize");
    assert_eq!(null_bits.to_string(), zeros(ptr_width));

    let alloca_bits = known(b.resolve(alloca)?.as_erased(), &query)?;
    for bit in 0..4 {
        assert!(
            alloca_bits.is_known_zero(bit),
            "bit {bit} should be zero: {alloca_bits}"
        );
    }
    Ok(())
}

/// Port of `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromRangeMetadata`
/// and the three `llvm/test/Analysis/ValueTracking/known-bits-from-range-md.ll`
/// checks: `test0` and `test1` fold to `ret i1 true`; `test2` must not.
#[test]
fn load_range_metadata_matches_known_bits_fixture() -> Result<(), IrError> {
    let mut module = module_new!("vt-range-md")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i8_ty = m.i8_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i1_ty, [ptr_ty.as_type()])?;

    let f0 = key
        .globals()
        .add_function_dyn("test0", fn_ty, Linkage::External)?;
    let entry0 = m.resolve(f0)?.append_basic_block(&mut key, "entry")?;
    let b0 = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry0)?;
    let p0: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f0)?.param(0)?.try_into()?;
    let val0 = b0.int_load::<i8, _, _>(p0, "val")?;
    let val0_id = b0.resolve(val0)?.as_erased().id();
    let mask128 = i8_ty.const_ap_int(&ApInt::from_words(8, &[128]))?;
    let and0 = b0.int_and::<i8, _, _, _>(val0, mask128, "and")?;
    let cmp0 = b0.icmp_eq::<i8, _, _, _>(and0, mask128, "is.eq")?;
    b0.ret(cmp0)?;
    let lo0 = key.metadata_constant(i8_ty.const_int(-50_i8))?;
    let hi0 = key.metadata_constant(i8_ty.const_int(0_i8))?;
    let range0 = key.metadata_tuple([lo0, hi0])?;
    key.set_instruction_metadata(val0_id, MetadataAttachmentKind::Range, range0)?;

    let f1 = key
        .globals()
        .add_function_dyn("test1", fn_ty, Linkage::External)?;
    let entry1 = m.resolve(f1)?.append_basic_block(&mut key, "entry")?;
    let b1 = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry1)?;
    let p1: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f1)?.param(0)?.try_into()?;
    let val1 = b1.int_load::<i8, _, _>(p1, "val")?;
    let val1_id = b1.resolve(val1)?.as_erased().id();
    let mask64 = i8_ty.const_int(64_i8);
    let and1 = b1.int_and::<i8, _, _, _>(val1, mask64, "and")?;
    let cmp1 = b1.icmp_eq::<i8, _, _, _>(and1, mask64, "is.eq")?;
    b1.ret(cmp1)?;
    let lo1 = key.metadata_constant(i8_ty.const_int(64_i8))?;
    let hi1 = key.metadata_constant(i8_ty.const_ap_int(&ApInt::from_words(8, &[128]))?)?;
    let range1 = key.metadata_tuple([lo1, hi1])?;
    key.set_instruction_metadata(val1_id, MetadataAttachmentKind::Range, range1)?;

    let f2 = key
        .globals()
        .add_function_dyn("test2", fn_ty, Linkage::External)?;
    let entry2 = m.resolve(f2)?.append_basic_block(&mut key, "entry")?;
    let b2 = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry2)?;
    let p2: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f2)?.param(0)?.try_into()?;
    let val2 = b2.int_load::<i8, _, _>(p2, "val")?;
    let val2_id = b2.resolve(val2)?.as_erased().id();
    let and2 = b2.int_and::<i8, _, _, _>(val2, mask64, "and")?;
    let cmp2 = b2.icmp_eq::<i8, _, _, _>(and2, mask64, "is.eq")?;
    b2.ret(cmp2)?;
    let lo2 = key.metadata_constant(i8_ty.const_int(64_i8))?;
    let hi2 = key.metadata_constant(i8_ty.const_ap_int(&ApInt::from_words(8, &[129]))?)?;
    let range2 = key.metadata_tuple([lo2, hi2])?;
    key.set_instruction_metadata(val2_id, MetadataAttachmentKind::Range, range2)?;

    m.verify_borrowed()?;
    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert_eq!(
        known(m.resolve(cmp0)?.as_erased(), &query)?.to_string(),
        "1"
    );
    assert_eq!(
        known(m.resolve(cmp1)?.as_erased(), &query)?.to_string(),
        "1"
    );
    assert_eq!(
        known(m.resolve(cmp2)?.as_erased(), &query)?.to_string(),
        "?"
    );
    let query_without_instr_info = ValueTrackingQuery::new(&dl).without_instruction_info();
    assert!(known(m.resolve(cmp0)?.as_erased(), &query_without_instr_info)?.is_unknown());
    Ok(())
}

/// Port of `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromOperator`
/// call/invoke range-attribute arm, with print form from
/// `llvm/test/Assembler/amdgcn-intrinsic-attributes.ll`.
#[test]
fn call_return_range_attribute_contributes_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-call-range-attr")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i8_ty = m.i8_type();
    let callee = key
        .globals()
        .add_typed_function::<i8, (), _>("callee", Linkage::External)?
        .as_function();
    let caller_ty = m.function_type_no_parameters(i1_ty)?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let mut return_attrs = AttributeStorage::new();
    return_attrs.add(
        AttrIndex::Return,
        Attribute::range(i8_ty.as_type(), ApInt::zero(8), ApInt::from_words(8, &[64]))
            .expect("valid range"),
    );
    let attrs = CallAttributeData::new(return_attrs, Box::new([]), AttributeStorage::new());
    let call = b
        .call_builder(m.resolve(callee)?)
        .call_attributes(attrs)
        .name("val")
        .build()?;
    let call_value = b.resolve(call)?.return_int_value();
    let masked = b.int_and::<i8, _, _, _>(call_value, i8_ty.const_int(0x80_u8), "masked")?;
    let cmp = b.icmp_eq::<i8, _, _, _>(masked, i8_ty.const_int(0_u8), "is.zero")?;
    b.ret(cmp)?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert_eq!(known(m.resolve(cmp)?.as_erased(), &query)?.to_string(), "1");
    let text = format!("{m}");
    assert!(text.contains("call range(i8 0, 64) i8 @callee()"), "{text}");
    Ok(())
}

/// Port of `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromOperator`
/// `CallBase::getReturnedArgOperand` call/invoke arm.
#[test]
fn returned_argument_call_and_invoke_contribute_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-returned-arg")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let void_ty = m.void_type();
    let callee = key
        .globals()
        .add_typed_function::<i8, (i8,), _>("identity", Linkage::External)?
        .as_function();

    let mut arg_attr = AttributeStorage::new();
    arg_attr.add(
        AttrIndex::Param(0),
        Attribute::<DynBrand>::enum_attr(AttrKind::Returned).expect("returned is enum"),
    );
    let attrs = CallAttributeData::new(
        AttributeStorage::new(),
        Box::new([arg_attr]),
        AttributeStorage::new(),
    );

    let caller_ty = m.function_type_no_parameters(void_ty)?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let call_entry = m
        .resolve(caller)?
        .append_basic_block(&mut key, "call.entry")?;
    let invoke_entry = m
        .resolve(caller)?
        .append_basic_block(&mut key, "invoke.entry")?;
    let invoke_normal = m
        .resolve(caller)?
        .append_basic_block(&mut key, "invoke.normal")?;
    let invoke_unwind = m
        .resolve(caller)?
        .append_basic_block(&mut key, "invoke.unwind")?;
    let invoke_entry_label = invoke_entry.id();
    let invoke_normal_label = invoke_normal.id();
    let invoke_unwind_label = invoke_unwind.id();

    let call_b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(call_entry)?;
    let call = call_b
        .call_builder(m.resolve(callee)?)
        .arg(i8_ty.const_int(0xa5_u8))
        .call_attributes(attrs.clone())
        .name("call")
        .build()?;
    let call = call_b.resolve(call)?.return_int_value();
    let (_, _) = call_b.br(invoke_entry_label)?;

    let (_, invoke) = IrBuilder::with_folder(&mut key, NoFolder)
        .position_at_end(invoke_entry)?
        .invoke_dyn_with_config(
            m.resolve(callee)?,
            [i8_ty.const_int(0x3c_u8)],
            invoke_normal_label,
            invoke_unwind_label,
            llvmkit_ir::CallSiteConfig::new("invoke").attrs(attrs),
        )?;
    let invoke_value: IntValue<'_, i8, _> = invoke.to_erased().try_into()?;

    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(invoke_unwind)?
        .unreachable()?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(invoke_normal)?
        .ret_void()?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert_eq!(known(call.as_erased(), &query)?.to_string(), "10100101");
    assert_eq!(
        known(invoke_value.as_erased(), &query)?.to_string(),
        "00111100"
    );
    Ok(())
}

/// Port of `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromOperator`
/// call intrinsic arms for represented integer intrinsics.
#[test]
fn intrinsic_calls_compute_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-intrinsic-calls")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i8_ty = m.i8_type();
    let i16_ty = m.i16_type();
    let void_ty = m.void_type();

    let caller_ty = m.function_type_no_parameters(void_ty)?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let abs_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.abs.i8")?;
    let bitreverse_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.bitreverse.i8")?;
    let ctlz_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.ctlz.i8")?;
    let ctpop_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.ctpop.i8")?;
    let uadd_sat_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.uadd.sat.i8")?;
    let smax_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.smax.i8")?;
    let bswap_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.bswap.i16")?;
    let fshl_fn = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.fshl.i8")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let abs_call = b
        .call_builder(m.resolve(abs_fn)?)
        .arg(i8_ty.const_int(-5_i8))
        .arg(i1_ty.const_int(true))
        .name("abs")
        .build()?;
    let abs: IntValue<'_, i8, _> = b
        .resolve(abs_call)?
        .return_value()
        .expect("abs returns value")
        .try_into()?;

    let bitreverse_call = b
        .call_builder(m.resolve(bitreverse_fn)?)
        .arg(i8_ty.const_int(0x10_u8))
        .name("rev")
        .build()?;
    let bitreverse: IntValue<'_, i8, _> = b
        .resolve(bitreverse_call)?
        .return_value()
        .expect("bitreverse returns value")
        .try_into()?;

    let ctlz_call = b
        .call_builder(m.resolve(ctlz_fn)?)
        .arg(i8_ty.const_int(0x10_u8))
        .arg(i1_ty.const_int(true))
        .name("ctlz")
        .build()?;
    let ctlz: IntValue<'_, i8, _> = b
        .resolve(ctlz_call)?
        .return_value()
        .expect("ctlz returns value")
        .try_into()?;

    let ctpop_call = b
        .call_builder(m.resolve(ctpop_fn)?)
        .arg(i8_ty.const_int(0x0f_u8))
        .name("pop")
        .build()?;
    let ctpop: IntValue<'_, i8, _> = b
        .resolve(ctpop_call)?
        .return_value()
        .expect("ctpop returns value")
        .try_into()?;

    let uadd_sat_call = b
        .call_builder(m.resolve(uadd_sat_fn)?)
        .arg(i8_ty.const_int(250_u8))
        .arg(i8_ty.const_int(10_u8))
        .name("usat")
        .build()?;
    let uadd_sat: IntValue<'_, i8, _> = b
        .resolve(uadd_sat_call)?
        .return_value()
        .expect("uadd.sat returns value")
        .try_into()?;

    let smax_call = b
        .call_builder(m.resolve(smax_fn)?)
        .arg(i8_ty.const_int(-5_i8))
        .arg(i8_ty.const_int(7_i8))
        .name("smax")
        .build()?;
    let smax: IntValue<'_, i8, _> = b
        .resolve(smax_call)?
        .return_value()
        .expect("smax returns value")
        .try_into()?;

    let bswap_call = b
        .call_builder(m.resolve(bswap_fn)?)
        .arg(i16_ty.const_int(0x1234_u16))
        .name("swap")
        .build()?;
    let bswap: IntValue<'_, i16, _> = b
        .resolve(bswap_call)?
        .return_value()
        .expect("bswap returns value")
        .try_into()?;

    let fshl_call = b
        .call_builder(m.resolve(fshl_fn)?)
        .arg(i8_ty.const_int(0x12_u8))
        .arg(i8_ty.const_int(0x34_u8))
        .arg(i8_ty.const_int(4_u8))
        .name("fshl")
        .build()?;
    let fshl: IntValue<'_, i8, _> = b
        .resolve(fshl_call)?
        .return_value()
        .expect("fshl returns value")
        .try_into()?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert_eq!(known(abs.as_erased(), &query)?.to_string(), "00000101");
    assert_eq!(
        known(bitreverse.as_erased(), &query)?.to_string(),
        "00001000"
    );
    assert_eq!(known(ctlz.as_erased(), &query)?.to_string(), "000000??");
    assert_eq!(known(ctpop.as_erased(), &query)?.to_string(), "00000???");
    assert_eq!(known(uadd_sat.as_erased(), &query)?.to_string(), "11111111");
    assert_eq!(known(smax.as_erased(), &query)?.to_string(), "00000111");
    assert_eq!(
        known(bswap.as_erased(), &query)?.to_string(),
        "0011010000010010"
    );
    assert_eq!(known(fshl.as_erased(), &query)?.to_string(), "00100011");
    Ok(())
}

/// Defensive regression for `llvm/lib/IR/Intrinsics.cpp::getIntrinsicInfoTableEntries`
/// intrinsic semantics require a generated intrinsic callee; ordinary lookalike
/// functions stay conservative.
#[test]
fn intrinsic_known_bits_ignore_mismatched_declarations() -> Result<(), IrError> {
    let mut module = module_new!("vt-intrinsic-mismatch")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i1_ty = m.bool_type();
    let i16_ty = m.i16_type();
    let void_ty = m.void_type();
    let caller_ty = m.function_type_no_parameters(void_ty)?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;

    let malformed_ty = m.function_type(i16_ty, [i16_ty.as_type(), i1_ty.as_type()])?;
    let malformed =
        key.globals()
            .add_function_dyn("not.llvm.abs.i8", malformed_ty, Linkage::External)?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let call_call = b
        .call_builder(m.resolve(malformed)?)
        .arg(i16_ty.const_int(-5_i16))
        .arg(i1_ty.const_int(true))
        .name("abs")
        .build()?;
    let call: IntValue<'_, i16, _> = b
        .resolve(call_call)?
        .return_value()
        .expect("lookalike returns value")
        .try_into()?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert_eq!(
        known(call.as_erased(), &query)?.to_string(),
        "????????????????"
    );
    Ok(())
}

/// Port of `llvm/include/llvm/Analysis/ValueTracking.h::computeKnownBits`
/// overloads carrying `DemandedElts`, `CxtI`, and `UseInstrInfo`, plus
/// `llvm/include/llvm/Analysis/SimplifyQuery.h::InstrInfoQuery`.
#[test]
fn query_carries_context_demanded_elements_and_instr_info_policy() -> Result<(), IrError> {
    let mut module = module_new!("vt-query-shape")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i8_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let load = b.int_load::<i8, _, _>(p, "load")?;
    let load_inst = InstructionView::try_from(b.resolve(load)?.as_erased())?;
    let demanded = ApInt::from_words(1, &[1]);
    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl)
        .with_context_instruction(&load_inst)
        .with_demanded_elements(&demanded)
        .without_instruction_info();

    // The query keeps its context at `ReadOnly`; compare at that capability.
    assert_eq!(
        query.context_instruction(),
        Some(load_inst.to_erased().read_only())
    );
    assert_eq!(query.demanded_elements(), Some(&demanded));
    assert!(!query.uses_instruction_info());
    assert!(query.with_instruction_info().uses_instruction_info());
    Ok(())
}

/// `llvmkit-specific subset` of `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBits`:
/// the new-PM function analysis caches a reusable query result for one function.
#[test]
fn function_analysis_caches_known_bits_queries() -> Result<(), IrError> {
    let mut module = module_new!("vt-analysis")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let fn_ty = m.function_type_no_parameters(i8_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let value = b.int_and::<i8, _, _, _>(
        i8_ty.const_int(0b1111_0000_u8),
        i8_ty.const_int(0b1010_1010_u8),
        "known",
    )?;
    let value = b.resolve(value)?.as_erased();

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(KnownBitsAnalysis);

    let result = fam.result::<KnownBitsAnalysis, _>(key.analysis_read(), f)?;
    assert_eq!(result.compute_known_bits(value)?.to_string(), "10100000");
    assert!(result.is_known_non_zero(value)?);
    assert!(
        fam.cached_result::<KnownBitsAnalysis, _>(key.analysis_read(), f)
            .is_some()
    );
    Ok(())
}

/// `llvmkit-specific subset` of LLVM new-PM invalidation dependency handling:
/// a cached KnownBits result that captures a DominatorTree is invalidated when
/// the dominator tree is not preserved, even if KnownBits itself is preserved.
#[test]
fn known_bits_analysis_invalidates_with_dominator_tree_dependency() -> Result<(), IrError> {
    let mut module = module_new!("vt-analysis-invalidate")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let fn_ty = m.function_type_no_parameters(i8_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let value = b.int_and::<i8, _, _, _>(
        i8_ty.const_int(0b1111_0000_u8),
        i8_ty.const_int(0b1010_1010_u8),
        "known",
    )?;
    b.ret(value)?;

    let mut fam = FunctionAnalysisManager::new();
    fam.register_pass(DominatorTreeAnalysis);
    fam.register_pass(KnownBitsAnalysis);

    let _ = fam.result::<DominatorTreeAnalysis, _>(key.analysis_read(), f)?;
    {
        let result = fam.result::<KnownBitsAnalysis, _>(key.analysis_read(), f)?;
        let query: ValueTrackingQuery<'_, '_, DynBrand> = result.query();
        assert!(query.dominator_tree().is_some());
    }

    let mut preserves_known_bits_and_cfg = PreservedAnalyses::none();
    preserves_known_bits_and_cfg.preserve::<KnownBitsAnalysis>();
    preserves_known_bits_and_cfg.preserve_set::<CfgAnalyses>();
    fam.invalidate(m.resolve(f)?, &preserves_known_bits_and_cfg)?;
    assert!(
        fam.cached_result::<KnownBitsAnalysis, _>(key.analysis_read(), f)
            .is_some()
    );

    let mut preserves_known_bits_only = PreservedAnalyses::none();
    preserves_known_bits_only.preserve::<KnownBitsAnalysis>();
    fam.invalidate(m.resolve(f)?, &preserves_known_bits_only)?;
    assert!(
        fam.cached_result::<KnownBitsAnalysis, _>(key.analysis_read(), f)
            .is_none()
    );
    Ok(())
}

/// Regression for `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBits` poison
/// handling through shifts: an invalid shift amount makes a frozen result unknown.
#[test]
fn shift_with_possible_invalid_amount_is_unknown_after_freeze() -> Result<(), IrError> {
    let mut module = module_new!("vt-shift-poison")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i4_ty = m.int_type_n::<4>();
    let fn_ty = m.function_type(i4_ty, [i4_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x: IntValue<'_, Width<4>, _> = m.resolve(f)?.param(0)?.try_into()?;
    let one = i4_ty.const_ap_int(&ApInt::from_words(4, &[1]))?;
    let eight = i4_ty.const_ap_int(&ApInt::from_words(4, &[8]))?;
    let shift = b.int_and::<Width<4>, _, _, _>(x, eight, "shift")?;
    let shl = b.int_shl::<Width<4>, _, _, _>(one, shift, "shl")?;
    let frozen = b.freeze(shl, "fr")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert!(known(b.resolve(frozen)?.to_erased(), &query)?.is_unknown());
    Ok(())
}

/// Regression for target-specific pointer representation casts: address-space
/// casts must not preserve source pointer known bits without representation proof.
#[test]
fn addrspacecast_drops_source_pointer_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-addrspacecast")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr1_ty = m.ptr_type_in::<1>();
    let fn_ty = m.function_type_no_parameters(ptr1_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let slot = b.alloca_with_align(i32_ty, Align::new(16)?, "slot")?;
    let cast = b.addrspace_cast(slot, ptr1_ty, "cast")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert!(known(b.resolve(cast)?.as_erased(), &query)?.is_unknown());
    Ok(())
}

/// Regression for `llvm/lib/Analysis/ValueTracking.cpp::isGuaranteedNotToBePoison`:
/// `exact` shifts can be poison even when the shift amount is in range.
///
/// The second half pins that the query's instruction-info setting does not
/// reach this gate: `isGuaranteedNotToBeUndefOrPoison` calls
/// `::canCreateUndefOrPoison(Opr, Kind, /*ConsiderFlagsAndMetadata=*/true)`
/// with the flag written in, so `exact` is poison-generating whatever the
/// caller asked for, and the frozen result is unknown either way. This used to
/// assert `0000` for the no-instruction-info query, which only held because of
/// the deleted shift refinement — see
/// `a_non_constant_shift_amount_is_not_proven_poison_free`.
#[test]
fn freeze_of_exact_shift_that_can_poison_is_unknown() -> Result<(), IrError> {
    let mut module = module_new!("vt-freeze-exact-shift")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i4_ty = m.int_type_n::<4>();
    let fn_ty = m.function_type_no_parameters(i4_ty)?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let one = i4_ty.const_ap_int(&ApInt::from_words(4, &[1]))?;
    let lshr =
        b.int_lshr_with_flags::<Width<4>, _, _, _>(one, one, LshrFlags::new().exact(), "lshr")?;
    let frozen = b.freeze(lshr, "fr")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    assert!(known(b.resolve(frozen)?.to_erased(), &query)?.is_unknown());
    let query_without_instr_info = ValueTrackingQuery::new(&dl).without_instruction_info();
    assert!(
        known(b.resolve(frozen)?.to_erased(), &query_without_instr_info)?.is_unknown(),
        "`ConsiderFlagsAndMetadata` is written into the call, not taken from the query"
    );
    Ok(())
}

/// Port of `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromOperator`
/// `getelementptr` offset accumulation and vector
/// `extractelement` / `insertelement` / `shufflevector` demanded-element arms.
#[test]
fn gep_and_vector_lane_operations_compute_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-gep-vector")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let vec_ty = VectorType::of(i8_ty, lanes::<2>());
    let void_ty = m.void_type();
    let fn_ty = m.function_type_no_parameters(void_ty.as_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let rhs = vec_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i8, _>, _>(
        key.constants(),
        [i8_ty.const_int(0x55_u8), i8_ty.const_int(0xaa_u8)],
    )?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let slot = b.alloca_with_align(i32_ty, Align::new(16)?, "slot")?;
    let ptr = b.ptr_add(slot, i8_ty.const_int(8_u8), "ptr")?;

    let poison_vec = vec_ty.as_type().poison();
    let lane0 = b.insert_element(
        poison_vec,
        i8_ty.const_int(0xf0_u8),
        i8_ty.const_int(0_u8),
        "lane0",
    )?;
    let lane01 = b.insert_element(
        lane0,
        i8_ty.const_int(0x0f_u8),
        i8_ty.const_int(1_u8),
        "lane1",
    )?;
    let extract = b.extract_element(lane01, i8_ty.const_int(1_u8), "extract")?;

    let shuffle = b.shuffle_vector(lane01, rhs, &[ShuffleMaskElem::Lane(1)], "shuffle")?;
    let shuffle_extract = b.extract_element(shuffle, i8_ty.const_int(0_u8), "shuf.ext")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    let ptr_bits = known(b.resolve(ptr)?.as_erased(), &query)?;
    assert!(ptr_bits.is_known_zero(0), "{ptr_bits}");
    assert!(ptr_bits.is_known_zero(1), "{ptr_bits}");
    assert!(ptr_bits.is_known_zero(2), "{ptr_bits}");
    assert!(ptr_bits.is_known_one(3), "{ptr_bits}");
    assert_eq!(known(b.resolve(extract)?, &query)?.to_string(), "00001111");
    assert_eq!(
        known(b.resolve(shuffle_extract)?, &query)?.to_string(),
        "00001111"
    );
    Ok(())
}

/// Mirrors `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromOperator`
/// `getelementptr` handling and `DataLayout::getIndexType(Type*)`: a pointer
/// vector result uses its element pointer address space when selecting the GEP
/// index width.
#[test]
fn vector_gep_known_bits_use_element_pointer_address_space_index_width() -> Result<(), IrError> {
    let mut owner = module_new!("vt-vector-gep-as")?;
    let mut key = owner.layout_token();
    let m = key.module();
    key.set_data_layout(DataLayout::parse("p1:64:64:64:32")?)?;
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let ptr1_ty = m.ptr_type_in::<1>();
    let ptr_vec_ty = VectorType::of(ptr1_ty, lanes::<2>());
    let i32_vec_ty = VectorType::of(i32_ty, lanes::<2>());
    let base = ptr_vec_ty.const_vector(key.constants(), [ptr1_ty.const_null(); 2])?;
    let minus_one = i32_ty.const_int(-1_i32);
    let index = i32_vec_ty.const_vector::<llvmkit_ir::ConstantIntValue<'_, i32, _>, _>(
        key.constants(),
        [minus_one, minus_one],
    )?;
    let gep = key.constants().constant_expr_with_options(
        ptr_vec_ty.as_type(),
        ConstantExprOpcode::GetElementPtr,
        [base.as_erased(), index.as_erased()],
        [],
        [],
        ConstantExprOptions::new().source_ty(i8_ty.as_type()),
    )?;
    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);

    assert_eq!(
        known(gep.as_erased(), &query)?.to_string(),
        "0000000000000000000000000000000011111111111111111111111111111111"
    );
    Ok(())
}

/// Mirrors `llvm/lib/Analysis/ValueTracking.cpp::computeKnownBitsFromOperator`
/// `getelementptr` handling: an array index over an unsized indexed type
/// resets the known bits (`if (!IndexedTy->isSized()) { Known.resetAll();
/// break; }`), even when `getTypeAllocSize` would answer that type, as it
/// answers `{ [0 x <vscale x 4 x i32>], i32, i32 }`, an unsized struct with a
/// layout and a fixed stride, and `{ <vscale x 4 x i32>, <vscale x 8 x i16> }`,
/// one with a scalable stride. From a null base and a constant index, every
/// bit of the first result would otherwise be known, and the low bits of the
/// second (the scaling factor's trailing zeros). llvmkit-specific
/// regression: `d67e070c` dropped the `isSized` guard as redundant with the
/// stride's, which no longer was. No upstream fixture spells the first type
/// (`rg '\[0 x <vscale' llvm/test` in the vendored 22.1.4 tree is empty).
/// Positive control: the same GEP over `i32` knows every bit.
#[test]
fn gep_known_bits_reset_on_an_unsized_indexed_type() -> Result<(), IrError> {
    let mut module = module_new!("vt-gep-unsized")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let empty_scalable = m
        .array_type(VectorType::scalable_of(i32_ty, lanes::<4>()), 0)?
        .as_type();
    let unsized_with_layout = m
        .struct_type([empty_scalable, i32_ty.as_type(), i32_ty.as_type()])?
        .as_type();
    assert!(!unsized_with_layout.is_sized());
    // A constant GEP refuses an unsized source, as upstream's parser does; an
    // instruction is judged by the verifier, so an unverified module holds
    // one, and the analysis can be asked about it, as upstream's can.
    let fn_ty = m.function_type_no_parameters(m.void_type().as_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let base = ptr_ty.const_null().as_erased();
    let one = i64_ty.const_int(1_i64).as_erased();
    let over_unsized = b.gep_erased(
        unsized_with_layout,
        base,
        [one],
        GepNoWrapFlags::empty(),
        "over.unsized",
    )?;
    let two_scalable = m
        .struct_type([
            VectorType::scalable_of(i32_ty, lanes::<4>()).as_type(),
            VectorType::scalable_of(m.i16_type(), lanes::<8>()).as_type(),
        ])?
        .as_type();
    assert!(!two_scalable.is_sized());
    // The test means something only while `getTypeAllocSize` answers both
    // structs, so the guard, not a refusal of the size, is what resets.
    {
        let dl = m.data_layout();
        assert_eq!(
            dl.try_type_alloc_size(unsized_with_layout),
            Some(llvmkit_ir::ByteSize::fixed(16))
        );
        assert_eq!(
            dl.try_type_alloc_size(two_scalable),
            Some(llvmkit_ir::ByteSize::scalable(32))
        );
    }
    let over_scalable = b.gep_erased(
        two_scalable,
        base,
        [one],
        GepNoWrapFlags::empty(),
        "over.scalable",
    )?;
    let over_i32 = b.gep_erased(i32_ty, base, [one], GepNoWrapFlags::empty(), "over.i32")?;
    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    for gep in [over_scalable, over_unsized] {
        assert_eq!(known(b.resolve(gep)?, &query)?.to_string(), "?".repeat(64));
    }
    assert_eq!(
        known(b.resolve(over_i32)?, &query)?.to_string(),
        format!("{:064b}", 4)
    );
    Ok(())
}

/// Mirrors `llvm/lib/IR/Operator.cpp::GEPOperator::accumulateConstantOffset`,
/// reached through `GetPointerBaseWithConstantOffset`: a nonzero constant
/// index over a scalable indexed type returns `false` ("if the type is
/// scalable and the constant is not zero ... bailout") before any stride is
/// asked, so the walk stops at the GEP. `{ [0 x <vscale x 4 x i32>], i32,
/// i32 }` holds a scalable type, so a GEP over it at index 1 is not peeled,
/// though its `getTypeAllocSize` would answer a fixed 16 bytes. llvmkit's
/// port has the bailout and, besides it, a stride that refuses an unsized
/// element; either alone gives upstream's answer, and the test pins that
/// answer, so it fails only if both go (a stride taking `getTypeAllocSize`
/// as upstream's does, without the bailout, peels to `%p` plus 16).
/// Derived from the routine; no vendored fixture spells the type
/// (`rg '\[0 x <vscale' llvm/test` in the vendored 22.1.4 tree is empty).
/// Positive control: the same GEP over `i32` peels to `%p` plus 4.
#[test]
fn a_gep_over_an_unsized_struct_with_a_layout_accumulates_no_offset() -> Result<(), IrError> {
    let mut module = module_new!("vt-gep-offset-unsized")?;
    let mut key = module.layout_token();
    let m = key.module();
    let dl = DataLayout::parse("e-p:64:64:64")?;
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let empty_scalable = m
        .array_type(VectorType::scalable_of(i32_ty, lanes::<4>()), 0)?
        .as_type();
    let unsized_with_layout = m
        .struct_type([empty_scalable, i32_ty.as_type(), i32_ty.as_type()])?
        .as_type();
    assert!(unsized_with_layout.is_scalable());
    assert_eq!(
        dl.try_type_alloc_size(unsized_with_layout),
        Some(llvmkit_ir::ByteSize::fixed(16))
    );
    let fn_ty = m.function_type(m.void_type().as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let p = m.resolve(f)?.param(0)?;
    let one = i64_ty.const_int(1_i64).as_erased();
    let over_unsized = b.gep_erased(
        unsized_with_layout,
        p,
        [one],
        GepNoWrapFlags::empty(),
        "over.unsized",
    )?;
    let over_i32 = b.gep_erased(i32_ty, p, [one], GepNoWrapFlags::empty(), "over.i32")?;
    let (base, offset) = pointer_base_with_constant_offset(b.resolve(over_unsized)?, &dl, true);
    assert_eq!((base, offset), (b.resolve(over_unsized)?, 0));
    let (base, offset) = pointer_base_with_constant_offset(b.resolve(over_i32)?, &dl, true);
    assert_eq!((base, offset), (p.as_erased(), 4));
    Ok(())
}

/// A shift by a non-constant amount is never proven poison-free, however well
/// known bits bound the amount.
///
/// **Anchored on the routine.** `shiftAmountKnownInRange`
/// (`llvm/lib/Analysis/ValueTracking.cpp`) opens `auto *C =
/// dyn_cast<Constant>(ShiftAmount); if (!C) return false;` — it is purely
/// syntactic. `canCreateUndefOrPoison`'s `case Instruction::Shl:` is therefore
/// true for `%amount` below, which makes
/// `isGuaranteedNotToBeUndefOrPoison` skip the `all_of(Opr->operands(),
/// OpCheck)` walk, and no later arm looks at a shift, so it falls to its final
/// `return false`.
///
/// llvmkit had an extra arm with no upstream counterpart: known bits prove
/// `%amount <= 3 < 4`, both operands are well defined, so the shift was
/// reported not poison — `true` where upstream says `false`. That was
/// recorded twice in the ledger, and both entries went with the arm (D11: an
/// analysis fact is ported, not invented).
#[test]
fn a_non_constant_shift_amount_is_not_proven_poison_free() -> Result<(), IrError> {
    let mut module = module_new!("vt-shift-amount-poison")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i4_ty = m.int_type_n::<4>();
    let fn_ty = m.function_type(i4_ty, [i4_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let x: IntValue<'_, Width<4>, _> = m.resolve(f)?.param(0)?.try_into()?;
    let one = i4_ty.const_ap_int(&ApInt::from_words(4, &[1]))?;
    let three = i4_ty.const_ap_int(&ApInt::from_words(4, &[3]))?;
    // `%fx = freeze i4 %x` so the operands are themselves well defined — a bare
    // argument without `noundef` is not, and the deleted arm bailed before it
    // ever consulted known bits.
    let fx_id = b.freeze(x, "fx")?;
    let fx: IntValue<'_, Width<4>, _> = b.resolve(fx_id)?.to_erased().try_into()?;
    // `%amount = and i4 %fx, 3` — at most 3, so always in range for an i4 shift.
    let amount = b.int_and::<Width<4>, _, _, _>(fx, three, "amount")?;
    let shl = b.int_shl::<Width<4>, _, _, _>(one, amount, "shl")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    // Known bits really do bound the amount — the premise the deleted arm used.
    assert_eq!(
        known(b.resolve(amount)?.as_erased(), &query)?.to_string(),
        "00??"
    );
    // And upstream still answers `false`, because the amount is not a literal.
    assert!(!is_known_not_poison(b.resolve(shl)?.as_erased(), &query)?);
    Ok(())
}

/// Ports the first statement of the file-static
/// `getShuffleDemandedElts(const ShuffleVectorInst *, const APInt &, APInt &,
/// APInt &)` in `llvm/lib/Analysis/ValueTracking.cpp`:
///
/// ```text
/// if (isa<ScalableVectorType>(Shuf->getType())) {
///   assert(DemandedElts == APInt(1, 1));
///   DemandedLHS = DemandedRHS = DemandedElts;
///   return true;
/// }
/// ```
///
/// A scalable shuffle **succeeds**, with both sources demanded, so
/// `computeKnownBits` recurses into the operands and intersects them.
/// llvmkit's `shuffle_source_demands` answered `None` for a scalable operand
/// and the caller returned `KnownBits::unknown` without recursing —
/// conservative-safe, strictly less precise. The branch was written when no
/// scalable `shufflevector` could be constructed; porting
/// `ShuffleVectorInst::isValidOperands` made it reachable.
///
/// **No upstream counterpart to mirror.** `rg --no-ignore -a -n
/// "shufflevector.*vscale" unittests/` over the vendored tree at the
/// `llvmorg-22.1.4` tag returns one hit, in
/// `ValueTrackingTest.cpp::TEST(ValueTracking, canCreatePoisonOrUndef)` — a
/// different query. The IR shape here is the one
/// `test/Bitcode/vscale-round-trip.ll::@non_const_shufflevector` writes.
///
/// The two splats keep `getSplatValue`'s fast path from short-circuiting the
/// outer shuffle: its shuffle arm requires operand 0 to match
/// `m_InsertElt(m_Value(), m_Value(Splat), m_ZeroInt())`, and operand 0 here
/// is itself a `shufflevector`.
#[test]
fn a_scalable_shuffle_propagates_its_sources_known_bits() -> Result<(), IrError> {
    let mut module = module_new!("vt-scalable-shuffle")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i64_ty = m.i64_type();
    let vec_ty = VectorType::scalable_of(i8_ty, lanes::<2>());
    let void_ty = m.void_type();
    let fn_ty = m.function_type_no_parameters(void_ty.as_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;

    let zero_mask = [ShuffleMaskElem::Lane(0), ShuffleMaskElem::Lane(0)];
    let splat = |scalar: u8, tag: &str| -> Result<_, IrError> {
        let inserted = b.insert_element(
            vec_ty.as_type().poison(),
            i8_ty.const_int(scalar),
            i64_ty.const_int(0_u32),
            format!("{tag}.splatinsert"),
        )?;
        b.shuffle_vector(
            inserted,
            vec_ty.as_type().poison(),
            &zero_mask,
            format!("{tag}.splat"),
        )
    };
    let lhs = splat(0x0f, "lhs")?;
    let rhs = splat(0x07, "rhs")?;
    let shuffle = b.shuffle_vector(lhs, rhs, &zero_mask, "shuffle")?;

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);
    // `0x0f` is `00001111` and `0x07` is `00000111`; `KnownBits::intersect`
    // keeps a bit only where both agree, so the top four zeros and the bottom
    // three ones survive and bit 3 does not. Before the scalable arm was
    // ported this was `????????` — the caller never recursed.
    assert_eq!(known(b.resolve(shuffle)?, &query)?.to_string(), "0000?111");
    Ok(())
}

/// llvmkit-specific (**no upstream test counterpart**, by construction):
/// upstream guards this with `assert((Ty->isIntOrIntVectorTy(BitWidth) ||
/// Ty->isPtrOrPtrVectorTy()) && "Not integer or pointer type!")` at the head of
/// `computeKnownBits` (`ValueTracking.cpp`), and an assert carries no fixture —
/// it compiles out of a release build, so upstream has nothing to port here.
/// llvmkit takes no runtime panics in production paths, so the assert is
/// spelled as an `IrError`, and this pins that it is raised at all.
///
/// Before the guard existed this was a wrong *answer*, not a missing check:
/// `value_bit_width` returns `None` for a float, the call sites collapsed it
/// with `.unwrap_or(0)`, and `ApInt::is_all_ones` opens with `bit_width == 0 ||`
/// — which made `KnownBits::is_zero` vacuously true. `is_known_zero` reported
/// `Ok(true)` for `float 3.5`.
#[test]
fn a_float_operand_is_refused_rather_than_reported_known_zero() -> Result<(), IrError> {
    let m = module_new!("vt-float-guard")?;
    let f32_ty = m.f32_type();
    let three_five = f32_ty.const_float(3.5_f32);

    let dl = m.data_layout();
    let query = ValueTrackingQuery::new(&dl);

    assert!(
        matches!(
            is_known_zero(three_five.as_erased(), &query),
            Err(IrError::NotIntOrPointerType {
                kind: TypeKindLabel::Float
            })
        ),
        "a float must be refused, not answered; got {:?}",
        is_known_zero(three_five.as_erased(), &query)
    );

    // The same guard must cover the whole family, not just the one entry point
    // the defect was found through.
    assert!(matches!(
        compute_known_bits(three_five.as_erased(), &query),
        Err(IrError::NotIntOrPointerType { .. })
    ));
    assert!(matches!(
        is_known_one(three_five.as_erased(), 0, &query),
        Err(IrError::NotIntOrPointerType { .. })
    ));
    assert!(matches!(
        is_known_non_zero(three_five.as_erased(), &query),
        Err(IrError::NotIntOrPointerType { .. })
    ));
    assert!(matches!(
        known_bits_from_operator(three_five.as_erased(), &query),
        Err(IrError::NotIntOrPointerType { .. })
    ));

    // An integer still answers, so the guard is not simply refusing everything.
    let i8_ty = m.i8_type();
    let zero = i8_ty.const_int(0_i8);
    assert!(is_known_zero(zero.as_erased(), &query)?);
    Ok(())
}
