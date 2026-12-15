use llvmkit_ir::{
    Available, Capability, ConstantFolder, Dyn, DynBrand, FieldLiteral, FloatValue, IrBuilder,
    IrField, IrResult, LayoutValue, ModuleBrand, PositionedAtEnd, ProtectedStoreOperand,
    StaticAccessValueId, StoreOperand, Value,
};

struct Distance;
struct Duration;

macro_rules! field {
    ($field:ty) => {
        impl IrField for $field {
            type Layout = f64;
            type Value<'ctx, B: ModuleBrand, C: Capability> = FloatValue<'ctx, f64, B, C>;

            fn wrap<'ctx, B: ModuleBrand, C: Capability>(
                value: LayoutValue<'ctx, f64, B, C>,
            ) -> Self::Value<'ctx, B, C> {
                value
            }

            fn unwrap<'ctx, B: ModuleBrand, C: Capability>(
                value: Self::Value<'ctx, B, C>,
            ) -> LayoutValue<'ctx, f64, B, C> {
                value
            }
        }
    };
}

field!(Distance);
field!(Duration);

fn use_distance(_: impl StoreOperand<'static, Distance, DynBrand>) {}
fn use_protected_distance(_: impl ProtectedStoreOperand<'static, Distance, DynBrand>) {}

fn wrong_nominal_kind() {
    use_distance(FieldLiteral::<Duration>::from_layout(1.0));
    use_protected_distance(FieldLiteral::<Duration>::from_layout(1.0));
}

fn forge_literal(value: Value<'_, DynBrand>) -> FieldLiteral<Distance> {
    FieldLiteral::<Distance>::from_layout(value)
}

fn escape(
    builder: &mut IrBuilder<'_, '_, DynBrand, ConstantFolder, PositionedAtEnd, Dyn>,
) -> IrResult<Available<'static, StaticAccessValueId<Distance, DynBrand>>> {
    builder.with_position(|emit| Ok(emit.literal(FieldLiteral::<Distance>::from_layout(1.0))?))
}

fn main() {}
