//! llvmkit-specific D8 guarantee. Narrowing a discovered function's return
//! marker cannot change the capability of its view.

use llvmkit_ir::{Dyn, FunctionValue, IrResult, ModuleBrand, Mutable, ReadOnly};

fn mutable_after_narrowing<B: ModuleBrand>(
    function: FunctionValue<'_, Dyn, B, ReadOnly>,
) -> IrResult<FunctionValue<'_, i32, B, Mutable>> {
    function.with_return_marker::<i32>()
}

fn main() {}
