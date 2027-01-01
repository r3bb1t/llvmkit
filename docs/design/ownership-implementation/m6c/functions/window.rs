//! This file is a child module of ir_builder.rs only in a disposable copy.
#![forbid(unsafe_code)]
use crate::{
    BasicBlockLabel, BlockId, ConstantFolder, DynBrand as B, IntValueId, IrBuilder, IrError,
    IrResult, LayoutToken, PositionedAtEnd, TypedFunctionId,
};
use core::marker::PhantomData;

type Stamp<'s> = PhantomData<fn(&'s ()) -> &'s ()>;
type Sig = TypedFunctionId<i32, (i32,), B>;
type Source = (Sig, BlockId<i32, B>);

pub struct Publisher<'p, 'm, 'r> {
    key: &'p mut LayoutToken<'m, B>,
    root: Stamp<'r>,
}

pub struct Point<'m, 'r, 'd> {
    label: BasicBlockLabel<'m, i32, B>,
    function: Sig,
    arg: IntValueId<i32, B>,
    root: Stamp<'r>,
    origin: Stamp<'d>,
}

#[derive(Copy, Clone)]
pub struct Word<'r, 'd>(IntValueId<i32, B>, Stamp<'r>, Stamp<'d>);

pub fn pair<'m, T>(
    key: &mut LayoutToken<'m, B>,
    a: Source,
    b: Source,
    body: impl for<'r, 'x, 'y> FnOnce(
        &mut Publisher<'_, 'm, 'r>,
        Point<'m, 'r, 'x>,
        Point<'m, 'r, 'y>,
    ) -> IrResult<T>,
) -> IrResult<T> {
    if a.0 == b.0 {
        return Err(IrError::SsaForeignFunction);
    }
    let mut publisher = Publisher {
        key,
        root: PhantomData,
    };
    let x = publisher.admit(a)?;
    let y = publisher.admit(b)?;
    body(&mut publisher, x, y)
}

impl<'m, 'r> Publisher<'_, 'm, 'r> {
    fn admit<'d>(&mut self, (function, at): Source) -> IrResult<Point<'m, 'r, 'd>> {
        let f = self.key.module().resolve(function)?;
        let builder = IrBuilder::new_for::<i32>(self.key).position_at_end_dyn(at)?;
        let block = builder.positioned_block();
        if block.parent_function()?.map(|p| p.id()) != Some(f.as_function().as_dyn().id()) {
            return Err(IrError::SsaForeignBlock);
        }
        Ok(Point {
            label: block.label(),
            function,
            arg: f.params().0.id(),
            root: self.root,
            origin: PhantomData,
        })
    }
}

impl<'m, 'r, 'd> Point<'m, 'r, 'd> {
    // No layout access is available through the public lab API. The only other
    // point has a different parent. Terminators consume their own point.
    fn open<'p>(
        &'p mut self,
        p: &'p mut Publisher<'_, 'm, 'r>,
    ) -> IrBuilder<'p, 'm, B, ConstantFolder, PositionedAtEnd, i32> {
        // Same-module block: checked once by admit, unique root, closed set of appends.
        IrBuilder::new_for::<i32>(p.key).position_at_end_trusting_same_module(self.label.to_block())
    }
    pub fn argument(&self) -> Word<'r, 'd> {
        Word(self.arg, self.root, self.origin)
    }
    pub fn add(
        &mut self,
        p: &mut Publisher<'_, 'm, 'r>,
        x: Word<'r, 'd>,
        n: i32,
    ) -> IrResult<Word<'r, 'd>> {
        let id = self.open(p).int_add(x.0, n, "sum")?;
        Ok(Word(id, self.root, self.origin))
    }
    pub fn call(
        &mut self,
        p: &mut Publisher<'_, 'm, 'r>,
        other: &Point<'m, 'r, '_>,
        x: Word<'r, 'd>,
    ) -> IrResult<Word<'r, 'd>> {
        let b = self.open(p);
        let id = b.call(other.function, (x.0,), "recur")?;
        let result = b.resolve(id)?.result().id();
        Ok(Word(result, self.root, self.origin))
    }
    pub fn ret(mut self, p: &mut Publisher<'_, 'm, 'r>, x: Word<'r, 'd>) -> IrResult<()> {
        self.open(p).ret(x.0).map(|_| ())
    }
}
