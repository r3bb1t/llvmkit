//! Compile-fail lock for `field_gep` with an out-of-range selector
//! field index (Doctrine D4, D6). `CpuState` has 2 fields (indices 0/1);
//! index 7 has no `StructFieldAt<7>` impl, so the call fails to compile
//! instead of panicking or returning an `IrError` at runtime.

use llvmkit_ir::{FieldSelector, IrError, IrStruct, Linkage, Module};

#[derive(IrStruct)]
struct CpuState {
    flags: i32,
    pc: i64,
}

fn main() -> Result<(), IrError> {
    let mut module = Module::dynamic("m").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<i64, (), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = m.resolve(f)?.builder(&mut key).try_position_at_end(entry)?;
    let cpu = b.typed_alloca::<CpuState, _>("cpu")?;
    let _bad = b.field_gep(cpu, FieldSelector::<CpuState, 7>::at(), "x")?;
    Ok(())
}
