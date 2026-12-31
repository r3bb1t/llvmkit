#![forbid(unsafe_code)]
use graph::{Builder, Event, Result, Value, ValueId, bridge::Owner, make_guard};
use std::collections::{HashMap, VecDeque};
use work::{Layout, Pending, Visit};

#[derive(Clone, Copy)]
struct App<'src>(&'src str);
struct State<'src, I, Flag> {
    label: &'src str,
    total: I,
    locals: HashMap<String, I>,
    flag: Option<Flag>,
    steps: usize,
}

type Bound<'src, 'f, P> = State<'src, Value<'f, i64, P>, Value<'f, bool, P>>;

impl<'src, 'f> Layout<'f> for App<'src> {
    type State<P> = Bound<'src, 'f, P>;
    fn start<P>(self, seed: Value<'f, i64, P>) -> Self::State<P> {
        State {
            label: self.0,
            total: seed,
            locals: HashMap::from([("step".to_owned(), seed)]),
            flag: None,
            steps: 0,
        }
    }

    fn result<P>(state: Self::State<P>) -> Value<'f, i64, P> {
        state.total
    }
}

trait Locals<V> {
    fn get(&self, name: &str) -> Option<V>;
    fn set(&mut self, name: &str, value: V);
}

impl<I: Copy, Flag> Locals<I> for State<'_, I, Flag> {
    fn get(&self, name: &str) -> Option<I> {
        self.locals.get(name).copied()
    }
    fn set(&mut self, name: &str, value: I) {
        self.locals.insert(name.to_owned(), value);
    }
}

// The consumer's arithmetic trait can use the exact branded type.
trait Add64 {
    type Int: Copy;
    type Error;
    fn add(&mut self, a: Self::Int, b: Self::Int) -> std::result::Result<Self::Int, Self::Error>;
}

impl<'f, P> Add64 for Builder<'_, 'f, P> {
    type Int = Value<'f, i64, P>;
    type Error = graph::Error;
    fn add(&mut self, a: Self::Int, b: Self::Int) -> Result<Self::Int> {
        self.int_add(a, b)
    }
}

// Exercise the exact same consumer helper without the IR model.
struct Concrete;
impl Add64 for Concrete {
    type Int = u64;
    type Error = std::convert::Infallible;
    fn add(&mut self, a: u64, b: u64) -> std::result::Result<u64, Self::Error> {
        Ok(a.wrapping_add(b))
    }
}

impl<I: Copy, Flag> State<'_, I, Flag> {
    fn read_adjusted<B: Add64<Int = I>>(
        &self,
        block: &mut B,
        adjustment: I,
    ) -> std::result::Result<I, B::Error> {
        block.add(self.total, adjustment)
    }
}

fn add_named<B: Add64>(
    block: &mut B,
    locals: &mut impl Locals<B::Int>,
    key: &str,
) -> std::result::Result<Option<B::Int>, B::Error> {
    let Some(value) = locals.get(key) else {
        return Ok(None);
    };
    let next = block.add(value, value)?;
    locals.set(key, next);
    Ok(Some(next))
}

fn update<'f, P>(
    block: &mut Builder<'_, 'f, P>,
    state: &mut Bound<'_, 'f, P>,
) -> Result<ValueId<'f, i64>> {
    let step = state.get("step").unwrap();
    let derived = state.read_adjusted(block, step)?;
    state.total = block.int_add(state.total, derived)?;
    state.set("last", state.total);
    state.flag = Some(block.icmp_gt(state.total, 0)?);
    state.steps += 1;
    Ok(state.total.id())
}

fn main() -> Result<()> {
    let name = String::from("running total");
    let mut concrete = State::<u64, bool> {
        label: &name,
        total: 0,
        locals: HashMap::from([("step".to_owned(), 7)]),
        flag: None,
        steps: 0,
    };
    assert_eq!(
        add_named(&mut Concrete, &mut concrete, "step"),
        Ok(Some(14))
    );
    assert_eq!(concrete.get("step"), Some(14));

    let app = App(&name);
    make_guard!(key);
    let (mut owner, mut entry) = Owner::new(key)?;
    let f = owner.graph();
    let input = f.arg();
    let condition = entry.builder(f).icmp_gt(input, 0)?;
    let (mut left, right) = entry.cond_br_new(f, condition)?;
    let x = left.int_add(f, input, input)?;
    let y = right.operand(input);
    let mut a = Pending::new(left, x, app);
    let mut b = Pending::new(right, y, app);
    let saved = {
        let Visit { mut block, state } = a.builder(&mut owner);
        assert_eq!(state.total.id(), x.id());
        state.total = block.int_add(state.total, input)?;
        update(&mut block, state)?
    };
    assert!(matches!(
        owner.graph().observe(saved),
        Some(Event::Add { .. })
    ));
    b.with_builder(&mut owner, |Visit { mut block, state }| {
        assert_eq!(state.total.id(), input.id());
        state.total = block.int_add(state.total, input)?;
        update(&mut block, state)
    })?;
    // Separate helper call. The second lookup returns early.
    let last = {
        let Visit { mut block, state } = a.builder(&mut owner);
        let last = add_named(&mut block, state, "last")?.unwrap().id();
        assert!(add_named(&mut block, state, "missing")?.is_none());
        last
    };
    assert_ne!(saved, last);
    let mut queue = VecDeque::from([b, a]);
    let mut a = queue.pop_back().unwrap();
    a.with_builder(&mut owner, |Visit { mut block, state }| {
        assert_eq!(state.total.id(), saved);
        assert_eq!(state.label, name);
        assert_eq!(state.get("last").unwrap().id(), last);
        assert!(state.get("missing").is_none());
        assert!(state.flag.is_some());
        assert_eq!(state.steps, 1);
        assert!(add_named(&mut block, state, "last")?.is_some());
        update(&mut block, state)
    })?;
    a.ret(&mut owner)?;
    let mut b = queue.pop_front().unwrap();
    // A user exception after a successful operation has no copy-back step.
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        b.with_builder(&mut owner, |Visit { mut block, state }| {
            update(&mut block, state).unwrap();
            std::panic::panic_any("after update");
        });
    }));
    let payload = panic.expect_err("the deliberate interruption must run");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"after update"));
    let Visit { mut block, state } = b.builder(&mut owner);
    assert_eq!(state.steps, 2);
    assert_eq!(state.get("last").unwrap().id(), state.total.id());
    update(&mut block, state)?;
    b.ret(&mut owner)?;
    assert_eq!(owner.graph().checks(), 0);
    let trace = owner.finish()?;
    println!("{} events, normal and scoped visits", trace.len());
    Ok(())
}
