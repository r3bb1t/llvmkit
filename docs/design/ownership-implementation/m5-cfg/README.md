# M5 CFG checkpoint measurements

Compare M4 `fa413c65000d61cd7a7601dcecb448fc6a7f94d2` with tree
`7e00dba913f1a6fa17aae4165432c9503420a37e` on x86-64 Linux. Commit
`4b80a59530703c54f396465f6452d879946d24f7` has the same library,
workspace configuration and measurement inputs. Only the compiler
diagnostic fixtures and a fixture comment differ. To reproduce the tree
exactly, restore the seven changed stderr files and the one changed Rust
fixture in `crates/llvmkit-ir/tests/compile_fail` to their parent versions
in a scratch export. Omit the new stderr file.

[Raw pairs](pairs.csv) include all series. [Summary](summary.csv)
gives the marginal times in ms, paired median ratios, one-sided 95%
bootstrap upper bounds, allocator call counts, peak heap bytes and peak
RSS in KiB. [Digests](digests.csv) cover emitted and LLVM round-tripped
assembly, with the module ID removed from the latter. The driver requires
byte-identical inputs across builds, LLVM 22.1.4 assembly, verification
and use-list checks. The main run also checks native folding against
`instsimplify,verify`.

## Reproduction

Use an empty scratch location for each side's source and Cargo target.
Export each revision with Git and run the following in each export.

```sh
cargo +1.96.0 build --release --locked --offline --target-dir "$target" \
    -p llvmkit-ir -p llvmkit-asmparser
```

From the repository root, `bash docs/design/ownership-implementation/m5-cfg/prepare.sh "$inputs"`
recreates both consumer sets in a fresh directory, applies the
[API adaptations and control changes](consumers.diff) and checks all
24 [input hashes](inputs.sha256). For each side, set `side` to `base` or
`head`, `target` to its absolute target path and `bin` to an empty directory.

```sh
source_dir="$inputs/$side"
review="$source_dir/docs/design/ownership-implementation"
compile_probe() {
    rustc +1.96.0 --edition=2024 -C opt-level=1 -L "dependency=$target/release/deps" \
        --extern "llvmkit_ir=$target/release/libllvmkit_ir.rlib" "$@"
}
compile_probe --cfg scoped --crate-name "ownership_$side" \
    "$source_dir/docs/design/ownership-feasibility/measure.rs" \
    --emit=link,llvm-ir,asm --out-dir "$bin"
compile_probe "$review/phases.rs" -o "$bin/phases"
compile_probe "$review/warm.rs" -o "$bin/memory-control"
compile_probe "$source_dir/isolated/warm.rs" -o "$bin/isolated-control"
```

With competing builds stopped, invoke the pinned Python driver separately
for each row. Use absolute paths and one fresh output directory per series.
CPU 4 was used here. The paired order alternates starting with M4. The
bootstrap seed is 73 for each driver invocation. Interpret each series in
the driver's workload order.

```sh
python3 -B "$inputs/head/docs/design/ownership-implementation/measure.py" \
    "$base_binary" "$head_binary" "$llvm_bin" "$out" --cpu 4 \
    --pairs "$pairs" --time "$gnu_time" "$@"
```

| Series | Binaries | Pairs per case | Additional arguments |
| --- | --- | ---: | --- |
| perf | ownership_base, ownership_head | 24 | none |
| repeat | ownership_base, ownership_head | 48 | `--case lifting --case clone-loop` |
| warm | ownership_base, ownership_head | 64 | `--case warm` |
| phases | phases | 24 | `--phases` |
| memory | memory-control | 32 | `--memory` |
| isolated | isolated-control | 32 | `--memory` |
| spill-repeat, isolated-spill | ownership_base, ownership_head | 48 each | `--case spill-invoke` |

A language server was active around the start of the first extra spill
repeat. Keep that run as a diagnostic only. The second repeat followed a
language server stop. Both flagged the same workload. Neither changes the
original primary series.
