//! Atomic op coverage: `fence`, `cmpxchg`, `atomicrmw`.
//!
//! Every test cites its upstream source per Doctrine D11.

use llvmkit_ir::{
    AtomicOrdering, AtomicRmwBinOp, Dyn, IrBuilder, IrError, Linkage, PointerValue, SyncScope,
    module_new,
};

// --------------------------------------------------------------------------
// fence
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics` (the `fence` family):
/// `fence acquire`, `fence release`, `fence acq_rel`. Locks the
/// canonical print form for the four valid system-scope orderings.
#[test]
fn fence_system_scope_orderings() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("instructions.atomics", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let _ = b.fence(AtomicOrdering::Acquire, SyncScope::System, "")?;
    let _ = b.fence(AtomicOrdering::Release, SyncScope::System, "")?;
    let _ = b.fence(AtomicOrdering::AcquireRelease, SyncScope::System, "")?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(text.contains("fence acquire\n"), "got:\n{text}");
    assert!(text.contains("fence release\n"), "got:\n{text}");
    assert!(text.contains("fence acq_rel\n"), "got:\n{text}");
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics` (the syncscoped `fence`):
/// `fence syncscope("singlethread") seq_cst`. Locks the singlethread
/// scope qualifier print form.
#[test]
fn fence_singlethread_seq_cst() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let _ = b.fence(
        AtomicOrdering::SequentiallyConsistent,
        SyncScope::SingleThread,
        "",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("fence syncscope(\"singlethread\") seq_cst\n"),
        "got:\n{text}"
    );
    Ok(())
}

// --------------------------------------------------------------------------
// cmpxchg
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics` (`%cmpxchg_no_align.0`):
/// `cmpxchg ptr %word, i32 0, i32 4 monotonic monotonic`.
#[test]
fn cmpxchg_no_align_monotonic_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let zero = i32_ty.const_int(0_i32);
    let four = i32_ty.const_int(4_i32);
    let _ = b.atomic_cmpxchg(
        word,
        zero,
        four,
        llvmkit_ir::AtomicCmpXchgConfig::new(
            AtomicOrdering::Monotonic,
            AtomicOrdering::Monotonic,
            SyncScope::System,
        ),
        "cmpxchg_no_align.0",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%cmpxchg_no_align.0 = cmpxchg ptr %0, i32 0, i32 4 monotonic monotonic\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics` (`%cmpxchg_no_align.7`):
/// `cmpxchg weak volatile ptr %word, i32 0, i32 11 syncscope("singlethread") seq_cst monotonic`.
/// Locks the full flag + scope print form.
#[test]
fn cmpxchg_weak_volatile_singlethread() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let zero = i32_ty.const_int(0_i32);
    let eleven = i32_ty.const_int(11_i32);
    let _ = b.atomic_cmpxchg(
        word,
        zero,
        eleven,
        llvmkit_ir::AtomicCmpXchgConfig::new(
            AtomicOrdering::SequentiallyConsistent,
            AtomicOrdering::Monotonic,
            SyncScope::SingleThread,
        )
        .weak()
        .volatile(),
        "cx",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "%cx = cmpxchg weak volatile ptr %0, i32 0, i32 11 syncscope(\"singlethread\") seq_cst monotonic\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}

// --------------------------------------------------------------------------
// atomicrmw
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics`
/// (`%atomicrmw_no_align.xchg`):
/// `atomicrmw xchg ptr %word, i32 12 monotonic`.
#[test]
fn atomicrmw_xchg_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let twelve = i32_ty.const_int(12_i32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Xchg,
        word,
        twelve,
        llvmkit_ir::AtomicRmwConfig::new(AtomicOrdering::Monotonic, SyncScope::System),
        "atomicrmw_no_align.xchg",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%atomicrmw_no_align.xchg = atomicrmw xchg ptr %0, i32 12 monotonic\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics`
/// (`%atomicrmw_no_align.min`):
/// `atomicrmw volatile min ptr %word, i32 20 monotonic`.
#[test]
fn atomicrmw_volatile_min_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let twenty = i32_ty.const_int(20_i32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Min,
        word,
        twenty,
        llvmkit_ir::AtomicRmwConfig::new(AtomicOrdering::Monotonic, SyncScope::System).volatile(),
        "amin",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%amin = atomicrmw volatile min ptr %0, i32 20 monotonic\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@atomics`
/// (`%atomicrmw_no_align.umax`):
/// `atomicrmw umax ptr %word, i32 21 syncscope("singlethread") monotonic`.
#[test]
fn atomicrmw_umax_singlethread() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let twenty_one = i32_ty.const_int(21_i32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Umax,
        word,
        twenty_one,
        llvmkit_ir::AtomicRmwConfig::new(AtomicOrdering::Monotonic, SyncScope::SingleThread),
        "u",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains("%u = atomicrmw umax ptr %0, i32 21 syncscope(\"singlethread\") monotonic\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@fp_atomics`
/// (`%atomicrmw.fmaximum`):
/// `atomicrmw fmaximum ptr %word, float 1.0 monotonic`. `FMaximum` is one
/// of the LLVM 21 IEEE-754 `maximum`/`minimum`-semantics atomicrmw ops
/// (`AtomicRMWInst::BinOp` in `Instructions.h`); this locks its print
/// form end to end (`AtomicRmwBinOp::keyword` -> `fmt_atomicrmw`).
#[test]
fn atomicrmw_fmaximum_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let one = f32_ty.const_float(1.0_f32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Fmaximum,
        word,
        one,
        llvmkit_ir::AtomicRmwConfig::new(AtomicOrdering::Monotonic, SyncScope::System),
        "atomicrmw.fmaximum",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "%atomicrmw.fmaximum = atomicrmw fmaximum ptr %0, float 1.000000e+00 monotonic\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll`'s `@fp_atomics`
/// (`%atomicrmw.fminimum`):
/// `atomicrmw fminimum ptr %word, float 1.0 monotonic`. `FMinimum` is
/// `FMaximum`'s IEEE-754 `minimum` counterpart, added alongside it in
/// LLVM 21's `AtomicRMWInst::BinOp`.
#[test]
fn atomicrmw_fminimum_monotonic() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f32_ty = m.f32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let word: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let one = f32_ty.const_float(1.0_f32);
    let _ = b.atomicrmw(
        AtomicRmwBinOp::Fminimum,
        word,
        one,
        llvmkit_ir::AtomicRmwConfig::new(AtomicOrdering::Monotonic, SyncScope::System),
        "atomicrmw.fminimum",
    )?;
    let _ = b.ret_void()?;
    let text = format!("{m}");
    assert!(
        text.contains(
            "%atomicrmw.fminimum = atomicrmw fminimum ptr %0, float 1.000000e+00 monotonic\n"
        ),
        "got:\n{text}"
    );
    Ok(())
}
