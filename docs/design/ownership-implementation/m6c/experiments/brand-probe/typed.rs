//! Compile-only control for D13. Keep the label inside llvmkit's own
//! definitions. This checks access and emission, not storage creation.
#![forbid(unsafe_code)]
use llvmkit_ir::{BlockId, IntValueId, IrBuilder, IrResult, Module, ModuleBrand, UniqueBrand};
use std::marker::PhantomData;

pub struct Reusable<R>(PhantomData<fn(R) -> R>);
impl<R: UniqueBrand> ModuleBrand for Reusable<R> {}

pub fn use_saved<L: UniqueBrand, R: UniqueBrand>(
    module: &mut Module<Reusable<L>>,
    block: BlockId<i64, Reusable<L>>,
    saved: IntValueId<i64, Reusable<L>>,
    _other_block: BlockId<i64, Reusable<R>>,
    _other: IntValueId<i64, Reusable<R>>,
) -> IrResult<IntValueId<i64, Reusable<L>>> {
    module.resolve(saved)?;
    let mut layout = module.layout_token();
    let mut writer = IrBuilder::new_for::<i64>(&mut layout).position_at_end_dyn(block)?;
    writer.with_position(|here| {
        let value = here.available_value(saved)?;
        Ok(here.int_add(value, value)?.id())
    })
}
