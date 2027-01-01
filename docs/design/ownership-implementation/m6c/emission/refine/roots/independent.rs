//! Intentionally weak. Both admitted values can be used on the wrong receiver.
#![forbid(unsafe_code)]
use std::{
    marker::{PhantomData, PhantomPinned},
    pin::Pin,
    rc::Rc,
};

mod library {
    use super::*;
    type Exact<T> = PhantomData<fn(T) -> T>;
    pub struct Session {
        identity: Rc<()>,
        _fixed: PhantomPinned,
    }
    pub struct Id<T>(Rc<()>, Exact<T>);
    pub struct Writer<'a>(Pin<&'a mut Session>, Exact<&'a ()>);
    pub struct Available<'a, T>(Rc<()>, Exact<(&'a (), T)>);
    impl Session {
        pub fn new() -> Self {
            Self {
                identity: Rc::new(()),
                _fixed: PhantomPinned,
            }
        }
        pub fn saved(&self) -> Id<i64> {
            Id(Rc::clone(&self.identity), PhantomData)
        }
        pub fn open(self: Pin<&mut Self>) -> Writer<'_> {
            Writer(self, PhantomData)
        }
        pub fn borrow(&mut self) -> Plain<'_> {
            Plain(self, PhantomData)
        }
    }
    pub struct Plain<'a>(&'a mut Session, Exact<&'a ()>);
    impl<'a> Plain<'a> {
        pub fn param(&self) -> Available<'a, i64> {
            Available(Rc::clone(&self.0.identity), PhantomData)
        }
        pub fn same(&mut self, v: Available<'a, i64>) -> bool {
            Rc::ptr_eq(&self.0.identity, &v.0)
        }
    }
    impl<'a> Writer<'a> {
        pub fn admit<T>(&self, id: &Id<T>) -> Option<Available<'a, T>> {
            Rc::ptr_eq(&self.0.identity, &id.0).then(|| Available(Rc::clone(&id.0), PhantomData))
        }
        pub fn same(&mut self, v: Available<'a, i64>) -> bool {
            Rc::ptr_eq(&self.0.identity, &v.0)
        }
        pub fn combine(&mut self, l: Available<'a, i64>, r: Available<'a, i64>) -> bool {
            self.same(l) && self.same(r)
        }
    }
}
use library::Session;
fn main() {
    let (mut a, mut b) = (Session::new(), Session::new());
    let (l, mut r) = (a.borrow(), b.borrow());
    assert!(!r.same(l.param()));
    let (mut a, mut b) = (Box::pin(a), Box::pin(b));
    let (x, y) = (a.saved(), b.saved());
    let (l, mut r) = (a.as_mut().open(), b.as_mut().open());
    assert!(r.admit(&x).is_none());
    let accepted = l.admit(&x).unwrap();
    assert!(!r.same(accepted));
    let (lhs, rhs) = (l.admit(&x).unwrap(), r.admit(&y).unwrap());
    assert!(!r.combine(rhs, lhs));
    println!(
        "foreign use compiled after a plain borrow, pinned admission and two successful admissions"
    );
}
