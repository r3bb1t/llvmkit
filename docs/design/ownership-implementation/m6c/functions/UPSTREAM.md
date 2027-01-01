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

* Cargo.toml, src/lib.rs and examples/frontend.rs extend the earlier
  [lineage adapter](../growth/lineage/src/lib.rs) against the unchanged
  dependency. Compare the repository's tests/builder_call.rs typed call,
  tests/scalar_cleanup_passes.rs global address and test cases in
  ssa_builder.rs. [Verifier.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp)
  checks calls, dominance and incoming edges. [LangRef.rst](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst)
  describes call, add, load, br, phi and ret. The tariff function, schedules,
  duplicate attach, movement, same-signature wrong call, reverse-list counts
  and recurrence oracle in replay_frontend.py are original downstream
  hypotheses. Reuse [replay.py](../growth/replay.py) to check LLVM 22.1.4
  output externally. The tools do not define the expected tariff.

* examples/incremental.rs, controls.py and consumer_lsp.py reuse the
  [previous caller compile harness](../growth/lineage/paths/caller_controls.py)
  and [editor driver](../emission/editor.py). The split, competing loans,
  thread traits, method discovery and DerefMut comparison are Rust-only
  controls. The generated pair of fee stages and later extension are
  original frontend examples following the same LLVM call and arithmetic
  semantics above. The oracle adds both fee series to input plus ten.
  The external tools see complete code only. Refused inputs stay local.

* examples/rounds.rs compares the native typed builder and three ways of
  using the restricted adapter. Compare tests/ownership_boundaries.rs for
  position_at_end_dyn, tests/builder_call.rs and the same LLVM call and
  arithmetic definitions. The number of stages, reversed round order and
  sum oracle are original. examples/layout.rs measures Rust representations,
  with no upstream ABI claim. measure.py follows the private copy pattern
  in [forward.py](../growth/lineage/forward.py) and adds only trace points
  to temporary sources. Its event counts describe this checkout, not LLVM.

* window.rs, window_client.rs and window_check.py are a disposable
  position-retention probe. Compare the checked position_at_end_dyn
  and position_at_end_trusting_same_module seam, SsaCursor::position,
  tests/position_door_drift.rs and the same LLVM call and use rules.
  No C++ test specifies the generative Rust interface. The probe must
  match the unchanged alternating binary's emitted IR and the independent
  arithmetic oracle. The negative Rust examples concern disjointness,
  escape, exclusive access, irreversible transitions and privacy.

* examples/independence.rs checks a mistaken use of the existing
  SsaBuilder::finish by the earlier research harness. The Rust effect
  of an observer on a sibling's incoming-edge state has no upstream
  equivalent. Compare the explicit completion loop in ssa_builder.rs.
  The executed function is the identity by the semantics of call, br
  and ret in the pinned LangRef.

* combined_check.py reuses the [graph closure experiment](../growth/lineage/gate.py),
  [private SSA forwarding probe](../growth/lineage/probe.rs) and the
  [interruption approach](../growth/faults.py). capture.rs limits retained
  values to the original block. combined.rs is a new downstream composition
  of the earlier cases, with an independent branch-sensitive arithmetic
  oracle. Compare llvmorg-22.1.4 LangRef phi incoming uses, call, add, ret and
  [Verifier.cpp](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp).
  Rust unwinding between registration and linkage, private receipts and
  refusing access through a sibling have no upstream LLVM test equivalent.
