# Provenance

LLVMKit `9247ef3b` and llvmorg-22.1.4. The Rust ownership, constructor
and retention controls have no C++ counterpart. [navigation.py](navigation.py)
uses the [existing stdio queries](../erasure/symbols.py). Compare
[block_call_typed.rs](../../../../../crates/llvmkit-ir/tests/block_call_typed.rs)
and the [prior prefix test](../positions/prefix.rs).

* [LangRef](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst)
  specifies edge uses, head placement, branch, switch and PHI semantics.
* [Verifier.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp)
  checks predecessor multiplicity and identical operands from a repeated
  source. [AmbiguousPhi.ll](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/test/Verifier/AmbiguousPhi.ll)
  supplies the wrong-input control. LLVM has no public block argument
  signature separate from its PHIs.

* [lab.py](lab.py) uses the [graph closure study](../growth/lineage/gate.py),
  [prior fault hooks](../functions/combined_check.py) and [placement
  probe](../growth/lineage/paths/availability.rs). It specializes automatic
  head placement, the removal boundary and termination in a temporary
  checkout only. [mixed.rs](mixed.rs) attaches to ssa_builder.rs.
* [client.rs](client.rs) and [exercise.py](exercise.py) extend the
  [previous join](../positions/client.rs) with a real typed declaration
  and a repeated switch. Compare the production SSA switch occurrence
  tests in [ssa_builder.rs](../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
  and LLVM's [SSAUpdater.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Transforms/Utils/SSAUpdater.cpp).
  The source arithmetic supplies independent expected answers. No LLVM
  fixture covers typed Rust declaration survival under private simplification.

* [Mixed loop](client.rs) builds on the [carried consumer](../growth/lineage/paths/examples/carried.rs)
  and LLVM's [PromoteMemoryToRegister.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Transforms/Utils/PromoteMemoryToRegister.cpp)
  treatment of repeated predecessors and simplifying inserted PHIs.
  The two roles, scheduling order and transfer of a Rust owner between
  threads are LLVMKit-specific. A separate integer loop in exercise.py
  supplies the oracle.

* [alternatives.py](alternatives.py) uses the same source expression
  with the three representation policies. Compare the earlier
  [prefix fixture](../positions/prefix.rs) and LLVM's
  [Value.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Value.cpp)
  replacement behavior. The final-case refusals adapt AmbiguousPhi.ll,
  the [sibling control](../growth/lineage/paths/examples/manual.rs)
  and the graph-closure cases. LLVM has no owner, snapshot or reborrow
  equivalent. These are explicit Rust-specific controls.

* [checks.py](checks.py) reuses the [compiler harness](../positions/controls.py)
  for Rust-only type errors and the deliberately legal i32 swap. With
  a = fee and second = n the alt result is 3 × fee + 2 × n + n + 1 + cost.
  [consumer_lsp.py](consumer_lsp.py) uses the [stdio client](../emission/editor.py).
  Diagnostics and method visibility have no LLVM counterpart.

* [original.py](original.py) compares [claims.rs](claims.rs) and
  [exclusive.rs](exclusive.rs) against production. The nearest Rust
  controls are the [application binding experiment](../growth/lineage/examples/binding.rs)
  and SsaState::for_function's documented first-block check. LLVM
  Verifier.cpp requires a terminator. It has no durable Rust SSA claim
  primitive. [heterogeneous.rs](heterogeneous.rs) adapts
  block_call_convenience_two_params_verifies in block_call_typed.rs to
  different integer widths and uses the executable's argc as argument.

* The two-destination scatter schedule uses the switch and PHI
  obligations above. Its Rust-specific control is the time of first
  demand relative to graph closure. The independent computation uses
  twice the first argument plus the second argument and the path fee.

* [suite.py](suite.py) runs the archived join, loop, ordering,
  simplification and compile checks plus downstream LSP in one clean
  build. The grouped alternative after 7f656a75 applies the same
  switch and PHI occurrence law. The structural cost comparison counts
  adapter events only. No LLVM operation-count expectation is implied.
