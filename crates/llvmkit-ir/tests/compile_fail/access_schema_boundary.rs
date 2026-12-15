//! llvmkit-specific. LLVM's opaque pointers have no Rust access-schema
//! evidence. Asserted, unknown, and admitted addresses have distinct roles.

use llvmkit_ir::{
    DynBrand, IntoPointerValue, IrBuilder, IrBuilderFolder, IrError, IrStruct, Linkage, Module,
    PointerValue, PositionedAtEnd, Ptr, Space, SpaceDyn, TypedPointerValue, TypedPointerValueId,
};

#[derive(IrStruct)]
struct Left {
    value: i64,
}

fn assert_id(
    pointer: PointerValue<'_, SpaceDyn, DynBrand>,
) -> TypedPointerValueId<i64, SpaceDyn, DynBrand> {
    pointer.with_pointee::<i64>().id()
}

fn implicit_erasure(
    pointer: TypedPointerValueId<i64, SpaceDyn, DynBrand>,
) -> impl IntoPointerValue<'static, DynBrand> {
    pointer
}

struct CustomFolder;
impl<'ctx> IrBuilderFolder<'ctx, DynBrand> for CustomFolder {}

fn custom_folder_cannot_mint_projected_schema<'ctx>(
    b: &IrBuilder<'_, 'ctx, DynBrand, CustomFolder, PositionedAtEnd, ()>,
    base: TypedPointerValue<'ctx, Left, SpaceDyn, DynBrand>,
) {
    let _ = b.field_gep(base, LeftFields::VALUE, "");
}

fn main() -> Result<(), IrError> {
    let mut module = Module::dynamic("schema")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let f = ir.resolve(f)?;
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let b = f.builder(&mut layout).try_position_at_end(entry)?;
    let unknown = b.alloca(ir.i64_type(), "")?;
    let _ = b.typed_load::<i64, _, _>(unknown, "");
    let storage = b.typed_alloca::<Ptr<3>, _>("")?;
    let _: TypedPointerValue<'_, Left, Space<3>, DynBrand> = b.typed_load(storage, "")?;
    Ok(())
}
