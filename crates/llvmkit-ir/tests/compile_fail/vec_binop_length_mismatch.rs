//! Compile-fail lock for the typed vector binops (Slice 5, Doctrine D4).
//! `vector_int_add<E, L>` takes BOTH operands as `VectorValue<'ctx, E, L,
//! B>` — the SAME lane-count marker `L`. Adding a `Len<4>` vector to a
//! `Len<2>` vector therefore cannot unify `L`, and is a compile error
//! (`E0308 mismatched types`, `Len<4>` vs `Len<2>`) instead of the runtime
//! `Verifier::visitBinaryOperator` shape mismatch the erased
//! `int_add_dyn` would still surface at verify time.

use llvmkit_ir::{Dyn, IrBuilder, Len, Linkage, Module, VectorType, VectorValue, lanes};

fn main() {
    let mut module = Module::dynamic("vec-len-mismatch").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let v4 = VectorType::of(i32_ty, lanes::<4>());
    let v2 = VectorType::of(i32_ty, lanes::<2>());
    let void_ty = m.void_type();
    let fn_ty = m
        .function_type(void_ty.as_type(), [v4.as_type(), v2.as_type()])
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

    let a4: VectorValue<'_, i32, Len<4>, _> = m
        .resolve(f)
        .expect("live ID")
        .param(0)
        .unwrap()
        .as_erased()
        .try_into()
        .unwrap();
    let a2: VectorValue<'_, i32, Len<2>, _> = m
        .resolve(f)
        .expect("live ID")
        .param(1)
        .unwrap()
        .as_erased()
        .try_into()
        .unwrap();

    // `Len<4>` and `Len<2>` cannot unify the single `L` the binop demands.
    let _bad = b.vector_int_add(a4, a2, "x").unwrap(); //~ ERROR mismatched types
}
