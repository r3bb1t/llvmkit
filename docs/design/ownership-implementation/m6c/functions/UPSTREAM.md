# D11 provenance for the multiple-body lab

This directory contains downstream experiments. No production tests or
ports are added. Rust-only hypotheses have no upstream test of Rust loans.
The links below use llvmorg-22.1.4 and are relative to the upstream llvm/
directory. The matching local sources were consulted.

* [Module.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Module.cpp)
  getOrInsertFunction and [IRBuilder.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h)
  CreateCall describe the declaration and insertion roles. LLVMKit preserves
  resolved signatures separately from the right to supply a definition.
* [Value.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Value.h)
  addUse and [Use.h](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Use.h)
  addToList motivate checking users across function boundaries.
* [ProgrammersManual.rst](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/ProgrammersManual.rst)
  on isolation by LLVMContext provides a concurrency comparison. LLVMKit
  owns its own module. LLVM has no prescription for this Rust API.
* navigation.py reuses [symbols.py](../erasure/symbols.py) and the existing
  stdio driver. Results refer to the unmodified Rust production tree at
  8d8d7715, with the repository's Rust 1.96.0 toolchain. Counts depend on
  workspace membership, features and the index. They do not measure costs.
