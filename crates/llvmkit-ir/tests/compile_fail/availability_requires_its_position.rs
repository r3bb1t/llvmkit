//! llvmkit-specific D4 and D10 lock. LLVM checks operand uses at verification.
use llvmkit_ir::{ConstantFolder, Dyn, DynBrand, IntValueId, IrBuilder, IrResult, PositionedAtEnd};

fn cross<'context>(
    first: &mut IrBuilder<'_, 'context, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
    second: &mut IrBuilder<'_, 'context, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
    id: IntValueId<i32, DynBrand>,
) -> IrResult<()> {
    first.with_position(|first| {
        let value = first.available_value(id)?;
        second.with_position(|second| {
            second.int_add(value, value, "wrong-position")?;
            Ok(())
        })
    })
}

fn main() {}
