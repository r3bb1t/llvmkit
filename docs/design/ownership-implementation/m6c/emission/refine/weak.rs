//! Intentionally unsound identity designs. All payloads are harmless ordinals.
//! Compiling and observing different owners at a single operation is a failure.
#![forbid(unsafe_code)]
use std::marker::PhantomData;

type Exact<T> = PhantomData<fn(T) -> T>;
struct Source<K>(u8, Exact<K>);
struct Word<K>(u8, Exact<K>);

impl<K> Source<K> {
    fn word(&self) -> Word<K> {
        Word(self.0, PhantomData)
    }
    fn accepts(&self, w: Word<K>) -> bool {
        w.0 == self.0
    }
}

fn fresh(owner: u8) -> Source<impl Sized> {
    Source::<()>(owner, PhantomData)
}

fn tagged<K>(n: u8, _: K) -> Source<K> {
    Source(n, PhantomData)
}

fn anchored(n: u8, _: &mut ()) -> Source<&mut ()> {
    Source(n, PhantomData)
}

fn scoped(run: impl for<'p> FnOnce(Source<&'p mut ()>)) {
    run(Source(1, PhantomData))
}

fn main() {
    // An opaque return type is tied to the defining item.
    let a = fresh(1);
    let b = fresh(2);
    assert!(!b.accepts(a.word()));
    // A unique closure expression can execute more than once.
    let site = |n| tagged(n, || ());
    assert!(!site(2).accepts(site(1).word()));
    // Exclusive borrows of independent places can have the same lifetime.
    let mut x = ();
    let mut y = ();
    assert!(!anchored(2, &mut y).accepts(anchored(1, &mut x).word()));
    // A higher-ranked lifetime alone must never share the namespace of
    // an independently borrowable ordinary root, even if that root is unique.
    scoped(|s| {
        let long = Box::leak(Box::new(()));
        let ordinary = anchored(2, long);
        assert!(!ordinary.accepts(s.word()));
    });
    println!(
        "opaque factory, repeated closure, split places, shared namespace accepted foreign words"
    );
}
