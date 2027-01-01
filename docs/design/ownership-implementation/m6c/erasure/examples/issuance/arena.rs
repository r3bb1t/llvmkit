//! One append-only block. Private storage, no general (slot, marker) constructor.
use super::op::{Bits, Data, Definition, Layout, Operation, Shape};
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
pub struct Inserted<'g, O: Operation<'g>>(Local<'g, O::Out>, Invariant<O>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction(Key);

impl<'g, O: Definition<'g>> Inserted<'g, O> {
    pub fn instruction(&self) -> Instruction {
        Instruction(self.0.0.0)
    }
}

impl<'g, O: Operation<'g>> Inserted<'g, O>
where
    O::Out: Data,
{
    pub fn value(&self) -> Local<'g, O::Out> {
        self.0
    }
}

// The schema owns the only mechanical rewrite from bound operands to slots.
// Extras (such as the field number) are never visited as operands.
macro_rules! schema {
    ($($tag:ident($n:literal $(, $field:ident : $ty:ty)?)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub(super) enum Code<E> {
            $($tag([E; $n] $(, $ty)?)),+
        }
        impl<E> Code<E> {
            fn map<T>(self, f: impl FnMut(E) -> T) -> Code<T> {
                match self {
                    $(Self::$tag(xs $(, $field)?) => Code::$tag(xs.map(f) $(, $field)?)),+
                }
            }
            fn edges(&self) -> &[E] {
                match self {
                    $(Self::$tag(xs, ..) => xs),+
                }
            }
        }
    }
}

schema! {
    Parameter(0), Byte(0, bits: u8), Add(2), Equal(2), Truncate(1), Load(1), Store(2),
    Extract(1, field: u32),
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
    Field,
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

    pub fn bind<'g>(&mut self, _: generativity::Guard<'g>) -> Writer<'_, 'g> {
        Writer {
            graph: self,
            domain: PhantomData,
        }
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

    // A production constant interner would supply this existing entry.
    pub(super) fn existing_byte(&self, bits: u8) -> Option<Local<'g, Bits<8>>> {
        let index = self
            .graph
            .rows
            .iter()
            .position(|r| r.code == Code::Byte([], bits))?;
        let key = Key {
            owner: self.graph.owner,
            index,
        };
        Some(Local(Id(key, Bits, PhantomData), PhantomData))
    }

    pub(super) fn byte_bits(&self, x: Local<'g, Bits<8>>) -> Option<u8> {
        match self.graph.rows.get(x.0.0.index)?.code {
            Code::Byte([], bits) => Some(bits),
            _ => None,
        }
    }

    pub(super) fn insert<O: Operation<'g>>(&mut self, op: O) -> Inserted<'g, O> {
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
        Inserted(Local(Id(key, shape, PhantomData), PhantomData), PhantomData)
    }
}
