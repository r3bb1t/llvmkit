#![forbid(unsafe_code)]
// Compare a consuming queued representation in a deliberately small, independent trace.
use generativity::{Id, make_guard};
use std::collections::VecDeque;
use std::marker::PhantomData;

type Exact<'id> = PhantomData<fn(&'id ()) -> &'id ()>;

struct Function<'f> {
    id: Id<'f>,
    events: Vec<Event>,
}
enum Event {
    Entry,
    Child(usize),
    Add {
        in_block: usize,
        lhs: usize,
        rhs: usize,
    },
    Test {
        in_block: usize,
        x: usize,
    },
    Fork {
        at: usize,
        flag: usize,
    },
    Return {
        at: usize,
        x: usize,
    },
}

struct Block<'f, 'w> {
    owner: Id<'f>,
    at: usize,
    point: Exact<'w>,
}
#[derive(Clone, Copy)]
struct Operand<'f, 'w, T> {
    owner: Id<'f>,
    index: usize,
    point: Exact<'w>,
    ty: PhantomData<fn(T) -> T>,
}
#[derive(Clone, Copy)]
struct Fields<'f, 'w> {
    x: Operand<'f, 'w, i64>,
    y: Operand<'f, 'w, i64>,
    flag: Operand<'f, 'w, bool>,
}
struct Ready<'f, 'w> {
    block: Block<'f, 'w>,
    saved: Fields<'f, 'w>,
}
struct Visit<'w, 'f> {
    f: &'w mut Function<'f>,
    item: Ready<'f, 'w>,
}

// Only a matching block and operands can enter. The closure type is independent
// of the previous writer loan. Its fields have no Rust field access syntax.
fn pack<'f, 'w>(
    item: Ready<'f, 'w>,
) -> impl for<'a> FnOnce(&'a mut Function<'f>) -> Visit<'a, 'f> + use<'f> {
    let Ready {
        block,
        saved: Fields { x, y, flag },
    } = item;
    move |f| Visit {
        f,
        item: Ready {
            block: Block {
                owner: block.owner,
                at: block.at,
                point: PhantomData,
            },
            saved: Fields {
                x: Operand {
                    owner: x.owner,
                    index: x.index,
                    point: PhantomData,
                    ty: PhantomData,
                },
                y: Operand {
                    owner: y.owner,
                    index: y.index,
                    point: PhantomData,
                    ty: PhantomData,
                },
                flag: Operand {
                    owner: flag.owner,
                    index: flag.index,
                    point: PhantomData,
                    ty: PhantomData,
                },
            },
        },
    }
}

impl<'w, 'f> Visit<'w, 'f> {
    fn initial(f: &'w mut Function<'f>) -> Self {
        let id = f.id;
        let x = Operand {
            owner: id,
            index: 0,
            point: PhantomData,
            ty: PhantomData,
        };
        f.events.push(Event::Test { in_block: 0, x: 0 });
        let flag = Operand {
            owner: id,
            index: 1,
            point: PhantomData,
            ty: PhantomData,
        };
        Self {
            f,
            item: Ready {
                block: Block {
                    owner: id,
                    at: 0,
                    point: PhantomData,
                },
                saved: Fields { x, y: x, flag },
            },
        }
    }
    fn update(&mut self) {
        let s = &mut self.item.saved;
        let in_block = self.item.block.at;
        let index = self.f.events.len();
        self.f.events.push(Event::Add {
            in_block,
            lhs: s.x.index,
            rhs: s.y.index,
        });
        self.f.events.push(Event::Test { in_block, x: index });
        s.x.index = index;
        s.flag.index = index + 1;
    }
    // A fork consumes the parent. Both children initially have the parent's
    // values. No further definition is allowed there after the fork.
    fn fork(self) -> [Ready<'f, 'w>; 2] {
        let at = self.item.block.at;
        self.f.events.push(Event::Fork {
            at,
            flag: self.item.saved.flag.index,
        });
        let mut child = || {
            let index = self.f.events.len();
            self.f.events.push(Event::Child(at));
            Ready {
                block: Block {
                    owner: self.item.block.owner,
                    at: index,
                    point: PhantomData,
                },
                saved: self.item.saved,
            }
        };
        [child(), child()]
    }
    fn finish(self) {
        self.f.events.push(Event::Return {
            at: self.item.block.at,
            x: self.item.saved.x.index,
        });
    }
}
fn scoped<'f, R>(
    work: impl for<'w> FnOnce(&'w mut Function<'f>) -> Visit<'w, 'f>,
    f: &mut Function<'f>,
    call: impl for<'a> FnOnce(Visit<'a, 'f>) -> R,
) -> R {
    call(work(f))
}
// This independent check only runs after construction.
fn audit(events: &[Event]) {
    let mut returns = 0;
    for (i, e) in events.iter().enumerate() {
        let ok = |mut at: usize, x: usize, is_flag: bool| {
            assert!(x < i);
            let def = match events[x] {
                Event::Entry if !is_flag => 0,
                Event::Test { in_block, .. } if is_flag => in_block,
                Event::Add { in_block, .. } if !is_flag => in_block,
                _ => panic!("invalid operand kind"),
            };
            while at != def {
                let Event::Child(parent) = events[at] else {
                    panic!("sibling operand")
                };
                assert!(parent < at);
                at = parent;
            }
        };
        match e {
            Event::Entry => assert_eq!(i, 0),
            Event::Child(parent) => assert!(*parent < i),
            Event::Add { in_block, lhs, rhs } => {
                ok(*in_block, *lhs, false);
                ok(*in_block, *rhs, false);
            }
            Event::Test { in_block, x } => ok(*in_block, *x, false),
            Event::Fork { at, flag } => ok(*at, *flag, true),
            Event::Return { at, x } => {
                ok(*at, *x, false);
                returns += 1
            }
        }
    }
    assert_eq!(returns, 258);
}
#[allow(unused_mut)]
fn main() {
    make_guard!(key);
    let mut f = Function {
        id: key.into(),
        events: vec![Event::Entry],
    };
    let root = Visit::initial(&mut f);
    let [left, right] = root.fork();
    let mut r = pack(right);
    let mut first = pack(left)(&mut f);
    first.update();
    let mut l = pack(first.item);
    println!("opaque bytes={}", std::mem::size_of_val(&l));
    // PLACE
    let mut queue = VecDeque::from([(l, 0u32, true), (r, 0u32, false)]);
    let mut visited = 0;
    while let Some((job, d, split)) = queue.pop_front() {
        let mut current = job(&mut f);
        current.update();
        let expected = current.item.saved.x.index;
        let parked = pack(current.item);
        let next = scoped(parked, &mut f, |mut view| {
            assert_eq!(view.item.saved.x.index, expected);
            view.update();
            if split && d < 256 {
                let [left, right] = view.fork();
                Some([pack(left), pack(right)])
            } else {
                view.finish();
                None
            }
        });
        if let Some([l, r]) = next {
            queue.push_back((l, d + 1, true));
            queue.push_back((r, d + 1, false));
        }
        visited += 1;
    }
    assert_eq!(visited, 514);
    audit(&f.events);
    println!("Closure depth=256 visits={visited}, independent audit passed");
}
