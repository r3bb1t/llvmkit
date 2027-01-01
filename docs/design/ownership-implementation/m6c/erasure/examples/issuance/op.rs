//! Closed operation constructors. Rust-only subset, one append-only domain.
use super::arena::{Code, Error, Inserted, Local, Operand, Writer};
use std::num::NonZeroU32;

mod closed {
    pub trait Rule {}
    pub trait Marker {}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    Int(u32),
    Scalable(u32, u32),
    Pointer(u32),
    Record,
    Void,
}

pub trait Shape: Copy + Eq + closed::Marker {
    fn layout(self) -> Layout;
}

pub trait Data: Shape {}
pub trait Integer: Data {
    fn bits(self) -> u32;
}

pub trait Arithmetic: Data {
    type Mask: Data;
    fn mask(self) -> Self::Mask;
}

pub trait Static: Arithmetic {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bits<const N: u32>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Runtime(NonZeroU32);

impl Runtime {
    pub fn new(n: u32) -> Result<Self, Error> {
        if n > 1 << 23 {
            return Err(Error::Width);
        }
        NonZeroU32::new(n).map(Self).ok_or(Error::Width)
    }
}

impl<const N: u32> closed::Marker for Bits<N> {}
impl<const N: u32> Shape for Bits<N> {
    fn layout(self) -> Layout {
        Layout::Int(self.bits())
    }
}
impl<const N: u32> Data for Bits<N> {}
impl<const N: u32> Integer for Bits<N> {
    fn bits(self) -> u32 {
        const { assert!(N > 0 && N <= 1 << 23) };
        N
    }
}
impl<const N: u32> Static for Bits<N> {}
impl closed::Marker for Runtime {}
impl Shape for Runtime {
    fn layout(self) -> Layout {
        Layout::Int(self.bits())
    }
}
impl Data for Runtime {}
impl Integer for Runtime {
    fn bits(self) -> u32 {
        self.0.get()
    }
}

impl<I: Integer> Arithmetic for I {
    type Mask = Bits<1>;
    fn mask(self) -> Self::Mask {
        Bits
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scalable<I>(pub I, pub NonZeroU32);

impl<I: Integer> closed::Marker for Scalable<I> {}
impl<I: Integer> Shape for Scalable<I> {
    fn layout(self) -> Layout {
        Layout::Scalable(self.0.bits(), self.1.get())
    }
}
impl<I: Integer> Data for Scalable<I> {}
impl<I: Integer> Arithmetic for Scalable<I> {
    type Mask = Scalable<Bits<1>>;
    fn mask(self) -> Self::Mask {
        Scalable(Bits, self.1)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ptr<const A: u32>;
impl<const A: u32> closed::Marker for Ptr<A> {}
impl<const A: u32> Shape for Ptr<A> {
    fn layout(self) -> Layout {
        const { assert!(A < 1 << 24) };
        Layout::Pointer(A)
    }
}
impl<const A: u32> Data for Ptr<A> {}

// One literal schema, { i64, i8 }. Field 1 has a known projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Record;
impl closed::Marker for Record {}
impl Shape for Record {
    fn layout(self) -> Layout {
        Layout::Record
    }
}
impl Data for Record {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Void;
impl closed::Marker for Void {}
impl Shape for Void {
    fn layout(self) -> Layout {
        Layout::Void
    }
}

pub(super) trait Operation<'g>: closed::Rule {
    type Out: Shape;
    fn result(&self) -> Self::Out;
    fn code(self) -> Code<Operand<'g>>;
}

struct Parameter<S>(S);
impl<S> closed::Rule for Parameter<S> {}
impl<'g, S: Data> Operation<'g> for Parameter<S> {
    type Out = S;
    fn result(&self) -> S {
        self.0
    }
    fn code(self) -> Code<Operand<'g>> {
        Code::Parameter
    }
}

#[derive(Clone, Copy)]
pub struct Pair<'g, S>(Local<'g, S>, Local<'g, S>);

struct Add<'g, S>(Pair<'g, S>);
impl<S> closed::Rule for Add<'_, S> {}
impl<'g, S: Arithmetic> Operation<'g> for Add<'g, S> {
    type Out = S;
    fn result(&self) -> S {
        self.0.0.shape()
    }
    fn code(self) -> Code<Operand<'g>> {
        let Pair(x, y) = self.0;
        Code::Add([x.operand(), y.operand()])
    }
}

struct Equal<'g, S>(Pair<'g, S>);
impl<S> closed::Rule for Equal<'_, S> {}
impl<'g, S: Arithmetic> Operation<'g> for Equal<'g, S> {
    type Out = S::Mask;
    fn result(&self) -> S::Mask {
        self.0.0.shape().mask()
    }
    fn code(self) -> Code<Operand<'g>> {
        let Pair(x, y) = self.0;
        Code::Equal([x.operand(), y.operand()])
    }
}

struct Truncate<'g, I, D> {
    input: Local<'g, I>,
    to: D,
}
impl<I, D> closed::Rule for Truncate<'_, I, D> {}
impl<'g, I: Integer, D: Integer> Operation<'g> for Truncate<'g, I, D> {
    type Out = D;
    fn result(&self) -> D {
        self.to
    }
    fn code(self) -> Code<Operand<'g>> {
        Code::Truncate([self.input.operand()])
    }
}

#[derive(Clone, Copy)]
pub struct Address<'g, S, const A: u32> {
    pointer: Local<'g, Ptr<A>>,
    view: S,
}

impl<'g, S: Data, const A: u32> Address<'g, S, A> {
    pub fn interpret(pointer: Local<'g, Ptr<A>>, view: S) -> Self {
        Self { pointer, view }
    }
}

struct Load<'g, S, const A: u32>(Address<'g, S, A>);
impl<S, const A: u32> closed::Rule for Load<'_, S, A> {}
impl<'g, S: Data, const A: u32> Operation<'g> for Load<'g, S, A> {
    type Out = S;
    fn result(&self) -> S {
        self.0.view
    }
    fn code(self) -> Code<Operand<'g>> {
        Code::Load([self.0.pointer.operand()])
    }
}

struct Store<'g, S, const A: u32>(Local<'g, S>, Address<'g, S, A>);
impl<S, const A: u32> closed::Rule for Store<'_, S, A> {}
impl<'g, S: Data, const A: u32> Operation<'g> for Store<'g, S, A> {
    type Out = Void;
    fn result(&self) -> Void {
        Void
    }
    fn code(self) -> Code<Operand<'g>> {
        Code::Store([self.0.operand(), self.1.pointer.operand()])
    }
}

struct ByteField<'g>(Local<'g, Record>);
impl closed::Rule for ByteField<'_> {}
impl<'g> Operation<'g> for ByteField<'g> {
    type Out = Bits<8>;
    fn result(&self) -> Self::Out {
        Bits
    }
    fn code(self) -> Code<Operand<'g>> {
        Code::Extract([self.0.operand()], 1)
    }
}

impl<'g, S: Arithmetic> Pair<'g, S> {
    pub fn admit(x: Local<'g, S>, y: Local<'g, S>) -> Result<Self, Error> {
        if x.shape() != y.shape() {
            return Err(Error::Mismatch);
        }
        Ok(Self(x, y))
    }

    pub fn advance(&mut self, w: &mut Writer<'_, 'g>) {
        self.0 = w.insert(Add(*self)).value();
    }

    pub fn equal(self, w: &mut Writer<'_, 'g>) -> Local<'g, S::Mask> {
        w.insert(Equal(self)).value()
    }

    pub fn current(self) -> Local<'g, S> {
        self.0
    }
}

impl<'g> Writer<'_, 'g> {
    pub fn parameter<S: Data>(&mut self, shape: S) -> Local<'g, S> {
        self.insert(Parameter(shape)).value()
    }

    pub fn int_add<S: Static>(&mut self, x: Local<'g, S>, y: Local<'g, S>) -> Inserted<'g, S> {
        self.insert(Add(Pair(x, y)))
    }

    pub fn trunc_to<I: Integer, D: Integer>(
        &mut self,
        input: Local<'g, I>,
        to: D,
    ) -> Result<Local<'g, D>, Error> {
        if input.shape().bits() <= to.bits() {
            return Err(Error::Width);
        }
        Ok(self.insert(Truncate { input, to }).value())
    }

    pub fn load_outcome<S: Data, const A: u32>(
        &mut self,
        addr: Address<'g, S, A>,
    ) -> Inserted<'g, S> {
        self.insert(Load(addr))
    }

    pub fn store<S: Static, const A: u32>(
        &mut self,
        x: Local<'g, S>,
        addr: Address<'g, S, A>,
    ) -> Inserted<'g, Void> {
        self.insert(Store(x, addr))
    }

    pub fn byte_outcome(&mut self, record: Local<'g, Record>) -> Inserted<'g, Bits<8>> {
        self.insert(ByteField(record))
    }
}
