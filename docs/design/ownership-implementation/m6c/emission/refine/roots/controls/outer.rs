#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
fn main() {
    let mut first = Module::new();
    let mut other = Module::new();
    first.scope(|mut a| {
        let mut b = a.add_function::<Pair>("same").unwrap().entry();
        let (x, y) = b.params();
        let sum = b.int_add(x, y);
        #[cfg(copy_root)]
        let _also = a;
        #[cfg(overlap)]
        let _ = a.add_function::<Pair>("second");
        other.scope(|mut m| {
            let mut sibling = m.add_function::<Pair>("same").unwrap().entry();
            let (p, q) = sibling.params();
            #[cfg(mix)]
            sibling.int_add(p, sum);
            let r = sibling.int_mul(p, q);
            sibling.ret(r);
        });
        b.ret(sum);
        let next = a.add_function::<Pair>("next").unwrap().entry();
        #[cfg(stale)]
        next.ret(sum);
        #[cfg(not(stale))]
        {
            let (p, _) = next.params();
            next.ret(p);
        }
    });
    #[cfg(escape_root)]
    let _ = first.scope(|m| m);
    #[cfg(escape_operand)]
    let _ = first.scope(|mut m| m.add_function::<Pair>("bad").unwrap().entry().params().0);
}
