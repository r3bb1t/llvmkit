// Compiled inside the earlier graph model. No dependency on the queue.
use super::*;
use package::Key;

pub struct Slot<'w, 'f> {
    value: &'w mut ValueId<'f, i64>,
    point: Exact<Active<'w>>,
}

impl<'w, 'f> Slot<'w, 'f> {
    pub fn get(&self) -> Value<'f, i64, Active<'w>> {
        Value {
            id: *self.value,
            path: self.point,
        }
    }

    pub fn set(&mut self, value: Value<'f, i64, Active<'w>>) {
        *self.value = value.id();
    }
}

pub type Visit<'w, 'f> = (Builder<'w, 'f, Active<'w>>, Slot<'w, 'f>);
pub type Pair<'f, P> = (BlockBuilder<'f, P>, Value<'f, i64, P>);
pub struct Stored<'s>(Exact<&'s ()>);

// One key, consumed once for a matched pair. There is no separate API
// to stamp an unrelated ID with a caller-chosen site.
pub fn store<'f, 's, P>(_: Key<'s>, (block, value): Pair<'f, P>) -> Pair<'f, Stored<'s>> {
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

pub fn lend<'w, 'f, 's>(
    block: &'w mut BlockBuilder<'f, Stored<'s>>,
    value: &'w mut Value<'f, i64, Stored<'s>>,
    f: &'w mut Function<'f>,
) -> Visit<'w, 'f> {
    (
        Builder {
            graph: f,
            block: &mut block.open,
            path: PhantomData,
        },
        Slot {
            value: &mut value.id,
            point: PhantomData,
        },
    )
}
