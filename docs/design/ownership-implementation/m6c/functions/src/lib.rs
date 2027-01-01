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
    owner: llvmkit_ir::ModuleId,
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
        declare(&mut self.module.layout_token(), name)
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
    slots: &'m mut Vec<Slot>,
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
        attach(&self.module, &mut self.extra.0, symbol)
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

fn declare(key: &mut LayoutToken<'_, B>, name: &str) -> IrResult<Symbol> {
    Ok(Symbol(key.globals().add_typed_function::<i32, (i32,), _>(
        name,
        Linkage::External,
    )?))
}
fn attach(m: &Module<B>, slots: &mut Vec<Slot>, symbol: Symbol) -> IrResult<Body> {
    let f = m.resolve(symbol.0)?;
    if slots.iter().any(|slot| slot.symbol == symbol) {
        return Err(IrError::SsaForeignFunction);
    }
    let state = SsaState::for_function(m, f.as_function())?;
    let at = slots.len();
    slots.push(Slot { symbol, state });
    Ok(Body { at, owner: m.id() })
}

fn writer<'p, 'm>(key: &'p mut LayoutToken<'m, B>, slot: &'p mut Slot) -> IrResult<Writer<'p, 'm>> {
    let f = key.module().resolve(slot.symbol.0)?.as_function();
    SsaBuilder::for_function(key, f, &mut slot.state)
}

// The only producer is attach. Entries are never reordered, removed or reused.
fn select<const N: usize>(
    slots: &mut [Slot],
    owner: llvmkit_ir::ModuleId,
    bodies: [Body; N],
) -> IrResult<[&mut Slot; N]> {
    if bodies.iter().any(|b| b.owner != owner) {
        return Err(IrError::SsaForeignFunction);
    }
    slots
        .get_disjoint_mut(bodies.map(|b| b.at))
        .map_err(|_| IrError::SsaForeignFunction)
}
impl<'m, 'r> Bound<'m, 'r> {
    pub fn attach(&mut self, target: Target<'r>) -> IrResult<Body> {
        attach(self.publish.key.module(), self.slots, Symbol(target.0))
    }
    pub fn target(&self, symbol: Symbol) -> IrResult<Target<'r>> {
        self.publish.key.module().resolve(symbol.0)?;
        Ok(Target(symbol.0, self.publish.root))
    }
    pub fn data(&self, g: Global) -> IrResult<Data<'r>> {
        self.publish.key.module().resolve(g.0)?;
        Ok(Data(g.0, self.publish.root))
    }
    pub fn label(&mut self, body: Body, name: &str) -> IrResult<Label> {
        let [slot] = select(self.slots, self.publish.key.module().id(), [body])?;
        Ok(writer(&mut self.publish.key, slot)?.create_block(name)?)
    }
    pub fn variable(&mut self, body: Body, name: &str) -> IrResult<Var> {
        let [slot] = select(self.slots, self.publish.key.module().id(), [body])?;
        Ok(writer(&mut self.publish.key, slot)?.declare_int_var(name))
    }
    pub fn seal(&mut self, body: Body, at: Label) -> IrResult<()> {
        let [slot] = select(self.slots, self.publish.key.module().id(), [body])?;
        writer(&mut self.publish.key, slot)?.seal_block(at)
    }
    pub fn block(&mut self, body: Body, at: Label) -> IrResult<Block<'_, 'm, 'r>> {
        let root = self.publish.root;
        let [slot] = select(self.slots, self.publish.key.module().id(), [body])?;
        let (b, arg) = self.publish.open(slot, at)?;
        Ok(Emit {
            b,
            arg,
            root,
            origin: PhantomData,
            _authority: End(()),
        })
    }
}

// Short publications, long local authority. No mutable state escapes its slot.
pub struct Local<'s, 'r>(&'s mut Slot, Stamp<'r>);
pub struct Point<'s, 'r, 'd> {
    local: Local<'s, 'r>,
    at: Label,
    origin: Stamp<'d>,
}

impl<'m, 'r> Bound<'m, 'r> {
    pub fn split<const N: usize>(
        &mut self,
        bodies: [Body; N],
    ) -> IrResult<(&mut Publisher<'m, 'r>, [Local<'_, 'r>; N])> {
        let slots = select(self.slots, self.publish.key.module().id(), bodies)?;
        let stamp = self.publish.root;
        Ok((&mut self.publish, slots.map(|slot| Local(slot, stamp))))
    }
}

impl<'s, 'r> Local<'s, 'r> {
    // Selecting a candidate grants no operand. First emission must open it.
    pub fn at<T>(
        self,
        at: Label,
        f: impl for<'d> FnOnce(Point<'s, 'r, 'd>) -> IrResult<T>,
    ) -> IrResult<T> {
        f(Point {
            local: self,
            at,
            origin: PhantomData,
        })
    }
}

impl<'r, 'd> Point<'_, 'r, 'd> {
    pub fn emit<'p, 'm>(
        &'p mut self,
        publisher: &'p mut Publisher<'m, 'r>,
    ) -> IrResult<Emit<'p, 'm, 'r, 'd>> {
        let (b, arg) = publisher.open(self.local.0, self.at)?;
        Ok(Emit {
            b,
            arg,
            root: self.local.1,
            origin: self.origin,
            _authority: Loan(()),
        })
    }
    pub fn ret(mut self, publisher: &mut Publisher<'_, 'r>, x: Word<'d, 'r>) -> IrResult<()> {
        self.emit(publisher)?.b.ret(x.0)
    }
}

impl<'m, 'r> Publisher<'m, 'r> {
    pub fn declare(&mut self, name: &str) -> IrResult<Target<'r>> {
        Ok(Target(declare(&mut self.key, name)?.0, self.root))
    }
    fn open<'p>(&'p mut self, slot: &'p mut Slot, at: Label) -> IrResult<(Writer<'p, 'm>, Id)> {
        let arg = self.key.module().resolve(slot.symbol.0)?.params().0.id();
        let mut b = writer(&mut self.key, slot)?;
        b.switch_to_block(at)?;
        Ok((b, arg))
    }
}
pub struct Loan(());
pub struct End(());
pub type Block<'p, 'm, 'r> = Emit<'p, 'm, 'r, 'p, End>;
pub struct Emit<'p, 'm, 'r, 'd, Mode = Loan> {
    _authority: Mode,
    b: Writer<'p, 'm>,
    arg: Id,
    root: Stamp<'r>,
    origin: Stamp<'d>,
}
#[derive(Copy, Clone)]
pub struct Word<'d, 'r>(Id, Stamp<'d>, Stamp<'r>);
impl<'p, 'm, 'r, 'd, M> Emit<'p, 'm, 'r, 'd, M> {
    fn local(&self, id: Id) -> Word<'d, 'r> {
        Word(id, self.origin, self.root)
    }
    pub fn argument(&self) -> Word<'d, 'r> {
        self.local(self.arg)
    }
    pub fn load(&mut self, g: Data<'r>) -> IrResult<Word<'d, 'r>> {
        let id = self.b.ins()?.int_load::<i32, _, _>(g.0, "base")?;
        Ok(self.local(id))
    }
    pub fn call(&mut self, f: Target<'r>, x: Word<'d, 'r>) -> IrResult<Word<'d, 'r>> {
        let b = self.b.ins()?;
        let call = b.call(f.0, (x.0,), "recur")?;
        let id = b.resolve(call)?.result().id();
        Ok(self.local(id))
    }
    pub fn add(&mut self, x: Word<'d, 'r>, n: i32) -> IrResult<Word<'d, 'r>> {
        let id = self.b.ins()?.int_add(x.0, n, "sum")?;
        Ok(self.local(id))
    }
    pub fn plus(&mut self, x: Word<'d, 'r>, y: Word<'d, 'r>) -> IrResult<Word<'d, 'r>> {
        let id = self.b.ins()?.int_add(x.0, y.0, "total")?;
        Ok(self.local(id))
    }
    pub fn set(&mut self, var: Var, x: Word<'d, 'r>) -> IrResult<()> {
        self.b.def_int_var(var, x.0)
    }
    pub fn read(&mut self, var: Var) -> IrResult<Word<'d, 'r>> {
        let x = self.b.use_int_var(var)?.id();
        Ok(self.local(x))
    }
}
impl<'p, 'm, 'r> Block<'p, 'm, 'r> {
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

impl Unit<Active> {
    /// Instrumentation: initialized rows, reserved rows and stride. Excludes nested heaps.
    pub fn rows(&self) -> (usize, usize, usize) {
        (
            self.extra.0.len(),
            self.extra.0.capacity(),
            size_of::<Slot>(),
        )
    }
}
