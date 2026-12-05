//! llvmkit-specific compile-fail for the module identity check (D7).
//! `llvm/lib/IR/Verifier.cpp::Verifier::visitInstruction` checks ownership at runtime.

use llvmkit_ir::{InstructionView, Module, ModuleBrand, ReadOnly, Verified};

fn admit<'a, A: ModuleBrand, B: ModuleBrand>(
    owner: &'a Module<A, Verified>,
    inst: InstructionView<'a, B, ReadOnly>,
) {
    let _ = owner.memory_instruction(inst);
}

fn main() {}
