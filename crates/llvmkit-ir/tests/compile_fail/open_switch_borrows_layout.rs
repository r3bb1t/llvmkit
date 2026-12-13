//! llvmkit-specific. SwitchInst::addCase needs the original layout loan.
use llvmkit_ir::{IrBuilder, Linkage, Module};

fn main() -> Result<(), llvmkit_ir::IrError> {
    let mut module = Module::dynamic("switch").expect("create test module");
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let target = ir.resolve(f)?.append_basic_block(&mut key, "target")?;
    let (_, open) = IrBuilder::at_end(&mut key, entry)?.switch(0_i32, target.id(), "")?;
    ir.resolve(f)?.append_basic_block(&mut key, "intervening")?;
    open.add_case(1_i32, target.id())?.finish();
    Ok(())
}
