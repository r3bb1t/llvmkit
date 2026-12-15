//! llvmkit-specific. LLVM's opaque pointers have no Rust access-schema
//! evidence. Asserted, unknown, and admitted addresses have distinct roles.

use llvmkit_ir::{
    Capability, ConstantFolder, DynBrand, FloatValue, IntValue, IntoIntValue, IntoPointerValue,
    IrBuilder, IrBuilderFolder, IrError, IrField, IrStruct, LayoutValue, Linkage, Module,
    ModuleBrand, ModuleRef, PointerValue, PositionedAtEnd, Ptr, Space, SpaceDyn, StaticAccessValue,
    TypedPointerValue, TypedPointerValueId,
};

#[derive(IrStruct)]
struct Left {
    value: i64,
}

struct Distance;
struct Duration;

macro_rules! custom_schema {
    ($schema:ty) => {
        impl IrField for $schema {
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
custom_schema!(Distance);
custom_schema!(Duration);

struct LocalBrand;
impl ModuleBrand for LocalBrand {}

impl<'ctx> IntoIntValue<'ctx, i64, LocalBrand> for bool {
    fn into_int_value<C: Capability>(
        self,
        owner: ModuleRef<'ctx, LocalBrand, C>,
    ) -> Result<IntValue<'ctx, i64, LocalBrand, C>, IrError> {
        use llvmkit_ir::ViewIn;
        owner
            .as_view()
            .i64_type()
            .const_int(i64::from(self))
            .as_erased()
            .id()
            .resolve_checked(owner)?
            .try_into()
    }
}

fn open_lift_cannot_become_store_operand<'ctx>(
    b: &IrBuilder<'_, 'ctx, LocalBrand, ConstantFolder, PositionedAtEnd, ()>,
    pointer: TypedPointerValue<'ctx, i64, SpaceDyn, LocalBrand>,
) {
    let _ = b.typed_store::<i64, _, _>(true, pointer);
}

fn assert_id(
    pointer: PointerValue<'_, SpaceDyn, DynBrand>,
) -> TypedPointerValueId<i64, SpaceDyn, DynBrand> {
    pointer.with_pointee::<i64>().id()
}

fn implicit_erasure(
    pointer: TypedPointerValueId<i64, SpaceDyn, DynBrand>,
) -> impl IntoPointerValue<'static, DynBrand> {
    pointer
}

struct CustomFolder;
impl<'ctx> IrBuilderFolder<'ctx, DynBrand> for CustomFolder {}

fn custom_folder_cannot_mint_projected_schema<'ctx>(
    b: &IrBuilder<'_, 'ctx, DynBrand, CustomFolder, PositionedAtEnd, ()>,
    base: TypedPointerValue<'ctx, Left, SpaceDyn, DynBrand>,
) {
    let _ = b.field_gep(base, LeftFields::VALUE, "");
}

fn main() -> Result<(), IrError> {
    let mut module = Module::dynamic("schema")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let f = ir.resolve(f)?;
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let b = f.builder(&mut layout).try_position_at_end(entry)?;
    let unknown = b.alloca(ir.i64_type(), "")?;
    let _ = b.typed_load::<i64, _, _>(unknown, "");
    let storage = b.typed_alloca::<Ptr<3>, _>("")?;
    let _: TypedPointerValue<'_, Left, Space<3>, DynBrand> =
        b.typed_load(storage, "")?.erase_nominal();
    let distance = b.typed_alloca::<Distance, _>("")?;
    let duration = b.typed_alloca::<Duration, _>("")?;
    let value: StaticAccessValue<'_, Duration, DynBrand> = b.typed_load(duration, "")?;
    b.typed_store::<Distance, _, _>(value, distance)?;
    b.typed_store::<Distance, _, _>(0.0f64, distance)?;
    Ok(())
}
