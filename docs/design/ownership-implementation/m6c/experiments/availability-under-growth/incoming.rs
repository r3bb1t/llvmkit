//! Type experiment only. Attach to a fixed i64 destination without publishing an edge.
#![forbid(unsafe_code)]
use graph::{BlockBuilder, Capture, Function, Result, Value, ValueId, make_guard};
use std::marker::PhantomData;

struct Join<'f>(PhantomData<fn(&'f ()) -> &'f ()>);
struct Incoming<'a, 'f, Site> {
    _target: &'a Join<'f>,
    value: Value<'f, i64, Site>,
}

impl<'f> Join<'f> {
    fn new(_: &Function<'f>) -> Self {
        Self(PhantomData)
    }

    fn incoming<Site>(&self, (value,): (Value<'f, i64, Site>,)) -> Incoming<'_, 'f, Site> {
        Incoming {
            _target: self,
            value,
        }
    }

    fn seal(self) {}
}

// Use the earlier graph's sealed path relation. The destination alone
// cannot tell which block will actually send the value.
fn attach<'f, Source, Site, Proof>(
    _source: BlockBuilder<'f, Source>,
    edge: &Incoming<'_, 'f, Site>,
) -> ValueId<'f, i64>
where
    Value<'f, i64, Site>: Capture<'f, Source, Proof>,
{
    edge.value.id()
}

fn main() -> Result<()> {
    make_guard!(key);
    let (mut f, mut entry) = Function::new(key)?;
    let join = Join::new(&f);
    let a = f.arg();
    let base = entry.int_add(&mut f, a, a)?;
    let cond = entry.builder(&mut f).icmp_gt(a, 0)?;
    let (mut left, right) = entry.cond_br_new(&mut f, cond)?;
    let x = left.with_builder(&mut f, |b| b.int_add(base, a))?;
    let from_left = join.incoming((x,));
    let shared = join.incoming((base,));
    let (first, second) = right.cond_br_new(&mut f, cond)?;
    assert_eq!(attach(left, &from_left), x.id());
    assert_eq!(attach(first, &shared), base.id());
    assert_eq!(attach(second, &shared), base.id());
    join.seal();
    Ok(())
}
