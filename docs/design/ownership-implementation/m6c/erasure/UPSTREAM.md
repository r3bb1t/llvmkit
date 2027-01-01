# Research provenance

D11 supplement to the [test registry](../../../../../UPSTREAM.md).
The reference tree here is llvmorg-22.1.4 under llvm/. These are
out-of-workspace research programs. They add no workspace tests or LLVM
goldens. A Rust rejection, layout or call graph is a property of this
compiler and implementation. It cannot serve as a reference answer for IR.

| Evidence | Kind | Source and boundary |
| --- | --- | --- |
| API inventory | llvmkit-specific | d16a033b, crates/llvmkit-ir/src/{lib,value,value_id,use,instruction}.rs and consumers. Compare include/llvm/IR/{Value,User,Use,Type}.h and lib/IR/{Value,User,Use,Type}.cpp for the upstream hierarchy and use chain. Public Rust projections and trait leakage are Rust questions. |
| examples/baseline.rs, private.rs, supertrait.rs | llvmkit-specific | Rust method lookup, privacy and GAT normalization. Compare include/llvm/IR/Value.h Value and lib/IR/Value.cpp. No LLVM result is asserted. |
