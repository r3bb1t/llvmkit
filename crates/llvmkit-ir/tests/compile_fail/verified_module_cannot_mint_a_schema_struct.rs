//! llvmkit typestate compile-fail (D8) — no upstream counterpart: LLVM has no
//! verified-module typestate.
//!
//! `ModuleView::get_or_insert_struct_of` could set a body through a read-only
//! view, so a verified module's `%Point = type opaque` printed differently
//! after `verify()`. Minting a schema requires an exclusive type writer.
use llvmkit_ir::{IrStruct, Module};

#[derive(IrStruct)]
struct Point {
    x: i32,
}

fn main() {
    let mut m_owner = Module::dynamic("m").expect("create test module");
    let mut m_key = m_owner.layout_token();
    m_key.types().opaque_struct("Point").expect("a fresh name");
    let verified = m_owner.verify().expect("verifies");
    let _ = verified.as_view().get_or_insert_struct_of::<Point>();
    let _ = verified.get_or_insert_struct_of::<Point>();
    let _ = verified
        .layout_token()
        .types()
        .get_or_insert_struct_of::<Point>();
}
