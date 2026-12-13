//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! `LandingPadInst::finish` returns a `Closed` view. Retaining the original
//! `Open` handle must not permit more clauses to be added.

use llvmkit_ir::{Dyn, IrBuilder, Linkage, Module};

fn main() {
    let mut module = Module::dynamic("retained-landingpad").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let i32_ty = m.i32_type();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m
        .function_type(void_ty, Vec::<llvmkit_ir::Type<_>>::new())
        .expect("valid function type");
    let f = key
        .globals()
        .add_function_dyn("f", fn_ty, Linkage::External)
        .unwrap();
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let null_ptr = ptr_ty.const_null();
    let b = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let lp = b.landingpad(i32_ty.as_type(), true, "lp").unwrap();

    let _closed = lp.finish();
    let _ = lp.add_catch_clause(null_ptr);
}
