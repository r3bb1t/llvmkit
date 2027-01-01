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

## Loop, independent paths and finite completion family

* examples/carried.rs adapts the loop control in ../examples/nested.rs
  to a header, carried sum and a latch. The three schedules change only
  observation reuse. examples/bypass.rs extends the late predecessor
  control in ../examples/cascade.rs. Compare llvmorg-22.1.4
  lib/IR/Dominators.cpp, lib/IR/Verifier.cpp and docs/LangRef.rst for
  integer addition, conditional branches and the PHI edge use. The
  application equations are in the [research notes](README.md).
* examples/enumerate.rs and oracle_paths.py are a Rust-only finite
  differential check of availability under future extensions, with
  repeated targets and cycles. Compare LLVM 22.1.4
  unittests/IR/DominatorTreeTest.cpp and
  crates/llvmkit-ir/src/ir_builder/position.rs. The independent Python
  oracle uses only forward reachability. No cyclic arbitrary IR is
  executed. The count follows from the explicitly enumerated domain.

## Compiler and editor controls

caller_controls.py and consumer_lsp.py use the existing Rust mutation
and LSP approaches from ../controls.py and ../editor_check.py. The
positive caller, alternative application assignment and expected
compiler rejections exercise Rust ownership and application intent.
The same fork formula with the doubled fee yields 6 for the repeated
open-block case. No corresponding LLVM C++ consumer contract exists.
The revised finite check is the same oracle as at 818cbed9.

## Implicit reuse

memo.py and memo.rs add an optional one-entry proof cache to the
disposable SSA component and remove explicit proof management from the
carried example. examples/saved.rs reuses the pending-PHI retirement
scenario of ../examples/receipt.rs across a different block. Compare
llvmorg-22.1.4 lib/IR/Value.cpp Value::doRAUW, lib/IR/Dominators.cpp
and the loop references above. Cost counters, placement alternatives
and re-resolution of a captured operand are Rust-only controls.
The saved example returns 2n + 1 on the first path and n on the second.
