//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! Upstream `StructType::setBody` (`lib/IR/Type.cpp`) asserts at
//! runtime that the body has not already been set. The typed writer
//! produces `BodySet` and rejects it as another definition input.
//! Retained declarations are checked at the writer.
//! See the runtime admission test for repeated writes.

use llvmkit_ir::Module;

fn main() {
    let mut m_owner = Module::dynamic("t").expect("create test module");
    let mut m_key = m_owner.layout_token();
    let m = m_key.module();
    let i32_ty = m.i32_type();
    let opaque = m_key.types().opaque_struct("S").unwrap();
    let body_set = m_key
        .types()
        .set_struct_body(opaque, [i32_ty.as_type()], false)
        .unwrap();
    // `body_set` is `StructType<'_, BodySet>`, not `Opaque`; passing it
    // to `set_struct_body` is a compile error.
    let _ = m_key
        .types()
        .set_struct_body(body_set, [i32_ty.as_type()], false);
}
