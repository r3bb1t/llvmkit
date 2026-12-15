//! `getelementptr` print form: array offset, inbounds, struct GEP,
//! and zero-index degenerate GEP.
//!
//! ## Upstream provenance
//!
//! Each `#[test]` ports a case from
//! `unittests/IR/InstructionsTest.cpp` (`GEPIndices`, `ZeroIndexGEP`)
//! or mirrors a `test/Assembler/getelementptr*.ll` fixture.

use llvmkit_ir::{
    BuilderError, Dyn, DynBrand, GepAccess, GepIndex, GepNoWrapFlags, GepPointer, InstructionKind,
    InstructionView, IrBuilder, IrError, Linkage, Module, ReadOnly, VectorType, address_space,
    indexed_gep_type, lanes, module_new,
};

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, GEPIndices)`
/// for the array-offset GEP case. Textual form mirrors
/// `test/Assembler/getelementptr.ll`.
#[test]
fn gep_array_offset() -> Result<(), IrError> {
    let mut module = module_new!("g")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(ptr_ty.as_type(), [ptr_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let n: llvmkit_ir::IntValue<'_, llvmkit_ir::IntDyn, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.gep(i32_ty, p, [n], "p2")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%p2 = getelementptr i32, ptr %0, i32 %1"),
        "got:\n{text}"
    );
    Ok(())
}

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, GEPIndices)`
/// for the `inbounds` variant. Textual form mirrors
/// `test/Assembler/getelementptr.ll`.
#[test]
fn gep_inbounds() -> Result<(), IrError> {
    let mut module = module_new!("g")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(ptr_ty.as_type(), [ptr_ty.as_type(), i32_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("gi", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let n: llvmkit_ir::IntValue<'_, llvmkit_ir::IntDyn, _> = m.resolve(f)?.param(1)?.try_into()?;
    let r = b.inbounds_gep(i32_ty, p, [n], "p2")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%p2 = getelementptr inbounds i32, ptr %0, i32 %1"),
        "got:\n{text}"
    );
    Ok(())
}

/// Mirrors `test/Assembler/getelementptr.ll`'s positive struct-GEP print
/// form (e.g. `%B = getelementptr {i32, i32}, ptr %t, i92 %n, i32 0`) for
/// the `getelementptr inbounds nuw %S, ptr %x, i32 0, i32 N` struct-field
/// access print form -- `getelementptr_struct.ll` is a NEGATIVE fixture
/// (`RUN: not llvm-as`, invalid indices) and is not an accurate print-form
/// anchor. The `nuw` flag matches `IRBuilder::CreateStructGEP`
/// (`IRBuilder.h`), which passes `GEPNoWrapFlags::inBounds() |
/// GEPNoWrapFlags::noUnsignedWrap()`; the combined printed form is locked
/// against `test/Assembler/flags.ll` (`gep_inbounds_nuw`, `inbounds nuw`
/// prints in that order per `GEPNoWrapFlags`'s canonical ordering).
#[test]
fn struct_gep() -> Result<(), IrError> {
    let mut module = module_new!("g")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let s_ty = key.types().get_or_insert_named_struct("S")?;
    key.types()
        .set_struct_body_dyn(s_ty, [i32_ty.as_type(), i64_ty.as_type()], false)?;
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(ptr_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("sg", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    let r = b.struct_gep(s_ty, p, 1, "p2")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%p2 = getelementptr inbounds nuw %S, ptr %0, i32 0, i32 1"),
        "got:\n{text}"
    );
    Ok(())
}

/// Port of `unittests/IR/InstructionsTest.cpp::TEST(InstructionsTest, ZeroIndexGEP)`.
/// Textual form mirrors `test/Assembler/2009-07-24-ZeroArgGEP.ll`.
#[test]
fn gep_zero_index() -> Result<(), IrError> {
    let mut module = module_new!("g")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let fn_ty = m.function_type(ptr_ty.as_type(), [ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("gz", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let p: llvmkit_ir::PointerValue<'_, llvmkit_ir::SpaceDyn, _> =
        m.resolve(f)?.param(0)?.try_into()?;
    // Zero-index degenerate GEP: just `getelementptr i32, ptr %0` (no
    // indices). Mirrors `2009-07-24-ZeroArgGEP.ll`.
    let no_indices: [llvmkit_ir::ConstantIntValue<'_, llvmkit_ir::IntDyn, _>; 0] = [];
    let r = b.gep(i32_ty, p, no_indices, "p2")?;
    b.ret(r)?;
    let text = format!("{m}");
    assert!(
        text.contains("%p2 = getelementptr i32, ptr %0"),
        "got:\n{text}"
    );
    Ok(())
}

/// Ports `GetElementPtrInst::getGEPReturnType` (`IR/Instructions.h`), all
/// three branches, through the public erased builder. The two vector shapes
/// are `test/Assembler/opaque-ptr.ll`'s `@gep_vec1` (scalar base, vector index
/// -- the index's `ElementCount` applied to the pointer type) and `@gep_vec2`
/// (vector base -- the base type unchanged, scalar index left as written);
/// the scalar branch is `test/Assembler/getelementptr.ll`'s shape, kept here
/// so all three arms are exercised through one door.
#[test]
fn gep_erased_ports_gep_return_type() -> Result<(), IrError> {
    let mut module = module_new!("gv")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i8_ty = m.i8_type();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let vec_ptr_ty = VectorType::of(ptr_ty, lanes::<2>());
    let vec_i32_ty = VectorType::of(i32_ty, lanes::<2>());
    let void_ty = m.void_type();
    let fn_ty = m.function_type(
        void_ty.as_type(),
        [ptr_ty.as_type(), vec_ptr_ty.as_type(), vec_i32_ty.as_type()],
    )?;
    let f = key
        .globals()
        .add_function_dyn("gv", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let scalar_base = m.resolve(f)?.param(0)?;
    let vector_base = m.resolve(f)?.param(1)?;
    let vector_index = m.resolve(f)?.param(2)?;
    let two = i32_ty.const_int(2_i32).as_erased();

    // Scalar GEP: `return Ty`.
    let scalar = b.gep_erased(i8_ty, scalar_base, [two], GepNoWrapFlags::empty(), "s")?;
    // Vector index on a scalar base: `return VectorType::get(Ty, EltCount)`.
    let by_index = b.gep_erased(
        i8_ty,
        scalar_base,
        [vector_index],
        GepNoWrapFlags::empty(),
        "i",
    )?;
    // Vector base: `if (Ty->isVectorTy()) return Ty`.
    let by_base = b.gep_erased(i8_ty, vector_base, [two], GepNoWrapFlags::empty(), "v")?;
    b.ret_void()?;

    assert_eq!(m.resolve(scalar)?.ty(), ptr_ty.as_type());
    assert_eq!(m.resolve(by_index)?.ty(), vec_ptr_ty.as_type());
    assert_eq!(m.resolve(by_base)?.ty(), vec_ptr_ty.as_type());

    let text = format!("{m}");
    assert!(
        text.contains("%s = getelementptr i8, ptr %0, i32 2\n"),
        "got:\n{text}"
    );
    assert!(
        text.contains("%i = getelementptr i8, ptr %0, <2 x i32> %2\n"),
        "got:\n{text}"
    );
    assert!(
        text.contains("%v = getelementptr i8, <2 x ptr> %1, i32 2\n"),
        "got:\n{text}"
    );
    Ok(())
}

/// llvmkit-specific projections of GetElementPtrInst's pointer and result
/// shapes. The vector-index rule follows LLVM's getGEPReturnType.
#[test]
fn classified_gep_preserves_runtime_pointer_and_integer_shapes() -> Result<(), IrError> {
    for scalable in [false, true] {
        let mut module = module_new!("gep-shapes")?;
        let mut key = module.layout_token();
        let m = key.module();
        let ptr = m.ptr_type_in::<5>();
        let i37 = m.int_type_n::<37>();
        let index_ty = if scalable {
            VectorType::scalable_of(i37, lanes::<2>()).as_type()
        } else {
            VectorType::of(i37, lanes::<2>()).as_type()
        };
        let f = key.globals().add_function_dyn(
            "f",
            m.function_type(m.void_type(), [ptr.as_type(), index_ty])?,
            Linkage::External,
        )?;
        let f = m.resolve(f)?;
        let entry = f.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
        let p = GepPointer::try_from(f.param(0)?.as_erased())?;
        let index = GepIndex::try_from(f.param(1)?.as_erased())?;
        let result = b.gep_with_indices(i37, p, [index], GepNoWrapFlags::empty(), "g")?;
        b.ret_void()?;
        let module = module.verify()?;
        let resolved = module.resolve(result)?;
        let instruction = InstructionView::try_from(resolved.as_erased())?;
        let Some(InstructionKind::Gep(gep)) = instruction.kind() else {
            panic!("expected emitted GEP");
        };
        let GepPointer::Scalar(base) = gep.pointer() else {
            panic!("expected a scalar base");
        };
        assert_eq!(base.ty().address_space(), address_space::<5>());
        let Some(GepIndex::Vector(index)) = gep.indices().next() else {
            panic!("expected a vector index");
        };
        assert_eq!(index.ty().integer_element().bit_width(), 37);
        let GepPointer::Vector(result) = gep.result() else {
            panic!("expected a vector result");
        };
        let GepPointer::Vector(resolved) = resolved else {
            panic!("expected the ID to resolve to a vector");
        };
        assert_eq!(resolved.id(), result.id());
        assert_eq!(
            result.ty().pointer_element().address_space(),
            address_space::<5>()
        );
        assert_eq!(result.ty().element_count(), index.ty().element_count());
        assert_eq!(result.ty().is_scalable(), scalable);
        assert_eq!(result.ty().min_len(), lanes::<2>());
    }
    Ok(())
}

/// llvmkit-specific. The default folder can return the base itself, keeping
/// the same pointer ID and address space through the typed builder result.
#[test]
fn classified_gep_fold_keeps_the_base_identity() -> Result<(), IrError> {
    let mut module = module_new!("gep-fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i64_ty = m.i64_type();
    let null = m.ptr_type_in::<5>().const_null().as_erased();
    let zero = i64_ty.const_zero().as_erased();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let f = m.resolve(f)?;
    let entry = f.append_basic_block(&mut key, "entry")?;
    let b = f.builder(&mut key).position_at_end(entry)?;
    let result = b.gep_with_indices(
        i64_ty,
        GepPointer::try_from(null)?,
        [GepIndex::try_from(zero)?],
        GepNoWrapFlags::empty(),
        "folded",
    )?;
    assert_eq!(result.as_value_id(), null.id());
    b.ret_void()?;
    let module = module.verify()?;
    let GepPointer::Scalar(result) = module.resolve(result)? else {
        panic!("expected a scalar pointer after folding");
    };
    assert_eq!(result.ty().address_space(), address_space::<5>());
    assert!(!format!("{module}").contains("getelementptr"));
    Ok(())
}

/// LLVM's getIndexedType and getGEPReturnType determine independent
/// parts of the result. llvmkit retains both in the persistent ID.
#[test]
fn vector_gep_access_preserves_terminal_type_across_resolution() -> Result<(), IrError> {
    for scalable in [false, true] {
        let mut module = Module::dynamic("vector-gep-schema")?;
        let mut key = module.layout_token();
        let m = key.module();
        let pointer = m.ptr_type_in::<5>();
        let integer = m.int_type_n::<37>();
        let (pointers, indices) = if scalable {
            (
                VectorType::scalable_of(pointer, lanes::<2>()).as_type(),
                VectorType::scalable_of(integer, lanes::<2>()).as_type(),
            )
        } else {
            (
                VectorType::of(pointer, lanes::<2>()).as_type(),
                VectorType::of(integer, lanes::<2>()).as_type(),
            )
        };
        let source = m.array_type(integer, 4)?;
        let f = key.globals().add_function_dyn(
            "f",
            m.function_type(m.void_type(), [pointer.as_type(), pointers, indices])?,
            Linkage::External,
        )?;
        let f = m.resolve(f)?;
        let entry = f.append_basic_block(&mut key, "entry")?;
        let b = IrBuilder::new_for::<Dyn>(&mut key).try_position_at_end(entry)?;
        let scalar = GepPointer::try_from(f.param(0)?.as_erased())?;
        let vector = GepPointer::try_from(f.param(1)?.as_erased())?;
        let index = GepIndex::try_from(f.param(2)?.as_erased())?;
        let zero = GepIndex::try_from(integer.const_zero().as_erased())?;
        let scalar_base =
            b.gep_access_with_indices(source, scalar, [zero, index], GepNoWrapFlags::empty(), "")?;
        let vector_base =
            b.gep_access_with_indices(source, vector, [zero, zero], GepNoWrapFlags::empty(), "")?;
        assert_eq!(b.insert_block().instruction_count()?, 2);
        b.ret_void()?;
        let module = module.verify()?;
        let foreign = Module::dynamic("foreign")?;
        assert!(matches!(
            foreign.resolve(vector_base),
            Err(IrError::ForeignValueId)
        ));
        for id in [scalar_base, vector_base] {
            let view: GepAccess<'_, DynBrand, ReadOnly> = module.resolve(id)?;
            assert_eq!(
                view.id().erase_schema().as_value_id(),
                id.erase_schema().as_value_id()
            );
            assert_eq!(
                view.access_type(),
                module.as_view().int_type_n::<37>().as_type()
            );
            let GepAccess::Vector(vector) = view else {
                panic!("expected a vector address");
            };
            let resolved = module.resolve(vector.id())?;
            assert_eq!(resolved.access_type(), view.access_type());
            assert_eq!(resolved.ty().element_count().known_min(), lanes::<2>());
            assert_eq!(resolved.ty().element_count().is_scalable(), scalable);
            assert_eq!(
                resolved.ty().pointer_element().address_space(),
                address_space::<5>()
            );
            let pointer_id = id.erase_schema().as_value_id();
            let inst = InstructionView::try_from(module.resolve(pointer_id)?)?;
            let Some(InstructionKind::Gep(gep)) = inst.kind() else {
                panic!("expected an immediately published GEP");
            };
            assert_eq!(
                gep.result().id().as_value_id(),
                vector.erase_schema().as_erased().id()
            );
        }
    }
    Ok(())
}

/// LLVM folds the zero offset to the vector base. The selected access
/// type remains separate from the shared underlying pointer identity.
#[test]
fn vector_gep_access_preserves_selected_type_after_folding() -> Result<(), IrError> {
    let mut module = module_new!("vector-gep-fold")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let f = m.resolve(f)?;
    let entry = f.append_basic_block(&mut key, "entry")?;
    let b = f.builder(&mut key).position_at_end(entry)?;
    let pointers = VectorType::of(m.ptr_type_in::<7>(), lanes::<2>())
        .as_type()
        .null_value()
        .expect("pointer vectors have a zero constant")
        .as_erased();
    let scalar_pointer = m.ptr_type_in::<7>().const_null().as_erased();
    let i64_ty = m.i64_type();
    let zero = GepIndex::try_from(i64_ty.const_zero().as_erased())?;
    for (base, vector) in [(pointers, true), (scalar_pointer, false)] {
        let base_pointer = GepPointer::try_from(base)?;
        for source in [m.i32_type().as_type(), m.f64_type().as_type()] {
            let id = b.gep_access_with_indices(
                source,
                base_pointer,
                [zero],
                GepNoWrapFlags::empty(),
                "",
            )?;
            assert_eq!(id.erase_schema().as_value_id(), base.id());
            let result = m.resolve(id)?;
            assert_eq!(result.access_type(), source);
            assert_eq!(matches!(result, GepAccess::Vector(_)), vector);
        }
    }
    assert!(b.insert_block().is_empty()?);
    b.ret_void()?;
    module.verify_borrowed()
}

/// LLVM's verifier requires agreement in the entire element count, even
/// when two vector types have the same known minimum lane count. It also
/// rejects scalable structs as GEP sources.
#[test]
fn vector_gep_access_refuses_invalid_inputs_before_folding() -> Result<(), IrError> {
    let mut module = module_new!("vector-gep-incompatible-counts")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let f = m.resolve(f)?;
    let entry = f.append_basic_block(&mut key, "entry")?;
    let b = f.builder(&mut key).position_at_end(entry)?;
    let pointer = VectorType::of(m.ptr_type_in::<5>(), lanes::<2>())
        .as_type()
        .null_value()
        .expect("pointer vectors have a zero constant")
        .as_erased();
    let base = GepPointer::try_from(pointer)?;
    let integer = m.i32_type();
    for index_ty in [
        VectorType::of(integer, lanes::<4>()).as_type(),
        VectorType::scalable_of(integer, lanes::<2>()).as_type(),
    ] {
        let offset = index_ty
            .null_value()
            .expect("integer vectors have a zero constant")
            .as_erased();
        assert!(matches!(
            b.gep_access_with_indices(
                integer,
                base,
                [GepIndex::try_from(offset)?],
                GepNoWrapFlags::empty(),
                ""
            ),
            Err(IrError::Builder(BuilderError::GepVectorWidthMismatch))
        ));
        assert_eq!(offset.num_uses()?, 0);
    }
    let scalable_vector = VectorType::scalable_of(integer, lanes::<2>()).as_type();
    let scalable_struct = m.struct_type([scalable_vector, scalable_vector])?;
    assert!(matches!(
        b.gep_access_with_indices(
            scalable_struct,
            base,
            [GepIndex::try_from(integer.const_zero().as_erased())?],
            GepNoWrapFlags::empty(),
            ""
        ),
        Err(IrError::Builder(BuilderError::GepScalableStructSource))
    ));
    assert_eq!(pointer.num_uses()?, 0);
    assert!(b.insert_block().is_empty()?);
    b.ret_void()?;
    module.verify_borrowed()
}

/// llvmkit-specific. Dynamic branding does not imply the type and the
/// values used by the index walk have the same owner.
#[test]
fn indexed_gep_type_refuses_foreign_indices() -> Result<(), IrError> {
    let first = Module::dynamic("gep-type")?;
    let second = Module::dynamic("gep-indices")?;
    let source = first.as_view().i32_type();
    let foreign = second.as_view().i32_type().const_zero().as_erased();
    assert!(indexed_gep_type(source.as_type(), &[foreign]).is_none());
    Ok(())
}

/// llvmkit-specific admission of the pointer and integer categories used by
/// the classified projections. Refusal precedes any use registration.
#[test]
fn erased_gep_refuses_unrelated_operand_categories_before_publication() -> Result<(), IrError> {
    let mut module = module_new!("gep-operands")?;
    let mut key = module.layout_token();
    let m = key.module();
    let ptr = m.ptr_type_in::<0>().as_type();
    let f32_ty = m.f32_type().as_type();
    let f = key.globals().add_function_dyn(
        "f",
        m.function_type(m.void_type(), [ptr, f32_ty])?,
        Linkage::External,
    )?;
    let f = m.resolve(f)?;
    let entry = f.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;
    let address = f.param(0)?.as_erased();
    let floating = f.param(1)?.as_erased();
    let zero = m.i32_type().const_zero();
    assert!(matches!(
        b.gep_erased(m.i32_type(), zero, [zero], GepNoWrapFlags::empty(), ""),
        Err(IrError::Builder(BuilderError::GepNonPointerBase))
    ));
    assert!(matches!(
        b.gep_erased(
            m.i32_type(),
            address,
            [floating],
            GepNoWrapFlags::empty(),
            ""
        ),
        Err(IrError::Builder(BuilderError::GepNonIntegerIndex))
    ));
    assert_eq!(address.num_uses()?, 0);
    assert_eq!(floating.num_uses()?, 0);
    assert!(b.insert_block().is_empty()?);
    b.ret_void()?;
    module.verify_borrowed()
}

/// `GetElementPtrInst`'s constructor initialises
/// `ResultElementType(getIndexedType(PointeeType, IdxList))`, which is null
/// for an index sequence that does not walk into the source type; llvmkit has
/// no null type to store, so the erased builder rejects instead. Same shape as
/// `test/Assembler/getelementptr_vec_struct.ll`, whose vector struct index has
/// disagreeing lanes and so fails `StructType::indexValid`'s splat read.
#[test]
fn gep_erased_rejects_invalid_indices() -> Result<(), IrError> {
    let mut module = module_new!("gv")?;
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let vec_ptr_ty = VectorType::of(ptr_ty, lanes::<2>());
    let vec_i32_ty = VectorType::of(i32_ty, lanes::<2>());
    let void_ty = m.void_type();
    let s_ty = m.struct_type([i32_ty.as_type(), i32_ty.as_type()])?;
    let fn_ty = m.function_type(void_ty.as_type(), [vec_ptr_ty.as_type()])?;
    let f = key
        .globals()
        .add_function_dyn("gvbad", fn_ty, Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let five_nine = vec_i32_ty
        .const_vector(
            key.constants(),
            [i32_ty.const_int(5_i32), i32_ty.const_int(9_i32)],
        )?
        .as_erased();
    let zero_one = vec_i32_ty
        .const_vector(
            key.constants(),
            [i32_ty.const_int(0_i32), i32_ty.const_int(1_i32)],
        )?
        .as_erased();

    let b = IrBuilder::new_for::<Dyn>(&mut key).position_at_end(entry)?;

    let vector_base = m.resolve(f)?.param(0)?;
    let built = b.gep_erased(
        s_ty,
        vector_base,
        [five_nine, zero_one],
        GepNoWrapFlags::empty(),
        "w",
    );
    assert!(
        matches!(built, Err(IrError::GepInvalidIndices)),
        "got: {built:?}"
    );
    Ok(())
}
