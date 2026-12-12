use llvmkit_ir::{IrResult, IrStruct, Linkage, module_new};

#[derive(IrStruct)]
pub struct Record {
    pub count: i32,
    pub offset: i64,
}

fn main() -> IrResult<()> {
    let mut module = module_new!("record")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<i64, (), _>("increment", Linkage::External)?;
    let view = ir.resolve(function)?;
    let entry = view.append_basic_block(&mut key, "entry")?;
    let builder = view.builder(&mut key).position_at_end(entry)?;
    let record = builder.typed_alloca::<Record, _>("")?;
    let offset = builder.field_gep::<_, _, 1, _>(record, "")?;
    builder.typed_store(ir.i64_type().const_int(0), offset)?;
    let old = builder.typed_load(offset, "")?;
    let next = builder.int_add(old, 4i64, "")?;
    builder.typed_store(builder.resolve(next)?, offset)?;
    builder.ret(next)?;
    print!("{}", module.verify()?);
    Ok(())
}
