//! llvmkit-specific compile-fail (D7): the typed `build` assumes common ownership,
//! which is sound only for view handles — two live views of a `UniqueBrand`
//! brand borrow the same module. A storable id outlives its module, and a
//! brand is issued again once its module drops, so an id is no `FieldArg`
//! (`E0277`); `try_build` takes ids and refuses a stale one
//! (`derived_struct_schema.rs::a_stale_id_is_refused_by_try_build`). No
//! upstream counterpart: LLVM's `Module` has no brand.

use llvmkit_ir::{IrBuilder, IrError, IrStruct, Linkage, NoFolder, module_new};

#[derive(IrStruct)]
struct Point {
    x: i32,
    y: i32,
}

fn main() -> Result<(), IrError> {
    let mut module = module_new!("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<Point, (i32,), _>("make", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (x,) = m.resolve(f)?.params();
    let point = key.types().get_or_insert_struct_of::<Point>()?;
    let _ = point.build(&b, x.id(), 7_i32, "p");
    Ok(())
}
