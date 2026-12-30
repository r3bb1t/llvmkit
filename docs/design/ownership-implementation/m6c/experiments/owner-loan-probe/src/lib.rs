#![forbid(unsafe_code)]
//! One append-only function per graph. All Graph instances have the same type.
pub use generativity::{Guard, make_guard};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Exhausted,
    Storage,
    Foreign,
    OtherBlock,
    Missing,
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    owner: u64,
    block: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntId<W> {
    place: Place,
    index: usize,
    width: PhantomData<fn(W) -> W>,
}

#[derive(Debug)]
pub struct Block(Place);

// The parameter of each independent block is followed by local additions.
struct Stream {
    parameter: IntId<i64>,
    adds: Vec<[IntId<i64>; 2]>,
}

pub struct Graph {
    owner: u64,
    streams: Vec<Stream>,
}

pub struct Bound<'g, 's> {
    graph: &'g mut Graph,
    session: generativity::Id<'s>,
}

type Invariant<'a> = PhantomData<fn(&'a ()) -> &'a ()>;

pub struct Writer<'p, 's> {
    stream: &'p mut Stream,
    session: generativity::Id<'s>,
    point: Invariant<'p>,
}

#[derive(Clone, Copy)]
pub struct Int<'p, 's, W> {
    id: IntId<W>,
    _session: generativity::Id<'s>,
    point: Invariant<'p>,
}

impl<W> Int<'_, '_, W> {
    pub fn id(self) -> IntId<W> {
        self.id
    }
}

impl Graph {
    pub fn new() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let owner = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| Error::Exhausted)?;
        Ok(Self {
            owner,
            streams: Vec::new(),
        })
    }

    pub fn block(&mut self) -> Result<Block> {
        let place = Place {
            owner: self.owner,
            block: self.streams.len(),
        };
        self.streams.try_reserve(1).map_err(|_| Error::Storage)?;
        self.streams.push(Stream {
            parameter: IntId {
                place,
                index: 0,
                width: PhantomData,
            },
            adds: Vec::new(),
        });
        Ok(Block(place))
    }

    pub fn bind<'s>(&mut self, fresh: Guard<'s>) -> Bound<'_, 's> {
        Bound {
            graph: self,
            session: fresh.into(),
        }
    }

    pub fn with_writer<R>(
        &mut self,
        block: &mut Block,
        run: impl for<'p, 's> FnOnce(&mut Writer<'p, 's>) -> Result<R>,
    ) -> Result<R> {
        make_guard!(fresh);
        run(&mut self.bind(fresh).writer(block)?)
    }
}

impl<'s> Bound<'_, 's> {
    pub fn writer<'p>(&'p mut self, block: &'p mut Block) -> Result<Writer<'p, 's>> {
        if block.0.owner != self.graph.owner {
            return Err(Error::Foreign);
        }
        let stream = self
            .graph
            .streams
            .get_mut(block.0.block)
            .ok_or(Error::Missing)?;
        Ok(Writer {
            stream,
            session: self.session,
            point: PhantomData,
        })
    }
}

impl<'p, 's> Writer<'p, 's> {
    pub fn parameter(&self) -> Int<'p, 's, i64> {
        Int {
            id: self.stream.parameter,
            _session: self.session,
            point: PhantomData,
        }
    }

    pub fn admit(&self, id: IntId<i64>) -> Result<Int<'p, 's, i64>> {
        let place = self.stream.parameter.place;
        if id.place.owner != place.owner {
            return Err(Error::Foreign);
        }
        if id.place.block != place.block {
            return Err(Error::OtherBlock);
        }
        Ok(Int {
            id,
            _session: self.session,
            point: PhantomData,
        })
    }

    pub fn with_position<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
        run(self)
    }

    pub fn int_add(
        &mut self,
        a: Int<'p, 's, i64>,
        b: Int<'p, 's, i64>,
    ) -> Result<Int<'p, 's, i64>> {
        self.stream
            .adds
            .try_reserve(1)
            .map_err(|_| Error::Storage)?;
        self.stream.adds.push([a.id, b.id]);
        Ok(Int {
            id: IntId {
                index: self.stream.adds.len(),
                ..self.stream.parameter
            },
            _session: self.session,
            point: PhantomData,
        })
    }
}
