//! Isolated, restricted grammar for the instruction ergonomics experiments.
#![forbid(unsafe_code)]
pub use llvmkit_ir::{DynBrand, ModuleBrand};
#[cfg(feature = "legacy-claim")]
use std::cell::Cell;
use std::{marker::PhantomData, rc::Rc};

type Exact<T> = PhantomData<fn(T) -> T>;
#[cfg(feature = "legacy-claim")]
thread_local! { static HELD:Cell<bool>=const {Cell::new(false)}; }
pub struct Local(PhantomData<Rc<()>>);
pub struct Scoped<'root>(Exact<&'root ()>);
pub struct Context<R = Local> {
    #[cfg(feature = "legacy-claim")]
    local: bool,
    stamp: Exact<R>,
    confinement: PhantomData<Rc<()>>,
}
#[derive(Debug, PartialEq)]
pub struct Busy;
impl Context {
    #[cfg(feature = "legacy-claim")]
    pub fn try_current() -> Result<Self, Busy> {
        match HELD.try_with(|h| h.replace(true)) {
            Ok(false) => Ok(Self {
                #[cfg(feature = "legacy-claim")]
                local: true,
                stamp: PhantomData,
                confinement: PhantomData,
            }),
            _ => Err(Busy),
        }
    }
    pub fn scope<T>(run: impl for<'root> FnOnce(Context<Scoped<'root>>) -> T) -> T {
        run(Context {
            #[cfg(feature = "legacy-claim")]
            local: false,
            stamp: PhantomData,
            confinement: PhantomData,
        })
    }
}
pub struct Left<'root, R>(Exact<(&'root (), R)>);
pub struct Right<'root, R>(Exact<(&'root (), R)>);
pub type Split<'root, R> = (Context<Left<'root, R>>, Context<Right<'root, R>>);
impl<R> Context<R> {
    /// Two independent ordinary contexts for the duration of this loan.
    pub fn split(&mut self) -> Split<'_, R> {
        fn child<T>() -> Context<T> {
            Context {
                #[cfg(feature = "legacy-claim")]
                local: false,
                stamp: PhantomData,
                confinement: PhantomData,
            }
        }
        (child(), child())
    }
}
#[cfg(feature = "legacy-claim")]
impl<R> Drop for Context<R> {
    fn drop(&mut self) {
        if self.local {
            let _ = HELD.try_with(|h| h.set(false));
        }
    }
}

/// Only an exclusive context borrow can open a point in this namespace.
pub struct Point<'v, R, B: ModuleBrand = DynBrand>(Exact<(&'v (), R, B)>, PhantomData<Rc<()>>);
pub struct Visit<'root, B: ModuleBrand = DynBrand>(Exact<(&'root (), B)>, PhantomData<Rc<()>>);
pub struct Origin<'root>(Exact<&'root ()>);

mod memory;
pub use memory::*;
mod math;
pub use math::*;
pub struct Value<P, T: Shape> {
    facts: T::Facts,
    raw: Word,
    stamp: Exact<(P, T)>,
    confinement: PhantomData<Rc<()>>,
}
impl<P, T: Shape> Clone for Value<P, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<P, T: Shape> Copy for Value<P, T> {}
impl<P, T: Shape> Value<P, T> {
    fn new(raw: Word) -> Self
    where
        T: Shape<Facts = ()>,
    {
        Self::from_parts(raw, ())
    }
    fn from_parts(raw: Word, facts: T::Facts) -> Self {
        Self {
            facts,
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
    Binary(math::Op, u32, Word, Word),
    Memory(memory::Memory),
    FNeg(Word),
    Zext(Word, u32),
    Trunc(u32, Word),
}
impl Row {
    fn print(&self, i: usize) -> String {
        match self {
            Self::Binary(op, bits, x, y) => {
                format!("  %v{i} = {} i{bits} {x}, {y}\n", op.mnemonic())
            }
            Self::Zext(x, n) => format!("  %v{i} = zext i64 {x} to i{n}\n"),
            Self::Trunc(n, x) => format!("  %v{i} = trunc i{n} {x} to i64\n"),
            Self::Memory(m) => m.print(i),
            Self::FNeg(x) => format!("  %v{i} = fneg double {x}\n"),
        }
    }
}
/// An exclusive reborrow for instruction helpers.
pub struct Emitter<'a, P> {
    rows: &'a mut Vec<Row>,
    schemas: &'a mut memory::Schemas,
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
    pub fn fneg(&mut self, v: Value<P, f64>) -> Value<P, f64> {
        Value::new(self.push(Row::FNeg(v.raw)))
    }
}
