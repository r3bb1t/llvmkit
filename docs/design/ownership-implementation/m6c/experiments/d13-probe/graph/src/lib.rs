#![forbid(unsafe_code)]
//! Isolated model of disjoint block builders. Only fresh, single-predecessor branches.
use generativity::Id;
pub use generativity::{Guard, make_guard};
use std::marker::PhantomData;
mod retained;
pub use retained::*;

type Exact<T> = PhantomData<fn(T) -> T>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Storage,
    Unavailable,
    Unfinished,
    MissingLocal,
}
pub type Result<T> = std::result::Result<T, Error>;

// No path is supplied by the caller. Only the library can establish these relations.
mod paths {
    use super::Exact;
    pub enum Entry {}
    pub struct Then<P>(Exact<P>);
    pub struct Else<P>(Exact<P>);
    pub struct Active<'w>(Exact<&'w ()>);
    pub struct Here;
    pub struct Parent<D>(Exact<D>);
    pub struct Global;

    #[diagnostic::on_unimplemented(
        message = "this definition is not available on the selected path"
    )]
    pub trait Reaches<At, How> {}
    impl<P> Reaches<P, Here> for P {}
    impl<P, S, D> Reaches<Then<P>, Parent<D>> for S where S: Reaches<P, D> {}
    impl<P, S, D> Reaches<Else<P>, Parent<D>> for S where S: Reaches<P, D> {}
    impl<'w> Reaches<Active<'w>, Global> for Entry {}
}
use paths::Reaches;
pub use paths::{Active, Else, Entry, Then};

#[derive(Debug, PartialEq, Eq)]
pub struct ValueId<'f, T> {
    owner: Id<'f>,
    slot: usize,
    at: usize,
    ty: Exact<T>,
}
impl<T> Copy for ValueId<'_, T> {}
impl<T> Clone for ValueId<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
pub struct Value<'f, T, P> {
    id: ValueId<'f, T>,
    path: Exact<P>,
}
impl<T, P> Copy for Value<'_, T, P> {}
impl<T, P> Clone for Value<'_, T, P> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<'f, T, P> Value<'f, T, P> {
    pub fn id(self) -> ValueId<'f, T> {
        self.id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Entry,
    Child {
        parent: usize,
    },
    Add {
        at: usize,
        lhs: usize,
        rhs: usize,
    },
    Greater {
        at: usize,
        x: usize,
        limit: i64,
    },
    Branch {
        at: usize,
        condition: usize,
        yes: usize,
        no: usize,
    },
    Return {
        at: usize,
        value: usize,
    },
}
pub struct Function<'f> {
    owner: Id<'f>,
    events: Vec<Event>,
    checks: usize,
}
struct Open<'f> {
    owner: Id<'f>,
    at: usize,
}
pub struct BlockBuilder<'f, P> {
    open: Open<'f>,
    path: Exact<P>,
}
pub struct Builder<'w, 'f, P> {
    graph: &'w mut Function<'f>,
    block: &'w mut Open<'f>,
    path: Exact<P>,
}

impl<'f> Function<'f> {
    pub fn new(key: Guard<'f>) -> Result<(Self, BlockBuilder<'f, Entry>)> {
        let mut f = Self {
            owner: key.into(),
            events: Vec::new(),
            checks: 0,
        };
        f.reserve(1)?;
        f.events.push(Event::Entry);
        let entry = BlockBuilder {
            open: Open {
                owner: f.owner,
                at: 0,
            },
            path: PhantomData,
        };
        Ok((f, entry))
    }
    pub fn arg(&self) -> Value<'f, i64, Entry> {
        Value {
            id: ValueId {
                owner: self.owner,
                slot: 0,
                at: 0,
                ty: PhantomData,
            },
            path: PhantomData,
        }
    }
    pub fn observe<T>(&self, id: ValueId<'f, T>) -> Option<&Event> {
        self.events.get(id.slot)
    }
    pub fn events(&self) -> &[Event] {
        &self.events
    }
    pub fn checks(&self) -> usize {
        self.checks
    }
    fn reserve(&mut self, n: usize) -> Result<()> {
        self.events.try_reserve(n).map_err(|_| Error::Storage)
    }
    fn check<T>(&mut self, mut at: usize, id: ValueId<'f, T>) -> Result<()> {
        self.checks = self.checks.saturating_add(1);
        while id.at != at {
            let Some(Event::Child { parent }) = self.events.get(at) else {
                return Err(Error::Unavailable);
            };
            at = *parent;
        }
        Ok(())
    }
    // A trace sanity check for abandoned builders. There are no joins or switches.
    pub fn finish(self) -> Result<Vec<Event>> {
        let blocks = self
            .events
            .iter()
            .filter(|e| matches!(e, Event::Entry | Event::Child { .. }))
            .count();
        let ends = self
            .events
            .iter()
            .filter(|e| matches!(e, Event::Branch { .. } | Event::Return { .. }))
            .count();
        if blocks == ends {
            Ok(self.events)
        } else {
            Err(Error::Unfinished)
        }
    }
}

impl<'f> Open<'f> {
    fn split(self, f: &mut Function<'f>, condition: ValueId<'f, bool>) -> Result<(Self, Self)> {
        f.reserve(3)?;
        let yes = f.events.len();
        f.events.push(Event::Child { parent: self.at });
        let no = f.events.len();
        f.events.push(Event::Child { parent: self.at });
        f.events.push(Event::Branch {
            at: self.at,
            condition: condition.slot,
            yes,
            no,
        });
        Ok((
            Open {
                owner: self.owner,
                at: yes,
            },
            Open {
                owner: self.owner,
                at: no,
            },
        ))
    }
    fn ret(self, f: &mut Function<'f>, value: ValueId<'f, i64>) -> Result<()> {
        f.reserve(1)?;
        f.events.push(Event::Return {
            at: self.at,
            value: value.slot,
        });
        Ok(())
    }
}
pub type Children<'f, P> = (BlockBuilder<'f, Then<P>>, BlockBuilder<'f, Else<P>>);
impl<'f, P> BlockBuilder<'f, P> {
    pub fn builder<'w>(&'w mut self, f: &'w mut Function<'f>) -> Builder<'w, 'f, P> {
        Builder {
            graph: f,
            block: &mut self.open,
            path: PhantomData,
        }
    }
    pub fn with_builder<R>(
        &mut self,
        f: &mut Function<'f>,
        run: impl for<'w> FnOnce(&mut Builder<'w, 'f, P>) -> R,
    ) -> R {
        run(&mut self.builder(f))
    }
    pub fn int_add<X, Y, A, B>(
        &mut self,
        f: &mut Function<'f>,
        x: Value<'f, i64, X>,
        y: Value<'f, i64, Y>,
    ) -> Result<Value<'f, i64, P>>
    where
        X: Reaches<P, A>,
        Y: Reaches<P, B>,
    {
        self.builder(f).int_add(x, y)
    }
    pub fn cond_br_new<S, D>(
        self,
        f: &mut Function<'f>,
        condition: Value<'f, bool, S>,
    ) -> Result<Children<'f, P>>
    where
        S: Reaches<P, D>,
    {
        let (yes, no) = self.open.split(f, condition.id())?;
        Ok((
            BlockBuilder {
                open: yes,
                path: PhantomData,
            },
            BlockBuilder {
                open: no,
                path: PhantomData,
            },
        ))
    }
    pub fn ret<S, D>(self, f: &mut Function<'f>, x: Value<'f, i64, S>) -> Result<()>
    where
        S: Reaches<P, D>,
    {
        self.open.ret(f, x.id())
    }
}

impl<'w, 'f, P> Builder<'w, 'f, P> {
    fn record<T>(&mut self, e: Event) -> Result<Value<'f, T, P>> {
        self.graph.reserve(1)?;
        let slot = self.graph.events.len();
        self.graph.events.push(e);
        Ok(Value {
            id: ValueId {
                owner: self.block.owner,
                slot,
                at: self.block.at,
                ty: PhantomData,
            },
            path: self.path,
        })
    }
    pub fn int_add<X, Y, A, B>(
        &mut self,
        x: Value<'f, i64, X>,
        y: Value<'f, i64, Y>,
    ) -> Result<Value<'f, i64, P>>
    where
        X: Reaches<P, A>,
        Y: Reaches<P, B>,
    {
        self.record(Event::Add {
            at: self.block.at,
            lhs: x.id.slot,
            rhs: y.id.slot,
        })
    }
    pub fn icmp_gt<S, D>(&mut self, x: Value<'f, i64, S>, limit: i64) -> Result<Value<'f, bool, P>>
    where
        S: Reaches<P, D>,
    {
        self.record(Event::Greater {
            at: self.block.at,
            x: x.id.slot,
            limit,
        })
    }
    /// An independent ID carries an exact function and type, but no path evidence.
    pub fn available<T>(&mut self, id: ValueId<'f, T>) -> Result<Value<'f, T, P>> {
        self.graph.check(self.block.at, id)?;
        Ok(Value {
            id,
            path: self.path,
        })
    }
}
