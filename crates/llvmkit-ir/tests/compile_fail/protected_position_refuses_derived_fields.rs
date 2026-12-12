//! llvmkit-specific. LLVM's insertvalue and extractvalue have no protected
//! position typestate. A derived schema must not expose those emitters here.

use llvmkit_ir::{Dyn, DynBrand, IrBuilder, IrResult, IrStruct, NoFolder, PositionedAtEnd, StructOf};

#[derive(IrStruct)]
struct Point {
    x: i32,
}

fn emit<'ctx>(
    builder: &mut IrBuilder<'_, 'ctx, DynBrand, NoFolder, PositionedAtEnd, Dyn>,
    schema: StructOf<'ctx, Point, DynBrand>,
    point: PointValue<'ctx, DynBrand>,
) -> IrResult<()> {
    builder.with_position(|position| {
        schema.try_build(position, 1_i32, "point")?;
        point.try_x(position)?;
        Ok(())
    })
}

fn main() {}
