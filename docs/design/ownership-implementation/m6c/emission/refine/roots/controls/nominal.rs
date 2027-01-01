#![forbid(unsafe_code)]
use roots::*;
use std::marker::PhantomData;
struct Name<F>(PhantomData<F>);
impl<F: 'static> ModuleBrand for Name<F> {}
type General = Name<fn(&())>;
type Restricted = Name<fn(&'static ())>;
type Pair = fn(i64, i64) -> i64;
fn main() {
    // Control. Signature subtyping really can widen this covariant marker.
    let tag: General = Name(PhantomData);
    let _: Restricted = tag;
    let mut m = Module::<General>::branded();
    let d = m.declare::<Pair>("same").unwrap();
    #[cfg(change_decl)]
    let _: Declaration<Pair, Restricted> = d;
    #[cfg(change_owner)]
    let _: Module<Restricted> = m;
    let mut f = m.define(&d).unwrap();
    let x = f.visit(|e| e.id(e.params().0));
    #[cfg(change_id)]
    let _: Id<i64, Restricted> = x;
    f.with_entry(|e| {
        let v = e.admit(&x).unwrap();
        e.ret(v)
    });
    let mut b = Module::<Restricted>::branded();
    #[cfg(foreign_decl)]
    let _ = b.define(&d);
    let mut g = b.add_function::<Pair>("same").unwrap();
    #[cfg(foreign_id)]
    g.visit(|e| {
        let _ = e.admit(&x);
    });
    g.visit(|e| {
        let id = e.id(e.params().0);
        assert!(e.admit(&id).is_ok());
    });
}
