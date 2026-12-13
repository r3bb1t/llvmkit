//! TypedPointerValue: Rust-side static pointee overlay on opaque `ptr`.
//! Example-locks (opaque pointers have no upstream typed analog); the IR
//! shape is anchored on the existing alloca/load/store fixtures and
//! `test/Assembler/getelementptr.ll`'s positive struct-GEP print form for
//! the field-GEP form (`getelementptr_struct.ll` is a negative fixture and
//! is not an accurate print-form anchor).

use llvmkit_ir::{
    Analyses, BodyEditor, DynBrand, FunctionView, IrBuilder, IrError, IrResult, IrStruct, Linkage,
    Module, inspect_then_patch, module_new, run_function_pass,
};

#[derive(IrStruct)]
struct CpuState {
    flags: i32,
    pc: i64,
}

/// Example-lock: no upstream typed-pointer-overlay test exists (opaque
/// pointers carry no compile-time pointee in C++ IRBuilder either).
/// Asserts the D3 requirement directly -- the typed `alloca`/`store`/
/// `load` overlay must print byte-identical IR to the erased path
/// (`alloca` + `store` + `int_load`), anchored on the
/// same alloca/load/store forms as `tests/medium_builder_int.rs`. A `u32`
/// pointee is the control for the layout route: it must allocate the same
/// `i32` slot the erased path names.
#[test]
fn typed_alloca_load_store_round_trip_prints_identically_to_erased() -> IrResult<()> {
    let typed = {
        let mut module = module_new!("m")?;
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = m.resolve(f)?.builder(&mut key).position_at_end(entry)?;
        let (x,) = m.resolve(f)?.params();
        let slot = b.typed_alloca::<i32, _>("slot")?;
        // A `u32` pointee has the signless `i32` layout: the same slot type,
        // and it stores the same `i32` value.
        let unsigned = b.typed_alloca::<u32, _>("unsigned")?;
        b.typed_store(x, slot)?;
        b.typed_store(x, unsigned)?;
        let v = b.typed_load(slot, "v")?; // IntValue<'_, i32, _> -- no try_into
        b.ret(v)?;
        format!("{m}")
    };
    let erased = {
        let mut module = module_new!("m")?;
        let mut key = module.layout_token();
        let m = key.module();
        let f = key
            .globals()
            .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
        let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
        let b = m.resolve(f)?.builder(&mut key).position_at_end(entry)?;
        let (x,) = m.resolve(f)?.params();
        let slot = b.alloca(m.i32_type(), "slot")?;
        let unsigned = b.alloca(m.i32_type(), "unsigned")?;
        b.store(x, slot)?;
        b.store(x, unsigned)?;
        let v = b.int_load::<i32, _, _>(slot, "v")?;
        b.ret(v)?;
        format!("{m}")
    };
    assert_eq!(typed, erased, "typed overlay must not change printed IR");
    Ok(())
}

/// Example-lock: `field_gep::<S, I>` is llvmkit-specific compile-time
/// field projection over opaque pointers (LLVM's own `IrBuilder` narrows
/// `CreateStructGEP`'s result type only at runtime). Print form is anchored
/// on `test/Assembler/getelementptr.ll`'s positive struct-GEP print form,
/// shared with `tests/builder_gep.rs::struct_gep`'s exact `getelementptr
/// inbounds nuw %S, ptr %x, i32 0, i32 N` form (the `nuw` flag matches
/// `IRBuilder::CreateStructGEP` in `IRBuilder.h`, which passes
/// `GEPNoWrapFlags::inBounds() | GEPNoWrapFlags::noUnsignedWrap()`).
#[test]
fn field_gep_projects_field_type_at_compile_time() -> IrResult<()> {
    // `#[derive(IrStruct)]` is dual-purpose (Rust data + IR schema, see
    // `tests/derived_struct_schema.rs`); read both fields once so the
    // Rust-side struct is not flagged dead code by the derive's own
    // schema-only usage below.
    let cpu_state = CpuState { flags: 0, pc: 0 };
    assert_eq!(cpu_state.flags, 0);
    assert_eq!(cpu_state.pc, 0);

    let mut module = module_new!("m")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<i64, (), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = m.resolve(f)?.builder(&mut key).position_at_end(entry)?;
    let cpu = b.typed_alloca::<CpuState, _>("cpu")?;
    let pc_ptr = b.field_gep::<CpuState, _, 1, _>(cpu, "pc.ptr")?; // TypedPointerValue<i64, SpaceDyn>
    let pc = b.typed_load(pc_ptr, "pc")?; // IntValue<'_, i64, _>
    b.ret(pc)?;
    let printed = format!("{m}");
    assert!(
        printed.contains("getelementptr inbounds nuw %CpuState, ptr %cpu, i32 0, i32 1"),
        "got:\n{printed}"
    );
    Ok(())
}

/// llvmkit-specific. IRBuilderBase::CreateAlloca takes an existing type.
/// A function pass may use it, but cannot run StructType::setBodyOrError
/// on a module declaration as a side effect of allocating a local slot.
#[test]
fn pass_builder_uses_registered_layouts_without_defining_types() -> IrResult<()> {
    #[derive(Clone, Copy)]
    enum Layout {
        Defined,
        Opaque,
        Absent,
    }

    fn allocate(editor: &mut BodyEditor<'_, DynBrand>, registered: bool) -> IrResult<()> {
        let block = editor
            .function()
            .entry_block()
            .expect("coherent function body")
            .expect("definition");
        let anchor = block.placed_instructions()?.last().expect("terminator");
        if registered {
            editor
                .builder_before(anchor)?
                .typed_alloca::<CpuState, _>("cpu")?;
        } else {
            let before = editor.module().to_string();
            assert!(matches!(
                editor
                    .builder_before(anchor)?
                    .typed_alloca::<CpuState, _>("cpu"),
                Err(IrError::SchemaDefinitionRequiresLayout { name: "CpuState" })
            ));
            assert_eq!(editor.module().to_string(), before);
            assert!(!editor.is_dirty());
        }
        editor
            .builder_before(anchor)?
            .typed_alloca::<i32, _>("word")?;
        Ok(())
    }

    for layout in [Layout::Defined, Layout::Opaque, Layout::Absent] {
        let mut module = Module::dynamic("function-schema")?;
        let mut key = module.layout_token();
        match layout {
            Layout::Defined => {
                key.types().get_or_insert_struct_of::<CpuState>()?;
            }
            Layout::Opaque => {
                key.types().opaque_struct("CpuState")?;
            }
            Layout::Absent => {}
        }
        let function = key
            .globals()
            .add_typed_function::<(), (), _>("f", Linkage::External)?;
        let entry = key
            .module()
            .resolve(function)?
            .append_basic_block(&mut key, "entry")?;
        IrBuilder::at_end(&mut key, entry)?.ret_void()?;
        let registered = matches!(layout, Layout::Defined);
        let pass = inspect_then_patch(
            move |_: FunctionView<'_, DynBrand>| Some(registered),
            allocate,
        );
        let output = run_function_pass(
            pass,
            module.verify()?,
            function.as_function(),
            &mut Analyses::new(),
        )?;
        let text = output.verify()?.to_string();
        assert!(text.contains("%word = alloca i32"), "{text}");
        assert_eq!(
            text.contains("%cpu = alloca %CpuState"),
            registered,
            "{text}"
        );
        match layout {
            Layout::Defined => assert!(text.contains("%CpuState = type { i32, i64 }"), "{text}"),
            Layout::Opaque => assert!(text.contains("%CpuState = type opaque"), "{text}"),
            Layout::Absent => assert!(!text.contains("%CpuState"), "{text}"),
        }
    }
    Ok(())
}
