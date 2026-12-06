use std::path::Path;
use std::process::Command;

fn scan(entry: &str) -> String {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/workers.ll");
    let output = Command::new(env!("CARGO_BIN_EXE_posix_race_scan"))
        .args(["--entry", entry])
        .arg(fixture)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    String::from_utf8(output.stdout).unwrap()
}

/// No upstream equivalent to the POSIX model. The two accesses are LLVM
/// loads and stores as defined in `llvm/docs/LangRef.rst`.
#[test]
fn points_to_the_conflicting_accesses_across_worker_calls() {
    let report = scan("main");
    assert!(report.contains("Possible race on @total"));
    assert!(report.contains("starts @writer, @update instruction 0 write"));
    assert!(report.contains("starts @reader, @reader instruction 0 read"));
    assert!(report.contains("1 possible race(s)"));
}

/// No upstream equivalent to the POSIX model. Atomic load/store ordering is
/// defined in `llvm/docs/LangRef.rst`.
#[test]
fn accounts_for_shared_mutex_and_atomic_accesses() {
    for entry in ["locked", "atomic"] {
        let report = scan(entry);
        assert!(report.contains("0 possible race(s)"), "{report}");
        assert!(!report.contains("Unassessed"), "{report}");
    }
    let mixed = scan("mixed_atomic");
    assert!(mixed.contains("1 possible race(s)"), "{mixed}");
}

/// No upstream equivalent to the POSIX model. Unknown calls and pointer
/// operands remain visible, consistent with the distinction made by
/// `GlobalsAAResult::AnalyzeUsesOfPointer` in `llvm/lib/Analysis/GlobalsModRef.cpp`.
#[test]
fn reports_joins_opaque_calls_and_unresolved_addresses_as_gaps() {
    let joined = scan("joined");
    assert!(joined.contains("Unassessed @joined instruction 3: launch after join"));
    assert!(joined.contains("0 possible race(s)"));
    let unresolved = scan("unresolved");
    assert!(unresolved.contains("Unassessed @unknown_worker instruction 0: memory access"));
    assert!(unresolved.contains("Unassessed @unknown_worker instruction 1: unmodeled call"));
}
