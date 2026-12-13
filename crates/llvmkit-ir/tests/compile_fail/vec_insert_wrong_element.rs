//! Compile-fail lock for the typed `vector_insert` (Slice 5, Doctrine
//! D4). The element parameter is typed `element: E::Value`, where `E` is
//! pinned by the `vec: VectorValue<'ctx, E, L, B>` argument. Inserting a
//! `FloatValue<f32>` into a `VectorValue<i32, Len<4>>` therefore demands
//! `E::Value == IntValue<i32>` but is handed a `FloatValue<f32>`, a compile
//! error (`E0308 mismatched types`) instead of the runtime
//! `Verifier::visitInsertElementInst` element-type mismatch the erased
//! `insert_element` would still surface at verify time.

use llvmkit_ir::{FloatValue, IrBuilder, Len, Linkage, Module, VectorType, VectorValue, lanes};

fn main() {
    let mut module = Module::dynamic("vec-insert-wrong-elem").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let f32_ty = m.f32_type();
    let v_i32 = VectorType::of(i32_ty, lanes::<4>());
    let fn_ty = m
        .function_type(v_i32.as_type(), [v_i32.as_type(), f32_ty.as_type()])
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("g", fn_ty, Linkage::External)
        .unwrap();
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::new_for::<llvmkit_ir::marker::Dyn>(&mut key)
        .try_position_at_end(entry)
        .unwrap();

    let vec: VectorValue<'_, i32, Len<4>, _> = m
        .resolve(f)
        .expect("live ID")
        .param(0)
        .unwrap()
        .as_erased()
        .try_into()
        .unwrap();
    let wrong: FloatValue<'_, f32, _> = m
        .resolve(f)
        .expect("live ID")
        .param(1)
        .unwrap()
        .try_into()
        .unwrap();

    // `E` is fixed to `i32` by `vec`, so `element` must be `IntValue<i32>`;
    // a `FloatValue<f32>` does not fit.
    let _bad = b
        .vector_insert(vec, wrong, i32_ty.const_int(0_i32), "x") //~ ERROR mismatched types
        .unwrap();
}
