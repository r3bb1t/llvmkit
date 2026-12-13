//! llvmkit-specific. Function::Create needs the same writer as body emission.
use llvmkit_ir::{IrBuilder, IrResult, Linkage, Module};

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("position").expect("create test module");
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let signature = ir.function_type_no_parameters(ir.void_type())?;
    key.globals()
        .add_function_dyn("g", signature, Linkage::External)?;
    builder.ret_void()?;
    Ok(())
}
