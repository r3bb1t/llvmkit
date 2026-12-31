//! Rust-specific tests of worker isolation. LLVMContext.h recommends a
//! context per thread but has no corresponding Rust ownership protocol.
#![forbid(unsafe_code)]
use context_probe::{BlockBuilder, Graph, Id, Int, Lookup, Values, WorkerContext, WorkerError};
use std::{sync::Barrier, thread};

struct Job {
    graph: Graph,
    saved: Values<u8>,
}

impl Job {
    fn new() -> Self {
        let graph = Graph::new().unwrap();
        let saved = graph.values();
        Self { graph, saved }
    }

    fn step<K>(&mut self, context: &mut WorkerContext<'_, K>) -> Id<i64> {
        let mut block = self.graph.entry_in(context);
        let mut saved = block.bind(&mut self.saved).unwrap();
        let input = saved.get(&0).unwrap_or_else(|| block.arg());
        let sum = twice(&mut block, input);
        let result = block.with_position(|here| twice(here, sum));
        saved.set(0, result);
        result.id()
    }
}

fn twice<'p, K>(block: &mut BlockBuilder<'p, K>, x: Int<'p, K, i64>) -> Int<'p, K, i64> {
    block.int_add(x, x)
}

fn start<K>(context: &mut WorkerContext<'_, K>) -> Job {
    let mut job = Job::new();
    job.step(context);
    job
}

fn worker(rendezvous: &Barrier) -> (Job, Id<i64>) {
    let claim = WorkerContext::try_current();
    // Both acquisition attempts must complete before either worker releases.
    rendezvous.wait();
    let mut context = claim.unwrap();
    assert!(matches!(
        WorkerContext::try_current(),
        Err(WorkerError::Busy)
    ));
    let mut a = start(&mut context);
    let mut b = WorkerContext::scope(start);
    let saved = a.step(&mut context);
    {
        let (mut left, mut right) = context.split();
        let mut first = a.graph.entry_in(&mut left);
        let mut second = b.graph.entry_in(&mut right);
        let x = first.admit(saved).unwrap();
        let y = second.arg();
        assert!(matches!(second.admit(saved), Err(Lookup::Foreign)));
        assert!(matches!(second.bind(&mut a.saved), Err(Lookup::Foreign)));
        let _ = second.int_add_named(y, y, "second");
        let _ = twice(&mut first, x);
    }
    let next = a.step(&mut context);
    assert_ne!(saved, next);
    WorkerContext::scope(|inner| {
        let _ = b.step(inner);
        WorkerContext::scope(|nested| {
            let _ = b.step(nested);
        });
        // The fresh callback identity does not depend on thread-local state.
        thread::scope(|s| {
            s.spawn(|| b.step(inner)).join().unwrap();
        });
    });
    (a, next)
}

fn main() {
    let rendezvous = Barrier::new(2);
    let mut jobs = thread::scope(|s| {
        let a = s.spawn(|| worker(&rendezvous));
        let b = s.spawn(|| worker(&rendezvous));
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_ne!(jobs[0].1, jobs[1].1);
    let mut context = WorkerContext::try_current().unwrap();
    for (job, id) in &mut jobs {
        job.graph.with_entry(|block| {
            let saved = block.bind(&mut job.saved).unwrap().get(&0).unwrap();
            assert_eq!(saved.id(), *id);
            let _ = twice(block, saved);
        });
        assert_ne!(job.step(&mut context), *id);
    }
    drop(context);
    assert!(WorkerContext::try_current().is_ok());
    // Leaking a claim denies re-entry on this thread. Isolate that test.
    thread::spawn(|| {
        std::mem::forget(WorkerContext::try_current().unwrap());
        assert!(matches!(
            WorkerContext::try_current(),
            Err(WorkerError::Busy)
        ));
    })
    .join()
    .unwrap();
    assert!(WorkerContext::try_current().is_ok());
    println!("PASS simultaneous workers, split, nested scope, handoff and reacquisition");
}
