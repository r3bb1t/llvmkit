//! Compile-fail lock for `extract_value(agg, [], "x")` (Doctrine D3).
//! `ExtractValueInst::init` (`lib/IR/Instructions.cpp`) asserts a non-empty
//! index list at runtime; the typed `extract_value<V, const N: usize,
//! Name>` pulls that assertion forward to monomorphisation via
//! `const { assert!(N > 0) }`, so `N == 0` fails to compile instead of
//! producing the `BuilderError::EmptyAggregateIndices` returned by
//! `extract_value_dyn` (which keeps the runtime check; see
//! `test/Assembler/extractvalue-no-idx.ll`).

use llvmkit_ir::{IrError, Linkage, Module};

fn main() -> Result<(), IrError> {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let void_ty = m.void_type();
    let s_ty = m.struct_type([i8_ty.as_type(), m.i32_type().as_type()])?;
    let fn_ty = m.function_type(void_ty.as_type(), [s_ty.as_type()])?;
    key.globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let f = m.resolve(m.function::<()>("g")?.expect("declared above"))?;
    let entry = f.append_basic_block(&mut key, "entry")?;
    let b = llvmkit_ir::IrBuilder::new_for::<()>(&mut key).try_position_at_end(entry)?;
    let up = f.param(0)?;
    let _bad = b.extract_value(up, [], "x")?;
    Ok(())
}
