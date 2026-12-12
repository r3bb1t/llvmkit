# Revision 3.3 feasibility review

Historical review of the original feasibility slice. For the subsequent
corrections, benchmark instructions and approval status, see the
[current handoff](handoff.md). Reproduce this report's historical
harness from commit `1f1e0235`, where the scoped method is still spelled
`admit`.

Implementation under review is `dcfd6dc0..645c2111` on
`feature-71/memory-alias-architecture`. The changes remove pass-authoring
attributes, introduce immediate position-scoped integer construction and
typed analysis exchange, add checked function-property setters and recover
ownership through single-pass drivers. The IR arena remains `boxcar::Vec`.
The sibling tools in this directory build against the unmodified release
artifacts of both revisions.

## Recommendation

Hold M4 approval and the start of M5–M7. Immediate emission and the existing
pass adapters are viable. The remaining position and freshness defects are
observable through the public API, and named arithmetic exceeds the
performance threshold. Close those issues within the feasibility slice.

## Approval blockers

| Subsystem and invariant | Observed behavior | Correction | Regression |
|---|---|---|---|
| Scoped builder. Operand availability and all semantic stores must honor the position's proof. | `with_position` exposes `int_cmp_erased`, which accepts the anchor as both operands and calls the legacy append leaf. Both verifiers reject the emitted use before definition. | Expose only operations that use protected admission and the checked write leaf. Keep erased parser forward references on the ordinary path. | Compile-fail the call to an unconverted emitter on a protected builder. Keep an ordinary erased forward-reference parser case and a positive typed scoped case at the same anchor. |
| LLVM insertion geometry. A `llvm.callbr.landingpad` must be first in its block. | `with_position` admits the intrinsic as an anchor. Even tracked typed integer addition violates placement. Both verifiers reject the result. | Share the verifier's intrinsic recognition when admitting an insertion point. | Start with the valid adaptation of LLVM's fixture. Check refusal before the intrinsic without touching use lists, then emit after it and verify with LLVM. |
| Custom folder substitution. A successful fold should return an operand that is valid for reuse at the builder's position. | The scoped builder rejects the current anchor as its own folded substitute. The ordinary builder accepts it, and immediate reuse emits a use before definition. | Reject provably unavailable substitutions on the ordinary path too. Keep this contract separate from admission of explicit parser forward operands and leave unknown cross-block dominance to the verification boundary. | Run the same custom folder at the same anchor through both paths. Both should refuse the substitute without creating new uses. An earlier definition and a built-in constant fold should still succeed. |
| Analysis acquisition. A new read must use evidence for the current subject and edit. | An independent instruction-count analysis cached 2. A covered typed write inserted a third instruction. A fresh acquisition returned 2. | Make covered writes expire affected cache entries at acquisition, including repeated edits during one verification interval. A conservative tracked-write stamp can suffice for the slice. | Prime two bundles and standalone managers with function and module instruction counts. Query after two edits before verification, after recovering an edited module from a failing pass, and after re-verification. |
| Provider configuration. A publication belongs to the provider set that computed it. | `replaced-provider` registers provider 2 while provider 1 is running. The next acquisition still returns 1. Both legacy provider contracts expose their full mutable manager. | Supply a query-only manager during provider execution. Keep registration on the owning bundle or standalone manager, and invalidate dependent results. | Compile-fail registration from both provider callbacks. Replace an upstream provider between acquisitions and verify a dependent provider recomputes in that bundle while an independent bundle retains its own configuration. |
| Scoped pass authority and verified failure evidence. Recovery should preserve the owner's strongest supported state. | Mutating entry paths can conservatively return `Modified` on clean failures during prefetch. Legacy writers can bypass interruption accounting. | Establish mutation at the enforced write boundary. Use unchanged evidence only when no semantic store occurred, and restrict recovery after interruption. | Exercise admission refusal, clean prefetch failure, a successful write followed by error, and caught unwinding in function and module drivers. Generalize to pipelines after slice approval. |

`boundaries.rs` exercises the position, custom-folder, freshness and
provider cases through the public
interfaces. The invalid landing-pad fixture derives from
`llvm/test/Verifier/callbr.ll` at `llvmorg-22.1.4`, with the originally
invalid preceding call removed to create the valid starting state.

## Implemented and deferred guarantees

| Milestone | Evidence and scope |
|---|---|
| M0 | Pass-authoring attributes are removed. Adapters and direct stateful implementations drive the existing capability ladder. The `Branded` and module creation macros remain available. |
| M1 | Covered typed writes preflight names and the revision successor, mark interruption before storage changes, and publish coherency after linking and naming. The caught-unwind test demonstrates that an interrupted covered write cannot mint a verified observation. Function linkage, visibility and DSO-local setters require the owning receiver. Other arena writers still use the legacy interior-mutability paths. |
| M2 | Typed integer addition and comparison infer an ordinary or scoped output from the position state. A generic helper works on both. The layout token protects the anchor against removal or movement. Position brands prevent escape, proof forgery, cross-position use and width substitution. Constant folding and custom-folder refusals preserve immediate successful writes. Scoped availability is demonstrated for constants, parameters and earlier same-block definitions. Position coverage and the scope-method bypasses prevent acceptance. Ordinary dynamic folder substitutions establish type and module membership. Scoped substitutions additionally check availability. |
| M3 | An adapted handler can pass a reachable block from scoped dominators to scoped MemorySSA. Separate bundles keep initial provider configurations independent, and checked shared edits invalidate both manager flavors. Single-pass recovery returns the actual module. It preserves the verified state on admission refusal and downgrades on possible modification. Provider reentry, covered body freshness and exact classification of clean prefetch failures remain incomplete. |
| M4 | Reproducers, LLVM differential checks, optimized-code inspection and paired timing are recorded here. Approval depends on correctness and the performance threshold. |
| M5–M7 | Complete storage-leaf privacy, migration of legacy mutators, independent module/function membership during general traversal, analysis dependency and preservation stamps, protected phased observations, pipeline recovery, and persistent SSA lifecycle redesign. Full adoption of the associated folder error contract remains deferred. |

Retained writable storage includes instruction, CFG, metadata and use-list
helpers, parser fixups, globals, attributes and other semantic leaves.
Selected writer tests therefore cannot establish a module-wide mutation
boundary. The same applies to interruption. Revision exhaustion is tested
at the covered leaf. This does not certify every finite identifier or
interner capacity path. The current first-write counter and analysis stamp
express different contracts. Advancing the first-write counter alone
cannot invalidate a second result acquired between verifications.

The legacy global DSO-local setter demonstrates the remaining wrong-owner
boundary. Its receiver writes the owning arena regardless of which module
is passed. The `wrong-owner` mode supplies a second dynamic module and
changes the first module's global from false to true. Instruction metadata
attachment has the related source-level problem that it validates the
metadata against the supplied module and stores it in the receiver's arena.
M5 must move both through the owning writer, validate all incoming IDs
against that owner, and account for the edit. The regression should check
that a foreign owner or metadata ID is refused without changes to either
module, and that a valid attachment invalidates affected observations.

## Lowering and compiler evidence

The typed paths share `int_add_with_flags` → `int_binop_values` →
`append_checked_integer` → `append_checked_value` → `link_instruction`.
Comparisons share their own typed fold hook and then the same checked
append and link. The position decides how to lift the operands and wrap
the result. The ordinary and scoped variants build the same
`InstructionKindData` and register operands through the same instruction
store. Every successful emission links its instruction immediately.
Custom substitution, revision and resource failures remain checked.

The two `#[inline(never)]` wrappers in `measure.rs` were compiled with
Rust 1.96.0, bundled LLVM 22.1.2 and the workspace release optimization
level 1. In the optimized IR, `emit_checked` compares `%left.0` and
`%right.0` with the module tag. `emit_available` contains neither
comparison and has no operand availability lookup. Both still call
`Context::value_data` twice, lower via `BinaryOpData::new`, check
coherency and call their monomorphization of `append_checked_value`.
The scoped append additionally checks insertion geometry. This verifies
the absence of repeated operand admission for this instantiation.

The pinned rust-analyzer stdio probe resolved the actual
`InstructionView` metadata rewrite call in `instruction.rs` to
`ModuleRef::rewrite_metadata_value` in `module.rs`. The implementation,
compiler tests and LLVM oracle establish the separate mutation and
semantic conclusions.

## LLVM differential

LLVM **22.1.4** assembled and verified every timed output. Baseline and
candidate text matched byte for byte. `llvm-dis` read the resulting
bitcode with preserved use-list order, and `verify-uselistorder` ran on
the original text. Two negative cases were rejected by LLVM and
llvmkit with matching reasons. The LLVM `instsimplify,verify` pipeline
produced identical IR for the built-in folder output and the same
function with the literal addition spelled out. The result uses 3,
retains the requested name for the real add, and leaves no instruction
for the folded addition. The LLVM checks are finite differential
coverage for the tested builders and pass examples.

The existing `authored_pass` executable produced identical complete
output on both revisions. LLVM also verified its final module after
the analysis-driven load removal and the module marker edit.

Conda-forge Linux x86-64 packages used for external LLVM tools

| Package | SHA-256 |
|---|---|
| `llvm-tools-22-22.1.4-h3b15d91_0.conda` | `c52e76b94bc891fdf2f3fa979d8cdbdf7a29298f66a86641d8a00d56e588ea3c` |
| `libllvm22-22.1.4-hf7376ad_0.conda` | `6cf83bb8084b4b305fd2d6da9e3ab42acc0a01b19d11c4d7e9766dad91afce49` |

## Performance

Twenty-four alternating-order pairs for every row. The same executor,
glibc allocator, Rust toolchain, workspace release profile and pinned
logical CPU 2 were used. The executor exposes three CPUs and is capped at
two CPU-equivalents. The host identifies the CPU as a Xeon Platinum
8573C. Intervals exclude process startup, final printing and LLVM
validation. Build workloads include llvmkit verification. The warm
MemorySSA workload creates and verifies the module and warms the cache
before timing; each timed run includes the driver, injected acquisition
and 197 instruction queries. Heap counts are from a separate
`LD_PRELOAD=libmemusage.so` run and include setup plus the unmeasured
warmup. RSS is GNU time peak resident KiB. Percentile intervals are
sample P5–P95. The upper bound is a one-sided paired bootstrap 95%
bound for the median ratio, with 10,000 resamples.

| Workload | Repeats | Baseline ms, median [P5–P95] | Candidate ms, median [P5–P95] | Paired ratio | 95% upper |
|---|---:|---:|---:|---:|---:|
| Existing suspend/resume lifter | 1,800 | 50.21 [46.55–90.08] | 49.97 [45.63–69.42] | 0.976 | 1.011 |
| Named add and compare, ordinary | 90 | 163.24 [160.03–174.31] | 200.15 [196.19–261.30] | 1.228 | **1.246** |
| Named add and compare, scoped | 90 | 163.78 [157.91–211.99] | 206.21 [201.96–224.48] | 1.265 | **1.282** |
| Stateful instrumentation, ordinary | 350 | 151.03 [147.75–163.32] | 152.93 [149.08–158.58] | 1.010 | 1.023 |
| Stateful instrumentation, scoped | 350 | 150.78 [145.20–166.47] | 160.58 [157.15–168.74] | 1.049 | **1.073** |
| Existing loop-clone and debug-info transform | 500 | 33.24 [29.85–37.26] | 30.90 [28.54–34.89] | 0.949 | 0.967 |
| Existing invoke-edge spill/reload transform | 450 | 29.85 [27.80–33.47] | 29.73 [26.47–33.42] | 0.983 | 1.001 |
| Warm MemorySSA handler | 2,200 | 28.28 [26.42–32.38] | 28.32 [26.87–31.54] | 1.007 | 1.035 |
| Unnamed add and compare, ordinary | 90 | 138.83 [134.91–178.70] | 140.42 [135.35–149.75] | 1.015 | 1.025 |
| Unnamed add and compare, scoped | 90 | 139.36 [135.41–211.61] | 141.54 [139.72–156.12] | 1.016 | 1.030 |

Both scoped comparisons use the baseline ordinary path. Each arithmetic
run emits 768 adds and 768 comparisons. Each instrumentation run inserts
two instructions before each of 97 existing instructions. The named
arithmetic threshold misses largely disappear when names are omitted.
Allocations are identical within every pair of configurations. This
narrows the named regression to work correlated with named emission,
such as validation and its separate name lookup and installation. It
still takes profiling to isolate each cost. Profile the checked name
preflight and publication under the intended exclusive leaf, and
measure same-revision scoped and ordinary construction at both block end
and existing anchors. Preserve instruction names and typed refusal for
invalid names during optimization. The small example lifter and
transforms provide real API coverage. Production binary throughput and
arena decisions require a separate representative dataset.

| Workload | Calls, each revision | Peak heap bytes baseline → candidate | Peak RSS KiB baseline → candidate |
|---|---:|---:|---:|
| Lifting | 453,866 | 27,269 → 27,285 | 6,368 → 6,240 |
| Named ordinary arithmetic | 1,200,850 | 1,176,224 → 1,176,240 | 7,780 → 7,692 |
| Named scoped arithmetic | 1,200,850 | 1,176,224 → 1,176,236 | 7,816 → 7,644 |
| Ordinary instrumentation | 1,261,508 | 292,238 → 292,254 | 6,888 → 6,628 |
| Scoped instrumentation | 1,261,508 | 292,238 → 292,261 | 6,880 → 6,908 |
| Loop clone | 308,630 | 34,009 → 34,025 | 6,368 → 6,252 |
| Invoke spill | 292,262 | 51,810 → 51,826 | 6,496 → 6,264 |
| Warm queries | 19,404 | 167,946 → 167,994 | 6,548 → 6,252 |
| Unnamed ordinary arithmetic | 641,291 | 1,086,088 → 1,086,104 | 7,756 → 7,408 |
| Unnamed scoped arithmetic | 641,291 | 1,086,088 → 1,086,100 | 7,632 → 7,408 |

Raw elapsed samples are in [named workload pairs](pairs.csv) and
[unnamed arithmetic pairs](pairs-unnamed.csv).

## Compiler test results

The candidate passed 261 IR unit tests, seven feasibility tests, seven
registry checks, 13 parser-header tests, 17 typed pass-handler tests and
the three parser-corpus harness tests. The added feasibility coverage
checks direct use edges after a successful add, a failed custom folder,
a refused name and a subsequent comparison. It also checks that a
failed module pass returns the same module with its completed edit.

The full trybuild target reported six snapshot mismatches on each
revision. `compare-snapshots.py` compared both logs and found identical
diagnostic deltas in 162 baseline fixture runs and 166 candidate fixture
runs. Every new position and function-membership case matched its own
snapshot. The underlying rejections remained intact.

| Fixture | Diagnostic and environment difference |
|---|---|
| `schema_name_empty` | E0080. Added `core/src/panic.rs` macro source. |
| `lanes_zero` | E0080. Added `core/src/panic.rs` macro source. |
| `len_zero_static_len` | E0080. Added `core/src/panic.rs` macro source. |
| `extract_value_empty_indices` | E0080. Added `core/src/panic.rs` macro source. |
| `address_space_past_24_bits` | E0080. Added `core/src/panic.rs` macro source. |
| `folder_typed_wrong_width` | E0308. Added the `Some` declaration from `core/src/option.rs`. |

The pinned toolchain has rust-src installed for rust-analyzer. The fixture
snapshots retain the original rendering. The comparison rejects an extra
failing fixture, a newly accepted program or a changed delta.

## Reproduce

Build `llvmkit-ir` and `llvmkit-asmparser` with
`cargo +1.96.0 build --release --locked` in worktrees for
`dcfd6dc0` and `645c2111`. Set `M4_BASE` and `M4_HEAD` to the two
absolute Cargo target directories. From the repository root, compile
the same harness against each release build.

```sh
review_dir=docs/design/ownership-feasibility
rustc +1.96.0 --edition=2024 -C opt-level=1 --crate-name ownership_base \
  -L dependency="$M4_BASE/release/deps" \
  --extern llvmkit_ir="$M4_BASE/release/libllvmkit_ir.rlib" \
  "$review_dir/measure.rs" -o "$M4_BASE/measure"
rustc +1.96.0 --edition=2024 -C opt-level=1 --crate-name ownership_head \
  --cfg scoped -L dependency="$M4_HEAD/release/deps" \
  --extern llvmkit_ir="$M4_HEAD/release/libllvmkit_ir.rlib" \
  "$review_dir/measure.rs" --emit=link,llvm-ir,asm --out-dir "$M4_HEAD"
python3 "$review_dir/measure.py" "$M4_BASE/measure" "$M4_HEAD/ownership_head" \
  "$M4_LLVM_BIN" "$M4_RESULTS" --cpu "$M4_CPU"
```

`M4_LLVM_BIN` contains the LLVM 22.1.4 executables with their `-22`
suffix. The benchmark script also expects GNU time and glibc's
`libmemusage.so`. Use `--time` to point to a different GNU time binary.
For the unnamed comparison, build both harnesses with `--cfg unnamed`,
keep the binaries and output separate, and pass `--case arithmetic
--case scoped`. Use a quiet pinned CPU for paired timing.

To reproduce the defects, build and run the standalone reproducer.
The first two modes accept the extra argument `ir`. Pass that output
to `opt-22 -passes=verify -disable-output` to reproduce LLVM's rejection.

```sh
rustc +1.96.0 --edition=2024 -C opt-level=1 \
  -L dependency="$M4_HEAD/release/deps" \
  --extern llvmkit_ir="$M4_HEAD/release/libllvmkit_ir.rlib" \
  --extern llvmkit_asmparser="$M4_HEAD/release/libllvmkit_asmparser.rlib" \
  "$review_dir/boundaries.rs" -o "$M4_HEAD/boundaries"
for case in erased-anchor callbr-landingpad ordinary-fold stale-analysis replaced-provider wrong-owner; do
  "$M4_HEAD/boundaries" "$case"
done
```

Run `cargo +1.96.0 test --locked -p llvmkit-ir --test
typestate_compile_fail` on each revision and capture complete output.
Run `python3 "$review_dir/compare-snapshots.py" baseline.log candidate.log`
to check the six known environmental differences without modifying any
snapshots.
