# Can an ordinary writer keep returning values after a failed edit?

[Index](README.md) · [Source inventory](sites.md) · [Fault trial](publication.rs) · [Prior preparation trial](../../experiments/publication.rs)

**D5, D7, D8, D9, D13 and D17.** Preserve the existing interruption
barrier. An exclusive borrow rules out a second safe borrower. It cannot
prove that a previous operation on the same writer completed. A caller can
catch an unwind *inside* a callback and continue using a borrowed writer.

```text
prepare                 private writes                         observe
inputs, folder, names   node + both uses + revision + log       consumer
       │                           │                              │
unwind keeps prefix     interrupt → deny reads and new writes    keep commit
```

### What was traced

Run `python3 gates.py` at LLVMKit source `e9b0f0af`. [The inventory](sites.md)
links 95 locations after excluding 31 explicit test sites. They include
a forwarding method and a separate constant-use marker. This is a lexical
audit of calls to the named gates. The counts are neither independent
operations nor a proof that an unguarded write cannot exist.

| Path | Implication for an infallible operation |
| --- | --- |
| [Ordinary, scoped and SSA positions · `append_admitted_value`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs) | A name changes the publication path. Trace both the unnamed insertion and [symbol table callback · `insert_local_name`](../../../../../../crates/llvmkit-ir/src/value_symbol_table.rs). Finish conversions and folder selection before writes. |
| [SSA · `terminate`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs) and [parameterized branches · `begin_seeded_terminator`](../../../../../../crates/llvmkit-ir/src/ir_builder.rs) | Prepare the terminator, every successor occurrence, PHI input and use together. A separately fallible second insert breaks atomicity. |
| [CFG plans · `apply`](../../../../../../crates/llvmkit-ir/src/cfg_edit_plan.rs) and [region clones · `clone_region`](../../../../../../crates/llvmkit-ir/src/region_clone.rs) | Admission precedes arming, but allocations and internal invariant branches remain in the armed interval. [Updates become visible together · `complete_cfg_changes`](../../../../../../crates/llvmkit-ir/src/pass_context.rs). Keep recovery. |
| [Instructions · `replace_all_uses_in`](../../../../../../crates/llvmkit-ir/src/instruction.rs), [switches · `record_case`](../../../../../../crates/llvmkit-ir/src/instructions.rs) and [passes · `replace_operand_erased`](../../../../../../crates/llvmkit-ir/src/pass_context.rs) | Authority extends beyond a block's cursor. A surviving ID need not have the same operands. Erased IDs must stay retired. |
| [Declarations · `build`](../../../../../../crates/llvmkit-ir/src/function.rs), [types · `define_body`](../../../../../../crates/llvmkit-ir/src/module/identified_types.rs) and [flags · `write_flag`](../../../../../../crates/llvmkit-ir/src/module/named_metadata.rs) | Recheck facts affected by late changes, including existing uses. Metadata and generic setters cannot bypass the check. |
| [Constant users · `publish_constant_user`](../../../../../../crates/llvmkit-ir/src/llvm_context.rs) | Reverse uses may change with no body write. This route has a distinct interruption bit and contributes to the analysis revision. |

Rust-analyzer calls at the same revision, in the checkout.

Run `python3 lookups.py` here with the repository’s `ra` helper available.
[The script](lookups.py) locates calls by enclosing function and expression.

### The two questions an editor must ask

1. **Is this still the target I matched?** Validate the owner, target,
   liveness and any captured operand, successor or attachment identity.
   A branch redirected away and then back may print identically while
   the old edit proposal has expired. Use [current target dependencies · `admit`](../../../../../../crates/llvmkit-ir/src/instruction.rs).
2. **Are the premises of my decision still true?** An unrelated add may
   leave that branch untouched while expiring a whole-function analysis.
   [Observation · `analysis_revision`](../../../../../../crates/llvmkit-ir/src/module.rs) fences revision reuse.
   [A writer · `begin_publication`](../../../../../../crates/llvmkit-ir/src/module/publication_authority.rs) can coalesce a
   charge only until observation. Compare the owner as well as generation,
   edit revision and constant-user state. [The analysis manager · `invalidate_after_edit`](../../../../../../crates/llvmkit-ir/src/pass_manager/analysis_manager.rs)
   also handles explicit preservation and repair. A pass report must refer
   to the correct run. A bare ID supplies none of these extra premises.

The actual [CFG test · `cfg_plans_recheck_explicit_analysis_and_computation_premises`](../../../../../../crates/llvmkit-asmparser/tests/cfg_edit_plan.rs)
exercises both. A plain matching branch survives an unrelated operand
edit, the analysis-dependent plan expires, and a restored operand still
invalidates an older captured computation. On SSA re-entry also compare
[the recorded predecessor set and current body · `require_predecessors`](../../../../../../crates/llvmkit-ir/src/ssa_builder.rs).
Conservatively invalidate unproved analysis dependencies. Keep established
type facts during append. A fact inferred by folding over a growing set
of predecessors needs a more specific lifetime.

Compare [LLVM 22.1.4 invalidation · `AnalysisManager::invalidate`](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/PassManager.h),
[main · `AnalysisManager::invalidate`](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/include/llvm/IR/PassManager.h) and
[replacement of uses · `Value::doRAUW`](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/lib/IR/Value.cpp). LLVMKit's extra
requirements cover Rust ownership and recoverable operations.

### Faults and representation

At `e9b0f0af` run `python3 trial.py publication` and
`python3 trial.py publication stable` here. Rust 1.96 and 1.101 give E0505
when completing the stand-in edit with a live mutable storage projection.
The trial compiles the actual [cell definitions](../../../../../../crates/llvmkit-ir/src/publication_cell.rs)
with a stand-in pending-edit type. A cell also accepts an unrelated guard
of that shape. The storage method constrains duration but carries no
matching owner field. The production issuer additionally checks authority.
This demonstrates the exact boundary of the signature, without establishing
a public cross-module write. Prefer deriving the writable projection from
the exclusive edit and its admitted target.

The new graph model checks 7 unwind points. Before arming, refusal,
abandonment and unwind leave the earlier operation. Between arming and
completion, fresh reads, application of a saved match and further writes
are refused. An unwind after completion retains the operation. The model
also separates analysis and target lifetimes by allocation identity. It
allocates on changes and retains old stamps. This is a contrast experiment
for finite revision exhaustion, with reference counting costs and limits.
The earlier trial also demonstrates a foreign destructor between writes.
Production failpoint tests exercise the real guards.

**Design consequence.** A direct infallible method needs a coherent
exclusive writer and a total, closed publication interval. Another option
is a consuming transition that cannot return a writer after an interruption.
If neither holds, keep the existing refusal. Moving it into a getter,
aborting, unwrapping, saturating a revision or reviving an old stamp would
break the contract. Avoid a per-operation fallible counter in fresh
construction by holding borrowed analysis results under shared access
and reserving retained cross-edit matches for the editor. Verify this
separately for persistent SSA and folded results before removing a guard.

### Production rerun

At `e9b0f0af` these commands passed 543 tests total on Rust 1.96.0.
Sum the passed columns of `test result: ok` across both runs.
The run used a separate Cargo target and `CARGO_PROFILE_TEST_DEBUG=0`.

```sh
cargo +1.96.0 test --locked -p llvmkit-ir --lib --test ownership_feasibility --test ssa_publication --test single_pass_driver --test typed_edit_surface --test ssa_builder --test folder_availability --test builder_var_arity_terminators --test module_flags --test block_call_typed
cargo +1.96.0 test --locked -p llvmkit-asmparser --test cfg_edit_plan --test checked_phi_edges --test checked_phi_replacement --test phi_batch_insertion --test phi_real_incomings
```

These targeted suites cover editor, interruption, recovery, CFG and SSA
paths. Production code is unchanged. A future implementation still owes
the full workspace gates and D11 registry entries.
