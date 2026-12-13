//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! A terminated block view is read-only rediscovery. It must not start a
//! lifecycle-producing `BlockCursor`.

use llvmkit_ir::{IrBuilder, Linkage, Module, iter::BlockCursor};

fn main() {
    let mut module = Module::dynamic("terminated-cursor").expect("create test module");
    let mut key = module.layout_token();
    let m = key.module();
    let f = key
        .globals()
        .add_typed_function::<(), (), _>("f", Linkage::External)
        .unwrap()
        .as_function();
    let entry = m
        .resolve(f)
        .expect("live ID")
        .append_basic_block(&mut key, "entry")
        .expect("append block");
    let b = IrBuilder::new_for::<()>(&mut key)
        .try_position_at_end(entry)
        .unwrap();
    let (terminated, _ret) = b.ret_void().unwrap();

    let _cursor = BlockCursor::at_start(terminated);
}
