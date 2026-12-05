use std::path::Path;
use std::process::Command;

use llvmkit::asmparser::parse_dynamic;

/// No upstream equivalent to wrapper generation. The memory summary used by
/// the example follows `GlobalsAAResult::AnalyzeCallGraph` in
/// `llvm/lib/Analysis/GlobalsModRef.cpp`.
#[test]
fn both_wrappers_reset_only_the_reported_global() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/state.ll");
    for mode in ["replay", "check"] {
        let output = Command::new(env!("CARGO_BIN_EXE_reset_replay"))
            .args(["--wrapper", mode])
            .arg(&fixture)
            .output()
            .unwrap();
        let report = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{report}");
        assert_eq!(
            report,
            concat!(
                "@total: reset to IR initializer\n",
                "@bias: skip (summary shows no write)\n",
                "@scale: skip (constant)\n",
                "@exported: skip (write effects unknown)\n",
                "@small: skip (unsupported storage or initializer)\n",
            )
        );
        let ir = String::from_utf8(output.stdout).unwrap();
        parse_dynamic(&ir).unwrap().verify().unwrap();
        let wrapper = ir.split_once("define i32 @reset_replay").unwrap().1;
        assert_eq!(wrapper.matches("store ").count(), 1);
        assert!(wrapper.contains("store i32 10, ptr @total, align 4\n  %result = call"));
        match mode {
            "replay" => assert!(wrapper.contains("ret i32 %result")),
            "check" => {
                assert!(wrapper.contains("%differs = icmp ne i32 %result, %1"));
                assert!(wrapper.contains("ret i32 %status"));
            }
            _ => unreachable!("only the two wrapper modes are tested"),
        }
    }
}
