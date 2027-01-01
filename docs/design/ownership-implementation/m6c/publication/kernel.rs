//! Construction feasibility model. This crate has no access to production internals.
#![forbid(unsafe_code)]
use std::collections::{BTreeMap, LinkedList};
use std::marker::PhantomData;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Revision {
    low: u64,
    high: LinkedList<u64>,
}

impl Revision {
    #[inline(never)]
    pub fn advance(&mut self) {
        let (low, carry) = self.low.overflowing_add(1);
        self.low = low;
        if carry {
            self.carry();
        }
    }

    #[cold]
    fn carry(&mut self) {
        for digit in &mut self.high {
            let (next, more) = digit.overflowing_add(1);
            *digit = next;
            if !more {
                return;
            }
        }
        self.high.push_back(1);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Input {
    Argument,
    Bits(i32),
    Line(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Add([Input; 2]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Int<'p>(Input, PhantomData<fn(&'p ()) -> &'p ()>);

#[derive(Default, Debug, PartialEq, Eq)]
struct Body {
    lines: LinkedList<Add>,
    users: BTreeMap<Input, LinkedList<usize>>,
    revision: Revision,
}

pub struct Block<'p> {
    body: Body,
    marker: PhantomData<fn(&'p ()) -> &'p ()>,
}

pub struct Returned(Body, Input);

pub fn scope<T>(f: impl for<'p> FnOnce(Block<'p>) -> T) -> T {
    f(Block {
        body: Body::default(),
        marker: PhantomData,
    })
}

pub enum Choice<'p> {
    Decline,
    Custom(Int<'p>),
}

#[inline(never)]
fn splice(dest: &mut LinkedList<Add>, pending: &mut LinkedList<Add>) {
    dest.append(pending);
}

#[inline(never)]
pub fn vec_control(dest: &mut Vec<usize>, value: usize) {
    dest.push(value);
}

// No callback or consumer-owned payload beyond this boundary. A cut
// before completion removes exactly this tail and its use occurrences.
struct Tail<'a> {
    body: &'a mut Body,
    op: Add,
    base: usize,
    done: bool,
}

impl Drop for Tail<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        for x in self.op.0 {
            if let std::collections::btree_map::Entry::Occupied(mut bucket) =
                self.body.users.entry(x)
            {
                if bucket.get().back() == Some(&self.base) {
                    bucket.get_mut().pop_back();
                }
                if bucket.get().is_empty() {
                    bucket.remove();
                }
            }
        }
        if self.body.lines.len() != self.base {
            self.body.lines.pop_back();
        }
    }
}

#[inline]
fn inject(phase: u8) {
    #[cfg(cuts)]
    if std::env::var("CUT").ok().and_then(|v| v.parse::<u8>().ok()) == Some(phase) {
        std::panic::resume_unwind(Box::new(phase));
    }
    let _ = phase;
}

impl Body {
    #[inline(never)]
    fn publish(&mut self, op: Add) -> Input {
        let base = self.lines.len();
        let mut pending = LinkedList::new();
        pending.push_back(op);
        // Only a carry may require allocating another limb. Prepare it
        // before any graph change. No work proportional to history normally.
        let next = if self.revision.low == u64::MAX {
            let mut r = self.revision.clone();
            r.advance();
            Some(r)
        } else {
            None
        };
        let mut tail = Tail {
            body: self,
            op,
            base,
            done: false,
        };
        splice(&mut tail.body.lines, &mut pending);
        inject(1);
        for (x, phase) in op.0.into_iter().zip([2, 3]) {
            tail.body.users.entry(x).or_default().push_back(base);
            inject(phase);
        }
        match next {
            Some(r) => tail.body.revision = r,
            None => tail.body.revision.low = tail.body.revision.low.wrapping_add(1),
        }
        tail.done = true;
        inject(4);
        Input::Line(base)
    }
}

impl<'p> Block<'p> {
    pub fn argument(&self) -> Int<'p> {
        Int(Input::Argument, PhantomData)
    }
    pub fn literal(&self, n: i32) -> Int<'p> {
        Int(Input::Bits(n), PhantomData)
    }
    pub fn revision(&self) -> Revision {
        self.body.revision.clone()
    }

    #[inline(never)]
    pub fn int_add(&mut self, x: Int<'p>, y: Int<'p>) -> Int<'p> {
        match (x.0, y.0) {
            (Input::Bits(a), Input::Bits(b)) => self.literal(a.wrapping_add(b)),
            (_, Input::Bits(0)) => x,
            _ => Int(self.body.publish(Add([x.0, y.0])), PhantomData),
        }
    }

    pub fn try_add<E>(
        &mut self,
        x: Int<'p>,
        y: Int<'p>,
        decide: impl FnOnce(Int<'p>, Int<'p>) -> Result<Choice<'p>, E>,
    ) -> Result<Int<'p>, E> {
        let answer = decide(x, y)?;
        Ok(match answer {
            Choice::Decline => self.int_add(x, y),
            Choice::Custom(v) => v,
        })
    }

    pub fn ret(self, v: Int<'p>) -> Returned {
        Returned(self.body, v.0)
    }
}

impl Returned {
    pub fn ir(&self) -> String {
        fn show(x: Input) -> String {
            match x {
                Input::Argument => "%argc".into(),
                Input::Bits(n) => n.to_string(),
                Input::Line(i) => format!("%i{i}"),
            }
        }
        let mut s = String::from("define i32 @main(i32 %argc) {\n");
        for (i, Add([x, y])) in self.0.lines.iter().enumerate() {
            s += &format!("  %i{i} = add i32 {}, {}\n", show(*x), show(*y));
        }
        s += &format!("  ret i32 {}\n}}\n", show(self.1));
        s
    }
}

pub fn check_carries() {
    let mut revision = Revision {
        low: u64::MAX,
        high: LinkedList::from([u64::MAX, u64::MAX]),
    };
    let old = revision.clone();
    revision.advance();
    assert_eq!(
        revision,
        Revision {
            low: 0,
            high: LinkedList::from([0, 0, 1])
        }
    );
    assert_ne!(revision, old);
    let mut other = Revision {
        low: u64::MAX,
        high: LinkedList::from([1]),
    };
    other.advance();
    assert_eq!(other.high, LinkedList::from([2]));
    assert_ne!(other, revision);
}

#[cfg(cuts)]
pub fn interrupted(phase: u8, repeat: bool) {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    scope(|mut b| {
        b.body.revision.low = u64::MAX;
        let x = b.argument();
        let y = if repeat { x } else { b.literal(1) };
        let cut = catch_unwind(AssertUnwindSafe(|| b.int_add(x, y))).unwrap_err();
        assert_eq!(cut.downcast_ref::<u8>(), Some(&phase));
        if phase < 4 {
            let mut empty = Body::default();
            empty.revision.low = u64::MAX;
            assert_eq!(b.body, empty);
        } else {
            assert_eq!(b.body.lines.len(), 1);
            assert_eq!(b.body.users.values().map(LinkedList::len).sum::<usize>(), 2);
            assert_eq!(
                b.body.revision,
                Revision {
                    low: 0,
                    high: LinkedList::from([1])
                }
            );
        }
    });
}

// Alternative narrow commit. Each nonempty list has been fully prepared.
// Both edges can have the same head. No method is exposed on that head.
use std::cell::Cell;

#[derive(Default)]
struct Head(Cell<LinkedList<usize>>);
impl Head {
    #[inline(always)]
    fn attach(&self, mut edges: LinkedList<usize>) {
        let mut prior = self.0.take();
        prior.append(&mut edges);
        self.0.set(prior);
    }
}

struct Pending {
    line: LinkedList<Add>,
    first: LinkedList<usize>,
    second: LinkedList<usize>,
}

#[inline(never)]
fn install(lines: &mut LinkedList<Add>, left: &Head, right: &Head, batch: &mut Pending) {
    lines.append(&mut batch.line);
    left.attach(std::mem::take(&mut batch.first));
    right.attach(std::mem::take(&mut batch.second));
}

pub fn check_install(shared: bool) {
    let a = Head::default();
    let b = Head::default();
    let mut lines = LinkedList::new();
    for x in 0..1024 {
        let mut batch = Pending {
            line: LinkedList::from([Add([
                Input::Argument,
                if shared {
                    Input::Argument
                } else {
                    Input::Bits(4)
                },
            ])]),
            first: LinkedList::from([x]),
            second: LinkedList::from([x]),
        };
        install(&mut lines, &a, if shared { &a } else { &b }, &mut batch);
        assert!(batch.line.is_empty() && batch.first.is_empty() && batch.second.is_empty());
    }
    assert_eq!(lines.len(), 1024);
    let first = a.0.into_inner();
    let second = b.0.into_inner();
    if shared {
        assert!(first.into_iter().eq((0..1024).flat_map(|x| [x, x])));
        assert!(second.is_empty());
    } else {
        assert!(first.into_iter().eq(0..1024));
        assert!(second.into_iter().eq(0..1024));
    }
}
