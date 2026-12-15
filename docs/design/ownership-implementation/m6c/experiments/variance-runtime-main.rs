// Append to archived prior-variance/probe.rs. Its downstream lint allowance
// applies only to the fixture with two distinct associated field lists.
fn main() -> llvmkit_ir::IrResult<()> {
    use llvmkit_ir::{IrBuilder, Linkage, NoFolder, module_new};

    let mut m = module_new!("variance")?;
    let mut layout = m.layout_token();
    let ir = layout.module();
    let original = layout.types().get_or_insert_struct_of::<General>()?;
    let retagged: StructOf<'_, Specific, _> = original;
    let f = layout.globals().add_typed_function::<i64, (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::with_folder(&mut layout, NoFolder).position_at_end(entry)?;
    let aggregate = builder.struct_poison(retagged);
    let _ = builder.read_field::<Specific, 1, _>(aggregate, "field")?;
    Ok(())
}
