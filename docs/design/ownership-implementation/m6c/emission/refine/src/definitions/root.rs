//! A borrowed root is independent of the persistent owner.
//! This child module alone can borrow the experimental private writer.
use super::*;

pub struct Module<B: ModuleBrand = DynBrand> {
    storage: Storage,
    brand: Exact<B>,
}
impl Module {
    pub fn new() -> Self {
        Self::branded()
    }
}
impl Default for Module {
    fn default() -> Self {
        Self::new()
    }
}
pub struct ScopedRoot<'root>(Exact<&'root ()>);
pub struct Bound<'m, R, B: ModuleBrand = DynBrand> {
    module: &'m mut Module<B>,
    root: Exact<R>,
}
pub struct Place<'v, R, B: ModuleBrand = DynBrand>(Exact<(&'v (), R, B)>);
pub struct Definition<'v, S, R, B: ModuleBrand = DynBrand> {
    body: FunctionBuilder<'v, S, (), B>,
    root: Exact<R>,
}

impl<B: ModuleBrand> Module<B> {
    pub fn branded() -> Self {
        Self {
            storage: Storage::default(),
            brand: PhantomData,
        }
    }
    /// One fresh root for a whole sequence of ordinary method calls.
    pub fn scope<'m, T>(
        &'m mut self,
        run: impl for<'r> FnOnce(Bound<'m, ScopedRoot<'r>, B>) -> T,
    ) -> T {
        run(Bound {
            module: self,
            root: PhantomData,
        })
    }
    fn builder(&mut self) -> Result<ModuleBuilder<'_, (), B>, Error> {
        self.storage.module().map(|loan| ModuleBuilder {
            storage: loan.storage,
            origin: PhantomData,
        })
    }
    pub fn ir(&mut self) -> Result<String, Error> {
        Ok(self.builder()?.ir())
    }
    pub fn declare<S: Signature>(&mut self, name: &str) -> Result<Declaration<S, B>, Error> {
        self.builder()?.declare(name)
    }
    pub fn add_function<S: Signature>(
        &mut self,
        name: &str,
    ) -> Result<FunctionBuilder<'_, S, (), B>, Error> {
        self.builder()?.add_function(name)
    }
    pub fn define<S: Signature>(
        &mut self,
        d: &Declaration<S, B>,
    ) -> Result<FunctionBuilder<'_, S, (), B>, Error> {
        self.builder()?.define(d)
    }
    pub fn resume<S: Signature>(&mut self) -> Result<FunctionBuilder<'_, S, (), B>, Error> {
        self.storage.resume::<S>().map(|f| FunctionBuilder {
            m: ModuleBuilder {
                storage: f.m.storage,
                origin: PhantomData,
            },
            sig: PhantomData,
        })
    }
}
impl<R, B: ModuleBrand> Bound<'_, R, B> {
    pub fn add_function<S: Signature>(
        &mut self,
        name: &str,
    ) -> Result<Definition<'_, S, R, B>, Error> {
        Ok(Definition {
            body: self.module.add_function(name)?,
            root: PhantomData,
        })
    }
    pub fn define<S: Signature>(
        &mut self,
        d: &Declaration<S, B>,
    ) -> Result<Definition<'_, S, R, B>, Error> {
        Ok(Definition {
            body: self.module.define(d)?,
            root: PhantomData,
        })
    }
    pub fn resume<S: Signature>(&mut self) -> Result<Definition<'_, S, R, B>, Error> {
        Ok(Definition {
            body: self.module.resume()?,
            root: PhantomData,
        })
    }
}
impl<'v, S: Signature, R, B: ModuleBrand> Definition<'v, S, R, B> {
    /// The live point comes from borrowing Bound. Do not return that borrow from ret.
    pub fn entry(self) -> Block<'v, Place<'v, R, B>, S, (), B> {
        Block {
            module: self.body.m,
            stamp: PhantomData,
            confinement: PhantomData,
        }
    }
}

/// Lexical roots never share a constructor with temporarily borrowed roots.
#[cfg(feature = "lexical")]
pub struct Lexical<'id>(Exact<&'id ()>);

#[cfg(feature = "lexical")]
#[doc(hidden)]
pub mod expansion {
    use super::*;
    pub use generativity::make_guard;
    pub fn bind<'m, 'id, B: ModuleBrand>(
        module: &'m mut Module<B>,
        _: generativity::Guard<'id>,
    ) -> Bound<'m, Lexical<'id>, B> {
        Bound {
            module,
            root: PhantomData,
        }
    }
}

/// A movable single-body session. Its type remembers the admitted signature.
/// The only mutation path before termination is a temporary visit.
pub struct OwnedFunction<S: Signature, B: ModuleBrand = DynBrand> {
    owner: Module<B>,
    signature: Exact<S>,
}
pub struct During<'v, B: ModuleBrand = DynBrand>(Exact<(&'v (), B)>);

impl<S: Signature, B: ModuleBrand> OwnedFunction<S, B> {
    pub fn new(name: &str) -> Result<Self, Error> {
        let mut owner = Module::<B>::branded();
        owner.add_function::<S>(name)?;
        Ok(Self {
            owner,
            signature: PhantomData,
        })
    }

    fn borrow_open(&mut self) -> FunctionBuilder<'_, S, (), B> {
        FunctionBuilder {
            m: ModuleBuilder {
                storage: &mut self.owner.storage,
                origin: PhantomData,
            },
            sig: PhantomData,
        }
    }

    pub fn visit<T>(
        &mut self,
        run: impl for<'v> FnOnce(&mut Block<'v, During<'v, B>, S, (), B>) -> T,
    ) -> T {
        self.borrow_open().visit(run)
    }
    pub fn with_entry(
        mut self,
        run: impl for<'m, 'v> FnOnce(
            Block<'m, Visit<'v, B>, S, Origin<'v>, B>,
        ) -> ModuleBuilder<'m, Origin<'v>, B>,
    ) -> Module<B> {
        self.borrow_open().with_entry(run);
        self.owner
    }
    /// A closure may return an error even after a successful ret. Return the
    /// actual owner on failure. Do not claim to know it is still open.
    pub fn try_with_entry<E>(
        mut self,
        run: impl for<'m, 'v> FnOnce(
            Block<'m, Visit<'v, B>, S, Origin<'v>, B>,
        ) -> Result<ModuleBuilder<'m, Origin<'v>, B>, E>,
    ) -> Result<Module<B>, (E, Box<Module<B>>)> {
        match self.borrow_open().try_with_entry(run) {
            Ok(_) => Ok(self.owner),
            Err(e) => Err((e, Box::new(self.owner))),
        }
    }
}
impl<S: Signature, O, B: ModuleBrand> FunctionBuilder<'_, S, O, B> {
    /// A non-terminating visit borrows this exact function. The borrow is
    /// private to the callback and the caller keeps the original builder.
    pub fn visit<T>(
        &mut self,
        run: impl for<'v> FnOnce(&mut Block<'v, During<'v, B>, S, (), B>) -> T,
    ) -> T {
        let mut entry = Block {
            module: ModuleBuilder {
                storage: self.m.storage,
                origin: PhantomData,
            },
            stamp: PhantomData,
            confinement: PhantomData,
        };
        run(&mut entry)
    }
}

impl<R> Context<R> {
    /// Explicit driver comparison. Does not add a context argument to unbound definitions.
    pub fn entry<'s, 'v, S: Signature, O, B: ModuleBrand>(
        &'v mut self,
        body: FunctionBuilder<'s, S, O, B>,
    ) -> Block<'s, Point<'v, R, B>, S, O, B> {
        body.borrow_context(self)
    }
}
