//! Locks the IR emitted by the transformation CLI.

use std::io;
use std::process::Command;

/// llvmkit-specific example lock. Forwarding and PHI retargeting follow
/// `SplitKnownCriticalEdge` in `llvm/lib/Transforms/Utils/BreakCriticalEdges.cpp`.
#[test]
fn spill_invoke_result_prints_expected_ir() -> io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_checked-transforms"))
        .arg("spill-invoke")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        include_str!("fixtures/spill_invoke.expected.ll")
    );
    Ok(())
}

/// llvmkit-specific example lock. Cloning and operand remapping follow
/// `CloneBasicBlock` in `llvm/lib/Transforms/Utils/CloneFunction.cpp` and
/// `RemapInstruction` / `RemapDbgRecord` in `llvm/lib/Transforms/Utils/ValueMapper.cpp`.
#[test]
fn clone_loop_region_prints_expected_ir() -> io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_checked-transforms"))
        .arg("clone-loop")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        include_str!("fixtures/clone_loop.expected.ll")
    );
    Ok(())
}
