#![forbid(unsafe_code)]
// An opaque return type or one re-used closure expression is not fresh on each call.
use std::marker::PhantomData;

struct Tag<T>(PhantomData<fn(T) -> T>);
fn inferred<T>(_: T) -> Tag<T> {
    Tag(PhantomData)
}

fn factory() -> Tag<impl Fn()> {
    inferred(|| ())
}

fn same<T>(_: Tag<T>, _: Tag<T>) {}

// A registry ensuring one live writer of a given type is insufficient
// if the proof borrows only the graph and can outlive that writer.
type Exact<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
struct Fragile<'a> {
    graph: &'a mut u8,
    _key: context_probe::BuilderContext<Operation>,
    point: Exact<'a>,
}
struct Value<'a>(u8, Exact<'a>);
enum Operation {}

impl<'a> Fragile<'a> {
    fn open(graph: &'a mut u8) -> Self {
        Self {
            graph,
            _key: context_probe::BuilderContext::acquire().unwrap(),
            point: PhantomData,
        }
    }
    fn value(&self) -> Value<'a> {
        Value(*self.graph, self.point)
    }
    fn wrong_owner(&self, x: Value<'a>) -> bool {
        *self.graph != x.0
    }
}

fn main() {
    same(factory(), factory());
    let repeat = || inferred(|| ());
    same(repeat(), repeat());
    let (mut first, mut second) = (1, 2);
    let a = Fragile::open(&mut first);
    let x = a.value();
    drop(a);
    let b = Fragile::open(&mut second);
    assert!(b.wrong_owner(x));
    println!("COUNTEREXAMPLE reusable tag after dropping a writer exposed a foreign value");
}
