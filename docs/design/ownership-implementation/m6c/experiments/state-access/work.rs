#![forbid(unsafe_code)]
use graph::{
    BlockBuilder, Builder, Result, Value,
    bridge::{self, Gate, Owner},
};
use package::{Family, Package, Site, Tag};
use std::marker::PhantomData;

// The consumer supplies the state layout. The single seed and chosen
// return value are restrictions of this test, not a general block API.
pub trait Layout<'f> {
    type State<P>;
    fn start<P>(self, seed: Value<'f, i64, P>) -> Self::State<P>;
    fn result<P>(state: Self::State<P>) -> Value<'f, i64, P>;
}

type Invariant<T> = PhantomData<fn(T) -> T>;
struct Row<'f, L>(Invariant<(&'f (), L)>);

struct Item<'f, L: Layout<'f>, P> {
    block: BlockBuilder<'f, P>,
    state: L::State<P>,
}

impl<'f, L: Layout<'f>> Family for Row<'f, L> {
    type Gate = Gate<'f>;
    type Item<P> = Item<'f, L, P>;
}

pub struct Pending<'f, L: Layout<'f>>(Package<Row<'f, L>>);
pub struct Visit<'w, 'f, L: Layout<'f>, P> {
    pub block: Builder<'w, 'f, P>,
    pub state: &'w mut L::State<P>,
}

impl<'f, L: Layout<'f>> Pending<'f, L> {
    pub fn new<P>(block: BlockBuilder<'f, P>, seed: Value<'f, i64, P>, layout: L) -> Self {
        Self(Package::new(|key| {
            let (block, value) = bridge::store(key, (block, seed));
            Item {
                block,
                state: layout.start(value),
            }
        }))
    }

    pub fn builder<'w>(
        &'w mut self,
        owner: &'w mut Owner<'f>,
    ) -> Visit<'w, 'f, L, impl Site + use<'w, 'f, L>> {
        let (gate, f) = owner.split();
        let item = self.0.open(gate);
        Visit {
            block: item.block.builder(f),
            state: &mut item.state,
        }
    }

    pub fn with_builder<R>(
        &mut self,
        owner: &mut Owner<'f>,
        run: impl for<'w, 's> FnOnce(Visit<'w, 'f, L, Tag<'s>>) -> R,
    ) -> R {
        self.0.visit(|item| {
            run(Visit {
                block: item.block.builder(owner.graph()),
                state: &mut item.state,
            })
        })
    }

    pub fn ret(self, owner: &mut Owner<'f>) -> Result<()> {
        self.0.consume(|item| {
            let result = L::result(item.state);
            item.block.ret(owner.graph(), result)
        })
    }
}
