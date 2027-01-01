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
