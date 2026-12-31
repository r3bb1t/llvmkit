//! Small method-pair experiment. This is a trace, not an IR implementation.
use super::{BlockBuilder, Exact, Graph, Id, Int};
use std::marker::PhantomData;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct AddFlags {
    pub nsw: bool,
}

#[derive(PartialEq, Eq)]
enum ValueOp {
    Add(usize, usize, AddFlags),
    Mul(usize, usize),
    Transform(usize),
}

enum Event {
    Value(ValueOp, Option<String>),
    Log(usize),
}

#[derive(Default)]
pub(super) struct Trace {
    events: Vec<Event>,
    suffix: usize,
}

// An argument and the literal zero precede the emitted operations.
const ZERO: usize = 1;
const FIRST_EVENT: usize = 2;

impl Trace {
    pub(super) fn contains_value(&self, slot: usize) -> bool {
        slot < FIRST_EVENT || matches!(self.events.get(slot - FIRST_EVENT), Some(Event::Value(..)))
    }

    fn name_taken(&self, candidate: &str) -> bool {
        self.events
            .iter()
            .any(|e| matches!(e, Event::Value(_, Some(s)) if s == candidate))
    }

    fn choose_name(&mut self, requested: &str) -> Option<String> {
        if requested.is_empty() {
            return None;
        }
        let base = requested.replace('\0', "_");
        if !self.name_taken(&base) {
            return Some(base);
        }
        // Model the shared counter on small inputs only. Distinct suffixes
        // fit in usize for this physically bounded, append-only trace.
        loop {
            self.suffix = self.suffix.wrapping_add(1);
            let candidate = format!("{base}{}", self.suffix);
            if !self.name_taken(&candidate) {
                return Some(candidate);
            }
        }
    }
}

impl Graph {
    /// One item per emitted instruction, including unnamed and void events.
    pub fn names(&self) -> impl Iterator<Item = Option<&str>> {
        self.trace.events.iter().map(|event| match event {
            Event::Value(_, name) => name.as_deref(),
            Event::Log(_) => None,
        })
    }

    /// Compare operations, flags and operand positions across two traces.
    pub fn same_operations(&self, other: &Self) -> bool {
        let a = &self.trace.events;
        let b = &other.trace.events;
        a.len() == b.len()
            && a.iter().zip(b).all(|pair| match pair {
                (Event::Value(x, _), Event::Value(y, _)) => x == y,
                (Event::Log(x), Event::Log(y)) => x == y,
                _ => false,
            })
    }
}

impl<'p, K> BlockBuilder<'p, K> {
    pub fn zero(&self) -> Int<'p, K, i64> {
        Int {
            id: Id {
                slot: ZERO,
                ..self.graph.arg
            },
            bound: PhantomData,
        }
    }

    fn emit(&mut self, op: ValueOp, name: &str) -> Int<'p, K, i64> {
        let trace = &mut self.graph.trace;
        let slot = FIRST_EVENT + trace.events.len();
        let assigned = trace.choose_name(name);
        trace.events.push(Event::Value(op, assigned));
        Int {
            id: Id {
                slot,
                ..self.graph.arg
            },
            bound: PhantomData,
        }
    }

    pub fn int_add(&mut self, x: Int<'p, K, i64>, y: Int<'p, K, i64>) -> Int<'p, K, i64> {
        self.int_add_named(x, y, "")
    }

    /// Only a new instruction gets a name. NUL becomes '_' before suffixing.
    pub fn int_add_named(
        &mut self,
        x: Int<'p, K, i64>,
        y: Int<'p, K, i64>,
        name: &str,
    ) -> Int<'p, K, i64> {
        self.int_add_with_flags_named(x, y, AddFlags::default(), name)
    }

    pub fn int_add_with_flags(
        &mut self,
        x: Int<'p, K, i64>,
        y: Int<'p, K, i64>,
        flags: AddFlags,
    ) -> Int<'p, K, i64> {
        self.int_add_with_flags_named(x, y, flags, "")
    }

    pub fn int_add_with_flags_named(
        &mut self,
        x: Int<'p, K, i64>,
        y: Int<'p, K, i64>,
        flags: AddFlags,
        name: &str,
    ) -> Int<'p, K, i64> {
        // The probe's single folding rule. Do not spend a name on a reused operand.
        if y.id.slot == ZERO {
            return x;
        }
        self.emit(ValueOp::Add(x.id.slot, y.id.slot, flags), name)
    }

    pub fn int_mul(&mut self, x: Int<'p, K, i64>, y: Int<'p, K, i64>) -> Int<'p, K, i64> {
        self.int_mul_named(x, y, "")
    }

    pub fn int_mul_named(
        &mut self,
        x: Int<'p, K, i64>,
        y: Int<'p, K, i64>,
        name: &str,
    ) -> Int<'p, K, i64> {
        self.emit(ValueOp::Mul(x.id.slot, y.id.slot), name)
    }

    pub fn call<T: CallTarget<'p, K>>(&mut self, target: T, arg: Int<'p, K, i64>) -> T::Output {
        target.invoke(self, arg)
    }

    /// The only non-void signature in this experiment is i64 -> i64.
    pub fn call_named(
        &mut self,
        _: Callee<i64>,
        arg: Int<'p, K, i64>,
        name: &str,
    ) -> Int<'p, K, i64> {
        self.emit(ValueOp::Transform(arg.id.slot), name)
    }
}

// Fixed stand-ins for admitted declarations. No string lookup or indirect calls.
pub struct Callee<R>(Exact<R>);
pub const TRANSFORM: Callee<i64> = Callee(PhantomData);
pub const LOG: Callee<()> = Callee(PhantomData);

mod sealed {
    pub trait Target {}
    impl Target for super::Callee<i64> {}
    impl Target for super::Callee<()> {}
}

pub trait CallTarget<'p, K>: sealed::Target {
    type Output;
    #[doc(hidden)]
    fn invoke(self, block: &mut BlockBuilder<'p, K>, arg: Int<'p, K, i64>) -> Self::Output;
}

impl<'p, K> CallTarget<'p, K> for Callee<i64> {
    type Output = Int<'p, K, i64>;

    fn invoke(self, block: &mut BlockBuilder<'p, K>, arg: Int<'p, K, i64>) -> Self::Output {
        block.call_named(self, arg, "")
    }
}

impl<'p, K> CallTarget<'p, K> for Callee<()> {
    type Output = ();

    fn invoke(self, block: &mut BlockBuilder<'p, K>, arg: Int<'p, K, i64>) {
        block.graph.trace.events.push(Event::Log(arg.id.slot));
    }
}
