# Revision 3.3 handoff

The [ownership-feasibility specification](../ownership-feasibility.md)
governs the slice. The [original M4 review](review.md) records the findings
and samples for `645c2111`. The corrected candidate is `85a6cfd2`.
M5–M7 remain gated on M4.

| Milestone | Handoff status |
|---|---|
| M0 | Ordinary adapted handlers and direct passes. Pass-authoring attributes were removed in the original slice. |
| M1 | Covered typed writes reserve an edit stamp and mark interruption at the shared publication leaf. Explicit global and function DSO-local writes use the owner. Instruction attachment checks the receiving owner and the metadata ID before writing. Legacy interior mutability remains outside these bounds. |
| M2 | Protected views are read-only. Only the checked typed addition and comparison family has protected emission. `available_value` retains integer widths, float kinds and pointer spaces. The verified callbr and musttail regressions cover placement. Custom folds used by the checked integer path reject invalid local substitutes on ordinary and protected builders. |
| M3 | Covered writes expire previous acquisitions in both manager kinds. Provider callbacks get subject-bound queries, and typed prefetch gets its own vacant registration. Test coverage includes replacement, dependency cycles and failed-pass recovery. A clean prefetch refusal returns the original verified module. A pass that could have exercised a legacy writer receives conservative recovery. |
| M4 | The integrated LLVM 22.1.4 differential and timing gate passed for the measured workloads. The pinned focused tests passed. Broader Rust QA is blocked by the generated `IrStruct` position bound described below. |

Focused validation command, using Rust 1.96.0

```sh
cargo +1.96.0 test --offline --locked \
  -p llvmkit-ir --test ownership_feasibility --test analysis_providers --test upstream_registry_drift \
  -p llvmkit-asmparser --test typed_pass_handlers --test parser_module_headers
```

The focused targets passed. The original full compiler run identified six
rust-src rendering differences on both the base and candidate. The
[snapshot comparison](compare-snapshots.py) documents the original six.
Report any different diagnostics separately from those baseline differences.

## Integrated evidence

The corrected release measured 24 alternating pairs on logical CPU 2,
with the same workloads and workspace optimization level as the original
review. Each pair emitted identical LLVM text. LLVM 22.1.4 verified the
outputs, round-tripped bitcode and use-list order, and matched the folding
case through `instsimplify,verify`.

| Workload | Median time ratio | 95% upper | Allocation calls, baseline → candidate |
|---|---:|---:|---:|
| Suspend/resume lifting | 0.9774 | 1.0095 | 453,866 → 453,866 |
| Named ordinary arithmetic | 1.0158 | 1.0438 | 1,200,850 → 921,662 |
| Named scoped arithmetic | 1.0069 | 1.0269 | 1,200,850 → 921,662 |
| Ordinary instrumentation | 0.9618 | 0.9874 | 1,261,508 → 1,060,034 |
| Scoped instrumentation | 0.9699 | 0.9837 | 1,261,508 → 1,060,034 |
| Loop clone | 0.9756 | 1.0310 | 308,630 → 308,630 |
| Invoke spill | 1.0103 | 1.0196 | 292,262 → 292,262 |
| Warm MemorySSA | 0.9902 | 1.0279 | 19,404 → 19,212 |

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

## Outstanding review

- `cargo +1.96.0 test --offline --locked -p llvmkit-ir --lib` cannot
  compile the existing `struct_schema.rs` unit tests. E0599 reports that
  generated methods for `extract_field`, `insert_field`, and
  `try_struct_poison` still use a generic `Positioning` bound. Those
  operations require `OrdinaryPosition` after the protected builder was
  restricted. Migrate the generated bounds in
  `crates/llvmkit-macros/src/ir_struct.rs`, then rerun the macro/schema
  tests and compile-fail cases. The macro is separate from the removed
  pass-authoring macros.
- Run the full pinned quality gates and compare intended compiler errors
  against the earlier baseline using the same Rust source configuration.
- Confirm that the accepted scoped writer and cache claims stop at the
  exercised leaves. Associated folder errors, immutable storage leaves,
  precise dependency stamps, cross-block proofs, pipeline recovery and
  persistent SSA changes remain outside the completed slice.
- Keep the `boxcar::Vec` experiment independent of ownership approval.
