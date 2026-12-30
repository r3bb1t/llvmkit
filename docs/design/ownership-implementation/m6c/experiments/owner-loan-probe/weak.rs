#![forbid(unsafe_code)]
use std::marker::PhantomData;

type Invariant<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
struct Writer<'p>(&'p mut u32, Invariant<'p>);
struct Value<'p>(u32, Invariant<'p>);

impl<'p> Writer<'p> {
    fn new(owner: &'p mut u32) -> Self {
        Self(owner, PhantomData)
    }

    fn local(&self) -> Value<'p> {
        Value(*self.0, PhantomData)
    }

    fn accepts_foreign(&self, input: Value<'p>) -> bool {
        input.0 != *self.0
    }
}

fn main() {
    let (mut a, mut b) = (1, 2);
    let mut left = Writer::new(&mut a);
    let mut right = Writer::new(&mut b);
    let value = left.local();
    std::mem::swap(&mut left, &mut right);
    assert!(left.accepts_foreign(value));
    println!("COUNTEREXAMPLE two exclusive loans were assigned the same invariant lifetime");
}
