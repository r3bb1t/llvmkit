//! Small, read-only model of a single Trunc-to-i1 hook.
#![forbid(unsafe_code)]
use std::marker::PhantomData;

type Brand<'q> = PhantomData<fn(&'q ()) -> &'q ()>;

// Input fixture. Both parameters dominate this use. The actual origin of the
// extension lives in the row, independent of any proposed replacement.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Param {
    X,
    Y,
}
#[derive(Clone, Copy)]
enum Input {
    ZExt(Param),
    OtherI32,
}

#[derive(Clone, Copy)]
pub struct Request<'q>(Input, Brand<'q>);
#[derive(Clone, Copy)]
pub struct Bit<'q>(Param, Brand<'q>);

pub struct Recognized<'q>(Bit<'q>);
pub struct Substitution<'q>(Bit<'q>);

#[derive(Debug, PartialEq, Eq)]
pub enum Mismatch {
    NoInverse,
    DifferentDefinition,
}

impl<'q> Request<'q> {
    // Fixture-specific typed access to both already admitted i1 arguments.
    pub fn argument(self, p: Param) -> Bit<'q> {
        Bit(p, PhantomData)
    }

    // Only the library selects the value. No direct operand has this type.
    pub fn cancel_zext(self) -> Option<Recognized<'q>> {
        match self.0 {
            Input::ZExt(actual) => Some(Recognized(self.argument(actual))),
            Input::OtherI32 => None,
        }
    }

    // A check for this one rule, not a general equivalence procedure.
    pub fn check_inverse(self, v: Bit<'q>) -> Result<Recognized<'q>, Mismatch> {
        let known = self.cancel_zext().ok_or(Mismatch::NoInverse)?;
        if known.0.0 != v.0 {
            return Err(Mismatch::DifferentDefinition);
        }
        Ok(known)
    }

    // Explicit semantic responsibility. This grants no additional IR authority.
    pub fn substitute(self, v: Bit<'q>) -> Substitution<'q> {
        Substitution(v)
    }
}

mod sealed {
    pub trait Library {}
}
pub trait Builtin: sealed::Library {
    fn fold<'q>(&self, q: Request<'q>) -> Option<Substitution<'q>>;
}
pub struct Never;
pub struct Simplify;
impl sealed::Library for Never {}
impl sealed::Library for Simplify {}
impl Builtin for Never {
    fn fold<'q>(&self, _: Request<'q>) -> Option<Substitution<'q>> {
        None
    }
}
impl Builtin for Simplify {
    fn fold<'q>(&self, q: Request<'q>) -> Option<Substitution<'q>> {
        q.cancel_zext().map(|r| q.substitute(r.0))
    }
}

pub trait Policy {
    fn choose<'q>(&self, q: Request<'q>) -> Option<Recognized<'q>>;
}
/// The implementer is responsible for a valid LLVM refinement on every success.
pub trait Custom {
    fn fold<'q>(&self, q: Request<'q>) -> Option<Substitution<'q>>;
}

#[derive(PartialEq, Eq, Debug)]
pub enum Outcome {
    InsertTrunc,
    Existing(Param),
}

fn observe(input: Input, ask: impl for<'q> FnOnce(Request<'q>) -> Option<Bit<'q>>) -> Outcome {
    match ask(Request(input, PhantomData)) {
        Some(bit) => Outcome::Existing(bit.0),
        None => Outcome::InsertTrunc,
    }
}

pub fn builtin(f: &impl Builtin) -> Outcome {
    observe(Input::ZExt(Param::X), |q| f.fold(q).map(|r| r.0))
}
pub fn policy(f: &impl Policy) -> Outcome {
    observe(Input::ZExt(Param::X), |q| f.choose(q).map(|r| r.0))
}
pub fn custom(f: &impl Custom) -> Outcome {
    observe(Input::ZExt(Param::X), |q| f.fold(q).map(|r| r.0))
}
pub fn other(f: &impl Policy) -> Outcome {
    observe(Input::OtherI32, |q| f.choose(q).map(|r| r.0))
}
pub fn inspect<R>(test: impl for<'q> FnOnce(Request<'q>) -> R) -> R {
    test(Request(Input::ZExt(Param::X), PhantomData))
}
