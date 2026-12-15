use core::marker::PhantomData;

use llvmkit_ir::{
    AccessValue, BuilderError, Capability, DynBrand, DynamicAccessValue, DynamicPointerValue,
    FieldLiteral, FloatValue, GepNoWrapFlags, IrBuilder, IrError, IrField, IrResult, IrStruct,
    LayoutValue, Linkage, Module, ModuleBrand, ModuleRef, PointerValue, ReadOnly, SchemaAt, Space,
    SpaceDyn, StaticAccessValue, StructValue, TypeKindLabel, TypePosition, TypedPointerValue,
    VectorType, ViewIn, address_space, lanes,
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

struct Quantity<Unit>(f64, PhantomData<Unit>);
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

impl From<Distance> for FieldLiteral<Distance> {
    fn from(distance: Distance) -> Self {
        Self::from_layout(distance.0)
    }
}

/// External schema declaration and protected construction. LLVM's opaque
/// pointer model permits the access type to follow the selected field.
#[test]
fn external_field_literal_retains_its_nominal_schema_in_the_protected_writer() -> IrResult<()> {
    #[derive(IrStruct)]
    struct LiteralMeasurement {
        distance: Distance,
    }

    let input = LiteralMeasurement {
        distance: Quantity(1.25, PhantomData),
    };
    let mut module = Module::dynamic("field-literal")?;
    let foreign = Module::dynamic("foreign")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let mut builder = IrBuilder::at_end(&mut key, entry)?;
    let (literal, address, loaded) = builder.with_position(|emit| {
        let schema = emit.admit_alloca::<LiteralMeasurement>()?;
        let record = emit.alloca(schema)?;
        let distance = emit.field_gep(record, LiteralMeasurementFields::DISTANCE)?;
        let before = ir.instruction_count()?;
        let host_literal = FieldLiteral::from(input.distance);
        let value = emit.literal(host_literal)?;
        assert_eq!(ir.instruction_count()?, before);
        emit.store(value, distance)?;
        emit.store(FieldLiteral::<Distance>::from_layout(2.5), distance)?;
        let loaded = emit.load(distance)?;
        assert_eq!(ir.instruction_count()?, before + 3);
        Ok((value.id(), distance.id(), loaded.id()))
    })?;
    let read = ir.as_view();
    let value: StaticAccessValue<'_, Distance, DynBrand, ReadOnly> = read.resolve(literal)?;
    assert_eq!(value.id(), literal);
    assert_eq!(value.access_type(), read.f64_type().as_type());
    let physical: FloatValue<'_, f64, DynBrand, ReadOnly> = value.erase_nominal();
    let expected = read.f64_type().const_double(1.25).as_erased().id();
    assert_eq!(physical.as_erased().id(), expected);
    assert_eq!(physical.as_erased().num_uses()?, 1);
    let exact = literal.widen_schema();
    assert_eq!(read.resolve(exact)?.try_schema::<Distance>(), Some(value));
    assert!(read.resolve(exact)?.try_schema::<Duration>().is_none());
    let physical = read.resolve(exact.erase_nominal())?;
    assert_eq!(physical.as_erased().id(), expected);
    assert!(physical.try_schema::<Distance>().is_none());
    assert!(matches!(
        foreign.resolve(literal),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        foreign.resolve(exact),
        Err(IrError::ForeignValueId)
    ));
    builder.typed_store(read.resolve(loaded)?, address)?;
    builder.typed_store(FieldLiteral::<Distance>::from_layout(3.75), address)?;
    builder.ret_void()?;
    let module = module.verify()?;
    assert_eq!(module.to_string().matches("store double").count(), 4);
    Ok(())
}

/// llvmkit-specific. The external declaration selects a physical layout,
/// while llvmkit owns its admitted values and their persistent identities.
#[test]
fn static_schema_projects_the_same_type_and_capability_through_its_id() -> IrResult<()> {
    fn observe<'ctx, T, B, C>(
        owner: ModuleRef<'ctx, B, C>,
        id: T::Id<B>,
    ) -> IrResult<T::Observation>
    where
        T: SchemaAt<'ctx, B, C>,
        B: ModuleBrand,
        C: Capability,
    {
        let value: T::Observation = id.resolve_checked(owner)?;
        let _: T::Id<B> = AccessValue::id(value);
        Ok(value)
    }

    #[derive(IrStruct)]
    struct Measurement {
        distance: Distance,
    }

    let input = Measurement {
        distance: Quantity(1.25, PhantomData),
    };
    let mut module = Module::dynamic("static_access")?;
    let foreign = Module::dynamic("foreign")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::at_end(&mut key, entry)?;
    let record = b.typed_alloca::<Measurement, _>("")?;
    let aggregate = record.interpret_value(record.access_type().poison().as_erased())?;
    let physical_aggregate: StructValue<'_, DynBrand> = aggregate.erase_nominal();
    assert_eq!(
        physical_aggregate.as_erased().id(),
        aggregate.id().as_erased()
    );
    b.typed_store(aggregate.id(), record.id())?;
    let field = b.field_gep(record, MeasurementFields::DISTANCE, "")?;
    let literal = ir.f64_type().const_double(input.distance.0);
    let wrong = ir.i64_type().const_int(0);
    assert!(matches!(
        field.interpret_value(wrong.as_erased()),
        Err(IrError::TypeIdentityMismatch { .. })
    ));
    assert!(matches!(
        field.interpret_value(foreign.f64_type().const_double(0.0).as_erased()),
        Err(IrError::ForeignValueId)
    ));
    let value = field.interpret_value(literal.as_erased())?;
    b.typed_store(value.id(), field.id())?;
    let load_id = b.typed_load(field.id(), "")?.id();
    assert!(matches!(
        foreign.resolve(load_id),
        Err(IrError::ForeignValueId)
    ));
    let resolved: StaticAccessValue<'_, Distance, DynBrand, ReadOnly> =
        observe::<Distance, _, _>(ir.as_view().into(), load_id)?;
    b.typed_store(resolved, field)?;
    assert_eq!(resolved.id(), load_id);
    let dynamic = ir.as_view().resolve(load_id.widen_schema())?;
    assert_eq!(dynamic.try_schema::<Distance>(), Some(resolved));
    assert!(dynamic.try_schema::<Duration>().is_none());
    assert!(dynamic.erase_nominal().try_schema::<Distance>().is_none());
    let physical: FloatValue<'_, f64, DynBrand, ReadOnly> = resolved.erase_nominal();
    assert_eq!(physical.as_erased().id(), dynamic.as_erased().id());
    b.ret_void()?;
    module.verify_borrowed()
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

/// llvmkit-specific projection checks around `GetElementPtrInst::getIndexedType`
/// and `IRBuilderBase::CreateGEP`'s normal folding.
#[test]
fn dynamic_sequential_gep_preserves_the_schema_of_folded_and_emitted_addresses() -> IrResult<()> {
    let mut module = Module::dynamic("dynamic_gep")?;
    let foreign = Module::dynamic("foreign")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (i64,), _>("step", Linkage::External)?;
    let f = ir.resolve(f)?;
    let (index,) = f.params();
    let entry = f.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let base: PointerValue<'_, Space<5>, DynBrand> =
        ir.ptr_type_in::<5>().const_null().as_erased().try_into()?;
    let base = builder
        .element_gep(base.with_pointee::<Distance>(), 0i64, "")?
        .widen_schema();

    let folded = builder.element_gep_dynamic_access(base, 0i64, "folded")?;
    assert_eq!(folded.id(), base.id());
    assert_eq!(builder.insert_block().instruction_count()?, 0);

    let foreign_base: PointerValue<'_, Space<5>, DynBrand> = foreign
        .ptr_type_in::<5>()
        .const_null()
        .as_erased()
        .try_into()?;
    let foreign_base = DynamicPointerValue::for_access(foreign_base, foreign.f64_type().as_type())?;
    assert!(matches!(
        builder.element_gep_dynamic_access(foreign_base, index, "foreign_base"),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        builder.element_gep_dynamic_access(base, foreign.i64_type().const_zero(), "foreign_index"),
        Err(IrError::ForeignValueId)
    ));
    assert_eq!(builder.insert_block().instruction_count()?, 0);

    let plain = builder.element_gep_dynamic_access(base.erase_nominal(), index, "plain")?;
    let flagged = builder.element_gep_dynamic_access_with_flags(
        base,
        index,
        GepNoWrapFlags::NUW,
        "flagged",
    )?;
    let resolved: DynamicPointerValue<'_, Space<5>, DynBrand, ReadOnly> =
        ir.as_view().resolve(flagged.id())?;
    assert_eq!(resolved.access_type(), base.access_type().read_only());
    assert_eq!(
        resolved.erase_schema().ty().address_space(),
        address_space::<5>()
    );
    assert!(resolved.try_schema::<Distance>().is_some());
    assert!(resolved.try_schema::<Duration>().is_none());
    assert_eq!(plain.access_type(), flagged.access_type());
    assert!(plain.try_schema::<Distance>().is_none());
    assert_eq!(builder.insert_block().instruction_count()?, 2);

    let text = ir.to_string();
    assert!(text.contains("%plain = getelementptr double, ptr addrspace(5) null, i64 %0"));
    assert!(text.contains("%flagged = getelementptr nuw double, ptr addrspace(5) null, i64 %0"));
    builder.ret_void()?;
    module.verify_borrowed()
}

/// llvmkit-specific admission of the source rules in
/// `Verifier::visitGetElementPtrInst` before an instruction or fold.
#[test]
fn dynamic_sequential_gep_admits_sized_sources_and_rejects_scalable_structures() -> IrResult<()> {
    let mut module = Module::dynamic("dynamic_gep_eligibility")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("step", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let ptr: PointerValue<'_, Space<5>, DynBrand> =
        ir.ptr_type_in::<5>().const_null().as_erased().try_into()?;
    let scalable = VectorType::scalable_of(ir.f64_type(), lanes::<1>()).as_type();
    let unsized_structure = ir
        .struct_type([scalable, ir.i32_type().as_type()])?
        .as_type();
    let sized_structure = ir.struct_type([scalable, scalable])?.as_type();
    assert!(!unsized_structure.is_sized());
    assert!(sized_structure.is_sized());

    let unsized_address = DynamicPointerValue::for_access(ptr, unsized_structure)?;
    let structure = DynamicPointerValue::for_access(ptr, sized_structure)?;
    assert!(matches!(
        builder.element_gep_dynamic_access(unsized_address, 0i32, "unsized"),
        Err(IrError::UnsizedType {
            kind: TypeKindLabel::Struct
        })
    ));
    assert!(matches!(
        builder.element_gep_dynamic_access(structure, 0i32, "structure"),
        Err(IrError::Builder(BuilderError::GepScalableStructSource))
    ));
    assert_eq!(builder.insert_block().instruction_count()?, 0);

    let vector = DynamicPointerValue::for_access(ptr, scalable)?;
    let step = builder.element_gep_dynamic_access(vector, 0i32, "vector")?;
    assert_eq!(step.access_type(), scalable);
    assert_eq!(step.erase_schema().ty(), ptr.ty());
    assert_eq!(builder.insert_block().instruction_count()?, 1);
    builder.ret_void()?;
    module.verify_borrowed()
}

/// llvmkit-specific physical projection through
/// `GetElementPtrInst::getIndexedType` (`llvm/lib/IR/Instructions.cpp`) and
/// `IRBuilderBase::CreateGEP`'s normal folding. The multi-index path uses the
/// aggregate indexing in `test/Assembler/getelementptr.ll`. The GEP
/// returns the scalar pointer's original address space as in
/// `test/Assembler/2007-12-11-AddressSpaces.ll`.
#[test]
fn raw_scalar_gep_preserves_the_physical_indexed_type_through_folds_and_ids() -> IrResult<()> {
    use llvmkit_ir::{DynamicPointerValueId, IntDyn, IntValue};

    let mut module = Module::dynamic("physical_gep")?;
    let foreign = Module::dynamic("foreign")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let function = key
        .globals()
        .add_typed_function::<(), (i32,), _>("index", Linkage::External)?;
    let function = ir.resolve(function)?;
    let (index,) = function.params();
    let entry = function.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let null = ir.ptr_type_in::<5>().const_null();
    let pointer: PointerValue<'_, Space<5>, DynBrand> = null.as_erased().try_into()?;
    let nominal = builder.element_gep(pointer.with_pointee::<Distance>(), 0i32, "")?;
    let holder = ir.struct_type([
        ir.array_type(ir.f64_type(), 4)?.as_type(),
        ir.i32_type().as_type(),
    ])?;
    let zero: IntValue<'_, IntDyn, _> = ir.i32_type().const_zero().as_erased().try_into()?;
    let folded: DynamicPointerValueId<Space<5>, DynBrand> = builder.gep_dynamic_access(
        holder,
        nominal.as_pointer_value(),
        [zero; 3],
        GepNoWrapFlags::empty(),
        "unused_name",
    )?;
    assert_eq!(folded.erase_schema(), pointer.id());
    assert_eq!(builder.insert_block().instruction_count()?, 0);

    let emitted = builder.gep_dynamic_access(
        holder,
        nominal.as_pointer_value(),
        [zero, zero, index.as_dyn()],
        GepNoWrapFlags::NUW,
        "element",
    )?;
    assert_ne!(emitted.erase_schema(), pointer.id());
    assert_eq!(builder.insert_block().instruction_count()?, 1);
    for address in [folded, emitted] {
        let resolved: DynamicPointerValue<'_, Space<5>, DynBrand, ReadOnly> =
            ir.as_view().resolve(address)?;
        assert_eq!(resolved.access_type(), ir.as_view().f64_type().as_type());
        assert_eq!(
            resolved.erase_schema().ty().address_space(),
            address_space::<5>()
        );
        assert!(resolved.try_schema::<Distance>().is_none());
        assert!(matches!(
            foreign.resolve(address),
            Err(IrError::ForeignValueId)
        ));
    }
    let text = ir.to_string();
    assert!(text.contains("%element = getelementptr nuw { [4 x double], i32 }, ptr addrspace(5) null, i32 0, i32 0, i32 %0"), "{text}");
    builder.ret_void()?;
    module.verify_borrowed()
}

/// llvmkit-specific check that the physical GEP path applies
/// `Verifier::visitGetElementPtrInst` before allowing the normal folder to
/// reuse a null base on a zero path. `test/Verifier/scalable-vector-struct-gep.ll`
/// pins the same source restriction on LLVM's instruction path.
#[test]
fn raw_scalar_gep_rejects_an_ineligible_source_or_path_before_folding() -> IrResult<()> {
    let mut module = Module::dynamic("physical_gep_admission")?;
    let mut key = module.layout_token();
    let ir = key.module();
    let opaque = key.types().opaque_struct("O")?;
    let vector = VectorType::scalable_of(ir.i32_type(), lanes::<2>()).as_type();
    let structure = ir.struct_type([vector, vector])?;
    let valid_structure = ir.struct_type([ir.i32_type().as_type()])?;
    let function = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let function = ir.resolve(function)?;
    let entry = function.append_basic_block(&mut key, "entry")?;
    let builder = IrBuilder::at_end(&mut key, entry)?;
    let null = ir.ptr_type_in::<5>().const_null();
    let zero = ir.i32_type().const_zero().as_dyn();
    let wide_zero = ir.i64_type().const_zero().as_dyn();
    let plain = GepNoWrapFlags::empty();
    assert!(matches!(
        builder.gep_dynamic_access(opaque, null, [zero], plain, "unsized"),
        Err(IrError::UnsizedType {
            kind: TypeKindLabel::Struct
        })
    ));
    assert!(matches!(
        builder.gep_dynamic_access(structure, null, [zero], plain, "scalable_struct"),
        Err(IrError::Builder(BuilderError::GepScalableStructSource))
    ));
    assert!(matches!(
        builder.gep_dynamic_access(
            valid_structure,
            null,
            [wide_zero; 2],
            plain,
            "bad_struct_index"
        ),
        Err(IrError::GepInvalidIndices)
    ));
    assert_eq!(builder.insert_block().instruction_count()?, 0);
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
