//! Independent consumer. No knowledge of the application's contexts.
#![forbid(unsafe_code)]
use ir::{Admission, Emitter, Error, Id, Int, root::OwnedFunction};
pub type Function = OwnedFunction<fn(i64, i64) -> i64>;
pub fn open() -> Result<Function, Error> {
    Function::new("same")
}

pub fn operands(function: &mut Function) -> (Id<i64>, Id<i64>) {
    function.visit(|b| {
        let (x, y) = b.params();
        (b.id(x), b.id(y))
    })
}

pub fn add<P>(mut e: Emitter<'_, P>, x: Int<P>, y: Int<P>) -> Int<P> {
    e.int_add(x, y)
}

// A fully ordinary dynamic call. Both inputs are independently supplied.
pub fn checked_add(f: &mut Function, x: &Id<i64>, y: &Id<i64>) -> Result<Id<i64>, Admission> {
    batch(f, x, y, 1)
}
pub fn batch(f: &mut Function, x: &Id<i64>, y: &Id<i64>, n: usize) -> Result<Id<i64>, Admission> {
    f.visit(|b| {
        let mut value = b.admit(x)?;
        let delta = b.admit(y)?;
        for _ in 0..n {
            value = add(b.emitter(), value, delta);
        }
        Ok(b.id(value))
    })
}
