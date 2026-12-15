use llvmkit_ir::{IrResult, IrStruct, Linkage, Module};

#[derive(IrStruct)]
struct Record {
    count: i32,
    offset: i64,
}

fn main() -> IrResult<()> {
    let count = std::env::args()
        .nth(1)
        .and_then(|argument| argument.parse().ok())
        .unwrap_or(3);
    let sample = Record { count, offset: 0 };
    let mut module = Module::dynamic("record-loop")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i64, (), _>("f", Linkage::External)?;
    let function = ir.resolve(function)?;
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let mut builder = function.builder(&mut layout).try_position_at_end(entry)?;
    let result = builder.with_position(|emit| {
        let schema = emit.admit_alloca::<Record>()?;
        let record = emit.alloca(schema)?;
        let offset = emit.field_gep(record, RecordFields::OFFSET)?;
        emit.store(sample.offset, offset)?;
        for _ in 0..sample.count {
            let old = emit.load(offset)?;
            let next = emit.int_add(old, 4i64, "")?;
            emit.store(next, offset)?;
        }
        Ok(emit.load(offset)?.id())
    })?;
    builder.ret(ir.resolve(result)?.erase_nominal())?;
    print!("{}", module.verify()?);
    Ok(())
}
