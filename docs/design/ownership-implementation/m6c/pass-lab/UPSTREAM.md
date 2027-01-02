# Sources and scope · D11

The independent inputs in inputs.py, front.rs and the later controls in this directory are new research fixtures, with no imported LLVM test cases. The benchmark asks real libraries to run on these inputs. Expected outputs come from direct comparison against pinned LLVM 22.1.4 and independent graph and execution oracles. No LLVM linkage in any Rust crate.

Read paths relative to llvmorg-22.1.4/llvm. Relevant pairs are include/llvm/IR/{PassManager,Dominators,PassInstrumentation}.h with lib/IR/{Dominators,PassManager}.cpp and include/llvm/{IR/PassManagerImpl,Support/GenericDomTreeConstruction}.h, include/llvm/Analysis/{MemorySSA,AliasAnalysis,DemandedBits,ValueTracking}.h and corresponding lib/Analysis implementations, lib/Passes/{PassBuilder.cpp,PassRegistry.def}, lib/Transforms/Scalar/{DCE,InstSimplifyPass}.cpp. Storage comparisons use include/llvm/ADT/{SmallVector,DenseMap,SmallPtrSet,BitVector,SetVector}.h. These are behavioral references and external measurement targets. Experimental alternatives are independent Rust designs. Keep upstream read only.

The tree alternative uses reverse postorder intersection from Cooper, Harvey and Kennedy, *A Simple, Fast Dominance Algorithm* (Rice TR-06-33870), with iterative interval numbering. oracle.rs is an original vertex-removal check with LLVMKit's existing unreachable semantics. overlay.py edits disposable copies only. The DCE scratch variant retains the production last-occurrence ordering and LLVM DCE.cpp LIFO contract. No production tests are altered. Rust fixture output order is checked separately from execution. The early parser refusal in audit.txt is an Err reported by an external assertion, not a panic inside the parser.

The local references below are pinned to 1c80ea14. The overlay scripts copy sources to executable scratch and make changes only there.

| Subject | LLVMKit read paths relative to crates | LLVM 22.1.4 reference |
|---|---|---|
| Identity and edits | llvmkit-ir/src/{instruction,pass_context,module}.rs, llvmkit-ir/tests/mutation_basic.rs | lib/IR/{Instruction,Use,Value,BasicBlock}.cpp, include/llvm/IR/Instructions.h |
| Pass checks | llvmkit-ir/src/{pass_manager,pass_manager/analysis_manager,pass_handler,verifier}.rs | lib/IR/{PassManager,Verifier}.cpp and include/llvm/IR/PassManagerImpl.h |
| Providers | llvmkit-ir/src/dominators.rs, analysis.rs and analysis/{memory_ssa,alias_analysis_evaluator,demanded_bits,value_tracking}.rs | lib/Analysis/{MemorySSA,AliasAnalysisEvaluator,DemandedBits,ValueTracking}.cpp and lib/IR/Dominators.cpp |
| Pipeline selection | llvmkit-transforms/src/passes/pass_builder.rs, scalar/{dce,inst_simplify_pass,redundant_loads}.rs, utils/promote_memory_to_register.rs | lib/Passes/PassBuilder.cpp, lib/Transforms/Scalar/{DCE,InstSimplifyPass}.cpp, lib/Transforms/Utils/PromoteMemoryToRegister.cpp |

LLVM's small vectors and small pointer sets avoid heap setup on bounded packets. DenseMap trades sparsity for open-addressing locality. BitVector is attractive over bounded dense numbering. SetVector-style scheduling separates deterministic order from membership. The DCE scratch probe keeps the real queue and coalesces only duplicate candidates. The independent graph experiment separates a Vec schedule from bitset, sparse or hashed membership. No raw LLVM pointer, hash sentinel or unchecked subscript becomes an LLVMKit consumer contract.

The split driver splices the existing LLVMKit test fixture from the same checkout (see edit.py). Motion uses the placement contract exercised in mutation_basic.rs. Additional controls use the real API, fresh generated inputs and hand-derived expected answers. No upstream source is redistributed. Cases targeting missing passes are identified in RESULTS rather than being represented by a weaker algorithm.
