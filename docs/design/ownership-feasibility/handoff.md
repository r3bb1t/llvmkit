# Revision 3.3 handoff

This is the historical M4 record. See the [post-M5 handoff](../ownership-implementation/handoff.md)
for the completed M5 gate, workspace baseline repairs and paused milestones.

The [ownership-feasibility specification](../ownership-feasibility.md)
governs the slice. The [original M4 review](review.md) records the findings
and samples for `645c2111`. Commit `85a6cfd2` supplied the implementation
corrections and measured candidate. The first M4 submission ended at
`2ae4db22`. The independent review found gaps in the live analysis borrow
and ordinary custom folding. The follow-up below records those corrections.

## M4 approval

On December 12, 2026, the project owner approved M4 within the explicitly
limited Revision 3.3 feasibility scope, including the corrections through
`3b771f9def51d685e989b8c7b2cc226586eb6f6b`. The
[review boundary](#review-boundary) continues to govern the scope. The
[workspace failures](#workspace-quality-gates) and
[strict optimizer failures](#strict-upstream-optimizer-gate) remain
baseline issues for separate repair. Both [follow-up performance runs](#follow-up-verification)
remain part of the approval evidence.

M5–M7 are paused. The subsequent milestone plan will incorporate the
separate architecture investigation into stronger semantic instruction
types, sealed operand capabilities, mathematical shapes, and automatic
propagation of established type guarantees.

## Independent review follow-up

- Instruction metadata uses `set_instruction_metadata` on an exclusive
  owner, layout token, or module editor. Standalone function acquisitions
  and module cache peeks borrow an `AnalysisRead` as well as a manager.
  The token borrows either a verified owner or an unverified layout token.
  Owned historical facts can cross edits. Live results cannot.
- Ordinary construction checks a fold substitution against current
  dominance when its CFG is closed. For an incomplete CFG it preserves
  the successful substitution and defers the dominance decision to
  verification. Protected construction still requires local availability.
- Derived aggregate helpers and downstream ordinary emitters use
  `OrdinaryPosition`. The protected adapter forwards the typed addition
  and comparison hooks to the original folder, including its defaults.
- The recovery test catches an unwind inside a pass after a checked
  instruction has reached the arena and use lists. The read fails and the
  driver returns the interrupted owner.

## Follow-up verification

Run the focused regressions and keep the compiler log for the
[snapshot comparison](#compiler-evidence).

```sh
cargo +1.96.0 test --locked --offline --all-features --no-fail-fast -p llvmkit-ir \
  --lib --test folder_availability --test ownership_feasibility --test position_folder \
  --test struct_schema --test analysis_basic --test loose_type_ratchet \
  --test upstream_registry_drift --test typestate_compile_fail
cargo +1.96.0 test --locked --offline --all-features --no-fail-fast -p llvmkit-asmparser \
  --test parser_corpus --test di_assign_id_attachment --test parse_error_compile_fail \
  --test typed_pass_handlers
```

The focused runtime cases cover live metadata acquisition, owned snapshots,
closed and open CFG substitutions, protected folder dispatch, and recovery
after a partial publication. The parser stages attachments in source order
until the block builder yields the layout token. A refused write retains its
typed IR cause and parsed location.

The Rust 1.96.0 workspace sweep started before the final fixes and
reproduced the 11 baseline runtime failures.
The [affected-target commands below](#workspace-quality-gates) isolate those
failures. The final parser rerun reproduced its share of the same assertions.
The sweep also caught a new string diagnostic. At `ff1d6ce6` the typed
replacement passes the existing loose-type ratchet. The sweep's registry
binary embedded the old registry and read the newly added `callbr` test.
The rebuilt registry check passed. The final snapshot updates at
`95ee1e16` retain the borrow and bound errors. Running the
[snapshot comparison](#compiler-evidence) with Rust sources installed
finds identical deltas in 162 baseline and 175 candidate cases.

The release comparison measured `602933ca` against `dcfd6dc0` using
Rust 1.96.0 and LLVM 22.1.4. The harness emitted the same IR on both
revisions for each workload. LLVM verified the modules and their use-list
order, round-tripped the bitcode, and matched the constant-folded result
through `instsimplify,verify`. The fallible nested schema example also
emitted identical, verified IR. A separate verifier probe accepted a
`callbr` result used in a dominated block and rejected the same use
with a bypass path.

The strict optimizer comparison in [the earlier procedure](#strict-upstream-optimizer-gate)
used FileCheck 22.1.4 for this run. The two llvmkit driver logs matched
byte for byte at 11 directives passed and 11 failed. LLVM passed 22.

Run the release harness as documented in [benchmark reproduction](#benchmark-reproduction),
using `--cpu 2 --pairs 24` for the first run. The table gives median time
with the fifth through 95th percentiles in brackets. The upper bound
comes from the median paired ratio bootstrap in `measure.py`.

| Workload | Baseline ms, median [P5–P95] | Candidate ms, median [P5–P95] | Median ratio | 95% upper | Allocation calls, baseline → candidate |
|---|---:|---:|---:|---:|---:|
| Lifting | 47.66 [44.95–74.85] | 48.26 [43.90–69.59] | 1.0146 | 1.0596 | 453,866 → 453,866 |
| Ordinary arithmetic | 190.44 [168.71–226.52] | 174.39 [152.30–230.39] | 0.9094 | 0.9810 | 1,200,850 → 921,662 |
| Scoped arithmetic | 204.12 [169.81–277.69] | 170.75 [156.22–225.48] | 0.8683 | 0.9275 | 1,200,850 → 921,662 |
| Ordinary instrumentation | 151.88 [139.78–203.41] | 154.01 [132.31–211.40] | 0.9518 | 1.0600 | 1,261,508 → 1,060,034 |
| Scoped instrumentation | 187.20 [151.46–227.90] | 156.23 [139.72–206.41] | 0.8848 | 0.9433 | 1,261,508 → 1,060,034 |
| Loop clone | 30.26 [26.99–42.16] | 29.57 [26.07–42.81] | 0.9876 | 1.0220 | 308,630 → 308,630 |
| Invoke spill | 28.91 [26.42–40.24] | 27.75 [25.62–43.38] | 0.9675 | 1.0116 | 292,262 → 292,262 |
| Warm MemorySSA | 30.18 [28.64–35.79] | 31.16 [28.88–36.45] | 1.0188 | 1.0490 | 19,404 → 19,212 |

Lifting and ordinary instrumentation exceeded the 1.05 threshold in the
first run. Repeat with the same binaries and `--cpu 4 --pairs 48 --case
lifting --case instrument --case warm`. The median ratio and upper bound
were 0.9673 and 0.9832 for lifting, 0.9667 and 1.0409 for instrumentation,
and 1.0058 and 1.0197 for warm MemorySSA. Allocation counts repeated
exactly. The threshold crossings did not reproduce. These measurements
cover the standard workloads. Rebuilding dominance for a custom
cross-block substitution on a closed CFG remains an unmeasured cost.

[Raw first run](pairs-review-follow-up.csv) and
[raw repeat](pairs-review-follow-up-repeat.csv) retain both results.

The follow-up resolves the two independent review findings within the
approved feasibility scope. The baseline Rust and optimizer failures
still prevent a green workspace gate.

| Milestone | Handoff status |
|---|---|
| M0 | Ordinary adapted handlers and direct passes. Pass-authoring attributes were removed in the original slice. |
| M1 | Covered typed writes reserve an edit stamp and mark interruption at the shared publication leaf. Explicit global and function DSO-local writes use the owner. Instruction attachment checks the receiving owner and the metadata ID before writing. Legacy interior mutability remains outside these bounds. |
| M2 | Protected views are read-only. Only the checked typed addition and comparison family has protected emission. `available_value` retains integer widths, float kinds and pointer spaces. The verified callbr and musttail regressions cover placement. Custom folds used by the checked integer path reject invalid local substitutes on ordinary and protected builders. |
| M3 | Covered writes expire previous acquisitions in both manager kinds. Provider callbacks get subject-bound queries, and typed prefetch gets its own vacant registration. Test coverage includes replacement, dependency cycles and failed-pass recovery. A clean prefetch refusal returns the original verified module. A pass that could have exercised a legacy writer receives conservative recovery. |
| M4 | Approved within the Revision 3.3 feasibility scope. The generated schema methods compile at ordinary positions. Protected calls fail at their position bounds. See the follow-up verification and the outstanding workspace failures below. |

## Workspace quality gates

Results at `84574b82` use the Rust 1.96.0 commands in
[`ci.yml`](../../../.github/workflows/ci.yml) with locked, offline builds.
The test runs used `CARGO_PROFILE_TEST_DEBUG=0` for disk capacity.
Debug assertions stayed enabled. For the CI diagnostic configuration,
a temporary `RUSTC_WRAPPER` passed `--sysroot` pointing to the installed
1.96.0 target libraries without the optional `rust-src` directory. The
prepared toolchain kept its sources for the separate comparison below.

| Gate | Result |
|---|---|
| Rustfmt, package licenses, workspace binaries | Passed |
| Clippy on workspace targets and features with warnings denied | Passed. `d7e7af08` inlines the fixed plan in the module recovery test to satisfy `unnecessary_wraps`. |
| Rustdoc with warnings denied and workspace doctests | Passed |
| Dependency audit | Passed. `f8637151` updates trybuild's locked `serde_json` from 1.0.149 to 1.0.157 for RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659. |
| Workspace tests | Failed. The first failing target was `parser_auto_upgrade`. The follow-up run below continued through the remaining targets. |
| Strict upstream optimizer fixtures | Failed. See the [driver comparison](#strict-upstream-optimizer-gate). |

The first run at `d7e7af08` used the CI command without `--no-fail-fast`.
At `84574b82` the complete run reported 3,481 passed, 11 failed and
1 ignored. Doctests reported 57 passed, 0 failed and 8 ignored. Sum the
libtest summaries separately for the two logs.

```sh
cargo +1.96.0 test --offline --locked --workspace --all-targets --all-features --no-fail-fast >workspace.log 2>&1
cargo +1.96.0 test --offline --locked --workspace --doc --all-features >doctest.log 2>&1
for log in workspace.log doctest.log; do
  awk '/^test result: (ok|FAILED)\./ {p += $4; f += $6; i += $8} END {print p, f, i}' "$log"
done
```

The failing test names and assertion output matched the unchanged
pre-slice baseline `dcfd6dc0`, excluding thread IDs and the backtrace
hint. Reproduce the affected targets at each revision with the same
toolchain and test configuration.

```sh
cargo +1.96.0 test --offline --locked --all-features --no-fail-fast \
  -p llvmkit-asmparser --test parser_auto_upgrade --test parser_eh_funclet \
  --test parser_intrinsics --test parser_modifiers
cargo +1.96.0 test --offline --locked --all-features --no-fail-fast \
  -p llvmkit-ir --test metadata_call --test typed_error_coverage
```

The NVVM, intrinsic, modifier and metadata tests expect
inline function attributes where the printer emits attribute groups.
The EH fixture reports an entry block with predecessors before the
expected missing personality error.

The first `typed_error_coverage` run also flagged
`BuilderError::InstructionNameExhausted`, which the slice added.
`84574b82` exercises the checked writer over a reduced suffix range
under `cfg(test)`. A full cycle refuses publication with the typed error
and leaves the table and counter unchanged. Freeing the last candidate
in the cycle permits insertion. Run
`cargo +1.96.0 test --offline --locked -p llvmkit-ir --lib value_symbol_table`.
The coverage guard at `84574b82` now matches `dcfd6dc0`. It reports
`CfgEditError` variants `SplitEdgeWithLoopMetadata`,
`ReplacementRequiresMetadataRemapping`, `ReplacementConditionNotDominating`
and `EntryBlockTarget`. Check the unchanged guard and exemptions with
`git diff dcfd6dc0..84574b82 -- crates/llvmkit-ir/tests/typed_error_coverage.rs`.

## Generated schema correction

The `IrStruct` expansion in `1fd7a3fa` promised `Positioning` on
`try_<field>` and `try_build`. That includes the protected state, where
`extract_field`, `try_struct_poison` and `insert_field` are unavailable.
Rust checks a generic method body against its declared bounds even when
its caller uses a block-end builder. Reproduce E0599 on that revision
with `cargo +1.96.0 test --offline --locked -p llvmkit-ir --lib struct_schema`.

In `e0f6e118` the fallible accessors and both sides of the `try_build`
trait contract require `ir_builder::OrdinaryPosition`. The infallible
accessors and `build` already take `PositionedAtEnd`. The generated
conversions and operand lifts take values or module references. They
need no position bound. The derive keeps the schema, field layout,
brand, capability and folder constraints.

`derived_fields_keep_their_types_before_a_terminator` checks the nested
`RectValue` → `PointValue` → `IntValue<i32>` relationship and instruction
order before a return. `protected_position_refuses_derived_fields` pins
E0277 on the construction and field read inside `with_position`. The
generic `available_value` API retains its existing operand categories.

The focused targets passed on Rust 1.96.0. The macro crate's own library
target has no unit tests. The schema and compiler fixtures exercise the
expansion in `llvmkit-ir`. Reproduce the focused run at `d7e7af08`.

```sh
cargo +1.96.0 test --offline --locked -p llvmkit-macros --lib \
  -p llvmkit-ir --test ownership_feasibility --test analysis_providers --test upstream_registry_drift \
  --test derived_struct_schema --test struct_schema --test custom_folder_struct_reads --test struct_typestate \
  -p llvmkit-asmparser --test typed_pass_handlers --test parser_module_headers --test parser_corpus --test parse_error_compile_fail
```

## Compiler evidence

Run the same target in separate target directories for the unmodified
pre-slice baseline `dcfd6dc0` and the candidate `d7e7af08`. Keep both logs even
when trybuild reports a mismatch.

```sh
cargo +1.96.0 test --offline --locked -p llvmkit-ir --test typestate_compile_fail >"$log" 2>&1
# From the candidate checkout with rust-src visible in both runs
python3 docs/design/ownership-feasibility/compare-snapshots.py "$baseline_log" "$candidate_log"
```

The [comparison](compare-snapshots.py) checks the expected harness results
including the candidate's provider tests, the failing fixture set, error
codes and added and removed diagnostic lines. With `rust-src` present,
`address_space_past_24_bits`, `extract_value_empty_indices`, `lanes_zero`,
`len_zero_static_len` and `schema_name_empty` show the panic macro source
for E0080. `folder_typed_wrong_width` shows the `Some` declaration for
E0308. The command above found identical deltas in 162 baseline and
174 candidate cases. The new schema fixture passed in this configuration.
`git diff --diff-filter=M 1fd7a3fa..d7e7af08 -- 'crates/*/tests/compile_fail/*.stderr'`
shows no changes to existing snapshots.

With the same compiler and target libraries but without `rust-src` in
the sysroot, the unfiltered `typestate_compile_fail` target passed on
both revisions. This isolates the source snippets as the reason for the
snapshot mismatches. The new fixture has a separate checked-in snapshot
for the ordinary-position requirement on each call.

## Strict upstream optimizer gate

The strict CI job remains red. At `dcfd6dc0` and `d7e7af08` the release
driver passed 11 directives and failed 11. The complete logs matched
byte for byte. LLVM 22.1.4 `opt-22` passed 22 directives with the same
FileCheck 18.1.8. Build the driver at each revision with
`cargo +1.96.0 build --offline --locked --release -p upstream-pass-driver`.
Use the same checkout for the fixture paths in the comparison.

```sh
runner=crates/llvmkit-transforms/tests/upstream_pass_parity.py
python3 "$runner" --optimizer "$M4_BASE/release/upstream-pass-driver" --filecheck "$FILECHECK" >base.log 2>&1
python3 "$runner" --optimizer "$M4_HEAD/release/upstream-pass-driver" --filecheck "$FILECHECK" >head.log 2>&1
cmp base.log head.log
grep -E '^(FAIL |[0-9]+ passed)' head.log
LD_LIBRARY_PATH="$M4_LLVM_LIB" python3 "$runner" --optimizer "$M4_LLVM_BIN/opt-22" --filecheck "$FILECHECK"
```

- BasicAA differs on `gep-modulo.ll`, `noalias-inttoptr.ll`, `phi-aa.ll`
  and `vscale.ll`. The driver rejects bitcode output for `noalias-param.ll`.
- DCE lacks the knowledge-retention option for `basic-preservation.ll`
  and differs on `calls-errno.ll`.
- `EarlyCSE/memoryssa.ll` requests an unsupported debug flag or an
  unregistered EarlyCSE pipeline. The fixture directives remain strict.

## Integrated evidence

The release comparison was repeated for `dcfd6dc0` and `d7e7af08`.
Using the harness builds below, compare `measure.rs` outputs for
`<case> 1 ir` using each row of `measure.py::WORKLOADS`. The text
matched byte for byte. `measure.py::verify` assembled with preserved
use lists, ran `opt-22 -passes=verify` and `verify-uselistorder-22`,
and disassembled the bitcode. `compare_fold` passed. The release
`derived_struct_function` and `authored_pass` examples also matched
across revisions and LLVM verified their emitted modules. The latter
prints its module starting at `; ModuleID`.

To repeat the workload differential independently of timing, use the
release harnesses from [benchmark reproduction](#benchmark-reproduction).

```sh
LD_LIBRARY_PATH="$M4_LLVM_LIB" python3 -B - "$M4_BASE/measure" "$M4_HEAD/ownership_head" "$M4_LLVM_BIN" <<'PY'
from pathlib import Path
from subprocess import check_output
from tempfile import TemporaryDirectory
import runpy, sys

base, head, llvm = map(Path, sys.argv[1:])
h = runpy.run_path("docs/design/ownership-feasibility/measure.py")
assert "LLVM version 22.1.4\n" in check_output([llvm / "opt-22", "--version"], text=True)
with TemporaryDirectory() as out:
    for old, new, _ in h["WORKLOADS"]:
        ir = check_output([head, new, "1", "ir"])
        assert ir == check_output([base, old, "1", "ir"]), new
        h["verify"](Path(out), new, ir, llvm)
    h["compare_fold"](Path(out), base, head, llvm)
PY
```

The fallible schema case repeated the body of
`derived_fields_keep_their_types_before_a_terminator` against each
release library, printing the verified module. LLVM accepted the
identical output and its use-list order. The following fixtures in
`crates/llvmkit-asmparser/tests/fixtures/upstream/Assembler` matched
the installed `llvmorg-22.1.4` sources by `cmp`.
`llvm-as-22` accepted `insertextractvalue.ll` and rejected
`extractvalue-invalid-idx.ll`, `extractvalue-no-idx.ll`,
`insertvalue-invalid-idx.ll` and `insertvalue-invalid-type.ll` with
the diagnostics in `parser_corpus_manifest.txt`. The Rust parser corpus
passed the corresponding checks.

## Retained timing evidence

The timed implementation is `85a6cfd2` against `dcfd6dc0`. The schema
change affects generated bounds. The suffix mask compiles only in unit
tests. The measured construction, naming and execution paths are unchanged.
See `git diff 85a6cfd2..84574b82 -- 'crates/*/src/*' Cargo.lock`.
The original allocations are retained. The time distributions and
confidence bounds below were recomputed from the recorded pairs at
`d7e7af08`, without a new timing run.

The corrected release measured 24 alternating pairs on logical CPU 2,
with the same workloads and workspace optimization level as the original
review. Each pair emitted identical LLVM text. LLVM 22.1.4 verified the
outputs, round-tripped bitcode and use-list order, and matched the folding
case through `instsimplify,verify`.

| Workload | Baseline ms, median [P5–P95] | Candidate ms, median [P5–P95] | Median paired ratio | 95% upper | Allocation calls, baseline → candidate |
|---|---:|---:|---:|---:|---:|
| Suspend/resume lifting | 50.08 [46.56–54.80] | 48.60 [44.87–54.43] | 0.9774 | 1.0095 | 453,866 → 453,866 |
| Named ordinary arithmetic | 164.69 [160.62–181.30] | 167.69 [162.53–271.82] | 1.0158 | 1.0438 | 1,200,850 → 921,662 |
| Named scoped arithmetic | 169.96 [159.65–291.21] | 166.86 [163.41–337.49] | 1.0069 | 1.0269 | 1,200,850 → 921,662 |
| Ordinary instrumentation | 155.24 [149.21–186.17] | 148.30 [141.96–290.07] | 0.9618 | 0.9874 | 1,261,508 → 1,060,034 |
| Scoped instrumentation | 155.04 [147.23–210.77] | 151.56 [146.66–160.75] | 0.9699 | 0.9837 | 1,261,508 → 1,060,034 |
| Loop clone | 32.35 [28.40–40.75] | 32.03 [29.35–35.20] | 0.9756 | 1.0310 | 308,630 → 308,630 |
| Invoke spill | 30.58 [27.20–33.86] | 30.58 [28.16–32.29] | 1.0103 | 1.0196 | 292,262 → 292,262 |
| Warm MemorySSA | 28.16 [26.68–30.43] | 28.02 [26.24–30.60] | 0.9902 | 1.0279 | 19,404 → 19,212 |

```sh
python3 -B - <<'PY'
import csv, random, runpy
from pathlib import Path
p = Path("docs/design/ownership-feasibility")
h = runpy.run_path(str(p / "measure.py"))
rng = random.Random(73)
rows = list(csv.DictReader((p / "pairs-corrected.csv").open()))
for _, case, _ in h["WORKLOADS"]:
    pairs = [(int(r["base_ns"]), int(r["head_ns"])) for r in rows if r["workload"] == case]
    print(case, len(pairs), *(f"{v:.4f}" for v in h["summarize"](pairs, rng)))
PY
```

[Raw corrected pairs](pairs-corrected.csv) contain elapsed times for
both revisions. In optimized Rust 1.96.0 LLVM IR, the ordinary add
compares both operands' owner tags. The proof-bearing add has zero of
those comparisons. Both still read the arena, check pending interruption
and call the shared checked append path.

## Benchmark reproduction

[Controlled naming runs and raw samples](naming-attribution/README.md)
cover the original and modified naming implementations. The retained
vacant entry avoids the second map probe and the second value-arena
lookup. The stack formatter avoids a temporary digits allocation. The
controlled measurements compare changes to the naming leaf in isolation.

Build the release libraries in the baseline checkout at `dcfd6dc0` and
the corrected candidate checkout, using `cargo +1.96.0 build --release
--locked -p llvmkit-ir -p llvmkit-asmparser`. Set `M4_BASE` and `M4_HEAD`
to the absolute release target directories. From the corrected checkout
compile the common harness with and without the scoped path.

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
LD_LIBRARY_PATH="$M4_LLVM_LIB" python3 "$review_dir/measure.py" \
  "$M4_BASE/measure" "$M4_HEAD/ownership_head" "$M4_LLVM_BIN" "$M4_RESULTS" \
  --cpu "$M4_CPU" --pairs 24 --time "$GNU_TIME"
```

The LLVM binaries are the suffixed LLVM 22.1.4 programs listed in the
historical review. The harness compares emitted text, verifies with LLVM,
checks use-list order and runs the folding differential. Compile with
`--cfg unnamed` on both sides and use `--case arithmetic --case scoped`
to reproduce the unnamed comparison separately.

## Review boundary

Check `ModuleCore::begin_semantic_edit` callers and `analysis_revision`
comparisons in the acquisition paths when reviewing writer and cache
coverage. Ordinary schema emission still follows the legacy aggregate
path. Revision tracking covers the checked publication and property
writes named in the specification. It remains module-wide. Associated
folder errors, immutable storage leaves, precise dependency stamps,
cross-block proofs, pipeline recovery and persistent SSA changes remain
outside the slice. The `boxcar::Vec` experiment remains independent.
