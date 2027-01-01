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
pub struct Lexical<'id>(Exact<&'id ()>);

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
