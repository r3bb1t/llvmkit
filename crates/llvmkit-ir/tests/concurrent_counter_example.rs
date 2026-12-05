//! Locks the `concurrent_counter` example's `.ll` output byte-for-byte.
//!
//! Closest upstream coverage:
//! - `atomic_inc`'s instruction sequence is the canonical fence-based
//!   decomposition documented in `llvm/docs/Atomics.html` (see the
//!   "Monotonic" / "Acquire" / "Release" sections); the printed shape
//!   is locked against the per-opcode fixtures in
//!   `test/Bitcode/compatibility.ll`'s `@atomics` (`%atomicrmw_no_align.add` for
//!   `atomicrmw add ... monotonic`, its `fence` family for `fence release` /
//!   `fence acquire`).
//! - `dispatch`'s `switch` print form mirrors `test/Bitcode/compatibility.ll`
//!   `@instructions.terminators` (`switch <ty> %val, label %... [...]`).
//!
//! Doctrine D11: this is a `mirror` test --- it locks the AsmWriter
//! parity of the example binary against the same upstream fixtures
//! the per-opcode tests cite.

#[path = "../examples/concurrent_counter/src/main.rs"]
mod concurrent_counter_example;

use llvmkit_ir::{IrError, module_new};

/// Locks the example output against the Atomics documentation sequence and
/// `test/Bitcode/compatibility.ll` atomic/fence/switch print forms cited above.
#[test]
fn concurrent_counter_example_emits_locked_ir() -> Result<(), IrError> {
    let mut m = module_new!("concurrent_counter")?;
    // Function-pointer coercion: marks `main` as used without running it.
    let _: fn() -> Result<(), IrError> = concurrent_counter_example::main;
    let mut key = m.layout_token();
    concurrent_counter_example::build_atomic_inc(&mut key)?;
    concurrent_counter_example::build_dispatch(&mut key)?;
    let actual = format!("{m}");
    let expected = "; ModuleID = 'concurrent_counter'\n\
    \n\
    define i32 @atomic_inc(ptr %0) {\n\
    entry:\n  fence release\n  %old = atomicrmw add ptr %0, i32 1 monotonic\n  fence acquire\n  ret i32 %old\n}\n\n\
    define i32 @dispatch(i32 %0, i32 %1, i32 %2) {\n\
    entry:\n  switch i32 %0, label %default [\n    i32 0, label %do_add\n    i32 1, label %do_sub\n    i32 2, label %do_mul\n  ]\n\n\
    do_add:                                           ; preds = %entry\n  %r_add = add i32 %1, %2\n  ret i32 %r_add\n\n\
    do_sub:                                           ; preds = %entry\n  %r_sub = sub i32 %1, %2\n  ret i32 %r_sub\n\n\
    do_mul:                                           ; preds = %entry\n  %r_mul = mul i32 %1, %2\n  ret i32 %r_mul\n\n\
    default:                                          ; preds = %entry\n  ret i32 0\n}\n";
    assert_eq!(
        actual, expected,
        "concurrent_counter example output drifted"
    );
    Ok(())
}
