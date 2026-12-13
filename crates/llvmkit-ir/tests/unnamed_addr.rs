//! Round-trip tests for the [`UnnamedAddr`] marker through the AsmWriter.
//!
//! ## Upstream provenance
//!
//! Mirrors `test/Assembler/unnamed-addr.ll` and
//! `test/Assembler/local-unnamed-addr.ll`. Per-test citations below.

use llvmkit_ir::{Linkage, Module, UnnamedAddr};

fn declare(name: &str, value: UnnamedAddr) -> String {
    let mut m_owner = Module::dynamic("u").expect("create test module");
    let mut m_layout = m_owner.layout_token();
    let m = m_layout.module();
    let void = m.void_type();
    let fn_ty = m
        .function_type(void.as_type(), Vec::<llvmkit_ir::Type<'_, _>>::new())
        .expect("valid function type");
    let f = m_layout
        .globals()
        .function_builder::<(), _>(name, fn_ty)
        .linkage(Linkage::External)
        .unnamed_addr(value)
        .build()
        .expect("build");
    let _ = f;
    format!("{m}")
}

/// Mirrors the negative case in `test/Assembler/unnamed-addr.ll` -- a function
/// with no `unnamed_addr` keyword.
#[test]
fn default_emits_no_unnamed_addr_token() {
    let text = declare("plain", UnnamedAddr::None);
    assert!(!text.contains("unnamed_addr"), "got:\n{text}");
}

/// Mirrors `test/Assembler/local-unnamed-addr.ll` -- the `local_unnamed_addr`
/// keyword on a function declaration.
#[test]
fn local_emits_local_unnamed_addr() {
    let text = declare("local", UnnamedAddr::Local);
    assert!(
        text.contains("declare void @local() local_unnamed_addr\n"),
        "got:\n{text}"
    );
}

/// Mirrors `test/Assembler/unnamed-addr.ll` -- the `unnamed_addr` keyword on a
/// function declaration. Asserts the global form does not contain the
/// `local_unnamed_addr` keyword.
#[test]
fn global_emits_unnamed_addr() {
    let text = declare("global", UnnamedAddr::Global);
    assert!(
        text.contains("declare void @global() unnamed_addr\n"),
        "got:\n{text}"
    );
    // `unnamed_addr` and `local_unnamed_addr` are *different* keywords;
    // the global form should not contain the local prefix.
    assert!(!text.contains("local_unnamed_addr"), "got:\n{text}");
}
