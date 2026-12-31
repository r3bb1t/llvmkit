//! The storage code can name the common lifetime. The queue knows the
//! fields. Neither has both privileges. Adapted from state-fork.
use crate::{Exact, PhantomData};

pub struct Tag<'s>(PhantomData<&'s ()>);
pub(crate) struct Key<'s>(Exact<&'s ()>);
pub struct Child<'p, 'c>(Key<'p>, Key<'c>, PhantomData<&'c &'p ()>);

#[derive(Clone, Copy)]
pub(crate) enum Yes {}
#[derive(Clone, Copy)]
pub(crate) enum No {}

pub(crate) struct Route<'p, 'c, Side>(pub Child<'p, 'c>, Exact<Side>);

impl<'p, 'c, Side> Route<'p, 'c, Side> {
    fn new() -> Self {
        Self(
            Child(Key(PhantomData), Key(PhantomData), PhantomData),
            PhantomData,
        )
    }
}

mod private {
    pub trait Sealed {}
}
pub trait Site: private::Sealed {}
impl private::Sealed for Tag<'_> {}
impl Site for Tag<'_> {}

// Separate selected types keep a missing or unintended argument out of
// the two branch forms. Neither associated type requires Clone.
pub(crate) trait Row {
    type Gate;
    type Item<P>;
    type One<P>;
    type Two<P>;
}

pub(crate) struct Pack<F: Row>(F::Item<Tag<'static>>);
struct One<F: Row>(F::One<Tag<'static>>);
struct Two<F: Row>(F::Two<Tag<'static>>);

pub(crate) struct Taken<F: Row, P> {
    item: F::Item<P>,
    one: fn(F::One<P>) -> One<F>,
    two: fn(F::Two<P>) -> Two<F>,
    site: Exact<P>,
}

impl<F: Row> Pack<F> {
    pub fn new(build: impl for<'s> FnOnce(Key<'s>) -> F::Item<Tag<'s>>) -> Self {
        Self(build(Key(PhantomData)))
    }

    pub fn open<'w>(&'w mut self, _: &'w mut F::Gate) -> &'w mut F::Item<impl Site + use<'w, F>> {
        &mut self.0
    }

    pub fn visit<T>(&mut self, f: impl for<'s> FnOnce(&mut F::Item<Tag<'s>>) -> T) -> T {
        f(&mut self.0)
    }

    fn inner(self) -> Taken<F, Tag<'static>> {
        Taken {
            item: self.0,
            one: One,
            two: Two,
            site: PhantomData,
        }
    }

    pub fn take<'w>(self, _: &'w mut F::Gate) -> Taken<F, impl Site + use<'w, F>> {
        self.inner()
    }

    pub fn scoped<T>(self, f: impl for<'s> FnOnce(Taken<F, Tag<'s>>) -> T) -> T {
        f(self.inner())
    }
}

impl<F: Row, P> Taken<F, P> {
    pub fn item(&mut self) -> &mut F::Item<P> {
        &mut self.item
    }

    pub fn consume(self) -> F::Item<P> {
        self.item
    }

    pub fn one(
        self,
        select: impl FnOnce(F::Item<P>) -> F::One<P>,
        run: impl for<'p, 'c> FnOnce(F::One<Tag<'p>>, Route<'p, 'c, No>) -> F::Item<Tag<'c>>,
    ) -> Pack<F> {
        let ready = (self.one)(select(self.item));
        Pack(run(ready.0, Route::new()))
    }

    pub fn two(
        self,
        select: impl FnOnce(F::Item<P>) -> F::Two<P>,
        run: impl for<'p, 'l, 'r> FnOnce(
            F::Two<Tag<'p>>,
            Route<'p, 'l, Yes>,
            Route<'p, 'r, No>,
        ) -> (F::Item<Tag<'l>>, F::Item<Tag<'r>>),
    ) -> (Pack<F>, Pack<F>) {
        let ready = (self.two)(select(self.item));
        let (a, b) = run(ready.0, Route::new(), Route::new());
        (Pack(a), Pack(b))
    }
}
