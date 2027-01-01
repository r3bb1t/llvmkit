#![forbid(unsafe_code)]
use refine::*;
fn numeric<P>(b: &mut impl IntegerOps<P>, x: Int<P>) -> Int<P> {
    #[cfg(reveal)]
    b.emitter();
    #[cfg(non_integer)]
    b.fneg(x);
    #[cfg(memory)]
    b.store(x, x);
    #[cfg(terminator)]
    b.ret(x);
    b.int_add(x, x)
}
fn concrete<P>(mut b: Emitter<'_, P>, x: Int<P>) -> Int<P> {
    #[cfg(early_ret)]
    b.ret(x);
    #[cfg(reopen)]
    b.entry();
    numeric(&mut b, x)
}
fn main() {
    let mut storage = Storage::default();
    let mut cx = Context::try_current().unwrap();
    let f = storage
        .module()
        .unwrap()
        .add_function::<fn(i64) -> i64>("a")
        .unwrap();
    let mut b = f.entry(&mut cx);
    let (x,) = b.params();
    #[cfg(bad_literal)]
    b.int_add(x, 4i32);
    let e = b.emitter();
    #[cfg(double_loan)]
    b.int_add(x, x);
    let twice = concrete(e, x);
    b.ret(twice);
}
