#![forbid(unsafe_code)]
//! Isolated type and diagnostic probe. The entry position is fixed. There are no edits.
//! The selected policy either models plain integer folding or always emits an add.
use generativity::Id;
pub use generativity::{Guard, make_guard};
use std::collections::TryReserveError;
use std::marker::PhantomData;

mod private {
    pub trait Scope {}
    pub trait Input {}
    pub trait Folder {}
    pub trait Width {}
}
type Invariant<T> = PhantomData<fn(T) -> T>;
pub trait Width: private::Width + Copy {
    fn encode(self) -> i64;
    fn sum(a: i64, b: i64) -> i64;
}
impl private::Width for i32 {}
impl private::Width for i64 {}
impl Width for i32 {
    fn encode(self) -> i64 {
        i64::from(self)
    }
    fn sum(a: i64, b: i64) -> i64 {
        i64::from((a as i32).wrapping_add(b as i32))
    }
}
impl Width for i64 {
    fn encode(self) -> i64 {
        self
    }
    fn sum(a: i64, b: i64) -> i64 {
        a.wrapping_add(b)
    }
}

/// Valid at every ordinary append point of this particular draft function.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum AllBlocks {}
/// Materialized integer literal. Valid in every block of this draft.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Constant {}
/// Valid for this writer loan. Keep an ID before releasing the writer.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ThisWriter<'p>(Invariant<&'p ()>);
impl private::Scope for AllBlocks {}
impl private::Scope for Constant {}
impl private::Scope for ThisWriter<'_> {}
/// What is known about the uses of a typed integer.
pub trait Scope: private::Scope + Copy {
    #[doc(hidden)]
    type IfConstant<'point, A: AvailableAt<'point>, B: AvailableAt<'point>>: AvailableAt<'point>;
}
impl Scope for Constant {
    type IfConstant<'point, A: AvailableAt<'point>, B: AvailableAt<'point>> = A;
}
impl Scope for AllBlocks {
    type IfConstant<'point, A: AvailableAt<'point>, B: AvailableAt<'point>> = B;
}
impl Scope for ThisWriter<'_> {
    type IfConstant<'point, A: AvailableAt<'point>, B: AvailableAt<'point>> = B;
}

/// Persistent integer identity. Call writer.available(id) to check use at a new position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntId<'f, W> {
    _owner: Id<'f>,
    slot: usize,
    width: Invariant<W>,
}
/// An exact-width integer with a proven range of use. Keep this type to preserve the proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Int<'f, W, S> {
    id: IntId<'f, W>,
    scope: Invariant<S>,
}
impl<'f, W, S> Int<'f, W, S> {
    /// Keep the ID and deliberately give up the availability proof.
    pub fn id(self) -> IntId<'f, W> {
        self.id
    }
}
impl<W, S> private::Input for Int<'_, W, S> {}
impl<W> private::Input for IntId<'_, W> {}
/// Identity without a proof of availability.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum IdentityOnly {}
impl private::Scope for IdentityOnly {}
impl Scope for IdentityOnly {
    type IfConstant<'point, A: AvailableAt<'point>, B: AvailableAt<'point>> = B;
}
#[diagnostic::on_unimplemented(
    message = "expected an IR integer operand, found `{Self}`",
    label = "expected a typed IR integer"
)]
pub trait IntegerValue<'f>: private::Input + Copy {
    type Width: Width;
    type Evidence: Scope;
    #[doc(hidden)]
    fn identity(self) -> IntId<'f, Self::Width>;
}
#[diagnostic::do_not_recommend]
impl<'f, W: Width, S: Scope> IntegerValue<'f> for Int<'f, W, S> {
    type Width = W;
    type Evidence = S;
    fn identity(self) -> IntId<'f, W> {
        self.id
    }
}
#[diagnostic::do_not_recommend]
impl<'f, W: Width> IntegerValue<'f> for IntId<'f, W> {
    type Width = W;
    type Evidence = IdentityOnly;
    fn identity(self) -> IntId<'f, W> {
        self
    }
}
#[diagnostic::on_unimplemented(
    message = "this writer needs proof that it can use this integer",
    label = "availability is unknown here",
    note = "For a saved ID, call `writer.available(id)?` to check this use."
)]
/// A value with this evidence can be used at the current position.
pub trait AvailableAt<'p>: Scope {}
#[diagnostic::do_not_recommend]
impl<'p> AvailableAt<'p> for AllBlocks {}
#[diagnostic::do_not_recommend]
impl<'p> AvailableAt<'p> for Constant {}
#[diagnostic::do_not_recommend]
impl<'p> AvailableAt<'p> for ThisWriter<'p> {}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Node {
    Entry,
    Arg,
    Block,
    Literal(i64),
    Add {
        block: usize,
        left: usize,
        right: usize,
    },
}
#[derive(Debug)]
pub enum Error {
    Storage(TryReserveError),
    UnknownId,
    NoAvailability {
        defined_in: usize,
        requested_in: usize,
    },
}
impl From<TryReserveError> for Error {
    fn from(e: TryReserveError) -> Self {
        Self::Storage(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;
pub struct Draft<'f> {
    owner: Id<'f>,
    nodes: Vec<Node>,
    entry: usize,
    arg: IntId<'f, i64>,
    checks: usize,
}
pub struct Entry<'f> {
    _owner: Id<'f>,
    site: usize,
}
pub struct Block<'f> {
    _owner: Id<'f>,
    site: usize,
}
pub enum Fold {}
pub enum NoFolder {}
impl private::Folder for Fold {}
impl private::Folder for NoFolder {}
pub trait Folder: private::Folder {
    #[doc(hidden)]
    type FromConstants<'point, S: AvailableAt<'point>>: AvailableAt<'point>;
    #[doc(hidden)]
    const EVALUATE: bool;
}
impl Folder for Fold {
    type FromConstants<'point, S: AvailableAt<'point>> = Constant;
    const EVALUATE: bool = true;
}
impl Folder for NoFolder {
    type FromConstants<'point, S: AvailableAt<'point>> = S;
    const EVALUATE: bool = false;
}

pub struct Writer<'p, 'f, S, F = Fold> {
    draft: &'p mut Draft<'f>,
    site: usize,
    proof: Invariant<(&'p (), S, F)>,
}

impl<'f> Draft<'f> {
    pub fn new(key: Guard<'f>) -> Result<(Self, Entry<'f>)> {
        let owner = key.into();
        let mut nodes = Vec::new();
        nodes.try_reserve(2)?;
        let entry = nodes.len();
        nodes.push(Node::Entry);
        let arg = IntId {
            _owner: owner,
            slot: nodes.len(),
            width: PhantomData,
        };
        nodes.push(Node::Arg);
        Ok((
            Draft {
                owner,
                nodes,
                entry,
                arg,
                checks: 0,
            },
            Entry {
                _owner: owner,
                site: entry,
            },
        ))
    }
    fn push(&mut self, node: Node) -> Result<usize> {
        self.nodes.try_reserve(1)?;
        let slot = self.nodes.len();
        self.nodes.push(node);
        Ok(slot)
    }
    fn record<W>(&mut self, node: Node) -> Result<IntId<'f, W>> {
        let id = IntId {
            _owner: self.owner,
            slot: self.push(node)?,
            width: PhantomData,
        };
        Ok(id)
    }
    pub fn block(&mut self) -> Result<Block<'f>> {
        Ok(Block {
            _owner: self.owner,
            site: self.push(Node::Block)?,
        })
    }
    /// Use the argument directly in any append writer for this draft.
    pub fn arg(&self) -> Int<'f, i64, AllBlocks> {
        Int {
            id: self.arg,
            scope: PhantomData,
        }
    }
    /// Make a typed literal that remains available when the writer changes.
    pub fn constant<W: Width>(&mut self, n: W) -> Result<Int<'f, W, Constant>> {
        Ok(Int {
            id: self.record(Node::Literal(n.encode()))?,
            scope: PhantomData,
        })
    }
    pub fn checks(&self) -> usize {
        self.checks
    }
    pub fn trace(&self) -> &[Node] {
        &self.nodes
    }
    fn node<W>(&self, id: IntId<'f, W>) -> Result<Node> {
        self.nodes.get(id.slot).copied().ok_or(Error::UnknownId)
    }
    fn add<W: Width, F: Folder>(
        &mut self,
        site: usize,
        l: IntId<'f, W>,
        r: IntId<'f, W>,
    ) -> Result<IntId<'f, W>> {
        // Classification for folding is separate from availability. This simulates only
        // scalar constant folding and x + 0, not LLVM interning or arbitrary substitution.
        if F::EVALUATE {
            match (self.node(l)?, self.node(r)?) {
                (Node::Literal(a), Node::Literal(b)) => {
                    return self.record(Node::Literal(W::sum(a, b)));
                }
                (_, Node::Literal(0)) => return Ok(l),
                _ => {}
            }
        }
        self.record(Node::Add {
            block: site,
            left: l.slot,
            right: r.slot,
        })
    }
}
impl<'f> Entry<'f> {
    pub fn writer<'p>(&'p mut self, d: &'p mut Draft<'f>) -> Writer<'p, 'f, AllBlocks> {
        Writer {
            draft: d,
            site: self.site,
            proof: PhantomData,
        }
    }
}
impl<'f> Block<'f> {
    pub fn writer<'p>(&'p mut self, d: &'p mut Draft<'f>) -> Writer<'p, 'f, ThisWriter<'p>> {
        Writer {
            draft: d,
            site: self.site,
            proof: PhantomData,
        }
    }
}
impl<'p, 'f, S> Writer<'p, 'f, S> {
    pub fn without_folding(self) -> Writer<'p, 'f, S, NoFolder> {
        Writer {
            draft: self.draft,
            site: self.site,
            proof: PhantomData,
        }
    }
}
type AddScope<'p, A, B, S, F> = <A as Scope>::IfConstant<
    'p,
    <B as Scope>::IfConstant<'p, <F as Folder>::FromConstants<'p, S>, S>,
    S,
>;
/// Two known integer constants yield a constant only with guaranteed folding.
/// Otherwise an emitted instruction is possible, so the writer determines the scope.
pub type Sum<'p, 'f, A, B, S, F> = Int<
    'f,
    <A as IntegerValue<'f>>::Width,
    AddScope<'p, <A as IntegerValue<'f>>::Evidence, <B as IntegerValue<'f>>::Evidence, S, F>,
>;
impl<'p, 'f, S: AvailableAt<'p>, F: Folder> Writer<'p, 'f, S, F> {
    /// Add integers of one width. An ordinary result inherits the insertion site's guarantee.
    /// With Fold, two known constants produce a constant in every block.
    pub fn int_add<A: IntegerValue<'f>, B: IntegerValue<'f, Width = A::Width>>(
        &mut self,
        left: A,
        right: B,
    ) -> Result<Sum<'p, 'f, A, B, S, F>>
    where
        A::Evidence: AvailableAt<'p>,
        B::Evidence: AvailableAt<'p>,
    {
        let id = self
            .draft
            .add::<A::Width, F>(self.site, left.identity(), right.identity())?;
        Ok(Int {
            id,
            scope: PhantomData,
        })
    }
    /// Re-establish a saved identity at this writer. No implicit check inside int_add.
    pub fn available<W: Width>(&mut self, id: IntId<'f, W>) -> Result<Int<'f, W, S>> {
        self.draft.checks = self.draft.checks.saturating_add(1);
        match self.draft.node(id)? {
            Node::Literal(_) | Node::Arg => {}
            Node::Add { block, .. } if block == self.site || block == self.draft.entry => {}
            Node::Add { block, .. } => {
                return Err(Error::NoAvailability {
                    defined_in: block,
                    requested_in: self.site,
                });
            }
            Node::Entry | Node::Block => return Err(Error::UnknownId),
        }
        Ok(Int {
            id,
            scope: PhantomData,
        })
    }
    /// Ask explicitly whether an outcome is reusable in every block.
    pub fn for_all_blocks<W: Width>(
        &self,
        id: IntId<'f, W>,
    ) -> Result<Option<Int<'f, W, AllBlocks>>> {
        let ok = match self.draft.node(id)? {
            Node::Arg | Node::Literal(_) => true,
            Node::Add { block, .. } => block == self.draft.entry,
            Node::Entry | Node::Block => return Err(Error::UnknownId),
        };
        Ok(ok.then_some(Int {
            id,
            scope: PhantomData,
        }))
    }
}
impl<'f, F: Folder> Writer<'_, 'f, AllBlocks, F> {
    pub fn with_position<R>(
        &mut self,
        op: impl for<'q> FnOnce(&mut Writer<'q, 'f, AllBlocks, F>) -> R,
    ) -> R {
        op(&mut Writer {
            draft: self.draft,
            site: self.site,
            proof: PhantomData,
        })
    }
}
impl<'f, F: Folder> Writer<'_, 'f, ThisWriter<'_>, F> {
    pub fn with_position<R>(
        &mut self,
        op: impl for<'q> FnOnce(&mut Writer<'q, 'f, ThisWriter<'q>, F>) -> R,
    ) -> R {
        op(&mut Writer {
            draft: self.draft,
            site: self.site,
            proof: PhantomData,
        })
    }
}
