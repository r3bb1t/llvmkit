//! Only this small module can touch the stored representation.
use super::*;

#[derive(Clone, Copy)]
pub struct Key(());

pub struct BoundBlock<'f, S> {
    block: Open<'f>,
    saved: S,
}
impl<'f, S: Fields<'f>> BoundBlock<'f, S> {
    pub(super) fn from_typed<P, C, D>(body: BlockBuilder<'f, P>, c: C) -> Self
    where
        C: Capture<'f, P, D, Saved = S>,
    {
        Self {
            block: body.open,
            saved: c.capture(Key(())),
        }
    }
    pub(super) fn then_child<P, C, D>(body: BlockBuilder<'f, Then<P>>, c: C) -> Self
    where
        C: Capture<'f, P, D, Saved = S>,
    {
        Self {
            block: body.open,
            saved: c.capture(Key(())),
        }
    }
    pub(super) fn else_child<P, C, D>(body: BlockBuilder<'f, Else<P>>, c: C) -> Self
    where
        C: Capture<'f, P, D, Saved = S>,
    {
        Self {
            block: body.open,
            saved: c.capture(Key(())),
        }
    }
    pub(super) fn lend<'w>(
        &'w mut self,
        f: &'w mut Function<'f>,
    ) -> (Builder<'w, 'f, Active<'w>>, S::View<'w>) {
        (
            Builder {
                graph: f,
                block: &mut self.block,
                path: PhantomData,
            },
            self.saved.project(Key(())),
        )
    }
    pub(super) fn finish<'w>(self, f: &'w mut Function<'f>) -> (End<'w, 'f>, S::Values<'w>) {
        (
            End {
                f,
                body: BlockBuilder {
                    open: self.block,
                    path: PhantomData,
                },
            },
            self.saved.into_values(Key(())),
        )
    }
}
