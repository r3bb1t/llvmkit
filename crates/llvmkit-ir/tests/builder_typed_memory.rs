//! TypedPointerValue: Rust-side static pointee overlay on opaque `ptr`.
//! Example-locks (opaque pointers have no upstream typed analog); the IR
//! shape is anchored on the existing alloca/load/store fixtures and
//! `test/Assembler/getelementptr.ll`'s positive struct-GEP print form for
//! the field-GEP form (`getelementptr_struct.ll` is a negative fixture and
//! is not an accurate print-form anchor).

use llvmkit_ir::{
    Analyses, BodyEditor, BuilderError, DataLayout, DynBrand, FunctionView, GepNoWrapFlags,
    IrBuilder, IrError, IrResult, IrStruct, Linkage, Module, Ptr, address_space,
    inspect_then_patch, module_new, run_function_pass,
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
        let v = b.typed_load(slot, "v")?;
        b.ret(v.erase_nominal())?;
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

/// llvmkit-specific field projection over opaque pointers. The plain form
/// follows `test/Assembler/getelementptr.ll`. The explicit flags reproduce
/// `IRBuilder::CreateStructGEP` and the existing `builder_gep::struct_gep` port.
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
    let pc_ptr = b.field_gep(cpu.id(), CpuStateFields::PC, "pc.ptr")?;
    assert_eq!(pc_ptr.access_type(), m.i64_type().as_type());
    let explicit = b.field_gep_with_flags(
        cpu,
        CpuStateFields::PC,
        GepNoWrapFlags::inbounds() | GepNoWrapFlags::NUW,
        "pc.flags",
    )?;
    assert_eq!(explicit.access_type(), pc_ptr.access_type());
    let pc = b.typed_load(pc_ptr.id(), "pc")?;
    b.ret(pc.erase_nominal())?;
    let printed = format!("{m}");
    assert!(
        printed.contains("%pc.ptr = getelementptr %CpuState, ptr %cpu, i32 0, i32 1"),
        "got:\n{printed}"
    );
    assert!(
        printed
            .contains("%pc.flags = getelementptr inbounds nuw %CpuState, ptr %cpu, i32 0, i32 1"),
        "got:\n{printed}"
    );
    Ok(())
}

/// llvmkit-specific construction loop. The memory forms are anchored in
/// `llvm/test/Assembler/getelementptr.ll`. `IRBuilderBase::CreateAdd` in
/// `llvm/include/llvm/IR/IRBuilder.h` folds constants before insertion.
#[test]
fn unnamed_record_construction_retains_the_address_schema_across_a_rust_loop() -> IrResult<()> {
    #[derive(IrStruct)]
    struct Record {
        count: i32,
        offset: i64,
    }

    let host = Record {
        count: 3,
        offset: 0,
    };
    let mut module = Module::dynamic("record-loop")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<i64, (), _>("f", Linkage::External)?;
    let function = ir.resolve(function)?;
    let entry = function.append_basic_block(&mut layout, "entry")?;
    let b = function.builder(&mut layout).try_position_at_end(entry)?;
    let record = b.typed_alloca::<Record, _>("")?;
    let offset = b.field_gep(record.id(), RecordFields::OFFSET, "")?.id();
    b.typed_store(host.offset, offset)?;
    for _ in 0..host.count {
        let before = b.insert_block().instruction_count()?;
        let old = b.typed_load(offset, "")?;
        let next = b.int_add(old.erase_nominal(), 4i64, "")?;
        b.typed_store(next, offset)?;
        assert_eq!(b.insert_block().instruction_count()?, before + 3);
    }
    let result = b.typed_load(offset, "")?;
    b.ret(result.erase_nominal())?;
    let module = module.verify()?;
    assert_eq!(module.resolve(offset)?.access_type().to_string(), "i64");
    Ok(())
}

/// llvmkit-specific. A load's schema and availability compose with static
/// integer addition and its compatible store. The ordinary folder still
/// folds a literal pair and every non-folded iteration publishes immediately.
#[test]
fn protected_record_arithmetic_retains_schema_and_availability() -> IrResult<()> {
    let mut module = Module::dynamic("protected-record-arithmetic")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<i64, (), _>("f", Linkage::External)?;
    let f = ir.resolve(f)?;
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let mut b = f.builder(&mut layout).try_position_at_end(entry)?;
    let result = b.with_position(|emit| {
        let schema = emit.admit_alloca::<CpuState>()?;
        let record = emit.alloca(schema)?;
        let offset = emit.field_gep(record, CpuStateFields::PC)?;
        emit.store(0i64, offset)?;
        let count = ir.instruction_count()?;
        let increment = emit.int_add(1i64, 3i64, "")?;
        assert_eq!(ir.instruction_count()?, count);
        for _ in 0..3 {
            let before = ir.instruction_count()?;
            let old = emit.load(offset)?;
            let next = emit.int_add(old, increment, "")?;
            emit.store(next, offset)?;
            assert_eq!(ir.instruction_count()?, before + 3);
        }
        Ok(emit.load(offset)?.id())
    })?;
    b.ret(ir.resolve(result)?.erase_nominal())?;
    let module = module.verify()?;
    let text = module.to_string();
    assert!(text.contains("store i64 0, ptr %1"));
    assert!(text.contains("add i64 %2, 4"));
    Ok(())
}

/// llvmkit-specific. Emit a field GEP and use its schema and point evidence
/// directly, with the same IR as the ordinary field and load/store paths.
#[test]
fn protected_stack_field_preserves_the_access_schema_and_address_space() -> IrResult<()> {
    let mut module = Module::dynamic("stack-field")?;
    let mut key = module.layout_token();
    key.set_data_layout(DataLayout::parse("A5-i32:32-i64:64")?)?;
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<i32, (i32,), _>("f", Linkage::External)?;
    let f = ir.resolve(f)?;
    let (param,) = f.params();
    let entry = f.append_basic_block(&mut key, "entry")?;
    let mut b = f.builder(&mut key).try_position_at_end(entry)?;
    let (field, result) = b.with_position(|emit| {
        let schema = emit.admit_alloca::<CpuState>()?;
        let stack = emit.alloca(schema)?;
        assert_eq!(ir.instruction_count()?, 1);
        let field = emit.field_gep(stack, CpuStateFields::FLAGS)?;
        assert_eq!(ir.instruction_count()?, 2);
        let initial = emit
            .resolve(field.id())?
            .interpret_value(param.as_erased())?;
        let initial = emit.available_value(initial.id())?;
        emit.store(initial, field)?;
        let result = emit.load(field)?;
        for _ in 0..3 {
            emit.store(result, field)?;
        }
        Ok((field.id(), result.id()))
    })?;
    b.ret(ir.resolve(result)?.erase_nominal())?;
    let module = module.verify()?;
    let field = module.resolve(field)?;
    assert_eq!(
        field.as_pointer_value().ty().address_space(),
        address_space::<5>()
    );
    assert_eq!(field.access_type().to_string(), "i32");
    let text = module.to_string();
    assert!(text.contains("getelementptr %CpuState, ptr addrspace(5) %1, i32 0, i32 0"));
    assert!(text.contains("load i32, ptr addrspace(5) %2, align 4"));
    assert!(text.contains("store i32 %0, ptr addrspace(5) %2, align 4"));
    Ok(())
}

/// llvmkit-specific. An admitted address and a freshly emitted load carry
/// layout, owner and point evidence through ordinary Rust control flow.
#[test]
fn protected_record_load_and_store_reuse_address_and_value_admission() -> IrResult<()> {
    let mut module = Module::dynamic("protected-record")?;
    let foreign = Module::dynamic("other")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<i64, (), _>("f", Linkage::External)?;
    let f = ir.resolve(f)?;
    let entry = f.append_basic_block(&mut layout, "entry")?;
    let mut b = f.builder(&mut layout).try_position_at_end(entry)?;
    let record = b.with_position(|emit| {
        let schema = emit.admit_alloca::<CpuState>()?;
        let record = emit.alloca(schema)?;
        emit.alloca(schema)?;
        Ok(record.id())
    })?;
    assert_eq!(b.insert_block().instruction_count()?, 2);
    let field = b.field_gep(record, CpuStateFields::PC, "")?;
    b.typed_store(4i64, field)?;
    let initial = b.insert_block().instruction_count()?;
    let id = b.with_position(|emit| {
        let address = emit.admit_memory_address(field.id())?;
        let old = emit.load(address)?;
        assert!(matches!(
            foreign.resolve(old.id()),
            Err(IrError::ForeignValueId)
        ));
        for _ in 0..3 {
            emit.store(old, address)?;
        }
        assert_eq!(address.id(), field.id());
        Ok(old.id())
    })?;
    assert_eq!(b.insert_block().instruction_count()?, initial + 4);
    b.with_position(|emit| {
        let address = emit.admit_memory_address(field.id())?;
        let value = emit.available_value(id)?;
        emit.store(value, address)?;
        Ok(())
    })?;
    let result = ir.resolve(id)?.erase_nominal();
    b.ret(result)?;
    module.verify_borrowed()
}

/// llvmkit-specific admission of the target address-space rule exercised in
/// `test/Verifier/AMDGPU/alloca.ll`.
#[test]
fn protected_stack_checks_the_amdgpu_allocation_space_before_registration() -> IrResult<()> {
    let mut module = Module::dynamic("amdgpu-stack")?;
    let mut key = module.layout_token();
    key.set_target_triple("amdgcn-amd-amdhsa")?;
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let mut b = IrBuilder::at_end(&mut key, entry)?;
    let result = b.with_position(|emit| {
        let schema = emit.admit_alloca::<CpuState>()?;
        Ok(emit.alloca(schema)?.id())
    });
    assert!(matches!(
        result,
        Err(IrError::Builder(BuilderError::AmdgpuAllocaAddressSpace { got }))
            if got == address_space::<0>()
    ));
    assert!(ir.named_struct("CpuState").is_none());
    assert!(b.insert_block().is_empty()?);
    let entry = b.into_insert_block();

    key.set_data_layout(DataLayout::parse("A5")?)?;
    let mut b = IrBuilder::at_end(&mut key, entry)?;
    let record = b.with_position(|emit| {
        let schema = emit.admit_alloca::<CpuState>()?;
        Ok(emit.alloca(schema)?.id())
    })?;
    let pointer = ir.resolve(record)?.as_pointer_value();
    assert_eq!(pointer.ty().address_space(), address_space::<5>());
    b.ret_void()?;
    module.verify_borrowed()
}

/// llvmkit-specific. LLVM's swifterror store rule depends on the address,
/// so an independent swifterror value cannot grant an ordinary store proof.
#[test]
fn protected_store_refuses_a_swifterror_value_at_admission() -> IrResult<()> {
    let mut module = Module::dynamic("swifterror-store")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let f = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir.resolve(f)?.append_basic_block(&mut layout, "entry")?;
    let mut b = IrBuilder::at_end(&mut layout, entry)?;
    let addr = b.typed_alloca::<Ptr<0>, _>("")?;
    let swift = b
        .alloca_builder(ir.ptr_type_in::<0>())
        .swifterror()
        .build()?;
    let swift = b.resolve(swift)?;
    let value = addr.interpret_value(swift.as_erased())?.id();
    let before = b.insert_block().instruction_count()?;
    b.with_position(|emit| {
        assert!(matches!(
            emit.available_value(value),
            Err(IrError::Builder(BuilderError::SwiftErrorStoreValue))
        ));
        Ok(())
    })?;
    assert_eq!(b.insert_block().instruction_count()?, before);
    // The address-specific case remains possible through ordinary construction.
    b.store(swift, swift)?;
    b.ret_void()?;
    module.verify_borrowed()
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
