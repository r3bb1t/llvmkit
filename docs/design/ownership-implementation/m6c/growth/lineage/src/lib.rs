//! External lab. One owner encapsulates a production module and its sole SSA state.
//! This restricted i32 grammar exposes no other way to write the graph.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    ConstantFolder, DynBrand as B, IntPredicate, IntValueId, IntVariable, IrError, IrResult,
    LayoutToken, Linkage, Module, SsaBlock, SsaBuilder, SsaState, TypedFunctionId,
};
use std::marker::PhantomData;

mod history;
pub use history::Definition;

type Id = IntValueId<i32, B>;
pub type Label = SsaBlock<i32, B>;
pub type Var = IntVariable<i32, B>;
type Builder<'a, 'm> = SsaBuilder<'a, 'm, B, ConstantFolder, i32>;
type Stamp<'a> = PhantomData<fn(&'a ()) -> &'a ()>;

pub struct Graph {
    module: Module<B>,
    fun: TypedFunctionId<i32, (i32,), B>,
    state: SsaState<B>,
}

pub struct Bound<'m, 'r> {
    key: LayoutToken<'m, B>,
    fun: TypedFunctionId<i32, (i32,), B>,
    state: &'m mut SsaState<B>,
    stamp: Stamp<'r>,
}

#[doc(hidden)]
pub use generativity::make_guard;

#[macro_export]
macro_rules! bind_graph {
    ($name:ident = $owner:expr) => {
        $crate::make_guard!(root);
        let mut $name = ($owner).bind(root);
    };
}

impl Graph {
    pub fn new() -> IrResult<Self> {
        let mut module = Module::dynamic("lineage")?;
        let mut key = module.layout_token();
        let m = key.module();
        let fun = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        let state = SsaState::for_function(m, m.resolve(fun)?.as_function())?;
        Ok(Self { module, fun, state })
    }
    fn borrow<'r>(&mut self) -> Bound<'_, 'r> {
        Bound {
            key: self.module.layout_token(),
            fun: self.fun,
            state: &mut self.state,
            stamp: PhantomData,
        }
    }
    #[doc(hidden)]
    pub fn bind<'r>(&mut self, _: generativity::Guard<'r>) -> Bound<'_, 'r> {
        self.borrow()
    }
    pub fn scope<T>(
        &mut self,
        f: impl for<'r> FnOnce(&mut Bound<'_, 'r>) -> IrResult<T>,
    ) -> IrResult<T> {
        f(&mut self.borrow())
    }
    /// Exact persistent LLVM identity for an already permanent definition.
    pub fn argument(&self) -> IrResult<Id> {
        Ok(self.module.resolve(self.fun)?.params().0.id())
    }
    pub fn variable_count(&self) -> usize {
        self.state.variable_count()
    }
    pub fn prefix(&self) -> String {
        self.module.to_string()
    }
    pub fn verified(&mut self) -> IrResult<String> {
        self.scope(|g| g.writer()?.finish())?;
        self.module.verify_borrowed()?;
        Ok(self.prefix())
    }
}

impl<'m, 'r> Bound<'m, 'r> {
    fn writer(&mut self) -> IrResult<Builder<'_, 'm>> {
        let f = self.key.module().resolve(self.fun)?.as_function();
        SsaBuilder::for_function(&mut self.key, f, self.state)
    }
    pub fn label(&mut self, name: &str) -> IrResult<Label> {
        Ok(self.writer()?.create_block(name)?)
    }
    pub fn var(&mut self, name: &str) -> IrResult<Var> {
        Ok(self.writer()?.declare_int_var(name))
    }
    pub fn seal(&mut self, target: Label) -> IrResult<()> {
        self.writer()?.seal_block(target)
    }
    pub fn block(&mut self, at: Label) -> IrResult<Block<'_, 'm, 'r>> {
        let arg = self.key.module().resolve(self.fun)?.params().0.id();
        let stamp = self.stamp;
        let mut b = self.writer()?;
        b.switch_to_block(at)?;
        Ok(Block { b, at, arg, stamp })
    }
}

pub struct Block<'p, 'm, 'r> {
    b: Builder<'p, 'm>,
    at: Label,
    arg: Id,
    stamp: Stamp<'r>,
}

#[derive(Clone, Copy)]
pub struct Word<'p, 'r>(Id, Stamp<'p>, Stamp<'r>);

pub struct Resolution<'p, 'r> {
    pub value: Word<'p, 'r>,
    pub redirected: bool,
}

impl<'p, 'm, 'r> Block<'p, 'm, 'r> {
    fn local(&self, id: Id) -> Word<'p, 'r> {
        Word(id, PhantomData, self.stamp)
    }
    pub fn argument(&self) -> Word<'p, 'r> {
        self.local(self.arg)
    }
    pub fn set(&mut self, x: Var, v: Word<'p, 'r>) -> IrResult<()> {
        self.b.def_int_var(x, v.0)
    }
    pub fn set_literal(&mut self, x: Var, v: i32) -> IrResult<()> {
        self.b.def_int_var(x, v)
    }
    pub fn read(&mut self, x: Var) -> IrResult<Word<'p, 'r>> {
        let id = self.b.use_int_var(x)?.id();
        Ok(self.local(id))
    }
    pub fn int_add(&mut self, x: Word<'p, 'r>, y: Word<'p, 'r>) -> IrResult<Word<'p, 'r>> {
        let sum = self.b.ins()?.int_add(x.0, y.0, "sum")?;
        Ok(self.local(sum))
    }
    pub fn increment(&mut self, x: Word<'p, 'r>) -> IrResult<Word<'p, 'r>> {
        let next = self.b.ins()?.int_add(x.0, 1i32, "next")?;
        Ok(self.local(next))
    }
    pub fn retain(&mut self, v: Word<'p, 'r>) -> IrResult<Definition> {
        history::retain(&mut self.b, self.at, v.0)
    }
    pub fn resolve_ssa(&mut self, d: Definition) -> IrResult<Resolution<'p, 'r>> {
        let (id, redirected) = history::resolve(&mut self.b, self.at, d)?;
        Ok(Resolution {
            value: self.local(id),
            redirected,
        })
    }
    pub fn br(mut self, target: Label) -> IrResult<()> {
        self.b.br(target)
    }
    pub fn branch_if_eq(mut self, x: Word<'p, 'r>, n: i32, yes: Label, no: Label) -> IrResult<()> {
        let cmp = self
            .b
            .ins()?
            .int_cmp::<i32, _, _, _>(IntPredicate::Eq, x.0, n, "test")?;
        self.b.cond_br(cmp, yes, no)
    }
    pub fn loop_until(
        mut self,
        x: Word<'p, 'r>,
        limit: Word<'p, 'r>,
        body: Label,
        exit: Label,
    ) -> IrResult<()> {
        let cmp = self
            .b
            .ins()?
            .int_cmp::<i32, _, _, _>(IntPredicate::Ult, x.0, limit.0, "more")?;
        self.b.cond_br(cmp, body, exit)
    }
    pub fn ret(mut self, v: Word<'p, 'r>) -> IrResult<()> {
        self.b.ret(v.0)
    }
}

// Equal IDs can be compared after admission. The history adapter never
// converts a retired exact ID to a different ordinary LLVM object.
fn check_original(b: &mut Builder<'_, '_>, old: Id, new: Id) -> IrResult<bool> {
    match b.ins()?.resolve(old) {
        Ok(v) => {
            assert_eq!(v.id(), new);
            Ok(false)
        }
        Err(IrError::ErasedValueId) => {
            assert_ne!(old, new);
            Ok(true)
        }
        Err(e) => Err(e),
    }
}
