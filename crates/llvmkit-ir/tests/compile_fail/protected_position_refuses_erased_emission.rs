//! llvmkit-specific plug for the ordinary parser's erased forward-value path.
//! LLVM's underlying invariant is `Verifier::verifyDominatesUse`.

use llvmkit_ir::{Dyn, DynBrand, IcmpFlags, IntPredicate, IrBuilder, IrResult, NoFolder, PositionedAtEnd, ValueId};

fn emit(
    builder: &mut IrBuilder<'_, '_, DynBrand, NoFolder, PositionedAtEnd, Dyn>,
    value: ValueId<DynBrand>,
) -> IrResult<()> {
    builder.with_position(|position| {
        position.int_cmp_erased(IntPredicate::Eq, value, value, IcmpFlags::new(), "compare")?;
        Ok(())
    })
}

fn main() {}
