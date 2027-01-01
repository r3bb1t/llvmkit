# Checking the exact LLVM revision

Use `llvm-as` followed by `opt -passes=verify -disable-output` from
[LLVM 22.1.4](https://github.com/llvm/llvm-project/tree/llvmorg-22.1.4/llvm).
The runner checks both version strings, assembles the caller's output
and reads the resulting bitcode in a separate process. A deliberately
wrong return must fail assembly. A non-dominating use assembled with
verification explicitly disabled must fail the separate verifier.
The generated functions are never executed.

For example on Linux x86-64, the binaries in this session came from
the conda-forge packages `llvm-tools-22=22.1.4=h3b15d91_0` and
`libllvm22=22.1.4=hf7376ad_0`. A compatible prefix also needs the
runtime libraries for these packages. No package is installed into
LLVMKit. The tool suffix may depend on packaging.

```sh
export LLVM_AS=/path/to/bin/llvm-as-22
export LLVM_OPT=/path/to/bin/opt-22
python3 oracle.py
```

See [llvm-as](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/tools/llvm-as/llvm-as.cpp)
and [Verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp).
Acceptance proves structural verification of the tested modules. It
cannot prove equivalence or that all possible callers emit valid IR.
