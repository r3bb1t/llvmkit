//! Deliberately bad library controls. Never linked into the model.
#![forbid(unsafe_code)]
use std::cell::RefCell;

#[inline(never)]
fn indexed(input: &[i32], n: usize) -> i32 {
    input[n]
}
#[inline(never)]
pub fn indirect_index(input: &[i32], n: usize) -> i32 {
    indexed(input, n)
}
#[inline(never)]
pub fn admitted(input: &[i32], n: usize) -> Option<i32> {
    input.get(n).copied()?.checked_add(1)
}
#[inline(never)]
pub fn overflow(n: usize) -> usize {
    n + 1
}
#[inline(never)]
pub fn divide(n: i32, d: i32) -> i32 {
    n / d
}
#[inline(never)]
pub fn reborrow(x: &RefCell<i32>) -> i32 {
    *x.borrow()
}
#[inline(never)]
pub fn capacity(n: usize) -> Vec<u8> {
    Vec::with_capacity(n)
}
#[inline(never)]
pub fn push(v: &mut Vec<u8>, n: u8) {
    v.push(n);
}
#[inline(never)]
pub fn callback(f: fn() -> i32) -> i32 {
    f()
}
#[inline(never)]
pub fn conversion(n: u64) -> u8 {
    u8::try_from(n).expect("narrow")
}
#[inline(never)]
pub fn hidden(n: Option<u32>) -> u32 {
    n.unwrap()
}
#[inline(never)]
pub fn assertion(ok: bool) {
    debug_assert!(ok);
}
#[inline(never)]
pub fn contradicted(n: usize) -> usize {
    if n > 10 {
        unreachable!("unproven caller restriction");
    }
    n
}
#[inline(never)]
pub fn deliberate() {
    panic!("control");
}
struct Cleanup<'a>(&'a RefCell<i32>);
impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        *self.0.borrow_mut() = 0;
    }
}
#[inline(never)]
pub fn destructor(x: &RefCell<i32>) {
    drop(Cleanup(x));
}
#[inline(never)]
pub fn proven(n: usize) -> usize {
    if n == usize::MAX { n } else { n + 1 }
}
