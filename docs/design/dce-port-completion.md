# Completing the LLVM 22.1.4 DCE port

The deliverable is LLVM's new-pass-manager `DCEPass` from
`llvm/lib/Transforms/Scalar/DCE.cpp`, exposed as `dce()` and `dce` in textual
pipelines. The behavior of that pass includes shared deletion predicates,
retention of debug information and optional knowledge retention. The
separately registered `redundant-dbg-inst-elim` and `adce` passes have their
own completion criteria.

## Verified baseline

The comparison used llvmkit at `3e13c36e` and
`opt --version` reporting `22.1.4`. For default DCE, parse the same upstream
input, run `parse_module_pass_pipeline("dce")`, verify the result, and compare
the transformed functions with `opt -passes=dce -S`. Structure and semantics
are the oracle because the printers differ in module headers and attribute
group presentation. Fixture-specific setup follows the upstream `RUN` line.

| Upstream fixture | Observed behavior |
|---|---|
| `llvm/test/Transforms/DCE/basic.ll::test_lifetime_alloca` | LLVM removes the lifetime calls and their alloca. llvmkit retains them. |
| `llvm/test/Transforms/DCE/basic.ll::test` | With input prepared by `opt -passes=debugify -S`, LLVM removes the arithmetic and rewrites its debug expressions. llvmkit retains the arithmetic and the original debug references. |
| `llvm/test/Transforms/DCE/guards.ll::f` | LLVM removes the true guard and its now-unused argument computation. llvmkit retains both. |
| `llvm/test/Transforms/DCE/calls-errno.ll::T` | LLVM removes, for example, the unused call to `log(1.0)`. llvmkit retains it. |
| `llvm/test/Transforms/DCE/op_bundles.ll::dead_readfirstlane_convergencetoken` | LLVM deletes the unused intrinsic and its now-dead convergence token. llvmkit retains both. |
| `llvm/test/Transforms/DCE/intrinsics-nvvm.ll` | LLVM accepts the historical WMMA declaration. llvmkit reports `intrinsic signature mismatch` while parsing it, before DCE runs. |
| `llvm/test/Transforms/DCE/basic-preservation.ll::test` | `opt -passes=dce -enable-knowledge-retention -S` replaces the dead load with a bundled assumption. The current llvmkit pass has no knowledge-retention mode. |

## Crate boundary

`llvmkit-transforms` owns the scalar transformations and built-in textual
pipeline registry. The umbrella exposes them through `llvmkit::transforms`.
`llvmkit-ir` owns the typed runners, mutation capabilities, syntax, and
diagnostic types. Passes use the same Rust handler adapters and editors as
external callers. The transforms crate can use the assembly parser in its
regression tests.

The transforms crate's strict upstream suite runs the original optimizer
pipelines and FileCheck directives from `guards.ll`, `basic.ll`,
`op_bundles.ll`, `calls-errno.ll`, and `basic-preservation.ll`.
Unsupported pipeline steps and mismatched output fail the run.
Local fixtures compare explicit allocation contracts and constrained floating
point exception behavior against LLVM 22.1.4. The libcall, debug-salvage,
knowledge-retention, and NVVM paths remain part of the completion gate below.

## Implementation and acceptance

1. **Port the shared predicates and library dependencies.** Follow
   `llvm/lib/Transforms/Utils/Local.cpp::isInstructionTriviallyDead` and
   `wouldInstructionBeTriviallyDead` in source order. The work includes
   ordinary uses, terminators, EH pads, debug labels, removable allocations,
   the `willReturn` exceptions, `mayHaveSideEffects`, lifetime and assumption
   intrinsics, constrained floating point, free and math libcalls, and ordered
   loads from immutable globals. Use the existing call and attribute model for
   `Instruction::{willReturn,mayHaveSideEffects,mayThrow}`. Supply the
   target, prototype, and builtin checks required by
   `MemoryBuiltins.cpp::{isRemovableAlloc,getFreedOperand}` and
   `ConstantFolding.cpp::isMathLibCallNoop`. Test retained calls alongside
   deletions, including strict FP and errno cases.
2. **Preserve metadata before erasing.** Port `Local.cpp::salvageDebugInfo`,
   including repeated operands and variadic rewrites. Direct locations
   already use expression rewrites, assignment addresses, and kill records
   through `FnPatch::erase_trivially_dead`. Keep record registration intact
   when extending this to `DIArgList`. The
   shared erase primitive already transfers records anchored to a removed
   instruction to its successor, following `DbgMarker::removeMarker`.
   An erase without a successor still needs trailing-marker support outside
   verified non-terminator cleanup. Port
   `AssumeBundleBuilder.cpp::salvageKnowledge` with its LLVM default of disabled
   and an explicit typed option. When retention requires creating
   `llvm.assume`, use the existing capability for module changes. Ordinary DCE
   should retain the CFG preservation guarantee.
3. **Match the worklist behavior.** `DCE.cpp::eliminateDeadCode` scans in
   original instruction order, defers newly dead operand definitions, and
   drains them last-in first-out with duplicate suppression. Its
   `DebugCounter::shouldExecute` gate remains part of opt driver parity.
   Preserve that
   ordering because it affects successive debug-expression rewrites. The pass
   runner should preserve the existing no-change report and the CFG on edits.
4. **Run the upstream fixtures at their real entry points.** Use the exact
   LLVM 22.1.4 `RUN` and `CHECK` expectations. The default synthetic
   `debugify` pass lets the original `basic.ll` pipeline run through the
   textual entry point.
   Resolve the NVVM parser prerequisite before closing the port. The old
   overload spelling reaches `AutoUpgrade.cpp::upgradeIntrinsicFunction1`
   and `Intrinsics.cpp::Intrinsic::remangleIntrinsicFunction`, which derive
   the canonical name from the recognized intrinsic ID and parsed signature.
   Exercise the Rust and textual entry points and verify their output IR.
   The optimizer's textual pipeline includes the gate from
   `StandardInstrumentations.cpp::OptNoneInstrumentation::shouldRun`.
   The differential fixture checks that a nested optimizer pipeline skips
   DCE on an `optnone` function and still runs `require<domtree>`. Direct
   invocation of DCE retains LLVM's pass-level semantics.
   Keep `dbg-value-removal.ll` with
   `redundant-dbg-inst-elim`, as its `RUN` line specifies.

The MemorySSA example exercises a same-block load rewrite. The full memory
optimization target is `EarlyCSEPass`, including `early-cse<memssa>`. Its
separate work includes dominator-scoped availability, call and memory
matching, metadata handling, and the MemorySSA behavior its upstream
fixtures depend on.
