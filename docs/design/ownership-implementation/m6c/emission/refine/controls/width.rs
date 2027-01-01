#![forbid(unsafe_code)]
use refine::*;
fn main() {
    let mut cx = Context::try_current().unwrap();
    let mut storage = Storage::default();
    let f = storage
        .module()
        .unwrap()
        .add_function::<fn(i64, i64) -> i64>("chain")
        .unwrap();
    let mut entry = f.entry(&mut cx);
    let (x, y) = entry.params();
    let a = entry.zext_to(x, 97).unwrap();
    let b = entry.zext_to(y, 137).unwrap();
    #[cfg(raw)]
    let _ = entry.int_add(a, b);
    #[cfg(escape)]
    {
        let mut save = None;
        let _ = entry.with_same_width(a, a, |_, v, _| save = Some(v));
        std::hint::black_box(save);
    }
    let (mut e, left, right) = entry.match_width(a, a).unwrap();
    #[cfg(other)]
    {
        let (_, v, _) = entry.match_width(b, b).unwrap();
        e.int_add(v, right);
    }
    #[cfg(rebind)]
    let _ = e.match_width(b, b);
    #[cfg(wrong)]
    let _ = e.int_add(left, 1i64);
    let v = e.int_add(left, right);
    let value = e.low_word(v);
    let (mut e, left, right) = entry.match_width(b, b).unwrap();
    #[cfg(reuse)]
    let _ = e.int_add(left, v);
    let v = e.int_add(left, right);
    let other = e.low_word(v);
    let r = entry.int_mul(value, other);
    entry.ret(r);
}
