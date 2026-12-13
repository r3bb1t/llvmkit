//! llvmkit-specific. A positioned builder excludes a second writer that
//! could redefine an identified type or resolve a pending constant user.
use llvmkit_ir::{IrBuilder, IrResult, Linkage, Module};

fn example() -> IrResult<()> {
    let mut owner = Module::dynamic("positioned").expect("create test module");
    let mut layout = owner.layout_token();
    let ir = layout.module();
    let integer = ir.i32_type();
    let opaque = layout.types().opaque_struct("Element")?;
    let pending = layout
        .constants()
        .forward_ref_value_placeholder(integer.as_type())?;
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    layout
        .types()
        .set_struct_body(opaque, [integer.as_type()], false)?;
    pending.replace_all_uses_with(&mut layout, integer.const_zero().as_erased())?;
    builder.ret_void()?;
    Ok(())
}

fn main() {}

fn nested_resolution() -> IrResult<()> {
    let mut owner = Module::dynamic("body").expect("create test module");
    let mut layout = owner.layout_token();
    let ir = layout.module();
    let ty = ir.i32_type();
    let id = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let function = ir.resolve(id)?.as_function().as_dyn();
    let llvmkit_ir::FunctionWriters {
        mut body,
        mut operands,
    } = layout.into_function_body(function)?;
    let mut writers = body.writers();
    let entry = writers.declarations.append("entry")?;
    let mut builder = writers.emission.at_end(entry)?;
    let pending = operands
        .constants()
        .forward_ref_value_placeholder(ty.as_type())?;
    let first = pending.as_constant();
    ir.array_type_n::<i32, 2>().const_array(
        operands.constants(),
        std::iter::once(first).chain(std::iter::once_with(|| {
            operands
                .resolve_at_end(&mut builder, pending, ty.const_zero().as_erased())
                .expect("resolve");
            ty.const_int(1_i32).as_constant()
        })),
    )?;
    Ok(())
}
