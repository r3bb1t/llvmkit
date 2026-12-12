//! llvmkit-specific D4 lock for typed integer operands at a protected position.
use llvmkit_ir::{ConstantFolder, Dyn, DynBrand, IntValueId, IrBuilder, IrResult, PositionedAtEnd};

fn mix<'context>(
    builder: &mut IrBuilder<'_, 'context, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
    integer: IntValueId<i32, DynBrand>,
    flag: IntValueId<bool, DynBrand>,
) -> IrResult<()> {
    builder.with_position(|position| {
        let integer = position.admit(integer)?;
        let flag = position.admit(flag)?;
        position.int_add(integer, flag, "width-mismatch")?;
        Ok(())
    })
}

fn main() {}
