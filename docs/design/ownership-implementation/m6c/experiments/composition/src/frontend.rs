//! A conventional conditional expression. No Split implementation.
use crate::{add, finish, pass::Report};
use composition::{Carry, Child, Layout, NewBlock, Pending, Start, Tag, Value, Visit};

struct Local;
struct State<V> {
    slot: Box<V>,
}
impl<'f> Layout<'f> for Local {
    type State<P> = State<Value<'f, i64, P>>;
    fn start<P>(self, seed: Value<'f, i64, P>) -> Self::State<P> {
        State {
            slot: Box::new(seed),
        }
    }
}
impl<'f> Carry<'f> for Local {
    fn carry<'p: 'c, 'c>(state: Self::State<Tag<'p>>, _: &Child<'p, 'c>) -> Self::State<Tag<'c>> {
        state
    }
}

fn expected(x: i64) -> i64 {
    if x > 0 { x } else { x.wrapping_add(5) }
}

pub fn compile(start: Start<'_>, scoped: bool) -> Result<Report, String> {
    let (mut draft, mut entry) = start.begin(Local);
    let (join, body) = draft.join_with(Local);
    // The body can end before any source has supplied an input.
    let mut end = body.into_builder(&mut draft);
    let result = *end.parts().state.slot;
    end.ret(result);
    let join = join.seal(&mut draft).expect_err("no incoming edge yet");

    let Visit { mut block, state } = entry.builder(&mut draft);
    let input = *state.slot;
    let x = block.scoped(|writer| add(writer, input, 0));
    let saved = x.id();
    *state.slot = add(&mut block, x, 0);
    assert_eq!(
        draft.observe(saved).ok_or("missing first add")?.result(),
        saved
    );

    // In both cases the destination's input is borrowed until this
    // actual source builder is consumed. The other arm moves the Box.
    let next: Pending<'_, Local> = if scoped {
        entry.with_owned_builder(&mut draft, |mut b| {
            let Visit { mut block, state } = b.parts();
            let x = *state.slot;
            let c = block.positive(x);
            b.cond_br(c, join.incoming((x,)), NewBlock::sealed())
        })
    } else {
        let mut b = entry.into_builder(&mut draft);
        let Visit { mut block, state } = b.parts();
        let x = *state.slot;
        let c = block.positive(x);
        b.cond_br(c, join.incoming((x,)), NewBlock::sealed())
    };
    let (mut draft, reason) = draft.finish().err().ok_or("draft accepted too early")?;
    assert!(reason.contains("open inputs") || reason.contains("unfinished body"));
    let mut b = next.into_builder(&mut draft);
    let Visit { mut block, state } = b.parts();
    let five = block.int_add(block.constant(2), block.constant(3));
    assert_eq!(five.as_constant(), Some(5));
    let y = block.int_add(*state.slot, five);
    b.br(join.incoming((y,)));
    let (mut draft, reason) = draft.finish().err().ok_or("draft accepted too early")?;
    assert!(reason.contains("open inputs"));
    join.seal(&mut draft).map_err(|_| "missing input")?;
    finish(draft, saved, expected)
}
