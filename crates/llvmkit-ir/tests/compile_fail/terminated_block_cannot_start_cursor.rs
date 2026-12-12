//! llvmkit typestate compile-fail (Doctrine D1).
//!
//! A terminated block view is read-only rediscovery. It must not start a
//! lifecycle-producing `BlockCursor`.

use llvmkit_ir::{IrBuilder, Linkage, Module, iter::BlockCursor};

fn main() {
    let mut module = Module::dynamic("terminated-cursor"); let mut key = module.layout_token(); let m = key.module();
    let f = m
        .add_typed_function::<(), (), _>("f", Linkage::External)
        .unwrap()
        .as_function();
    let entry = m.view(f).append_basic_block(&m, "entry");
    let b = IrBuilder::new_for::<()>(&mut key).try_position_at_end(entry).unwrap();
    let (terminated, _ret) = b.ret_void().unwrap();

    let _cursor = BlockCursor::at_start(terminated);
}
