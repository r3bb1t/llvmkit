# Provenance for the panic-freedom study

The baseline is 23ae5804. See [the publication registry](../publication/UPSTREAM.md)
for inherited LLVM 22.1.4 inputs, LLVM IRBuilder and verifier sources,
use multiplicity, constant uniquing and the release operand bound.
The following are LLVMKit-specific external controls with no C++
equivalent. No production tests or test registry entries are added.

* [Rust 1.96.0 B-tree entry](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/collections/btree/map/entry.rs#L411)
  and [B-tree node](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/collections/btree/node.rs#L1058)
  for `origins.py`. Use the matching installed rust-src. The assertions
  belong to the dependency, with the LLVMKit experiment as caller.
* [Rust panic runtime](https://github.com/rust-lang/rust/blob/1.96.0/library/core/src/panicking.rs)
  and [destructors](https://doc.rust-lang.org/1.96.0/reference/destructors.html)
  govern the cleanup analysis. The inspection adds no unsafe code or
  alternate panic strategy.
* [Identity admission](../../../../../crates/llvmkit-ir/src/module.rs)
  and [value IDs](../../../../../crates/llvmkit-ir/src/value_id.rs)
  motivate the Rust-only LSP and cross-owner controls. See also removal
  of the panicking methods in commit 95d73178.

* `integrated.py`, `consumer.rs` are LLVMKit-specific integration,
  cross-owner and compiler controls without a corresponding LLVM test.
  The arithmetic oracle is the fixture 2 × (argc + 42) + 13,
  checked independently with the pinned LLVM tools. Reused cases
  retain their [billing](../erasure/UPSTREAM.md) and
  [reentry](../publication/UPSTREAM.md) provenance.

* `trial.py`, `closed.rs`, `owned_links.rs`, `exercise.rs` and
  `sample.rs` test a Rust-only storage hypothesis and its compiler,
  teardown and performance controls. No upstream representation
  counterpart. [LLVM 22.1.4 add](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#add-instruction)
  defines the wrapping result. Compare the prior [publication
  kernel](../publication/kernel.rs). The fixture's external output is
  twice (argc + 42), executed by LLVM. See Rust 1.96.0
  [OnceCell::set](https://github.com/rust-lang/rust/blob/1.96.0/library/core/src/cell/once.rs#L92)
  and [Box::write](https://doc.rust-lang.org/1.96.0/std/boxed/struct.Box.html#method.write).

* PF-1 and PF-2. [LLVM 22.1.4 VectorUtils.cpp lines 1147–1164](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Analysis/VectorUtils.cpp#L1147)
  specifies the two lane loops. `capacity.rs`, `capacity.py` and
  `shape.rs` are Rust-only layout, checked lane and differential
  controls. C++ SmallVector has no identical Rust layout contract.
  See [Vec::with_capacity](https://doc.rust-lang.org/1.96.0/std/vec/struct.Vec.html#method.with_capacity)
  and [Layout::array](https://doc.rust-lang.org/1.96.0/std/alloc/struct.Layout.html#method.array).

* `gate.py`, `lint.py`, `controls.rs`, `trip.rs`, the allocation
  mutation and the teardown root are Rust-specific enforcement
  experiments. No LLVM test has Rust panic/drop semantics. See
  [LLVM CallGraph](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Analysis/CallGraph.cpp),
  [B-tree replacement guard](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/collections/btree/mem.rs)
  and [Rust GlobalAlloc contract](https://doc.rust-lang.org/1.96.0/std/alloc/trait.GlobalAlloc.html).
  Run the inventory against the root Cargo.lock. Counts depend on
  enabled features, target and Clippy version.

* `bounded.rs` and the two `trial.py` mutations are LLVMKit-specific
  finite state and observer controls for the same pinned add semantics.
  [boxcar 0.2.14](https://docs.rs/crate/boxcar/0.2.14/source/src/vec/raw.rs),
  [std allocation policy](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/alloc.rs#L520)
  and [Arc count limits](https://github.com/rust-lang/rust/blob/1.96.0/library/alloc/src/sync.rs#L2416)
  ground the transitive review. No upstream C++ behavior is inferred
  from these Rust contracts.
