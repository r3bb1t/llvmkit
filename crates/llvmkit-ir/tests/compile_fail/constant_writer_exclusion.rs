//! llvmkit-specific exclusion for llvm/lib/IR/Constants.cpp ConstantArray::get.
//! Neither a positioned builder nor an element callback may mint another writer.
use llvmkit_ir::{IrBuilder, IrResult, Linkage, Module};

fn positioned() -> IrResult<()> {
    let mut owner = Module::dynamic("positioned").expect("create test module");
    let mut key = owner.layout_token();
    let ir = key.module();
    let ty = ir.array_type_n::<i32, 1>();
    let function = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let block = ir
        .resolve(function)?
        .append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, block)?;
    ty.const_array(key.constants(), [7_i32])?;
    builder.ret_void()?;
    Ok(())
}

fn callback() -> IrResult<()> {
    let mut owner = Module::dynamic("callback").expect("create test module");
    let mut key = owner.layout_token();
    let ty = key.module().array_type_n::<i32, 1>();
    let mut writer = key.constants();
    ty.const_array(
        writer.reborrow(),
        std::iter::once_with(|| {
            ty.const_array(writer.reborrow(), [7_i32]).expect("nested");
            9_i32
        }),
    )?;
    Ok(())
}

fn finish_with_live_constant_writer() -> IrResult<()> {
    let mut owner = Module::dynamic("body").expect("create test module");
    let mut key = owner.layout_token();
    let ir = key.module();
    let id = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let function = ir.resolve(id)?.as_function().as_dyn();
    let llvmkit_ir::FunctionWriters { body, mut operands } = key.into_function_body(function)?;
    let writer = operands.constants();
    let _key = body.finish(operands)?;
    ir.array_type_n::<i32, 1>().const_array(writer, [7_i32])?;
    Ok(())
}

fn finish_with_live_builder() -> IrResult<()> {
    let mut owner = Module::dynamic("body").expect("create test module");
    let mut key = owner.layout_token();
    let ir = key.module();
    let id = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let function = ir.resolve(id)?.as_function().as_dyn();
    let llvmkit_ir::FunctionWriters { mut body, operands } = key.into_function_body(function)?;
    let mut writers = body.writers();
    let entry = writers.declarations.append("entry")?;
    let builder = writers.emission.at_end(entry)?;
    let _key = body.finish(operands)?;
    builder.ret_void()?;
    Ok(())
}

fn main() {}
