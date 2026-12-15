use core::marker::PhantomData;

use llvmkit_ir::{
    BuilderError, Capability, DynBrand, DynamicAccessValue, DynamicPointerValue, FloatValue,
    IrBuilder, IrError, IrField, IrResult, LayoutValue, Linkage, Module, ModuleBrand, PointerValue,
    ReadOnly, Space, SpaceDyn, TypePosition, TypedPointerValue, address_space,
};

/// llvmkit-specific evidence for access types selected under LLVM's opaque
/// pointer model (`llvm/docs/OpaquePointers.rst`).
#[test]
fn physical_access_type_and_address_space_survive_resolution() -> IrResult<()> {
    let home = Module::dynamic("home")?;
    let foreign = Module::dynamic("foreign")?;
    let ptr: PointerValue<'_, Space<5>, DynBrand> =
        PointerValue::try_from(home.ptr_type_in::<5>().const_null().as_erased())?;
    let wide = DynamicPointerValue::for_access(ptr, home.i64_type().as_type())?;
    let narrow = DynamicPointerValue::for_access(ptr, home.i32_type().as_type())?;
    assert_eq!(wide.erase_schema(), narrow.erase_schema());
    assert_ne!(wide.id(), narrow.id());
    assert!(matches!(
        DynamicPointerValue::for_access(ptr, foreign.i64_type().as_type()),
        Err(IrError::ForeignType)
    ));
    for special in [
        home.void_type().as_type(),
        home.label_type().as_type(),
        home.metadata_type().as_type(),
        home.token_type().as_type(),
    ] {
        assert!(matches!(
            DynamicPointerValue::for_access(ptr, special),
            Err(IrError::InvalidTypeComponent { position: TypePosition::AccessSchema, kind })
                if kind == special.kind_label()
        ));
    }
    assert!(matches!(
        foreign.resolve(wide.id()),
        Err(IrError::ForeignValueId)
    ));

    let view: DynamicPointerValue<'_, Space<5>, DynBrand, ReadOnly> =
        home.as_view().resolve(wide.id())?;
    assert_eq!(view.access_type(), home.as_view().i64_type().as_type());
    assert!(view.try_schema::<i64>().is_none());

    let erased_space: DynamicPointerValue<'_, SpaceDyn, DynBrand, ReadOnly> =
        home.as_view().resolve(wide.id().erase_address_space())?;
    assert_eq!(erased_space.access_type(), view.access_type());
    assert_eq!(
        erased_space.erase_schema().ty().address_space(),
        address_space::<5>()
    );
    assert_eq!(view.erase_address_space().id(), erased_space.id());
    assert_eq!(wide.id().erase_schema(), ptr.id());
    Ok(())
}

struct Quantity<Unit>(PhantomData<Unit>);
struct Meters;
struct Seconds;
type Distance = Quantity<Meters>;
type Duration = Quantity<Seconds>;

impl<Unit: 'static> IrField for Quantity<Unit> {
    type Layout = f64;
    type Value<'ctx, B: ModuleBrand, C: Capability> = FloatValue<'ctx, f64, B, C>;

    fn wrap<'ctx, B: ModuleBrand, C: Capability>(
        raw: LayoutValue<'ctx, Self::Layout, B, C>,
    ) -> Self::Value<'ctx, B, C> {
        raw
    }

    fn unwrap<'ctx, B: ModuleBrand, C: Capability>(
        value: Self::Value<'ctx, B, C>,
    ) -> LayoutValue<'ctx, Self::Layout, B, C> {
        value
    }
}

/// llvmkit-specific declaration evidence over an instruction whose physical
/// access type follows `llvm/include/llvm/IR/Instructions.h::AllocaInst`.
#[test]
fn widening_retains_nominal_identity_until_explicit_erasure() -> IrResult<()> {
    let mut module = Module::dynamic("nominal")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let distance = builder.typed_alloca::<Distance, _>("distance")?;
    let dynamic = distance.widen_schema();
    assert_eq!(dynamic.id(), distance.id().widen_schema());
    let dynamic = ir.as_view().resolve(dynamic.id().erase_address_space())?;
    assert_eq!(dynamic.access_type(), ir.as_view().f64_type().as_type());
    let restored: Option<TypedPointerValue<'_, Distance, SpaceDyn, DynBrand, ReadOnly>> =
        dynamic.try_schema();
    assert_eq!(
        restored.map(|view| view.widen_schema().id()),
        Some(dynamic.id())
    );
    assert!(dynamic.try_schema::<f64>().is_none());

    let physical = ir.as_view().resolve(dynamic.id().erase_nominal())?;
    assert_eq!(physical.access_type(), dynamic.access_type());
    assert_eq!(physical.id(), dynamic.erase_nominal().id());
    assert!(physical.try_schema::<Distance>().is_none());
    assert!(physical.try_schema::<f64>().is_none());
    assert!(
        DynamicPointerValue::for_access(dynamic.erase_schema(), dynamic.access_type())?
            .try_schema::<Distance>()
            .is_none()
    );
    Ok(())
}

/// llvmkit-specific interpretation checks in front of the physical access
/// modeled on `llvm/lib/IR/Verifier.cpp::Verifier::visitLoadInst` and
/// `Verifier::visitStoreInst`.
#[test]
fn dynamic_store_checks_exact_type_and_nominal_schema_before_emission() -> IrResult<()> {
    let mut module = Module::dynamic("dynamic_access")?;
    let foreign = Module::dynamic("foreign")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let distance = builder
        .typed_alloca::<Distance, _>("distance")?
        .widen_schema();
    let duration = builder
        .typed_alloca::<Duration, _>("duration")?
        .widen_schema();
    assert_eq!(distance.access_type(), duration.access_type());

    let loaded = builder.load_dynamic_access(distance, "value")?;
    assert!(matches!(
        foreign.resolve(loaded.id()),
        Err(IrError::ForeignValueId)
    ));
    let value: DynamicAccessValue<'_, DynBrand, ReadOnly> = ir.as_view().resolve(loaded.id())?;
    assert_eq!(value.access_type(), duration.access_type().read_only());
    assert_eq!(value.as_erased().id(), loaded.id().as_erased());
    let physical = ir.as_view().resolve(value.id().erase_nominal())?;
    assert_eq!(physical, value.erase_nominal());
    let integer = DynamicAccessValue::for_value(ir.i32_type().const_int(0).as_erased())?;

    let before = ir.to_string();
    assert!(matches!(
        builder.store_dynamic_access(value, duration),
        Err(IrError::Builder(BuilderError::AccessSchemaMismatch))
    ));
    assert!(matches!(
        builder.store_dynamic_access(integer, duration.erase_nominal()),
        Err(IrError::TypeIdentityMismatch { .. })
    ));
    assert_eq!(ir.to_string(), before);

    builder.store_dynamic_access(value, distance)?;
    builder.store_dynamic_access(physical, duration.erase_nominal())?;
    assert_eq!(ir.to_string().matches("store double").count(), 2);
    builder.ret_void()?;
    module.verify_borrowed()
}

/// llvmkit-specific owner/liveness admission around the deletion modeled on
/// `llvm/lib/IR/Instruction.cpp::Instruction::eraseFromParent`.
#[test]
fn retired_pointer_cannot_resolve_a_dynamic_address_id() -> IrResult<()> {
    let mut module = Module::dynamic("retired")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let ptr = builder.resolve(builder.alloca(ir.i64_type(), "slot")?)?;
    let access_type = ir.i64_type().as_type();
    let id = DynamicPointerValue::for_access(ptr, access_type)?.id();
    let (instruction, _) = llvmkit_ir::iter::BlockCursor::at_start(builder.into_insert_block())
        .step()
        .expect("emitted alloca");
    instruction.erase_from_parent(&mut key)?;
    assert!(matches!(ir.resolve(id), Err(IrError::ErasedValueId)));
    assert!(matches!(
        DynamicPointerValue::for_access(ptr, access_type),
        Err(IrError::ErasedValueId)
    ));
    assert!(matches!(
        DynamicAccessValue::for_value(ptr.as_erased()),
        Err(IrError::ErasedValueId)
    ));
    Ok(())
}
