use super::*;
use llvmkit_ir::FunctionSignature;

mod closed {
    pub trait Signature {}
    pub trait Type {}
}
pub trait ParameterType: Shape + closed::Type {}
impl closed::Type for i64 {}
impl closed::Type for f64 {}
impl ParameterType for i64 {}
impl ParameterType for f64 {}
trait Text {
    const LLVM: &'static str;
}
impl Text for i64 {
    const LLVM: &'static str = "i64";
}
impl Text for f64 {
    const LLVM: &'static str = "double";
}
impl Text for () {
    const LLVM: &'static str = "void";
}
pub trait Signature: FunctionSignature + closed::Signature + 'static {
    type Arguments<P>;
    fn params<P, O, B: ModuleBrand>(_: &Block<'_, P, Self, O, B>) -> Self::Arguments<P>;
    fn arguments() -> String;
    const RESULT: &'static str;
}
macro_rules! supported{
    (($($name:ident:$ty:ty),*) -> $ret:ty)=>{
        impl closed::Signature for fn($($ty),*)->$ret {}
        impl Signature for fn($($ty),*)->$ret {
            type Arguments<P> = ($(Value<P,$ty>,)*);
            fn params<P,O,B:ModuleBrand>(_:&Block<'_,P,Self,O,B>)->Self::Arguments<P>{
                ($(Value::<P,$ty>::new(Word::$name),)*)
            }
            fn arguments()->String{
                [$(format!("{} {}",<$ty as Text>::LLVM,Word::$name)),*].join(", ")
            }
            const RESULT:&'static str=<$ret as Text>::LLVM;
        }
    };
}
supported!((X:i64,Y:i64)->i64);
supported!((X:i64)->i64);
supported!((X:f64)->f64);
supported!((X:i64)->());
struct Symbol {
    signature: std::any::TypeId,
    name: String,
    args: String,
    result: &'static str,
}
pub struct Declaration<S, B: ModuleBrand = DynBrand> {
    symbol: Rc<Symbol>,
    signature: Exact<(S, B)>,
}
#[derive(Debug, PartialEq)]
pub enum Error {
    Name,
    Duplicate,
    Foreign,
    AlreadyDefined,
    Incomplete,
    NoOpenBody,
    WrongSignature,
}
enum End {
    Return(Word),
    Void,
}
#[derive(Default)]
struct Body {
    home: Rc<()>,
    symbol: Option<Rc<Symbol>>,
    rows: Vec<Row>,
    end: Option<End>,
}
#[derive(Default)]
pub struct Storage {
    owner: Rc<()>,
    schemas: memory::Schemas,
    symbols: Vec<Rc<Symbol>>,
    finished: Vec<Body>,
    current: Body,
}
pub struct ModuleBuilder<'s, O = (), B: ModuleBrand = DynBrand> {
    storage: &'s mut Storage,
    origin: Exact<(O, B)>,
}
impl Storage {
    /// Recover only the current unfinished single-block body in this trial.
    pub fn resume<S: Signature>(&mut self) -> Result<FunctionBuilder<'_, S, ()>, Error> {
        let current = &self.current;
        let Some(symbol) = &current.symbol else {
            return Err(Error::NoOpenBody);
        };
        if current.end.is_some() {
            return Err(Error::NoOpenBody);
        }
        if symbol.signature != std::any::TypeId::of::<S>() {
            return Err(Error::WrongSignature);
        }
        Ok(FunctionBuilder {
            m: ModuleBuilder {
                storage: self,
                origin: PhantomData,
            },
            sig: PhantomData,
        })
    }
    pub fn module(&mut self) -> Result<ModuleBuilder<'_>, Error> {
        if self.current.end.is_none() && self.current.symbol.is_some() {
            return Err(Error::Incomplete);
        }
        Ok(ModuleBuilder {
            storage: self,
            origin: PhantomData,
        })
    }
}
impl Storage {
    fn defined(&self, s: &Rc<Symbol>) -> bool {
        self.finished
            .iter()
            .chain([&self.current])
            .any(|b| b.symbol.as_ref().is_some_and(|v| Rc::ptr_eq(v, s)))
    }
}
pub struct FunctionBuilder<'s, S, O = (), B: ModuleBrand = DynBrand> {
    m: ModuleBuilder<'s, O, B>,
    sig: Exact<S>,
}
impl<'s, O, B: ModuleBrand> ModuleBuilder<'s, O, B> {
    /// Register an external declaration under its exact ABI name.
    pub fn declare<S: Signature>(&mut self, name: &str) -> Result<Declaration<S, B>, Error> {
        if name.is_empty()
            || name.starts_with("llvm.")
            || name.starts_with(|c: char| c.is_ascii_digit())
            || !name
                .bytes()
                .all(|n| n.is_ascii_alphanumeric() || b"._".contains(&n))
        {
            return Err(Error::Name);
        }
        if self.storage.symbols.iter().any(|s| s.name == name) {
            return Err(Error::Duplicate);
        }
        let symbol = Rc::new(Symbol {
            signature: std::any::TypeId::of::<S>(),
            name: name.into(),
            args: S::arguments(),
            result: S::RESULT,
        });
        self.storage.symbols.push(Rc::clone(&symbol));
        Ok(Declaration {
            symbol,
            signature: PhantomData,
        })
    }
    fn begin<S: Signature>(self, d: &Declaration<S, B>) -> FunctionBuilder<'s, S, O, B> {
        let s = &mut *self.storage;
        if s.current.end.is_some() {
            let slot = s.finished.push_mut(Body::default());
            std::mem::swap(slot, &mut s.current);
        }
        s.current.symbol = Some(Rc::clone(&d.symbol));
        FunctionBuilder {
            m: self,
            sig: PhantomData,
        }
    }
    /// Declare and open one new function.
    pub fn add_function<S: Signature>(
        mut self,
        name: &str,
    ) -> Result<FunctionBuilder<'s, S, O, B>, Error> {
        let d = self.declare::<S>(name)?;
        Ok(self.begin(&d))
    }
    /// Open a definition for an already registered symbol.
    pub fn define<S: Signature>(
        self,
        d: &Declaration<S, B>,
    ) -> Result<FunctionBuilder<'s, S, O, B>, Error> {
        if !self
            .storage
            .symbols
            .iter()
            .any(|s| Rc::ptr_eq(s, &d.symbol))
        {
            return Err(Error::Foreign);
        }
        if self.storage.defined(&d.symbol) {
            return Err(Error::AlreadyDefined);
        }
        Ok(self.begin(d))
    }
    pub fn ir(&self) -> String {
        let mut text = String::new();
        for (name, body) in &self.storage.schemas {
            text.push_str(&format!("%{name} = type {body}\n"));
        }
        for s in &self.storage.symbols {
            if !self.storage.defined(s) {
                text.push_str(&format!("declare {} @{}({})\n", s.result, s.name, s.args))
            }
        }
        for b in self.storage.finished.iter().chain([&self.storage.current]) {
            if let (Some(s), Some(end)) = (&b.symbol, &b.end) {
                text.push_str(&format!(
                    "define {} @{}({}) {{\nentry:\n",
                    s.result, s.name, s.args
                ));
                for (i, row) in b.rows.iter().enumerate() {
                    text.push_str(&row.print(i))
                }
                match end {
                    End::Return(result) => text.push_str(&format!("  ret {} {result}\n", s.result)),
                    End::Void => text.push_str("  ret void\n"),
                }
                text.push_str("}\n");
            }
        }
        text
    }
}
pub struct Block<'s, P, S, O = (), B: ModuleBrand = DynBrand> {
    module: ModuleBuilder<'s, O, B>,
    stamp: Exact<(P, S)>,
    confinement: PhantomData<Rc<()>>,
}
impl<'s, S: Signature, O, B: ModuleBrand> FunctionBuilder<'s, S, O, B> {
    /// Open the entry block under a reusable exclusive context.
    #[cfg(feature = "legacy-claim")]
    pub fn entry<'v, R>(self, cx: &'v mut Context<R>) -> Block<'s, Point<'v, R, B>, S, O, B> {
        self.borrow_context(cx)
    }
    #[cfg(any(feature = "legacy-claim", feature = "roots"))]
    fn borrow_context<'v, R>(self, _: &'v mut Context<R>) -> Block<'s, Point<'v, R, B>, S, O, B> {
        Block {
            module: self.m,
            stamp: PhantomData,
            confinement: PhantomData,
        }
    }
    /// Lend a fresh entry and recover this specific module.
    pub fn with_entry(
        self,
        run: impl for<'v> FnOnce(
            Block<'s, Visit<'v, B>, S, Origin<'v>, B>,
        ) -> ModuleBuilder<'s, Origin<'v>, B>,
    ) -> ModuleBuilder<'s, O, B> {
        match self.try_with_entry::<std::convert::Infallible>(|entry| Ok(run(entry))) {
            Ok(done) => done,
            Err(never) => match never {},
        }
    }
    /// Propagate an admission error without discarding the prefix.
    pub fn try_with_entry<E>(
        self,
        run: impl for<'v> FnOnce(
            Block<'s, Visit<'v, B>, S, Origin<'v>, B>,
        ) -> Result<ModuleBuilder<'s, Origin<'v>, B>, E>,
    ) -> Result<ModuleBuilder<'s, O, B>, E> {
        let inside = ModuleBuilder {
            storage: self.m.storage,
            origin: PhantomData,
        };
        let done = run(Block {
            module: inside,
            stamp: PhantomData,
            confinement: PhantomData,
        })?;
        Ok(ModuleBuilder {
            storage: done.storage,
            origin: PhantomData,
        })
    }
}
impl<'s, P, S: Signature, O, B: ModuleBrand> Block<'s, P, S, O, B> {
    /// Persist a stable scalar identity, without its visit evidence.
    pub fn id<T: ParameterType>(&self, v: Value<P, T>) -> Id<T, B> {
        Id {
            origin: self.local_home(),
            word: v.raw,
            stamp: PhantomData,
        }
    }
    pub fn admit<T: ParameterType + Shape<Facts = ()>>(
        &self,
        id: &Id<T, B>,
    ) -> Result<Value<P, T>, Admission> {
        match id.word {
            Word::Constant(_) => self.admit_owner(&id.origin)?,
            _ => self.admit_home(&id.origin)?,
        }
        Ok(Value::new(id.word))
    }
    pub(crate) fn local_home(&self) -> LocalHome<B> {
        let storage = &self.module.storage;
        LocalHome {
            owner: Rc::clone(&storage.owner),
            home: Rc::clone(&storage.current.home),
            brand: PhantomData,
        }
    }
    fn admit_owner(&self, id: &LocalHome<B>) -> Result<(), Admission> {
        if !Rc::ptr_eq(&id.owner, &self.module.storage.owner) {
            return Err(Admission::ForeignOwner);
        }
        Ok(())
    }
    pub(crate) fn admit_home(&self, id: &LocalHome<B>) -> Result<(), Admission> {
        self.admit_owner(id)?;
        if !Rc::ptr_eq(&id.home, &self.module.storage.current.home) {
            return Err(Admission::WrongFunction);
        }
        Ok(())
    }
    pub fn params(&self) -> S::Arguments<P> {
        S::params(self)
    }
    pub fn emitter(&mut self) -> Emitter<'_, P> {
        Emitter {
            rows: &mut self.module.storage.current.rows,
            schemas: &mut self.module.storage.schemas,
            point: PhantomData,
            confinement: PhantomData,
        }
    }
    pub fn fneg(&mut self, v: Value<P, f64>) -> Value<P, f64> {
        self.emitter().fneg(v)
    }
}
impl<'s, P, S: Signature, O, B: ModuleBrand> Block<'s, P, S, O, B>
where
    S::Ret: ParameterType,
{
    pub fn ret(self, value: Value<P, S::Ret>) -> ModuleBuilder<'s, O, B> {
        self.module.storage.current.end = Some(End::Return(value.raw));
        self.module
    }
}
impl<'s, P, S: Signature<Ret = ()>, O, B: ModuleBrand> Block<'s, P, S, O, B> {
    pub fn ret_void(self) -> ModuleBuilder<'s, O, B> {
        self.module.storage.current.end = Some(End::Void);
        self.module
    }
}

pub struct Id<T: ParameterType, B: ModuleBrand = DynBrand> {
    origin: LocalHome<B>,
    word: Word,
    stamp: Exact<(T, B)>,
}
#[derive(PartialEq, Debug)]
pub enum Admission {
    ForeignOwner,
    WrongFunction,
}

#[cfg(feature = "roots")]
pub mod root;

pub(crate) struct LocalHome<B: ModuleBrand> {
    owner: Rc<()>,
    home: Rc<()>,
    brand: Exact<B>,
}
