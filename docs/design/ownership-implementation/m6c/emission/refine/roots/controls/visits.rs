#![forbid(unsafe_code)]
use roots::*;
type Pair = fn(i64, i64) -> i64;
struct A;
impl ModuleBrand for A {}
struct B;
impl ModuleBrand for B {}
fn main() {
    let mut first = OwnedFunction::<Pair>::new("same").unwrap();
    let mut other = OwnedFunction::<Pair>::new("same").unwrap();
    #[cfg(escape)]
    let _ = first.visit(|b| b.params().0);
    #[cfg(escape_error)]
    let _ = first.visit(|b| Err::<(), _>(b.params().0));
    #[cfg(keep_writer)]
    let _ = first.visit(|b| b.emitter());
    #[cfg(cross_visit)]
    {
        let mut old = None;
        first.visit(|b| old = Some(b.params().0));
        first.visit(|b| {
            b.int_add(old.unwrap(), 1i64);
        });
    }
    let saved = first.visit(|b| {
        let (x, y) = b.params();
        let value = b.int_add(x, y);
        #[cfg(terminate)]
        b.ret(value);
        #[cfg(reentrant)]
        first.visit(|_| ());
        other.visit(|a| {
            let own = a.params().0;
            #[cfg(nested)]
            a.int_mul(value, own);
            a.int_add(own, own);
        });
        b.id(value)
    });
    #[cfg(raw)]
    first.visit(|b| {
        b.int_add(saved, 1i64);
    });
    let mut a = OwnedFunction::<Pair, A>::new("same").unwrap();
    let mut b = OwnedFunction::<Pair, B>::new("same").unwrap();
    let foreign = a.visit(|e| e.id(e.params().0));
    #[cfg(brand)]
    b.visit(|e| {
        let _ = e.admit(&foreign);
    });
    b.visit(|e| {
        let id = e.id(e.params().0);
        assert!(e.admit(&id).is_ok());
    });
    a.visit(|e| assert!(e.admit(&foreign).is_ok()));
    first.with_entry(|e| {
        let x = e.admit(&saved).unwrap();
        e.ret(x)
    });
}
