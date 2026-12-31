//! Alternative to the process-wide claim in the original experiment.
use super::{BlockBuilder, Exact, Graph};
use std::{cell::Cell, marker::PhantomData, rc::Rc};

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

#[derive(Debug, PartialEq, Eq)]
pub enum WorkerError {
    Busy,
    Unavailable,
}

// Rc is only a marker. A live proof for this root must stay on this thread.
pub struct CurrentThread(PhantomData<Rc<()>>);
pub struct Fresh(());
pub struct Left<'a, K>(PhantomData<&'a mut K>);
pub struct Right<'a, K>(PhantomData<&'a mut K>);

// Keep 'id directly on the context. A generic function item can then be
// passed to scope without specializing K to one particular lifetime.
pub struct WorkerContext<'id, K = CurrentThread> {
    _key: K,
    _invariant: Exact<(&'id (), K)>,
}

impl WorkerContext<'static> {
    /// One independent ordinary root at a time on this thread.
    pub fn try_current() -> Result<Self, WorkerError> {
        if BUSY
            .try_with(|bit| bit.replace(true))
            .map_err(|_| WorkerError::Unavailable)?
        {
            return Err(WorkerError::Busy);
        }
        Ok(Self {
            _key: CurrentThread(PhantomData),
            _invariant: PhantomData,
        })
    }

    /// No reservation. The callback has to work with any fresh identity.
    pub fn scope<R>(run: impl for<'id> FnOnce(&mut WorkerContext<'id, Fresh>) -> R) -> R {
        run(&mut WorkerContext {
            _key: Fresh(()),
            _invariant: PhantomData,
        })
    }
}

impl Drop for CurrentThread {
    fn drop(&mut self) {
        // After TLS teardown the slot is inaccessible and cannot be reclaimed.
        let _ = BUSY.try_with(|bit| bit.set(false));
    }
}

impl<'id, K> WorkerContext<'id, K> {
    /// The parent stays borrowed while either child remains usable.
    pub fn split(
        &mut self,
    ) -> (
        WorkerContext<'id, Left<'_, K>>,
        WorkerContext<'id, Right<'_, K>>,
    ) {
        (
            WorkerContext {
                _key: Left(PhantomData),
                _invariant: PhantomData,
            },
            WorkerContext {
                _key: Right(PhantomData),
                _invariant: PhantomData,
            },
        )
    }
}

impl Graph {
    pub fn entry_in<'p, 'id, K>(
        &'p mut self,
        _: &'p mut WorkerContext<'id, K>,
    ) -> BlockBuilder<'p, WorkerContext<'id, K>> {
        BlockBuilder {
            graph: self,
            bound: PhantomData,
        }
    }
}
