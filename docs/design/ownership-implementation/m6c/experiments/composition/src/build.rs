use crate::{
    Child, Draft, Exact, Site, Start, Tag, Target, Value, Writer,
    ir::{Gate, Graph, Place, Seed},
    package::{Pack, Row, Taken},
};

pub trait Layout<'f> {
    type State<P>;
    fn start<P>(self, seed: Value<'f, i64, P>) -> Self::State<P>;
}
pub trait Carry<'f>: Layout<'f> {
    fn carry<'p: 'c, 'c>(
        state: Self::State<Tag<'p>>,
        child: &Child<'p, 'c>,
    ) -> Self::State<Tag<'c>>;
}
pub trait Split<'f>: Layout<'f> {
    fn split<'p: 'l + 'r, 'l, 'r>(
        state: Self::State<Tag<'p>>,
        left: &Child<'p, 'l>,
        right: &Child<'p, 'r>,
    ) -> (Self::State<Tag<'l>>, Self::State<Tag<'r>>);
}

struct Item<'f, L: Layout<'f>, P> {
    place: Place<'f, P>,
    state: L::State<P>,
}

struct Choice<'f, L: Layout<'f>, P> {
    item: Item<'f, L, P>,
    test: Value<'f, bool, P>,
}

struct Sending<'f, L: Layout<'f>, P> {
    choice: Choice<'f, L, P>,
    arg: Value<'f, i64, P>,
}

struct Kind<'f, L>(Exact<(&'f (), L)>);
impl<'f, L: Layout<'f>> Row for Kind<'f, L> {
    type Gate = Gate<'f>;
    type Item<P> = Item<'f, L, P>;
    type One<P> = Sending<'f, L, P>;
    type Two<P> = Choice<'f, L, P>;
}

pub struct Pending<'f, L: Layout<'f>>(Pack<Kind<'f, L>>);
pub struct Visit<'w, 'f, L: Layout<'f>, P> {
    pub block: Writer<'w, 'f, P>,
    pub state: &'w mut L::State<P>,
}

pub struct BlockBuilder<'w, 'f, L: Layout<'f>, P> {
    taken: Taken<Kind<'f, L>, P>,
    graph: &'w mut Graph<'f>,
}

impl<'f> Start<'f> {
    pub fn begin<L: Layout<'f>>(self, layout: L) -> (Draft<'f>, Pending<'f, L>) {
        let (draft, entry) = Draft::new(self);
        (draft, Pending::new(entry, layout))
    }
}
impl<'f> Draft<'f> {
    pub fn join_with<L: Layout<'f>>(&mut self, layout: L) -> (Target<'f>, Pending<'f, L>) {
        let (target, seed) = self.join();
        (target, Pending::new(seed, layout))
    }
}

fn lend<'w, 'f, L: Layout<'f>, P>(
    graph: &'w mut Graph<'f>,
    item: &'w mut Item<'f, L, P>,
) -> Visit<'w, 'f, L, P> {
    Visit {
        block: graph.writer(&mut item.place),
        state: &mut item.state,
    }
}

impl<'f, L: Layout<'f>> Pending<'f, L> {
    fn new(seed: Seed<'f>, layout: L) -> Self {
        Self(Pack::new(|key| {
            let (place, input) = seed.bind(key);
            Item {
                place,
                state: layout.start(input),
            }
        }))
    }

    pub fn builder<'w>(
        &'w mut self,
        draft: &'w mut Draft<'f>,
    ) -> Visit<'w, 'f, L, impl Site + use<'w, 'f, L>> {
        let (gate, g) = draft.parts();
        lend(g, self.0.open(gate))
    }

    pub fn with_builder<R>(
        &mut self,
        draft: &mut Draft<'f>,
        run: impl for<'w, 's> FnOnce(Visit<'w, 'f, L, Tag<'s>>) -> R,
    ) -> R {
        self.0.visit(|item| run(lend(draft.parts().1, item)))
    }

    pub fn into_builder<'w>(
        self,
        draft: &'w mut Draft<'f>,
    ) -> BlockBuilder<'w, 'f, L, impl Site + use<'w, 'f, L>> {
        let (gate, graph) = draft.parts();
        BlockBuilder {
            taken: self.0.take(gate),
            graph,
        }
    }

    pub fn with_owned_builder<R>(
        self,
        draft: &mut Draft<'f>,
        run: impl for<'w, 's> FnOnce(BlockBuilder<'w, 'f, L, Tag<'s>>) -> R,
    ) -> R {
        self.0.scoped(|taken| {
            run(BlockBuilder {
                taken,
                graph: draft.parts().1,
            })
        })
    }
}

pub struct Incoming<'t, 'f, P> {
    target: &'t Target<'f>,
    value: Value<'f, i64, P>,
}
impl<'f> Target<'f> {
    pub fn incoming<P>(&self, (value,): (Value<'f, i64, P>,)) -> Incoming<'_, 'f, P> {
        Incoming {
            target: self,
            value,
        }
    }
}

pub struct NewBlock(());
impl NewBlock {
    pub fn sealed() -> Self {
        Self(())
    }
}

impl<'f, L: Layout<'f>, P> BlockBuilder<'_, 'f, L, P> {
    pub fn parts(&mut self) -> Visit<'_, 'f, L, P> {
        lend(self.graph, self.taken.item())
    }
    pub fn ret(self, value: Value<'f, i64, P>) {
        self.taken.consume().place.ret(self.graph, value);
    }
    pub fn br(self, edge: Incoming<'_, 'f, P>) {
        self.taken
            .consume()
            .place
            .br(self.graph, edge.target, edge.value);
    }
    pub fn cond_br<A, B>(
        self,
        test: Value<'f, bool, P>,
        yes: A,
        no: B,
    ) -> <(A, B) as Destinations<'f, L, P>>::Output
    where
        (A, B): Destinations<'f, L, P>,
    {
        (yes, no).branch(self, test)
    }
}

mod cases {
    pub trait Supported {}
    impl Supported for (super::NewBlock, super::NewBlock) {}
    impl<P> Supported for (super::Incoming<'_, '_, P>, super::NewBlock) {}
}

pub trait Destinations<'f, L: Layout<'f>, P>: cases::Supported {
    type Output;
    fn branch(self, b: BlockBuilder<'_, 'f, L, P>, test: Value<'f, bool, P>) -> Self::Output;
}

impl<'f, L: Carry<'f>, P> Destinations<'f, L, P> for (Incoming<'_, 'f, P>, NewBlock) {
    type Output = Pending<'f, L>;
    fn branch(self, b: BlockBuilder<'_, 'f, L, P>, test: Value<'f, bool, P>) -> Self::Output {
        let Incoming { target, value } = self.0;
        Pending(b.taken.one(
            |item| Sending {
                choice: Choice { item, test },
                arg: value,
            },
            |Sending {
                 choice: Choice { item, test },
                 arg,
             },
             child| {
                let state = L::carry(item.state, &child.0);
                let place = item.place.mixed(b.graph, test, target, arg, child);
                Item { place, state }
            },
        ))
    }
}

impl<'f, L: Split<'f>, P> Destinations<'f, L, P> for (NewBlock, NewBlock) {
    type Output = (Pending<'f, L>, Pending<'f, L>);
    fn branch(self, b: BlockBuilder<'_, 'f, L, P>, test: Value<'f, bool, P>) -> Self::Output {
        let (a, b) = b.taken.two(
            |item| Choice { item, test },
            |Choice { item, test }, l, r| {
                let (left, right) = L::split(item.state, &l.0, &r.0);
                let (yes, no) = item.place.fork(b.graph, test, l, r);
                (
                    Item {
                        place: yes,
                        state: left,
                    },
                    Item {
                        place: no,
                        state: right,
                    },
                )
            },
        );
        (Pending(a), Pending(b))
    }
}
