//! Phase-A4 coverage: vector splat and `ptr_add` convenience wrappers.
//! Each `#[test]` cites its upstream source (Doctrine D11). All three
//! tests are direct ports of upstream usage sites.

use llvmkit_ir::{
    IntValue, IrBuilder, IrError, Linkage, PointerValue, VectorType, lanes, module_new,
};

/// Mirrors `unittests/Analysis/VectorUtilsTest.cpp::TEST_F(BasicTest, ...)`
/// — its `IRB.CreateVectorSplat(5, ScalarC)` use. The upstream call splats
/// an `i8` constant across 5 lanes; we exercise the same shape through the
/// typed `vector_splat_dyn` wrapper. The expected AsmWriter form mirrors
/// `lib/IR/IRBuilder.cpp::IRBuilderBase::CreateVectorSplat`
/// (insertelement-into-poison + zero-mask shufflevector).
#[test]
fn build_vector_splat_expands_to_insertelement_plus_shuffle() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let v_ty = VectorType::of(i8_ty, lanes::<5>());
    let fn_ty = m.function_type(v_ty, [i8_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key).position_at_end(entry)?;
    let scalar: IntValue<'_, i8, _> = m.resolve(f)?.param(0)?.try_into()?;
    let splat = b.vector_splat_dyn(lanes::<5>(), scalar, "v")?;
    b.ret(splat.as_erased())?;
    let text = format!("{m}");
    // The two-step expansion that upstream emits, mirrored byte-for-byte:
    // %v.splatinsert = insertelement <5 x i8> poison, i8 %0, i64 0
    // %v.splat = shufflevector <5 x i8> %v.splatinsert, <5 x i8> poison, <5 x i32> zeroinitializer
    assert!(
        text.contains("%v.splatinsert = insertelement <5 x i8> poison, i8 %0, i64 0\n"),
        "splatinsert missing; got:\n{text}"
    );
    assert!(
        text.contains("%v.splat = shufflevector <5 x i8> %v.splatinsert, <5 x i8> poison, <5 x i32> zeroinitializer\n"),
        "splat shufflevector missing; got:\n{text}"
    );
    Ok(())
}

/// Mirrors `unittests/Analysis/MemorySSATest.cpp`'s
/// `B.CreatePtrAdd(Foo, B.getInt64(1), "bar")` use. The expected AsmWriter form
/// is locked against `test/Assembler/opaque-ptr.ll`'s `@gep`
/// (`%res = getelementptr i8, ptr %a, i32 2`) -- the canonical upstream
/// `; CHECK:` directive for `getelementptr i8, ptr ..., <offset>`.
#[test]
fn build_ptr_add_emits_gep_i8() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(ptr_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key).position_at_end(entry)?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let i64_ty = m.i64_type();
    let one = i64_ty.const_int(1_i64);
    let q = b.ptr_add::<_, _, i64, _>(p, one, "bar")?;
    b.ret(q)?;
    let text = format!("{m}");
    assert!(
        text.contains("%bar = getelementptr i8, ptr %0, i64 1\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Mirrors `test/Assembler/flags.ll`'s `@gep_inbounds_nusw`:
/// `%gep = getelementptr inbounds i8, ptr %p, i64 %idx`. The upstream
/// `; CHECK:` directive is the canonical print form for
/// `IRBuilder::CreateInBoundsPtrAdd`.
#[test]
fn build_inbounds_ptr_add_emits_gep_inbounds_i8() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(ptr_ty, [ptr_ty.as_type(), i64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("gep_inbounds", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key).position_at_end(entry)?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let idx: IntValue<'_, i64, _> = m.resolve(f)?.param(1)?.try_into()?;
    let q = b.inbounds_ptr_add::<_, _, i64, _>(p, idx, "gep")?;
    b.ret(q)?;
    let text = format!("{m}");
    assert!(
        text.contains("%gep = getelementptr inbounds i8, ptr %0, i64 %1\n"),
        "got:\n{text}"
    );
    Ok(())
}
