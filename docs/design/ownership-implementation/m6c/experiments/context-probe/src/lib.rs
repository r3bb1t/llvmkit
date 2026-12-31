#![forbid(unsafe_code)]
// Throwaway model. One graph owns one fixed append-only entry and one i64 argument.
use std::{
    any::TypeId,
    marker::PhantomData,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use std::{collections::HashMap, hash::Hash};

type Exact<T> = PhantomData<fn(T) -> T>;

// Fixed mock registry so no allocation or application code is needed under the lock.
// This limit is solely for the experiment.
static HELD: Mutex<[Option<TypeId>; 4]> = Mutex::new([None; 4]);

#[derive(Debug, PartialEq, Eq)]
pub enum Acquire {
    Busy,
    Full,
}

// The context stays outside the writer. Values borrow both the graph
// and this unique context for the same invariant lifetime.
pub struct BuilderContext<K: 'static>(Exact<K>);

impl<K: 'static> BuilderContext<K> {
    pub fn acquire() -> Result<Self, Acquire> {
        let key = TypeId::of::<K>();
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if held.contains(&Some(key)) {
            return Err(Acquire::Busy);
        }
        let free = held.iter_mut().find(|i| i.is_none()).ok_or(Acquire::Full)?;
        *free = Some(key);
        Ok(Self(PhantomData))
    }
}

impl<K: 'static> Drop for BuilderContext<K> {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = held.iter_mut().find(|i| **i == Some(TypeId::of::<K>())) {
            *slot = None;
        }
    }
}

// Distinct outer types prevent naming the scoped route via acquire::<Scoped>().
pub struct Named<K>(Exact<K>);
pub enum Scoped {}

#[derive(Debug, PartialEq, Eq)]
pub enum Lookup {
    Foreign,
    Missing,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Emit {
    Storage,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Exhausted;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id<W> {
    owner: u64,
    slot: usize,
    ty: Exact<W>,
}

pub struct Graph {
    arg: Id<i64>,
    adds: Vec<[Id<i64>; 2]>,
}

pub struct BlockBuilder<'p, K> {
    graph: &'p mut Graph,
    bound: Exact<(&'p (), K)>,
}

pub struct Int<'p, K, W> {
    id: Id<W>,
    bound: Exact<(&'p (), K)>,
}

impl<K, W: Copy> Copy for Int<'_, K, W> {}

impl<K, W: Copy> Clone for Int<'_, K, W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, W> Int<'_, K, W> {
    pub fn id(self) -> Id<W> {
        self.id
    }
}

impl Graph {
    pub fn new() -> Result<Self, Exhausted> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let owner = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
            .map_err(|_| Exhausted)?;
        Ok(Self {
            arg: Id {
                owner,
                slot: 0,
                ty: PhantomData,
            },
            adds: vec![],
        })
    }

    pub fn entry<'p, K: 'static>(
        &'p mut self,
        _cx: &'p mut BuilderContext<K>,
    ) -> BlockBuilder<'p, Named<K>> {
        BlockBuilder {
            graph: self,
            bound: PhantomData,
        }
    }

    pub fn with_entry<R>(
        &mut self,
        f: impl for<'p> FnOnce(&mut BlockBuilder<'p, Scoped>) -> R,
    ) -> R {
        f(&mut BlockBuilder {
            graph: self,
            bound: PhantomData,
        })
    }
}

impl<'p, K> BlockBuilder<'p, K> {
    pub fn arg(&self) -> Int<'p, K, i64> {
        Int {
            id: self.graph.arg,
            bound: PhantomData,
        }
    }

    // Same fixed position. A fresh entry uses a higher-ranked callback.
    pub fn with_position<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        f(self)
    }

    pub fn admit(&self, id: Id<i64>) -> Result<Int<'p, K, i64>, Lookup> {
        if self.graph.arg.owner != id.owner {
            return Err(Lookup::Foreign);
        }
        if self.graph.adds.len() < id.slot {
            return Err(Lookup::Missing);
        }
        Ok(Int {
            id,
            bound: PhantomData,
        })
    }

    pub fn bind<'m, T>(
        &self,
        values: &'m mut Values<T>,
    ) -> Result<BoundValues<'m, 'p, K, T>, Lookup> {
        if self.graph.arg.owner != values.owner {
            return Err(Lookup::Foreign);
        }
        Ok(BoundValues {
            values,
            bound: PhantomData,
        })
    }

    pub fn int_add(
        &mut self,
        x: Int<'p, K, i64>,
        y: Int<'p, K, i64>,
    ) -> Result<Int<'p, K, i64>, Emit> {
        self.graph.adds.try_reserve(1).map_err(|_| Emit::Storage)?;
        self.graph.adds.push([x.id, y.id]);
        Ok(Int {
            id: Id {
                slot: self.graph.adds.len(),
                ..self.graph.arg
            },
            bound: PhantomData,
        })
    }
}

// An application owns this collection independently of its writer. Only
// values from the same append-only entry can be put in it.
pub struct Values<T> {
    owner: u64,
    slots: HashMap<T, Id<i64>>,
}

impl Graph {
    pub fn values<T>(&self) -> Values<T> {
        Values {
            owner: self.arg.owner,
            slots: HashMap::new(),
        }
    }
}

pub struct BoundValues<'m, 'p, K, T> {
    values: &'m mut Values<T>,
    bound: Exact<(&'p (), K)>,
}

impl<'p, K, T: Hash + Eq> BoundValues<'_, 'p, K, T> {
    pub fn get(&self, key: &T) -> Option<Int<'p, K, i64>> {
        self.values.slots.get(key).map(|id| Int {
            id: *id,
            bound: PhantomData,
        })
    }

    pub fn set(&mut self, key: T, x: Int<'p, K, i64>) -> Result<(), Emit> {
        self.values
            .slots
            .try_reserve(1)
            .map_err(|_| Emit::Storage)?;
        self.values.slots.insert(key, x.id);
        Ok(())
    }
}
