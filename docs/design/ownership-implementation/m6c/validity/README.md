# Can construction guarantee a valid module?

The [subsequent construction experiments](construction/README.md) and
[recommendation](construction/recommendation.md) test the stronger goal
of ordinary emission with no explicit completion call.

**M6C research for review.** [Rule-by-rule investigation](rules.md) ·
[Working decision log](../decisions.md) · [D17 draft](../doctrine-drafts.md#d17-validity-by-construction)

Investigations cover [unfinished blocks and independent jobs](graph.md),
[function settings, forward calls and edits](functions.md) and
[availability, imported types and growing switches](availability.md).

Aim for one guarantee on the result of **every** construction path.
A module ready for analysis satisfies the structural rules of the
supported LLVM revision. Whether construction had to read an integer,
resolve a name or discover a branch at runtime should be invisible to
the eventual reader.

A second question is how much of a final verifier walk becomes redundant.
Keep D8 and the independent verifier in force. This investigation establishes
neither complete coverage nor the soundness of the current verifier as a
standalone reference for LLVM main.

## What a successful step means

```text
Require mode A ───► still missing mode ───► supply A ───► satisfied
                           │                     │
                           └── also require B     └── replace A with B
                                 conflict               invalidates evidence
```

Record what is still owed. Refuse a known contradiction before committing
it. A replacement needs editing authority and a decision about every
dependent fact. Proving that every partially described program has some
possible completion is a stronger claim. Do not promise that here.

The most useful unit of review is the rule and **every operation that can
break it**. One operation can affect several rules. One rule can involve
an instruction, a function and a module option added later.

## A counterexample on LLVM main

The [language reference](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/docs/LangRef.md#L10041-L10048)
describes the `require-logical-pointer` flag. The main verifier checks it
on [ordinary alloca](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L5230-L5237) and
[ordinary GEP](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L4995-L5008). An existing, locally correct instruction
can become prohibited after a module metadata write.

| Sequence in [routes.rs](routes.rs) | LLVMKit builder and borrowed verifier at fc1573be | Main source for this example |
| --- | --- | --- |
| Ordinary alloca, no flag | Accept | No conflict |
| Flag set to 1, then alloca | Accept | Conflict |
| Alloca, then flag set to 1 | Accept | Conflict |
| Alloca, then the same flag as a generic named tuple | Accept | Conflict |

All three conflicting sequences emit the same instruction and effective
flag. This is a version comparison with LLVMKit's 22.1.4 source baseline.
No LLVM main binary was run. Main was resolved to
`6b183252e51db61157d57eaac45f970cb4884942` for this investigation.

For a new module, bind the storage policy before dependent operations
when the caller knows it. For dynamic construction, enforce compatibility
in both directions. The first dependent use can record its requirement.
A later conflicting flag addition should fail at that addition. A new
module option that can affect earlier IR must identify its dependents.
Key the policy on the meaning of the metadata. A generic name or tuple
must go through the same gate. A layout or policy change through an editor
needs invalidation and rechecking. A single boolean saying the instruction
was valid at emission would be stale.

## Other observed entry points

The [standalone caller](routes.rs) uses the actual public Rust surface.
rust-analyzer resolved both switch paths to
[case checking](../../../../../crates/llvmkit-ir/src/instructions.rs#L3576-L3620)
and the typed path to [IntoIntValue](../../../../../crates/llvmkit-ir/src/instructions.rs#L3680-L3689).
It resolved scoped insertion to a [predecessor check](../../../../../crates/llvmkit-ir/src/ir_builder/position.rs#L586-L599)
and flag additions to [write_flag](../../../../../crates/llvmkit-ir/src/module/named_metadata.rs#L97-L142).

| Area | Observed on fc1573be | Stronger contract to try |
| --- | --- | --- |
| Switch | Repeated destination passes. Duplicate key, a variable as a case, and the entry as destination all reach verification and fail there. | Require constant integers, branchable targets and matching width. Check dynamically discovered keys for uniqueness before registering edges. |
| Mandatory tail | A matching return passes. A different i32 and an intervening ordinary add are accepted by the methods and rejected by verification. The scoped insertion is refused before emission. | Consume the normal block on committing musttail. Carry the exact result into a constrained return. Require this through generic call configuration too. |
| Module flags | A required value supplied later passes. An absent value, conflicting replacement or requirement, duplicate ordinary key and malformed generic tuple reach verification and fail there. | Distinguish obligations from contradictions. Track the exact key, value and dependents. |

Upstream [SwitchInst::addCase](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/include/llvm/IR/Instructions.h#L3604-L3613)
accepts a ConstantInt. Main [checks the next instruction](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L4676-L4700)
for musttail and has a specific undef exception. The local historical
bitcast diagnostic needs reconciliation. A constrained return for the
common case must still leave a way to request all supported LLVM cases
explicitly. Also see [flag requirements](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L2127-L2204).

## Beyond the enum

The [119-row table](rules.md) is a starting list. In particular:

* Main has [new opcodes and separate conditional branches](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/include/llvm/IR/Instruction.def#L125-L225).
  Compare by meaning with [the local list](../../../../../crates/llvmkit-ir/src/instr_types.rs#L146-L290).
  The new bit operations have their own [checks](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L4906-L4932).
* [Atomic load](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L5114-L5153) and [store](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L5156-L5197) restrictions
  include elementwise forms. For ordinary orderings, LLVMKit already
  has [distinct domains](../../../../../crates/llvmkit-ir/src/support/atomic_ordering.rs#L138-L175).
  [Compare-exchange](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/docs/LangRef.md#L12849-L12852) requires at
  least monotonic on both and excludes release and acq_rel on failure.
  Avoid importing a stronger cross-order rule from a different language.
* A previously emitted direct call can become subject to a [debug location
  requirement](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L4619-L4632) when its callee acquires a definition
  and debug information. Preserve the difference between CheckDI diagnostics
  and structural failure. Cover aliases, comdats, operand bundles, debug
  graphs, target-specific checks and reserved globals separately.
* [Declaration attributes](https://github.com/llvm/llvm-project/blob/6b183252e51db61157d57eaac45f970cb4884942/llvm/lib/IR/Verifier.cpp#L2396-L2592) and parser-only exclusions
  matter. The earlier [five declaration discrepancies](../experiments/function-config/README.md#what-fails-today)
  are not resolved by the local enum.
  Even a shared binary-operand check proves neither correct operand order
  nor correct source semantics.

## What would justify removing a check?

For each actual predicate, show its input facts, every introduction and
invalidation path, the internal representation that preserves them, and
an independent negative control. Cover ordinary calls, scoped access,
[SSA instruction access](../../../../../crates/llvmkit-ir/src/ssa_builder.rs#L1209-L1220),
folders, returned instruction handles, generic metadata and editors.
Check output from the actual serializer. Run the independent verifier in
differential testing and compare against pinned upstream fixtures. Keep
the remaining validation on any route that lacks this argument. A check
at the last edge may itself need graph analysis.

Use `python3 check.py` from this directory to check the table against
the repository and repeat the standalone observations. The default is
Rust 1.96.0. Use `python3 check.py stable` for the additional comparison.
The examples are design probes, outside the workspace test suite.
No implicit IR repair or production behavior is introduced.
