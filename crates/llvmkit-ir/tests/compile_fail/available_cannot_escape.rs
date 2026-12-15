//! llvmkit-specific D2 and D10 lock for the lifetime of an insertion position.
use llvmkit_ir::{
    Available, AvailableAddress, ConstantFolder, Dyn, DynBrand, IntValueId, IrBuilder, IrResult,
    PositionedAtEnd, SpaceDyn, StackSchema, TypedPointerValueId,
};

fn escape<'context>(
    builder: &mut IrBuilder<'_, 'context, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
    id: IntValueId<i32, DynBrand>,
) -> IrResult<Available<'context, IntValueId<i32, DynBrand>>> {
    builder.with_position(|position| position.available_value(id))
}

fn escape_address<'context>(
    builder: &mut IrBuilder<'_, 'context, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
    id: TypedPointerValueId<i32, SpaceDyn, DynBrand>,
) -> IrResult<AvailableAddress<'context, i32, SpaceDyn, DynBrand>> {
    builder.with_position(|position| position.admit_memory_address(id))
}

fn escape_stack_schema<'context>(
    builder: &mut IrBuilder<'_, 'context, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
) -> IrResult<StackSchema<'context, i32, DynBrand>> {
    builder.with_position(|position| position.admit_alloca::<i32>())
}

fn main() {}
