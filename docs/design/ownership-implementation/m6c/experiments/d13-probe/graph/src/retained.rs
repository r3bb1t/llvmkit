use super::*;
mod private {
    pub trait Sealed {}
    pub trait Accepted<'f, P, D> {}
}
use private::Sealed;
mod storage;
pub use storage::BoundBlock;
use storage::Key;
struct Place<T> {
    slot: usize,
    at: usize,
    ty: Exact<T>,
}
pub struct Saved<'f, T> {
    owner: Id<'f>,
    place: Place<T>,
}
pub struct Slot<'w, 'f, T: 'static> {
    owner: Id<'f>,
    field: &'w mut Place<T>,
    point: Exact<Active<'w>>,
}
impl<'w, 'f, T> Slot<'w, 'f, T> {
    pub fn get(&self) -> Value<'f, T, Active<'w>> {
        Value {
            id: ValueId {
                slot: self.field.slot,
                at: self.field.at,
                owner: self.owner,
                ty: self.field.ty,
            },
            path: self.point,
        }
    }
    pub fn set<P, D>(&mut self, value: Value<'f, T, P>)
    where
        P: Reaches<Active<'w>, D>,
    {
        *self.field = Place {
            slot: value.id.slot,
            at: value.id.at,
            ty: value.id.ty,
        };
    }
}
pub trait Capture<'f, P, D>: Sealed + private::Accepted<'f, P, D> {
    type Saved: Fields<'f>;
    fn capture(self, key: Key) -> Self::Saved;
}
pub trait Shape<'f>: Sealed {
    type View<'w>;
    type Values<'w>;
}
pub trait Fields<'f>: Shape<'f> {
    fn into_values<'w>(self, key: Key) -> Self::Values<'w>;
    fn project<'w>(&'w mut self, key: Key) -> Self::View<'w>;
}
impl<'f, T, P> Sealed for Value<'f, T, P> {}
impl<'f, T> Sealed for Saved<'f, T> {}
impl<'f, T: 'static, P, Q, D> private::Accepted<'f, P, D> for Value<'f, T, Q> where Q: Reaches<P, D> {}
impl<'f, T: 'static, P, Q, D> Capture<'f, P, D> for Value<'f, T, Q>
where
    Q: Reaches<P, D>,
{
    type Saved = Saved<'f, T>;
    fn capture(self, _: Key) -> Self::Saved {
        Saved {
            owner: self.id.owner,
            place: Place {
                slot: self.id.slot,
                at: self.id.at,
                ty: self.id.ty,
            },
        }
    }
}
impl<'f, T: 'static> Shape<'f> for Saved<'f, T> {
    type View<'w> = Slot<'w, 'f, T>;
    type Values<'w> = Value<'f, T, Active<'w>>;
}
impl<'f, T: 'static> Fields<'f> for Saved<'f, T> {
    fn into_values<'w>(self, _: Key) -> Self::Values<'w> {
        Value {
            id: ValueId {
                slot: self.place.slot,
                at: self.place.at,
                owner: self.owner,
                ty: self.place.ty,
            },
            path: PhantomData,
        }
    }
    fn project<'w>(&'w mut self, _: Key) -> Self::View<'w> {
        Slot {
            field: &mut self.place,
            owner: self.owner,
            point: PhantomData,
        }
    }
}
impl<A: Sealed, B: Sealed> Sealed for (A, B) {}
impl<'f, P, A, B, D, E> private::Accepted<'f, P, (D, E)> for (A, B)
where
    A: Capture<'f, P, D>,
    B: Capture<'f, P, E>,
{
}
impl<'f, P, A, B, D, E> Capture<'f, P, (D, E)> for (A, B)
where
    A: Capture<'f, P, D>,
    B: Capture<'f, P, E>,
{
    type Saved = (A::Saved, B::Saved);
    fn capture(self, key: Key) -> Self::Saved {
        (self.0.capture(key), self.1.capture(key))
    }
}
impl<'f, A: Fields<'f>, B: Fields<'f>> Shape<'f> for (A, B) {
    type View<'w> = (A::View<'w>, B::View<'w>);
    type Values<'w> = (A::Values<'w>, B::Values<'w>);
}
impl<'f, A: Fields<'f>, B: Fields<'f>> Fields<'f> for (A, B) {
    fn into_values<'w>(self, key: Key) -> Self::Values<'w> {
        (self.0.into_values(key), self.1.into_values(key))
    }
    fn project<'w>(&'w mut self, key: Key) -> Self::View<'w> {
        (self.0.project(key), self.1.project(key))
    }
}
impl<'f, P> BlockBuilder<'f, P> {
    pub fn bind<C, D>(self, c: C) -> BoundBlock<'f, C::Saved>
    where
        C: Capture<'f, P, D>,
    {
        BoundBlock::from_typed(self, c)
    }
    pub fn operand<T, Q, D>(&self, v: Value<'f, T, Q>) -> Value<'f, T, P>
    where
        Q: Reaches<P, D>,
    {
        Value {
            id: v.id(),
            path: PhantomData,
        }
    }
}

impl<'f, S: Fields<'f>> BoundBlock<'f, S> {
    pub fn builder<'w>(
        &'w mut self,
        f: &'w mut Function<'f>,
    ) -> (Builder<'w, 'f, Active<'w>>, S::View<'w>) {
        self.lend(f)
    }
    pub fn with_builder<R>(
        &mut self,
        f: &mut Function<'f>,
        run: impl for<'w> FnOnce(&mut Builder<'w, 'f, Active<'w>>, S::View<'w>) -> R,
    ) -> R {
        let (mut ir, locals) = self.builder(f);
        run(&mut ir, locals)
    }

    pub fn terminator<'w>(self, f: &'w mut Function<'f>) -> (End<'w, 'f>, S::Values<'w>) {
        self.finish(f)
    }
}
pub struct End<'w, 'f> {
    f: &'w mut Function<'f>,
    body: BlockBuilder<'f, Active<'w>>,
}
impl<'w, 'f> End<'w, 'f> {
    pub fn ret<P, D>(self, v: Value<'f, i64, P>) -> Result<()>
    where
        P: Reaches<Active<'w>, D>,
    {
        self.body.ret(self.f, v)
    }
    pub fn cond_br_new<C, D, E, P>(
        self,
        condition: Value<'f, bool, P>,
        yes: C,
        no: C,
    ) -> Result<[BoundBlock<'f, C::Saved>; 2]>
    where
        C: Capture<'f, Active<'w>, D>,
        P: Reaches<Active<'w>, E>,
    {
        let (left, right) = self.body.cond_br_new(self.f, condition)?;
        Ok([
            BoundBlock::then_child(left, yes),
            BoundBlock::else_child(right, no),
        ])
    }
}
