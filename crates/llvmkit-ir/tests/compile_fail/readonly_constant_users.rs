//! llvmkit-specific. LLVM ConstantArray::get and ConstantVector::get can
//! insert reverse uses. A provider may hold an analysis of those very uses.
use llvmkit_ir::{DynBrand, FunctionView, IrResult, ModuleView};

fn module_analysis(
    module: ModuleView<'_, DynBrand>,
    writer: llvmkit_ir::ConstantWriter<'_, '_, DynBrand>,
) -> IrResult<()> {
    module
        .array_type_n::<i32, 2>()
        .const_array(writer, [1i32, 2i32])?;
    Ok(())
}

fn function_analysis(
    function: FunctionView<'_, DynBrand>,
    writer: llvmkit_ir::ConstantWriter<'_, '_, DynBrand>,
) -> IrResult<()> {
    function
        .module()
        .array_type_n::<i32, 2>()
        .const_array(writer, [1i32, 2i32])?;
    Ok(())
}

fn main() {}
