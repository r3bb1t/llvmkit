//! LLVM Function::iterator follows a borrowed body. llvmkit deliberately
//! requires admission before taking a fresh snapshot through a long-lived
//! unscoped handle.

use llvmkit_ir::{Dyn, FunctionValue, FunctionView, ModuleBrand, ReadOnly};

fn use_value<B: ModuleBrand>(function: FunctionValue<'_, Dyn, B, ReadOnly>) {
    for _block in function {}
}

fn use_view<B: ModuleBrand>(function: FunctionView<'_, B>) {
    for _block in function {}
}

fn main() {}
