//! D5. One structural walk per layout. Ordinals are per user.
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Label(&'static str);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Word(&'static str);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bit(&'static str);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Callee(&'static str);

enum Layout<'a> {
    Conditional {
        test: Bit,
        yes: Label,
        no: Label,
    },
    Switch {
        value: Word,
        default: Label,
        cases: &'a [(i32, Label)],
    },
    Phi(&'a [(Word, Label)]),
    Call {
        callee: Callee,
        args: &'a [Word],
        bundles: &'a [&'a [Word]],
    },
}

// This is a private visitor event, never a public operand or a stored ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Test(Bit),
    Successor(usize, Label),
    Selector(Word),
    Case(usize, i32),
    Incoming(usize, Word, Label),
    Argument(usize, Word),
    Bundle(usize, usize, Word),
    Target(Callee),
}

impl Layout<'_> {
    fn visit(&self, mut consume: impl FnMut(usize, Slot)) {
        use Slot::*;
        let mut physical = 0;
        let mut put = |slot| {
            consume(physical, slot);
            physical += 1;
        };
        match *self {
            Self::Conditional { test, yes, no } => {
                put(Test(test));
                put(Successor(1, no));
                put(Successor(0, yes));
            }
            Self::Switch {
                value,
                default,
                cases,
            } => {
                put(Selector(value));
                put(Successor(0, default));
                for (i, &(case, dest)) in cases.iter().enumerate() {
                    put(Case(i, case));
                    put(Successor(i + 1, dest));
                }
            }
            Self::Phi(inputs) => {
                for (i, &(word, pred)) in inputs.iter().enumerate() {
                    put(Incoming(i, word, pred));
                }
            }
            Self::Call {
                callee,
                args,
                bundles,
            } => {
                for (i, &arg) in args.iter().enumerate() {
                    put(Argument(i, arg));
                }
                for (b, bundle) in bundles.iter().enumerate() {
                    for (i, &arg) in bundle.iter().enumerate() {
                        put(Bundle(b, i, arg));
                    }
                }
                put(Target(callee));
            }
        }
    }
}

fn check(layout: Layout<'_>, expected: &[Slot]) {
    let mut index = 0;
    layout.visit(|n, event| {
        assert_eq!((n, event), (index, expected[index]));
        index += 1;
    });
    assert_eq!(index, expected.len());
}

fn main() {
    use Slot::*;
    let (entry, dispatch, join) = (Label("entry"), Label("dispatch"), Label("join"));
    let (c, x, y, sink) = (Bit("c"), Word("x"), Word("y"), Callee("sink"));
    check(
        Layout::Conditional {
            test: c,
            yes: dispatch,
            no: join,
        },
        &[Test(c), Successor(1, join), Successor(0, dispatch)],
    );
    check(
        Layout::Switch {
            value: x,
            default: join,
            cases: &[],
        },
        &[Selector(x), Successor(0, join)],
    );
    check(
        Layout::Switch {
            value: x,
            default: join,
            cases: &[(1, join), (2, join)],
        },
        &[
            Selector(x),
            Successor(0, join),
            Case(0, 1),
            Successor(1, join),
            Case(1, 2),
            Successor(2, join),
        ],
    );
    check(
        Layout::Phi(&[(x, entry), (y, dispatch), (y, dispatch), (y, dispatch)]),
        &[
            Incoming(0, x, entry),
            Incoming(1, y, dispatch),
            Incoming(2, y, dispatch),
            Incoming(3, y, dispatch),
        ],
    );
    check(
        Layout::Call {
            callee: sink,
            args: &[x, y],
            bundles: &[&[y, x], &[x]],
        },
        &[
            Argument(0, x),
            Argument(1, y),
            Bundle(0, 0, y),
            Bundle(0, 1, x),
            Bundle(1, 0, x),
            Target(sink),
        ],
    );
}
