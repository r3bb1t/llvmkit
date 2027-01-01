//! An isolated type/diagnostic laboratory. String and Vec transcript, not production
//! publication or D18 evidence. No external emitter dependency.
#![forbid(unsafe_code)]
pub use fields::IrStruct;
use std::{
    marker::PhantomData,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicU64, Ordering},
};
mod numbers;
mod vectors;
pub use numbers::*;
pub use vectors::*;
mod memory;
pub use memory::*;
mod lists;
mod session;
mod symbols;
pub use lists::*;
pub use session::*;
pub use symbols::*;

type Inv<T> = PhantomData<fn(T) -> T>;
mod private {
    pub trait Closed {}
    pub struct Key(pub(super) ());
}
use private::Key;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    OwnerExhausted,
    Collision,
    InvalidName,
    Reserved,
    Absent,
    Signature,
    Defined,
    Foreign,
    Closed,
    Incomplete,
    Width,
    Unequal,
    Overflow,
    Uninitialized,
    Interrupted,
    Unsupported,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Atom {
    Param(usize),
    Temp(usize),
    Constant(u128),
    Signed(i64),
    Global(usize),
    Null,
    Poison,
}
impl std::fmt::Display for Atom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Param(i) => write!(f, "%p{i}"),
            Self::Temp(i) => write!(f, "%t{i}"),
            Self::Signed(n) => write!(f, "{n}"),
            Self::Constant(n) => write!(f, "{n}"),
            Self::Poison => write!(f, "poison"),
            Self::Null => write!(f, "null"),
            Self::Global(n) => write!(f, "@{n}"),
        }
    }
}
mod storage {
    use super::Atom;
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct Source {
        pub(super) owner: u64,
        pub(super) body: usize,
        pub(super) atom: Atom,
    }
}
use storage::Source;

/// A source spelling chooses one closed mathematical representation.
pub trait Type: 'static {
    type Key: Kind;
}
/// Only the library implements Kind. Even inferred associated types cannot
/// mint or extract an operand. All wiring methods require the private key.
pub trait Kind: private::Closed + 'static + Sized {
    const CHECK: () = ();
    type Value<P>: Copy;
    fn ir() -> String;
    #[doc(hidden)]
    fn wrap<P>(_: Key, raw: Source) -> Self::Value<P>;
    #[doc(hidden)]
    fn raw<P>(_: Key, value: Self::Value<P>) -> Source;
}
type Local<T, P> = <<T as Type>::Key as Kind>::Value<P>;
fn ty<T: Type>() -> String {
    T::Key::ir()
}
fn wrap<T: Type, P>(x: Source) -> Local<T, P> {
    T::Key::wrap(Key(()), x)
}
fn raw<T: Type, P>(x: Local<T, P>) -> Source {
    T::Key::raw(Key(()), x)
}

pub struct Module {
    owner: u64,
    bodies: Vec<Body>,
    unnamed: usize,
    attached: Vec<Attachment>,
}
struct Body {
    owner: u64,
    body: usize,
    label: std::sync::Arc<str>,
    global: bool,
    joined: bool,
    header: String,
    signature: std::any::TypeId,
    defined: bool,
    done: bool,
    lines: Vec<String>,
    next: usize,
    admissions: usize,
}
impl Body {
    fn source(&self, atom: Atom) -> Source {
        Source {
            owner: self.owner,
            body: self.body,
            atom,
        }
    }
    fn emit(&mut self, inst: String) -> Source {
        let dst = self.source(Atom::Temp(self.next));
        self.lines.push(format!("  {} = {inst}", dst.atom));
        self.next += 1;
        dst
    }
    fn admits(&mut self, x: Source) -> Result<(), Error> {
        self.admissions += 1;
        if self.owner != x.owner || self.body != x.body {
            Err(Error::Foreign)
        } else {
            Ok(())
        }
    }
}
pub struct Root<'a>(Inv<&'a ()>);
pub struct Lexical<'a>(Inv<&'a ()>);
pub struct Point<'a, R>(Inv<(&'a (), R)>);
pub struct Bound<'a, R> {
    module: &'a mut Module,
    stamp: Inv<R>,
}
pub struct Function<'a, S, P> {
    attached: &'a mut Vec<Attachment>,
    body: &'a mut Body,
    stamp: Inv<(S, P)>,
}
pub struct Block<'a, S, P> {
    emit: Emitter<'a, P>,
    stamp: Inv<S>,
}
pub struct Emitter<'a, P> {
    body: &'a mut Body,
    stamp: Inv<P>,
}
#[doc(hidden)]
pub use generativity::make_guard;
#[macro_export]
macro_rules! bind_module {
    ($name:ident=$owner:expr) => {
        $crate::make_guard!(g);
        let mut $name = $crate::bind($owner, g);
    };
}
#[doc(hidden)]
pub fn bind<'a, 'r>(module: &'a mut Module, _: generativity::Guard<'r>) -> Bound<'a, Lexical<'r>> {
    Bound {
        module,
        stamp: PhantomData,
    }
}
static NEXT: AtomicU64 = AtomicU64::new(1);
impl Module {
    pub fn new() -> Result<Self, Error> {
        let owner = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
            .map_err(|_| Error::OwnerExhausted)?;
        Ok(Self {
            owner,
            bodies: Vec::new(),
            unnamed: 0,
            attached: Vec::new(),
        })
    }
    pub fn scope<T>(&mut self, f: impl for<'r> FnOnce(Bound<'_, Root<'r>>) -> T) -> T {
        f(Bound {
            module: self,
            stamp: PhantomData,
        })
    }
    pub fn ir(&self) -> Result<String, Error> {
        let mut text = String::new();
        for f in &self.bodies {
            if f.global {
                text += &f.header;
                continue;
            }
            if !f.defined {
                text += &format!("declare {}\n", f.header);
                continue;
            }
            if !f.done {
                return Err(Error::Incomplete);
            }
            let linkage = if f.label.starts_with('"') {
                ""
            } else {
                "internal "
            };
            text += &format!(
                "define {linkage}{} {{\n{}\n}}\n",
                f.header,
                f.lines.join("\n")
            );
        }
        Ok(text)
    }
    pub fn counts(&self) -> (usize, usize, usize) {
        (
            self.bodies.len(),
            self.bodies.iter().map(|b| b.lines.len()).sum(),
            self.bodies.iter().map(|b| b.admissions).sum(),
        )
    }
}
impl<'a, S, P> Deref for Block<'a, S, P> {
    type Target = Emitter<'a, P>;
    fn deref(&self) -> &Self::Target {
        &self.emit
    }
}
impl<'a, S, P> DerefMut for Block<'a, S, P> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.emit
    }
}
impl<'a, S: Signature, P> Function<'a, S, P> {
    pub fn params(&self) -> S::Params<P> {
        S::params(Key(()), self.body.source(Atom::Param(0)))
    }
    pub fn entry(self) -> Block<'a, S, P> {
        Block {
            emit: Emitter {
                body: self.body,
                stamp: PhantomData,
            },
            stamp: PhantomData,
        }
    }
}
impl<S: Signature, P> Block<'_, S, P> {
    pub fn params(&self) -> S::Params<P> {
        S::params(Key(()), self.emit.body.source(Atom::Param(0)))
    }
    pub fn ret(self, value: Local<S::Return, P>) {
        let v = raw::<S::Return, P>(value);
        self.emit
            .body
            .lines
            .push(format!("  ret {} {}", ty::<S::Return>(), v.atom));
        self.emit.body.done = true;
    }
}
