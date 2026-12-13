//! llvmkit-specific. A retained function handle is not an edit loan.
//! A positioned builder excludes a second use of its layout authority.
use llvmkit_ir::{IrBuilder, IrResult, Linkage, Module};

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("body").expect("create test module");
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let handle = ir.resolve(function)?;
    let entry = handle.append_basic_block(&mut layout, "entry")?;
    let writer = IrBuilder::at_end(&mut layout, entry)?;
    handle.append_basic_block(&mut layout, "late")?;
    writer.ret_void()?;
    Ok(())
}
