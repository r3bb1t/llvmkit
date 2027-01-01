// Compiled against temporary copies of the actual model. Faults never enter normal code.
#![forbid(unsafe_code)]
mod arena;
mod op;
use arena::{Code, Error, Graph};
use op::{Bits, Layout};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

static ARMED: AtomicBool = AtomicBool::new(false);

fn interrupt() {
    if ARMED.swap(false, Ordering::Relaxed) {
        panic!("deliberate interruption")
    }
}

fn main() -> Result<(), Error> {
    let mut g = Graph::new()?;
    let (x, before) = g.visit(|w| {
        let x = w.parameter(Bits::<8>);
        let a = w.int_add(x, x);
        (x.save(), a.instruction())
    });
    let counts = g.counts();
    ARMED.store(true, Ordering::Relaxed);
    let failure = catch_unwind(AssertUnwindSafe(|| {
        g.visit(|w| {
            let local = w.resolve(x)?;
            Ok::<_, Error>(w.int_add(local, local).value().save())
        })
    }));
    assert_eq!(
        failure
            .err()
            .and_then(|e| e.downcast_ref::<&str>().copied()),
        Some("deliberate interruption")
    );
    assert_eq!(g.counts(), counts);
    assert!(g.occurrences(x)?.eq([(before, 0), (before, 1)]));
    let new = g.visit(|w| {
        let local = w.resolve(x)?;
        Ok::<_, Error>(w.int_add(local, local).instruction())
    })?;
    assert_ne!(new, before);
    assert_eq!(g.inspect(new)?, (Code::Add([(); 2]), Layout::Int(8)));
    assert!(
        g.occurrences(x)?
            .eq([(before, 0), (before, 1), (new, 0), (new, 1)])
    );
    Ok(())
}
