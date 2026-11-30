//! llvmkit-specific compile-fail for the verification boundary (D1).
//! `llvm/lib/Analysis/MemoryLocation.cpp::MemoryLocation::getOrNone` assumes valid IR.

use llvmkit_ir::{DynBrand, InstructionView, Module, ReadOnly, Unverified};

fn admit<'a>(
    owner: &'a Module<DynBrand, Unverified>,
    inst: InstructionView<'a, DynBrand, ReadOnly>,
) {
    let _ = owner.memory_instruction(inst);
}

fn main() {}
