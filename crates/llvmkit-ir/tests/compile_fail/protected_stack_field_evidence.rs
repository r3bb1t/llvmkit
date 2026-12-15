//! llvmkit-specific. An admitted memory address does not establish a
//! stack-derived field path, and the stack proof cannot leave its writer.

use llvmkit_ir::{
    AvailableAddress, ConstantFolder, Dyn, DynBrand, IrBuilder, IrResult, IrStruct,
    PositionedAtEnd, SpaceDyn, StackAddress, TypedPointerValueId,
};

#[derive(IrStruct)]
struct Record {
    offset: i64,
}

fn readmitted_address_is_not_stack_evidence(
    builder: &mut IrBuilder<'_, '_, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
    id: TypedPointerValueId<Record, SpaceDyn, DynBrand>,
) -> IrResult<()> {
    builder.with_position(|emit| {
        let address = emit.admit_memory_address(id)?;
        emit.field_gep(address, RecordFields::OFFSET)?;
        Ok(())
    })
}

fn escape<'ctx>(
    builder: &mut IrBuilder<'_, 'ctx, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
) -> IrResult<StackAddress<'ctx, i64, SpaceDyn, DynBrand>> {
    builder.with_position(|emit| {
        let schema = emit.admit_alloca::<Record>()?;
        Ok(emit.field_gep(emit.alloca(schema)?, RecordFields::OFFSET)?)
    })
}

struct Convertible<'point>(AvailableAddress<'point, i64, SpaceDyn, DynBrand>);

impl<'point> From<Convertible<'point>> for AvailableAddress<'point, i64, SpaceDyn, DynBrand> {
    fn from(value: Convertible<'point>) -> Self {
        value.0
    }
}

fn cannot_run_a_conversion_inside_load(
    builder: &mut IrBuilder<'_, '_, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
    id: TypedPointerValueId<i64, SpaceDyn, DynBrand>,
) -> IrResult<()> {
    builder.with_position(|emit| {
        let address = emit.admit_memory_address(id)?;
        emit.load(Convertible(address))?;
        Ok(())
    })
}

fn cannot_store_a_literal_of_the_wrong_width(
    builder: &mut IrBuilder<'_, '_, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
) -> IrResult<()> {
    builder.with_position(|emit| {
        let schema = emit.admit_alloca::<i64>()?;
        let address = emit.alloca(schema)?;
        emit.store(0i32, address)?;
        Ok(())
    })
}

fn main() {}
