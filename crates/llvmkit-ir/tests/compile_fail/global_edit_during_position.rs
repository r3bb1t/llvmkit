//! llvmkit-specific. LLVM GlobalVariable::setInitializer has no layout loan.
use llvmkit_ir::{IrBuilder, IrResult, Linkage, Module};

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("globals").expect("create test module");
    let mut key = module.layout_token();
    let ir = key.module();
    let id = key.globals().add_global("g", 0i32)?;
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let block = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, block)?;
    key.globals().edit_global(id)?.clear_initializer()?;
    key.globals().add_global("another", 1i32)?;
    builder.ret_void()?;
    Ok(())
}
