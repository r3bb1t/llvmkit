use super::*;
use std::{fmt, marker::PhantomData};
#[derive(Debug, Copy, Clone)]
pub(crate) enum Raw {
    X,
    Y,
    Condition,
    Number(i64),
    Local(&'static str, usize),
}
impl fmt::Display for Raw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::X => write!(f, "%x"),
            Self::Y => write!(f, "%y"),
            Self::Condition => write!(f, "%cond"),
            Self::Number(n) => write!(f, "{n}"),
            Self::Local(p, n) => write!(f, "%{p}v{n}"),
        }
    }
}
#[derive(Debug, Copy, Clone)]
pub struct Value<'id, T> {
    pub(crate) raw: Raw,
    owner: PhantomData<fn(&'id (), T) -> (&'id (), T)>,
}
pub type Int<'id, W = i64> = Value<'id, W>;
impl<T> Value<'_, T> {
    pub(crate) fn from_raw(raw: Raw) -> Self {
        Self {
            raw,
            owner: PhantomData,
        }
    }
}
impl<'id> From<i64> for Int<'id> {
    fn from(x: i64) -> Self {
        Self::from_raw(Raw::Number(x))
    }
}
impl<'id, C> Block<'id, C> {
    pub(crate) fn instruction<T>(&mut self, text: String) -> Value<'id, T> {
        let b = self.body();
        let v = Raw::Local(b.prefix, b.operations.len());
        b.operations.push(format!("{v} = {text}"));
        Value::from_raw(v)
    }
    pub fn int_add(&mut self, left: Int<'id>, right: impl Into<Int<'id>>) -> Int<'id> {
        let right = right.into();
        match (left.raw, right.raw) {
            (Raw::Number(a), Raw::Number(b)) => a.wrapping_add(b).into(),
            (a, b) => self.instruction(format!("add i64 {a}, {b}")),
        }
    }
}
