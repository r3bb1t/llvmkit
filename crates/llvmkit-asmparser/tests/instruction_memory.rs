use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::instr_types::Opcode;
use llvmkit_ir::iter::BlockCursor;
use llvmkit_ir::{
    AAResults, AliasResult, Analyses, BlockError, ByteSize, DynBrand, FunctionView,
    InstructionKind, InstructionView, IrBuilder, IrError, IrResult, Linkage, LocationExtent,
    MemoryLocation, MetadataAttachmentKind, ModRefInfo, Module, ReadOnly, SpaceDyn, Verified,
    VerifiedRead, Width, evaluate_aliases, evaluate_aliases_with_metadata, inspect_function,
    run_function_pass,
};
use llvmkit_transforms::parse_function_pass_pipeline;

fn verified(source: &str) -> Module<DynBrand, Verified> {
    parse_dynamic(source)
        .expect("fixture parses")
        .verify()
        .expect("fixture verifies")
}

fn instructions(
    module: &Module<DynBrand, Verified>,
) -> impl Iterator<Item = InstructionView<'_, DynBrand, ReadOnly>> {
    module
        .as_view()
        .functions()
        .expect("coherent function list")
        .flat_map(|function| function.basic_blocks().expect("coherent function body"))
        .flat_map(|block| block.instructions().expect("live fixture block"))
}

fn single_accesses<'read>(
    read: &VerifiedRead<'read, DynBrand>,
    function: FunctionView<'read, DynBrand>,
) -> Vec<MemoryLocation<'read, SpaceDyn, DynBrand>> {
    function
        .basic_blocks()
        .expect("coherent function body")
        .flat_map(|block| block.instructions().expect("live fixture block"))
        .filter_map(|instruction| {
            read.memory_instruction(instruction)
                .unwrap()
                .single_access_location()
        })
        .collect()
}

const ACCESSES: &str = r#"
target datalayout = "e-p:64:64-p3:32:32-i24:32"
define void @accesses(ptr %p, ptr addrspace(3) %local) {
  store i24 42, ptr addrspace(3) %local, align 4
  %scalable = load <vscale x 4 x i32>, ptr %p, align 16
  %loaded_pointer = load ptr addrspace(3), ptr %p, align 4
  %exchange = cmpxchg ptr %p, i32 0, i32 1 monotonic monotonic
  %rmw = atomicrmw add ptr %p, i64 1 monotonic
  %exchange_pointer = cmpxchg ptr %p, ptr addrspace(3) null, ptr addrspace(3) %local monotonic monotonic
  %rmw_pointer = atomicrmw xchg ptr %p, ptr addrspace(3) %local monotonic
  %next = va_arg ptr %p, i32
  ret void
}
"#;

/// llvmkit-specific check of `llvm/lib/Analysis/MemoryLocation.cpp::MemoryLocation::getOrNone`.
/// The atomics with pointer values use the mixed address spaces of
/// `llvm/test/Transforms/AtomicExpand/X86/expand-atomic-non-integer.ll` and
/// `llvm/test/Transforms/AtomicExpand/AMDGPU/expand-atomicrmw-flat-noalias-addrspace.ll`.
#[test]
fn single_access_extents() {
    let module = verified(ACCESSES);
    let view = module.as_view();
    let i24 = view.custom_width_int_type(24).unwrap();
    // The target pads i24 objects to a four-byte stride. The store below
    // touches only three bytes, even though its declared alignment is four.
    assert_eq!(view.data_layout().type_alloc_size(i24), ByteSize::fixed(4));
    let read = module.verified_read();
    let function = view.functions().unwrap().next().unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let mut insts = instructions(&module);
    for (extent, address_space) in [
        (LocationExtent::Exact(ByteSize::fixed(3)), 3),
        (LocationExtent::Exact(ByteSize::scalable(16)), 0),
        (LocationExtent::Exact(ByteSize::fixed(4)), 0),
        (LocationExtent::Exact(ByteSize::fixed(4)), 0),
        (LocationExtent::Exact(ByteSize::fixed(8)), 0),
        // Both pointer-valued atomics access four-byte values in AS3, even
        // though their address operand is an eight-byte pointer in AS0.
        (LocationExtent::Exact(ByteSize::fixed(4)), 0),
        (LocationExtent::Exact(ByteSize::fixed(4)), 0),
        (LocationExtent::AfterPointer, 0),
    ] {
        let inst = insts.next().unwrap();
        let memory_instruction = module.memory_instruction(inst).unwrap();
        let size = memory_instruction.single_access_size().unwrap();
        assert_eq!(size.extent(), extent);
        assert_eq!(
            alias.memory_instruction(inst).unwrap().single_access_size(),
            Some(size)
        );
        let access = memory_instruction.single_access_location().unwrap();
        assert_eq!(access.size(), size);
        assert!(access.alias_metadata().tbaa().is_none());
        match inst.kind() {
            Some(InstructionKind::Load(load)) => {
                let address = view.resolve(read.load_address(load).unwrap().id()).unwrap();
                assert_eq!(address.access_type(), load.loaded_ty());
                assert_eq!(address.erase_schema().id(), access.pointer());
            }
            Some(InstructionKind::Store(store)) => {
                let address = view
                    .resolve(read.store_address(store).unwrap().id())
                    .unwrap();
                assert_eq!(address.access_type(), i24.as_type());
                assert!(address.try_schema::<Width<24>>().is_none());
                assert_eq!(address.erase_schema().id(), access.pointer());
            }
            _ => {}
        }
        assert_eq!(
            module
                .resolve(access.pointer())
                .unwrap()
                .ty()
                .address_space(),
            llvmkit_ir::AddressSpace::new(address_space).unwrap()
        );
    }
    let ret = module.memory_instruction(insts.next().unwrap()).unwrap();
    assert!(ret.single_access_location().is_none());
    assert!(ret.single_access_size().is_none());
}

/// llvmkit-specific module admission check anchored at `llvm/lib/IR/Verifier.cpp::Verifier::visitInstruction`.
#[test]
fn memory_instruction_checks_dynamic_module_identity() {
    let owner = verified(ACCESSES);
    let other = verified(ACCESSES);
    let inst = instructions(&other).next().unwrap();
    assert!(matches!(
        owner.memory_instruction(inst),
        Err(IrError::ForeignValueId)
    ));
    let Some(InstructionKind::Store(store)) = inst.kind() else {
        panic!("expected a store");
    };
    assert!(matches!(
        owner.verified_read().store_address(store),
        Err(IrError::ForeignValueId)
    ));
}

/// No upstream counterpart for checked observation of an owned ID. The
/// detached instruction uses `llvm/lib/IR/Instruction.cpp::removeFromParent`
/// semantics. See `llvm/lib/IR/Verifier.cpp::Verifier::visitFunction` for
/// verification of the linked function body.
#[test]
fn live_detached_store_has_no_verified_access_schema() -> IrResult<()> {
    let mut module = Module::dynamic("detached-store")?;
    let mut layout = module.layout_token();
    let ir = layout.module();
    let function = layout
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)?;
    let entry = ir
        .resolve(function)?
        .append_basic_block(&mut layout, "entry")?;
    let builder = IrBuilder::at_end(&mut layout, entry)?;
    let store = builder.store(
        ir.i32_type().const_int(1i32),
        ir.ptr_type_in::<0>().const_null(),
    )?;
    let id = store.to_erased().id();
    let (attached, cursor) = BlockCursor::at_start(builder.into_insert_block())
        .step()
        .unwrap();
    let _detached = attached.detach_from_parent(&mut layout)?;
    IrBuilder::at_end(&mut layout, cursor.into_block())?.ret_void()?;

    let module = module.verify()?;
    let instruction: InstructionView<'_, DynBrand, ReadOnly> = module.resolve(id)?.try_into()?;
    let Some(InstructionKind::Store(store)) = instruction.kind() else {
        panic!("expected a live store");
    };
    assert!(matches!(
        module.verified_read().store_address(store),
        Err(IrError::InstructionHasNoParent)
    ));
    Ok(())
}

/// llvmkit-specific check of `llvm/lib/IR/Metadata.cpp::Instruction::getAAMetadata`.
#[test]
fn single_access_projects_alias_metadata() {
    let module = verified(
        r#"
define i32 @tagged(ptr %p) {
  %value = load i32, ptr %p, !tbaa !3, !tbaa.struct !4, !alias.scope !7, !noalias !7, !noalias.addrspace !8, !nontemporal !9
  ret i32 %value
}
!0 = !{!"root"}
!1 = !{!"type", !0, i64 0}
!3 = !{!1, !1, i64 0}
!4 = !{i64 0, i64 4, !3}
!5 = distinct !{!5}
!6 = distinct !{!6, !5}
!7 = !{!6}
!8 = !{i32 1, i32 2}
!9 = !{i32 1}
"#,
    );
    let inst = instructions(&module).next().unwrap();
    let access = module
        .memory_instruction(inst)
        .unwrap()
        .single_access_location()
        .unwrap();
    let tags = access.alias_metadata();
    let attachments = inst.metadata().expect("verified instruction");
    for (observed, kind) in [
        (tags.tbaa(), MetadataAttachmentKind::Tbaa),
        (tags.tbaa_struct(), MetadataAttachmentKind::TbaaStruct),
        (tags.alias_scope(), MetadataAttachmentKind::AliasScope),
        (tags.no_alias(), MetadataAttachmentKind::NoAlias),
        (
            tags.no_alias_addr_space(),
            MetadataAttachmentKind::NoAliasAddrspace,
        ),
    ] {
        assert!(observed.is_some());
        assert_eq!(observed, attachments.get(&kind));
    }
}

/// llvmkit-specific regression anchored at `llvm/lib/IR/Instructions.cpp::CallBase::getMemoryEffects`
/// and `llvm/lib/IR/AutoUpgrade.cpp::UpgradeIntrinsicFunction`.
#[test]
fn intrinsic_call_effects_follow_declaration_attributes() {
    use llvmkit_ir::{AttrIndex, AttrKind, IntrinsicId, MemoryEffects};

    let body = r#"
define i32 @f(i32 %x) {
  %result = call i32 @llvm.bswap.i32(i32 %x)
  ret i32 %result
}
"#;
    let effects = |module: &Module<DynBrand, Verified>| {
        let call = instructions(module).next().unwrap();
        module.memory_instruction(call).unwrap().call_effects()
    };
    let bare = verified(&format!("declare i32 @llvm.bswap.i32(i32)\n{body}"));
    let annotated = verified(&format!(
        "declare i32 @llvm.bswap.i32(i32) memory(none)\n{body}"
    ));
    let replaced_inline = verified(&format!(
        "declare i32 @llvm.bswap.i32(i32) memory(readwrite)\n{body}"
    ));
    let replaced_group = verified(&format!(
        "attributes #0 = {{ memory(readwrite) }}\ndeclare i32 @llvm.bswap.i32(i32) #0\n{body}"
    ));
    let replaced_forward_group = verified(&format!(
        "declare i32 @llvm.bswap.i32(i32) #0\n{body}\nattributes #0 = {{ memory(readwrite) }}"
    ));

    let mut generated_owner = Module::dynamic("generated").expect("create test module");
    let mut generated_layout = generated_owner.layout_token();
    let generated = generated_layout.module();
    let declaration = generated_layout
        .globals()
        .get_or_insert_intrinsic_declaration_by_id(
            IntrinsicId::BSWAP,
            [generated.i32_type().as_type()],
        )
        .unwrap();
    let generated = llvmkit_asmparser::parse_into(generated_owner, body)
        .unwrap()
        .verify()
        .unwrap();

    assert_eq!(effects(&bare), Some(MemoryEffects::none()));
    assert_eq!(effects(&annotated), Some(MemoryEffects::none()));
    assert_eq!(effects(&replaced_inline), Some(MemoryEffects::none()));
    assert_eq!(effects(&replaced_group), Some(MemoryEffects::none()));
    assert_eq!(
        effects(&replaced_forward_group),
        Some(MemoryEffects::none())
    );
    assert_eq!(effects(&generated), Some(MemoryEffects::none()));

    let mut generated = generated.unverify();
    let callee = generated.resolve(declaration).expect("live ID");
    let mut attrs = callee
        .intrinsic_descriptor()
        .unwrap()
        .declaration_attributes(callee.signature())
        .unwrap();
    attrs.remove(AttrIndex::Function, AttrKind::Memory);
    generated
        .layout_token()
        .globals()
        .edit_function(declaration)
        .expect("live function")
        .set_attributes(attrs)
        .expect("function attributes");
    let stripped = generated.verify().expect("memory attribute is optional");
    assert_eq!(effects(&stripped), Some(MemoryEffects::unknown()));
}

/// llvmkit-specific check of `llvm/lib/IR/Instructions.cpp::CallBase::getMemoryEffects`.
#[test]
fn call_effects_respect_site_groups_bundles_and_volatility() {
    use llvmkit_ir::MemoryEffects;

    let module = verified(
        r#"
declare i32 @pure() memory(readwrite) #0
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1 immarg) memory(argmem: readwrite)
define void @f(ptr %callee, ptr %dst, ptr %src) {
  %plain = call i32 @pure() #1
  %bundle = call i32 @pure() [ "unknown"() ]
  call void %callee() #1
  call void %callee()
  call void @llvm.memcpy.p0.p0.i64(ptr %dst, ptr %src, i64 8, i1 false)
  call void @llvm.memcpy.p0.p0.i64(ptr %dst, ptr %src, i64 8, i1 true)
  ret void
}
attributes #0 = { memory(none) }
attributes #1 = { memory(read) }
"#,
    );
    let effects: Vec<_> = instructions(&module)
        .map(|inst| module.memory_instruction(inst).unwrap().call_effects())
        .collect();
    assert_eq!(
        effects,
        [
            Some(MemoryEffects::none()),
            Some(MemoryEffects::unknown()),
            Some(MemoryEffects::read_only()),
            Some(MemoryEffects::unknown()),
            Some(MemoryEffects::arg_mem_only()),
            Some(MemoryEffects::inaccessible_or_arg_mem_only()),
            None,
        ],
    );
}

const INSTRUCTION_EFFECTS: &str = r#"
declare void @callee() memory(read)
declare i32 @personality(...)
declare void @llvm.memcpy.p0.p0.i64(ptr, ptr, i64, i1 immarg) memory(argmem: readwrite)

define void @f(ptr %p, ptr %src) {
  %load = load i32, ptr %p, align 4
  %unordered = load atomic i32, ptr %p unordered, align 4
  %ordered = load atomic i32, ptr %p acquire, align 4
  %volatile = load volatile i32, ptr %p, align 4
  store i32 %load, ptr %p, align 4
  store atomic i32 %load, ptr %p unordered, align 4
  store atomic i32 %load, ptr %p release, align 4
  store volatile i32 %load, ptr %p, align 4
  fence acquire
  %next = va_arg ptr %p, i32
  %old = atomicrmw add ptr %p, i32 1 monotonic
  %exchange = cmpxchg ptr %p, i32 0, i32 1 monotonic monotonic
  %sum = add i32 %unordered, %ordered
  call void @llvm.memcpy.p0.p0.i64(ptr %p, ptr %src, i64 8, i1 false)
  ret void
}

define void @exceptions() personality ptr @personality {
entry:
  invoke void @callee() to label %exit unwind label %dispatch
dispatch:
  %cs = catchswitch within none [label %handler] unwind to caller
handler:
  %cp = catchpad within %cs []
  catchret from %cp to label %exit
exit:
  ret void
}

define void @asm_branch() {
entry:
  callbr void asm sideeffect "", "!i"() memory(write) to label %next [label %indirect]
next:
  ret void
indirect:
  ret void
}
"#;

/// llvmkit-specific check of `llvm/lib/IR/Instruction.cpp::Instruction::mayReadFromMemory`
/// and `Instruction::mayWriteToMemory`.
#[test]
fn instruction_effects_match_llvm() {
    use llvmkit_ir::instr_types::Opcode;

    let module = verified(INSTRUCTION_EFFECTS);
    use ModRefInfo::{Mod, ModRef, NoModRef, Ref};
    use Opcode::{
        Add, AtomicCmpXchg, AtomicRmw, Call, CallBr, CatchPad, CatchReturn, CatchSwitch, Fence,
        Invoke, Load, Ret, Store, VaArg,
    };
    let found: Vec<_> = instructions(&module)
        .map(|inst| {
            let query = module.memory_instruction(inst).unwrap();
            (
                inst.opcode(),
                query.effects(),
                query.single_access_location().is_some(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (Load, Ref, true),
            (Load, Ref, true),
            (Load, ModRef, true),
            (Load, ModRef, true),
            (Store, Mod, true),
            (Store, Mod, true),
            (Store, ModRef, true),
            (Store, ModRef, true),
            (Fence, ModRef, false),
            (VaArg, ModRef, true),
            (AtomicRmw, ModRef, true),
            (AtomicCmpXchg, ModRef, true),
            (Add, NoModRef, false),
            (Call, ModRef, false),
            (Ret, NoModRef, false),
            (Invoke, Ref, false),
            (CatchSwitch, NoModRef, false),
            (CatchPad, ModRef, false),
            (CatchReturn, ModRef, false),
            (Ret, NoModRef, false),
            (CallBr, Mod, false),
            (Ret, NoModRef, false),
            (Ret, NoModRef, false),
        ],
    );
}

/// llvmkit-specific check of LLVM's empty AA chain, derived from
/// `llvm/lib/Analysis/AliasAnalysis.cpp::AAResults::{alias,getModRefInfo}`.
#[test]
fn empty_aa_chain_dispatches_instruction_mod_ref() {
    use ModRefInfo::{Mod, ModRef, NoModRef, Ref};

    let module = verified(INSTRUCTION_EFFECTS);
    let read = module.verified_read();
    let mut definitions = module
        .as_view()
        .functions()
        .expect("coherent function list")
        .filter(|function| {
            function
                .entry_block()
                .expect("coherent function body")
                .is_some()
        });

    for expected in [
        &[
            Ref, Ref, ModRef, Ref, Mod, Mod, ModRef, Mod, ModRef, ModRef, ModRef, ModRef, NoModRef,
            ModRef, NoModRef,
        ][..],
        &[ModRef, NoModRef, ModRef, ModRef, NoModRef],
        &[ModRef, NoModRef, NoModRef],
    ] {
        let function = definitions.next().unwrap();
        let query = AAResults::without_providers(&read, function.id()).unwrap();
        let accesses: Vec<_> = function
            .basic_blocks()
            .expect("coherent function body")
            .flat_map(|block| block.instructions().expect("live fixture block"))
            .map(|instruction| read.memory_instruction(instruction).unwrap())
            .collect();
        assert_eq!(
            accesses
                .iter()
                .map(|instruction| query.mod_ref(instruction).unwrap())
                .collect::<Vec<_>>(),
            expected,
        );
        if let Some(location) = accesses
            .iter()
            .find_map(|instruction| instruction.single_access_location())
        {
            assert_eq!(query.alias(&location, &location).unwrap(), AliasResult::May);
            assert_eq!(
                accesses
                    .iter()
                    .map(|instruction| query.mod_ref_at(instruction, &location).unwrap())
                    .collect::<Vec<_>>(),
                expected,
            );
        }
    }
    assert!(definitions.next().is_none());
}

/// llvmkit-specific scope check for `llvm/include/llvm/Analysis/BasicAliasAnalysis.h::BasicAAResult`.
#[test]
fn aa_queries_reject_other_functions_and_same_brand_modules() {
    let source = "
@shared = global i32 0

define void @first() {
  store i32 1, ptr @shared
  ret void
}

define void @second() {
  store i32 2, ptr @shared
  ret void
}
";
    let module = verified(source);
    let other = verified(source);
    let read = module.verified_read();
    let function = module
        .as_view()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let query = AAResults::without_providers(&read, function.id()).unwrap();
    let foreign = other
        .as_view()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    assert!(matches!(
        AAResults::without_providers(&read, foreign.id()),
        Err(IrError::ForeignValueId)
    ));

    let own = read
        .memory_instruction(instructions(&module).next().unwrap())
        .unwrap();
    let local = own.single_access_location().unwrap();
    let sibling = module
        .as_view()
        .functions()
        .expect("coherent function list")
        .nth(1)
        .unwrap();
    let sibling_store = sibling
        .entry_block()
        .expect("coherent function body")
        .unwrap()
        .instructions()
        .expect("live fixture block")
        .next()
        .unwrap();
    let sibling_access = read.memory_instruction(sibling_store).unwrap();
    let sibling_location = sibling_access.single_access_location().unwrap();
    assert!(matches!(
        query.mod_ref(&sibling_access),
        Err(IrError::Block(BlockError::BlockNotInFunction))
    ));
    assert!(matches!(
        query.mod_ref_at(&own, &sibling_location),
        Err(IrError::Block(BlockError::BlockNotInFunction))
    ));
    assert!(matches!(
        query.alias(&local, &sibling_location),
        Err(IrError::Block(BlockError::BlockNotInFunction))
    ));

    let foreign_access = other
        .memory_instruction(instructions(&other).next().unwrap())
        .unwrap();
    let foreign_location = foreign_access.single_access_location().unwrap();
    assert!(matches!(
        query.mod_ref(&foreign_access),
        Err(IrError::ForeignValueId)
    ));
    assert!(matches!(
        query.alias(&local, &foreign_location),
        Err(IrError::ForeignValueId)
    ));
}

/// Structural translation of the zero-index access pairs in
/// `llvm/test/Analysis/BasicAA/vscale.ll::gep_alloca_const_offset_4`.
#[test]
fn basic_aa_strips_zero_index_geps() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/vscale-zero-indices.ll"
    ));
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let locations: Vec<_> = instructions(&module)
        .filter_map(|instruction| {
            read.memory_instruction(instruction)
                .unwrap()
                .single_access_location()
        })
        .collect();
    let [base, first, second] = locations.as_slice() else {
        panic!("the fixture has one load per pointer");
    };
    for (location, name) in [(base, "alloc"), (first, "gep1"), (second, "gep2")] {
        assert_eq!(
            module
                .resolve(location.pointer())
                .expect("live ID")
                .name()
                .as_deref(),
            Some(name)
        );
    }
    assert_eq!(alias.alias(base, first).unwrap(), AliasResult::Must);
    assert_eq!(alias.alias(base, second).unwrap(), AliasResult::Must);
    assert_eq!(alias.alias(first, second).unwrap(), AliasResult::Must);
}

/// Translates the pointer-pair checks in
/// `llvm/test/Analysis/BasicAA/phi-aa.ll::single_arg_phi`.
#[test]
fn basic_aa_strips_single_incoming_phis() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/single-arg-phi.ll"
    ));
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let locations: Vec<_> = instructions(&module)
        .filter_map(|instruction| {
            read.memory_instruction(instruction)
                .unwrap()
                .single_access_location()
        })
        .collect();
    let [pointer, next, pointer_phi, next_phi] = locations.as_slice() else {
        panic!("the fixture has a load for each original and each forwarded pointer");
    };
    for (location, name) in [
        (pointer, "ptr"),
        (next, "ptr.next"),
        (pointer_phi, "ptr.phi"),
        (next_phi, "ptr.next.phi"),
    ] {
        assert_eq!(
            module
                .resolve(location.pointer())
                .expect("live ID")
                .as_erased()
                .name()
                .as_deref(),
            Some(name)
        );
    }
    assert_eq!(alias.alias(pointer, next).unwrap(), AliasResult::No);
    assert_eq!(
        alias.alias(pointer, pointer_phi).unwrap(),
        AliasResult::Must
    );
    assert_eq!(alias.alias(next, next_phi).unwrap(), AliasResult::Must);
    let first_load = instructions(&module)
        .find(|instruction| instruction.opcode() == Opcode::Load)
        .unwrap();
    let first_load = read.memory_instruction(first_load).unwrap();
    assert_eq!(
        alias.mod_ref_at(&first_load, next).unwrap(),
        ModRefInfo::NoModRef
    );
}

/// Ports `llvm/unittests/Analysis/AliasAnalysisTest.cpp::PartialAliasOffsetSign`.
#[test]
fn basic_aa_partial_alias_offset_reverses() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/partial-alias-offset-sign.ll"
    ));
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let location = |name| {
        let load = function
            .basic_blocks()
            .expect("coherent function body")
            .flat_map(|block| block.instructions().expect("live fixture block"))
            .find(|instruction| instruction.name().as_deref() == Some(name))
            .unwrap();
        read.memory_instruction(load)
            .unwrap()
            .single_access_location()
            .unwrap()
    };
    let base = location("L1");
    let interior = location("L2");
    assert_eq!(
        alias.alias(&base, &interior).unwrap(),
        AliasResult::Partial { offset: Some(1) }
    );
    assert_eq!(
        alias.alias(&interior, &base).unwrap(),
        AliasResult::Partial { offset: Some(-1) }
    );
}

/// Structural translation of the alias-pair checks in
/// `llvm/test/Analysis/BasicAA/index-size.ll::mustalias_due_to_index_size`.
#[test]
fn basic_aa_uses_pointer_index_size() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/index-size.ll"
    ));
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let locations = single_accesses(&read, function);
    let [base, wrapped, zero] = locations.as_slice() else {
        panic!("the fixture accesses the base and two modularly equal offsets");
    };
    for (location, name) in [(base, "ptr"), (wrapped, "gep.1"), (zero, "gep.2")] {
        assert_eq!(
            module
                .resolve(location.pointer())
                .expect("live ID")
                .as_erased()
                .name()
                .as_deref(),
            Some(name)
        );
    }
    assert_eq!(alias.alias(wrapped, base).unwrap(), AliasResult::Must);
    assert_eq!(alias.alias(zero, base).unwrap(), AliasResult::Must);
    assert_eq!(alias.alias(wrapped, zero).unwrap(), AliasResult::Must);
    let report = evaluate_aliases(alias).unwrap();
    assert_eq!(report.alias_count(AliasResult::Must), 3);
    for result in [
        AliasResult::No,
        AliasResult::May,
        AliasResult::Partial { offset: None },
    ] {
        assert_eq!(report.alias_count(result), 0);
    }
    let function = function.id();
    parse_function_pass_pipeline("aa-eval")
        .unwrap()
        .run(module, function, &mut Analyses::new())
        .unwrap();
}

/// Structural translation of the alias-pair checks in
/// `llvm/test/Analysis/BasicAA/gep-modulo.ll::may_overflow_mul_add_i8`.
#[test]
fn basic_aa_distinguishes_constant_and_unknown_offsets() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/constant-and-variable-offset.ll"
    ));
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let locations = single_accesses(&read, function);
    let [base, variable, constant] = locations.as_slice() else {
        panic!("the fixture accesses the base, a variable index, and a constant index");
    };
    for (location, name) in [(base, "ptr"), (variable, "gep.idx"), (constant, "gep.6")] {
        assert_eq!(
            module
                .resolve(location.pointer())
                .expect("live ID")
                .as_erased()
                .name()
                .as_deref(),
            Some(name)
        );
    }
    assert_eq!(alias.alias(variable, base).unwrap(), AliasResult::May);
    assert_eq!(
        alias.alias(constant, base).unwrap(),
        AliasResult::Partial { offset: Some(-6) }
    );
    assert_eq!(alias.alias(constant, variable).unwrap(), AliasResult::May);
    let report = evaluate_aliases(alias).unwrap();
    assert_eq!(report.alias_count(AliasResult::May), 2);
    assert_eq!(report.alias_count(AliasResult::Partial { offset: None }), 1);
    for result in [AliasResult::No, AliasResult::Must] {
        assert_eq!(report.alias_count(result), 0);
    }
    for result in [
        ModRefInfo::NoModRef,
        ModRefInfo::Mod,
        ModRefInfo::Ref,
        ModRefInfo::ModRef,
    ] {
        assert_eq!(report.mod_ref_count(result), 0);
    }
}

/// llvmkit-specific regression for saturated layouts (D42) in
/// `llvm/lib/Analysis/BasicAliasAnalysis.cpp::BasicAAResult::DecomposeGEPExpression`.
#[test]
fn basic_aa_declines_a_saturated_gep_stride() {
    let module = verified(
        "define void @f(ptr %base) {
          load i8, ptr %base
          %offset = getelementptr [9223372036854775808 x i32], ptr %base, i64 1
          load i8, ptr %offset
          ret void
        }",
    );
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let locations = single_accesses(&read, function);
    let [base, offset] = locations.as_slice() else {
        panic!("the fixture loads through the base and the oversized stride");
    };
    assert_eq!(alias.alias(base, offset).unwrap(), AliasResult::May);
}

/// Structural translation of the alias-pair check in
/// `llvm/test/Analysis/BasicAA/smaller-index-size-overflow.ll::test`.
#[test]
fn basic_aa_keeps_modular_overlap_without_containment() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/smaller-index-size-overflow.ll"
    ));
    let function = module
        .as_view()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap()
        .id();
    let read = module.verified_read();
    let alias = AAResults::with_basic_aa(&read, function).unwrap();
    let locations = single_accesses(
        &read,
        read.module()
            .functions()
            .expect("coherent function list")
            .next()
            .unwrap(),
    );
    let [first, second] = locations.as_slice() else {
        panic!("the fixture accesses two overlapping ranges");
    };
    for (location, name) in [(first, "gep1"), (second, "gep2")] {
        assert_eq!(
            module
                .resolve(location.pointer())
                .expect("live ID")
                .as_erased()
                .name()
                .as_deref(),
            Some(name)
        );
    }
    assert_eq!(
        alias.alias(first, second).unwrap(),
        AliasResult::Partial { offset: None }
    );
    let report = evaluate_aliases(alias).unwrap();
    assert_eq!(report.alias_count(AliasResult::Partial { offset: None }), 1);
    let mut pipeline = parse_function_pass_pipeline("aa-eval").unwrap();
    pipeline
        .run(module, function, &mut Analyses::new())
        .unwrap();
}

/// Subset of `llvm/test/Analysis/BasicAA/noalias-param.ll` checking the
/// printed store/load alias pair in each definition.
#[test]
fn basic_aa_identifies_noalias_and_byval_parameters() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/noalias-param.ll"
    ));
    let read = module.verified_read();
    for (name, expected) in [
        ("no", AliasResult::No),
        ("yes", AliasResult::May),
        ("byval", AliasResult::No),
    ] {
        let function = read
            .module()
            .functions()
            .expect("coherent function list")
            .find(|function| function.name().as_deref() == Some(name))
            .unwrap();
        let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
        let locations = single_accesses(&read, function);
        let [left, right] = locations.as_slice() else {
            panic!("each definition has one store and one load");
        };
        assert_eq!(alias.alias(left, right).unwrap(), expected, "{name}");
    }
}

/// Structural translation of the pointer-pair check and totals in
/// `llvm/test/Analysis/BasicAA/2007-08-01-NoAliasAndGEP.ll`.
#[test]
fn basic_aa_finds_distinct_objects_under_variable_geps() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/noalias-parameter-geps.ll"
    ));
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let locations = single_accesses(&read, function);
    let [_, first_index, second_index, ..] = locations.as_slice() else {
        panic!("the fixture stores through both parameter bases and their GEPs");
    };
    for (location, name) in [(first_index, "Ipointer"), (second_index, "Jpointer")] {
        assert_eq!(
            module
                .resolve(location.pointer())
                .expect("live ID")
                .name()
                .as_deref(),
            Some(name)
        );
    }
    assert_eq!(
        alias.alias(first_index, second_index).unwrap(),
        AliasResult::May
    );
    let mut no_alias = 0;
    let mut may_alias = 0;
    for (index, left) in locations.iter().enumerate() {
        for right in &locations[..index] {
            match alias.alias(left, right).unwrap() {
                AliasResult::No => no_alias += 1,
                AliasResult::May => may_alias += 1,
                result => panic!("unexpected answer for a distinct pointer pair: {result}"),
            }
        }
    }
    assert_eq!(no_alias, 9);
    assert_eq!(may_alias, 6);
}

/// Mirrors the aa-eval counts in
/// `llvm/test/Analysis/BasicAA/2007-08-01-NoAliasAndGEP.ll`.
#[test]
fn evaluator_reports_upstream_pointer_pair_counts() -> IrResult<()> {
    fn check(alias: AAResults<'_, DynBrand>) -> IrResult<()> {
        let report = evaluate_aliases(alias)?;
        assert_eq!(report.alias_count(AliasResult::No), 9);
        assert_eq!(report.alias_count(AliasResult::May), 6);
        assert_eq!(
            report.to_string(),
            concat!(
                "===== Alias Analysis Evaluator Report =====\n",
                "  15 Total Alias Queries Performed\n",
                "  9 no alias responses (60.0%)\n",
                "  6 may alias responses (40.0%)\n",
                "  0 partial alias responses (0.0%)\n",
                "  0 must alias responses (0.0%)\n",
                "  Alias Analysis Evaluator Pointer Alias Summary: 60%/40%/0%/0%\n",
                "  Alias Analysis Mod/Ref Evaluator Summary: no mod/ref!\n",
            ),
        );
        Ok(())
    }

    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/noalias-parameter-geps.ll"
    ));
    let function = module.as_view().functions()?.next().unwrap().id();
    let before = module.to_string();
    let mut analyses = Analyses::new();
    let module = run_function_pass(inspect_function(check), module, function, &mut analyses)?;
    let mut pipeline = parse_function_pass_pipeline("aa-eval")?;
    assert_eq!(pipeline.pass_names().collect::<Vec<_>>(), ["aa-eval"]);
    let module = pipeline.run(module, function, &mut analyses)?.verify()?;
    assert_eq!(module.to_string(), before);
    Ok(())
}

/// llvmkit-specific regression for the query families in
/// `llvm/lib/Analysis/AliasAnalysisEvaluator.cpp::AAEvaluator::runInternal`.
#[test]
fn evaluator_keeps_access_type_and_ordered_call_pairs() -> IrResult<()> {
    fn check(alias: AAResults<'_, DynBrand>) -> IrResult<()> {
        let plain = evaluate_aliases(alias)?;
        let decorated = evaluate_aliases_with_metadata(alias)?;
        assert_eq!(plain.alias_count(AliasResult::Must), 1);
        assert_eq!(plain.mod_ref_count(ModRefInfo::ModRef), 6);
        assert_eq!(decorated.alias_count(AliasResult::Must), 4);
        assert_eq!(decorated.mod_ref_count(ModRefInfo::ModRef), 6);
        Ok(())
    }

    let module = verified(
        "declare void @opaque()
        define void @f(ptr %pointer) {
          store i32 0, ptr %pointer
          store i32 1, ptr %pointer
          %value = load float, ptr %pointer
          call void @opaque()
          call void @opaque()
          ret void
        }",
    );
    let function = module
        .as_view()
        .functions()?
        .find(|function| function.name().as_deref() == Some("f"))
        .unwrap()
        .id();
    run_function_pass(
        inspect_function(check),
        module,
        function,
        &mut Analyses::new(),
    )?;
    Ok(())
}

/// Checks the evaluator's NoAlias count from
/// `llvm/test/Analysis/BasicAA/2008-11-23-NoaliasRet.ll` and verifies the pair
/// and ModRef answer through the analysis API.
#[test]
fn basic_aa_identifies_distinct_noalias_call_returns() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/noalias-return.ll"
    ));
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .find(|function| function.name().as_deref() == Some("foo"))
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let accesses: Vec<_> = instructions(&module)
        .filter_map(|instruction| {
            let access = read.memory_instruction(instruction).unwrap();
            access
                .single_access_location()
                .map(|location| (access, location))
        })
        .collect();
    let [(store_a, first), (_, second), (_, repeat)] = accesses.as_slice() else {
        panic!("the fixture has one store per call result and reloads the first");
    };
    // aa-eval queries each pointer once. These accesses produce the pair A/B.
    assert_eq!(first.pointer(), repeat.pointer());
    assert_eq!(alias.alias(first, second).unwrap(), AliasResult::No);
    assert_eq!(
        alias.mod_ref_at(store_a, second).unwrap(),
        ModRefInfo::NoModRef
    );
    assert_eq!(
        evaluate_aliases(alias)
            .unwrap()
            .alias_count(AliasResult::No),
        1
    );
}

/// Subset of `llvm/test/Analysis/BasicAA/noalias-inttoptr.ll::test_extractvalue`.
#[test]
fn basic_aa_treats_an_extracted_parameter_as_argument_like() {
    let module = verified(include_str!(
        "fixtures/upstream/Analysis/BasicAA/argument-extractvalue.ll"
    ));
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let locations: Vec<_> = instructions(&module)
        .filter_map(|instruction| {
            read.memory_instruction(instruction)
                .unwrap()
                .single_access_location()
        })
        .collect();
    let [allocation, parameter] = locations.as_slice() else {
        panic!("the fixture stores through the allocation and the extracted parameter");
    };
    assert_eq!(alias.alias(allocation, parameter).unwrap(), AliasResult::No);
    assert_eq!(alias.alias(parameter, allocation).unwrap(), AliasResult::No);
}

/// llvmkit-specific regression for the null validity guard in
/// `llvm/lib/Analysis/BasicAliasAnalysis.cpp::BasicAAResult::aliasCheck`.
#[test]
fn basic_aa_respects_null_validity() {
    let module = verified(
        "define void @default(ptr %p) {
          store i8 0, ptr null
          store i8 1, ptr %p
          ret void
        }
        define void @valid(ptr %p) #0 {
          store i8 0, ptr null
          store i8 1, ptr %p
          ret void
        }
        define void @other_space(ptr addrspace(3) %p) {
          store i8 0, ptr addrspace(3) null
          store i8 1, ptr addrspace(3) %p
          ret void
        }
        attributes #0 = { null_pointer_is_valid }",
    );
    let read = module.verified_read();
    for (name, expected) in [
        ("default", AliasResult::No),
        ("valid", AliasResult::May),
        ("other_space", AliasResult::May),
    ] {
        let function = read
            .module()
            .functions()
            .expect("coherent function list")
            .find(|function| function.name().as_deref() == Some(name))
            .unwrap();
        let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
        let locations = single_accesses(&read, function);
        let [null, argument] = locations.as_slice() else {
            panic!("each definition stores through null and an argument");
        };
        assert_eq!(alias.alias(null, argument).unwrap(), expected, "{name}");
        assert_eq!(alias.alias(argument, null).unwrap(), expected, "{name}");
        assert_eq!(
            alias.alias(null, null).unwrap(),
            AliasResult::Must,
            "{name}"
        );
    }
}

/// llvmkit-specific normalization check for
/// `llvm/lib/IR/Value.cpp::Value::stripPointerCastsForAliasAnalysis`.
#[test]
fn basic_aa_strips_returned_operands_and_invariant_groups() {
    let module = verified(
        "declare ptr @forward(ptr returned)
        declare ptr @llvm.launder.invariant.group.p0(ptr)
        declare ptr @llvm.strip.invariant.group.p0(ptr)
        define void @f(ptr %p, ptr %other) {
            %returned = call ptr @forward(ptr %p)
            %laundered = call ptr @llvm.launder.invariant.group.p0(ptr %p)
            %stripped = call ptr @llvm.strip.invariant.group.p0(ptr %laundered)
            load i32, ptr %p
            load i32, ptr %returned
            load i32, ptr %laundered
            load i32, ptr %stripped
            load i32, ptr %other
            ret void
        }",
    );
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .find(|function| {
            function
                .entry_block()
                .expect("coherent function body")
                .is_some()
        })
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let locations: Vec<_> = instructions(&module)
        .filter_map(|instruction| {
            read.memory_instruction(instruction)
                .unwrap()
                .single_access_location()
        })
        .collect();
    let [base, returned, laundered, stripped, other] = locations.as_slice() else {
        panic!("the fixture has one load per pointer");
    };
    for equivalent in [returned, laundered, stripped] {
        assert_eq!(alias.alias(base, equivalent).unwrap(), AliasResult::Must);
    }
    assert_eq!(alias.alias(stripped, other).unwrap(), AliasResult::May);
}

/// llvmkit-specific check of the guard order in
/// `llvm/lib/Analysis/BasicAliasAnalysis.cpp::BasicAAResult::aliasCheck` and
/// the ordering check in `AAResults::getModRefInfo`.
#[test]
fn basic_aa_checks_empty_extents_and_undefined_pointers_before_identity() {
    let module = verified(
        "define void @f(ptr %p, ptr %q) {
            load {}, ptr %p
            load i32, ptr %p
            load i32, ptr %q
            load i32, ptr undef
            load i32, ptr poison
            load atomic i32, ptr %p monotonic, align 4
            ret void
        }",
    );
    let read = module.verified_read();
    let function = read
        .module()
        .functions()
        .expect("coherent function list")
        .next()
        .unwrap();
    let alias = AAResults::with_basic_aa(&read, function.id()).unwrap();
    let accesses: Vec<_> = instructions(&module)
        .map(|instruction| read.memory_instruction(instruction).unwrap())
        .collect();
    let locations: Vec<_> = accesses
        .iter()
        .filter_map(|access| access.single_access_location())
        .collect();
    let [empty, first, second, undef, poison, _] = locations.as_slice() else {
        panic!("each load has a location");
    };
    assert_eq!(alias.alias(empty, first).unwrap(), AliasResult::No);
    assert_eq!(alias.alias(first, empty).unwrap(), AliasResult::No);
    assert_eq!(alias.alias(first, first).unwrap(), AliasResult::Must);
    assert_eq!(alias.alias(first, second).unwrap(), AliasResult::May);
    assert_eq!(alias.alias(undef, undef).unwrap(), AliasResult::No);
    assert_eq!(alias.alias(poison, poison).unwrap(), AliasResult::No);
    assert_eq!(
        alias.mod_ref_at(&accesses[1], empty).unwrap(),
        ModRefInfo::NoModRef
    );
    assert_eq!(
        alias.mod_ref_at(&accesses[5], empty).unwrap(),
        ModRefInfo::ModRef
    );
}
