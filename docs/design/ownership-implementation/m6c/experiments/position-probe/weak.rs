#![forbid(unsafe_code)]
// Intentional counterexample. Writers borrow separate fields within one function.
// The function identity and both position markers are invariant.
use position_probe::{Guard, make_guard};
use std::marker::PhantomData;
type Invariant<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
struct Part<'f> {
    owner: Invariant<'f>,
    block: u8,
}
struct Writer<'p, 'f> {
    part: &'p mut Part<'f>,
    pos: Invariant<'p>,
}
struct Available<'p, 'f> {
    _owner: Invariant<'f>,
    _pos: Invariant<'p>,
    origin: u8,
}
struct SplitFunction<'f> {
    left: Part<'f>,
    right: Part<'f>,
}
fn new<'f>(_: Guard<'f>) -> SplitFunction<'f> {
    SplitFunction {
        left: Part {
            owner: PhantomData,
            block: 1,
        },
        right: Part {
            owner: PhantomData,
            block: 2,
        },
    }
}
impl<'f> Part<'f> {
    fn writer(&mut self) -> Writer<'_, 'f> {
        Writer {
            part: self,
            pos: PhantomData,
        }
    }
}
impl<'p, 'f> Writer<'p, 'f> {
    fn emit(&mut self) -> Available<'p, 'f> {
        Available {
            _owner: self.part.owner,
            _pos: self.pos,
            origin: self.part.block,
        }
    }
    fn use_value(&mut self, x: Available<'p, 'f>) -> (u8, u8) {
        (x.origin, self.part.block)
    }
}
fn main() {
    make_guard!(key);
    let mut f = new(key);
    let mut left = f.left.writer();
    let mut right = f.right.writer();
    let x = left.emit();
    let pair = right.use_value(x);
    assert_eq!(pair, (1, 2));
    println!("COUNTEREXAMPLE independent block loans accepted an operand from a sibling block.");
}
