//! llvmkit-specific. LLVM Value::replaceAllUsesWith has no layout loan.
//! A writer with a live insertion point excludes operand rewrites (E0499).
use llvmkit_ir::{IrBuilder, Linkage, Module, iter::BlockCursor};

fn main() -> llvmkit_ir::IrResult<()> {
    let mut module = Module::dynamic("rewrite").expect("create test module");
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let view = ir.resolve(f)?;
    let (param,) = view.params();
    let entry = view.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let id = builder.int_add(param, 1i32, "first")?;
    let (inst, cursor) = BlockCursor::at_start(builder.into_insert_block())
        .step()
        .unwrap();
    let mut writer = IrBuilder::at_end(&mut key, cursor.into_block())?;
    writer.with_position(|position| {
        let local = position.available_value(id)?;
        inst.replace_all_uses_with(&mut key, param)?;
        position.int_add(local, 1i32, "next")?;
        Ok(())
    })
}
