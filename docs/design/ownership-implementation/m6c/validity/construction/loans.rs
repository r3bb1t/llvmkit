//! Two histories with the same Rust type. The previous function's
//! computed value must never be legal in its successor.
#![forbid(unsafe_code)]
use std::marker::PhantomData;
type Exact<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
struct Value<'f> {
    source: usize,
    stamp: Exact<'f>,
}
struct Module(usize);
struct Function<'f> {
    module: &'f mut Module,
    stamp: Exact<'f>,
}
impl Module {
    fn begin(&mut self) -> Function<'_> {
        self.0 += 1;
        Function {
            module: self,
            stamp: PhantomData,
        }
    }
}
impl<'f> Function<'f> {
    fn value(&self) -> Value<'f> {
        Value {
            source: self.module.0,
            stamp: PhantomData,
        }
    }
    fn ret(self) -> &'f mut Module {
        self.module
    }
    fn uses(self, v: Value<'f>) -> bool {
        v.source == self.module.0
    }
}
fn main() {
    let mut m = Module(0);
    let f = m.begin();
    let x = f.value();
    #[cfg(reborrow)]
    {
        f.ret();
        assert!(m.begin().uses(x));
    }
    #[cfg(not(reborrow))]
    {
        let alias = f.ret();
        assert!(!alias.begin().uses(x));
        println!("A returned mutable reference allowed a stale function value");
    }
}
