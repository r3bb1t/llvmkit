use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    DynBrand, InstructionView, IrError, LocationExtent, MetadataAttachmentKind, Module, ReadOnly,
    TypeSize, Verified,
};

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
        .flat_map(|function| function.basic_blocks())
        .flat_map(|block| block.instructions())
}

const ACCESSES: &str = r#"
target datalayout = "e-p:64:64-p3:32:32-i24:32"
define void @accesses(ptr %p, ptr addrspace(3) %local) {
  store i24 42, ptr addrspace(3) %local, align 4
  %scalable = load <vscale x 4 x i32>, ptr %p, align 16
  %exchange = cmpxchg ptr %p, i32 0, i32 1 monotonic monotonic
  %rmw = atomicrmw add ptr %p, i64 1 monotonic
  %next = va_arg ptr %p, i32
  ret void
}
"#;

/// llvmkit-specific check of `llvm/lib/Analysis/MemoryLocation.cpp::MemoryLocation::getOrNone`.
#[test]
fn single_access_extents() {
    let module = verified(ACCESSES);
    let mut insts = instructions(&module);
    for extent in [
        LocationExtent::Exact(TypeSize::fixed(3)),
        LocationExtent::Exact(TypeSize::scalable(16)),
        LocationExtent::Exact(TypeSize::fixed(4)),
        LocationExtent::Exact(TypeSize::fixed(8)),
        LocationExtent::AfterPointer,
    ] {
        let inst = insts.next().unwrap();
        let access = module
            .memory_instruction(inst)
            .unwrap()
            .single_access_location()
            .unwrap();
        assert_eq!(access.size().extent(), extent);
        assert!(access.alias_metadata().tbaa().is_none());
        if inst.name().is_none() {
            assert_eq!(
                module.view(access.pointer()).ty().address_space(),
                llvmkit_ir::AddressSpace::new(3).unwrap()
            );
        }
    }
    assert!(
        module
            .memory_instruction(insts.next().unwrap())
            .unwrap()
            .single_access_location()
            .is_none()
    );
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
    let attachments = inst.metadata();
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
