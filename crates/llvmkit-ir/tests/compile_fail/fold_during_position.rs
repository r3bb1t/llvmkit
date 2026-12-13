//! llvmkit-specific. LLVM ConstantFolder::FoldInsertValue can add reverse
//! uses. Direct folds need a layout loan even with an active builder.
use llvmkit_ir::{
    ConstantFolder, IrBuilder, IrBuilderFolder, IrResult, Linkage, Module,
    constant_fold_insert_value_instruction,
};

fn main() -> IrResult<()> {
    let mut owner = Module::dynamic("folder").expect("create test module");
    let mut key = owner.layout_token();
    let ir = key.module();
    let array = ir
        .array_type_n::<i32, 2>()
        .const_array(key.constants(), [1_i32, 2_i32])?;
    let value = ir.i32_type().const_int(3_i32);
    let id = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(id)?.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    ConstantFolder.fold_insert_value_dyn(
        key.fold_writer(),
        array.as_erased(),
        value.as_erased(),
        &[0],
    )?;
    constant_fold_insert_value_instruction(
        &mut key,
        array.as_constant(),
        value.as_constant(),
        &[0],
    )?;
    builder.ret_void()?;
    Ok(())
}
