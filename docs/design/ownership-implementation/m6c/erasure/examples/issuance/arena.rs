//! One append-only block. Private storage, no general (slot, marker) constructor.
use super::op::{Data, Layout, Operation, Shape};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

type Invariant<T> = PhantomData<fn(T) -> T>;
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Key {
    owner: u64,
    index: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Id<S>(Key, S, Invariant<S>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Local<'g, S>(Id<S>, Invariant<&'g ()>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Operand<'g>(Key, Invariant<&'g ()>);

impl<'g, S: Data> Local<'g, S> {
    pub fn save(self) -> Id<S> {
        self.0
    }

    pub fn shape(self) -> S {
        self.0.1
    }

    pub(super) fn operand(self) -> Operand<'g> {
        Operand(self.0.0, PhantomData)
    }
}

// A single key. A store has an instruction identity but no value projection.
#[derive(Clone, Copy)]
pub struct Inserted<'g, S>(Local<'g, S>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction(Key);

impl<S> Inserted<'_, S> {
    pub fn instruction(&self) -> Instruction {
        Instruction(self.0.0.0)
    }
}

impl<'g, S: Data> Inserted<'g, S> {
    pub fn value(self) -> Local<'g, S> {
        self.0
    }
}

// The same schema is used locally, in storage and with unit operands in tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Code<E> {
    Parameter,
    Add([E; 2]),
    Equal([E; 2]),
    Truncate([E; 1]),
    Load([E; 1]),
    Store([E; 2]),
    Extract([E; 1], u32),
}

impl<E> Code<E> {
    fn map<T>(self, f: impl FnMut(E) -> T) -> Code<T> {
        match self {
            Self::Parameter => Code::Parameter,
            Self::Add(xs) => Code::Add(xs.map(f)),
            Self::Equal(xs) => Code::Equal(xs.map(f)),
            Self::Truncate(xs) => Code::Truncate(xs.map(f)),
            Self::Load(xs) => Code::Load(xs.map(f)),
            Self::Store(xs) => Code::Store(xs.map(f)),
            Self::Extract(xs, n) => Code::Extract(xs.map(f), n),
        }
    }

    fn edges(&self) -> &[E] {
        match self {
            Self::Parameter => &[],
            Self::Add(xs) | Self::Equal(xs) | Self::Store(xs) => xs,
            Self::Truncate(xs) | Self::Load(xs) | Self::Extract(xs, _) => xs,
        }
    }
}

struct Row {
    ty: Layout,
    code: Code<usize>,
}

#[derive(Clone, Copy)]
struct Use {
    def: usize,
    user: usize,
    ordinal: usize,
}

pub struct Graph {
    owner: u64,
    rows: Vec<Row>,
    uses: Vec<Use>,
}

pub struct Writer<'a, 'g> {
    graph: &'a mut Graph,
    domain: Invariant<&'g ()>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Foreign,
    Absent,
    Exhausted,
    Width,
    Mismatch,
}

impl Graph {
    pub fn new() -> Result<Self, Error> {
        let owner = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| Error::Exhausted)?;
        Ok(Self {
            owner,
            rows: Vec::new(),
            uses: Vec::new(),
        })
    }

    pub fn visit<R>(&mut self, call: impl for<'g> FnOnce(&mut Writer<'_, 'g>) -> R) -> R {
        call(&mut Writer {
            graph: self,
            domain: PhantomData,
        })
    }

    fn row(&self, key: Key) -> Result<&Row, Error> {
        if key.owner != self.owner {
            return Err(Error::Foreign);
        }
        self.rows.get(key.index).ok_or(Error::Absent)
    }

    pub fn inspect(&self, inst: Instruction) -> Result<(Code<()>, Layout), Error> {
        let row = self.row(inst.0)?;
        Ok((row.code.map(|_| ()), row.ty))
    }

    pub fn occurrences<S: Data>(
        &self,
        id: Id<S>,
    ) -> Result<impl Iterator<Item = (Instruction, usize)>, Error> {
        self.row(id.0)?;
        Ok(self
            .uses
            .iter()
            .filter(move |edge| edge.def == id.0.index)
            .map(|edge| {
                (
                    Instruction(Key {
                        owner: self.owner,
                        index: edge.user,
                    }),
                    edge.ordinal,
                )
            }))
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.rows.len(), self.uses.len())
    }
}

// Unexposed. No user callback, custom drop or guard loan between these writes.
struct Pending<'a> {
    graph: &'a mut Graph,
    rows: usize,
    uses: usize,
    done: bool,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if !self.done {
            self.graph.uses.truncate(self.uses);
            self.graph.rows.truncate(self.rows);
        }
    }
}

impl<'g> Writer<'_, 'g> {
    pub fn resolve<S: Data>(&self, id: Id<S>) -> Result<Local<'g, S>, Error> {
        self.graph.row(id.0)?;
        Ok(Local(id, PhantomData))
    }

    pub(super) fn insert<O: Operation<'g>>(&mut self, op: O) -> Inserted<'g, O::Out> {
        let shape = op.result();
        let row = Row {
            ty: shape.layout(),
            code: op.code().map(|arg| arg.0.index),
        };
        let mut edit = Pending {
            rows: self.graph.rows.len(),
            uses: self.graph.uses.len(),
            graph: self.graph,
            done: false,
        };
        let key = Key {
            owner: edit.graph.owner,
            index: edit.rows,
        };
        for (ordinal, &def) in row.code.edges().iter().enumerate() {
            edit.graph.uses.push(Use {
                def,
                user: key.index,
                ordinal,
            });
        }
        edit.graph.rows.push(row);
        edit.done = true;
        Inserted(Local(Id(key, shape, PhantomData), PhantomData))
    }
}
