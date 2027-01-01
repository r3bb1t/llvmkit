//! Small proof model for fold admission, without an instruction publisher.
#![forbid(unsafe_code)]
use std::marker::PhantomData;

type Invariant<T> = PhantomData<fn(T) -> T>;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Count {
    Fixed(u32),
    Scalable(u32),
}
#[derive(Clone, Copy)]
enum Origin {
    Input,
    ZExt(usize),
    Comparison,
}
struct VectorRow {
    count: Count,
    bits: u32,
    origin: Origin,
}

mod proof {
    use super::*;
    // A fixture for the already available prefix at one insertion site.
    #[derive(Clone, Copy)]
    pub struct Site<'s>(&'static [VectorRow], Invariant<&'s ()>);
    #[derive(Clone, Copy)]
    pub struct Seen<'s>(usize, Site<'s>);
    #[derive(Clone, Copy)]
    pub struct Lanes<'n>(Count, Invariant<&'n ()>);
    #[derive(Clone, Copy)]
    pub struct Width<'w>(Invariant<&'w ()>);
    #[derive(Clone, Copy)]
    pub struct Expected<'s, 'n, W>(Lanes<'n>, u32, Invariant<(&'s (), W)>);
    #[derive(Clone, Copy)]
    pub struct Operand<'s, 'n, W>(Seen<'s>, Invariant<(&'n (), W)>);
    #[derive(Debug)]
    pub struct Rejected;
    pub struct Reply<'r, T>(T, Invariant<&'r ()>);
    pub struct Request<'r, 's, 'n, W>(Expected<'s, 'n, W>, Invariant<(&'r (), &'s ())>);

    pub fn at<R>(rows: &'static [VectorRow], f: impl for<'s> FnOnce(Site<'s>) -> R) -> R {
        f(Site(rows, PhantomData))
    }
    impl<'s> Site<'s> {
        pub fn get(self, i: usize) -> Option<Seen<'s>> {
            self.0.get(i).map(|_| Seen(i, self))
        }
    }
    impl<'s> Seen<'s> {
        fn row(self) -> &'static VectorRow {
            &self.1.0[self.0]
        }
        pub fn lanes<R>(self, f: impl for<'n> FnOnce(Lanes<'n>) -> R) -> R {
            f(Lanes(self.row().count, PhantomData))
        }
    }
    impl<'n> Lanes<'n> {
        pub fn bind<'s, R>(
            self,
            value: Seen<'s>,
            f: impl for<'w> FnOnce(Operand<'s, 'n, Width<'w>>) -> R,
        ) -> Option<R> {
            (value.row().count == self.0).then(|| f(Operand(value, PhantomData)))
        }
    }
    impl<'s, 'n, W: Copy> Operand<'s, 'n, W> {
        pub fn index(self) -> usize {
            self.0.0
        }
        pub fn shape(self) -> Expected<'s, 'n, W> {
            Expected(
                Lanes(self.0.row().count, PhantomData),
                self.0.row().bits,
                PhantomData,
            )
        }
        pub fn same(self, _other: Self) -> Expected<'s, 'n, W> {
            self.shape()
        }
        pub fn comparison(self, _other: Self) -> Expected<'s, 'n, bool> {
            Expected(self.shape().0, 1, PhantomData)
        }
        pub fn trunc_to<V: Copy>(self, dst: Expected<'s, 'n, V>) -> Option<Expected<'s, 'n, V>> {
            (self.0.row().bits > dst.1).then_some(dst)
        }
        pub fn select(self, _other: Self, _mask: Operand<'s, 'n, bool>) -> Expected<'s, 'n, W> {
            self.shape()
        }
        pub fn zext_input(self) -> Option<Seen<'s>> {
            match self.0.row().origin {
                Origin::ZExt(i) => self.0.1.get(i),
                _ => None,
            }
        }
    }
    impl<'s, 'n, W: Copy> Expected<'s, 'n, W> {
        pub fn admit(self, candidate: Seen<'s>) -> Option<Operand<'s, 'n, W>> {
            let row = candidate.row();
            (row.count == self.0.0 && row.bits == self.1).then_some(Operand(candidate, PhantomData))
        }
        pub fn choose(
            self,
            f: impl for<'r> FnOnce(
                Request<'r, 's, 'n, W>,
            ) -> Result<Reply<'r, Operand<'s, 'n, W>>, Rejected>,
        ) -> Result<Operand<'s, 'n, W>, Rejected> {
            f(Request(self, PhantomData)).map(|r| r.0)
        }
    }
    impl<'r, 's, 'n, W: Copy> Request<'r, 's, 'n, W> {
        pub fn reuse(self, v: Operand<'s, 'n, W>) -> Reply<'r, Operand<'s, 'n, W>> {
            Reply(v, PhantomData)
        }
        pub fn admit(self, v: Seen<'s>) -> Result<Reply<'r, Operand<'s, 'n, W>>, Rejected> {
            let admitted = self.0.admit(v).ok_or(Rejected)?;
            Ok(self.reuse(admitted))
        }
    }
}
use proof::*;

fn main() {
    use Count::*;
    use Origin::*;
    static ROWS: [VectorRow; 7] = [
        VectorRow {
            count: Fixed(4),
            bits: 11,
            origin: Input,
        },
        VectorRow {
            count: Fixed(4),
            bits: 37,
            origin: ZExt(0),
        },
        VectorRow {
            count: Fixed(4),
            bits: 37,
            origin: Input,
        },
        VectorRow {
            count: Fixed(4),
            bits: 1,
            origin: Comparison,
        },
        VectorRow {
            count: Fixed(4),
            bits: 11,
            origin: Input,
        },
        VectorRow {
            count: Scalable(4),
            bits: 11,
            origin: Input,
        },
        VectorRow {
            count: Fixed(8),
            bits: 11,
            origin: Input,
        },
    ];
    at(&ROWS, |site| {
        let def = |i| site.get(i).unwrap();
        assert!(site.get(7).is_none());
        def(1).lanes(|lanes| {
            assert!(lanes.bind(def(5), |_| ()).is_none());
            assert!(lanes.bind(def(6), |_| ()).is_none());
            lanes
                .bind(def(1), |wide| {
                    let other = wide.shape().admit(def(2)).unwrap();
                    assert!(wide.shape().admit(def(4)).is_none());
                    let mask = wide.comparison(other).admit(def(3)).unwrap();
                    lanes
                        .bind(def(4), |narrow| {
                            let target = wide.trunc_to(narrow.shape()).unwrap();
                            assert!(narrow.trunc_to(wide.shape()).is_none());
                            let recovered = target
                                .choose(|request| request.admit(wide.zext_input().ok_or(Rejected)?))
                                .unwrap();
                            assert_eq!(recovered.index(), 0);
                            let selected = narrow.select(recovered, mask);
                            assert!(selected.admit(def(1)).is_none());
                            assert!(target.choose(|request| request.admit(def(5))).is_err());
                            let mut local = narrow;
                            for _ in 0..4 {
                                let expected = local.same(recovered);
                                // Probe only the typed answer path. No add is simplified here.
                                local =
                                    expected.choose(|request| Ok(request.reuse(local))).unwrap();
                            }
                            // A second matching value is legal structurally but wrong for the inverse.
                            let wrong = target.choose(|request| Ok(request.reuse(narrow))).unwrap();
                            assert_ne!(wrong.index(), recovered.index());
                            assert_eq!(local.index(), 4);
                        })
                        .unwrap()
                })
                .unwrap()
        })
    })
}
