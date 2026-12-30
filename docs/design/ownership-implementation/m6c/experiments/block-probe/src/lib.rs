#![forbid(unsafe_code)]
//! An isolated, append-only switch and predecessor model. No LLVM dependency.
use generativity::Id;
pub use generativity::{Guard, make_guard};
use std::marker::PhantomData;

mod single_block;
pub use single_block::{BasicBlock, BranchTarget, Condition, Terminated, ThisBlock, Unterminated};
mod writer;
pub use writer::{IntValueId, IrBuilder};

mod sealed {
    pub trait Integer {}
    pub trait Parameters {}
    #[derive(Debug, Clone, Copy)]
    pub struct Edge {
        pub(super) target: usize,
        pub(super) arguments: super::Arguments,
    }
    pub trait Target<'f> {
        fn attach(self) -> Edge;
    }
}
use sealed::Edge;
type Exact<T> = PhantomData<fn(T) -> T>;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error {
    Storage,
    DuplicateCase,
    ConflictingPhi,
    MissingIncoming,
    NotPredecessor,
    AlreadySupplied,
    UnfinishedBlock,
    UnfinishedSwitch,
    UnsealedBlock,
    MissingRecord,
}
pub type Result<T> = std::result::Result<T, Error>;

/// A failed seal or finalization returns the original authority for repair.
#[derive(Debug)]
pub struct Rejected<T> {
    pub reason: Error,
    pub original: T,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct BlockId<'f> {
    owner: Id<'f>,
    slot: usize,
}

/// Only function arguments in this probe. Such values can be switch conditions.
#[derive(Copy, Clone, Debug)]
pub struct IntValue<'f, W> {
    _owner: Id<'f>,
    value: Value,
    argument: Exact<W>,
}

/// An exact integer case constant. A host integer may be discovered at runtime.
#[derive(Copy, Clone, Debug)]
pub struct ConstantInt<W>(W);
impl<W: Integer> ConstantInt<W> {
    pub fn new(value: W) -> Self {
        Self(value)
    }
}

pub trait Integer: sealed::Integer + Copy + Into<i64> + Eq {}
impl sealed::Integer for i32 {}
impl sealed::Integer for i64 {}
impl Integer for i32 {}
impl Integer for i64 {}

mod case {
    pub trait Key<W> {}
    impl<W: super::Integer> Key<W> for W {}
    impl<W: super::Integer> Key<W> for super::ConstantInt<W> {}
}
/// Keep the *exact* switch width. No integral promotion and no SSA operands.
#[diagnostic::on_unimplemented(
    message = "this switch case requires an integer constant of type {W}",
    label = "found `{Self}` here",
    note = "use a matching Rust integer or ConstantInt"
)]
pub trait CaseValue<W: Integer>: case::Key<W> {
    #[doc(hidden)]
    fn value(self) -> W;
}
impl<W: Integer> CaseValue<W> for W {
    fn value(self) -> W {
        self
    }
}
impl<W: Integer> CaseValue<W> for ConstantInt<W> {
    fn value(self) -> W {
        self.0
    }
}

mod representation {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Value {
        Number(i64),
        Argument32,
        Argument64,
    }
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Arguments {
        Empty,
        One(Value),
        Two(Value, Value),
    }
}
use representation::{Arguments, Value};

/// The small set of possible PHI lists in this experiment.
pub trait Parameters: sealed::Parameters {}
impl sealed::Parameters for () {}
impl Parameters for () {}
impl<W: Integer> sealed::Parameters for (W,) {}
impl<W: Integer> Parameters for (W,) {}
impl<A: Integer, B: Integer> sealed::Parameters for (A, B) {}
impl<A: Integer, B: Integer> Parameters for (A, B) {}

mod operand {
    use super::*;
    pub trait One<'f, W> {
        fn lower(self) -> Value;
    }
    impl<'f, W: Integer> One<'f, W> for W {
        fn lower(self) -> Value {
            Value::Number(self.into())
        }
    }
    impl<'f, W: Integer> One<'f, W> for IntValue<'f, W> {
        fn lower(self) -> Value {
            self.value
        }
    }
    pub trait List<'f, P> {
        fn lower(self) -> Arguments;
    }
    impl<'f> List<'f, ()> for () {
        fn lower(self) -> Arguments {
            Arguments::Empty
        }
    }
    impl<'f, W: Integer, A: One<'f, W>> List<'f, (W,)> for (A,) {
        fn lower(self) -> Arguments {
            Arguments::One(self.0.lower())
        }
    }
    impl<'f, W: Integer, V: Integer, A: One<'f, W>, B: One<'f, V>> List<'f, (W, V)> for (A, B) {
        fn lower(self) -> Arguments {
            Arguments::Two(self.0.lower(), self.1.lower())
        }
    }
}
#[diagnostic::on_unimplemented(
    message = "this block expects incoming PHI values matching `{P}`",
    label = "received `{Self}` here"
)]
pub trait PhiValues<'f, P>: operand::List<'f, P> {}
#[diagnostic::do_not_recommend]
impl<'f, P, A: operand::List<'f, P>> PhiValues<'f, P> for A {}

/// Destination for new predecessors. seal consumes it. Keep id() for inspection.
#[derive(Debug)]
#[must_use]
pub struct BlockLabel<'f, P = ()> {
    id: BlockId<'f>,
    params: Exact<P>,
}

/// Exclusive authority to append a terminator. Independent of the predecessor list.
#[derive(Debug)]
#[must_use]
pub struct BlockBuilder<'f> {
    id: BlockId<'f>,
}

/// The borrow lasts through attachment. A saved destination cannot outlive seal.
#[derive(Debug)]
pub struct Incoming<'a, 'f> {
    target: &'a BlockId<'f>,
    arguments: Arguments,
}

/// Borrow a plain block directly. For a block with PHIs, call block.incoming(values).
#[diagnostic::on_unimplemented(
    message = "expected an open destination in this function",
    note = "pass &block for a plain target or block.incoming(values) for a target with PHIs"
)]
pub trait Destination<'f>: sealed::Target<'f> {}
impl<'f> Destination<'f> for &BlockLabel<'f> {}
impl<'f> Destination<'f> for Incoming<'_, 'f> {}
impl<'f> sealed::Target<'f> for &BlockLabel<'f> {
    fn attach(self) -> Edge {
        Edge {
            target: self.id.slot,
            arguments: Arguments::Empty,
        }
    }
}
impl<'f> sealed::Target<'f> for Incoming<'_, 'f> {
    fn attach(self) -> Edge {
        Edge {
            target: self.target.slot,
            arguments: self.arguments,
        }
    }
}

#[derive(Debug)]
struct Switch {
    selector: Value,
    default: Edge,
    cases: Vec<(i64, Edge)>,
    finished: bool,
}
impl Switch {
    fn edges(&self) -> impl Iterator<Item = &Edge> {
        std::iter::once(&self.default).chain(self.cases.iter().map(|(_, e)| e))
    }
    fn edges_mut(&mut self) -> impl Iterator<Item = &mut Edge> {
        std::iter::once(&mut self.default).chain(self.cases.iter_mut().map(|(_, e)| e))
    }
    fn add(&mut self, key: i64, dest: Edge) -> Result<()> {
        if self.cases.iter().any(|(v, _)| *v == key) {
            return Err(Error::DuplicateCase);
        }
        // LLVM counts parallel edges, but one source must supply identical PHI values.
        if self
            .edges()
            .any(|e| e.target == dest.target && e.arguments != dest.arguments)
        {
            return Err(Error::ConflictingPhi);
        }
        self.cases.try_reserve(1).map_err(|_| Error::Storage)?;
        self.cases.push((key, dest));
        Ok(())
    }
}

#[derive(Debug)]
enum Terminator {
    Ret(i64),
    Br(Edge),
    CondBr([Edge; 2]),
    Switch(Switch),
}
#[derive(Default, Debug)]
struct Block {
    // The only nonterminator modeled here is add i64 %argument, <literal>.
    adds: Vec<i64>,
    sealed: bool,
    late_phi: bool,
    terminator: Option<Terminator>,
}
impl Block {
    fn edges(&self) -> impl Iterator<Item = &Edge> {
        let pair = match &self.terminator {
            Some(Terminator::CondBr(pair)) => Some(pair),
            _ => None,
        };
        let single = match &self.terminator {
            Some(Terminator::Br(e)) => Some(e),
            _ => None,
        };
        let switch = match &self.terminator {
            Some(Terminator::Switch(s)) => Some(s),
            _ => None,
        };
        single
            .into_iter()
            .chain(pair.into_iter().flatten())
            .chain(switch.into_iter().flat_map(Switch::edges))
    }
    fn edges_mut(&mut self) -> impl Iterator<Item = &mut Edge> {
        let (single, switch, pair) = match &mut self.terminator {
            Some(Terminator::Br(e)) => (Some(e), None, None),
            Some(Terminator::Switch(s)) => (None, Some(s), None),
            Some(Terminator::CondBr(pair)) => (None, None, Some(pair)),
            _ => (None, None, None),
        };
        single
            .into_iter()
            .chain(pair.into_iter().flatten())
            .chain(switch.into_iter().flat_map(Switch::edges_mut))
    }
}

/// One append-only draft. Model function signature is (i32, i64, i1) -> i64.
#[derive(Debug)]
#[must_use]
pub struct Function<'f> {
    owner: Id<'f>,
    blocks: Vec<Block>,
}

/// Completed trace. Provides only read access.
#[derive(Debug)]
pub struct Completed<'f>(Function<'f>);

impl<'f> Function<'f> {
    pub fn new(key: Guard<'f>) -> Result<(Self, BlockBuilder<'f>)> {
        let mut f = Self {
            owner: key.into(),
            blocks: Vec::new(),
        };
        let id = f.allocate(true)?;
        Ok((f, BlockBuilder { id }))
    }
    /// Optional scoped creation. Identical builders can be used via new.
    pub fn with<R>(
        run: impl for<'a> FnOnce(Function<'a>, BlockBuilder<'a>) -> Result<R>,
    ) -> Result<R> {
        make_guard!(key);
        let (f, entry) = Function::new(key)?;
        run(f, entry)
    }
    pub fn parameters(&self) -> (IntValue<'f, i32>, IntValue<'f, i64>) {
        (
            IntValue {
                _owner: self.owner,
                value: Value::Argument32,
                argument: PhantomData,
            },
            IntValue {
                _owner: self.owner,
                value: Value::Argument64,
                argument: PhantomData,
            },
        )
    }
    fn allocate(&mut self, sealed: bool) -> Result<BlockId<'f>> {
        self.blocks.try_reserve(1).map_err(|_| Error::Storage)?;
        let slot = self.blocks.len();
        self.blocks.push(Block {
            sealed,
            ..Block::default()
        });
        Ok(BlockId {
            owner: self.owner,
            slot,
        })
    }
    /// Create an open block. Split it only if its body and label must travel separately.
    pub fn append_block<P: Parameters>(&mut self) -> Result<BasicBlock<'f, P>> {
        let id = self.allocate(false)?;
        Ok(BasicBlock {
            label: BlockLabel {
                id,
                params: PhantomData,
            },
            state: PhantomData,
        })
    }
    fn block_mut(&mut self, id: BlockId<'f>) -> Result<&mut Block> {
        self.blocks.get_mut(id.slot).ok_or(Error::MissingRecord)
    }
    fn switch_mut(&mut self, id: BlockId<'f>) -> Result<&mut Switch> {
        match &mut self.block_mut(id)?.terminator {
            Some(Terminator::Switch(s)) => Ok(s),
            _ => Err(Error::MissingRecord),
        }
    }
    pub fn predecessor_count(&self, id: BlockId<'f>) -> usize {
        self.blocks
            .iter()
            .flat_map(Block::edges)
            .filter(|e| e.target == id.slot)
            .count()
    }
    pub fn case_count<W>(&self, id: SwitchId<'f, W>) -> Result<usize> {
        match self
            .blocks
            .get(id.source.slot)
            .and_then(|b| b.terminator.as_ref())
        {
            Some(Terminator::Switch(s)) => Ok(s.cases.len()),
            _ => Err(Error::MissingRecord),
        }
    }
    /// Safe Rust permits dropping or forgetting any handle. Check the ledger.
    pub fn finish(self) -> std::result::Result<Completed<'f>, Rejected<Self>> {
        let err = self.blocks.iter().find_map(|b| match &b.terminator {
            None => Some(Error::UnfinishedBlock),
            Some(Terminator::Switch(s)) if !s.finished => Some(Error::UnfinishedSwitch),
            _ if !b.sealed => Some(Error::UnsealedBlock),
            _ => None,
        });
        if let Some(reason) = err {
            return Err(Rejected {
                reason,
                original: self,
            });
        }
        Ok(Completed(self))
    }
}

impl<'f> Completed<'f> {
    pub fn graph(&self) -> &Function<'f> {
        &self.0
    }
    pub fn return_constant(&self, id: BlockId<'f>) -> Option<i64> {
        match self.0.blocks.get(id.slot)?.terminator.as_ref()? {
            Terminator::Ret(n) => Some(*n),
            _ => None,
        }
    }
    pub fn selector_bits<W>(&self, id: SwitchId<'f, W>) -> Option<u8> {
        match &self.0.blocks.get(id.source.slot)?.terminator {
            Some(Terminator::Switch(s)) => match s.selector {
                Value::Argument32 => Some(32),
                Value::Argument64 => Some(64),
                _ => None,
            },
            _ => None,
        }
    }
}

impl<'f, P: Parameters> BlockLabel<'f, P> {
    pub fn id(&self) -> BlockId<'f> {
        self.id
    }
    /// Supply the PHI values for this destination in declared order.
    pub fn incoming<A: PhiValues<'f, P>>(&self, values: A) -> Incoming<'_, 'f> {
        Incoming {
            target: &self.id,
            arguments: values.lower(),
        }
    }
    /// Stop accepting predecessors. Missing values return the still-open block.
    pub fn seal(self, f: &mut Function<'f>) -> std::result::Result<BlockId<'f>, Rejected<Self>> {
        if let Err(reason) = self.check_and_seal(f) {
            return Err(Rejected {
                reason,
                original: self,
            });
        }
        Ok(self.id)
    }
    fn check_and_seal(&self, f: &mut Function<'f>) -> Result<()> {
        let late = f.block_mut(self.id)?.late_phi;
        if late
            && f.blocks
                .iter()
                .flat_map(Block::edges)
                .any(|e| e.target == self.id.slot && e.arguments == Arguments::Empty)
        {
            return Err(Error::MissingIncoming);
        }
        f.block_mut(self.id)?.sealed = true;
        Ok(())
    }
}

impl<'f> BlockLabel<'f, ()> {
    /// Add one PHI after incoming edges already exist. The old shape is consumed.
    pub fn add_phi<W: Integer>(self, f: &mut Function<'f>) -> Result<BlockLabel<'f, (W,)>> {
        f.block_mut(self.id)?.late_phi = true;
        Ok(BlockLabel {
            id: self.id,
            params: PhantomData,
        })
    }
}

impl<'f, W: Integer> BlockLabel<'f, (W,)> {
    /// Fill an existing predecessor. Parallel edges receive the same value.
    pub fn add_incoming<A: PhiValues<'f, (W,)>>(
        &self,
        f: &mut Function<'f>,
        source: BlockId<'f>,
        args: A,
    ) -> Result<()> {
        let block = f.block_mut(source)?;
        let Some(first) = block.edges().find(|e| e.target == self.id.slot) else {
            return Err(Error::NotPredecessor);
        };
        if first.arguments != Arguments::Empty {
            return Err(Error::AlreadySupplied);
        }
        let values = args.lower();
        for edge in block.edges_mut().filter(|e| e.target == self.id.slot) {
            edge.arguments = values
        }
        Ok(())
    }
}

impl<'f> BlockBuilder<'f> {
    pub fn id(&self) -> BlockId<'f> {
        self.id
    }
    pub fn ret(self, f: &mut Function<'f>, value: i64) -> Result<()> {
        f.block_mut(self.id)?.terminator = Some(Terminator::Ret(value));
        Ok(())
    }
    fn set_branch(self, f: &mut Function<'f>, target: Edge) -> Result<()> {
        f.block_mut(self.id)?.terminator = Some(Terminator::Br(target));
        Ok(())
    }
    pub fn br<D: Destination<'f>>(self, f: &mut Function<'f>, target: D) -> Result<()> {
        self.set_branch(f, target.attach())
    }
    /// Consume the source block. Only the case list remains open.
    pub fn switch<W: Integer, D: Destination<'f>>(
        self,
        f: &mut Function<'f>,
        selector: IntValue<'f, W>,
        default: D,
    ) -> Result<SwitchInst<'f, W>> {
        self.set_switch(f, selector, default.attach())
    }
    fn set_switch<W: Integer>(
        self,
        f: &mut Function<'f>,
        selector: IntValue<'f, W>,
        default: Edge,
    ) -> Result<SwitchInst<'f, W>> {
        let selector = selector.value;
        f.block_mut(self.id)?.terminator = Some(Terminator::Switch(Switch {
            selector,
            default,
            cases: Vec::new(),
            finished: false,
        }));
        Ok(SwitchInst {
            id: SwitchId {
                source: self.id,
                width: PhantomData,
            },
        })
    }
}

/// Copyable identity. No ability to add cases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchId<'f, W> {
    source: BlockId<'f>,
    width: Exact<W>,
}

/// The unique right to extend this switch, independent of graph loans.
#[derive(Debug)]
#[must_use]
pub struct SwitchInst<'f, W> {
    id: SwitchId<'f, W>,
}

/// A short exclusive borrow of the same switch and function.
pub struct SwitchCases<'a, 'f, W> {
    switch: &'a mut SwitchInst<'f, W>,
    function: &'a mut Function<'f>,
}
impl<'f, W: Integer> SwitchInst<'f, W> {
    pub fn id(&self) -> SwitchId<'f, W> {
        self.id
    }
    /// Add a constant of exactly the selector width. A rejected case leaves the switch usable.
    pub fn add_case<K: CaseValue<W>, D: Destination<'f>>(
        &mut self,
        f: &mut Function<'f>,
        key: K,
        dest: D,
    ) -> Result<()> {
        f.switch_mut(self.id.source)?
            .add(key.value().into(), dest.attach())
    }
    pub fn cases<'a>(&'a mut self, f: &'a mut Function<'f>) -> SwitchCases<'a, 'f, W> {
        SwitchCases {
            switch: self,
            function: f,
        }
    }
    pub fn with_cases<R>(
        &mut self,
        f: &mut Function<'f>,
        run: impl for<'a> FnOnce(&mut SwitchCases<'a, 'f, W>) -> R,
    ) -> R {
        run(&mut self.cases(f))
    }
    pub fn finish(self, f: &mut Function<'f>) -> Result<SwitchId<'f, W>> {
        f.switch_mut(self.id.source)?.finished = true;
        Ok(self.id)
    }
}

impl<'f, W: Integer> SwitchCases<'_, 'f, W> {
    pub fn add_case<K: CaseValue<W>, D: Destination<'f>>(&mut self, key: K, dest: D) -> Result<()> {
        self.switch.add_case(self.function, key, dest)
    }
    pub fn id(&self) -> SwitchId<'f, W> {
        self.switch.id()
    }
}
