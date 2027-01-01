# Provenance for the position experiments

Research clients and temporary probes only. No production tests or changes.
Use the sources at f7ede016 and llvmorg-22.1.4.

* navigation.py uses the [stdio driver](../erasure/symbols.py). References,
  definitions and field hover describe the actual Rust implementation. The
  construction code in ssa_builder.rs cites Braun et al. for recursive
  reads, sealed blocks, memoization and trivial-PHI removal.
* [SSAUpdater.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Transforms/Utils/SSAUpdater.cpp)
  distinguishes HasValueForBlock and GetValueAtEndOfBlock. Compare
  GetValueInMiddleOfBlock and the PHI-edge special case in RewriteUse.
  These inform the distinction between an observation, a demand for a
  definition and a use. They do not specify LLVMKit's session API.
* [Value.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Value.cpp)
  doRAUW and replaceAllUsesWith describe changing uses. The choice to
  retire a definition and maintain private SSA history is separate.
  [LangRef](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst)
  specifies PHI placement, incoming use, integer add, call and branch semantics.
  No upstream test specifies retention across Rust loans or the purity of
  a private construction query.
