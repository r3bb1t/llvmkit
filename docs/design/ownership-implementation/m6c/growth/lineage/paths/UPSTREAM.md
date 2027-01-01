# D11 provenance for application paths

External Rust research based on f3dce339 and LLVM 22.1.4. No production
tests or goldens. Follow the [preceding controls](../UPSTREAM.md).

* navigation.py uses rust-analyzer on LLVMKit's Rust SSA, builder and
  position paths. Compare llvmorg-22.1.4 lib/IR/Dominators.cpp,
  lib/IR/Verifier.cpp verifyDominatesUse and visitPHINode, and
  lib/Transforms/Utils/SSAUpdater.cpp. Neither the Rust session boundary
  nor Rust editor navigation has a C++ counterpart. Caller references
  and revisions are recorded in [the study](README.md#source-boundaries).

## Disposable copy

* prepare.py calls the factored setup from ../gate.py. It reuses the
  [graph-local closure experiment](../README.md#where-the-seal-must-live),
  the [forwarding query](../probe.rs) and original registration and
  simplification implementation. Counts are Rust-only diagnostics at the
  existing code paths. The old block payload declaration is copied into
  the same compiler invocation under a distinct private name.
* availability.rs and history.rs extend the previous direct adapter.
  Compare llvmorg-22.1.4 lib/IR/Dominators.cpp block and use dominance,
  include/llvm/IR/Dominators.h and lib/IR/Verifier.cpp. LLVM operates on
  a particular graph. Proof under future allowed appends, destination
  binding and history lifetime are LLVMKit-specific. Compare
  crates/llvmkit-ir/src/ir_builder/position.rs and ssa_builder.rs.
* attached.rs, examples/layout.rs and study.py examine Rust-owned
  representations of SsaState::for_function and compare the same ordinary
  IR using llvmorg-22.1.4 include/llvm/IR/IRBuilder.h CreateBr, CreateAdd
  and CreateRet. The consumer returns argc + 1. No upstream expectation
  about Rust layout or branch checking cost. All comparisons use the
  preceding LLVM execution harness and unmodified operand registration.

## Path schedules and incoming sources

* examples/fork.rs, study.py and the optional construction component
  exercise the Mergen and bin_lift patterns linked above. These are
  LLVMKit-specific ordinary Rust queue, ownership transfer, scoped
  reentry and schedule controls. Compare ../examples/receipt.rs and
  crates/llvmkit-ir/tests/ssa_builder.rs for incomplete PHIs and
  late predecessor insertion. The application formulas specify results.
* examples/manual.rs and original.py follow
  crates/llvmkit-ir/tests/block_call_typed.rs, llvmorg-22.1.4
  docs/LangRef.rst for PHI and br, lib/IR/Dominators.cpp and
  lib/IR/Verifier.cpp verifyDominatesUse. The wrong-source case mutates
  only the selected binding. Both verifiers reject it independently.
  No upstream golden or assumption about diagnostic wording is imported.
