//! Funclet op coverage: `cleanuppad`, `cleanupret`, `catchpad`,
//! `catchret`, `catchswitch`.
//!
//! Every test cites its upstream source per Doctrine D11.

use llvmkit_ir::{Dyn, IrBuilder, IrError, Linkage, module_new};

// --------------------------------------------------------------------------
// catchswitch + catchpad
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll::@instructions.win_eh.1` block
/// `catchswitch1:` —
/// `%cs1 = catchswitch within none [label %catchpad1] unwind to caller`.
/// Locks the `catchswitch within none` print form with one handler and
/// `unwind to caller`.
#[test]
fn catchswitch_within_none_unwind_to_caller() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("instructions.funclets", fn_ty, Linkage::External)?;
    let cs1_block = m.resolve(f)?.append_basic_block(&mut key, "catchswitch1")?;
    let cp1_block = m.resolve(f)?.append_basic_block(&mut key, "catchpad1")?;
    let cp1_label = cp1_block.id();
    {
        // Stub a terminator on the handler so the block is well-formed.
        let bb_b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(cp1_block)?;
        bb_b.unreachable()?;
    }
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(cs1_block)?;
    let (_sealed, cs) = b.catch_switch_within_none_to_caller("cs1")?;
    let _closed = cs.add_handler(cp1_label)?.finish();
    let text = format!("{m}");
    assert!(
        text.contains("%cs1 = catchswitch within none [label %catchpad1] unwind to caller"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll::@instructions.win_eh.1` block
/// `catchpad1:` —
/// `catchpad within %cs1 []`. Locks the empty-args print form.
#[test]
fn catchpad_within_catchswitch_empty_args() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let cs_block = m.resolve(f)?.append_basic_block(&mut key, "cs")?;
    let cp_block = m.resolve(f)?.append_basic_block(&mut key, "cp")?;
    let exit = m.resolve(f)?.append_basic_block(&mut key, "exit")?;
    let cp_label = cp_block.id();
    {
        let bb_b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(exit)?;
        bb_b.ret_void()?;
    }
    let b_cs = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(cs_block)?;
    let (_sealed, cs) = b_cs.catch_switch_within_none_to_caller("cs1")?;
    let cs_closed = cs.add_handler(cp_label)?.finish();
    let cs_value = cs_closed.to_erased();
    let b_cp = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(cp_block)?;
    let _cp = b_cp.catch_pad(cs_value, Vec::<llvmkit_ir::value::Value<'_, _>>::new(), "")?;
    b_cp.unreachable()?;
    let text = format!("{m}");
    assert!(text.contains("catchpad within %cs1 []"), "got:\n{text}");
    Ok(())
}

// --------------------------------------------------------------------------
// cleanuppad + cleanupret
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll::@instructions.win_eh.1` block
/// `cleanuppad1:` —
/// `%clean.1 = cleanuppad within none []`.
#[test]
fn cleanuppad_within_none_empty_args() -> Result<(), IrError> {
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
    let _ = b.cleanup_pad_within_none(Vec::<llvmkit_ir::value::Value<'_, _>>::new(), "clean.1")?;
    b.unreachable()?;
    let text = format!("{m}");
    assert!(
        text.contains("%clean.1 = cleanuppad within none []"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `test/Bitcode/compatibility.ll::@instructions.win_eh.2` block
/// `cleanup:` —
/// `cleanupret from %clean unwind to caller`. Locks the print form
/// for the unwind-to-caller variant of `cleanupret`.
#[test]
fn cleanupret_unwind_to_caller() -> Result<(), IrError> {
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
    let cp = b.cleanup_pad_within_none(Vec::<llvmkit_ir::value::Value<'_, _>>::new(), "clean")?;
    let _ = b.cleanup_ret_to_caller(cp.to_erased(), "")?;
    let text = format!("{m}");
    assert!(
        text.contains("cleanupret from %clean unwind to caller"),
        "got:\n{text}"
    );
    Ok(())
}

// --------------------------------------------------------------------------
// catchret
// --------------------------------------------------------------------------

/// Ports `test/Bitcode/compatibility.ll::@instructions.win_eh.2` block
/// `body:` —
/// `catchret from %catch to label %return`. Uses a placeholder catchpad
/// since the upstream fixture builds one inside an
/// invoke-funclet-protected block.
#[test]
fn catchret_to_label() -> Result<(), IrError> {
    let mut module = module_new!("a")?;
    let mut key = module.layout_token();
    let m = key.module();
    let void_ty = m.void_type();
    let fn_ty = m.function_type(void_ty.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let cs_block = m.resolve(f)?.append_basic_block(&mut key, "cs_block")?;
    let cp_block = m.resolve(f)?.append_basic_block(&mut key, "cp_block")?;
    let return_block = m.resolve(f)?.append_basic_block(&mut key, "return")?;
    let cp_label = cp_block.id();
    let return_label = return_block.id();
    {
        let bb_b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(return_block)?;
        bb_b.ret_void()?;
    }
    let b_cs = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(cs_block)?;
    let (_sealed, cs) = b_cs.catch_switch_within_none_to_caller("cs")?;
    let cs_closed = cs.add_handler(cp_label)?.finish();
    let cs_value = cs_closed.to_erased();
    let b_cp = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(cp_block)?;
    let cp = b_cp.catch_pad(
        cs_value,
        Vec::<llvmkit_ir::value::Value<'_, _>>::new(),
        "catch",
    )?;
    let _ = b_cp.catch_ret(cp.to_erased(), return_label, "")?;
    let text = format!("{m}");
    assert!(
        text.contains("catchret from %catch to label %return"),
        "got:\n{text}"
    );
    Ok(())
}
