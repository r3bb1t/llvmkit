//! Isolated D13 construction experiment, not a second production graph.
#![forbid(unsafe_code)]
mod arena;
mod discovery;
mod fold;
mod op;
mod origin;

use arena::{Code, Error, Graph, Id, Local, Writer};
use op::{Address, Arithmetic, Bits, Layout, Pair, Ptr, Record, Runtime, Scalable, Static};
use std::num::NonZeroU32;

fn twice<'g, S: Static>(b: &mut Writer<'_, 'g>, x: Local<'g, S>) -> Local<'g, S> {
    b.int_add(x, x).value()
}

fn repeat<'g, S: Arithmetic>(w: &mut Writer<'_, 'g>, mut pair: Pair<'g, S>) -> Local<'g, S> {
    for _ in 0..3 {
        pair.advance(w);
    }
    pair.current()
}

struct State {
    byte: Id<Bits<8>>,
    dynamic: Id<Runtime>,
    vector: Id<Scalable<Bits<32>>>,
}

fn main() -> Result<(), Error> {
    fold::trial()?;
    let mut graph = Graph::new()?;
    let (state, sum, source, mask, store, projected, loaded, pointer, reader, stored, projection) =
        graph.visit(|b| {
            let input = b.parameter(Runtime::new(64)?);
            let x = b.parameter(Bits::<8>);
            let offset = b.parameter(Ptr::<3>);
            let record = b.parameter(Record);
            let n = NonZeroU32::new(4).ok_or(Error::Width)?;
            let lanes = b.parameter(Scalable(Bits::<32>, n));
            let other = b.parameter(Scalable(Bits::<32>, NonZeroU32::MIN));
            let wide = b.parameter(Runtime::new(37)?);
            let delta = b.parameter(Runtime::new(37)?);
            let discovered = b.parameter(Scalable(Runtime::new(37)?, n));
            assert!(matches!(Pair::admit(lanes, other), Err(Error::Mismatch)));
            assert!(matches!(Pair::admit(wide, input), Err(Error::Mismatch)));
            assert!(matches!(
                b.trunc_to(wide, Runtime::new(38)?),
                Err(Error::Width)
            ));
            let low = b.trunc_to(input, Bits::<8>)?;
            let small = b.trunc_to(wide, Runtime::new(11)?)?;
            assert_eq!(small.shape(), Runtime::new(11)?);
            let a = b.int_add(x, x);
            let byte = b.int_add(a.value(), low).value();
            let dynamic = repeat(b, Pair::admit(wide, delta)?);
            let vector = repeat(b, Pair::admit(lanes, lanes)?);
            let mask = Pair::admit(vector, lanes)?.equal(b);
            let scalar = Pair::admit(dynamic, wide)?.equal(b);
            assert_eq!(scalar.shape(), Bits::<1>);
            let all_runtime = repeat(b, Pair::admit(discovered, discovered)?);
            assert_eq!(all_runtime.shape(), discovered.shape());
            let address = Address::interpret(offset, Bits::<8>);
            let load = b.load_outcome(address);
            let old = load.value();
            let selected = b.extract(record, op::Field::<1>);
            let field = selected.value();
            let next = b.int_add(old, field).value();
            let saved = b.store(next, address);
            Ok((
                State {
                    byte: byte.save(),
                    dynamic: dynamic.save(),
                    vector: vector.save(),
                },
                a.instruction(),
                x.save(),
                mask.save(),
                saved.instruction(),
                field.save(),
                old.save(),
                offset.save(),
                load.instruction(),
                next.save(),
                selected.instruction(),
            ))
        })?;
    assert_eq!(graph.inspect(sum)?, (Code::Add([(); 2]), Layout::Int(8)));
    assert_eq!(graph.inspect(store)?, (Code::Store([(); 2]), Layout::Void));
    assert!(graph.occurrences(source)?.eq([(sum, 0), (sum, 1)]));
    assert_eq!(graph.occurrences(projected)?.count(), 1);
    assert_eq!(graph.occurrences(loaded)?.count(), 1);
    assert!(
        graph.occurrences(pointer)?.eq([(reader, 0), (store, 1)]),
        "pointer role"
    );
    assert!(
        graph.occurrences(stored)?.eq([(store, 0)]),
        "stored value role"
    );
    assert_eq!(
        graph.inspect(projection)?.0,
        Code::Extract([()], 1),
        "selector"
    );
    let before = graph.counts();
    let mut moved = graph;
    let later = moved.visit(|w| {
        let byte = w.resolve(state.byte)?;
        let dynamic = w.resolve(state.dynamic)?;
        let vector = w.resolve(state.vector)?;
        let predicate = w.resolve(mask)?;
        assert_eq!(dynamic.shape(), Runtime::new(37)?);
        assert_eq!(predicate.shape(), Scalable(Bits::<1>, vector.shape().1));
        let saved = twice(w, byte).save();
        Ok(saved)
    })?;
    assert_ne!(state.byte, later, "wrong same-type result");
    assert_eq!(moved.counts(), (before.0 + 1, before.1 + 2));
    let mut foreign = Graph::new()?;
    foreign.visit(|w| {
        let _same_slot = w.parameter(Bits::<8>);
        assert!(matches!(w.resolve(source), Err(Error::Foreign)));
    });
    assert_eq!(foreign.inspect(sum), Err(Error::Foreign));
    discovery::trial()?;
    origin::trial()?;
    Ok(())
}
