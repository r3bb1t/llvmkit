//! Port of `llvm/lib/IR/Instructions.cpp::computeAllocaDefaultAlign`
//! (`getPrefTypeAlign`) and `computeLoadStoreDefaultAlign`
//! (`getABITypeAlign`), plus AsmWriter's always-print-align behavior: an
//! align-less `alloca`/`load`/`store` materialises the DataLayout default and
//! prints `, align N` with the exact values the default DataLayout yields.

use llvmkit_ir::{DataLayout, IrBuilder, IrError, Linkage, NoFolder, PointerValue, module_new};

/// `alloca` materialises `getPrefTypeAlign`. The default DataLayout gives
/// i32->4, i64->8, double->8, i1->1, and i128->8 (no i128 spec, so the walk
/// falls to the largest integer spec, i64:64).
#[test]
fn alloca_materialises_preferred_align() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let fn_ty = m.function_type_no_parameters(m.void_type().as_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    b.alloca(m.i32_type(), "a32")?;
    b.alloca(m.i64_type(), "a64")?;
    b.alloca(m.f64_type(), "af64")?;
    b.alloca(m.bool_type(), "a1")?;
    b.alloca(m.int_type_n::<128>(), "a128")?;
    b.ret_void()?;

    let text = format!("{m}");
    assert!(text.contains("%a32 = alloca i32, align 4\n"), "{text}");
    assert!(text.contains("%a64 = alloca i64, align 8\n"), "{text}");
    assert!(text.contains("%af64 = alloca double, align 8\n"), "{text}");
    assert!(text.contains("%a1 = alloca i1, align 1\n"), "{text}");
    assert!(text.contains("%a128 = alloca i128, align 8\n"), "{text}");
    Ok(())
}

/// `load`/`store` materialise `getABITypeAlign` (keyed off the loaded type
/// for load and the stored value's type for store). Note the default
/// DataLayout gives i64 an ABI align of 4 (`i64:32:64`) even though its
/// *preferred* align is 8 — so `load i64` is `align 4` while `alloca i64`
/// (preferred) is `align 8`. ptr->8, f32->4.
#[test]
fn load_store_materialise_abi_align() -> Result<(), IrError> {
    let mut module = module_new!("ls")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(m.void_type().as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let p: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    b.load(m.i64_type(), p, "l64")?;
    b.load(m.ptr_type_in::<0>(), p, "lptr")?;
    // Store default keys off the *stored value's* type (f32 -> align 4),
    // not the pointer.
    b.store(m.f32_type().const_float(0.0), p)?;
    b.ret_void()?;

    let text = format!("{m}");
    assert!(
        text.contains("%l64 = load i64, ptr %0, align 4\n"),
        "{text}"
    );
    assert!(
        text.contains("%lptr = load ptr, ptr %0, align 8\n"),
        "{text}"
    );
    assert!(
        text.contains("store float 0.000000e+00, ptr %0, align 4\n"),
        "{text}"
    );
    Ok(())
}

/// `IRBuilder::CreateAlloca` uses `DL.getAllocaAddrSpace()`: with a
/// DataLayout that sets alloca address space 5 (`A5`), the alloca result is
/// `ptr addrspace(5)` and its printed form carries `, addrspace(5)` after
/// the alignment.
#[test]
fn alloca_uses_datalayout_alloca_address_space() -> Result<(), IrError> {
    let mut module = module_new!("as")?;
    let mut key = module.layout_token();
    let m = key.module();
    key.set_data_layout(DataLayout::parse("A5")?)?;
    let fn_ty = m.function_type_no_parameters(m.void_type().as_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let p = b.alloca(m.i32_type(), "p")?;
    assert_eq!(b.resolve(p)?.ty().address_space(), 5);
    b.ret_void()?;

    let text = format!("{m}");
    assert!(
        text.contains("%p = alloca i32, align 4, addrspace(5)\n"),
        "{text}"
    );
    Ok(())
}
