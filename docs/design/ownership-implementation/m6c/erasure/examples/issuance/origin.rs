//! Is a separate brand for each inserted operation worth exposing internally?
use super::arena::{Error, Graph, Inserted, Local, Writer};
use super::op::{Add, Bits};
use std::marker::PhantomData;

type Fresh<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
struct Stamp<'a, T>(T, Fresh<'a>);

fn track<T, R>(value: T, step: impl for<'a> FnOnce(Stamp<'a, T>) -> (Stamp<'a, T>, R)) -> (T, R) {
    let (item, result) = step(Stamp(value, PhantomData));
    (item.0, result)
}

type Addition<'g> = Inserted<'g, Add<'g, Bits<8>>>;
impl<'g> Stamp<'_, Addition<'g>> {
    fn value(&self) -> Local<'g, Bits<8>> {
        self.0.value()
    }
}

// Intentionally inside the same privacy boundary to test raw swaps too.
mod routing {
    use super::{Addition, Stamp};
    pub(super) fn inspect<'g>(
        left: &mut Stamp<'_, Addition<'g>>,
        right: &mut Stamp<'_, Addition<'g>>,
    ) {
        assert_ne!(left.value(), right.value());
    }
}

fn chain<'g>(w: &mut Writer<'_, 'g>, x: Local<'g, Bits<8>>) -> (Addition<'g>, Addition<'g>) {
    track(w.int_add(x, x), |mut left| {
        let (second, ()) = track(w.int_add(left.value(), x), |mut right| {
            routing::inspect(&mut left, &mut right);
            (right, ())
        });
        (left, second)
    })
}

pub fn trial() -> Result<(), Error> {
    let mut graph = Graph::new()?;
    let (input, first, first_result, second) = graph.visit(|writer| {
        let x = writer.parameter(Bits::<8>);
        let (a, b) = chain(writer, x);
        (x.save(), a.instruction(), a.value().save(), b.instruction())
    });
    assert!(
        graph
            .occurrences(input)?
            .eq([(first, 0), (first, 1), (second, 1)]),
        "ordered insertions"
    );
    assert!(graph.occurrences(first_result)?.eq([(second, 0)]));
    Ok(())
}
