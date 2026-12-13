//! Compile-fail lock for the typed vector binops (Slice 5, Doctrine D4).
//! `vector_int_add<E, L>` takes BOTH operands as `VectorValue<'ctx, E, L,
//! B>` — the SAME element marker `E`. Adding a `<4 x i32>` to a `<4 x i64>`
//! therefore cannot unify `E`, and is a compile error (`E0308 mismatched
//! types`, `i32` vs `i64`) instead of the runtime
//! `Verifier::visitBinaryOperator` element-type mismatch the erased
//! `int_add_dyn` would still surface at verify time.

use llvmkit_ir::{Dyn, IrBuilder, Len, Linkage, Module, VectorType, VectorValue, lanes};

fn main() {
    let mut module = Module::dynamic("vec-elem-mismatch").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let i64_ty = m.i64_type();
    let v_i32 = VectorType::of(i32_ty, lanes::<4>());
    let v_i64 = VectorType::of(i64_ty, lanes::<4>());
    let void_ty = m.void_type();
    let fn_ty = m
        .function_type(void_ty.as_type(), [v_i32.as_type(), v_i64.as_type()])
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
    let b = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)
        .unwrap();

    let a: VectorValue<'_, i32, Len<4>, _> = m
        .resolve(f)
        .expect("live ID")
        .param(0)
        .unwrap()
        .as_erased()
        .try_into()
        .unwrap();
    let c: VectorValue<'_, i64, Len<4>, _> = m
        .resolve(f)
        .expect("live ID")
        .param(1)
        .unwrap()
        .as_erased()
        .try_into()
        .unwrap();

    // `i32` and `i64` cannot unify the single `E` the binop demands.
    let _bad = b.vector_int_add(a, c, "x").unwrap(); //~ ERROR mismatched types
}
