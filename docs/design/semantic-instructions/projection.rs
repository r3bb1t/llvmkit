//! Signature check against llvmkit's existing `ViewIn` and `IsValue`.
//! This local trait model does not add production traits or schema support.

use llvmkit_ir::{
    Capability, IntValue, IntValueId, IrResult, IsValue, ModuleBrand, ModuleRef, ViewIn,
};

mod sealed {
    pub trait Shape {}
    pub trait MathValue {}
}
pub trait Shape: sealed::Shape + Sized + 'static {
    type Id<B: ModuleBrand>: for<'r> ViewIn<'r, B>;
}
pub trait MathAt<'r, B: ModuleBrand, C: Capability>:
    Shape<Id<B>: ViewIn<'r, B, View<C> = Self::Value>>
{
    type Value: MathValue<'r, B, Shape = Self, Id = Self::Id<B>, Capability = C>;
}
pub trait MathValue<'r, B: ModuleBrand>: IsValue<'r, B> + sealed::MathValue {
    type Shape: Shape<Id<B> = Self::Id>;
    type Id: ViewIn<'r, B, View<Self::Capability> = Self>;
    fn id(self) -> Self::Id;
}
type ShapeValue<'r, S, B, C> = <<S as Shape>::Id<B> as ViewIn<'r, B>>::View<C>;
impl<'r, S: Shape, B: ModuleBrand, C: Capability> MathAt<'r, B, C> for S
where
    ShapeValue<'r, S, B, C>: MathValue<'r, B, Shape = S, Id = S::Id<B>, Capability = C>,
{
    type Value = ShapeValue<'r, S, B, C>;
}
impl sealed::Shape for i64 {}
impl Shape for i64 {
    type Id<B: ModuleBrand> = IntValueId<i64, B>;
}
impl<B: ModuleBrand, C: Capability> sealed::MathValue for IntValue<'_, i64, B, C> {}
impl<'r, B: ModuleBrand, C: Capability> MathValue<'r, B> for IntValue<'r, i64, B, C> {
    type Shape = i64;
    type Id = IntValueId<i64, B>;
    fn id(self) -> Self::Id {
        self.id()
    }
}

pub fn recover<'r, S, B, From, To>(
    value: <S as MathAt<'r, B, From>>::Value,
    owner: ModuleRef<'r, B, To>,
) -> IrResult<<S as MathAt<'r, B, To>>::Value>
where
    S: MathAt<'r, B, From> + MathAt<'r, B, To>,
    B: ModuleBrand,
    From: Capability,
    To: Capability,
{
    let id: S::Id<B> = value.id();
    let view: <S as MathAt<'r, B, To>>::Value = id.resolve_checked(owner)?;
    let _: S::Id<B> = view.id();
    Ok(view)
}
