//! Positive verifier coverage. Every opcode the IrBuilder ships
//! should produce IR that passes `Module::verify_borrowed`. Lock that
//! in here so any future regression in the verifier or in the
//! builder's emitted shapes shows up as a test failure rather than
//! silent acceptance of malformed IR.
//!
//! Source: each test mirrors a construction pattern already in use
//! elsewhere in `tests/`. The corpus is sized to cover every opcode
//! at least once; specific edge cases live in their dedicated
//! per-opcode test files.
//!
//! ## Upstream provenance
//!
//! Per-test citations below. Most cases reference
//! `unittests/IR/VerifierTest.cpp` (positive coverage of the rule under
//! test) plus a `test/Verifier/*.ll` fixture when one targets the same
//! shape. llvmkit-specific tests (typestate brand, Rust enum API) are
//! marked accordingly.

use llvmkit_ir::{
    AddFlags, Align, ArrayType, AshrFlags, AttrIndex, AttrKind, Attribute, AttributeStorage, Dyn,
    DynBrand, FloatPredicate, FloatValue, FloatValueId, GepNoWrapFlags, IntPredicate, IntValue,
    IntValueId, IntrinsicId, IrBuilder, IrError, Linkage, LshrFlags, MemoryEffects, MulFlags,
    PointerValue, PointerValueId, SdivFlags, ShlFlags, SubFlags, UdivFlags, VectorType,
    VerifierRule, lanes, module_new,
};

fn abs_function_attrs_without_immarg() -> AttributeStorage {
    let mut attrs = AttributeStorage::new();
    for kind in [
        AttrKind::NoUnwind,
        AttrKind::NoCallback,
        AttrKind::NoSync,
        AttrKind::NoFree,
        AttrKind::WillReturn,
        AttrKind::Speculatable,
    ] {
        attrs.add(
            AttrIndex::Function,
            Attribute::<DynBrand>::enum_attr(kind).expect("generated enum attribute"),
        );
    }
    attrs.add(
        AttrIndex::Function,
        Attribute::<DynBrand>::memory(MemoryEffects::none()),
    );
    attrs
}

fn assert_intrinsic_modifier_error(err: IrError) {
    match err {
        IrError::InvalidOperation { message } => {
            assert_eq!(message, "intrinsic declaration modifier");
        }
        other => panic!("unexpected verifier error: {other:?}"),
    }
}

/// Empty module is trivially well-formed.
/// Closest upstream coverage: `unittests/IR/VerifierTest.cpp` -- the
/// `verifyModule` calls in TESTs like `Branch_i1` exercise the empty/positive
/// path. llvmkit-specific: empty-module is the trivial base case.
#[test]
fn verify_empty_module() -> Result<(), IrError> {
    let m = module_new!("empty")?;
    m.verify_borrowed()?;
    Ok(())
}

/// Mirrors `llvm/include/llvm/IR/Intrinsics.td` definitions for `int_assume`,
/// integer bit operations, min/max, saturation arithmetic, `int_vector_reduce_add`,
/// `int_ptrmask`, and `int_vscale`: canonical overloaded declarations verify.
#[test]
fn verify_represented_intrinsic_declarations() -> Result<(), IrError> {
    let mut m_owner = module_new!("intrinsics")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    for name in [
        "llvm.acos.f32",
        "llvm.assume",
        "llvm.abs.i32",
        "llvm.bswap.i32",
        "llvm.bitreverse.i32",
        "llvm.ctlz.i32",
        "llvm.cttz.i32",
        "llvm.ctpop.i32",
        "llvm.fshl.i32",
        "llvm.fshr.i32",
        "llvm.umax.i32",
        "llvm.umin.i32",
        "llvm.smax.i32",
        "llvm.smin.i32",
        "llvm.uadd.sat.i32",
        "llvm.usub.sat.i32",
        "llvm.sadd.sat.i32",
        "llvm.ssub.sat.i32",
        "llvm.ctpop.v4i32",
        "llvm.uadd.sat.v4i32",
        "llvm.vector.reduce.add.v4i32",
        "llvm.ptrmask.p0.i64",
        "llvm.vscale.i32",
    ] {
        m_layout
            .globals()
            .get_or_insert_intrinsic_declaration_by_name(name)?;
    }

    m.verify_borrowed()?;
    Ok(())
}

/// Mirrors `llvm/lib/IR/Verifier.cpp::visitIntrinsicCall`: every generated
/// fixed-signature intrinsic declaration materializes through the canonical
/// descriptor path and passes module verification.
#[test]
fn verify_all_fixed_signature_intrinsic_declarations() -> Result<(), IrError> {
    let mut m_owner = module_new!("all-fixed-intrinsics")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    for id in IntrinsicId::all().filter(|id| !id.is_overloaded()) {
        m_layout
            .globals()
            .get_or_insert_intrinsic_declaration_by_id(id, [])
            .unwrap_or_else(|err| {
                panic!(
                    "{}#{} declaration failed verifier setup: {err}",
                    id.enum_name(),
                    id.raw()
                )
            });
    }

    m.verify_borrowed()?;
    Ok(())
}

/// Pins llvmkit's own rule that a generated intrinsic declaration retains its
/// TableGen-emitted function attributes such as `nounwind`, `willreturn`,
/// and `speculatable`. No upstream counterpart:
/// `llvm/lib/IR/Verifier.cpp::visitFunction` never consults
/// `Intrinsic::getAttributes`, so upstream accepts this module
/// (`docs/divergences.md`, the intrinsic declaration attributes entry).
#[test]
fn intrinsic_declaration_missing_generated_function_attrs_is_rejected() -> Result<(), IrError> {
    let mut m_owner = module_new!("intrinsic-missing-function-attrs")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let abs = m_layout
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.abs.i32")?;
    let mut attrs = AttributeStorage::new();
    attrs.add(
        AttrIndex::Param(1),
        Attribute::<DynBrand>::enum_attr(AttrKind::ImmArg).expect("generated immarg attribute"),
    );
    m_layout
        .globals()
        .edit_function(abs)?
        .set_attributes(attrs)?;

    let err = m
        .verify_borrowed()
        .expect_err("missing generated function attrs rejected");
    assert_intrinsic_modifier_error(err);
    Ok(())
}

/// Pins llvmkit's own rule that a generated intrinsic declaration retains its
/// indexed argument attributes from Intrinsics.td; `llvm.abs.*` marks its
/// `is_int_min_poison` argument as `immarg`. No upstream counterpart:
/// `llvm/lib/IR/Verifier.cpp::visitFunction` never consults
/// `Intrinsic::getAttributes` (`docs/divergences.md`, the intrinsic
/// declaration attributes entry).
#[test]
fn intrinsic_declaration_missing_generated_argument_attr_is_rejected() -> Result<(), IrError> {
    let mut m_owner = module_new!("intrinsic-missing-argument-attrs")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let abs = m_layout
        .globals()
        .get_or_insert_intrinsic_declaration_by_id(IntrinsicId::ABS, [m.i32_type().as_type()])?;
    m_layout
        .globals()
        .edit_function(abs)?
        .set_attributes(abs_function_attrs_without_immarg())?;

    let err = m
        .verify_borrowed()
        .expect_err("missing generated argument attr rejected");
    assert_intrinsic_modifier_error(err);
    Ok(())
}

/// A declared intrinsic's arguments are unnamed, even where TableGen gives
/// them an `ArgName`. `getOrInsertIntrinsicDeclarationImpl`
/// (`llvm/lib/IR/Intrinsics.cpp`) names no argument, and `Function`'s
/// arguments are built unnamed (`Function::BuildLazyArguments` passes `""`);
/// `ArgName` (`llvm/include/llvm/IR/Intrinsics.td`) is pretty-printer data,
/// read at a call site (`asm_writer_prints_generated_intrinsic_immediate_argument_comments`
/// in `intrinsics_generated.rs`). llvmkit-specific: no upstream unit test asks
/// a declaration's argument names; derived from those routines. Positive
/// control: `llvm.nvvm.tcgen05.mma.tensor` is one of the intrinsics whose
/// arguments 5–7 carry `ArgName`s (`kind`, `cta_group`, `collector`), which
/// llvmkit used to apply.
#[test]
fn intrinsic_declaration_by_name_leaves_its_arguments_unnamed() -> Result<(), IrError> {
    let mut m_owner = module_new!("intrinsic-arg-names")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let intrinsic = m_layout
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.nvvm.tcgen05.mma.tensor")?;

    let id = m.resolve(intrinsic)?.intrinsic_id().expect("an intrinsic");
    assert!(
        id.has_pretty_printed_args(),
        "the positive control lost its pretty-printer data"
    );
    for index in 5..=7 {
        assert_eq!(m.resolve(intrinsic)?.param(index)?.name(), None);
    }

    m.verify_borrowed()?;
    Ok(())
}

/// Mirrors `Verifier::visitFunction`'s address-taken guard: an
/// `llvm.`-prefixed function may only be named as the direct callee operand of
/// a call, and any other use — here a call argument, and a global's
/// initializer, the shape of `test/Verifier/intrinsic-addr-taken.ll`'s
/// `@g1 = global ptr @llvm.umax.i32` — is `Invalid user of intrinsic
/// instruction!`.
///
/// The assertion used to read `intrinsic can only be used as callee`, which is
/// `LLParser::validateEndOfModule`'s wording for the *parser's* leftover
/// sweep, not the Verifier's — llvmkit had borrowed it for a rule upstream
/// words differently, so the test agreed with the code and neither agreed with
/// LLVM. The text below is `Verifier.cpp`'s own `Check` literal.
///
/// The call-argument form comes first, `call void @sink(ptr @llvm.bswap.i32)`:
/// the call is a user of the intrinsic and the use is not its callee. It
/// verified clean while an instruction operand's edge sat on the interned
/// `ptr @f` wrapper rather than on the function (`docs/divergences.md` D3), so
/// for a while this test pinned only the initializer form, which it keeps as
/// its second half.
#[test]
fn intrinsic_declaration_used_as_non_callee_operand_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("intrinsic-noncallee-call")?;
    let mut key = module.layout_token();
    let m = key.module();
    let intrinsic = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.bswap.i32")?;
    let void_ty = m.void_type();
    let sink_ty = m.function_type(void_ty.as_type(), [m.ptr_type_in::<0>().as_type()])?;
    let sink = key
        .globals()
        .add_function_dyn("sink", sink_ty, Linkage::External)?;
    let no_params: [llvmkit_ir::Type<'_, _>; 0] = [];
    let user_ty = m.function_type(void_ty.as_type(), no_params)?;
    let user = key
        .globals()
        .add_function_dyn("user", user_ty, Linkage::External)?;
    let entry = m.resolve(user)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let argument = m.resolve(intrinsic)?.as_global_constant_ptr().as_erased();
    b.call_dyn::<Dyn, _, _, _, _>(m.resolve(sink)?, [argument], "")?;
    b.ret_void()?;

    let err = m
        .verify_borrowed()
        .expect_err("an intrinsic passed as a call argument is rejected");
    assert!(
        err.to_string()
            .contains("Invalid user of intrinsic instruction!"),
        "{err}"
    );

    let mut module = module_new!("intrinsic-noncallee-use")?;
    let mut key = module.layout_token();
    let m = key.module();
    let intrinsic = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.bswap.i32")?;
    key.globals()
        .add_global("g1", m.resolve(intrinsic)?.as_global_constant_ptr())?;

    let err = m
        .verify_borrowed()
        .expect_err("non-callee intrinsic operand rejected");
    assert!(
        err.to_string()
            .contains("Invalid user of intrinsic instruction!"),
        "{err}"
    );
    Ok(())
}

/// Mirrors `llvm/lib/IR/Verifier.cpp` intrinsic validation: public construction
/// rejects direct `llvm.*` declarations that must instead use the canonical
/// intrinsic declaration API.
#[test]
fn direct_represented_intrinsic_declaration_is_rejected() -> Result<(), IrError> {
    let mut m_owner = module_new!("intrinsic_mismatch")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let i32_ty = m.i32_type().as_type();
    let i64_ty = m.i64_type().as_type();
    let fn_ty = m.function_type(i64_ty, [i32_ty])?;
    let err = m_layout
        .globals()
        .add_function_dyn("llvm.bswap.i32", fn_ty, Linkage::External)
        .expect_err("direct intrinsic declaration is rejected");
    match err {
        IrError::ReservedIntrinsicName { name } => {
            assert_eq!(name, "llvm.bswap.i32");
        }
        other => panic!("unexpected verifier error: {other:?}"),
    }
    Ok(())
}

/// `define i32 @id(i32 %x) { ret i32 %x }` -- minimum valid function.
/// Closest upstream coverage: `unittests/IR/VerifierTest.cpp` (every TEST
/// constructs `define`d functions and runs `verifyModule`). Mirrors the
/// minimum-valid shape of `test/Verifier/2002-04-13-RetTypes.ll`.
#[test]
fn verify_identity_function() -> Result<(), IrError> {
    let mut module = module_new!("id")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("id", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    b.ret(x)?;
    m.verify_borrowed()?;
    Ok(())
}

/// Every integer arithmetic + logical opcode plus per-opcode flags.
/// Closest upstream coverage: `unittests/IR/VerifierTest.cpp` (general
/// `verifyModule` happy-path) plus `test/Assembler/flags.ll` for the
/// nuw/nsw/exact flag rendering on add/sub/mul/div/shift opcodes.
#[test]
fn verify_int_arithmetic_full() -> Result<(), IrError> {
    let mut module = module_new!("ia")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("k", fn_ty, Linkage::External)?;
    let bb = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let y: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let a = b.int_add_with_flags(x, y, AddFlags::new().nuw().nsw(), "a")?;
    let s = b.int_sub_with_flags(a, y, SubFlags::new().nsw(), "s")?;
    let mu = b.int_mul_with_flags(s, x, MulFlags::new().nuw(), "mu")?;
    let ud = b.int_udiv_with_flags(mu, 1_i32, UdivFlags::new().exact(), "ud")?;
    let sd = b.int_sdiv_with_flags(ud, 1_i32, SdivFlags::new(), "sd")?;
    let ur = b.int_urem(sd, 1_i32, "ur")?;
    let sr = b.int_srem(ur, 1_i32, "sr")?;
    let sl = b.int_shl_with_flags(sr, 1_i32, ShlFlags::new().nuw(), "sl")?;
    let lr = b.int_lshr_with_flags(sl, 1_i32, LshrFlags::new().exact(), "lr")?;
    let ar = b.int_ashr_with_flags(lr, 1_i32, AshrFlags::new(), "ar")?;
    let aa = b.int_and(ar, x, "aa")?;
    let oo = b.int_or(aa, x, "oo")?;
    let xx = b.int_xor(oo, x, "xx")?;
    b.ret(xx)?;
    m.verify_borrowed()?;
    Ok(())
}

/// Every floating-point arithmetic opcode + `fcmp`.
/// Closest upstream coverage: `unittests/IR/VerifierTest.cpp` (positive
/// `verifyModule` path) plus `test/Assembler/fast-math-flags.ll` for the FP
/// opcode shapes.
#[test]
fn verify_float_arithmetic_full() -> Result<(), IrError> {
    let mut module = module_new!("fa")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let fn_ty = m.function_type(f32_ty, [f32_ty.as_type(), f32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("k", fn_ty, Linkage::External)?;
    let bb = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let x: FloatValue<'_, f32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let y: FloatValue<'_, f32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let a = b.fp_add(x, y, "a")?;
    let s = b.fp_sub(a, y, "s")?;
    let mu = b.fp_mul(s, x, "mu")?;
    let d = b.fp_div(mu, x, "d")?;
    let r = b.fp_rem(d, x, "r")?;
    let _cmp = b.fp_cmp(FloatPredicate::Oeq, r, x, "cmp")?;
    b.ret(r)?;
    m.verify_borrowed()?;
    Ok(())
}

/// `trunc`/`zext`/`sext`/`fpext`/`fptrunc`/`fptosi`/`sitofp`/`ptrtoint`/
/// `inttoptr`/`addrspacecast`. (`bitcast` lives behind a future
/// builder method; `fptoui`/`uitofp` are exercised below.)
/// Mirrors `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// for the cast-shape coverage; verifier acceptance tracks
/// `unittests/IR/VerifierTest.cpp` (positive path).
#[test]
fn verify_casts_full() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let f32_ty = m.f32_type();
    let f64_ty = m.f64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(
        i64_ty,
        [
            i64_ty.as_type(),
            f32_ty.as_type(),
            ptr_ty.as_type(),
            m.i8_type().as_type(),
        ],
    )?;
    let f = key
        .globals()
        .add_function_dyn("c", fn_ty, Linkage::External)?;
    let bb = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let x: IntValue<'_, i64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let y: FloatValue<'_, f32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(2)?.try_into()?;
    let s: IntValue<'_, i8, _> = m.resolve(f)?.param(3)?.try_into()?;
    let t: IntValueId<i32, _> = b.trunc(x, i32_ty, "t")?;
    let e: IntValueId<i64, _> = b.sext(t, i64_ty, "e")?;
    let z: IntValueId<i64, _> = b.zext(s, i64_ty, "z")?;
    let xf: FloatValueId<f64, _> = b.fp_ext(y, f64_ty, "xf")?;
    let _xt: FloatValueId<f32, _> = b.fp_trunc(xf, f32_ty, "xt")?;
    let fi: IntValueId<i64, _> = b.fp_to_si(y, i64_ty, "fi")?;
    let _fu: IntValueId<i64, _> = b.fp_to_ui(y, i64_ty, "fu")?;
    let _is: FloatValueId<f32, _> = b.si_to_fp(x, f32_ty, "is")?;
    let _iu: FloatValueId<f32, _> = b.ui_to_fp(x, f32_ty, "iu")?;
    let pi: IntValueId<i64, _> = b.ptr_to_int(p, i64_ty, "pi")?;
    let _ip: PointerValueId<llvmkit_ir::Space<0>, _> = b.int_to_ptr(pi, ptr_ty, "ip")?;
    // `addrspacecast` (identity here -- both ptrs in addr space 0 --
    // is a no-op, but exercises the builder + verifier path).
    let _ac: PointerValueId<llvmkit_ir::Space<0>, _> = b.addrspace_cast(p, ptr_ty, "ac")?;
    let sum = b.int_add(e, z, "sum")?;
    let total = b.int_add(sum, fi, "total")?;
    b.ret(total)?;
    m.verify_borrowed()?;
    Ok(())
}

/// Memory ops + GEP + integer compare + select + phi + control flow.
/// Mirrors `unittests/IR/VerifierTest.cpp::TEST(VerifierTest, GetElementPtrInst)`
/// (GEP verifier rule) plus `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest,
/// CreateCondBr)` for the cond-br + phi scaffolding.
#[test]
fn verify_memory_gep_select_control() -> Result<(), IrError> {
    let mut module = module_new!("mem")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(i32_ty, [ptr_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("k", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let then_bb = m.resolve(f)?.append_basic_block(&mut key, "then")?;
    let else_bb = m.resolve(f)?.append_basic_block(&mut key, "else")?;
    let bwp = IrBuilder::new_for::<Dyn>(&mut key);
    let (join, params) =
        bwp.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "join")?;
    let then_label = then_bb.id();
    let else_label = else_bb.id();
    let join_label = join.id();

    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let v: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let slot = b.alloca(i32_ty, "slot")?;
    b.store_with_align(v, slot, Align::new(4)?)?;
    let loaded: IntValue<'_, i32, _> = b.resolve(b.int_load::<i32, _, _>(p, "ld")?)?;
    let cmp = b.int_cmp(IntPredicate::Slt, loaded, 0_i32, "cmp")?;
    let arr_ty = ArrayType::of(i32_ty, 4);
    let v_dyn: IntValue<'_, llvmkit_ir::IntDyn, _> = v.into();
    let _gep = b.inbounds_gep(arr_ty, p, [v_dyn], "ix")?;
    b.cond_br(cmp, then_label, else_label)?;

    let bt = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(then_bb)?;
    let one_const = i32_ty.const_int(1_i32);
    let two_const = i32_ty.const_int(2_i32);
    // Use `loaded` for both arms; the verifier just needs same-typed
    // arms, not different values. ConstantIntValue is not yet a
    // `SelectArm` (constants narrow through value not int-value path).
    let _ = (one_const, two_const);
    let sel = bt.select(cmp, loaded, loaded, "sel")?;
    let sel_arg = bt.resolve(sel)?.as_erased();
    bt.br_with_args(join_label, &[sel_arg])?;

    let be = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(else_bb)?;
    be.br_with_args(join_label, &[loaded.as_erased()])?;

    let bj = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(join)?;
    let p: IntValue<'_, i32, _> = params[0].try_into()?;
    bj.ret(p)?;

    m.verify_borrowed()?;
    Ok(())
}

/// Direct call: caller invokes callee, narrows the return value via
/// `CallInst::return_value`. Mirrors `tests/builder_call.rs`.
/// Mirrors `unittests/IR/VerifierTest.cpp::TEST(VerifierTest, CrossFunctionRef)`
/// (a function calling another function in the same module passes verification).
#[test]
fn verify_call() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let callee = key
        .globals()
        .add_function_dyn("inc", fn_ty, Linkage::External)?;
    let cb = m.resolve(callee)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(cb)?;
    let x: IntValue<'_, i32, _> = m.resolve(callee)?.param(0)?.try_into()?;
    let r = b.int_add(x, 1_i32, "r")?;
    b.ret(r)?;

    let caller = key
        .globals()
        .add_function_dyn("dbl", fn_ty, Linkage::External)?;
    let bb = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(bb)?;
    let arg: IntValue<'_, i32, _> = m.resolve(caller)?.param(0)?.try_into()?;
    let inst = b.call_dyn(callee, [arg.as_erased()], "c1")?;
    let one: IntValue<'_, i32, _> = b
        .resolve(inst)?
        .return_value()
        .expect("non-void call returns a value")
        .try_into()?;
    let two = b.int_add(one, 1_i32, "two")?;
    b.ret(two)?;

    m.verify_borrowed()?;
    Ok(())
}

/// `ret void` from a void function, with `unreachable` as terminator
/// of an else-branch.
/// Mirrors `test/Verifier/2008-11-15-RetVoid.ll` (void return shape) plus
/// `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest, CreateCondBr)` for the
/// branch-to-unreachable construction.
#[test]
fn verify_void_return_and_unreachable() -> Result<(), IrError> {
    let mut module = module_new!("v")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void = m.void_type();
    let i1 = m.bool_type();
    let fn_ty = m.function_type(void, [i1.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("trap", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let then_bb = m.resolve(f)?.append_basic_block(&mut key, "then")?;
    let else_bb = m.resolve(f)?.append_basic_block(&mut key, "else")?;
    let then_label = then_bb.id();
    let else_label = else_bb.id();

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let cond: IntValue<'_, bool, _> = m.resolve(f)?.param(0)?.try_into()?;
    b.cond_br(cond, then_label, else_label)?;

    let bt = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(then_bb)?;
    bt.ret_void()?;

    let be = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(else_bb)?;
    be.unreachable()?;

    m.verify_borrowed()?;
    Ok(())
}

/// `Module::verify` consumes and returns `Module<Verified>`.
/// The verified state forwards `Display` to the underlying module.
/// llvmkit-specific: `Module<Verified>` is a typestate brand on the result
/// of `Module::verify`; LLVM C++ has no equivalent (verification is a free
/// function with side effects). Closest upstream coverage:
/// `unittests/IR/VerifierTest.cpp` (the `verifyModule` API surface).
#[test]
fn verify_consuming_returns_branded_module() -> Result<(), IrError> {
    let mut module = module_new!("brand")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type_no_parameters(i32_ty)?;
    let f = key
        .globals()
        .add_function_dyn("k", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    b.ret(i32_ty.const_int(0_i32))?;

    let verified = module.verify()?;
    let printed = format!("{verified}");
    assert!(printed.contains("define i32 @k()"), "got:\n{printed}");
    let recovered = verified.unverify();
    let printed2 = format!("{recovered}");
    assert_eq!(printed, printed2);
    Ok(())
}

/// `VerifierRule` is `Copy + Eq + Hash` -- pattern match ergonomics
/// work as advertised in test code.
/// llvmkit-specific: `VerifierRule` is a Rust enum surfacing the verifier's
/// failure mode taxonomy; LLVM C++ returns free-form strings. Closest upstream
/// coverage: `unittests/IR/VerifierTest.cpp` (whose TESTs assert specific
/// failure messages).
#[test]
fn verifier_rule_matchable() {
    let rule = VerifierRule::ReturnTypeMismatch;
    assert!(matches!(rule, VerifierRule::ReturnTypeMismatch));
    let _ = std::collections::HashSet::from([rule]);
}

/// A function that is never given a body should fail verification with
/// MissingTerminator. This is the only "negative" case we can easily
/// construct via the public API today (the IrBuilder typestate
/// prevents emitting most other invalid shapes); broader negative
/// coverage lives in the verifier crate's internal `#[cfg(test)]`
/// suite where bypass constructors can fabricate pathological IR.
/// Mirrors the `MissingTerminator` rule exercised throughout
/// `unittests/IR/VerifierTest.cpp` (e.g. `TEST(VerifierTest, Branch_i1)` builds
/// a function whose entry block must be terminated). No dedicated
/// `test/Verifier/*.ll` fixture exists for the bare "empty block" shape
/// because the parser rejects it before the verifier runs.
#[test]
fn verify_function_with_empty_block_fails_missing_terminator() -> Result<(), IrError> {
    let mut m_owner = module_new!("nt")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let void = m.void_type();
    let fn_ty = m.function_type_no_parameters(void)?;
    let f = m_layout
        .globals()
        .add_function_dyn("empty", fn_ty, Linkage::External)?;
    let _entry = m.resolve(f)?.append_basic_block(&mut m_layout, "entry")?;
    // Deliberately no IrBuilder calls -- block stays empty.
    let err = m
        .verify_borrowed()
        .expect_err("empty block must fail verification");
    assert!(
        matches!(
            err,
            IrError::VerifierFailure {
                rule: VerifierRule::MissingTerminator,
                ..
            }
        ),
        "expected MissingTerminator, got {err:?}"
    );
    Ok(())
}

/// Mirrors `llvm/lib/IR/Verifier.cpp::verifyDominatesUse`: a value
/// defined in an entry block dominates ordinary uses in reachable successors.
#[test]
fn verify_cross_block_dominated_use_passes() -> Result<(), IrError> {
    let mut module = module_new!("dom_use_ok")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let next = m.resolve(f)?.append_basic_block(&mut key, "next")?;
    let next_label = next.id();
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let y = b.int_add(x, 1_i32, "y")?;
    b.br(next_label)?;
    let bn = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(next)?;
    let z = bn.int_add(y, 1_i32, "z")?;
    bn.ret(z)?;

    m.verify_borrowed()?;
    Ok(())
}

/// Mirrors `llvm/lib/IR/Verifier.cpp::verifyDominatesUse`: a value
/// defined on only one branch does not dominate an ordinary use after a join.
#[test]
fn verify_cross_block_branch_value_used_after_join_fails() -> Result<(), IrError> {
    let mut module = module_new!("dom_use_bad")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let bool_ty = m.bool_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), bool_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let then_bb = m.resolve(f)?.append_basic_block(&mut key, "then")?;
    let else_bb = m.resolve(f)?.append_basic_block(&mut key, "else")?;
    let join = m.resolve(f)?.append_basic_block(&mut key, "join")?;
    let then_label = then_bb.id();
    let else_label = else_bb.id();
    let join_label = join.id();
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let cond: IntValue<'_, bool, _> = m.resolve(f)?.param(1)?.try_into()?;

    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .cond_br(cond, then_label, else_label)?;
    let bt = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(then_bb)?;
    let y = bt.int_add(x, 1_i32, "y")?;
    bt.br(join_label)?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(else_bb)?
        .br(join_label)?;
    let bj = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(join)?;
    let z = bj.int_add(y, 1_i32, "z")?;
    bj.ret(z)?;

    let err = m
        .verify_borrowed()
        .expect_err("non-dominating branch value must fail");
    assert!(
        matches!(
            err,
            IrError::VerifierFailure {
                rule: VerifierRule::UseBeforeDef,
                ..
            }
        ),
        "got {err:?}"
    );
    Ok(())
}

/// Mirrors `llvm/lib/IR/Verifier.cpp::verifyDominatesUse` and
/// `llvm/lib/IR/Dominators.cpp`: PHI incoming values are checked on their
/// incoming predecessor edge.
#[test]
fn verify_phi_incoming_edge_dominance_passes() -> Result<(), IrError> {
    let mut module = module_new!("dom_phi_ok")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let bool_ty = m.bool_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), bool_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let then_bb = m.resolve(f)?.append_basic_block(&mut key, "then")?;
    let else_bb = m.resolve(f)?.append_basic_block(&mut key, "else")?;
    let bwp = IrBuilder::new_for::<Dyn>(&mut key);
    let (join, params) =
        bwp.append_block_with_params(m.resolve(f)?, &[i32_ty.as_type()], "join")?;
    let then_label = then_bb.id();
    let else_label = else_bb.id();
    let join_label = join.id();
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let cond: IntValue<'_, bool, _> = m.resolve(f)?.param(1)?.try_into()?;

    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .cond_br(cond, then_label, else_label)?;
    let bt = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(then_bb)?;
    let y = bt.int_add(x, 1_i32, "y")?;
    bt.br_with_args(join_label, &[m.resolve(y)?.as_erased()])?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(else_bb)?
        .br_with_args(join_label, &[x.as_erased()])?;
    let bj = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(join)?;
    let p: IntValue<'_, i32, _> = params[0].try_into()?;
    bj.ret(p)?;

    m.verify_borrowed()?;
    Ok(())
}

/// Mirrors `llvm/lib/IR/Verifier.cpp::verifyDominatesUse` and
/// `llvm/lib/IR/Dominators.cpp`: invoke return values are defined on the
/// normal edge and do not dominate the unwind destination.
#[test]
fn verify_invoke_result_used_on_unwind_edge_fails() -> Result<(), IrError> {
    let mut module = module_new!("dom_invoke_bad")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let callee_ty = m.function_type(i32_ty, Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let callee = key
        .globals()
        .add_function_dyn("callee", callee_ty, Linkage::External)?;
    let caller_ty = m.function_type(i32_ty, [i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", caller_ty, Linkage::External)?;
    // `Verifier::visitInvokeInst` requires the unwind destination to be an EH
    // pad, and `visitLandingPadInst` requires the `personality`. Neither is
    // what this test is about; without them the module is not IR upstream
    // accepts, and the dominance failure it does pin would never be reached.
    key.globals()
        .edit_function(f)?
        .set_personality_fn(m.ptr_type_in::<0>().const_null())?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let normal = m.resolve(f)?.append_basic_block(&mut key, "normal")?;
    let unwind = m.resolve(f)?.append_basic_block(&mut key, "unwind")?;
    let normal_label = normal.id();
    let unwind_label = unwind.id();
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;

    let (_sealed, invoke) = IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(entry)?
        .invoke_dyn(
            m.resolve(callee)?,
            Vec::<llvmkit_ir::Value<'_, _>>::new(),
            normal_label,
            unwind_label,
            "iv",
        )?;
    let invoke_value: IntValue<'_, i32, _> = invoke.to_erased().try_into()?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(normal)?
        .ret(invoke_value)?;
    let bu = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(unwind)?;
    let _closed = bu.landingpad(i32_ty.as_type(), true, "lp")?.finish();
    let bad = bu.int_add(invoke_value, x, "bad")?;
    bu.ret(bad)?;

    let err = m
        .verify_borrowed()
        .expect_err("invoke result used on unwind must fail");
    assert!(
        matches!(
            err,
            IrError::VerifierFailure {
                rule: VerifierRule::UseBeforeDef,
                ..
            }
        ),
        "got {err:?}"
    );
    Ok(())
}

/// Mirrors `Verifier::visitGetElementPtrInst`'s
/// `Check(!STy->isScalableTy(), "getelementptr cannot target structure that
/// contains scalable vector" "type")`, on the shape of
/// `test/Verifier/scalable-vector-struct-gep.ll` -- a `getelementptr` whose
/// source element type is `{ <vscale x 1 x double>, <vscale x 1 x double> }`.
///
/// That fixture's `RUN` line is `not opt -S -passes=verify`, which parses
/// first, and `LLParser::parseGetElementPtr` carries the same rule; llvmkit
/// ports that copy too, so the fixture is answered before the verifier ever
/// sees the module. The parser half is pinned separately, by
/// `parser_function_body.rs::getelementptr_validates_its_base_and_indices`.
/// The builder is therefore the only door left to the verifier rule, which is
/// why this is built rather than parsed.
#[test]
fn verify_gep_into_scalable_struct_fails() -> Result<(), IrError> {
    let mut module = module_new!("gs")?;
    let mut key = module.layout_token();
    let m = key.module();
    let double_ty = m.f64_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let vscale_double = VectorType::scalable_of(double_ty, lanes::<1>());
    let struct_ty = m.struct_type([vscale_double.as_type(), vscale_double.as_type()])?;
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("gep", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let base = m.resolve(f)?.param(0)?;
    let zero = m.i32_type().const_int(0_i32).as_erased();
    b.gep_erased(struct_ty, base, [zero], GepNoWrapFlags::empty(), "a.addr")?;
    b.ret_void()?;

    let err = m
        .verify_borrowed()
        .expect_err("getelementptr into a scalable struct must fail verification");
    assert!(
        matches!(
            err,
            IrError::VerifierFailure {
                rule: VerifierRule::GepScalableStructSource,
                ..
            }
        ),
        "got {err:?}"
    );
    Ok(())
}

/// `Verifier::visitBitCastInst` is `Check(CastInst::castIsValid(BitCast, …),
/// "Invalid bitcast")`, so a `bitcast` between two scalable vectors of equal
/// size verifies (`<vscale x 4 x i16>` to `<vscale x 2 x i32>`), and one
/// between unequal sizes is `VerifierRule::InvalidBitCast` with upstream's
/// message (`<vscale x 2 x i64>` to `<vscale x 2 x i32>`).
///
/// llvmkit-specific regression (D10, D11): the verifier's hand-written copy
/// gave a scalable vector no bit width, so it refused the valid cast. No
/// upstream fixture verifies a scalable `bitcast`:
/// `rg -n --no-ignore "bitcast <vscale x|bitcast \(<vscale x" llvm/test/Assembler llvm/test/Verifier`
/// finds nothing in the vendored `llvmorg-22.1.4` tree.
#[test]
fn verify_bitcast_asks_cast_is_valid() -> Result<(), IrError> {
    // `bitcast <vscale x 4 x i16> %0 to <vscale x 2 x i32>`: both 32 x vscale
    // bits.
    let mut module = module_new!("bitcast-ok")?;
    let mut key = module.layout_token();
    let m = key.module();
    let src = VectorType::scalable_of(m.i16_type(), lanes::<4>());
    let dst = VectorType::scalable_of(m.i32_type(), lanes::<2>());
    let fn_ty = m.function_type(dst.as_type(), [src.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let cast = b.bitcast_dyn(m.resolve(f)?.param(0)?, dst.as_type(), "c")?;
    b.ret(m.resolve(cast)?)?;
    m.verify_borrowed()?;

    // `bitcast <vscale x 2 x i64> %0 to <vscale x 2 x i32>`: 128 x vscale bits
    // against 64.
    let mut module = module_new!("bitcast-bad")?;
    let mut key = module.layout_token();
    let m = key.module();
    let src = VectorType::scalable_of(m.i64_type(), lanes::<2>());
    let dst = VectorType::scalable_of(m.i32_type(), lanes::<2>());
    let fn_ty = m.function_type(dst.as_type(), [src.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let cast = b.bitcast_dyn(m.resolve(f)?.param(0)?, dst.as_type(), "c")?;
    b.ret(m.resolve(cast)?)?;
    let err = m
        .verify_borrowed()
        .expect_err("a bitcast between unequal sizes must fail verification");
    assert!(
        matches!(
            &err,
            IrError::VerifierFailure {
                rule: VerifierRule::InvalidBitCast,
                message,
                ..
            } if message == "Invalid bitcast"
        ),
        "got {err:?}"
    );
    Ok(())
}

/// **No upstream counterpart as a fixture.** The rule is upstream's --
/// `Verifier::visitGetElementPtrInst`'s `Check(IndexWidth == GEPWidth,
/// "Invalid GEP index vector width")` -- but `llvm/test/Verifier/` ships no
/// vector-`getelementptr` fixture at all, so there is nothing to port and this
/// is an llvmkit-written lock on the ported rule.
///
/// It is the one genuinely reachable branch of that vector block:
/// `GetElementPtrInst::getGEPReturnType` takes the *first* vector index's
/// `ElementCount` and never looks at the rest, so a second vector index of a
/// different width produces a well-typed result whose lanes disagree with it.
/// `LLParser::parseGetElementPtr`'s `GEPWidth` loop rejects the same shape at
/// parse time, which is why the builder is the only way to reach the verifier
/// rule. The sibling `Check(GEPWidth == base count, "Vector GEP result width
/// doesn't match operand's")` cannot fire here at all: for a vector base
/// `getGEPReturnType` returns that very type.
#[test]
fn verify_vector_gep_with_disagreeing_index_widths_fails() -> Result<(), IrError> {
    let mut module = module_new!("gv")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let array_ty = ArrayType::of(i8_ty, 4);
    let vec2_i32 = VectorType::of(i32_ty, lanes::<2>());
    let vec4_i32 = VectorType::of(i32_ty, lanes::<4>());
    let fn_ty = m.function_type(
        void_ty.as_type(),
        [ptr_ty.as_type(), vec2_i32.as_type(), vec4_i32.as_type()],
    )?;
    let f = key
        .globals()
        .add_function_dyn("gv", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let base = m.resolve(f)?.param(0)?;
    let two_lane = m.resolve(f)?.param(1)?;
    let four_lane = m.resolve(f)?.param(2)?;
    // Result is `<2 x ptr>` -- the first vector index wins -- while the second
    // index has four lanes.
    b.gep_erased(
        array_ty,
        base,
        [two_lane, four_lane],
        GepNoWrapFlags::empty(),
        "w",
    )?;
    b.ret_void()?;

    let err = m
        .verify_borrowed()
        .expect_err("disagreeing vector index widths must fail verification");
    assert!(
        matches!(
            err,
            IrError::VerifierFailure {
                rule: VerifierRule::GepVectorWidthMismatch,
                ..
            }
        ),
        "got {err:?}"
    );
    Ok(())
}

/// `Verifier::visitIntrinsicCall`'s first statement:
/// `Check(IF->isDeclaration(), "Intrinsic functions should never be defined!",
/// IF)`.
///
/// **No upstream `.ll` fixture pins it** — searched at `llvmorg-22.1.4` with
/// `grep -rln -a 'Intrinsic functions should never be defined'
/// orig_cpp/llvm-project-llvmorg-22.1.4/llvm/test/`, no matches — and llvmkit's
/// own `.ll` parser cannot reach it either: `parse_define` refuses an intrinsic
/// name outright, which is a divergence of its own (upstream's `LLParser`
/// accepts the text and leaves the verdict to the `Verifier`). The builder is
/// the entry point that reaches the rule, so it is the one used here.
///
/// The message used to be llvmkit's, lowercase and without the `!`, raised by
/// an invented `visit_function` check that upstream has no counterpart for.
#[test]
fn defined_intrinsic_called_from_a_body_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("defined-intrinsic")?;
    let mut key = module.layout_token();
    let m = key.module();
    let intrinsic = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.donothing")?;
    let body = m
        .resolve(intrinsic)?
        .append_basic_block(&mut key, "entry")?;
    IrBuilder::new_for::<Dyn>(&mut key)
        .position_at_end(body)?
        .ret_void()?;

    let void_ty = m.void_type();
    let no_params: [llvmkit_ir::Type<'_, _>; 0] = [];
    let caller_ty = m.function_type(void_ty.as_type(), no_params)?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let no_args: [llvmkit_ir::Value<'_, _>; 0] = [];
    b.call_dyn::<Dyn, _, _, _, _>(m.resolve(intrinsic)?, no_args, "")?;
    b.ret_void()?;

    let err = m
        .verify_borrowed()
        .expect_err("an intrinsic with a body is rejected at its call site");
    assert!(
        matches!(
            &err,
            IrError::VerifierFailure {
                rule: VerifierRule::IntrinsicDefined,
                message,
                ..
            } if message.contains("Intrinsic functions should never be defined!")
        ),
        "got {err:?}"
    );
    Ok(())
}

/// The `Constant` half of `Verifier::visitIntrinsicCall`'s argument walk:
/// `Check(!Const->getType()->isX86_AMXTy(), "const x86_amx is not allowed in
/// argument!")`.
///
/// The upstream fixture is `test/Verifier/x86_amx9.ll`, whose argument is
/// `x86_amx bitcast (<256 x i32> … to x86_amx)`. **It cannot be ported as
/// written**: llvmkit's parser answers `invalid bitcast constant expression`
/// for a `bitcast` to `x86_amx`, so the fixture never reaches the verifier. An
/// `undef` of the same type is the same `Constant` for this `Check`'s purposes
/// — it tests the operand's *type*, not its form — and reaches it through the
/// builder. `docs/divergences.md` entry 132 names the fixture.
#[test]
fn const_x86_amx_intrinsic_argument_is_rejected() -> Result<(), IrError> {
    let mut module = module_new!("amx-const-arg")?;
    let mut key = module.layout_token();
    let m = key.module();
    let intrinsic = key
        .globals()
        .get_or_insert_intrinsic_declaration_by_name("llvm.x86.tilestored64.internal")?;

    let void_ty = m.void_type();
    let no_params: [llvmkit_ir::Type<'_, _>; 0] = [];
    let caller_ty = m.function_type(void_ty.as_type(), no_params)?;
    let caller = key
        .globals()
        .add_function_dyn("caller", caller_ty, Linkage::External)?;
    let entry = m.resolve(caller)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let i16_ty = m.i16_type();
    let i64_ty = m.i64_type();
    let args = [
        i16_ty.const_int(1_i16).as_erased(),
        i16_ty.const_int(1_i16).as_erased(),
        m.ptr_type_in::<0>().const_null().as_erased(),
        i64_ty.const_int(64_i64).as_erased(),
        m.x86_amx_type().undef().as_erased(),
    ];
    b.call_dyn::<Dyn, _, _, _, _>(m.resolve(intrinsic)?, args, "")?;
    b.ret_void()?;

    let err = m
        .verify_borrowed()
        .expect_err("a constant x86_amx argument is rejected");
    assert!(
        matches!(
            &err,
            IrError::VerifierFailure {
                rule: VerifierRule::ConstX86AmxArgument,
                message,
                ..
            } if message.contains("const x86_amx is not allowed in argument!")
        ),
        "got {err:?}"
    );
    Ok(())
}
