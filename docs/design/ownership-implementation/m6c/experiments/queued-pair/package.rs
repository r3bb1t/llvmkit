//! This crate has no graph dependency. A stored item is only accessible
//! under a fresh, invariant site, including when borrowing it in place.
#![forbid(unsafe_code)]
use std::marker::PhantomData;

pub trait Family {
    type Item<'site>;
}

pub struct Key<'site>(PhantomData<fn(&'site ()) -> &'site ()>);

pub struct Package<F: Family>(F::Item<'static>);

impl<F: Family> Package<F> {
    pub fn new(build: impl for<'s> FnOnce(Key<'s>) -> F::Item<'s>) -> Self {
        Self(build(Key(PhantomData)))
    }

    pub fn lend<'a, R>(&'a mut self, visit: impl for<'s> FnOnce(&'a mut F::Item<'s>) -> R) -> R {
        visit(&mut self.0)
    }

    pub fn consume<R>(self, visit: impl for<'s> FnOnce(F::Item<'s>) -> R) -> R {
        visit(self.0)
    }
}
