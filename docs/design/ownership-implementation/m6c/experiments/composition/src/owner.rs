use crate::{Exact, PhantomData};

// Both the owner and each builder site are invariant. The availability
// lifetime of an operand may shorten at an explicit child transition.
pub struct Start<'f>(Exact<&'f ()>);

impl<'f> Start<'f> {
    pub fn new(_: generativity::Guard<'f>) -> Self {
        Self(PhantomData)
    }

    pub fn scope<T>(run: impl for<'a> FnOnce(Start<'a>) -> T) -> T {
        run(Start(PhantomData))
    }
}

pub trait Family {
    type Work<'f>;
}

// Hide the common representation from the code that knows the fields.
pub struct Owned<F: Family>(F::Work<'static>);

impl<F: Family> Owned<F> {
    pub fn new(init: impl for<'f> FnOnce(Start<'f>) -> F::Work<'f>) -> Self {
        Self(init(Start(PhantomData)))
    }

    pub fn visit<R>(&mut self, run: impl for<'f> FnOnce(&mut F::Work<'f>) -> R) -> R {
        run(&mut self.0)
    }

    pub fn read<R>(&self, run: impl for<'f> FnOnce(&F::Work<'f>) -> R) -> R {
        run(&self.0)
    }

    pub fn finish<R>(self, run: impl for<'f> FnOnce(F::Work<'f>) -> R) -> R {
        run(self.0)
    }
}
