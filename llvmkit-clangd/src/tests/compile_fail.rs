/// Rust-only typestate and borrowing locks for `clang-tools-extra/clangd/support/Token.h`:
/// cooking takes raw tokens, and source bytes and stream views cannot outlive their owners.
#[test]
fn stage_and_borrow_contracts() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("src/tests/compile_fail/recook.rs");
    cases.compile_fail("src/tests/compile_fail/borrow_outlives_input.rs");
    cases.compile_fail("src/tests/compile_fail/view_outlives_stream.rs");
}
