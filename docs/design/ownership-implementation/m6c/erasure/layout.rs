//! Type layout only, never a Rust ABI contract. Sources in UPSTREAM.md.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    DynBrand as B, IntValue, IntValueId, Mutable, PointerValueId, SpaceDyn, Type, Use, Value,
    ValueId,
};
use precision::arguments::{Binding, Formal, Number};
use precision::{Identity, InstructionId, Occurrence};
use std::mem::{align_of, size_of};
pub enum Mixed {
    Integer(IntValueId<i32, B>),
    Address(PointerValueId<SpaceDyn, B>),
}
fn show<T>(name: &str) {
    println!("{name} size={} align={}", size_of::<T>(), align_of::<T>());
}
fn main() {
    show::<ValueId<B>>("ValueId");
    show::<IntValueId<i32, B>>("IntValueId");
    show::<Identity<B>>("Identity");
    show::<InstructionId<B>>("InstructionId");
    show::<Mixed>("Mixed");
    show::<Value<'static, B>>("Value");
    show::<Type<'static, B>>("Type");
    show::<IntValue<'static, i32, B>>("IntValue");
    show::<Use<'static, B>>("Use");
    show::<Occurrence<'static, B, Mutable>>("Occurrence");
    show::<Formal<'static, B>>("Formal");
    show::<Binding<Number<'static, B>>>("Binding");
    show::<roots::WidthPair>("WidthPair");
}
