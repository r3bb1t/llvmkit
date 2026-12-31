#![forbid(unsafe_code)]
use graph::{Builder, Event, Result, Value, ValueId, bridge::Owner, make_guard};
use package::Tag;
use std::cell::Cell;
use std::rc::Rc;
use work::{Branch, Layout, Pending, Visit};

// Count actual copies in the payload, separately from cloning an Rc.
struct Counted<T> {
    data: T,
    copies: Rc<Cell<usize>>,
}
impl<T: Clone> Clone for Counted<T> {
    fn clone(&self) -> Self {
        self.copies.set(self.copies.get() + 1);
        Self {
            data: self.data.clone(),
            copies: self.copies.clone(),
        }
    }
}

#[derive(Clone, Default)]
struct Counts {
    roots: Rc<Cell<usize>>,
    pages: Rc<Cell<usize>>,
}
impl Counts {
    fn read(&self) -> (usize, usize) {
        (self.roots.get(), self.pages.get())
    }
}

#[cfg(not(feature = "flat"))]
type Storage<V> = [Rc<Counted<[V; 16]>>; 16];
#[cfg(feature = "flat")]
type Storage<V> = std::collections::HashMap<u8, V>;

#[derive(Clone)]
struct State<V, Flag> {
    locals: Rc<Counted<Storage<V>>>,
    flag: Option<Flag>,
}

impl<V: Copy, Flag> State<V, Flag> {
    fn get(&self, key: u8) -> V {
        #[cfg(feature = "flat")]
        return self.locals.data[&key];
        #[cfg(not(feature = "flat"))]
        self.locals.data[usize::from(key / 16)].data[usize::from(key % 16)]
    }
    fn set(&mut self, key: u8, value: V) {
        let data = &mut Rc::make_mut(&mut self.locals).data;
        #[cfg(feature = "flat")]
        data.insert(key, value);
        #[cfg(not(feature = "flat"))]
        {
            let page = Rc::make_mut(&mut data[usize::from(key / 16)]);
            page.data[usize::from(key % 16)] = value;
        }
    }
}

type Bound<'f, P> = State<Value<'f, i64, P>, Value<'f, bool, P>>;

impl<'f> Layout<'f> for Counts {
    type State<P> = Bound<'f, P>;
    fn start<P>(self, seed: Value<'f, i64, P>) -> Self::State<P> {
        State {
            locals: Rc::new(Counted {
                #[cfg(feature = "flat")]
                data: (0..=u8::MAX).map(|key| (key, seed)).collect(),
                #[cfg(not(feature = "flat"))]
                data: std::array::from_fn(|_| {
                    Rc::new(Counted {
                        data: [seed; 16],
                        copies: self.pages.clone(),
                    })
                }),
                copies: self.roots,
            }),
            flag: None,
        }
    }
    fn result<P>(state: Self::State<P>) -> Value<'f, i64, P> {
        state.get(7)
    }
}

impl<'f> Branch<'f> for Counts {
    fn split<'p: 'l + 'r, 'l, 'r>(
        state: Bound<'f, Tag<'p>>,
        _: &package::Child<'p, 'l>,
        _: &package::Child<'p, 'r>,
    ) -> (Bound<'f, Tag<'l>>, Bound<'f, Tag<'r>>) {
        (state.clone(), state)
    }
}

fn double<'f, P>(
    block: &mut Builder<'_, 'f, P>,
    state: &mut Bound<'f, P>,
    key: u8,
) -> Result<ValueId<'f, i64>> {
    let v = state.get(key);
    let next = block.int_add(v, v)?;
    state.set(key, next);
    Ok(next.id())
}

fn main() -> Result<()> {
    make_guard!(key);
    let (mut owner, entry) = Owner::new(key)?;
    let counts = Counts::default();
    let mut parent = Pending::new(entry, owner.graph().arg(), counts.clone());
    let saved = {
        let Visit { mut block, state } = parent.builder(&mut owner);
        for i in 0..=u8::MAX {
            double(&mut block, state, i)?;
        }
        let x = state.get(7);
        x.id()
    };
    let mut builder = parent.into_builder(&mut owner);
    let Visit { mut block, state } = builder.parts();
    let cond = block.icmp_gt(state.get(7), 0)?;
    state.flag = Some(cond);
    let (mut left, mut right) = builder.cond_br_new(cond)?;
    assert_eq!(counts.read(), (0, 0));
    let changed = {
        let Visit { mut block, state } = left.builder(&mut owner);
        assert_eq!(state.get(7).id(), saved);
        let y = double(&mut block, state, 7)?;
        double(&mut block, state, 8)?;
        assert!(state.flag.is_some());
        y
    };
    let one_write = if cfg!(feature = "flat") {
        (1, 0)
    } else {
        (1, 1)
    };
    assert_eq!(counts.read(), one_write);
    assert_ne!(saved, changed);
    let (mut a, mut b) = left.with_owned_builder(&mut owner, |mut builder| {
        let Visit { mut block, state } = builder.parts();
        let cond = block.icmp_gt(state.get(7), 1)?;
        builder.cond_br_new(cond)
    })?;
    assert_eq!(counts.read(), one_write);
    right.with_builder(&mut owner, |Visit { mut block, state }| {
        assert_eq!(state.get(7).id(), saved);
        double(&mut block, state, 7)
    })?;
    right.ret(&mut owner)?;
    let Visit { mut block, state } = a.builder(&mut owner);
    assert_eq!(state.get(7).id(), changed);
    double(&mut block, state, 7)?;
    b.with_builder(&mut owner, |v| assert_eq!(v.state.get(7).id(), changed));
    a.ret(&mut owner)?;
    b.ret(&mut owner)?;
    assert_eq!(counts.read(), (2, one_write.1 * 2));
    assert_eq!(owner.graph().checks(), 0);
    let trace = owner.finish()?;
    println!(
        "{} events, 2 branches, {} root and {} page copies, flat map = {}",
        trace.len(),
        counts.read().0,
        counts.read().1,
        cfg!(feature = "flat")
    );
    Ok(())
}
