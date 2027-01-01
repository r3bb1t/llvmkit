//! Isolated append-only single-block publication model, not an LLVMKit port.
#![forbid(unsafe_code)]
use std::cell::{Cell, OnceCell};
use std::marker::PhantomData;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Line(usize);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Source {
    Argument,
    Bits(i32),
    Add(Line),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Use {
    Left(Line),
    Right(Line),
    Return,
}

#[derive(Default)]
struct Head(Cell<Option<Use>>);

impl Head {
    fn link(&self, user: Use) -> Option<Use> {
        self.0.replace(Some(user))
    }
}

// Fixed-depth directory for i32 literal users. Bits are the canonical
// identity here. No directory entry is needed for a folded-only value.
#[derive(Default)]
struct Bits {
    zero: Option<Box<Bits>>,
    one: Option<Box<Bits>>,
    head: Head,
}

impl Bits {
    fn bucket(&mut self, value: i32) -> &Head {
        let mut node = self;
        let mut code = value;
        for _ in 0..i32::BITS {
            let child = if code < 0 {
                &mut node.one
            } else {
                &mut node.zero
            };
            node = child.get_or_insert_with(Box::default);
            code = code.rotate_left(1);
        }
        &node.head
    }

    fn observe<F: FnMut(Source, Use)>(&mut self, code: i32, f: &mut F) {
        if let Some(u) = self.head.0.get() {
            f(Source::Bits(code), u);
        }
        if let Some(z) = &mut self.zero {
            z.observe(code.wrapping_shl(1), f);
        }
        if let Some(o) = &mut self.one {
            o.observe(code.wrapping_shl(1) | 1, f);
        }
    }
}

#[derive(Default)]
struct Slot {
    row: OnceCell<Box<Row>>,
    head: Head,
}
struct Row {
    inputs: [Source; 2],
    previous: [Option<Use>; 2],
    next: Slot,
}

impl Row {
    // Opaque within one append-only body. Never reconstructed as a pointer.
    fn key(&self) -> Line {
        Line(std::ptr::from_ref(self).addr())
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut next = self.row.take();
        while let Some(mut row) = next {
            next = row.next.row.take();
        }
    }
}

#[derive(Clone, Copy)]
enum Input<'p> {
    Local(Source, &'p Head),
    Literal(i32),
}

#[derive(Clone, Copy)]
pub struct Int<'p>(Input<'p>, PhantomData<fn(&'p ()) -> &'p ()>);
impl Int<'_> {
    pub fn source(self) -> Source {
        match self.0 {
            Input::Local(s, _) => s,
            Input::Literal(n) => Source::Bits(n),
        }
    }
}

#[derive(Default)]
pub struct Body {
    parameter: Head,
    bits: Bits,
    first: Slot,
    latest: Option<Line>,
    result: Option<(Source, Option<Use>)>,
}

pub struct Block<'p> {
    parameter: &'p Head,
    bits: &'p mut Bits,
    cursor: &'p Slot,
    latest: &'p mut Option<Line>,
    result: &'p mut Option<(Source, Option<Use>)>,
    brand: PhantomData<fn(&'p ()) -> &'p ()>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Terminated;

impl Body {
    pub fn visit<F, T>(&mut self, f: F) -> Result<T, Terminated>
    where
        F: for<'p> FnOnce(Block<'p>) -> T,
    {
        if self.result.is_some() {
            return Err(Terminated);
        }
        let mut cursor = &self.first;
        while let Some(old) = cursor.row.get() {
            cursor = &old.next;
        }
        Ok(f(Block {
            parameter: &self.parameter,
            bits: &mut self.bits,
            cursor,
            latest: &mut self.latest,
            result: &mut self.result,
            brand: PhantomData,
        }))
    }

    pub fn returned(&self) -> Option<(Source, Option<Use>)> {
        self.result
    }

    pub fn inspect<F, G>(&mut self, mut row: F, mut edge: G)
    where
        F: FnMut(Line, [Source; 2], [Option<Use>; 2]),
        G: FnMut(Source, Use),
    {
        if let Some(u) = self.parameter.0.get() {
            edge(Source::Argument, u);
        }
        self.bits.observe(0, &mut edge);
        let mut cursor = &mut self.first;
        while let Some(line) = cursor.row.get_mut() {
            let key = line.key();
            row(key, line.inputs, line.previous);
            if let Some(u) = cursor.head.0.get() {
                edge(Source::Add(key), u);
            }
            cursor = &mut line.next;
        }
    }
}

// Only already-allocated private records and the exclusive cursor
// reach this method. Each push consumes the pending box exactly once.
#[inline(never)]
fn publish<'p>(
    cursor: &mut &'p Slot,
    latest: &mut Option<Line>,
    x: &Head,
    y: &Head,
    mut pending: Box<Row>,
) -> &'p Head {
    let line = pending.key();
    pending.previous = [x.link(Use::Left(line)), y.link(Use::Right(line))];
    loop {
        if let Some(row) = cursor.row.get() {
            *cursor = &row.next;
            continue;
        }
        match cursor.row.set(pending) {
            Ok(()) => break,
            Err(unplaced) => pending = unplaced,
        }
    }
    *latest = Some(line);
    &cursor.head
}

impl<'p> Block<'p> {
    pub fn argument(&self) -> Int<'p> {
        Int(Input::Local(Source::Argument, self.parameter), PhantomData)
    }

    pub fn literal(&self, n: i32) -> Int<'p> {
        Int(Input::Literal(n), PhantomData)
    }

    pub fn latest(&self) -> Option<Line> {
        *self.latest
    }

    pub fn scoped<F, T>(&mut self, f: F) -> T
    where
        F: FnOnce(&mut Self) -> T,
    {
        f(self)
    }

    #[inline(never)]
    pub fn int_add(&mut self, x: Int<'p>, y: Int<'p>) -> Int<'p> {
        let (a, b) = match (x.0, y.0) {
            (Input::Literal(a), Input::Literal(b)) => return self.literal(a.wrapping_add(b)),
            (_, Input::Literal(0)) => return x,
            (Input::Local(_, a), Input::Local(_, b)) => (a, b),
            (Input::Literal(n), Input::Local(_, b)) => (self.bits.bucket(n), b),
            (Input::Local(_, a), Input::Literal(n)) => (a, self.bits.bucket(n)),
        };
        let row = Box::write(
            Box::<Row>::new_uninit(),
            Row {
                inputs: [x.source(), y.source()],
                previous: [None, None],
                next: Slot::default(),
            },
        );
        let key = row.key();
        let head = publish(&mut self.cursor, self.latest, a, b, row);
        Int(Input::Local(Source::Add(key), head), PhantomData)
    }

    pub fn ret(self, v: Int<'p>) {
        let head = match v.0 {
            Input::Local(_, h) => h,
            Input::Literal(n) => self.bits.bucket(n),
        };
        let previous = head.link(Use::Return);
        *self.result = Some((v.source(), previous));
    }
}

// Force teardown to be a separately inspected root in the rlib.
#[inline(never)]
pub fn release(body: Body) {
    drop(body);
}
