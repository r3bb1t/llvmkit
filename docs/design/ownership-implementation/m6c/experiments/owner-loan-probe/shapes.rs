//! Standalone shape-only probe. No graph, emission, arithmetic or raw pointer types.
#![forbid(unsafe_code)]
use generativity::make_guard;

mod shapes {
    use generativity::{Guard, Id, make_guard};
    use std::marker::PhantomData;

    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    pub enum Shape {
        Scalar(u16),
        Fixed(u16, u16),
        Scalable(u16, u16),
    }

    // Test input represents dynamically classified integer values in one graph.
    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    pub struct Input(pub Shape, pub u32);

    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    pub struct Mismatch;

    #[derive(Clone, Copy)]
    pub struct Value<S> {
        input: Input,
        _shape: S,
        exact: PhantomData<fn(S) -> S>,
    }

    #[derive(Clone, Copy)]
    pub struct I37;

    impl Value<I37> {
        pub fn i37(index: u32) -> Self {
            Self {
                input: Input(Shape::Scalar(37), index),
                _shape: I37,
                exact: PhantomData,
            }
        }
    }

    impl<S> Value<S> {
        pub fn id(self) -> Input {
            self.input
        }
    }

    // A caller can store the relation or open it under a single fresh key.
    #[derive(Debug, Copy, Clone)]
    pub struct Pair {
        shape: Shape,
        operands: [u32; 2],
    }

    impl Pair {
        pub fn admit(left: Input, right: Input) -> Result<Self, Mismatch> {
            if left.0 != right.0 {
                return Err(Mismatch);
            }
            Ok(Self {
                shape: left.0,
                operands: [left.1, right.1],
            })
        }

        pub fn open<'t>(self, key: Guard<'t>) -> [Value<Id<'t>>; 2] {
            let shape = Id::from(key);
            self.operands.map(|index| Value {
                input: Input(self.shape, index),
                _shape: shape,
                exact: PhantomData,
            })
        }

        pub fn with<R>(self, run: impl for<'t> FnOnce([Value<Id<'t>>; 2]) -> R) -> R {
            make_guard!(key);
            run(self.open(key))
        }

        pub fn retain<S>(left: Value<S>, right: Value<S>) -> Self {
            Self {
                shape: left.input.0,
                operands: [left.input.1, right.input.1],
            }
        }
    }
}

use shapes::{Input, Mismatch, Pair, Shape, Value};

// The helper may return either definition and keep the exact operand relationship.
fn reuse<S>(first: bool, lhs: Value<S>, rhs: Value<S>) -> Value<S> {
    if first { lhs } else { rhs }
}

fn main() -> Result<(), Mismatch> {
    let static_value = reuse(false, Value::i37(1), Value::i37(2));
    let a = Input(Shape::Scalar(37), 1);
    let b = Input(Shape::Scalar(37), 2);
    let wide = Input(Shape::Scalar(64), 3);
    let fixed = Input(Shape::Fixed(4, 37), 4);
    let scalable = Input(Shape::Scalable(4, 37), 5);
    assert_eq!(static_value.id(), b);
    for other in [wide, fixed, scalable] {
        assert!(Pair::admit(a, other).is_err());
    }
    assert!(Pair::admit(fixed, scalable).is_err());

    let saved = {
        make_guard!(key);
        let [x, y] = Pair::admit(a, b)?.open(key);
        let result = reuse(false, x, y);
        Pair::retain(x, result)
    };
    let returned = saved.with(|[x, y]| reuse(false, x, y).id());
    assert_eq!(returned, b);

    make_guard!(one);
    make_guard!(two);
    let [x, y] = saved.open(one);
    let [z, w] = Pair::admit(wide, wide)?.open(two);
    let _ = reuse(true, z, w);
    let _ = reuse(true, x, y);
    println!("PASS static and admitted shape reuse, scoped reopening and explicit mismatches");
    Ok(())
}
