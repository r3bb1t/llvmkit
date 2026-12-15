use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    AtomicRmwBinOp, AtomicRmwInst, AtomicRmwValues, DynBrand, InstructionKind, IrResult, ReadOnly,
    address_space, lanes,
};

/// LLVM's atomicrmw operation/type rules determine the category.
/// llvmkit retains its exact value and result types at the read capability.
#[test]
fn parsed_atomic_rmw_projects_its_word_by_operation() -> IrResult<()> {
    let source = r#"
target datalayout = "p0:64:64-p3:32:32-p5:64:64"
define void @ops(ptr addrspace(5) %address, ptr addrspace(3) %next, <2 x float> %delta) {
  %integer_old = atomicrmw add ptr addrspace(5) %address, i128 7 monotonic, align 16
  %pointer_old = atomicrmw xchg ptr addrspace(5) %address, ptr addrspace(3) %next monotonic, align 8
  %floating_old = atomicrmw fmax ptr addrspace(5) %address, double 2.0 monotonic, align 8
  %vector_old = atomicrmw fadd ptr addrspace(5) %address, <2 x float> %delta monotonic, align 8
  ret void
}
"#;
    let module = parse_dynamic(source).unwrap().verify()?;
    let function = module.resolve(module.function_dyn("ops").unwrap())?;
    let block = function.as_view().entry_block()?.unwrap();
    let mut instructions = block.instructions()?;
    let expected = [
        AtomicRmwBinOp::Add,
        AtomicRmwBinOp::Xchg,
        AtomicRmwBinOp::Fmax,
        AtomicRmwBinOp::Fadd,
    ];
    for expected in expected {
        let instruction = instructions.next().unwrap();
        let Some(InstructionKind::AtomicRmw(rmw)) = instruction.kind() else {
            panic!("expected an atomic update");
        };
        let rmw: AtomicRmwInst<'_, DynBrand, ReadOnly> = module.resolve(rmw.id())?;
        let result_id = rmw.to_erased().id();
        assert_eq!(rmw.operation(), expected);
        assert_eq!(rmw.pointer().ty().address_space(), address_space::<5>());
        match (expected, rmw.values()) {
            (AtomicRmwBinOp::Add, AtomicRmwValues::ScalarInteger(pair)) => {
                assert_eq!(pair.value_operand().ty().bit_width(), 128);
                assert_eq!(pair.result().ty(), pair.value_operand().ty());
                assert_eq!(pair.result().as_erased().id(), result_id);
            }
            (AtomicRmwBinOp::Xchg, AtomicRmwValues::ScalarPointer(pair)) => {
                assert_eq!(
                    pair.value_operand().ty().address_space(),
                    address_space::<3>()
                );
                assert_eq!(pair.result().ty().as_type(), rmw.access_type());
                assert_eq!(pair.result().ty(), pair.value_operand().ty());
                assert_eq!(pair.result().as_erased().id(), result_id);
            }
            (AtomicRmwBinOp::Fmax, AtomicRmwValues::ScalarFloat(pair)) => {
                assert_eq!(
                    pair.value_operand().ty().as_type(),
                    module.as_view().f64_type().as_type()
                );
                assert_eq!(pair.result().ty(), pair.value_operand().ty());
                assert_eq!(pair.result().as_erased().id(), result_id);
            }
            (AtomicRmwBinOp::Fadd, AtomicRmwValues::FixedFloatVector(pair)) => {
                assert_eq!(pair.lane_count(), lanes::<2>());
                assert_eq!(pair.result().ty(), pair.value_operand().ty());
                assert!(!pair.result().ty().is_scalable());
                assert_eq!(pair.result().ty().as_type(), rmw.access_type());
                assert_eq!(pair.result().as_erased().id(), result_id);
            }
            _ => panic!("unexpected domain for {expected}"),
        }
    }
    assert!(instructions.next().unwrap().opcode().is_terminator());
    assert!(instructions.next().is_none());
    Ok(())
}
