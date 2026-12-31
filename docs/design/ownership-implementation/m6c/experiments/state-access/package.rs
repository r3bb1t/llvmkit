#![forbid(unsafe_code)]
use std::marker::PhantomData;

pub struct Tag<'s>(PhantomData<fn(&'s ()) -> &'s ()>);
pub struct Key<'s>(Tag<'s>);

mod private {
    pub trait Sealed {}
}
pub trait Site: private::Sealed {}
impl private::Sealed for Tag<'_> {}
impl Site for Tag<'_> {}

pub trait Family {
    type Gate;
    type Item<P>;
}

pub struct Package<F: Family>(F::Item<Tag<'static>>);

impl<F: Family> Package<F> {
    pub fn new(build: impl for<'s> FnOnce(Key<'s>) -> F::Item<Tag<'s>>) -> Self {
        Self(build(Key(Tag(PhantomData))))
    }
    // The returned view hides its site and captures the exclusive loan.
    // Never hand the gate back alongside it.
    pub fn open<'w>(&'w mut self, _: &'w mut F::Gate) -> &'w mut F::Item<impl Site + use<'w, F>> {
        &mut self.0
    }

    pub fn visit<R>(&mut self, run: impl for<'s> FnOnce(&mut F::Item<Tag<'s>>) -> R) -> R {
        run(&mut self.0)
    }

    pub fn consume<R>(self, run: impl for<'s> FnOnce(F::Item<Tag<'s>>) -> R) -> R {
        run(self.0)
    }
}
