# Forking the application while keeping one construction owner

Research after [f3dce339](../README.md). Only the research crate and
disposable experiments belong to this study. No production or M7 work.

**Approved.** Three identity roles, private provisional PHIs, explicit
typed SSA retention, construction-limited history and authoritative
sealing. The location of the mutable SSA bindings and the rules for
reusing a retained operand at another position are under review.

## Questions

* Can two independent jobs assign the same variable in different blocks,
  run in either order and merge without restoring writable SSA state?
  Compare the earlier [single-block fork](../examples/binding.rs).
* Which cross-block facts survive late edges and PHI replacement? Check
  a sibling, a loop and a value legal only on an incoming edge.
* What storage and checks does an ordinary caller pay with inline,
  lazy and structurally associated SSA state? Can an owning session move
  between workers while calls retain ordinary Rust borrowing?

## Source boundaries

[Mergen](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp#L698-L746)
copies registers, flags, buffered facts, assumptions, a counter and a
source block. It can replace an application snapshot from the same
source. That convention cannot determine LLVM edge multiplicity.
[bin_lift Session](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/session.rs)
owns the driver's policy. The [builder trait](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-core/src/ir.rs)
and its [backend](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/src/builder.rs)
motivate a consumer whose state outlives a writer. These are application
examples. They supply no library-level meaning for copying a binding.

In [ssa_builder.rs](../../../../../../../crates/llvmkit-ir/src/ssa_builder.rs),
`current_def` is already keyed by block and declaration. Different
destinations can retain distinct assignments. A restored copy for the
same block can lose an intervening assignment without any change to
the edge list. [Position checks](../../../../../../../crates/llvmkit-ir/src/ir_builder/position.rs)
can report unknown on open graphs. Unknown is insufficient for a new
direct use. The [LLVM 22.1.4 dominance rules](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Dominators.cpp)
place a PHI operand's use on the incoming edge. They also distinguish
special results such as invoke. The initial grammar is ordinary i32
computations and automatic SSA.

Run `python3 navigation.py` here for [LSP source navigation](navigation.py).
See [provenance](UPSTREAM.md).
