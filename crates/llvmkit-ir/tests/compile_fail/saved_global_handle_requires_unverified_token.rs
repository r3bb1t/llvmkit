//! An editor keeps the authoring loan alive until the last setter.
use llvmkit_ir::{IrResult, Linkage, Module};

fn main() -> IrResult<()> {
    let mut module = Module::dynamic("saved-global").expect("create test module");
    let mut layout = module.layout_token();
    let id = layout.globals().add_global("g", 0i32)?;
    let mut global = layout.globals().edit_global(id)?;
    let _verified = module.verify()?;
    global.set_linkage(Linkage::Internal)?;
    Ok(())
}
