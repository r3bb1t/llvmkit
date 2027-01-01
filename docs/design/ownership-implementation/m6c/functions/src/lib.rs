//! Downstream research adapter. Only i32(i32), default ABI, append-only.
#![forbid(unsafe_code)]
use llvmkit_ir::{
    ConstantFolder, DynBrand as B, IntPredicate, IntValueId, IntVariable, IrBuilder, IrError,
    IrResult, LayoutToken, Linkage, Module, PointerValue, PointerValueId, Space, SsaBlock,
    SsaBuilder, SsaState, TypedFunctionId,
};
use std::marker::PhantomData;

type Id = IntValueId<i32, B>;
type Sig = TypedFunctionId<i32, (i32,), B>;
type Address = PointerValueId<Space<0>, B>;
type Stamp<'a> = PhantomData<fn(&'a ()) -> &'a ()>;
type Writer<'a, 'm> = SsaBuilder<'a, 'm, B, ConstantFolder, i32>;
pub type Label = SsaBlock<i32, B>;
pub type Var = IntVariable<i32, B>;

/// This says nothing about whether a body has been or must be defined.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Symbol(Sig);
#[derive(Copy, Clone)]
pub struct Body {
    at: usize,
    symbol: Symbol,
}
#[derive(Copy, Clone)]
pub struct Global(Address);

pub struct Unit<S = ()> {
    module: Module<B>,
    extra: S,
}
pub struct Active(Vec<Slot>);
struct Slot {
    symbol: Symbol,
    state: SsaState<B>,
}

impl Unit {
    pub fn new() -> IrResult<Self> {
        Ok(Self {
            module: Module::dynamic("frontend")?,
            extra: (),
        })
    }
    pub fn with_ssa(self) -> Unit<Active> {
        Unit {
            module: self.module,
            extra: Active(Vec::new()),
        }
    }
}

impl<S> Unit<S> {
    pub fn declare(&mut self, name: &str) -> IrResult<Symbol> {
        Ok(Symbol(
            self.module
                .layout_token()
                .globals()
                .add_typed_function::<i32, (i32,), _>(name, Linkage::External)?,
        ))
    }
    pub fn constant(&mut self, name: &str, value: i32) -> IrResult<Global> {
        let mut key = self.module.layout_token();
        let m = key.module();
        let id = key.globals().add_global_constant(name, value)?;
        // Current backend bridge only. Keep the one address-space check private.
        let ptr = PointerValue::<Space<0>, _, _>::try_from(
            m.resolve(id)?.as_global_constant_ptr().as_erased(),
        )?;
        Ok(Global(ptr.id()))
    }
    /// Plain frontend fast path. Fresh body only, no SSA attachment or lookup.
    pub fn wrapper(&mut self, name: &str, next: Symbol, bias: i32) -> IrResult<Symbol> {
        self.module.resolve(next.0)?;
        let own = self.declare(name)?;
        let mut key = self.module.layout_token();
        let m = key.module();
        let f = m.resolve(own.0)?;
        let (x,) = f.params();
        let entry = f.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::at_end(&mut key, entry)?;
        let call = b.call(next.0, (x,), "result")?;
        let cost = b.resolve(call)?.result();
        let total = b.int_add(cost, bias, "total")?;
        b.ret(total)?;
        Ok(own)
    }
    /// Instrumentation of existing reverse lists only.
    pub fn calls_to(&self, s: Symbol) -> IrResult<usize> {
        self.module
            .resolve(s.0)?
            .as_function()
            .as_erased()
            .num_uses()
    }
    pub fn loads_of(&self, g: Global) -> IrResult<usize> {
        self.module.resolve(g.0)?.as_erased().num_uses()
    }
    pub fn literal_uses(&self, n: i32) -> IrResult<usize> {
        self.module.i32_type().const_int(n).as_erased().num_uses()
    }
    pub fn same_signature(&self, a: Symbol, b: Symbol) -> IrResult<bool> {
        Ok(self.module.resolve(a.0)?.as_function().signature()
            == self.module.resolve(b.0)?.as_function().signature())
    }
    pub fn prefix(&self) -> String {
        self.module.to_string()
    }
}

pub struct Bound<'m, 'r> {
    publish: Publisher<'m, 'r>,
    slots: &'m mut [Slot],
}
pub struct Publisher<'m, 'r> {
    key: LayoutToken<'m, B>,
    root: Stamp<'r>,
}
#[derive(Copy, Clone)]
pub struct Target<'r>(Sig, Stamp<'r>);
#[derive(Copy, Clone)]
pub struct Data<'r>(Address, Stamp<'r>);

#[doc(hidden)]
pub use generativity::make_guard;
#[macro_export]
macro_rules! bind_unit {
    ($name:ident = $owner:expr) => {
        $crate::make_guard!(root);
        let mut $name = ($owner).bind(root);
    };
}
impl Unit<Active> {
    pub fn attach(&mut self, symbol: Symbol) -> IrResult<Body> {
        let f = self.module.resolve(symbol.0)?;
        if self.extra.0.iter().any(|slot| slot.symbol == symbol) {
            return Err(IrError::SsaForeignFunction);
        }
        let state = SsaState::for_function(&self.module, f.as_function())?;
        let at = self.extra.0.len();
        self.extra.0.push(Slot { symbol, state });
        Ok(Body { at, symbol })
    }
    fn borrow<'r>(&mut self) -> Bound<'_, 'r> {
        Bound {
            publish: Publisher {
                key: self.module.layout_token(),
                root: PhantomData,
            },
            slots: &mut self.extra.0,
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
    /// Independent test harness, never a consumer completion token.
    pub fn audit(&mut self) -> IrResult<String> {
        let before = self.prefix();
        let mut key = self.module.layout_token();
        for slot in &mut self.extra.0 {
            if slot.state.block_count() == 0 {
                return Err(IrError::SsaUnfilledBlock {
                    block: "missing entry".into(),
                });
            }
            writer(&mut key, slot)?.finish()?;
        }
        self.module.verify_borrowed()?;
        assert_eq!(before, self.prefix(), "audit changed IR");
        Ok(before)
    }
}

fn writer<'p, 'm>(key: &'p mut LayoutToken<'m, B>, slot: &'p mut Slot) -> IrResult<Writer<'p, 'm>> {
    let f = key.module().resolve(slot.symbol.0)?.as_function();
    SsaBuilder::for_function(key, f, &mut slot.state)
}

fn lookup(slots: &mut [Slot], body: Body) -> IrResult<&mut Slot> {
    slots
        .get_mut(body.at)
        .filter(|s| s.symbol == body.symbol)
        .ok_or(IrError::SsaForeignFunction)
}
impl<'m, 'r> Bound<'m, 'r> {
    pub fn target(&self, symbol: Symbol) -> IrResult<Target<'r>> {
        self.publish.key.module().resolve(symbol.0)?;
        Ok(Target(symbol.0, self.publish.root))
    }
    pub fn data(&self, g: Global) -> IrResult<Data<'r>> {
        self.publish.key.module().resolve(g.0)?;
        Ok(Data(g.0, self.publish.root))
    }
    pub fn label(&mut self, body: Body, name: &str) -> IrResult<Label> {
        Ok(writer(&mut self.publish.key, lookup(self.slots, body)?)?.create_block(name)?)
    }
    pub fn variable(&mut self, body: Body, name: &str) -> IrResult<Var> {
        Ok(writer(&mut self.publish.key, lookup(self.slots, body)?)?.declare_int_var(name))
    }
    pub fn seal(&mut self, body: Body, at: Label) -> IrResult<()> {
        writer(&mut self.publish.key, lookup(self.slots, body)?)?.seal_block(at)
    }
    pub fn block(&mut self, body: Body, at: Label) -> IrResult<Block<'_, 'm, 'r>> {
        self.publish.open(lookup(self.slots, body)?, at)
    }
}

impl<'m, 'r> Publisher<'m, 'r> {
    fn open<'p>(&'p mut self, slot: &'p mut Slot, at: Label) -> IrResult<Block<'p, 'm, 'r>> {
        let arg = self.key.module().resolve(slot.symbol.0)?.params().0.id();
        let mut b = writer(&mut self.key, slot)?;
        b.switch_to_block(at)?;
        Ok(Block {
            b,
            arg,
            root: self.root,
        })
    }
}

pub struct Block<'p, 'm, 'r> {
    b: Writer<'p, 'm>,
    arg: Id,
    root: Stamp<'r>,
}
#[derive(Copy, Clone)]
pub struct Word<'p, 'r>(Id, Stamp<'p>, Stamp<'r>);
impl<'p, 'm, 'r> Block<'p, 'm, 'r> {
    fn local(&self, id: Id) -> Word<'p, 'r> {
        Word(id, PhantomData, self.root)
    }
    pub fn argument(&self) -> Word<'p, 'r> {
        self.local(self.arg)
    }
    pub fn load(&mut self, g: Data<'r>) -> IrResult<Word<'p, 'r>> {
        let id = self.b.ins()?.int_load::<i32, _, _>(g.0, "base")?;
        Ok(self.local(id))
    }
    pub fn call(&mut self, f: Target<'r>, x: Word<'p, 'r>) -> IrResult<Word<'p, 'r>> {
        let b = self.b.ins()?;
        let call = b.call(f.0, (x.0,), "recur")?;
        let id = b.resolve(call)?.result().id();
        Ok(self.local(id))
    }
    pub fn add(&mut self, x: Word<'p, 'r>, n: i32) -> IrResult<Word<'p, 'r>> {
        let id = self.b.ins()?.int_add(x.0, n, "sum")?;
        Ok(self.local(id))
    }
    pub fn set(&mut self, var: Var, x: Word<'p, 'r>) -> IrResult<()> {
        self.b.def_int_var(var, x.0)
    }
    pub fn read(&mut self, var: Var) -> IrResult<Word<'p, 'r>> {
        let x = self.b.use_int_var(var)?.id();
        Ok(self.local(x))
    }
    pub fn br(mut self, to: Label) -> IrResult<()> {
        self.b.br(to)
    }
    pub fn if_zero(mut self, yes: Label, no: Label) -> IrResult<()> {
        let cmp =
            self.b
                .ins()?
                .int_cmp::<i32, _, _, _>(IntPredicate::Eq, self.arg, 0i32, "zero")?;
        self.b.cond_br(cmp, yes, no)
    }
    pub fn ret(mut self, x: Word<'p, 'r>) -> IrResult<()> {
        self.b.ret(x.0)
    }
}
