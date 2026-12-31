//! D7 and D13 experiment. One append-only block with an i64 parameter.
//! A construction owns its values across many independent writer loans.
#![forbid(unsafe_code)]
use std::marker::PhantomData;

type Invariant<T> = PhantomData<fn(T) -> T>;

// Restrict fresh identity creation to these entry points. The rest of the
// model must consume a key even when constructing an empty graph.
mod identity {
    use super::{Family, ModuleBuilder, sealed::Bundle};

    pub struct Key<'id>(super::Invariant<&'id ()>);

    pub fn scope<T>(run: impl for<'id> FnOnce(Key<'id>) -> T) -> T {
        run(Key(std::marker::PhantomData))
    }

    // The storage lifetime is a private choice. Distinct packages share
    // this representation. This module cannot open Bundle's fields.
    pub struct Owned<F: Family>(Bundle<'static, F>);

    impl<F: Family> Owned<F> {
        pub fn new<R>(init: impl for<'id> FnOnce(ModuleBuilder<'id, R>) -> F::Work<'id>) -> Self {
            Self(Bundle::new(Key(std::marker::PhantomData), init))
        }

        pub fn with<T>(&self, read: impl for<'id> FnOnce(&F::Work<'id>) -> T) -> T {
            self.0.read(read)
        }

        pub fn with_mut<T>(&mut self, visit: impl for<'id> FnOnce(&mut F::Work<'id>) -> T) -> T {
            self.0.visit(visit)
        }

        pub fn finish<T>(self, run: impl for<'id> FnOnce(F::Work<'id>) -> T) -> T {
            self.0.consume(run)
        }
    }

    #[cfg(ordinary)]
    impl<'id> From<generativity::Guard<'id>> for Key<'id> {
        fn from(_: generativity::Guard<'id>) -> Self {
            Self(std::marker::PhantomData)
        }
    }
}

pub use identity::{Key, Owned};

/// The application chooses what it keeps next to its builder.
pub trait Family {
    type Work<'id>;
}

// This sibling sees the contents at an abstract lifetime. Only the
// identity module can unwrap Owned or manufacture a Key.
mod sealed {
    use super::{Family, Invariant, Key, ModuleBuilder, PhantomData};

    pub(super) struct Bundle<'id, F: Family> {
        work: F::Work<'id>,
        _id: Invariant<(&'id (), F)>,
    }

    impl<'id, F: Family> Bundle<'id, F> {
        pub(super) fn new<R>(
            key: Key<'id>,
            init: impl for<'fresh> FnOnce(ModuleBuilder<'fresh, R>) -> F::Work<'fresh>,
        ) -> Self {
            Self {
                work: init(ModuleBuilder::new(key)),
                _id: PhantomData,
            }
        }

        pub(super) fn read<T>(&self, run: impl for<'fresh> FnOnce(&F::Work<'fresh>) -> T) -> T {
            run(&self.work)
        }

        pub(super) fn visit<T>(
            &mut self,
            run: impl for<'fresh> FnOnce(&mut F::Work<'fresh>) -> T,
        ) -> T {
            run(&mut self.work)
        }

        pub(super) fn consume<T>(self, run: impl for<'fresh> FnOnce(F::Work<'fresh>) -> T) -> T {
            run(self.work)
        }
    }
}

// A caller should only need the model crate. Keep the guard's backing
// declarations in the same lexical scope as the unfinished module.
#[cfg(ordinary)]
#[doc(hidden)]
pub use generativity::make_guard as make_module_guard;

#[cfg(ordinary)]
#[macro_export]
macro_rules! module_builder {
    ($name:ident : $role:ty) => {
        $crate::make_module_guard!(key);
        let $name = $crate::ModuleBuilder::<$role>::new(key.into());
    };
}

// Only storage can manufacture a slot. Keep block operations, the callback
// and direct access on the other side of this boundary.
mod storage {
    use super::{Invariant, Key, PhantomData};
    use std::rc::Rc;

    pub struct Integer<'id, R> {
        slot: usize,
        brand: Invariant<(&'id (), R)>,
    }

    impl<R> Copy for Integer<'_, R> {}
    impl<R> Clone for Integer<'_, R> {
        fn clone(&self) -> Self {
            *self
        }
    }

    // Only saved IDs crossing the construction boundary need an instance tag.
    pub struct Saved<R> {
        owner: Rc<()>,
        slot: usize,
        role: Invariant<R>,
    }

    pub struct ModuleBuilder<'id, R> {
        _key: Key<'id>,
        owner: Rc<()>,
        adds: Vec<[Integer<'id, R>; 2]>,
    }

    pub struct Module<R> {
        owner: Rc<()>,
        adds: Vec<[usize; 2]>,
        result: usize,
        role: Invariant<R>,
    }

    impl<'id, R> ModuleBuilder<'id, R> {
        pub fn new(_key: Key<'id>) -> Self {
            Self {
                _key,
                owner: Rc::new(()),
                adds: Vec::new(),
            }
        }

        pub fn save(&self, x: Integer<'id, R>) -> Saved<R> {
            Saved {
                owner: self.owner.clone(),
                slot: x.slot,
                role: PhantomData,
            }
        }

        // Collapse the single-block return and module completion for this trial.
        pub fn finish(self, result: Integer<'id, R>) -> Module<R> {
            Module {
                owner: self.owner,
                adds: self
                    .adds
                    .into_iter()
                    .map(|pair| pair.map(|x| x.slot))
                    .collect(),
                result: result.slot,
                role: PhantomData,
            }
        }
    }

    impl<'id, R> ModuleBuilder<'id, R> {
        pub(super) fn arg(&self) -> Integer<'id, R> {
            Integer {
                slot: 0,
                brand: PhantomData,
            }
        }

        pub(super) fn append(&mut self, x: Integer<'id, R>, y: Integer<'id, R>) -> Integer<'id, R> {
            self.adds.push([x, y]);
            Integer {
                slot: self.adds.len(),
                brand: PhantomData,
            }
        }
    }

    impl<R> Module<R> {
        pub fn lookup(&self, id: &Saved<R>) -> Option<usize> {
            Rc::ptr_eq(&self.owner, &id.owner).then_some(id.slot)
        }

        pub fn evaluate(&self, arg: i64) -> i64 {
            let mut values = vec![arg];
            for &[x, y] in &self.adds {
                values.push(values[x].wrapping_add(values[y]));
            }
            values[self.result]
        }
    }
}

pub use storage::{Integer, Module, ModuleBuilder, Saved};

pub struct BlockBuilder<'loan, 'id, R>(&'loan mut ModuleBuilder<'id, R>);

impl<'id, R> ModuleBuilder<'id, R> {
    pub fn scope<T>(run: impl for<'fresh> FnOnce(ModuleBuilder<'fresh, R>) -> T) -> T {
        identity::scope(|key| run(ModuleBuilder::new(key)))
    }

    pub fn entry(&mut self) -> BlockBuilder<'_, 'id, R> {
        BlockBuilder(self)
    }

    pub fn with_entry<T>(&mut self, run: impl FnOnce(&mut BlockBuilder<'_, 'id, R>) -> T) -> T {
        run(&mut self.entry())
    }
}

impl<'id, R> BlockBuilder<'_, 'id, R> {
    pub fn arg(&self) -> Integer<'id, R> {
        self.0.arg()
    }

    pub fn int_add(&mut self, x: Integer<'id, R>, y: Integer<'id, R>) -> Integer<'id, R> {
        self.0.append(x, y)
    }
}
