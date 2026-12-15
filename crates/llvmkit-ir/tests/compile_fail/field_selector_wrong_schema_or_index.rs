//! A field selector names its declared schema and a real field of that schema.

use llvmkit_ir::{FieldSelector, IrStruct};

#[derive(IrStruct)]
struct Record {
    count: i32,
    offset: i64,
}

#[derive(IrStruct)]
struct Other {
    count: i32,
    offset: i64,
}

fn select_offset(_: FieldSelector<Record, 1>) {}

fn main() {
    select_offset(OtherFields::OFFSET);
    let _ = FieldSelector::<Record, 7>::at();
}
