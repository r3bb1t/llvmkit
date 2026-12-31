// Added to the earlier graph bridge. Only transfer the fresh builders.
// No access to application state or value IDs.
use package::Child;

pub fn yes<'f, 'p, 'l>(
    _: Child<'p, 'l>,
    block: BlockBuilder<'f, Then<Tag<'p>>>,
) -> BlockBuilder<'f, Tag<'l>> {
    BlockBuilder {
        open: block.open,
        path: PhantomData,
    }
}

pub fn no<'f, 'p, 'r>(
    _: Child<'p, 'r>,
    block: BlockBuilder<'f, Else<Tag<'p>>>,
) -> BlockBuilder<'f, Tag<'r>> {
    BlockBuilder {
        open: block.open,
        path: PhantomData,
    }
}
