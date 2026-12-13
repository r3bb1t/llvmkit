//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! `IndirectBrInst::finish` returns a `Closed` view. Retaining the original
//! `Open` handle must not permit more destinations to be added.

use llvmkit_ir::{Dyn, IrBuilder, Linkage, Module, PointerValue};

fn main() {
    let mut module = Module::dynamic("retained-indirectbr").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let ptr_ty = m.ptr_type_in::<0>();
    let void_ty = m.void_type();
    let fn_ty = m
        .function_type(void_ty, [ptr_ty.as_type()])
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
    let dest = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "dest")
        .expect("append block");
    let dest_label = dest.id();
    // Narrow explicitly: after the strict cut an erased `Argument` no
    // longer lifts into a typed pointer position, and this fixture's
    // subject is the retained-`Open`-handle lifecycle below, not the
    // operand typing.
    let addr: PointerValue<'_, llvmkit_ir::SpaceDyn, _> = m
        .resolve(f)
        .expect("live ID")
        .param(0)
        .unwrap()
        .try_into()
        .unwrap();
    let b = IrBuilder::new_for::<Dyn>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let (_sealed, ibr) = b.indirectbr(addr, "").unwrap();

    let _closed = ibr.finish();
    let _ = ibr.add_destination(dest_label);
}
