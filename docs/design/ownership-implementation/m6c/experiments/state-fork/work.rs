// Added to the earlier work queue. The two projected states have
// distinct sites. Only the parent's availability extends to both.
pub trait Branch<'f>: Layout<'f> {
    fn split<'p: 'l + 'r, 'l, 'r>(
        state: Self::State<Tag<'p>>,
        left: &package::Child<'p, 'l>,
        right: &package::Child<'p, 'r>,
    ) -> (Self::State<Tag<'l>>, Self::State<Tag<'r>>);
}

struct Selected<'f, L: Layout<'f>, P> {
    item: Item<'f, L, P>,
    test: Value<'f, bool, P>,
}

impl<'f, L: Layout<'f>> package::Conditional for Row<'f, L> {
    type Selected<P> = Selected<'f, L, P>;
}

pub struct Block<'w, 'f, L: Layout<'f>, P> {
    taken: package::Taken<Row<'f, L>, P>,
    graph: &'w mut graph::Function<'f>,
}

impl<'f, L: Branch<'f>> Pending<'f, L> {
    pub fn into_builder<'w>(
        self,
        owner: &'w mut Owner<'f>,
    ) -> Block<'w, 'f, L, impl Site + use<'w, 'f, L>> {
        let (gate, graph) = owner.split();
        Block {
            taken: self.0.take(gate),
            graph,
        }
    }

    pub fn with_owned_builder<R>(
        self,
        owner: &mut Owner<'f>,
        run: impl for<'w, 's> FnOnce(Block<'w, 'f, L, Tag<'s>>) -> R,
    ) -> R {
        self.0.with_taken(|taken| {
            run(Block {
                taken,
                graph: owner.graph(),
            })
        })
    }
}

type Pair<'f, L> = (Pending<'f, L>, Pending<'f, L>);

impl<'f, L: Branch<'f>, P> Block<'_, 'f, L, P> {
    pub fn parts(&mut self) -> Visit<'_, 'f, L, P> {
        let item = self.taken.item();
        Visit {
            block: item.block.builder(self.graph),
            state: &mut item.state,
        }
    }

    pub fn cond_br_new(self, condition: Value<'f, bool, P>) -> Result<Pair<'f, L>> {
        let ready = self.taken.prepare(|item| Selected {
            item,
            test: condition,
        });
        let (a, b) = ready.children(|Selected { item, test }, l, r| {
            let Item { block, state } = item;
            let (yes, no) = block.cond_br_new(self.graph, test)?;
            let (left, right) = L::split(state, &l, &r);
            Ok((
                Item {
                    block: bridge::yes(l, yes),
                    state: left,
                },
                Item {
                    block: bridge::no(r, no),
                    state: right,
                },
            ))
        })?;
        Ok((Pending(a), Pending(b)))
    }
}
