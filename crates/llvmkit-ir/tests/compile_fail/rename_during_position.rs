//! llvmkit-specific. LLVM Value::setName has no layout loan. A retained
//! local handle cannot rename through a live positioned writer (E0499).
use llvmkit_ir::{IrBuilder, Linkage, Module};

fn main() -> llvmkit_ir::IrResult<()> {
    let mut module = Module::dynamic("rename").expect("create test module");
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.resolve(f)?;
    let (param,) = view.params();
    let entry = view.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    param.set_name(&mut key, "renamed")?;
    builder.ret(param)?;
    Ok(())
}
