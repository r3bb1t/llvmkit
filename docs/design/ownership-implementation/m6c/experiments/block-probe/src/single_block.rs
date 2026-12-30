//! A single block initially owns both the label and the right to emit a terminator.
use super::sealed::Target;
use super::*;

#[derive(Debug)]
pub enum Unterminated {}
#[derive(Debug)]
pub enum Terminated {}

/// The extra i1 argument is the only modeled condition.
#[derive(Copy, Clone, Debug)]
pub struct Condition<'f>(Id<'f>);
impl<'f> Function<'f> {
    pub fn condition(&self) -> Condition<'f> {
        Condition(self.owner)
    }
}

/// The body state is inferred. A block stays a destination after its terminator.
#[derive(Debug)]
#[must_use]
pub struct BasicBlock<'f, P = (), State = Unterminated> {
    pub(super) label: BlockLabel<'f, P>,
    pub(super) state: Exact<State>,
}
impl<'f, P: Parameters, S> BasicBlock<'f, P, S> {
    pub fn id(&self) -> BlockId<'f> {
        self.label.id()
    }
    pub fn incoming<A: PhiValues<'f, P>>(&self, values: A) -> Incoming<'_, 'f> {
        self.label.incoming(values)
    }
}
impl<'f, S> BasicBlock<'f, (), S> {
    /// Retain the body state when introducing a late input.
    pub fn add_phi<W: Integer>(self, f: &mut Function<'f>) -> Result<BasicBlock<'f, (W,), S>> {
        Ok(BasicBlock {
            label: self.label.add_phi::<W>(f)?,
            state: PhantomData,
        })
    }
}
impl<'f, W: Integer, S> BasicBlock<'f, (W,), S> {
    pub fn add_incoming<A: PhiValues<'f, (W,)>>(
        &self,
        f: &mut Function<'f>,
        source: BlockId<'f>,
        args: A,
    ) -> Result<()> {
        self.label.add_incoming(f, source, args)
    }
}
impl<'f, S> Target<'f> for &BasicBlock<'f, (), S> {
    fn attach(self) -> Edge {
        (&self.label).attach()
    }
}
impl<'f, S> Destination<'f> for &BasicBlock<'f, (), S> {}

/// A relative branch operand. It has no stored identity, so it cannot name a
/// different block or extend a sealed predecessor list.
#[derive(Clone, Copy, Debug)]
pub struct ThisBlock;
impl ThisBlock {
    pub fn incoming<A>(self, values: A) -> ThisBlockWith<A> {
        ThisBlockWith(values)
    }
}
#[derive(Debug)]
pub struct ThisBlockWith<A>(A);

mod private {
    use super::*;
    pub trait Resolve<'f, P> {
        fn resolve(self, source: BlockId<'f>) -> Edge;
    }
    impl<'f, P, D: Destination<'f>> Resolve<'f, P> for D {
        fn resolve(self, _: BlockId<'f>) -> Edge {
            self.attach()
        }
    }
    impl<'f> Resolve<'f, ()> for ThisBlock {
        fn resolve(self, source: BlockId<'f>) -> Edge {
            Edge {
                target: source.slot,
                arguments: Arguments::Empty,
            }
        }
    }
    impl<'f, P: Parameters, A: PhiValues<'f, P>> Resolve<'f, P> for ThisBlockWith<A> {
        fn resolve(self, source: BlockId<'f>) -> Edge {
            Edge {
                target: source.slot,
                arguments: self.0.lower(),
            }
        }
    }
}

#[diagnostic::on_unimplemented(
    message = "expected an open destination or ThisBlock with the source block's PHI values"
)]
pub trait BranchTarget<'f, P>: private::Resolve<'f, P> {}
#[diagnostic::do_not_recommend]
impl<'f, P, D: private::Resolve<'f, P>> BranchTarget<'f, P> for D {}

fn set_conditional<'f>(
    f: &mut Function<'f>,
    source: BlockId<'f>,
    condition: Condition<'f>,
    yes: Edge,
    no: Edge,
) -> Result<()> {
    let _arg = condition.0;
    if yes.target == no.target && yes.arguments != no.arguments {
        return Err(Error::ConflictingPhi);
    }
    f.block_mut(source)?.terminator = Some(Terminator::CondBr([yes, no]));
    Ok(())
}

impl<'f> BlockBuilder<'f> {
    /// A split body or sealed block cannot use a relative target.
    pub fn cond_br<Y: Destination<'f>, N: Destination<'f>>(
        self,
        f: &mut Function<'f>,
        condition: Condition<'f>,
        yes: Y,
        no: N,
    ) -> std::result::Result<(), Rejected<Self>> {
        set_conditional(f, self.id, condition, yes.attach(), no.attach()).map_err(|reason| {
            Rejected {
                reason,
                original: self,
            }
        })
    }
}

impl<'f, P: Parameters> BasicBlock<'f, P> {
    /// Separate the label and the authority to finish this block. No public rejoin.
    pub fn split(self) -> (BlockLabel<'f, P>, BlockBuilder<'f>) {
        let id = self.id();
        (self.label, BlockBuilder { id })
    }
    /// Close incoming edges first. The body remains writable, but cannot target itself.
    pub fn seal(
        self,
        f: &mut Function<'f>,
    ) -> std::result::Result<BlockBuilder<'f>, Rejected<Self>> {
        if let Err(reason) = self.label.check_and_seal(f) {
            return Err(Rejected {
                reason,
                original: self,
            });
        }
        Ok(BlockBuilder { id: self.id() })
    }
    /// Finish the body and keep the destination open to later predecessors.
    pub fn ret(self, f: &mut Function<'f>, value: i64) -> Result<BasicBlock<'f, P, Terminated>> {
        let (label, body) = self.split();
        body.ret(f, value)?;
        Ok(BasicBlock {
            label,
            state: PhantomData,
        })
    }
    pub fn br<D: BranchTarget<'f, P>>(
        self,
        f: &mut Function<'f>,
        dest: D,
    ) -> Result<BasicBlock<'f, P, Terminated>> {
        let (label, body) = self.split();
        body.set_branch(f, dest.resolve(label.id()))?;
        Ok(BasicBlock {
            label,
            state: PhantomData,
        })
    }
    /// Use ThisBlock for a self-branch or pass another block by reference.
    pub fn cond_br<Y: BranchTarget<'f, P>, N: BranchTarget<'f, P>>(
        self,
        f: &mut Function<'f>,
        condition: Condition<'f>,
        yes: Y,
        no: N,
    ) -> std::result::Result<BasicBlock<'f, P, Terminated>, Rejected<Self>> {
        let id = self.id();
        if let Err(reason) = set_conditional(f, id, condition, yes.resolve(id), no.resolve(id)) {
            return Err(Rejected {
                reason,
                original: self,
            });
        }
        Ok(BasicBlock {
            label: self.label,
            state: PhantomData,
        })
    }
    /// Keep a typed switch independently of the block's remaining predecessor authority.
    pub fn switch<W: Integer, D: BranchTarget<'f, P>>(
        self,
        f: &mut Function<'f>,
        selector: IntValue<'f, W>,
        default: D,
    ) -> Result<(BasicBlock<'f, P, Terminated>, SwitchInst<'f, W>)> {
        let (label, body) = self.split();
        let switch = body.set_switch(f, selector, default.resolve(label.id()))?;
        Ok((
            BasicBlock {
                label,
                state: PhantomData,
            },
            switch,
        ))
    }
}
impl<'f, P: Parameters> BasicBlock<'f, P, Terminated> {
    /// The block is now complete. Retain the ID for queries.
    pub fn seal(self, f: &mut Function<'f>) -> std::result::Result<BlockId<'f>, Rejected<Self>> {
        if let Err(reason) = self.label.check_and_seal(f) {
            return Err(Rejected {
                reason,
                original: self,
            });
        }
        Ok(self.id())
    }
}
