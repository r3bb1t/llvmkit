//! Append-only subset, i64(i64, i1). See discover.md for upstream anchors.
#![forbid(unsafe_code)]
use std::collections::{BTreeMap, BTreeSet, btree_map::OccupiedEntry};
use std::mem;
use std::num::NonZeroU16;
#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq, Debug)]
enum Func {
    Even,
    Odd,
}
#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq, Debug)]
struct Key(Func, Option<NonZeroU16>);
impl Key {
    fn name(self) -> String {
        match self.1 {
            None => "entry".into(),
            Some(n) => format!("b{n}"),
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Op {
    Add(i64),
    Call(Func),
}
#[derive(Debug)]
enum End {
    Ret,
    Jump(NonZeroU16),
    Switch {
        default: NonZeroU16,
        cases: BTreeMap<i64, NonZeroU16>,
    },
}
struct Body {
    ops: Vec<Op>,
    end: End,
}
// One source supplies its last value on every outgoing edge.
// The incoming index stores occurrences, never a second selection of values.
#[derive(Default)]
struct Definitions {
    done: BTreeMap<Key, Body>,
    incoming: BTreeMap<Key, Vec<Id>>,
}
struct Append {
    defs: Definitions,
    open: BTreeMap<Key, Vec<Op>>,
    switches: BTreeMap<Key, PartialSwitch>,
    requested: BTreeSet<Key>,
}
struct PartialSwitch {
    ops: Vec<Op>,
    default: NonZeroU16,
    cases: BTreeMap<i64, NonZeroU16>,
}
struct Block<'a> {
    here: OccupiedEntry<'a, Key, Vec<Op>>,
    defs: &'a mut Definitions,
    requested: &'a mut BTreeSet<Key>,
    switches: &'a mut BTreeMap<Key, PartialSwitch>,
}
struct Switch<'a> {
    here: OccupiedEntry<'a, Key, PartialSwitch>,
    defs: &'a mut Definitions,
    requested: &'a mut BTreeSet<Key>,
}
struct Module<'a>(&'a Definitions);
enum Next<'a> {
    Block(Block<'a>),
    Switch(Switch<'a>),
    Complete(Module<'a>),
}
fn edge(defs: &mut Definitions, requested: &mut BTreeSet<Key>, from: Id, to: NonZeroU16) {
    let dest = Key(from.0.0, Some(to));
    defs.incoming.entry(dest).or_default().push(from);
    requested.insert(dest);
}
impl Append {
    fn pair() -> Self {
        Self {
            defs: Definitions::default(),
            open: BTreeMap::new(),
            switches: BTreeMap::new(),
            requested: BTreeSet::from([Key(Func::Even, None), Key(Func::Odd, None)]),
        }
    }
    fn next(&mut self, reverse: bool) -> Next<'_> {
        while let Some(k) = self.requested.pop_first() {
            if !self.defs.done.contains_key(&k) && !self.switches.contains_key(&k) {
                self.open.entry(k).or_default();
            }
        }
        let selected = if reverse {
            self.open.last_entry()
        } else {
            self.open.first_entry()
        };
        if let Some(here) = selected {
            return Next::Block(Block {
                here,
                defs: &mut self.defs,
                requested: &mut self.requested,
                switches: &mut self.switches,
            });
        }
        if let Some(here) = self.switches.first_entry() {
            return Next::Switch(Switch {
                here,
                defs: &mut self.defs,
                requested: &mut self.requested,
            });
        }
        Next::Complete(Module(&self.defs))
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Id(Key, usize);
impl Block<'_> {
    fn current(&self) -> Id {
        Id(*self.here.key(), self.here.get().len())
    }
    fn add(&mut self, c: i64) -> Id {
        if c != 0 {
            self.here.get_mut().push(Op::Add(c));
        }
        self.current()
    }
    fn call(&mut self, f: Func) -> Id {
        self.here.get_mut().push(Op::Call(f));
        self.current()
    }
    fn with<R>(&mut self, helper: impl FnOnce(&mut Self) -> R) -> R {
        helper(self)
    }
    fn ret(self) {
        let (key, ops) = self.here.remove_entry();
        self.defs.done.insert(key, Body { ops, end: End::Ret });
    }
    fn br(self, to: NonZeroU16) {
        let (key, ops) = self.here.remove_entry();
        edge(self.defs, self.requested, Id(key, ops.len()), to);
        self.defs.done.insert(
            key,
            Body {
                ops,
                end: End::Jump(to),
            },
        );
    }
    fn switch(self, default: NonZeroU16) {
        let (key, ops) = self.here.remove_entry();
        edge(self.defs, self.requested, Id(key, ops.len()), default);
        self.switches.insert(
            key,
            PartialSwitch {
                ops,
                default,
                cases: BTreeMap::new(),
            },
        );
    }
}
#[derive(Debug, PartialEq)]
struct Duplicate(i64);
impl Switch<'_> {
    fn case(&mut self, n: i64, to: NonZeroU16) -> Result<(), Duplicate> {
        let key = *self.here.key();
        let std::collections::btree_map::Entry::Vacant(slot) = self.here.get_mut().cases.entry(n)
        else {
            return Err(Duplicate(n));
        };
        slot.insert(to);
        edge(
            self.defs,
            self.requested,
            Id(key, self.here.get().ops.len()),
            to,
        );
        Ok(())
    }
    fn end(self) {
        let (
            key,
            PartialSwitch {
                ops,
                default,
                cases,
            },
        ) = self.here.remove_entry();
        self.defs.done.insert(
            key,
            Body {
                ops,
                end: End::Switch { default, cases },
            },
        );
    }
}
fn operand(Id(k, n): Id) -> String {
    if n > 0 {
        format!("%{}_{}", k.name(), n)
    } else if k.1.is_none() {
        "%seed".into()
    } else {
        format!("%{}_in", k.name())
    }
}
impl Module<'_> {
    fn emit(&self, case: &str) {
        let graph = self.0;
        println!("; case {case}\ndeclare i64 @external(i64, i1)");
        for f in [Func::Even, Func::Odd] {
            println!("define internal i64 @{f:?}(i64 %seed, i1 %cond) {{");
            for (&k, body) in graph.done.iter().filter(|(k, _)| k.0 == f) {
                println!("{}:", k.name());
                if let Some(inputs) = graph.incoming.get(&k) {
                    let args = inputs
                        .iter()
                        .map(|s| format!("[ {}, %{} ]", operand(*s), s.0.name()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("  {} = phi i64 {args}", operand(Id(k, 0)));
                }
                for (i, op) in body.ops.iter().enumerate() {
                    let a = operand(Id(k, i));
                    let b = operand(Id(k, i + 1));
                    match op {
                        Op::Add(n) => println!("  {b} = add i64 {a}, {n}"),
                        Op::Call(g) => println!("  {b} = call i64 @{g:?}(i64 {a}, i1 %cond)"),
                    }
                }
                let last = operand(Id(k, body.ops.len()));
                match &body.end {
                    End::Ret => println!("  ret i64 {last}"),
                    End::Jump(b) => println!("  br label %b{b}"),
                    End::Switch { default, cases } => {
                        println!("  switch i64 {last}, label %b{default} [");
                        for (v, d) in cases {
                            println!("    i64 {v}, label %b{d}");
                        }
                        println!("  ]");
                    }
                }
            }
            println!("}}");
        }
    }
}
fn label(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).expect("positive fixture label")
}
#[derive(Default)]
struct State {
    saved: BTreeMap<Key, Id>,
    dropped: bool,
    paused: bool,
    partial: bool,
}
fn drive(reverse: bool, width: u16) {
    let mut owner = Append::pair();
    let mut state = State::default();
    for _ in 0..2000 {
        match owner.next(reverse) {
            Next::Complete(m) => {
                assert!(state.paused && state.partial && state.dropped);
                for id in state.saved.values() {
                    assert!(id.1 <= m.0.done[&id.0].ops.len());
                }
                assert_eq!(m.0.done.len(), usize::from(width) + 3);
                assert_eq!(m.0.incoming[&Key(Func::Even, Some(label(1)))].len(), 3);
                m.emit(&format!("w{width}_{reverse}"));
                return;
            }
            Next::Block(mut b) => {
                let key = b.current().0;
                if let Some(&saved) = state.saved.get(&key) {
                    assert_eq!(saved, b.current());
                }
                if key == Key(Func::Even, None) && !state.dropped {
                    state.saved.insert(key, b.add(3));
                    state.dropped = true;
                    mem::forget(b);
                    continue;
                }
                let previous = b.current();
                assert_eq!(previous, b.with(|w| w.add(0)));
                match key {
                    Key(Func::Odd, None) => {
                        b.call(Func::Even);
                        b.ret();
                    }
                    Key(Func::Even, None) => {
                        b.br(label(1));
                        #[cfg(block_closed)]
                        b.ret();
                    }
                    Key(Func::Even, Some(k)) if k.get() == 1 => {
                        state.saved.insert(key, b.add(5));
                        b.switch(label(2));
                    }
                    Key(_, Some(k)) if k.get() == 2 => {
                        b.add(-1);
                        b.br(label(1));
                    }
                    Key(_, Some(_)) => {
                        if key.1 == Some(label(3)) {
                            b.call(Func::Odd);
                        }
                        b.add(1);
                        b.ret();
                    }
                }
            }
            Next::Switch(mut s) => {
                #[cfg(ordinary)]
                s.add(1);
                if !state.partial {
                    s.case(0, label(1)).unwrap();
                    let before = s.here.get().cases.clone();
                    assert_eq!(s.case(0, label(999)), Err(Duplicate(0)));
                    assert_eq!(&before, &s.here.get().cases);
                    state.partial = true;
                    mem::forget(s);
                    continue;
                }
                if !state.paused {
                    s.case(1, label(2)).unwrap();
                    state.paused = true;
                    continue;
                }
                for n in 3..=width + 1 {
                    s.case(i64::from(n), label(n)).unwrap();
                }
                s.end();
                #[cfg(reuse)]
                s.end();
            }
        }
    }
    panic!("fixture failed to progress")
}
fn main() {
    for width in [2, 4, 16, 128] {
        for reverse in [false, true] {
            drive(reverse, width)
        }
    }
}
