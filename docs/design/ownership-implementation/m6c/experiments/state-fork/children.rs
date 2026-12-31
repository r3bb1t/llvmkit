// Added to the previous package crate. Both keys are invariant.
// The reference is a type-level relation, never an actual borrow.
pub struct Child<'p, 'c>(Key<'p>, Key<'c>, PhantomData<&'c &'p ()>);

pub trait Conditional: Family {
    type Selected<P>;
}

pub struct Ready<F: Conditional>(F::Selected<Tag<'static>>);

type Prepare<F, P> = fn(<F as Conditional>::Selected<P>) -> Ready<F>;

pub struct Taken<F: Conditional, P> {
    item: F::Item<P>,
    prepare: Prepare<F, P>,
    site: PhantomData<fn(P) -> P>,
}

impl<F: Conditional, P> Taken<F, P> {
    pub fn item(&mut self) -> &mut F::Item<P> {
        &mut self.item
    }

    pub fn prepare(self, select: impl FnOnce(F::Item<P>) -> F::Selected<P>) -> Ready<F> {
        (self.prepare)(select(self.item))
    }
}

impl<F: Conditional> Package<F> {
    fn take_inner(self) -> Taken<F, Tag<'static>> {
        Taken {
            item: self.0,
            prepare: Ready,
            site: PhantomData,
        }
    }

    pub fn take<'w>(self, _: &'w mut F::Gate) -> Taken<F, impl Site + use<'w, F>> {
        self.take_inner()
    }

    pub fn with_taken<R>(self, run: impl for<'s> FnOnce(Taken<F, Tag<'s>>) -> R) -> R {
        run(self.take_inner())
    }
}

impl<F: Conditional> Ready<F> {
    pub fn children<E>(
        self,
        split: impl for<'p, 'l, 'r> FnOnce(
            F::Selected<Tag<'p>>,
            Child<'p, 'l>,
            Child<'p, 'r>,
        ) -> Result<(F::Item<Tag<'l>>, F::Item<Tag<'r>>), E>,
    ) -> Result<(Package<F>, Package<F>), E> {
        let (a, b) = split(
            self.0,
            Child(Key(PhantomData), Key(PhantomData), PhantomData),
            Child(Key(PhantomData), Key(PhantomData), PhantomData),
        )?;
        Ok((Package(a), Package(b)))
    }
}
