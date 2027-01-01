# Which SSA definition did I keep?

Research starting at `d606d50c` on feature-71/m6-in-progress. The
[previous caller](../README.md) already distinguishes the uses repaired
by SSA from guesses that have no entry in the graph. The [state fork](../README.md#a-stale-state-can-still-publish-an-edge)
is the regression to beat. Production and M7 remain paused.

## Questions to test

* Does keeping just a variable or a block and variable identify the
  operand read before a later write? Can local arithmetic avoid exposing
  provisional identity? Compare keeping the actual instruction alive,
  a separate binding, and following simplification explicitly.
* Can an exclusive graph owner reject a late edge submitted from an
  otherwise valid snapshot after another visit closed the target?
* Does successful sealing settle identity, incoming values, both or
  neither when the inputs are cyclic? Exercise nested loops and revisit
  the same saved definition after several simplifications.
* Which checks are still necessary, and what can be settled once per
  origin, visit or edge? Compare execution as well as structural IR.

## Source boundaries

In [ssa_builder.rs](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs)
the owner of a variable declaration matters independently of the function.
`write_variable` updates the current binding. `read_variable_in` first
checks the admitted block, then uses that binding, creates a pending
PHI or chases predecessors. `try_remove_trivial_phi` can replace users,
retire an identity and revisit dependent PHIs recursively. `resolve`
follows a separate forwarding map and compresses the traversed path.
`Module::resolve` must continue to identify the original object only.
Use `python3 navigation.py` here with rust-analyzer 1.96.0. Compare with
[production admission](../navigation.py).

LLVM 22.1.4 [WeakTrackingVH](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/ValueHandle.h#L198-L209)
can follow replacement and is unsuitable as a mutable map key.
[SSAUpdater](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/Transforms/Utils/SSAUpdater.cpp)
distinguishes availability at a position from the definition at block
end. The [PHI query](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Instructions.cpp#L200-L216)
reasons about materialized incoming values. None of these gives a
cloned construction session the right to add a predecessor. The Rust
research narrows forwarding to authorized SSA simplification.
