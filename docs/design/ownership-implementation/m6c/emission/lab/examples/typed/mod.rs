//! Smaller counterproposal to the trace writer. This is the only issuing module.
//! No slot, owner, opcode text or result type can be passed to an insertion.
use emission::Guard;
use std::{fmt, marker::PhantomData};

type Brand<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
#[derive(Copy, Clone)]
enum Source {
    Literal(i64),
    Row(usize),
}
impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Literal(n) => write!(f, "{n}"),
            Self::Row(i) => write!(f, "%w{i}"),
        }
    }
}
#[derive(Copy, Clone)]
enum Pointer {
    Argument,
}
#[derive(Copy, Clone)]
pub(super) struct Word<'v>(Source, Brand<'v>);
#[derive(Copy, Clone)]
pub(super) struct Address<'v>(Pointer, Brand<'v>);

// Same roles before and after storing. The caller of emit selects no
// raw reference, opcode number, marker for the result or availability.
pub(super) enum Expression<W, P> {
    Load(P),
    Add(W, W),
    Mul(W, W),
}
type Input<'v> = Expression<Word<'v>, Address<'v>>;
enum Row {
    Definition(Expression<Source, Pointer>),
    Store(Source, Pointer),
}
#[derive(Default)]
pub(super) struct Body {
    rows: Vec<Row>,
    end: Option<Source>,
}
pub(super) struct Block<'v, 's>(&'s mut Body, Brand<'v>);
pub(super) struct Function<'s>(&'s [Row], &'s Source);
impl Body {
    pub(super) fn open<'v>(&mut self, _: Guard<'v>) -> Option<Block<'v, '_>> {
        if self.end.is_some() {
            return None;
        }
        Some(Block(self, PhantomData))
    }
}
impl<'v, 's> Block<'v, 's> {
    pub(super) fn offset(&self) -> Address<'v> {
        Address(Pointer::Argument, PhantomData)
    }
    pub(super) fn number(&self, n: i64) -> Word<'v> {
        Word(Source::Literal(n), PhantomData)
    }
    pub(super) fn len(&self) -> usize {
        self.0.rows.len()
    }
    pub(super) fn emit(&mut self, op: Input<'v>) -> Word<'v> {
        use Expression::*;
        use Source::Literal;
        // Ordinary integer arithmetic without wrap promises.
        let stored = match op {
            Add(Word(Literal(x), _), Word(Literal(y), _)) => return self.number(x.wrapping_add(y)),
            Mul(Word(Literal(x), _), Word(Literal(y), _)) => return self.number(x.wrapping_mul(y)),
            Add(x, y) => Add(x.0, y.0),
            Mul(x, y) => Mul(x.0, y.0),
            Load(p) => Load(p.0),
        };
        let row = self.len();
        self.0.rows.push(Row::Definition(stored));
        Word(Source::Row(row), PhantomData)
    }
    pub(super) fn store(&mut self, x: Word<'v>, p: Address<'v>) {
        self.0.rows.push(Row::Store(x.0, p.0))
    }
    pub(super) fn ret(self, x: Word<'v>) -> Function<'s> {
        let result = self.0.end.insert(x.0);
        Function(&self.0.rows, result)
    }
}
impl Function<'_> {
    pub(super) fn ir(&self) -> String {
        use Expression::*;
        let mut text = "define i64 @advance(ptr %offset) {\nentry:\n".to_owned();
        for (i, r) in self.0.iter().enumerate() {
            let instruction = match r {
                Row::Definition(Load(Pointer::Argument)) => {
                    format!("%w{i} = load i64, ptr %offset, align 1")
                }
                Row::Definition(Add(a, b)) => format!("%w{i} = add i64 {a}, {b}"),
                Row::Definition(Mul(a, b)) => format!("%w{i} = mul i64 {a}, {b}"),
                Row::Store(a, Pointer::Argument) => format!("store i64 {a}, ptr %offset, align 1"),
            };
            text.push_str(&format!("  {instruction}\n"));
        }
        text.push_str(&format!("  ret i64 {}\n", self.1));
        text.push_str("}\n");
        text
    }
}
