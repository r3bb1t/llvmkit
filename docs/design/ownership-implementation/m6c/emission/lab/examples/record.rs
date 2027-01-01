//! This is the private operation layer, outside the trusted issuing module.
#![forbid(unsafe_code)]
mod typed;
use emission::make_guard;
use std::panic::{AssertUnwindSafe, catch_unwind};
use typed::*;

impl<'v> Block<'v, '_> {
    fn load(&mut self, address: Address<'v>) -> Word<'v> {
        self.emit(Expression::Load(address))
    }
    fn int_add(&mut self, x: Word<'v>, y: Word<'v>) -> Word<'v> {
        self.emit(Expression::Add(x, y))
    }
    fn int_mul(&mut self, x: Word<'v>, y: Word<'v>) -> Word<'v> {
        self.emit(Expression::Mul(x, y))
    }
}
fn advance<'v>(e: &mut Block<'v, '_>, offset: Address<'v>) -> Word<'v> {
    let old = e.load(offset);
    let next = e.int_add(old, e.number(4));
    e.store(next, offset);
    next
}
fn main() {
    let mut body = Body::default();
    make_guard!(point);
    let mut entry = body.open(point).unwrap();
    let offset = entry.offset();
    let two = entry.int_add(entry.number(1), entry.number(1));
    assert_eq!(entry.len(), 0);
    let next = advance(&mut entry, offset);
    let interrupted = catch_unwind(AssertUnwindSafe(|| {
        entry.int_mul(next, two);
        panic!("application failure between complete rows")
    }));
    assert!(interrupted.is_err());
    assert_eq!(entry.len(), 4);
    let both = entry.int_add(next, next);
    let ir = entry.ret(both).ir();
    assert!(ir.contains("%w3 = mul i64 %w1, 2"));
    assert!(ir.contains("add i64 %w1, %w1"));
    make_guard!(retry);
    assert!(body.open(retry).is_none());
    println!("; case typed\n{ir}");
}
