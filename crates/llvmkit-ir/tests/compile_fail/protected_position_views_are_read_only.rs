//! llvmkit-specific boundary. An observed value must not escape with the
//! builder's internal mutation authority.

use llvmkit_ir::{
    Dyn, DynBrand, IntValue, IntValueId, IrBuilder, IrResult, NoFolder, PositionedAtEnd,
};

fn view(
    builder: &mut IrBuilder<'_, '_, DynBrand, NoFolder, PositionedAtEnd, Dyn>,
    value: IntValueId<i32, DynBrand>,
) -> IrResult<()> {
    builder.with_position(|position| {
        let _: IntValue<'_, i32, DynBrand> = position.resolve(value).expect("live ID");
        Ok(())
    })
}

fn main() {}
