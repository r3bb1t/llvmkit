//! Export Rust functions for optimized LLVM IR inspection. No ABI or FFI tricks.
#![forbid(unsafe_code)]
use llvmkit_ir::{DynBrand as B, IntValueId, ValueId};
use precision::{Identity, InstructionId};

#[inline(never)]
pub fn erased(a: ValueId<B>, b: ValueId<B>) -> bool {
    a == b
}
#[inline(never)]
pub fn integer(a: IntValueId<i32, B>, b: IntValueId<i32, B>) -> bool {
    a == b
}
#[inline(never)]
pub fn key(a: Identity<B>, b: Identity<B>) -> bool {
    a == b
}
#[inline(never)]
pub fn instruction(a: InstructionId<B>, b: InstructionId<B>) -> bool {
    a == b
}

fn bind<T: Copy>(x: T, y: T) -> impl Fn() -> (T, T) {
    move || (x, y)
}
#[inline(never)]
pub fn projected(a: IntValueId<i32, B>, b: IntValueId<i32, B>) -> bool {
    let pair = bind(a, b);
    let (x, y) = pair();
    x == y
}
