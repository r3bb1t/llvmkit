//! Closed operation constructors. Rust-only subset, one append-only domain.
use super::arena::{Code, Error, Inserted, Local, Operand, Writer};
use std::num::NonZeroU32;

mod closed {
    pub trait Rule {}
    pub trait Marker {}
    pub trait Field {
        type Item: super::Data;
        fn shape(&self) -> Self::Item;
    }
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

pub(super) trait Definition<'g>: Operation<'g> {}

struct Byte(u8);
impl closed::Rule for Byte {}
impl<'g> Operation<'g> for Byte {
    type Out = Bits<8>;
    fn result(&self) -> Self::Out {
        Bits
    }
    fn code(self) -> Code<Operand<'g>> {
        Code::Byte([], self.0)
    }
}

struct Parameter<S>(S);
impl<S> closed::Rule for Parameter<S> {}
impl<'g, S: Data> Operation<'g> for Parameter<S> {
    type Out = S;
    fn result(&self) -> S {
        self.0
    }
    fn code(self) -> Code<Operand<'g>> {
        Code::Parameter([])
    }
}

#[derive(Clone, Copy)]
pub struct Pair<'g, S>(Local<'g, S>, Local<'g, S>);
pub(super) struct Add<'g, S>(Pair<'g, S>);
struct Equal<'g, S>(Pair<'g, S>);
struct Truncate<'g, I, D> {
    input: Local<'g, I>,
    to: D,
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

pub(super) struct Load<'g, S, const A: u32>(Address<'g, S, A>);
pub(super) struct Store<'g, S, const A: u32>(Local<'g, S>, Address<'g, S, A>);
pub struct Field<const INDEX: u32>;
pub trait Selector: closed::Field {
    const INDEX: u32;
}
impl<const N: u32> Selector for Field<N>
where
    Self: closed::Field,
{
    const INDEX: u32 = N;
}
impl closed::Field for Field<0> {
    type Item = Bits<64>;
    fn shape(&self) -> Self::Item {
        Bits
    }
}
impl closed::Field for Field<1> {
    type Item = Bits<8>;
    fn shape(&self) -> Self::Item {
        Bits
    }
}
pub(super) struct Extract<'g, F>(Local<'g, Record>, F);

impl<'g, S: Arithmetic> Pair<'g, S> {
    fn operands(self) -> [Operand<'g>; 2] {
        [self.0.operand(), self.1.operand()]
    }
}

// Last positional conversion. The field names disappear only here.
fn store_args<'g, S: Data, const A: u32>(
    value: Local<'g, S>,
    dest: Address<'g, S, A>,
) -> [Operand<'g>; 2] {
    [value.operand(), dest.pointer.operand()]
}

// Each rule names the operation once. The same name chooses the storage tag.
// No user macros. This is an experiment in reducing the manual match surface.
macro_rules! rule {
    ([$l:lifetime $(,$($bound:tt)*)?] $name:ident <$($arg:tt),+> -> $out:ty, $op:ident,
        $shape:expr, $inputs:expr $(, $extra:expr)?) => {
        impl<$l $(,$($bound)*)?> closed::Rule for $name<$($arg),+> {}
        impl<$l $(,$($bound)*)?> Definition<$l> for $name<$($arg),+> {}
        impl<$l $(,$($bound)*)?> Operation<$l> for $name<$($arg),+> {
            type Out = $out;
            fn result(&self) -> Self::Out {
                let $op = self;
                $shape
            }
            fn code(self) -> Code<Operand<$l>> {
                let $op = self;
                Code::$name($inputs $(, $extra)?)
            }
        }
    }
}

rule!(['g,S: Arithmetic] Add<'g,S> -> S, op, op.0.0.shape(), op.0.operands());
rule!(['g,S: Arithmetic] Equal<'g,S> -> S::Mask, op, op.0.0.shape().mask(), op.0.operands());
rule!(['g,I: Integer,D: Integer] Truncate<'g,I,D> -> D, op, op.to, [op.input.operand()]);
rule!(['g,S: Data,const A:u32] Load<'g,S,A> -> S, op, op.0.view, [op.0.pointer.operand()]);
rule!(['g,S: Data,const A:u32] Store<'g,S,A> -> Void, _op, Void, store_args(_op.0,_op.1));
rule!(['g,F: Selector] Extract<'g,F> -> F::Item, op, op.1.shape(), [op.0.operand()], F::INDEX);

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
    pub fn byte(&mut self, bits: u8) -> Local<'g, Bits<8>> {
        self.existing_byte(bits)
            .unwrap_or_else(|| self.insert(Byte(bits)).value())
    }

    pub fn parameter<S: Data>(&mut self, shape: S) -> Local<'g, S> {
        self.insert(Parameter(shape)).value()
    }

    pub(super) fn insert_pair<S: Arithmetic>(
        &mut self,
        pair: Pair<'g, S>,
    ) -> Inserted<'g, Add<'g, S>> {
        self.insert(Add(pair))
    }

    pub fn int_add<S: Static>(
        &mut self,
        x: Local<'g, S>,
        y: Local<'g, S>,
    ) -> Inserted<'g, Add<'g, S>> {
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
    ) -> Inserted<'g, Load<'g, S, A>> {
        self.insert(Load(addr))
    }

    pub fn store<S: Static, const A: u32>(
        &mut self,
        x: Local<'g, S>,
        addr: Address<'g, S, A>,
    ) -> Inserted<'g, Store<'g, S, A>> {
        self.insert(Store(x, addr))
    }

    pub fn extract<F: Selector>(
        &mut self,
        record: Local<'g, Record>,
        field: F,
    ) -> Inserted<'g, Extract<'g, F>> {
        self.insert(Extract(record, field))
    }

    // A bounded trial for reusing the load's exact dynamic view at the store.
    pub fn double_at<S: Arithmetic, const A: u32>(
        &mut self,
        addr: Address<'g, S, A>,
    ) -> Pair<'g, S> {
        let old = self.load_outcome(addr).value();
        let mut matched = Pair(old, old);
        matched.advance(self);
        self.insert(Store(matched.current(), addr));
        matched
    }
}
