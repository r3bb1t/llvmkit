# IR ownership feasibility slice

Revision 3.3, approved on December 11, 2026. This document governs M0–M4
of the ownership redesign. The December 6 handoff and subsequent review
remain historical evidence. Follow the repository's D1–D11 doctrines.

## Construction

Emit immediately through the existing typed builder and its LLVM folding,
operand-registration, insertion and naming paths. Successful calls produce
real typed values. A later error preserves earlier successful calls. A
compound operation such as CFG rewiring and PHI repair should validate the
complete change before writing wherever practical.

Keep the ordinary builder's persistent ID outputs. A protected position
returns `Available<'point, K>` for the supported typed operations. This is
an invariant marker over a real ID `K`, with private construction and an
infallible `.id()` projection. Admission checks ownership, liveness, kind
and availability at the actual position. A successful scoped result can be
fed back to the same position without repeating those checks. A protected
builder keeps the anchor and proof dependencies live, and cannot reposition
or terminate. A helper can return a tuple of ordinary typed IDs.

```rust,ignore
let sum = builder.int_add(input, 1i32, "sum")?;
let zero = builder.icmp_eq(sum, 0i32, "zero")?;
```

For repeated operands at one position, the same methods use the proof-bearing
output selected by `Positioning::Output<K>`.

```rust,ignore
let (sum, zero) = builder.with_position(|position| {
    let input = position.available_value(input)?;
    let sum = position.int_add(input, 1i32, "sum")?;
    let zero = position.icmp_eq(sum, 0i32, "zero")?;
    Ok((sum.id(), zero.id()))
})?;
```

The callback runs with the existing builder at a fresh position identity.
Its results are real IR as soon as the individual calls return. A callback
error follows the same recovery rules as ordinary emission.

`available_value` preserves the input ID type. The sealed set covers
`IntValueId<W, B>`, `FloatValueId<K, B>`, and
`PointerValueId<A, B>`. Checked protected emission in the slice is
limited to integer addition and comparisons. Views taken through a
protected builder are read-only.

Keep `Result` for real failures, including custom folders, representational
capacity and semantic validation. Keep LLVM operation-family hooks, static
type markers and instruction names. Both built-in folders and downstream
folders share emission. The target folder contract has one associated error
type capable of carrying `IrError`, and the default built-in error is
`IrError`. A folded substitution must have the promised type. Protected
construction requires proof of availability and ordinary construction
defers unknown dominance to verification. A successful substitution
consumes no instruction name or body revision.

## Mutation and observation

Keep persistent IDs independent of generative module and function membership.
An observation takes a real borrow. A writer needs exclusive authority and
holds its admitted target internally. Keep mutation leaves private and
expose read projections without writable cells. Begin with the paths
exercised by the slice. Broader claims require migration of the other writers.

Before a semantic write, check the revision successors the operation needs.
Record interruption before the first potentially partial storage change.
Complete publication only when storage is coherent. Keep the module-side
state independent of destructor execution. A coherent refusal before writing
can leave the current writer usable. An interrupted writer cannot publish a
verified observation. First-write revision accounting distinguishes whole
module, shared disruptive and body-local effects.

Use ordinary adapted handlers and direct stateful pass implementations.
The driver supplies shared generative membership when two injected analyses
exchange operands. Keep the capability rungs, instrumentation and
verification typestate. A failed driver returns the actual module. Preserve
verified evidence when the committed state still supports it. Return coherent
modified IR as unverified, and restrict recovery from interrupted mutation.

Independent analysis bundles have separate provider configurations. A
configuration change expires dependent results in its own bundle. At
acquisition, check verification, subject and revision dependencies. A
currently admitted query needs no per-operand revision check. Preserve
audited body-local results across unrelated edits, and invalidate module
summaries on a local edit.

## Acceptance

- M0 removes the pass-authoring attributes and exercises an ordinary adapter
  and a direct stateful pass through the native drivers.
- M1 exercises a private write leaf with wrong-owner admission, checked
  revision reservation, a clean refusal, and caught unwinding after the
  first write. The interrupted owner cannot mint a verified phase.
- M2 exercises named typed addition and comparison with ordinary and scoped
  operands, at block end and before an anchor. Test reuse of results, typed
  tuple output, constant folding and a custom folder failure after a
  successful instruction. Compile-fail cases cover proof escape, wrong
  position, incompatible width, forging and destructive edits during a loan.
- M3 exercises typed analysis exchange, provider replacement and independent
  managers around an edit, with recoverable driver errors.
- M4 runs the construction and pass tests on real IR and checks emitted LLVM
  text, use lists, verification and rejected inputs. Use Rust 1.96.0 and
  LLVM 22.1.4 fixture provenance. Compare release runs of lifting, scoped and
  ordinary arithmetic, instrumentation and warm queries. Use at least 20
  paired samples per workload, matching inputs and verified output. Report
  timing distributions and allocations, and investigate a paired 95 percent
  upper confidence bound above 1.05 for core workload time ratios.

Evaluate contiguous `Vec<ValueData>` storage separately. Identity is a slot
index and therefore survives relocation. Storage references must end before
an exclusive write. Measure locality, relocation, allocation and peak memory
on real modules before adopting a different arena backend. The writer and
scope contracts apply with either backend.

M5–M7, including workspace-wide mutation migration and persistent SSA
redesign, follow review of the feasibility results.

## Implementation boundaries

See the [current handoff](ownership-feasibility/handoff.md) for status,
validation and reproduction. The [original M4 review](ownership-feasibility/review.md)
records evidence against `645c2111`.

The slice exercises integer addition and comparisons in the existing
builder, ordinary and scoped analysis injection, receiver-based writes,
and recovery through single-pass drivers. Position proofs cover constants,
global values, parameters of the current function, and preceding definitions
in the insertion block. Cross-block proofs need current CFG evidence.

`ModuleCore::begin_semantic_edit` reserves the next revision and records
interruption before a covered write. The callers in this slice are
`IrBuilder::append_checked_value`, the owning function linkage and
visibility setters, the owning function and global DSO-local setters,
and `set_instruction_metadata` on an exclusive module, layout token,
or module editor. The function and module managers
compare the module-wide revision on acquisition, even between
verifications. This conservative stamp can expire results for unrelated
bodies. Legacy writes outside these paths still need separate accounting.

Standalone live acquisitions borrow the IR and their manager.
`AnalysisRead` comes from a verified owner or a short borrow of a layout
token. Raw views expose IR for inspection and cannot authorize a live
analysis result. A copied or cloned fact kept across an edit is a
historical snapshot. Query again to observe the edited IR.

The provider correction separates registration from dependency queries.
The owner configures an `Analyses` bundle or a standalone manager. Explicit
bundle registration expires the module and function caches together.
`FunctionAnalysisQueries` and `ModuleAnalysisQueries` borrow the manager
privately for the current subject. A nested request reuses the owner's
instrumentation and checks for recursion on a cache miss. During typed
prefetch a `FunctionAnalysisVacancy` can install only its own missing
provider. The [pass guide](../pass-authoring.md#configure-and-query-analyses)
describes the public API.

The layout loan and the sealed ordinary position bound keep legacy
emitters and mutable views out of the protected scope. Prefix checks
include `llvm.callbr.landingpad` and the musttail suffix. Checks at the
write boundary remain necessary for call properties that a previously
held legacy handle can still change. Shared fold validation distinguishes
proven availability, proven unavailability, and unknown dominance. When
a same-function CFG is closed, ordinary construction can use its current
dominance to accept or reject an instruction substitute. Ordinary construction
keeps the folder's successful substitute when dominance is unknown and
leaves its uses to verification. Protected construction still requires local
availability. Ordinary explicit operands retain the parser's forward-reference
path.

`IrStruct` follows the same position boundary. Its generated fallible
field accessors require `ir_builder::OrdinaryPosition`. The `try_build`
trait declaration and implementation share that bound. Construction starts
with `try_struct_poison` and uses `insert_field` for the declared schema.
Extraction returns the selected `IrField::Value`. Infallible methods keep
their `PositionedAtEnd` signatures. Aggregate emission remains outside the
protected operations and the checked integer write path.

The slice retains legacy setters, the existing arena and the existing
folder error type. The recovering drivers are
`run_function_pass_recover` and `run_module_pass_recover`. They preserve
the original verification on a clean refusal before mutation authority
escapes. Once a legacy editor is lent, recovery conservatively treats the
owner as possibly modified. Covered writes advance the revision and
interrupted writes have restricted recovery. Pipeline recovery and complete
leaf encapsulation remain later work.

A unit test interrupts `append_checked_value` from inside a recovering
pass after arena and use-list insertion, before the value joins its block.
The next verified read returns `MutationInterrupted` and the driver
returns the original module in its restricted recovery state.

## M4 verification

The schema tests verify nested field types and insertion before a
terminator. Compiler tests reject protected schema emission and prevent a
live analysis result from crossing metadata edits or an owner's
verification state change. The runtime snapshot test checks that a
subsequent acquisition sees the attachment edit. The checked writer also
has a reduced-range name exhaustion test that verifies refusal before
publication.

The [follow-up verification](ownership-feasibility/handoff.md#follow-up-verification)
records current Rust and LLVM checks, performance against `dcfd6dc0`,
and the baseline failures. Explicit review and approval of the slice are
required before M5–M7.

Run the end-to-end case and structural regressions with the pinned toolchain.
For the source-dependent diagnostic comparison, follow the
[compiler evidence](ownership-feasibility/handoff.md#compiler-evidence).

```sh
cargo +1.96.0 test --locked -p llvmkit-macros -p llvmkit-ir --lib --test ownership_feasibility --test analysis_providers --test folder_availability --test position_folder --test typestate_compile_fail --test upstream_registry_drift
cargo +1.96.0 test --locked -p llvmkit-ir --test derived_struct_schema --test struct_schema --test struct_typestate --test custom_folder_struct_reads
cargo +1.96.0 test --locked -p llvmkit-asmparser --test parser_corpus --test parser_module_headers --test typed_pass_handlers
```
