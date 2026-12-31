//! Incremental translation of a tiny arithmetic language. Inputs are
//! borrowed for one step. The queue and the typed map are client code.
use crate::{add, finish, pass::Report};
use composition::{
    Carry, Child, Draft, Family, Id, Layout, NewBlock, Owned, Pending, Split, Start, Tag, Target,
    Value, Visit,
};
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
};

pub enum Instruction {
    Add(i64, u8),
    Branch(u8, u8),
    ExitIfPositive(u8),
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Advanced(u8),
    Branch(u8, u8),
    Sent,
    SentOrContinue(u8),
}

pub fn decode(pc: u8) -> Option<Instruction> {
    use Instruction::*;
    Some(match pc {
        0 => Add(0, 1),
        1 => Add(0, 2),
        2 => Branch(3, 7),
        3 => Add(-3, 4),
        4 => ExitIfPositive(5),
        5 => Add(5, 6),
        6 | 8 => Exit,
        7 => Add(5, 8),
        _ => return None,
    })
}

fn expected(x: i64) -> i64 {
    let v = if x > 0 { x.wrapping_sub(3) } else { x };
    if v > 0 { v } else { v.wrapping_add(5) }
}

struct Locals;
#[derive(Clone)]
struct State<V>(Rc<HashMap<u8, V>>);
impl<V: Copy> State<V> {
    fn get(&self, key: u8) -> Option<V> {
        self.0.get(&key).copied()
    }
    fn set(&mut self, key: u8, value: V) {
        Rc::make_mut(&mut self.0).insert(key, value);
    }
}
impl<'f> Layout<'f> for Locals {
    type State<P> = State<Value<'f, i64, P>>;
    fn start<P>(self, seed: Value<'f, i64, P>) -> Self::State<P> {
        State(Rc::new(HashMap::from([(0, seed)])))
    }
}
impl<'f> Carry<'f> for Locals {
    fn carry<'p: 'c, 'c>(state: Self::State<Tag<'p>>, _: &Child<'p, 'c>) -> Self::State<Tag<'c>> {
        state
    }
}
impl<'f> Split<'f> for Locals {
    fn split<'p: 'l + 'r, 'l, 'r>(
        state: Self::State<Tag<'p>>,
        _: &Child<'p, 'l>,
        _: &Child<'p, 'r>,
    ) -> (Self::State<Tag<'l>>, Self::State<Tag<'r>>) {
        (state.clone(), state)
    }
}

struct Work<'f> {
    draft: Draft<'f>,
    todo: VecDeque<(u8, Pending<'f, Locals>)>,
    exit: Target<'f>,
    saved: Option<Id<'f, i64>>,
}

fn begin(start: Start<'_>) -> Work<'_> {
    let (mut draft, entry) = start.begin(Locals);
    // The local output parameter is independent of which path sent it.
    let (exit, body) = draft.join_with(Locals);
    body.with_owned_builder(&mut draft, |mut b| {
        let v = b.parts().state.get(0).expect("start initialized slot 0");
        b.ret(v);
    });
    Work {
        draft,
        todo: VecDeque::from([(0, entry)]),
        exit,
        saved: None,
    }
}

impl<'f> Work<'f> {
    fn step(&mut self, instruction: &Instruction) -> Result<Event, String> {
        if let Some(id) = self.saved {
            assert_eq!(self.draft.observe(id).ok_or("lost saved add")?.result(), id);
        }
        let (_, mut task) = self.todo.pop_front().ok_or("empty queue")?;
        let draft = &mut self.draft;
        let exit = &self.exit;
        Ok(match *instruction {
            Instruction::Add(n, next) => {
                let saved = task
                    .with_builder(draft, |Visit { mut block, state }| {
                        let x = state.get(0)?;
                        let y = add(&mut block, x, n);
                        state.set(0, y);
                        Some(y.id())
                    })
                    .ok_or("missing local")?;
                self.saved.get_or_insert(saved);
                self.todo.push_back((next, task));
                Event::Advanced(next)
            }
            Instruction::Branch(yes, no) => {
                let mut b = task.into_builder(draft);
                let Visit { mut block, state } = b.parts();
                let c = block.positive(state.get(0).ok_or("missing local")?);
                let (left, right) = b.cond_br(c, NewBlock::sealed(), NewBlock::sealed());
                self.todo.extend([(yes, left), (no, right)]);
                Event::Branch(yes, no)
            }
            Instruction::ExitIfPositive(pc) => {
                let next = task
                    .with_owned_builder(draft, |mut b| {
                        let Visit { mut block, state } = b.parts();
                        let x = state.get(0)?;
                        let cond = block.positive(x);
                        Some(b.cond_br(cond, exit.incoming((x,)), NewBlock::sealed()))
                    })
                    .ok_or("missing local")?;
                self.todo.push_back((pc, next));
                Event::SentOrContinue(pc)
            }
            Instruction::Exit => {
                let mut b = task.into_builder(draft);
                let x = b.parts().state.get(0).ok_or("missing local")?;
                b.br(exit.incoming((x,)));
                Event::Sent
            }
        })
    }

    fn complete(mut self) -> Result<Report, String> {
        self.exit
            .seal(&mut self.draft)
            .map_err(|_| "missing input")?;
        finish(self.draft, self.saved.ok_or("no saved result")?, expected)
    }
}

struct App;
impl Family for App {
    type Work<'f> = Work<'f>;
}

pub struct Translator(Owned<App>);
impl Translator {
    pub fn new() -> Self {
        Self(Owned::<App>::new(begin))
    }
    pub fn next(&self) -> Option<u8> {
        self.0.read(|w| w.todo.front().map(|(pc, _)| *pc))
    }
    pub fn step(&mut self, instruction: &Instruction) -> Result<Event, String> {
        self.0.visit(|w| w.step(instruction))
    }
    pub fn finish(self) -> Result<Report, String> {
        self.0.finish(|w| w.complete())
    }
}
