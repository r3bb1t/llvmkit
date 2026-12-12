//! Pointer / integer cast forms: `ptrtoint`, `inttoptr`,
//! `addrspacecast`.
//!
//! ## Upstream provenance
//!
//! Each `#[test]` ports a cast-opcode case from
//! `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
//! and / or mirrors the assembler fixture pinning the textual form.

use llvmkit_ir::{Dyn, IrBuilder, IrError, Linkage, module_new};

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `PtrToIntInst` case). Textual form mirrors
/// `test/Assembler/2002-08-15-CastAmbiguity.ll`.
#[test]
fn ptrtoint_emits_canonical_form() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(i64_ty, [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("p2i", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let r = b.ptr_to_int(arg, i64_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%y = ptrtoint ptr %0 to i64"), "got:\n{text}");
    Ok(())
}

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `IntToPtrInst` case).
#[test]
fn inttoptr_emits_canonical_form() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let i64_ty = m.i64_type();
    let fn_ty = m.function_type(ptr_ty.as_type(), [i64_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("i2p", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::IntValue<'_, i64, _> = m.resolve(f)?.param(0)?.try_into()?;
    let r = b.int_to_ptr(arg, ptr_ty, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(text.contains("%y = inttoptr i64 %0 to ptr"), "got:\n{text}");
    Ok(())
}

/// Mirrors `test/Assembler/addrspacecast-alias.ll` for the
/// `addrspacecast ptr %x to ptr addrspace(N)` print form. Closest
/// upstream functional coverage:
/// `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, CastInst)`
/// (the `AddrSpaceCastInst` case).
#[test]
fn addrspacecast_emits_canonical_form() -> Result<(), IrError> {
    let mut module = module_new!("c")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr0 = m.ptr_type_in::<0>();
    let ptr1 = m.ptr_type_in::<1>();
    let fn_ty = m.function_type(ptr1.as_type(), [ptr0.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("ac", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let arg: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let r = b.addrspace_cast(arg, ptr1, "y")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%y = addrspacecast ptr %0 to ptr addrspace(1)"),
        "got:\n{text}"
    );
    Ok(())
}
