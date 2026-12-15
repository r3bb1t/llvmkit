#![forbid(unsafe_code)]

// A single downstream impl. No overlapping impls or lint allowances.
use core::{any::TypeId, marker::PhantomData};
use llvmkit_ir::{
    Capability, DynBrand, LoweredField, ModuleBrand, SchemaValue, StructOf, StructSchema,
    StructSchemaValue,
};

pub struct Tag<F>(PhantomData<F>);
pub type General = Tag<for<'a> fn(&'a ())>;
pub type Specific = Tag<fn(&'static ())>;

pub struct Held<'r, S: StructSchema, B: ModuleBrand, C: Capability>(SchemaValue<'r, S, B, C>);

impl<S: StructSchema, B: ModuleBrand, C: Capability> Clone for Held<'_, S, B, C> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<S: StructSchema, B: ModuleBrand, C: Capability> Copy for Held<'_, S, B, C> {}

impl<'r, S: StructSchema, B: ModuleBrand, C: Capability> StructSchemaValue<'r, S, B, C>
    for Held<'r, S, B, C>
{
    fn from_schema_value(value: SchemaValue<'r, S, B, C>) -> Self {
        Self(value)
    }

    fn schema_value(self) -> SchemaValue<'r, S, B, C> {
        self.0
    }
}

impl<F: 'static> StructSchema for Tag<F> {
    type Value<'r, B: ModuleBrand, C: Capability> = Held<'r, Self, B, C>;
    type Fields = (i32,);
    const NAME: &'static str = "Nominal";
}

pub fn retag_type(witness: StructOf<'_, General, DynBrand>) -> StructOf<'_, Specific, DynBrand> {
    witness
}
pub fn retag_value(
    witness: SchemaValue<'_, General, DynBrand>,
) -> SchemaValue<'_, Specific, DynBrand> {
    witness
}
pub fn retag_field(
    witness: LoweredField<'_, General, DynBrand>,
) -> LoweredField<'_, Specific, DynBrand> {
    witness
}
pub fn nominal_keys_are_distinct() -> bool {
    TypeId::of::<General>() != TypeId::of::<Specific>()
}

#[cfg(invariant_control)]
pub fn retag_access(
    witness: llvmkit_ir::StaticAccessValue<'_, General, DynBrand>,
) -> llvmkit_ir::StaticAccessValue<'_, Specific, DynBrand> {
    witness
}
