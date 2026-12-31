// Compiled in the earlier graph. The gate is unique to this function.
use super::*;
use package::{Key, Tag};

// A fixed entry's argument remains usable at either kind of visit.
impl<P: package::Site> paths::Reaches<P, paths::Global> for Entry {}

pub struct Gate<'f>(Exact<&'f ()>);

pub struct Owner<'f> {
    gate: Gate<'f>,
    function: Function<'f>,
}

impl<'f> Owner<'f> {
    pub fn new(key: Guard<'f>) -> Result<(Self, BlockBuilder<'f, Entry>)> {
        let (function, entry) = Function::new(key)?;
        Ok((
            Self {
                gate: Gate(PhantomData),
                function,
            },
            entry,
        ))
    }

    pub fn split(&mut self) -> (&mut Gate<'f>, &mut Function<'f>) {
        (&mut self.gate, &mut self.function)
    }

    pub fn graph(&mut self) -> &mut Function<'f> {
        &mut self.function
    }

    pub fn finish(self) -> Result<Vec<Event>> {
        self.function.finish()
    }
}

pub type Pair<'f, P> = (BlockBuilder<'f, P>, Value<'f, i64, P>);

// Only the initial transfer needs to change the site. No writable ID
// or raw field projection is needed when visiting or updating the state.
pub fn store<'f, 's, P>(_: Key<'s>, (block, value): Pair<'f, P>) -> Pair<'f, Tag<'s>> {
    (
        BlockBuilder {
            open: block.open,
            path: PhantomData,
        },
        Value {
            id: value.id(),
            path: PhantomData,
        },
    )
}
