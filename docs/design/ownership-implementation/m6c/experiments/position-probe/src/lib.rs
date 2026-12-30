#![forbid(unsafe_code)]
//! Rust type experiment only. A fixed entry, an immutable argument, and append-only traces.
//! Each non-entry block represents one pending i64 input. No arbitrary edits or cursor movement.
use generativity::Id;
pub use generativity::{Guard, make_guard};
use std::{collections::TryReserveError, marker::PhantomData};

type Alloc<T> = Result<T, TryReserveError>;
type Invariant<T> = PhantomData<fn(T) -> T>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueId<'f, T> {
    owner: Id<'f>,
    slot: usize,
    ty: Invariant<T>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Available<'p, 'f, T> {
    value: ValueId<'f, T>,
    point: Invariant<&'p ()>,
}
impl<'f, T> Available<'_, 'f, T> {
    pub fn id(self) -> ValueId<'f, T> {
        self.value
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Label<'f> {
    _owner: Id<'f>,
    block: usize,
}
#[derive(Debug)]
pub struct Open<'f> {
    _owner: Id<'f>,
    block: usize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Entry,
    Argument,
    Literal32(i32),
    Input,
    Add {
        block: usize,
        left: usize,
        right: usize,
    },
    Edge {
        from: usize,
        to: usize,
        arg: usize,
    },
    Split {
        from: usize,
        left: usize,
        right: usize,
        arg: usize,
    },
    Ret {
        block: usize,
        value: usize,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Admission {
    NoEvidence,
    UnknownValue,
}
pub struct Function<'f> {
    owner: Id<'f>,
    trace: Vec<Event>,
    entry: usize,
    argument: ValueId<'f, i64>,
    checks: usize,
}
impl<'f> Function<'f> {
    pub fn new(key: Guard<'f>) -> Alloc<(Self, Open<'f>)> {
        let owner = key.into();
        let mut trace = Vec::new();
        trace.try_reserve(2)?;
        let entry = trace.len();
        trace.push(Event::Entry);
        let argument = ValueId {
            owner,
            slot: trace.len(),
            ty: PhantomData,
        };
        trace.push(Event::Argument);
        Ok((
            Self {
                owner,
                trace,
                entry,
                argument,
                checks: 0,
            },
            Open {
                _owner: owner,
                block: entry,
            },
        ))
    }
    fn append<T>(&mut self, e: Event) -> Alloc<ValueId<'f, T>> {
        self.trace.try_reserve(1)?;
        let slot = self.trace.len();
        self.trace.push(e);
        Ok(ValueId {
            owner: self.owner,
            slot,
            ty: PhantomData,
        })
    }
    pub fn arg(&self) -> ValueId<'f, i64> {
        self.argument
    }
    pub fn literal32(&mut self, v: i32) -> Alloc<ValueId<'f, i32>> {
        self.append(Event::Literal32(v))
    }
    pub fn block(&mut self) -> Alloc<(Open<'f>, Label<'f>, ValueId<'f, i64>)> {
        let p = self.append(Event::Input)?;
        Ok((
            Open {
                _owner: self.owner,
                block: p.slot,
            },
            Label {
                _owner: self.owner,
                block: p.slot,
            },
            p,
        ))
    }
    pub fn trace(&self) -> &[Event] {
        &self.trace
    }
    pub fn checks(&self) -> usize {
        self.checks
    }
}

// The entire function, not an individual block in an otherwise splittable arena,
// is exclusively borrowed for 'p. No public method can reposition this loan.
pub struct Writer<'p, 'f> {
    function: &'p mut Function<'f>,
    block: usize,
    point: Invariant<&'p ()>,
}
// Only this builder owns the open-block permission. Its writer is the same narrow view.
pub struct Builder<'p, 'f> {
    writer: Writer<'p, 'f>,
    open: Open<'f>,
}
impl<'f> Open<'f> {
    pub fn writer<'p>(&'p mut self, f: &'p mut Function<'f>) -> Writer<'p, 'f> {
        Writer {
            function: f,
            block: self.block,
            point: PhantomData,
        }
    }
    pub fn begin<'p>(self, f: &'p mut Function<'f>) -> Builder<'p, 'f> {
        Builder {
            writer: Writer {
                function: f,
                block: self.block,
                point: PhantomData,
            },
            open: self,
        }
    }
}
impl<'p, 'f> Writer<'p, 'f> {
    fn admit<T>(&self, id: ValueId<'f, T>) -> Available<'p, 'f, T> {
        Available {
            value: id,
            point: PhantomData,
        }
    }
    pub fn arg(&self) -> Available<'p, 'f, i64> {
        self.admit(self.function.argument)
    }
    pub fn available<T>(&mut self, id: ValueId<'f, T>) -> Result<Available<'p, 'f, T>, Admission> {
        // Instrumentation, not part of the proof.
        self.function.checks = self.function.checks.saturating_add(1);
        let admitted = match self.function.trace.get(id.slot) {
            Some(Event::Argument | Event::Literal32(_)) => true,
            Some(Event::Input) => id.slot == self.block,
            Some(Event::Add { block, .. }) => *block == self.block || *block == self.function.entry,
            _ => return Err(Admission::UnknownValue),
        };
        if admitted {
            Ok(self.admit(id))
        } else {
            Err(Admission::NoEvidence)
        }
    }
    // No position check or owner equality check in int_add.
    // Only i32 and i64 value constructors exist in this isolated API.
    pub fn int_add<T>(
        &mut self,
        x: Available<'p, 'f, T>,
        y: Available<'p, 'f, T>,
    ) -> Alloc<Available<'p, 'f, T>> {
        let id = self.function.append(Event::Add {
            block: self.block,
            left: x.value.slot,
            right: y.value.slot,
        })?;
        Ok(self.admit(id))
    }
    pub fn with_position<R>(&mut self, op: impl for<'q> FnOnce(&mut Writer<'q, 'f>) -> R) -> R {
        op(&mut Writer {
            function: self.function,
            block: self.block,
            point: PhantomData,
        })
    }
    // Explicit, check-free projection down to the same append position.
    pub fn with_value<T, R>(
        &mut self,
        v: Available<'p, 'f, T>,
        op: impl for<'q> FnOnce(&mut Writer<'q, 'f>, Available<'q, 'f, T>) -> R,
    ) -> R {
        self.with_position(|w| op(w, w.admit(v.id())))
    }
    // The returned proof must have been established by the nested writer. The same
    // immutable insertion target and append-only authority make this projection valid.
    pub fn with_result<T, U>(
        &mut self,
        v: Available<'p, 'f, T>,
        op: impl for<'q> FnOnce(
            &mut Writer<'q, 'f>,
            Available<'q, 'f, T>,
        ) -> Alloc<Available<'q, 'f, U>>,
    ) -> Alloc<Available<'p, 'f, U>> {
        let id = self.with_value(v, |inner, x| op(inner, x).map(Available::id))?;
        Ok(self.admit(id))
    }
    pub fn trace(&self) -> &[Event] {
        &self.function.trace
    }
}
pub type Finish<'f> = Result<(), (Open<'f>, TryReserveError)>;
impl<'p, 'f> Builder<'p, 'f> {
    pub fn body(&mut self) -> &mut Writer<'p, 'f> {
        &mut self.writer
    }
    fn finish(self, e: Event) -> Finish<'f> {
        self.writer
            .function
            .append::<()>(e)
            .map(|_| ())
            .map_err(|err| (self.open, err))
    }
    pub fn ret(self, v: Available<'p, 'f, i64>) -> Finish<'f> {
        let event = Event::Ret {
            block: self.open.block,
            value: v.value.slot,
        };
        self.finish(event)
    }
    pub fn branch(self, to: Label<'f>, v: Available<'p, 'f, i64>) -> Finish<'f> {
        let event = Event::Edge {
            from: self.open.block,
            to: to.block,
            arg: v.value.slot,
        };
        self.finish(event)
    }
    // A trace fork both of whose edges supply the same prepared value. No condition modeled.
    pub fn split(self, l: Label<'f>, r: Label<'f>, v: Available<'p, 'f, i64>) -> Finish<'f> {
        let event = Event::Split {
            from: self.open.block,
            left: l.block,
            right: r.block,
            arg: v.value.slot,
        };
        self.finish(event)
    }
}
