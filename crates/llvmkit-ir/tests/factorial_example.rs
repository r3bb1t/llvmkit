//! Locks the factorial example's `.ll` output byte-for-byte.
//!
//! ## Upstream provenance
//!
//! example: locks output of `examples/factorial/src/main.rs`. Closest upstream
//! functional pattern: `unittests/IR/IRBuilderTest.cpp` (recursive /
//! looped function building via IrBuilder).
//!
//! Mirrors the `cpu_state_add_example.rs` pattern: `#[path]`-import the
//! example body, build into a fresh module, assert on the format result.

#[path = "../examples/factorial/src/main.rs"]
mod factorial_example;

use llvmkit_ir::{IrError, module_new};

/// example: locks `examples/factorial/src/main.rs` output byte-for-byte.
/// Closest upstream functional reference: `unittests/IR/IRBuilderTest.cpp`
/// (loop+phi construction patterns).
#[test]
fn factorial_example_emits_locked_ir() -> Result<(), IrError> {
    let mut m = module_new!("factorial")?;
    // Function-pointer coercion: marks `main` as used without running it.
    let _: fn() = factorial_example::main;
    factorial_example::build(&mut m.layout_token())?;
    let actual = format!("{m}");
    let expected = "; ModuleID = 'factorial'\n\
    \n\
    define i32 @factorial(i32 %n) {\n\
    entry:\n  %is_zero = icmp eq i32 %n, 0\n  br i1 %is_zero, label %base, label %loop\n\n\
    base:                                             ; preds = %entry\n  ret i32 1\n\n\
    loop:                                             ; preds = %loop, %entry\n  %acc = phi i32 [ 1, %entry ], [ %next_acc, %loop ]\n  %i = phi i32 [ %n, %entry ], [ %next_i, %loop ]\n  %next_acc = mul i32 %acc, %i\n  %next_i = sub i32 %i, 1\n  %done = icmp eq i32 %next_i, 0\n  br i1 %done, label %exit, label %loop\n\n\
    exit:                                             ; preds = %loop\n  ret i32 %next_acc\n\
    }\n";
    assert_eq!(actual, expected, "got:\n{actual}");
    Ok(())
}
