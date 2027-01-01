# D11 research provenance

LLVMKit-specific out-of-workspace controls. Baseline `d606d50c` and
llvmorg-22.1.4. No production tests or goldens added. See the [production
registry](../../../../../../UPSTREAM.md) and [preceding cases](../../erasure/UPSTREAM.md#incremental-construction).

| Evidence | Provenance and boundary |
|---|---|
| navigation.py | Rust-only LSP navigation of crates/llvmkit-ir/src/ssa_builder.rs. Compare Braun et al. CC 2013, figures 3 and 4, as cited in that file. Upstream C++ has no Rust loan or identity proof. |

## Downstream experiments

| Evidence | Provenance and boundary |
|---|---|
| src/lib.rs, src/history.rs, examples/receipt.rs, cases.py | Rust-only consumer and checked ownership experiment. Extend the previous billing example and `crates/llvmkit-ir/tests/ssa_publication.rs` retired-PHI and changed-predecessor controls. The capture, reassignment, move, visit lifetimes and private alias have no LLVM Rust counterpart. Compare llvmorg-22.1.4 lib/Transforms/Utils/SSAUpdater.cpp, lib/IR/Instructions.cpp PHINode::hasConstantValue, lib/IR/Value.cpp Value::doRAUW, lib/IR/Verifier.cpp visitPHINode, and docs/LangRef.rst for integer addition, conditional branches and PHIs. Reuse ../replay.py tool controls. Hand-evaluated example inputs below are consumer semantics, not upstream goldens. |

### Forward map comparison

[forward.py](forward.py), [probe.rs](probe.rs) and [direct.rs](direct.rs)
reuse the receipt inputs and execution checks above. LLVMKit-specific
accessor and path length measurements on a disposable copy of
`ssa_builder.rs`. Compare its `resolved` map and `resolve` with
llvmorg-22.1.4 include/llvm/IR/ValueHandle.h WeakTrackingVH. LLVM does
not supply this typed Rust identity or SSA session protocol.

### Cycles and late simplification

`examples/{nested,cascade,unseeded}.rs` and `cases.py` extend the
Rust-only loop and strict variable cases in
`crates/llvmkit-ir/tests/ssa_builder.rs`, particularly
`loop_backedge_completes_incomplete_phi_on_seal` and
`sealed_single_pred_cycle_read_errors_for_strict_variable`. Compare
Braun et al. figures 3 and 4 and llvmorg-22.1.4 lib/IR/Instructions.cpp
PHINode::hasConstantValue, lib/IR/Verifier.cpp visitPHINode and
docs/LangRef.rst for integer comparisons, branches, PHI edges and add.
The swap recurrence and prices specify the application semantics.
The order of visits, retirement assertions and strict missing seed
diagnostic are LLVMKit-specific. No imported LLVM fixture.

### Downstream boundary

`controls.py` and `editor_check.py` adapt ../controls.py and
../../emission/editor.py to the receipt and swap programs above.
Rust-only visibility, borrowing, generativity, forgetting, rust-analyzer
and semantically wrong same-type substitutions. No corresponding LLVM
C++ API checks. Use the same LLVM 22.1.4 independent execution pipeline
and the application recurrence, including negative execution controls.

### Visits

`examples/visits.rs` and the delimited comparison count in `forward.py`
are Rust-only measurements of the existing checked_predecessors cache
in crates/llvmkit-ir/src/ssa_builder.rs. See its require_predecessors and
the changed-edge control in crates/llvmkit-ir/tests/ssa_publication.rs.
No upstream performance expectation. The execution oracle is the unchanged
function argument.

### Explicit object and incomplete seal

`examples/keep.rs` adapts ../../erasure/examples/graph.rs and
crates/llvmkit-ir/tests/block_args_terminators.rs typed edges. Compare
llvmorg-22.1.4 lib/IR/Verifier.cpp repeated incoming block checks and
docs/LangRef.rst PHI. `examples/refusal.rs` follows the strict undefined
read tests in crates/llvmkit-ir/tests/ssa_builder.rs and complete_block
in its corresponding source. State at retry and stable identity are
Rust-specific. `nested same` and cases.py specialize the swap experiment
above to equal seeds without asserting an LLVM optimization policy.

### Graph-owned closure

`examples/authority.rs`, `examples/binding.rs` and `gate.py` extend the
Rust-only state fork in ../../erasure/examples/seal_scope.rs. Compare
crates/llvmkit-ir/tests/ssa_publication.rs, block_args_terminators.rs,
and llvmorg-22.1.4 lib/IR/Instructions.cpp SwitchInst::addCase,
lib/IR/Verifier.cpp visitPHINode and include/llvm/IR/IRBuilder.h
CreateBr and CreateSwitch. The execution oracle is the caller's price.
LLVM has no equivalent SSA session restore contract. The graph-local
cell, comparison of raw versus restricted writers and joint run with
the forwarding probe are Rust research only. All source instrumentation
is inside a disposable copy made by forward.py.

### Settlement and exact object lookup

`settle.py` and `settled.rs` reuse the receipt and direct forwarding
comparison above. Compare crates/llvmkit-ir/src/ssa_builder.rs finish,
with_folder_for_function and resolve, plus the llvmorg-22.1.4
ValueHandle.h distinction between exact references and WeakTrackingVH.
The Rust-only experiment removes position from a diagnostic identity
query, checks the consumed owner, refusal recovery and post-release
compiler errors. No upstream expectation of SSA export or history
ownership. The additional navigation.py queries follow admission of
plain, seeded and switch edges, definition checks and the writer's
declaration scope using the existing stdio client.
