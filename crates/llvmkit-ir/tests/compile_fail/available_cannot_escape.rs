//! llvmkit-specific D2 and D10 lock for the lifetime of an insertion position.
use llvmkit_ir::{
    Available, ConstantFolder, Dyn, DynBrand, IntValueId, IrBuilder, IrResult, PositionedAtEnd,
};

fn escape<'context>(
    builder: &mut IrBuilder<'_, 'context, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
    id: IntValueId<i32, DynBrand>,
) -> IrResult<Available<'context, IntValueId<i32, DynBrand>>> {
    builder.with_position(|position| position.available_value(id))
}

fn main() {}
