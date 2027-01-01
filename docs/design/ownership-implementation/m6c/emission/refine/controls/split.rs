#![forbid(unsafe_code)]
use refine::*;
type Pair = fn(i64, i64) -> i64;
fn main() {
    let mut one = Storage::default();
    let mut two = Storage::default();
    let mut cx = Context::try_current().unwrap();
    let (mut a, mut b) = cx.split();
    let mut x = one
        .module()
        .unwrap()
        .add_function::<Pair>("same")
        .unwrap()
        .entry(&mut a);
    let mut y = two
        .module()
        .unwrap()
        .add_function::<Pair>("same")
        .unwrap()
        .entry(&mut b);
    let p = x.params().0;
    let q = y.params().0;
    #[cfg(mix_split)]
    y.int_add(q, p);
    #[cfg(repeat)]
    {
        let (mut same, _) = cx.split();
        let mut m = Storage::default();
        m.module()
            .unwrap()
            .add_function::<Pair>("same")
            .unwrap()
            .entry(&mut same)
            .ret(p);
    }
    let id = x.id(p);
    #[cfg(use_id)]
    y.int_add(q, id);
    let v = x.admit(&id).unwrap();
    let twice = x.int_add(v, p);
    x.ret(twice);
    let twice = y.int_add(q, q);
    y.ret(twice);
}
