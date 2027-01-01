//! Could a single associated output family infer the closure's return shape?
#![forbid(unsafe_code)]
use std::marker::PhantomData;
struct Parent<'a>(PhantomData<fn(&'a ()) -> &'a ()>);
trait Family {
    type Output<'a>;
}
struct Direct;
impl Family for Direct {
    type Output<'a> = Parent<'a>;
}
struct Checked;
impl Family for Checked {
    type Output<'a> = Result<Parent<'a>, ()>;
}
fn run<F: Family>(f: impl for<'a> FnOnce(Parent<'a>) -> F::Output<'a>) {
    let _ = f(Parent(PhantomData));
}
fn main() {
    run::<Direct>(|p| p);
    run::<Checked>(|p| Ok(p));
    #[cfg(infer_family)]
    run(|p| p);
    #[cfg(infer_checked)]
    run(|p| Ok(p));
}
