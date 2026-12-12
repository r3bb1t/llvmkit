//! llvmkit-specific boundary for explicit value categorization.

use llvmkit_ir::{Dyn, DynBrand, IrBuilder, IrResult, NoFolder, PositionedAtEnd, ValueId};

fn take(
    builder: &mut IrBuilder<'_, '_, DynBrand, NoFolder, PositionedAtEnd, Dyn>,
    value: ValueId<DynBrand>,
) -> IrResult<()> {
    builder.with_position(|position| {
        position.available_value(value)?;
        Ok(())
    })
}

fn main() {}
