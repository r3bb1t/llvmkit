#![forbid(unsafe_code)]
use refine::*;
fn main() {
    let mut s = Storage::default();
    let mut m = s.module().unwrap();
    let d = m.declare::<fn(i64, i64) -> i64>("add").unwrap();
    #[cfg(wrong_decl)]
    let _: &Declaration<fn(f64) -> f64> = &d;
    let m = m.define(&d).unwrap().with_entry(|e| {
        #[cfg(arity)]
        let (_,) = e.params();
        #[cfg(void)]
        e.ret_void();
        let (x, _) = e.params();
        e.ret(x)
    });
    let _m = m
        .add_function::<fn(f64) -> f64>("float")
        .unwrap()
        .with_entry(|mut e| {
            let (x,) = e.params();
            #[cfg(wrong_return)]
            {
                let v = e.emitter().literal(1);
                e.ret(v);
            }
            let y = e.fneg(x);
            e.ret(y)
        });
}
