//! llvmkit-specific sealing check for the static vector element projection.

use llvmkit_ir::{
    Capability, FloatValue, IntDyn, ModuleBrand, ModuleRef, StaticVecElem, Type, Value, WrapWitness,
};

struct LocalBrand;
impl ModuleBrand for LocalBrand {}

impl<'ctx> StaticVecElem<'ctx, LocalBrand> for IntDyn {
    type Value = FloatValue<'ctx, f32, LocalBrand>;

    fn element_ir_type<C: Capability>(
        owner: ModuleRef<'ctx, LocalBrand, C>,
    ) -> Type<'ctx, LocalBrand, C> {
        <f32 as StaticVecElem<'ctx, LocalBrand>>::element_ir_type(owner)
    }

    fn wrap_value(value: Value<'ctx, LocalBrand>, witness: WrapWitness) -> Self::Value {
        <f32 as StaticVecElem<'ctx, LocalBrand>>::wrap_value(value, witness)
    }
}

fn main() {}

// A legal array element does not automatically qualify for a vector.
impl<'ctx> llvmkit_ir::VectorElement<'ctx, LocalBrand>
    for llvmkit_ir::ArrayType<'ctx, llvmkit_ir::ElemDyn, llvmkit_ir::ArrLenDyn, LocalBrand>
{
    type Elem = IntDyn;
}
