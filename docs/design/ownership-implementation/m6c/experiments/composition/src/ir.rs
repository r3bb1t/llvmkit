//! The only graph. Builder actions append typed records immediately.
//! A join's input list is derived from its incoming edges, never cached.
use crate::{
    Exact, PhantomData, Start, Tag,
    package::{Key, No, Route, Yes},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Atom<T> {
    Argument,
    Literal(T),
    Local(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Id<'f, T>(Atom<T>, Exact<(&'f (), T)>);

impl<'f, T> Id<'f, T> {
    fn new(atom: Atom<T>) -> Self {
        Self(atom, PhantomData)
    }
}

pub struct Value<'f, T, P>(Id<'f, T>, PhantomData<fn() -> P>);
impl<T: Copy, P> Copy for Value<'_, T, P> {}
impl<T: Copy, P> Clone for Value<'_, T, P> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<'f, T, P> Value<'f, T, P> {
    pub fn id(self) -> Id<'f, T> {
        self.0
    }
}
impl<P> Value<'_, i64, P> {
    pub fn as_constant(self) -> Option<i64> {
        match self.0.0 {
            Atom::Literal(n) => Some(n),
            _ => None,
        }
    }
}

type Int<'f> = Id<'f, i64>;
type Flag<'f> = Id<'f, bool>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Label<'f>(usize, Exact<&'f ()>);

// A location and a destination are deliberately different authorities.
pub(crate) struct Place<'f, P>(Label<'f>, Exact<P>);
#[derive(Debug)]
pub struct Target<'f>(Label<'f>);
pub(crate) struct Seed<'f>(Label<'f>, Int<'f>);
pub(crate) struct Gate<'f>(Exact<&'f ()>);

impl<'f> Seed<'f> {
    pub fn bind<'s>(self, _: Key<'s>) -> (Place<'f, Tag<'s>>, Value<'f, i64, Tag<'s>>) {
        (Place(self.0, PhantomData), Value(self.1, PhantomData))
    }
}

#[derive(Clone, Copy)]
struct Add<'f> {
    out: Int<'f>,
    lhs: Int<'f>,
    rhs: Int<'f>,
}

#[derive(Clone, Copy)]
enum Edge<'f> {
    Fresh(Label<'f>),
    Send(Label<'f>, Int<'f>),
}
use arms::Arm;

#[derive(Clone, Copy)]
enum End<'f> {
    Ret(Int<'f>),
    Br(Edge<'f>),
    Cond(Flag<'f>, Arm<'f, Yes>, Arm<'f, No>),
}

#[derive(Clone, Copy)]
enum Record<'f> {
    Block(Label<'f>, Option<Int<'f>>),
    Seal(Label<'f>),
    Add(Label<'f>, Add<'f>),
    Memory(Label<'f>, memory::Op<'f>),
    Positive(Label<'f>, Flag<'f>, Int<'f>),
    Term(Label<'f>, End<'f>),
    Retired,
}

pub(crate) struct Graph<'f>(Vec<Record<'f>>);
pub struct Draft<'f> {
    gate: Gate<'f>,
    graph: Graph<'f>,
}
pub struct Module<'f>(Graph<'f>);

pub struct Writer<'w, 'f, P> {
    graph: &'w mut Graph<'f>,
    place: &'w mut Place<'f, P>,
}

impl<'f> Draft<'f> {
    pub(crate) fn new(_: Start<'f>) -> (Self, Seed<'f>) {
        let mut graph = Graph(Vec::new());
        let entry = graph.fresh();
        (
            Self {
                gate: Gate(PhantomData),
                graph,
            },
            Seed(entry, Id::new(Atom::Argument)),
        )
    }

    pub(crate) fn parts(&mut self) -> (&mut Gate<'f>, &mut Graph<'f>) {
        (&mut self.gate, &mut self.graph)
    }

    pub(crate) fn join(&mut self) -> (Target<'f>, Seed<'f>) {
        let n = self.graph.0.len();
        let label = Label(n, PhantomData);
        let param = Id::new(Atom::Local(n));
        self.graph.0.push(Record::Block(label, Some(param)));
        (Target(label), Seed(label, param))
    }

    pub fn observe(&self, id: Int<'f>) -> Option<AddInst<'_, 'f>> {
        self.graph.add(id)
    }

    pub fn finish(self) -> Result<Module<'f>, (Self, String)> {
        match self.graph.check() {
            Ok(()) => Ok(Module(self.graph)),
            Err(e) => Err((self, e)),
        }
    }
}

impl<'f> Target<'f> {
    pub fn seal(self, draft: &mut Draft<'f>) -> Result<(), Self> {
        if draft.graph.inputs(self.0).next().is_none() {
            return Err(self);
        }
        draft.graph.0.push(Record::Seal(self.0));
        Ok(())
    }
}

impl<'f> Graph<'f> {
    fn fresh(&mut self) -> Label<'f> {
        let at = Label(self.0.len(), PhantomData);
        self.0.push(Record::Block(at, None));
        at
    }

    pub(crate) fn writer<'w, P>(&'w mut self, place: &'w mut Place<'f, P>) -> Writer<'w, 'f, P> {
        Writer { graph: self, place }
    }
}

impl<'f, P> Writer<'_, 'f, P> {
    pub fn constant(&self, n: i64) -> Value<'f, i64, P> {
        Value(Id::new(Atom::Literal(n)), PhantomData)
    }

    pub fn int_add(
        &mut self,
        lhs: Value<'f, i64, P>,
        rhs: impl Input<'f, i64, P>,
    ) -> Value<'f, i64, P> {
        let rhs = rhs.operand(self);
        if let (Some(a), Some(b)) = (lhs.as_constant(), rhs.as_constant()) {
            return self.constant(a.wrapping_add(b));
        }
        let out = Id::new(Atom::Local(self.graph.0.len()));
        let add = Add {
            out,
            lhs: lhs.id(),
            rhs: rhs.id(),
        };
        self.graph.0.push(Record::Add(self.place.0, add));
        Value(out, PhantomData)
    }

    pub fn positive(&mut self, x: Value<'f, i64, P>) -> Value<'f, bool, P> {
        let flag = Id::new(Atom::Local(self.graph.0.len()));
        self.graph
            .0
            .push(Record::Positive(self.place.0, flag, x.id()));
        Value(flag, PhantomData)
    }

    pub fn scoped<R>(&mut self, run: impl FnOnce(&mut Writer<'_, 'f, P>) -> R) -> R {
        run(self)
    }
}

impl<'f, P> Place<'f, P> {
    pub(crate) fn ret(self, g: &mut Graph<'f>, value: Value<'f, i64, P>) {
        g.0.push(Record::Term(self.0, End::Ret(value.id())));
    }
    pub(crate) fn br(self, g: &mut Graph<'f>, to: &Target<'f>, value: Value<'f, i64, P>) {
        g.0.push(Record::Term(self.0, End::Br(Edge::Send(to.0, value.id()))));
    }
}

impl<'p, 'f> Place<'f, Tag<'p>> {
    pub(crate) fn mixed<'c>(
        self,
        g: &mut Graph<'f>,
        test: Value<'f, bool, Tag<'p>>,
        to: &Target<'f>,
        arg: Value<'f, i64, Tag<'p>>,
        child: Route<'p, 'c, No>,
    ) -> Place<'f, Tag<'c>> {
        let (next, no) = g.child(child);
        let yes = Arm::send(to, arg);
        let end = End::Cond(test.id(), yes, no);
        g.0.push(Record::Term(self.0, end));
        next
    }

    pub(crate) fn fork<'l, 'r>(
        self,
        g: &mut Graph<'f>,
        test: Value<'f, bool, Tag<'p>>,
        left: Route<'p, 'l, Yes>,
        right: Route<'p, 'r, No>,
    ) -> (Place<'f, Tag<'l>>, Place<'f, Tag<'r>>) {
        let (a, on_true) = g.child(left);
        let (b, on_false) = g.child(right);
        let end = End::Cond(test.id(), on_true, on_false);
        g.0.push(Record::Term(self.0, end));
        (a, b)
    }
}

mod analysis;
mod arms;
mod memory;
mod output;
pub use analysis::{AddInst, Edit, Plan};
pub use memory::{Address, AddressId, Field, Input, StructAddress, Word};
