//! Observe the repository's real builders. This does not execute the generated IR.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    DataLayout, FieldSelector, IrField, IrResult, IrStruct, Linkage, Module, StructSchema,
    ValueTrackingQuery, compute_known_bits,
};

#[derive(IrStruct)]
pub struct Ordinary {
    pub count: i32,
    pub offset: i64,
}

#[derive(IrStruct)]
#[llvmkit(packed)]
pub struct Packed {
    pub count: i32,
    pub offset: i64,
}

fn observe<S>(layout: &str, scoped: bool, selector: FieldSelector<S, 1>) -> IrResult<()>
where
    S: StructSchema<Fields = (i32, i64)> + IrField,
{
    let mut module = Module::dynamic("field-alignment")?;
    let mut key = module.layout_token();
    key.set_data_layout(DataLayout::parse(layout)?)?;
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<i64, (), _>("f", Linkage::External)?;
    let function = ir.resolve(function)?;
    let entry = function.append_basic_block(&mut key, "entry")?;
    let mut builder = function.builder(&mut key).try_position_at_end(entry)?;
    let field = if scoped {
        let (field, result) = builder.with_position(|emit| {
            let schema = emit.admit_alloca::<S>()?;
            let base = emit.alloca(schema)?;
            let address = emit.field_gep(base, selector)?;
            emit.store(7i64, address)?;
            Ok((address.id(), emit.load(address)?.id()))
        })?;
        builder.ret(ir.resolve(result)?.erase_nominal())?;
        field
    } else {
        let base = builder.typed_alloca::<S, _>("")?;
        let address = builder.field_gep(base.id(), selector, "")?.id();
        builder.typed_store(7i64, address)?;
        let result = builder.typed_load(address, "")?;
        builder.ret(result.erase_nominal())?;
        address
    };
    let dl = ir.data_layout();
    let pointer = ir.resolve(field)?.as_pointer_value();
    let bits = compute_known_bits(pointer.as_erased(), &ValueTrackingQuery::new(&dl))?;
    let verified = module.verify()?;
    println!("{} scoped={scoped} {layout}", S::NAME);
    println!("field address bits {bits}");
    println!("{verified}");
    Ok(())
}

fn main() -> IrResult<()> {
    for layout in [
        "e-p:64:64-i32:32-i64:64-a:0:64",
        "e-p:64:64-i32:32-i64:32:64-a:0:64",
    ] {
        for scoped in [false, true] {
            observe(layout, scoped, OrdinaryFields::OFFSET)?;
            observe(layout, scoped, PackedFields::OFFSET)?;
        }
    }
    Ok(())
}
