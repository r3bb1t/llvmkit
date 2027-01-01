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

* [lab.py](lab.py) calls prepare from the earlier
  [combined experiment](../functions/combined_check.py), reusing the graph seal,
  SSA history probe and three fault injections in an isolated workspace.
  It derives a private re-entry helper from SsaCursor::position and uses
  the pre-existing trusted positioning primitive. It adds generativity
  1.2.1 to the copy and instruments selected production paths. Compare
  [the plain window](../functions/window.rs) and [original lowering](../../../../../crates/llvmkit-ir/src/ssa_builder.rs).
* positions.rs, client.rs and exercise.py use an original branch-sensitive
  source calculation. The equal and unequal branches, unchanged join
  and recursively simplified PHI are Rust-specific composition tests of
  the pinned semantics above. The source computation supplies expected
  arithmetic independently from graph traversal. The previous
  [external runner](../growth/replay.py) invokes assembly, use-list checks,
  verification, O2 and lli. Never execute an interrupted module.

* [stress.py](stress.py) adds eight dependent uses after potential
  retirement. One case repeats the original read, the other alternates
  it with the unchanged fee. These synthetic Rust workloads compare
  resolving only the relevant forwarding chain against the same
  arithmetic oracle. The empty-map test, one-entry memo and layout
  measurements are experimental choices with no upstream ABI claim.

* [controls.py](controls.py) and [consumer_lsp.py](consumer_lsp.py) are
  original Rust borrow, origin, privacy and editor checks on this same
  consumer. The LSP transport comes from [editor.py](../emission/editor.py).
  LLVM's C++ builder does not specify Rust aliasing or completion lists.

* [mutants.py](mutants.py) compiles three original alterations of
  client.rs in a temporary directory. The hidden assignment and two
  wrong-source checks target LLVMKit-specific invariants. Each output
  oracle follows the arithmetic above with the specified operand change.
  Neither LLVM verifier success nor optimizer agreement is the oracle.

* [chain.py](chain.py) adds a second read, shared by two use sites
  separated by an upstream seal. It targets the two recursive cases in
  SsaBuilder::try_remove_trivial_phi and the path compression in
  SsaBuilder::resolve. SSAUpdater and Value.cpp above motivate the use
  distinction. Forwarding and these optional caches are specific to Rust.

* The later winner cut in lab.py uses the earlier combined_check.fault
  hook with a nonempty forwarding map. The repeated observation control
  in mutants.py varies only the number of lookups before the same next
  transition. Both are Rust-specific interruption and purity tests.

* [prefix.rs](prefix.rs) and [prefix.py](prefix.py) adapt
  [block_call_typed.rs](../../../../../crates/llvmkit-ir/tests/block_call_typed.rs),
  specifically typed_empty_parameters_retire_without_adding_automatic_incomings
  and build_br_call_seeds_typed_head_phi_and_verifies. Use a one-element
  schema and consume the original result both before and after a manual
  head insertion. No pass or erasure is required. The LLVM LangRef PHI
  prefix and add semantics above give 2 × argc + 1. Schema retirement
  is a Rust-specific expectation.

* [suite.py](suite.py) runs the existing checks above in one temporary
  build. The individual programs and their sources at `7e37e81a` are
  unchanged. The production LSP trace runs separately.
