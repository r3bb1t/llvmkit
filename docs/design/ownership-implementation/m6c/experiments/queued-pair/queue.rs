//! In a separate crate from both the graph representation and the package.
#![forbid(unsafe_code)]
use graph::{BlockBuilder, Function, Result, Value, bridge};
use package::{Family, Package};
use std::marker::PhantomData;

struct Row<'f>(PhantomData<fn(&'f ()) -> &'f ()>);

struct Item<'f, 's> {
    block: BlockBuilder<'f, bridge::Stored<'s>>,
    value: Value<'f, i64, bridge::Stored<'s>>,
}

impl<'f> Family for Row<'f> {
    type Item<'s> = Item<'f, 's>;
}

pub struct Pending<'f>(Package<Row<'f>>);

impl<'f> Pending<'f> {
    pub fn new<P>(block: BlockBuilder<'f, P>, value: Value<'f, i64, P>) -> Self {
        Self(Package::new(|key| {
            let (block, value) = bridge::store(key, (block, value));
            Item { block, value }
        }))
    }

    pub fn builder<'w>(&'w mut self, f: &'w mut Function<'f>) -> bridge::Visit<'w, 'f> {
        self.0
            .lend(|item| bridge::lend(&mut item.block, &mut item.value, f))
    }

    pub fn with_builder<R>(
        &mut self,
        f: &mut Function<'f>,
        visit: impl for<'w> FnOnce(bridge::Visit<'w, 'f>) -> R,
    ) -> R {
        visit(self.builder(f))
    }

    pub fn ret(self, f: &mut Function<'f>) -> Result<()> {
        self.0.consume(|item| item.block.ret(f, item.value))
    }

    pub fn fork(self, f: &mut Function<'f>) -> Result<[Self; 2]> {
        self.0.consume(|Item { mut block, value }| {
            let cond = block.builder(f).icmp_gt(value, 0)?;
            let (left, right) = block.cond_br_new(f, cond)?;
            let x = left.operand(value);
            let y = right.operand(value);
            Ok([Self::new(left, x), Self::new(right, y)])
        })
    }
}
