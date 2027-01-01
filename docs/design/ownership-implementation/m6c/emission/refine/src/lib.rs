//! Isolated, restricted grammar for the instruction ergonomics experiments.
#![forbid(unsafe_code)]
use std::{cell::Cell, marker::PhantomData, rc::Rc};

type Exact<T> = PhantomData<fn(T) -> T>;
thread_local! { static HELD:Cell<bool>=const {Cell::new(false)}; }
pub struct Local(PhantomData<Rc<()>>);
pub struct Scoped<'root>(Exact<&'root ()>);
pub struct Context<R = Local> {
    local: bool,
    stamp: Exact<R>,
    confinement: PhantomData<Rc<()>>,
}
#[derive(Debug, PartialEq)]
pub struct Busy;
impl Context {
    pub fn try_current() -> Result<Self, Busy> {
        match HELD.try_with(|h| h.replace(true)) {
            Ok(false) => Ok(Self {
                local: true,
                stamp: PhantomData,
                confinement: PhantomData,
            }),
            _ => Err(Busy),
        }
    }
    pub fn scope<T>(run: impl for<'root> FnOnce(Context<Scoped<'root>>) -> T) -> T {
        run(Context {
            local: false,
            stamp: PhantomData,
            confinement: PhantomData,
        })
    }
}
impl<R> Drop for Context<R> {
    fn drop(&mut self) {
        if self.local {
            let _ = HELD.try_with(|h| h.set(false));
        }
    }
}

/// Only an exclusive context borrow can open a point in this namespace.
pub struct Point<'v, R>(Exact<(&'v (), R)>, PhantomData<Rc<()>>);
pub struct Visit<'root>(Exact<&'root ()>, PhantomData<Rc<()>>);
pub struct Origin<'root>(Exact<&'root ()>);

pub struct Value<P, T> {
    raw: Word,
    stamp: Exact<(P, T)>,
    confinement: PhantomData<Rc<()>>,
}
impl<P, T> Clone for Value<P, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<P, T> Copy for Value<P, T> {}
impl<P, T> Value<P, T> {
    fn new(raw: Word) -> Self {
        Self {
            raw,
            stamp: PhantomData,
            confinement: PhantomData,
        }
    }
}
pub type Int<P> = Value<P, i64>;
mod definitions;
pub use definitions::*;

#[derive(Clone, Copy)]
enum Word {
    X,
    Y,
    Reg(usize),
    Constant(i64),
}
impl std::fmt::Display for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::X => f.write_str("%x"),
            Self::Y => f.write_str("%y"),
            Self::Constant(n) => n.fmt(f),
            Self::Reg(i) => write!(f, "%v{i}"),
        }
    }
}
enum Row {
    Add(Word, Word),
    FNeg(Word),
}
impl Row {
    fn print(&self, i: usize) -> String {
        match self {
            Self::Add(x, y) => format!("  %v{i} = add i64 {x}, {y}\n"),
            Self::FNeg(x) => format!("  %v{i} = fneg double {x}\n"),
        }
    }
}
/// An exclusive reborrow for instruction helpers.
pub struct Emitter<'a, P> {
    rows: &'a mut Vec<Row>,
    point: Exact<P>,
    confinement: PhantomData<Rc<()>>,
}
impl<P> Emitter<'_, P> {
    fn push(&mut self, row: Row) -> Word {
        let slot = self.rows.len();
        self.rows.push(row);
        Word::Reg(slot)
    }
    pub fn literal(&self, n: i64) -> Int<P> {
        Value::new(Word::Constant(n))
    }
    pub fn int_add(&mut self, x: Int<P>, y: Int<P>) -> Int<P> {
        if let (Word::Constant(a), Word::Constant(b)) = (x.raw, y.raw) {
            return self.literal(a.wrapping_add(b));
        }
        Value::new(self.push(Row::Add(x.raw, y.raw)))
    }
    pub fn fneg(&mut self, v: Value<P, f64>) -> Value<P, f64> {
        Value::new(self.push(Row::FNeg(v.raw)))
    }
}
