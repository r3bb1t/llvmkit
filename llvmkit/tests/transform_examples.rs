//! Locks the IR printed by the public transformation examples.

#[path = "../examples/clone_loop_region.rs"]
mod clone_loop_region;
#[path = "../examples/spill_invoke_result.rs"]
mod spill_invoke_result;

use llvmkit::asmparser::parse_dynamic;

/// llvmkit-specific example lock. The forwarding block and PHI retargeting
/// follow `SplitKnownCriticalEdge` in
/// `llvm/lib/Transforms/Utils/BreakCriticalEdges.cpp`.
#[test]
fn spill_invoke_result_prints_expected_ir() -> Result<(), Box<dyn std::error::Error>> {
    let input = parse_dynamic(spill_invoke_result::INPUT)?.verify()?;
    let output = spill_invoke_result::transform(input)?.to_string();
    assert_eq!(
        output,
        include_str!("fixtures/spill_invoke_result.expected.ll")
    );
    Ok(())
}

/// llvmkit-specific example lock. Cloning and operand remapping follow
/// `CloneBasicBlock` in `llvm/lib/Transforms/Utils/CloneFunction.cpp` and
/// `RemapInstruction` / `RemapDbgRecord` in
/// `llvm/lib/Transforms/Utils/ValueMapper.cpp`.
#[test]
fn clone_loop_region_prints_expected_ir() -> Result<(), Box<dyn std::error::Error>> {
    let input = parse_dynamic(clone_loop_region::INPUT)?.verify()?;
    let output = clone_loop_region::transform(input)?.to_string();
    assert_eq!(
        output,
        include_str!("fixtures/clone_loop_region.expected.ll")
    );
    Ok(())
}
