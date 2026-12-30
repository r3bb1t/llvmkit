#![forbid(unsafe_code)]
//! Isolated type experiment. This is a trace, not an IR implementation.
//! The trace stores no runtime owner number. Slots intentionally restart in each function.
use generativity::Id;
pub use generativity::{Guard, make_guard};
use std::collections::TryReserveError;
use std::marker::PhantomData;

mod sealed {
    pub trait Scalar {}
}
pub trait Scalar: sealed::Scalar + Copy {}
pub trait Integer: Scalar {}
impl sealed::Scalar for i32 {}
impl sealed::Scalar for i64 {}
impl sealed::Scalar for bool {}
impl Scalar for i32 {}
impl Scalar for i64 {}
impl Scalar for bool {}
impl Integer for i32 {}
impl Integer for i64 {}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Event {
    Entry,
    Argument64,
    Block,
    Const32(i32),
    Const64(i64),
    Flag(bool),
    Add {
        block: usize,
        lhs: usize,
        rhs: usize,
    },
    Branch {
        block: usize,
        dest: usize,
        arg: usize,
    },
    Return {
        block: usize,
        value: usize,
    },
}

type Alloc<T> = Result<T, TryReserveError>;
#[derive(Debug, Clone, Copy)]
struct Slot<'f> {
    _owner: Id<'f>,
    index: usize,
}
type Marker<T> = PhantomData<fn(T) -> T>;
#[derive(Clone, Copy, Debug)]
pub struct Value<'f, T>(Slot<'f>, Marker<T>);
#[derive(Clone, Copy, Debug)]
pub struct Label<'f, T>(Slot<'f>, Marker<T>);
#[derive(Debug)]
pub struct Open<'f>(Slot<'f>); // deliberately neither Copy nor Clone

struct Graph<'f> {
    owner: Id<'f>,
    events: Vec<Event>,
}
impl<'f> Graph<'f> {
    fn append(&mut self, e: Event) -> Alloc<Slot<'f>> {
        self.events.try_reserve(1)?;
        let slot = Slot {
            _owner: self.owner,
            index: self.events.len(),
        };
        self.events.push(e);
        Ok(slot)
    }
}
pub struct Function<'f, R> {
    graph: Graph<'f>,
    arg: Value<'f, i64>,
    ret: Marker<R>,
}
impl<'f, R: Scalar> Function<'f, R> {
    pub fn new(guard: Guard<'f>) -> Alloc<(Self, Open<'f>)> {
        let mut graph = Graph {
            owner: guard.into(),
            events: Vec::new(),
        };
        let entry = Open(graph.append(Event::Entry)?);
        let arg = Value(graph.append(Event::Argument64)?, PhantomData);
        Ok((
            Self {
                graph,
                arg,
                ret: PhantomData,
            },
            entry,
        ))
    }
    pub fn arg(&self) -> Value<'f, i64> {
        self.arg
    }
    // A one-parameter destination for this experiment. Its input has a block-local slot.
    pub fn block<T: Scalar>(&mut self) -> Alloc<(Open<'f>, Label<'f, T>, Value<'f, T>)> {
        let slot = self.graph.append(Event::Block)?;
        Ok((
            Open(slot),
            Label(slot, PhantomData),
            Value(slot, PhantomData),
        ))
    }
    pub fn events(&self) -> &[Event] {
        &self.graph.events
    }
    pub fn constant32(&mut self, v: i32) -> Alloc<Value<'f, i32>> {
        Ok(Value(self.graph.append(Event::Const32(v))?, PhantomData))
    }
    pub fn constant64(&mut self, v: i64) -> Alloc<Value<'f, i64>> {
        Ok(Value(self.graph.append(Event::Const64(v))?, PhantomData))
    }
    pub fn flag(&mut self, v: bool) -> Alloc<Value<'f, bool>> {
        Ok(Value(self.graph.append(Event::Flag(v))?, PhantomData))
    }
}

pub struct Arithmetic<'w, 'f> {
    graph: &'w mut Graph<'f>,
    block: Slot<'f>,
}
pub struct Branch<'w, 'f> {
    graph: &'w mut Graph<'f>,
    block: Open<'f>,
}
pub struct Return<'w, 'f, R> {
    graph: &'w mut Graph<'f>,
    block: Open<'f>,
    ret: Marker<R>,
}
pub type Finish<'f> = Result<(), (Open<'f>, TryReserveError)>;

impl<'f> Open<'f> {
    pub fn writer<'w, R>(&'w mut self, f: &'w mut Function<'f, R>) -> Arithmetic<'w, 'f> {
        Arithmetic {
            graph: &mut f.graph,
            block: self.0,
        }
    }
    pub fn with_writer<R, T>(
        &mut self,
        f: &mut Function<'f, R>,
        op: impl for<'w> FnOnce(&mut Arithmetic<'w, 'f>) -> T,
    ) -> T {
        op(&mut self.writer(f))
    }
    pub fn branch<'w, R>(self, f: &'w mut Function<'f, R>) -> Branch<'w, 'f> {
        Branch {
            graph: &mut f.graph,
            block: self,
        }
    }
    pub fn returning<'w, R>(self, f: &'w mut Function<'f, R>) -> Return<'w, 'f, R> {
        Return {
            graph: &mut f.graph,
            block: self,
            ret: PhantomData,
        }
    }
    fn finish(self, g: &mut Graph<'f>, e: Event) -> Finish<'f> {
        g.append(e).map(|_| ()).map_err(|err| (self, err))
    }
}
impl<'f> Arithmetic<'_, 'f> {
    // Owner equality and exact width only. No dominance check is modeled here.
    pub fn int_add<T: Integer>(&mut self, a: Value<'f, T>, b: Value<'f, T>) -> Alloc<Value<'f, T>> {
        let slot = self.graph.append(Event::Add {
            block: self.block.index,
            lhs: a.0.index,
            rhs: b.0.index,
        })?;
        Ok(Value(slot, PhantomData))
    }
}
impl<'f> Branch<'_, 'f> {
    pub fn to<T: Scalar>(self, dest: Label<'f, T>, arg: Value<'f, T>) -> Finish<'f> {
        let e = Event::Branch {
            block: self.block.0.index,
            dest: dest.0.index,
            arg: arg.0.index,
        };
        self.block.finish(self.graph, e)
    }
}
impl<'f, R> Return<'_, 'f, R> {
    pub fn value(self, v: Value<'f, R>) -> Finish<'f> {
        let e = Event::Return {
            block: self.block.0.index,
            value: v.0.index,
        };
        self.block.finish(self.graph, e)
    }
}
