//! Pointers carry their LLVM address space in their Rust type: `Space<N>` when
//! the call fixes it, `SpaceDyn` when only run-time data knows it.
//!
//! The tests named `upstream_*` are ports: `TEST(GlobalTest, CreateAddressSpace)`
//! from `unittests/IR/ValueTest.cpp` and `TEST_F(IRBuilderTest,
//! CreateGlobalString)` from `unittests/IR/IRBuilderTest.cpp`. Each other test
//! pins a Rust type-level marker, which upstream cannot have (an LLVM
//! `PointerType *` carries its address space only at run time), or a routine
//! upstream does not test, so each says it is llvmkit-specific. The run-time
//! address-space behaviour of the same builders is pinned by ported tests:
//! `builder_cast_ptr_int.rs` (`TEST(InstructionsTest, CastInst)`),
//! `builder_gep.rs` (`TEST(InstructionsTest, GEPIndices)`),
//! `intrinsic_declarations.rs` (`TEST_F(IntrinsicsTest,
//! OverloadedIntrinsicAddressSpace)`), `data_layout_round_trip.rs`
//! (`TEST(DataLayoutTest, GlobalsAddressSpace)`) and the corpus's
//! `test/Assembler/2007-12-11-AddressSpaces.ll`.

use llvmkit_ir::{
    AddressSpace, Align, ConstantIntValue, ConstantPointerNull, DataLayout, Dyn, InstructionKind,
    InstructionView, IntDyn, IntPredicate, IntValue, IntrinsicId, IrBuilder, IrError, IrStruct,
    Linkage, MaybeAlign, Module, NoFolder, PointeeAssertion, PointerPhiInstId, PointerType,
    PointerValue, PointerValueId, PointerVariable, Ptr, Space, SpaceDyn, SsaBuilder, SsaState,
    TypedPointerValue, TypedPointerValueId, UnnamedAddr, address_space, module_new,
};

/// Port of `unittests/IR/ValueTest.cpp::TEST(GlobalTest, CreateAddressSpace)`.
/// `Value::MaximumAlignment` is written out; llvmkit has no constant for it.
#[test]
fn upstream_global_create_address_space() {
    let mut module = Module::dynamic("TestModule").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let int8_ty = m.i8_type();
    let int32_ty = m.i32_type();

    let dummy0 = key
        .globals()
        .global_builder("dummy", int32_ty)
        .constant()
        .linkage(Linkage::External)
        .initializer(int32_ty.const_all_ones())
        .address_space(address_space::<1>())
        .build()
        .expect("a fresh name");

    let k_max_alignment = Align::new(1 << 32).expect("a power of two");
    assert_eq!(k_max_alignment.value(), 4_294_967_296);
    key.globals()
        .edit_global(dummy0)
        .expect("global")
        .set_align(MaybeAlign::new(k_max_alignment))
        .expect("set alignment");
    assert_eq!(
        m.resolve(dummy0).expect("live ID").align(),
        MaybeAlign::new(k_max_alignment)
    );

    // Make sure the address space isn't dropped when returning this.
    let dummy1 = key
        .globals()
        .get_or_insert_global("dummy", int32_ty)
        .expect("`dummy` is a global");
    assert_eq!(dummy0, dummy1);
    assert_eq!(m.resolve(dummy1).expect("live ID").ty().address_space(), 1);

    // This one requires a bitcast, but the address space must also stay the
    // same.
    let dummy_cast0 = key
        .globals()
        .global_builder("dummy_cast", int32_ty)
        .constant()
        .linkage(Linkage::External)
        .initializer(int32_ty.const_all_ones())
        .address_space(address_space::<1>())
        .build()
        .expect("a fresh name");

    // Make sure the address space isn't dropped when returning this.
    let dummy_cast1 = key
        .globals()
        .get_or_insert_global("dummy_cast", int8_ty)
        .expect("`dummy_cast` is a global");
    assert_eq!(dummy_cast0, dummy_cast1);
    assert_eq!(
        m.resolve(dummy_cast1)
            .expect("live ID")
            .ty()
            .address_space(),
        1
    );
}

/// `Module::getOrInsertGlobal`'s other arm: no global holds the name, so one
/// is declared, external and without an initializer, in the data layout's
/// default globals address space. A foreign type is refused either way, and a
/// function holding the name is refused where upstream would unique the new
/// global's name. llvmkit-specific (rule anchor): upstream's test reaches only
/// the found arm.
#[test]
fn a_missing_global_is_declared_in_the_default_globals_address_space() {
    let mut module = Module::dynamic("spaces").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    key.set_data_layout(DataLayout::parse("G5").expect("a valid layout"))
        .expect("publish directive");
    let int32_ty = m.i32_type();

    let declared = key
        .globals()
        .get_or_insert_global("declared", int32_ty)
        .expect("a fresh name");
    let view = m.resolve(declared).expect("live ID");
    assert_eq!(view.ty().address_space(), 5);
    assert_eq!(view.value_type(), int32_ty.as_type());
    assert!(matches!(view.initializer(), Ok(None)));
    assert_eq!(view.linkage(), Linkage::External);
    assert!(!view.is_constant());

    let foreign = Module::dynamic("foreign").expect("create test module");
    let foreign_ty = foreign.i32_type();
    assert!(matches!(
        key.globals().get_or_insert_global("declared", foreign_ty),
        Err(IrError::ForeignType)
    ));

    let signature = m
        .function_type_no_parameters(m.void_type())
        .expect("a valid signature");
    key.globals()
        .add_function_dyn("function", signature, Linkage::External)
        .expect("a fresh name");
    assert!(matches!(
        key.globals().get_or_insert_global("function", int32_ty),
        Err(IrError::DuplicateGlobalName { .. })
    ));
}

/// Port of `unittests/IR/IRBuilderTest.cpp::TEST_F(IRBuilderTest,
/// CreateGlobalString)`. `AddressSpace::DEFAULT` is the `0` upstream's default
/// argument supplies for `String1a`.
#[test]
fn upstream_ir_builder_create_global_string() {
    let mut module = Module::dynamic("MyModule").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let signature = m
        .function_type_no_parameters(m.void_type())
        .expect("a valid signature");
    let f = key
        .globals()
        .add_function_dyn("", signature, Linkage::External)
        .expect("an unnamed function");
    let bb = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "")
        .expect("append block");
    let mut builder = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(bb)
        .expect("the block is the builder's module's");

    let string1a = builder
        .global_string("TestString", "String1a", AddressSpace::DEFAULT)
        .expect("a fresh name");
    let string1b = builder
        .global_string("TestString", "String1b", address_space::<0>())
        .expect("a fresh name");
    let string2 = builder
        .global_string("TestString", "String2", address_space::<1>())
        .expect("a fresh name");
    let string3 = builder
        .global_string("TestString", "String3", address_space::<2>())
        .expect("a fresh name");

    assert_eq!(
        m.resolve(string1a).expect("live ID").ty().address_space(),
        0
    );
    assert_eq!(
        m.resolve(string1b).expect("live ID").ty().address_space(),
        0
    );
    assert_eq!(m.resolve(string2).expect("live ID").ty().address_space(), 1);
    assert_eq!(m.resolve(string3).expect("live ID").ty().address_space(), 2);
}

/// `IRBuilderBase::CreateGlobalString`'s other effects: a private constant
/// `[N x i8]` holding the bytes and a NUL, `unnamed_addr`, aligned as the data
/// layout prefers `i8`. llvmkit-specific (rule anchor): upstream's test reads
/// only the address space.
#[test]
fn a_global_string_is_a_private_constant_byte_array() {
    let mut module = Module::dynamic("spaces").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let signature = m
        .function_type_no_parameters(m.void_type())
        .expect("a valid signature");
    let f = key
        .globals()
        .add_function_dyn("f", signature, Linkage::External)
        .expect("a fresh name");
    let bb = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "")
        .expect("append block");
    let mut builder = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(bb)
        .expect("the block is the builder's module's");

    let string = builder
        .global_string("Hi", "s", AddressSpace::DEFAULT)
        .expect("a fresh name");
    let view = m.resolve(string).expect("live ID");
    assert!(view.is_constant());
    assert_eq!(view.linkage(), Linkage::Private);
    assert_eq!(view.unnamed_addr(), UnnamedAddr::Global);
    assert_eq!(view.value_type().to_string(), "[3 x i8]");
    assert!(
        m.to_string()
            .contains("@s = private unnamed_addr constant [3 x i8] c\"Hi\\00\", align 1"),
        "{m}"
    );
}

/// A function with no address space given takes the data layout's program
/// address space, through every route that declares one, and an explicit one
/// wins. Mirrors `Function::Create(Ty, Linkage, N, M)` and
/// `Module::getOrInsertFunction`. llvmkit-specific regression (rule anchor):
/// these took address space 0, so a `P<n>` module's functions disagreed with
/// the parser's; `rg -n "P[0-9]" llvm/unittests/IR` finds no upstream test of
/// the default.
#[test]
fn a_function_defaults_to_the_program_address_space() {
    let mut m_owner = Module::dynamic("spaces").expect("create test module");
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    m_layout
        .set_data_layout(DataLayout::parse("P7").expect("a valid layout"))
        .expect("publish directive");
    let signature = m
        .function_type_no_parameters(m.void_type())
        .expect("a valid signature");

    let added = m_layout
        .globals()
        .add_function_dyn("added", signature, Linkage::External)
        .expect("a fresh name");
    assert_eq!(m.resolve(added).expect("live ID").address_space(), 7);

    let built = m_layout
        .globals()
        .function_builder::<Dyn, _>("built", signature)
        .build()
        .expect("a fresh name");
    assert_eq!(m.resolve(built).expect("live ID").address_space(), 7);

    let explicit = m_layout
        .globals()
        .function_builder::<Dyn, _>("explicit", signature)
        .address_space(AddressSpace::DEFAULT)
        .build()
        .expect("a fresh name");
    assert_eq!(m.resolve(explicit).expect("live ID").address_space(), 0);

    let declared = m_layout
        .globals()
        .get_or_insert_intrinsic_declaration_by_id(IntrinsicId::TRAP, [])
        .expect("`llvm.trap` is not overloaded");
    assert_eq!(m.resolve(declared).expect("live ID").address_space(), 7);
}

/// `ptr_type_in::<N>()` names its address space in its type; `ptr_type(n)`,
/// whose space is a run-time number, is `SpaceDyn`. Both answer the same
/// run-time address space. llvmkit-specific (D3).
#[test]
fn a_typed_pointer_type_carries_its_address_space() {
    let m = Module::dynamic("spaces").expect("create test module");
    let p: PointerType<'_, Space<3>, _> = m.ptr_type_in::<3>();
    assert_eq!(p.address_space(), 3);
    assert_eq!(p.to_string(), "ptr addrspace(3)");
    let q: PointerType<'_, SpaceDyn, _> = m.ptr_type(address_space::<3>());
    assert_eq!(q.address_space(), 3);
}

/// An address space is 24 bits, and [`AddressSpace`] holds no more:
/// `Type::setSubclassData` (`include/llvm/IR/Type.h`) asserts that a pointer's
/// fits, and `LLParser::parseOptionalAddrSpace` refuses anything wider. So
/// every route that names an address space takes, returns or yields one. The two
/// commands in the module docs of `addr_space.rs` check that, and both print
/// nothing, measured on top of `de3f63c`. llvmkit-specific regression (D10):
/// `ptr_type(1 << 24)` built `ptr addrspace(16777216)`, which no parser reads back.
/// The largest space is the positive control.
#[test]
fn an_address_space_holds_24_bits() {
    assert_eq!(AddressSpace::new(0xFF_FFFF), Some(AddressSpace::MAX));
    assert_eq!(AddressSpace::new(1 << 24), None);
    assert_eq!(AddressSpace::new(u32::MAX), None);
    assert_eq!(AddressSpace::default(), AddressSpace::DEFAULT);
    assert_eq!(address_space::<7>().get(), 7);
    assert_eq!(address_space::<7>().to_string(), "7");
    assert_eq!(u32::from(address_space::<7>()), 7);

    let m = Module::dynamic("spaces").expect("create test module");
    assert_eq!(
        m.ptr_type(AddressSpace::MAX).to_string(),
        "ptr addrspace(16777215)"
    );
}

/// Narrowing a `SpaceDyn` pointer to `Space<N>` checks the run-time address
/// space and refuses another one with `IrError::AddressSpaceMismatch`, and
/// `as_dyn` erases the marker back to the same pointer, on the handle and on
/// its id. llvmkit-specific (D3): the two doors between the tiers.
#[test]
fn narrowing_a_dyn_pointer_checks_its_address_space() -> Result<(), IrError> {
    let mut m_owner = Module::dynamic("spaces")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let fn_ty = m.function_type(m.void_type(), [m.ptr_type_in::<1>().as_type()])?;
    let f = m_layout
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let arg: PointerValue<'_, SpaceDyn, _> = m.resolve(f)?.param(0)?.try_into()?;
    let one: Result<PointerValue<'_, Space<1>, _>, IrError> = PointerValue::try_from(arg);
    assert!(one.is_ok(), "{one:?}");
    let zero: Result<PointerValue<'_, Space<0>, _>, IrError> = PointerValue::try_from(arg);
    assert_eq!(
        zero.err(),
        Some(IrError::AddressSpaceMismatch {
            expected: AddressSpace::DEFAULT,
            got: address_space::<1>(),
        })
    );
    let one = one?;
    let erased: PointerValue<'_, SpaceDyn, _> = one.as_dyn();
    assert_eq!(erased, arg);
    let erased_id: PointerValueId<SpaceDyn, _> = one.id().as_dyn();
    assert_eq!(erased_id, arg.id());
    Ok(())
}

/// A pointer in a non-zero address space keeps it, in its type, through GEP,
/// `select`, a pointer phi of that address space and `addrspacecast` (the
/// plan's Review Focus 2). llvmkit-specific (D4): result types reflect operand
/// types.
#[test]
fn gep_select_phi_and_casts_keep_their_address_space() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function_of::<fn(Ptr<3>, Ptr<3>, bool) -> Ptr<5>, _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (p, q, c): (
        PointerValue<'_, Space<3>, _>,
        PointerValue<'_, Space<3>, _>,
        _,
    ) = m.resolve(f)?.params();
    let no_indices: [ConstantIntValue<'_, IntDyn, _>; 0] = [];
    let g: PointerValueId<Space<3>, _> = b.gep(m.i8_type(), p, no_indices, "g")?;
    let s: PointerValueId<Space<3>, _> = b.select(c, b.resolve(g)?, q, "s")?;
    let phi: PointerPhiInstId<Space<3>, _> =
        b.pointer_phi_in_addrspace(m.ptr_type_in::<3>(), "phi")?;
    let _: PointerValue<'_, Space<3>, _> = b.resolve(phi)?.as_pointer_value();
    let r: PointerValueId<Space<5>, _> = b.addrspace_cast(s, m.ptr_type_in::<5>(), "r")?;
    b.ret(r)?;
    let text = format!("{m}");
    for line in [
        "%g = getelementptr i8, ptr addrspace(3) %0",
        "%s = select i1 %2, ptr addrspace(3) %g, ptr addrspace(3) %1",
        "%phi = phi ptr addrspace(3)",
        "%r = addrspacecast ptr addrspace(3) %s to ptr addrspace(5)",
    ] {
        assert!(text.contains(line), "missing `{line}` in:\n{text}");
    }
    Ok(())
}

/// The default alloca takes the DataLayout's alloca address space, a run-time
/// fact, so its pointer is `SpaceDyn`; `alloca_in::<N>` names the space.
/// llvmkit-specific (D3).
#[test]
fn a_typed_alloca_is_in_its_space_and_the_default_is_dyn() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function_of::<fn(), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let d: PointerValueId<SpaceDyn, _> = b.alloca(m.i32_type(), "d")?;
    let a: PointerValueId<Space<0>, _> = b.alloca_in::<0, _, _>(m.i32_type(), "a")?;
    assert_eq!(b.resolve(d)?.ty().address_space(), 0);
    assert_eq!(b.resolve(a)?.ty().address_space(), 0);
    Ok(())
}

/// `pointer_load` loads a `ptr` — address space 0 — and says so in its type;
/// `pointer_load_in::<N>` loads a `ptr addrspace(N)`. llvmkit-specific (D4).
#[test]
fn pointer_load_names_the_space_it_loads() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function_of::<fn(), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let slot = b.alloca_in::<0, _, _>(m.ptr_type_in::<0>(), "slot")?;
    let p: PointerValueId<Space<0>, _> = b.pointer_load(slot, "p")?;
    let q: PointerValueId<Space<1>, _> = b.pointer_load_in::<1, _, _>(slot, "q")?;
    let r: PointerValueId<Space<0>, _> = b.load_from(slot).pointer("r")?;
    let _ = (p, q, r);
    let text = format!("{m}");
    assert!(text.contains("%p = load ptr, ptr %slot"), "{text}");
    assert!(text.contains("%r = load ptr, ptr %slot"), "{text}");
    assert!(
        text.contains("%q = load ptr addrspace(1), ptr %slot"),
        "{text}"
    );
    Ok(())
}

/// `AssemblyWriter` prints an operand with its `GV->getType()`, which for a
/// function is a pointer in the function's own address space, so a `P1` module
/// spells `ptr addrspace(1) @f` inside a constant expression. llvmkit printed
/// `ptr @f`, which the type of the expression then contradicted.
/// llvmkit-specific (rule anchor): the shape is
/// `Globals::as_aggregate_ptr`'s, which has no upstream counterpart.
#[test]
fn a_function_operand_prints_its_address_space() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    key.set_data_layout(DataLayout::parse("P1").expect("a valid layout"))?;
    let fn_ty = m.function_type_no_parameters(m.void_type().as_type())?;
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)?;
    let pointer = key
        .globals()
        .as_aggregate_ptr(f, m.resolve(f)?.address_space())?;
    key.globals().add_global_constant("p", pointer)?;
    let text = format!("{m}");
    assert!(
        text.contains("getelementptr inbounds (i8, ptr addrspace(1) @f, i64 0)"),
        "{text}"
    );
    Ok(())
}

/// `CmpInst`'s constructor asserts its operands have one type (`AssertOK`,
/// `lib/IR/Instructions.cpp`). The marker enforces that for two `Space<N>`
/// pointers, and two `SpaceDyn` pointers are only known at run time, so
/// `pointer_cmp` refuses them as `select` refuses its arms, and an `icmp` no
/// parser reads back is never built. llvmkit-specific (D10). The same space is
/// the positive control.
#[test]
fn a_pointer_compare_refuses_two_address_spaces() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let near = m
        .resolve(b.alloca_in::<0, _, _>(m.i32_type(), "near")?)?
        .as_dyn();
    let far = m
        .resolve(b.alloca_in::<1, _, _>(m.i32_type(), "far")?)?
        .as_dyn();
    let Err(IrError::TypeIdentityMismatch { expected, got }) = b
        .pointer_cmp(IntPredicate::Eq, near, far, "same")
        .map(|_| ())
    else {
        panic!("`ptr` and `ptr addrspace(1)` compare as two types");
    };
    assert_eq!(expected.spelling(), "ptr");
    assert_eq!(got.spelling(), "ptr addrspace(1)");
    assert_eq!(b.insert_block().instruction_count()?, 2);

    b.pointer_cmp(IntPredicate::Eq, near, near, "same")?;
    b.ret_void()?;
    Ok(())
}

/// `Ptr` is address space 0 and `Ptr<N>` address space `N`, in a typed
/// signature and in the checks that read one back, a return type's and a
/// parameter's, which require the space exactly (the return's accepted any
/// before). llvmkit-specific (D4).
#[test]
fn ptr_means_address_space_zero() -> Result<(), IrError> {
    let mut m_owner = module_new!("spaces")?;
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    m_layout
        .globals()
        .add_typed_function_of::<fn(Ptr) -> Ptr, _>("zero", Linkage::External)?;
    m_layout
        .globals()
        .add_typed_function_of::<fn(Ptr<1>), _>("one", Linkage::External)?;
    let text = format!("{m}");
    assert!(text.contains("declare ptr @zero(ptr %0)"), "{text}");
    assert!(
        text.contains("declare void @one(ptr addrspace(1) %0)"),
        "{text}"
    );

    let fn_ty = m.function_type_no_parameters(m.ptr_type_in::<1>().as_type())?;
    m_layout
        .globals()
        .add_function_dyn("ret_one", fn_ty, Linkage::External)?;
    assert!(m.function::<Ptr>("ret_one").is_err());
    assert!(m.function::<Ptr<1>>("ret_one")?.is_some());

    let fn_ty = m.function_type(m.void_type(), [m.ptr_type_in::<1>().as_type()])?;
    m_layout
        .globals()
        .add_function_dyn("take_one", fn_ty, Linkage::External)?;
    let take_one = m.function::<()>("take_one")?.expect("declared above");
    assert_eq!(
        m.resolve(take_one)?
            .with_typed_signature::<fn(Ptr)>()
            .map(|_| ()),
        Err(IrError::AddressSpaceMismatch {
            expected: AddressSpace::DEFAULT,
            got: address_space::<1>(),
        })
    );
    assert!(
        m.resolve(take_one)?
            .with_typed_signature::<fn(Ptr<1>)>()
            .is_ok()
    );
    Ok(())
}

/// A cast's result is in its destination type's address space: `int_to_ptr`
/// to `ptr_type_in::<2>()` is `Space<2>`, and `pointer_cast` to `ptr_type(3)`
/// — a run-time space — is `SpaceDyn`. llvmkit-specific (D4).
#[test]
fn casts_take_the_destination_types_address_space() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function_of::<fn(i64), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (x,) = m.resolve(f)?.params();
    let p: PointerValueId<Space<2>, _> =
        b.int_to_ptr::<i64, _, _, _>(x, m.ptr_type_in::<2>(), "p")?;
    let q: PointerValueId<SpaceDyn, _> =
        b.pointer_cast(p, m.ptr_type(address_space::<3>()), "q")?;
    let _ = q;
    let text = format!("{m}");
    for line in [
        "%p = inttoptr i64 %0 to ptr addrspace(2)",
        "%q = addrspacecast ptr addrspace(2) %p to ptr addrspace(3)",
    ] {
        assert!(text.contains(line), "missing `{line}` in:\n{text}");
    }
    Ok(())
}

/// A call to a `Ptr<N>`-returning callee yields a `Space<N>` pointer, from
/// the typed `call`'s result and from `call_dyn`'s `return_pointer_value`
/// alike, and a `Ptr<N>` parameter is `Space<N>`. llvmkit-specific (D4).
#[test]
fn a_ptr_call_result_is_in_the_callees_address_space() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let callee = key
        .globals()
        .add_typed_function_of::<fn(Ptr<1>) -> Ptr<1>, _>("id1", Linkage::External)?;
    let f = key
        .globals()
        .add_typed_function_of::<fn(Ptr<1>), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (p,): (PointerValue<'_, Space<1>, _>,) = m.resolve(f)?.params();
    let call = b.call(callee, (p,), "r")?;
    let r: PointerValue<'_, Space<1>, _> = b.resolve(call)?.result();
    let erased_call = b.call_dyn(callee.as_function(), [r.as_erased()], "s")?;
    let s: PointerValue<'_, Space<1>, _> = b.resolve(erased_call)?.return_pointer_value();
    let _ = s;
    let text = format!("{m}");
    for line in [
        "%r = call ptr addrspace(1) @id1(ptr addrspace(1) %0)",
        "%s = call ptr addrspace(1) @id1(ptr addrspace(1) %r)",
    ] {
        assert!(text.contains(line), "missing `{line}` in:\n{text}");
    }
    Ok(())
}

/// A `null` constant is in the address space of the pointer type it is made
/// from: `Space<4>` from `ptr_type_in::<4>()`, `SpaceDyn` from `ptr_type(4)`.
/// llvmkit-specific (D3).
#[test]
fn a_null_constant_is_in_its_types_address_space() {
    let m = Module::dynamic("spaces").expect("create test module");
    let typed: ConstantPointerNull<'_, Space<4>, _> = m.ptr_type_in::<4>().const_null();
    let dynamic: ConstantPointerNull<'_, SpaceDyn, _> =
        m.ptr_type(address_space::<4>()).const_null();
    assert_eq!(typed.as_erased(), dynamic.as_erased());
    assert_eq!(typed.as_erased().to_string(), "ptr addrspace(4) null");
}

/// An instruction's pointer operand, read back through its accessor, is
/// `SpaceDyn` — the instruction stores no marker — and still answers the
/// operand's run-time address space. llvmkit-specific (D3).
#[test]
fn an_instruction_accessor_reads_a_dyn_pointer() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function_of::<fn(Ptr<3>), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (p,): (PointerValue<'_, Space<3>, _>,) = m.resolve(f)?.params();
    let loaded = b.load(m.i32_type().as_type(), p, "v")?;
    let view = InstructionView::try_from(b.resolve(loaded)?)?;
    let Some(InstructionKind::Load(load)) = view.kind() else {
        panic!("expected a load instruction");
    };
    let read_back: PointerValue<'_, SpaceDyn, _> = load.pointer();
    assert_eq!(read_back.as_erased(), p.as_erased());
    assert_eq!(read_back.ty().address_space(), 3);
    Ok(())
}

/// A pointer variable keeps the address space it was declared in: the
/// default declaration is `Space<0>`, one from `ptr_type_in::<2>()` is
/// `Space<2>`, and a use reads the variable back in that space.
/// llvmkit-specific (D3).
#[test]
fn a_pointer_variable_keeps_its_address_space() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let typed = key
        .globals()
        .add_typed_function::<(), (Ptr<2>,), _>("f", Linkage::External)?;
    let f = typed.as_function();
    let mut state = SsaState::for_function(m, m.resolve(f)?)?;
    let mut b = SsaBuilder::for_function(&mut key, m.resolve(f)?, &mut state)?;
    let entry = b.create_block("entry")?;
    let zero: PointerVariable<Space<0>, _> = b.declare_pointer_var("zero");
    let two: PointerVariable<Space<2>, _> =
        b.declare_pointer_var_in_addrspace(m.ptr_type_in::<2>(), "two")?;
    b.switch_to_block(entry)?;
    let (p,): (PointerValue<'_, Space<2>, _>,) = m.resolve(typed)?.params();
    b.def_pointer_var(two, p)?;
    let read: PointerValue<'_, Space<2>, _> = b.use_pointer_var(two)?;
    assert_eq!(read.as_erased(), p.as_erased());
    let _ = zero;
    Ok(())
}

/// `with_pointee` records a caller assertion in `Space<3>`. The address
/// admitted by `element_gep` keeps that space through ID resolution.
/// `typed_alloca` takes the DataLayout's alloca space as `SpaceDyn`.
/// llvmkit-specific (D3).
#[test]
fn a_typed_pointer_keeps_its_address_space() -> Result<(), IrError> {
    let mut module = module_new!("spaces")?;
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function_of::<fn(Ptr<3>), _>("f", Linkage::External)?;
    let entry = m.resolve(f)?.append_basic_block(&mut key, "entry")?;
    let b = IrBuilder::with_folder(&mut key, NoFolder).position_at_end(entry)?;
    let (p,): (PointerValue<'_, Space<3>, _>,) = m.resolve(f)?.params();
    let asserted: PointeeAssertion<'_, i32, Space<3>, _> = p.with_pointee::<i32>();
    assert_eq!(asserted.as_pointer_value(), p);
    let next: TypedPointerValue<'_, i32, Space<3>, _> =
        b.element_gep::<i32, _, i32, _, _>(asserted, 1_i32, "next")?;
    let id: TypedPointerValueId<i32, Space<3>, _> = next.id();
    let resolved: TypedPointerValue<'_, i32, Space<3>, _> = m.resolve(id)?;
    assert_eq!(resolved.as_pointer_value(), next.as_pointer_value());
    assert_eq!(resolved.access_type(), m.i32_type().as_type());
    let _: IntValue<'_, i32, _> = b.typed_load(resolved, "v")?.erase_nominal();
    let slot: TypedPointerValue<'_, i32, SpaceDyn, _> = b.typed_alloca::<i32, _>("slot")?;
    assert_eq!(slot.access_type(), m.i32_type().as_type());
    let text = format!("{m}");
    for line in [
        "%next = getelementptr i32, ptr addrspace(3) %0, i32 1",
        "%v = load i32, ptr addrspace(3) %next",
    ] {
        assert!(text.contains(line), "missing `{line}` in:\n{text}");
    }
    Ok(())
}

/// A derived struct's `Ptr<N>` field is a `ptr addrspace(N)` member, and a
/// plain `Ptr` field is `ptr`; the struct is Rust data too, built with
/// `Ptr::null`. llvmkit-specific (D4): the field type is the marker's
/// `IrField` impl.
#[test]
fn a_ptr_field_is_in_its_address_space() -> Result<(), IrError> {
    #[derive(IrStruct)]
    struct Spaced {
        near: Ptr,
        far: Ptr<1>,
    }

    let rust_value = Spaced {
        near: Ptr::null(),
        far: Ptr::null(),
    };
    assert!(rust_value.near.as_ptr().is_null() && rust_value.far.as_ptr().is_null());

    let mut m_owner = module_new!("spaces")?;
    let mut m_key = m_owner.layout_token();
    let m = m_key.module();
    let _ = m_key.types().get_or_insert_struct_of::<Spaced>()?;
    let text = format!("{m}");
    assert!(
        text.contains("%Spaced = type { ptr, ptr addrspace(1) }"),
        "{text}"
    );
    Ok(())
}
