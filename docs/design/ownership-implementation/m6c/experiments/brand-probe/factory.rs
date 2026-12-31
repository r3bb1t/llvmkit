//! A single-threaded client. Bytes select repetitions of a toy add.
//! The jobs own their input, IR and map. No macro or external context.
#![forbid(unsafe_code)]
use scope::{Family, Integer, Module, ModuleBuilder, Owned, Saved};
use std::collections::HashMap;

pub enum Lifted {}

// One operation in the toy language. Its input position is the lifter's
// current index because these operations are uniform and straight-line.
pub struct Decoded {
    pub doublings: u8,
}

// Facts about one source operation. These are independent of the IR
// representation and valid after the next visit or completion.
#[derive(Debug, PartialEq, Eq)]
pub struct StepInfo {
    pub at: usize,
    pub doublings: u8,
}

struct State<V> {
    input: Vec<u8>,
    pc: usize,
    values: HashMap<u32, V>,
}

struct Work<'id> {
    builder: ModuleBuilder<'id, Lifted>,
    state: State<Integer<'id, Lifted>>,
}

struct Application;
impl Family for Application {
    type Work<'id> = Work<'id>;
}

fn start(mut builder: ModuleBuilder<'_, Lifted>, input: Vec<u8>) -> Work<'_> {
    let arg = builder.entry().arg();
    Work {
        builder,
        state: State {
            input,
            pc: 0,
            values: HashMap::from([(0, arg)]),
        },
    }
}

fn record(work: &mut Work<'_>, instruction: &Decoded) -> StepInfo {
    let at = work.state.pc;
    for _ in 0..instruction.doublings {
        let x = work.state.values[&0];
        let sum = work.builder.entry().int_add(x, x);
        work.state.values.insert(0, sum);
    }
    work.state.pc += 1;
    StepInfo {
        at,
        doublings: instruction.doublings,
    }
}

// Keep the original stream caller as a comparison.
fn advance(work: &mut Work<'_>) -> Option<StepInfo> {
    let doublings = *work.state.input.get(work.state.pc)?;
    Some(record(work, &Decoded { doublings }))
}

fn finish(work: Work<'_>) -> Module<Lifted> {
    work.builder.finish(work.state.values[&0])
}

pub struct Lifter {
    work: Owned<Application>,
}

impl Lifter {
    pub fn new(input: Vec<u8>) -> Self {
        Self {
            work: Owned::new(|builder| start(builder, input)),
        }
    }

    pub fn step(&mut self) -> Option<StepInfo> {
        self.work.with_mut(advance)
    }

    pub fn lift_one(&mut self, instruction: &Decoded) -> StepInfo {
        self.work.with_mut(|work| record(work, instruction))
    }

    pub fn snapshot(&self) -> Saved<Lifted> {
        self.work.with(|w| w.builder.save(w.state.values[&0]))
    }

    pub fn finish(self) -> Module<Lifted> {
        self.work.finish(finish)
    }
}

// Standalone controls
fn storable<T: 'static>(_: &T) {}

// The private choice of storage lifetime should impose no such
// requirement on data borrowed from the application.
struct Borrowed<'input>(std::marker::PhantomData<&'input [u8]>);
impl<'input> Family for Borrowed<'input> {
    type Work<'id> = (ModuleBuilder<'id, Lifted>, &'input [u8]);
}

fn borrowed(input: &[u8]) -> Owned<Borrowed<'_>> {
    Owned::new(|builder| (builder, input))
}

fn inspect(a: &mut Lifter, b: &mut Lifter) {
    a.work.with_mut(|left| {
        b.work.with_mut(|right| {
            let x = left.state.values[&0];
            let y = right.state.values[&0];
            let _ = left.builder.save(x);
            let _ = right.builder.save(y);
        });
    });
}

fn main() {
    let bytes = vec![3, 5];
    let reader = borrowed(&bytes);
    let input = reader.with(|(_, source)| *source);
    assert_eq!(input, bytes);

    let mut jobs = vec![Lifter::new(vec![1, 2]), Lifter::new(vec![1, 1])];
    storable(&jobs);
    let reports: Vec<_> = jobs.iter_mut().map(|job| job.step().unwrap()).collect();
    storable(&reports);
    let saved = jobs[0].snapshot();
    jobs.swap(0, 1);
    let mut a = jobs.pop().unwrap();
    let mut b = jobs.pop().unwrap();
    inspect(&mut a, &mut b);
    let a_last = a.step().unwrap();
    let b_last = b.step().unwrap();
    assert_eq!(a.step(), None);
    assert_eq!(b.step(), None);
    let first = a.finish();
    let second = b.finish();
    assert_eq!(
        reports[0],
        StepInfo {
            at: 0,
            doublings: 1
        }
    );
    assert_eq!(
        a_last,
        StepInfo {
            at: 1,
            doublings: 2
        }
    );
    assert_eq!(
        b_last,
        StepInfo {
            at: 1,
            doublings: 1
        }
    );
    assert_eq!(first.evaluate(3), 24);
    assert_eq!(second.evaluate(3), 12);
    assert_eq!(first.lookup(&saved), Some(1));
    assert_eq!(second.lookup(&saved), None);

    // The helper also works with a scoped construction.
    let third = ModuleBuilder::scope(|builder| {
        let mut work = start(builder, vec![1]);
        assert_eq!(
            advance(&mut work),
            Some(StepInfo {
                at: 0,
                doublings: 1
            })
        );
        finish(work)
    });
    assert_eq!(third.evaluate(3), 6);
    println!("PASS factory returned movable unfinished jobs with application-defined state");
}
