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
#[derive(Clone, Copy)]
enum Word {
    X,
    Y,
    Reg(usize),
    Constant(i64),
}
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
enum Row {
    Add(Word, Word),
}
#[derive(Default)]
struct Body {
    started: bool,
    rows: Vec<Row>,
    end: Option<Word>,
}
#[derive(Default)]
pub struct Storage {
    finished: Vec<Body>,
    current: Body,
}
#[derive(Debug)]
pub struct Incomplete;
pub struct ModuleBuilder<'s, O = ()> {
    finished: &'s mut Vec<Body>,
    current: &'s mut Body,
    origin: Exact<O>,
}
impl Storage {
    pub fn module(&mut self) -> Result<ModuleBuilder<'_>, Incomplete> {
        if self.current.end.is_none() && self.current.started {
            return Err(Incomplete);
        }
        Ok(ModuleBuilder {
            finished: &mut self.finished,
            current: &mut self.current,
            origin: PhantomData,
        })
    }
}
pub struct Block<'s, P, O> {
    finished: &'s mut Vec<Body>,
    current: &'s mut Body,
    place: Exact<(P, O)>,
    confinement: PhantomData<Rc<()>>,
}
impl<'s, O> ModuleBuilder<'s, O> {
    fn start<P>(self) -> Block<'s, P, O> {
        if self.current.end.is_some() {
            let slot = self.finished.push_mut(Body::default());
            std::mem::swap(slot, self.current);
        }
        self.current.started = true;
        Block {
            finished: self.finished,
            current: self.current,
            place: PhantomData,
            confinement: PhantomData,
        }
    }
    pub fn open<'v, R>(self, _: &'v mut Context<R>) -> Block<'s, Point<'v, R>, O> {
        self.start()
    }
    pub fn define(
        self,
        run: impl for<'v> FnOnce(Block<'s, Visit<'v>, Origin<'v>>) -> ModuleBuilder<'s, Origin<'v>>,
    ) -> Self {
        let local = ModuleBuilder {
            finished: self.finished,
            current: self.current,
            origin: PhantomData,
        };
        let m = run(local.start());
        Self {
            finished: m.finished,
            current: m.current,
            origin: PhantomData,
        }
    }
    pub fn ir(&self) -> String {
        let mut text = String::new();
        for (n, b) in self.finished.iter().chain([&*self.current]).enumerate() {
            if let Some(result) = b.end {
                text.push_str(&format!("define i64 @sum{n}(i64 %x,i64 %y) {{\n"));
                for (i, row) in b.rows.iter().enumerate() {
                    match row {
                        Row::Add(x, y) => text.push_str(&format!("  %v{i} = add i64 {x}, {y}\n")),
                    }
                }
                text.push_str(&format!("  ret i64 {result}\n}}\n"));
            }
        }
        text
    }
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
impl<'s, P, O> Block<'s, P, O> {
    pub fn params(&self) -> (Int<P>, Int<P>) {
        (Value::new(Word::X), Value::new(Word::Y))
    }
    pub fn literal(&self, n: i64) -> Int<P> {
        Value::new(Word::Constant(n))
    }
    pub fn int_add(&mut self, x: Int<P>, y: Int<P>) -> Int<P> {
        if let (Word::Constant(a), Word::Constant(b)) = (x.raw, y.raw) {
            return self.literal(a.wrapping_add(b));
        }
        let row = self.current.rows.len();
        self.current.rows.push(Row::Add(x.raw, y.raw));
        Value::new(Word::Reg(row))
    }
    pub fn ret(self, x: Int<P>) -> ModuleBuilder<'s, O> {
        self.current.end = Some(x.raw);
        ModuleBuilder {
            current: self.current,
            finished: self.finished,
            origin: PhantomData,
        }
    }
}
