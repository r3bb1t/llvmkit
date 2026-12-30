//! Minimal probe of ordinary helper reborrowing and scoped access before termination.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntValueId<'f, W> {
    block: BlockId<'f>,
    position: usize,
    width: Exact<W>,
}

/// This writer cannot move to another block or terminate its borrowed body.
pub struct IrBuilder<'a, 'f> {
    block: &'a BlockId<'f>,
    function: &'a mut Function<'f>,
}
impl<'a, 'f> IrBuilder<'a, 'f> {
    /// This trace has one i64 argument. The stored literal identifies its other operand.
    pub fn int_add(&mut self, _left: IntValue<'f, i64>, right: i64) -> Result<IntValueId<'f, i64>> {
        let block = self.function.block_mut(*self.block)?;
        block.adds.try_reserve(1).map_err(|_| Error::Storage)?;
        let position = block.adds.len();
        block.adds.push(right);
        Ok(IntValueId {
            block: *self.block,
            position,
            width: PhantomData,
        })
    }
}
impl<'f> Function<'f> {
    pub fn add_rhs(&self, id: IntValueId<'f, i64>) -> Option<i64> {
        self.blocks
            .get(id.block.slot)?
            .adds
            .get(id.position)
            .copied()
    }
}
impl<'f, P: Parameters> BasicBlock<'f, P> {
    pub fn builder<'a>(&'a self, function: &'a mut Function<'f>) -> IrBuilder<'a, 'f> {
        IrBuilder {
            block: &self.label.id,
            function,
        }
    }
    pub fn with_builder<R>(
        &self,
        f: &mut Function<'f>,
        run: impl for<'a> FnOnce(&mut IrBuilder<'a, 'f>) -> R,
    ) -> R {
        run(&mut self.builder(f))
    }
}
impl<'f> BlockBuilder<'f> {
    pub fn builder<'a>(&'a self, function: &'a mut Function<'f>) -> IrBuilder<'a, 'f> {
        IrBuilder {
            block: &self.id,
            function,
        }
    }
    pub fn with_builder<R>(
        &self,
        f: &mut Function<'f>,
        run: impl for<'a> FnOnce(&mut IrBuilder<'a, 'f>) -> R,
    ) -> R {
        run(&mut self.builder(f))
    }
}
