//! Integer logical opcodes: `and`, `or`, `xor`.
//!
//! ## Upstream provenance
//!
//! Print-form fixtures locked from `test/Assembler/flags.ll` (no
//! flags apply to these opcodes, but the surrounding `; CHECK:` lines
//! pin the textual form). Closest upstream functional coverage in
//! `unittests/IR/IRBuilderTest.cpp` is the `TEST_F(IRBuilderTest, ...)`
//! family that exercises `Builder.CreateAnd` / `CreateOr` / `CreateXor`
//! indirectly. The shared `module_with` helper factors module setup.

use llvmkit_ir::{Dyn, IntValue, IrBuilder, IrError, Linkage, Module};

fn module_with(op: &str) -> Result<String, IrError> {
    let mut module = Module::dynamic("logical")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let fn_ty = m.function_type(i32_ty, [i32_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn(op, fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
    let x: IntValue<'_, i32, _> = m.resolve(f)?.param(0)?.try_into()?;
    let y: IntValue<'_, i32, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = match op {
        "and" => b.int_and(x, y, "z")?,
        "or" => b.int_or(x, y, "z")?,
        "xor" => b.int_xor(x, y, "z")?,
        _ => unreachable!(),
    };
    b.ret(r)?;
    Ok(format!("{m}"))
}

/// Mirrors `test/Assembler/flags.ll` for `and` print form.
#[test]
fn and_print_form() -> Result<(), IrError> {
    let text = module_with("and")?;
    assert!(text.contains("%z = and i32 %0, %1"), "got:\n{text}");
    Ok(())
}

/// Mirrors `test/Assembler/flags.ll` for `or` print form.
#[test]
fn or_print_form() -> Result<(), IrError> {
    let text = module_with("or")?;
    assert!(text.contains("%z = or i32 %0, %1"), "got:\n{text}");
    Ok(())
}

/// Mirrors `test/Assembler/flags.ll` for `xor` print form.
#[test]
fn xor_print_form() -> Result<(), IrError> {
    let text = module_with("xor")?;
    assert!(text.contains("%z = xor i32 %0, %1"), "got:\n{text}");
    Ok(())
}
