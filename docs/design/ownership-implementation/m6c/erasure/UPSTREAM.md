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
| examples/graph.rs and src/bridge.rs | llvmkit-specific subset | docs/design/classified-instruction-operands.md dce_dependencies, crates/llvmkit-transforms/src/scalar/dce.rs erase_dead, crates/llvmkit-ir/tests/block_call_typed.rs build_br_call_seeds_typed_head_phi_and_verifies and block_call_convenience_two_params_verifies. LLVM lib/Transforms/Scalar/DCE.cpp DCEInstruction, test/Transforms/DCE/basic.ll @test, include/llvm/IR/Use.h, lib/IR/Verifier.cpp Verifier::visitBasicBlock and include/llvm/IR/Instructions.h PHINode. Tests Rust snapshot order, omission of non-instructions from scheduling, owner admission and the LLVMKit-specific GlobalValueRef split. No upstream DCE output claim. |
| check.py and controls/graph.json | llvmkit-specific | Negative variations of the same Rust caller for role, visibility, parameter tuple, identity and owner restrictions. LLVM checks PHIs at Verifier::visitBasicBlock and Verifier::visitPHINode. Existing emission/refine/oracle.py controls check the toolchain with invalid return and dominance witnesses (lib/IR/Verifier.cpp visitReturnInst and dominance checks). LLVM tools only verify structural admission of emitted output. |
| examples/frontend.rs, controls/frontend.json and editor_probe.py | llvmkit-specific | Extends emission/refine/roots/examples/{relation,movable,lexical,outer}.rs for source locals and repeated visits. Compare include/llvm/IR/IRBuilder.h CreateZExt, CreateTrunc, CreateMul, CreateAdd and lib/IR/Verifier.cpp cast and binary operator checks. No source-language output oracle. Tests Rust key projections, exact width evidence, scope escape, owner admission and LSP discoverability. |
| examples/arguments.rs, controls/arguments.json, src/arguments.rs, internal.py | llvmkit-specific | Dynamic source ABI and issuer mutations based on crates/llvmkit-ir/tests/block_call_typed.rs block_call_convenience_two_params_verifies and the M6C D13 storage counterexample. Compare include/llvm/IR/DerivedTypes.h IntegerType and PointerType, lib/IR/Verifier.cpp visitPHINode and visitCallBase. These check Rust role projection, runtime arity, owner and shape, with a deliberately altered temporary issuer. No altered graph is emitted. |
