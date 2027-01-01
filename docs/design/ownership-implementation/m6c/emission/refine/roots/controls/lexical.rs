#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
#[cfg(return_root)]
fn wrong(m: &mut Module) -> Bound<'_, impl Sized> {
    bind_module!(bound = m);
    let _ = bound.add_function::<Pair>("no");
    bound
}
fn main() {
    let mut one = Module::new();
    let mut two = Module::new();
    bind_module!(a = &mut one);
    bind_module!(b = &mut two);
    let x = a.add_function::<Pair>("same").unwrap().entry();
    let y = b.add_function::<Pair>("same").unwrap().entry();
    let p = x.params().0;
    #[cfg(not(cross))]
    let q = y.params().1;
    #[cfg(cross)]
    let q = p;
    y.ret(q);
    #[cfg(scoped)]
    {
        let mut third = Module::new();
        third.scope(|mut m| {
            m.add_function::<Pair>("same").unwrap().entry().ret(p);
        });
    }
    x.ret(p);
    let next = a.add_function::<Pair>("next").unwrap().entry();
    #[cfg(stale)]
    next.ret(p);
    #[cfg(not(stale))]
    {
        let v = next.params().0;
        next.ret(v);
    }
    #[cfg(repeated_site)]
    {
        let mut saved = None;
        for n in 0..2 {
            let mut m = Module::new();
            bind_module!(same = &mut m);
            let e = same.add_function::<Pair>("one").unwrap().entry();
            let current = e.params().0;
            if n == 0 {
                saved = Some(current);
            }
            e.ret(saved.unwrap_or(current));
        }
    }
    #[cfg(forge)]
    {
        let mut third = Module::new();
        let _ = roots::expansion::bind(&mut third, ());
    }
}
