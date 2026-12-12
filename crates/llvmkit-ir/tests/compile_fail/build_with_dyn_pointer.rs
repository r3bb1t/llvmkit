//! llvmkit-specific compile-fail (D3, D10): a `Ptr` field is a pointer in
//! address space 0, and the typed `build` infers the space — so
//! its argument must be an address-space-0 pointer by type. A `SpaceDyn`
//! pointer (address space known only at run time) is no `FieldArg` for it
//! (`E0277`); `PointerValue::try_from` narrows it first. No upstream counterpart:
//! `IRBuilderBase::CreateInsertValue` takes any `Value *`.

use llvmkit_ir::{IrBuilder, IrError, IrStruct, Linkage, NoFolder, Ptr, module_new};

#[derive(IrStruct)]
struct Node {
    next: Ptr,
}

fn main() -> Result<(), IrError> {
    let mut module = module_new!("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<Node, (), _>("make", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let slot = m.resolve(b.alloca(m.i32_type(), "slot")?)?;
    let node = key.types().get_or_insert_struct_of::<Node>()?;
    let _ = node.build(&b, slot, "n");
    Ok(())
}
