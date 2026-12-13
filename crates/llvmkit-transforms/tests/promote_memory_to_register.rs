use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{Classified, InstructionKind};
use llvmkit_transforms::is_alloca_promotable;

fn check_eligibility(source: &str, cases: &[(&str, &str, bool)]) {
    let module = parse_dynamic(source).unwrap().verify().unwrap();
    for &(function_name, allocation_name, expected) in cases {
        let function = module
            .as_view()
            .functions()
            .expect("coherent function list")
            .find(|function| function.name().as_deref() == Some(function_name))
            .unwrap();
        let allocation = function
            .basic_blocks()
            .expect("coherent function body")
            .flat_map(|block| block.instructions().expect("live fixture block"))
            .find_map(|instruction| {
                let Classified::Inst(InstructionKind::Alloca(allocation)) = instruction.classify()
                else {
                    return None;
                };
                (allocation.to_erased().name().as_deref() == Some(allocation_name))
                    .then_some(allocation)
            })
            .unwrap();
        assert_eq!(
            is_alloca_promotable(allocation).expect("live fixture allocation"),
            expected,
            "{function_name}: %{allocation_name}"
        );
    }
}

/// Eligibility constraint from `llvm/test/Transforms/Mem2Reg/atomic.ll`.
#[test]
fn permits_atomic_loads_and_stores() {
    check_eligibility(
        include_str!("fixtures/Transforms/Mem2Reg/atomic.ll"),
        &[("test1", "a", true)],
    );
}

/// Eligibility constraint from
/// `llvm/test/Transforms/Mem2Reg/2007-08-27-VolatileLoadsStores.ll`.
#[test]
fn retains_allocation_with_volatile_users() {
    check_eligibility(
        include_str!("fixtures/Transforms/Mem2Reg/2007-08-27-VolatileLoadsStores.ll"),
        &[("f", "v", false)],
    );
}

/// Eligibility constraints from `llvm/test/Transforms/Mem2Reg/opaque-ptr.ll`.
#[test]
fn requires_load_type_to_match_allocation_type() {
    check_eligibility(
        include_str!("fixtures/Transforms/Mem2Reg/opaque-ptr.ll"),
        &[
            ("test_same_type", "p", true),
            ("test_different_type", "p", false),
        ],
    );
}

/// Eligibility constraint from
/// `llvm/test/Transforms/Mem2Reg/2002-05-01-ShouldNotPromoteThisAlloca.ll`.
#[test]
fn rejects_storing_the_allocation_address() {
    check_eligibility(
        include_str!("fixtures/Transforms/Mem2Reg/2002-05-01-ShouldNotPromoteThisAlloca.ll"),
        &[("test", "r", false)],
    );
}

/// Eligibility constraints from `llvm/test/Transforms/Mem2Reg/ignore-lifetime.ll`.
#[test]
fn permits_lifetime_markers_for_scalar_and_aggregate_slots() {
    check_eligibility(
        include_str!("fixtures/Transforms/Mem2Reg/ignore-lifetime.ll"),
        &[("test1", "A", true), ("test2", "A", true)],
    );
}

/// Eligibility constraints from `llvm/test/Transforms/Mem2Reg/ignore-droppable.ll`.
#[test]
fn allows_droppable_uses_and_their_zero_index_geps() {
    check_eligibility(
        include_str!("fixtures/Transforms/Mem2Reg/ignore-droppable.ll"),
        &[
            ("positive_assume_uses", "A", true),
            ("negative_assume_condition_use", "A", false),
            ("positive_multiple_assume_uses", "A", true),
            ("positive_gep_assume_uses", "A", true),
            ("positive_mixed_assume_uses", "A", true),
        ],
    );
}
