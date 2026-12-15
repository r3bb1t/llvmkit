# Downstream schema variance compiler evidence

An isolated reader compiled this probe with Rust 1.96.0 in metadata mode
against the workspace's cached `libllvmkit_ir-82d2381986c69c80.rmeta`.
The metadata output existed when the stop was requested. This was an
external consumer experiment, not a workspace test. No public runtime calls
were executed. The lint allowance below belongs to the standalone probe
and permits the two downstream trait implementations.

```rust,ignore
#![allow(coherence_leak_check)]
use core::marker::PhantomData;
use llvmkit_ir::{Capability, DynBrand, ModuleBrand, SchemaValue, StructOf, StructSchema, StructSchemaValue};

pub struct Tag<F>(PhantomData<F>);
pub type General = Tag<for<'a> fn(&'a ())>;
pub type Specific = Tag<fn(&'static ())>;

pub struct Held<'ctx, S: StructSchema, B: ModuleBrand, C: Capability>(SchemaValue<'ctx, S, B, C>);

impl<S: StructSchema, B: ModuleBrand, C: Capability> Clone for Held<'_, S, B, C> {
    fn clone(&self) -> Self { *self }
}
impl<S: StructSchema, B: ModuleBrand, C: Capability> Copy for Held<'_, S, B, C> {}

impl<'ctx, S: StructSchema, B: ModuleBrand, C: Capability> StructSchemaValue<'ctx, S, B, C>
    for Held<'ctx, S, B, C>
{
    fn from_schema_value(value: SchemaValue<'ctx, S, B, C>) -> Self { Self(value) }
    fn schema_value(self) -> SchemaValue<'ctx, S, B, C> { self.0 }
}

impl StructSchema for General {
    type Value<'ctx, B: ModuleBrand, C: Capability> = Held<'ctx, Self, B, C>;
    type Fields = (i32,);
    const NAME: &'static str = "General";
}
impl StructSchema for Specific {
    type Value<'ctx, B: ModuleBrand, C: Capability> = Held<'ctx, Self, B, C>;
    type Fields = (i64, i64);
    const NAME: &'static str = "Specific";
}

pub fn retag_type(witness: StructOf<'_, General, DynBrand>) -> StructOf<'_, Specific, DynBrand> {
    witness
}
pub fn retag_value(witness: SchemaValue<'_, General, DynBrand>) -> SchemaValue<'_, Specific, DynBrand> {
    witness
}
pub fn retag_field(
    witness: llvmkit_ir::LoweredField<'_, General, DynBrand>,
) -> llvmkit_ir::LoweredField<'_, Specific, DynBrand> {
    witness
}
```

The same declaration with this additional function rejected the retagging
of `StaticAccessValue`, whose marker is invariant.

```rust,ignore
pub fn retag_access(
    witness: llvmkit_ir::StaticAccessValue<'_, General, DynBrand>,
) -> llvmkit_ir::StaticAccessValue<'_, Specific, DynBrand> {
    witness
}
```

The retained control diagnostic reported:

```text
error[E0308]: mismatched types
   |
   |     witness
   |     ^^^^^^^ one type is more general than the other
   |
   = note: expected struct `StaticAccessValue<'_, Tag<fn(&())>, _>`
              found struct `StaticAccessValue<'_, Tag<for<'a> fn(&'a ())>, _>`
```
