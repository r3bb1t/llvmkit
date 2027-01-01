//! Machine-checked representation probes, not a C ABI.
#![forbid(unsafe_code)]
use surface::*;
#[inline(never)]
pub fn unchanged(p: Pointer<Opaque, ()>) -> Pointer<Opaque, ()> {
    p
}
#[inline(never)]
pub fn project(p: Pointer<Opaque, ()>) -> Pointer<I<64>, ()> {
    p.interpret::<i64>()
}
#[inline(never)]
pub fn retain(p: Pointer<I<64>, ()>) -> PointerId<I<64>, 0> {
    p.id()
}
#[inline(never)]
pub fn discover(p: Pointer<Opaque, ()>, n: u32) -> Result<IntAccess<(), 0>, Error> {
    p.interpret_integer(n)
}
#[inline(never)]
pub fn compare(x: IntValue<Same<'_>, ()>) -> u32 {
    x.bits()
}
