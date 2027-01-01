//! Independent exclusive owners, runtime category admission and a scoped revisit.
use super::arena::{Code, Error, Graph, Id, Instruction, Local, Writer};
use super::op::{Address, Arithmetic, Bits, Field, Layout, Ptr, Record, Runtime, Scalable};
use std::num::NonZeroU32;

// The earlier root trial supplies the public spelling. One guard per independent owner.
macro_rules! bind {
    ($w:ident, $owner:expr) => {
        generativity::make_guard!(root);
        let mut $w = $owner.bind(root);
    };
}

fn field<'g>(
    b: &mut Writer<'_, 'g>,
    record: Local<'g, Record>,
    index: u32,
) -> Result<Instruction, Error> {
    match index {
        0 => Ok(b.extract(record, Field::<0>).instruction()),
        1 => Ok(b.extract(record, Field::<1>).instruction()),
        _ => Err(Error::Field),
    }
}

fn update<'g, S: Arithmetic>(b: &mut Writer<'_, 'g>, p: Local<'g, Ptr<3>>, view: S) -> Id<S::Mask> {
    let matched = b.double_at(Address::interpret(p, view));
    matched.equal(b).save()
}

// Test data contains no Rust markers. Select the supported family once.
fn discovered(width: u32, minimum: Option<u32>) -> Result<(), Error> {
    let mut graph = Graph::new()?;
    let bits = Runtime::new(width)?;
    let addr = graph.visit(|w| w.parameter(Ptr::<3>).save());
    match minimum {
        Some(lanes) => {
            let n = NonZeroU32::new(lanes).ok_or(Error::Width)?;
            let mask = graph.visit(|w| {
                let p = w.resolve(addr)?;
                Ok(update(w, p, Scalable(bits, n)))
            })?;
            graph.visit(|w| {
                let resolved = w.resolve(mask)?;
                assert_eq!(resolved.shape(), Scalable(Bits::<1>, n));
                Ok::<_, Error>(())
            })?;
        }
        None => {
            let mask = graph.visit(|w| {
                let p = w.resolve(addr)?;
                Ok(update(w, p, bits))
            })?;
            graph.visit(|w| {
                let resolved = w.resolve(mask)?;
                assert_eq!(resolved.shape(), Bits::<1>);
                Ok::<_, Error>(())
            })?;
        }
    }
    assert_eq!(graph.counts(), (5, 7));
    let uses: Vec<_> = graph.occurrences(addr)?.collect();
    assert_eq!(uses.len(), 2);
    assert_eq!(uses[0].1, 0);
    assert_eq!(uses[1].1, 1);
    let expected = match minimum {
        Some(n) => Layout::Scalable(width, n),
        None => Layout::Int(width),
    };
    assert_eq!(graph.inspect(uses[0].0)?, (Code::Load([()]), expected));
    assert_eq!(
        graph.inspect(uses[1].0)?,
        (Code::Store([(); 2]), Layout::Void)
    );
    Ok(())
}

pub fn trial() -> Result<(), Error> {
    let mut left = Graph::new()?;
    let mut right = Graph::new()?;
    let (id, first, second, high, low, saved) = {
        bind!(a, left);
        bind!(b, right);
        let x = a.parameter(Bits::<8>);
        let param = a.parameter(Record);
        let y = b.parameter(Bits::<8>);
        let first = a.int_add(x, x);
        let second = a.int_add(first.value(), x);
        let foreign = super::twice(&mut b, y);
        assert!(matches!(a.resolve(foreign.save()), Err(Error::Foreign)));
        let high = field(&mut a, param, 0)?;
        let low = field(&mut a, param, 1)?;
        assert_eq!(field(&mut a, param, 2), Err(Error::Field));
        (
            x.save(),
            first.instruction(),
            second.instruction(),
            high,
            low,
            second.value().save(),
        )
    };
    assert!(
        left.occurrences(id)?
            .eq([(first, 0), (first, 1), (second, 1)]),
        "exact producer"
    );
    assert_eq!(
        left.inspect(high)?,
        (Code::Extract([()], 0), Layout::Int(64))
    );
    assert_eq!(left.inspect(low)?, (Code::Extract([()], 1), Layout::Int(8)));
    assert_eq!(left.counts(), (6, 6));
    left.visit(|w| {
        let next = w.resolve(saved)?;
        assert_eq!(next.save(), saved, "rebound wrong identity");
        let result = super::twice(w, next);
        assert_ne!(result.save(), saved);
        Ok::<_, Error>(())
    })?;
    for width in [1, 8, 37, 65, 513] {
        discovered(width, None)?;
        discovered(width, Some(4))?;
    }
    assert_eq!(discovered(0, None), Err(Error::Width));
    assert_eq!(discovered(17, Some(0)), Err(Error::Width));
    Ok(())
}
