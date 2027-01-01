# D11 provenance for application paths

External Rust research based on f3dce339 and LLVM 22.1.4. No production
tests or goldens. Follow the [preceding controls](../UPSTREAM.md).

* navigation.py uses rust-analyzer on LLVMKit's Rust SSA, builder and
  position paths. Compare llvmorg-22.1.4 lib/IR/Dominators.cpp,
  lib/IR/Verifier.cpp verifyDominatesUse and visitPHINode, and
  lib/Transforms/Utils/SSAUpdater.cpp. Neither the Rust session boundary
  nor Rust editor navigation has a C++ counterpart. Caller references
  and revisions are recorded in [the study](README.md#source-boundaries).
