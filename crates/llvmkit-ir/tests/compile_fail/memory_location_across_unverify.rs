//! llvmkit-specific compile-fail for observed access freshness (D1, D8).
//! `llvm/lib/Analysis/MemoryLocation.cpp::MemoryLocation::getOrNone` projects the current operands.

use llvmkit_ir::{DynBrand, Module, Verified};

fn query_then_edit(owner: Module<DynBrand, Verified>) {
    let inst = owner
        .functions()
        .next()
        .unwrap()
        .basic_blocks()
        .expect("coherent function body")
        .next()
        .unwrap()
        .instructions()
        .expect("live block")
        .next()
        .unwrap();
    let access = owner
        .memory_instruction(inst)
        .unwrap()
        .single_access_location()
        .unwrap();
    let _mutable = owner.unverify();
    let _ = access.pointer();
}

fn main() {}
