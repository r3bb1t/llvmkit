# D11 register

The experiments in this directory are new research controls. No LLVM tests are copied. Any input also used in a prior lab carries the provenance recorded in its UPSTREAM.md. All benchmark assertions are external controls. No experimental API is a production safety claim.

* bridge.py instruments isolated local copies of crates/llvmkit-ir/src/{pass_context,module,verifier}.rs and reuses pass-lab/bench.rs on top of pass-lab/overlay.py all. Reference semantics are LLVM 22.1.4 lib/IR/{Verifier,Instruction,Value}.cpp, lib/Transforms/Scalar/{DCE,InstSimplifyPass}.cpp and lib/Passes/StandardInstrumentations.cpp. Compare actual modules with external opt, verification, execution and order tools. No LLVM linked into Rust.

* trials.py extends pass-lab/inputs.py with original direct-call, shared-global, repeated diamond and unsupported XOR controls. The existing many shape comes from that generator. Expected observations are from canonical output, verify-uselistorder and three external executions in each case. Counters in evidence/bridge.txt are the measured differences in whole walks, function checks, successful witnessed erasures and witnessed replacements inside each action. They do not include the two full audits. The trial's checks of output digests do not replace the behavioral oracle. See [external investigation](SOURCES.md).
