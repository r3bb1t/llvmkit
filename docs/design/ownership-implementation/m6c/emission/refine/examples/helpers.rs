#![forbid(unsafe_code)]
use refine::*;

fn concrete<P>(mut e: Emitter<'_, P>, x: Int<P>, y: Int<P>) -> Int<P> {
    let intermediate = e.int_add(x, y);
    e.int_mul(intermediate, 2i64)
}
fn arithmetic<P>(e: &mut impl IntegerOps<P>, x: Int<P>, y: Int<P>) -> Int<P> {
    let a = e.int_add(x, y);
    e.int_mul(a, 2i64)
}
fn main() {
    let mut storage = Storage::default();
    let mut cx = Context::try_current().unwrap();
    let m = storage.module().unwrap();
    let f = m.add_function::<fn(i64, i64) -> i64>("compare").unwrap();
    let mut entry = f.entry(&mut cx);
    let (x, y) = entry.params();
    let a = concrete(entry.emitter(), x, y);
    let b = arithmetic(&mut entry, a, x);
    let c = entry.int_add(a, b);
    let folded = entry.int_add(40i64, 2i64);
    assert_eq!(folded.as_constant_int(), Some(42));
    let d = arithmetic(&mut entry.emitter(), folded, folded);
    assert_eq!(d.as_constant_int(), Some(168));
    let result = entry.int_add(c, d);
    let m = entry.ret(result);
    let s = m.ir();
    assert_eq!(s.matches(" = add ").count(), 4);
    let mut two = Storage::default();
    let other = two
        .module()
        .unwrap()
        .add_function::<fn(i64, i64) -> i64>("compare")
        .unwrap()
        .with_entry(|mut b| {
            let (x, y) = b.params();
            let a = arithmetic(&mut b, x, y);
            let next = concrete(b.emitter(), a, x);
            let c = b.int_add(a, next);
            let result = b.int_add(c, 168i64);
            b.ret(result)
        });
    assert_eq!(other.ir(), s);
    println!("; case helpers\n{s}");
}
