# Performance lab 03 · reading and transforming existing IR

Research from [1c80ea14](https://github.com/r3bb1t/llvmkit/commit/1c80ea14). [D1–D18](../architecture.md), the [reader contract](../consumer-review/REVIEW.md), [first](../performance-lab/RESULTS.md) and [second](../dense-lab/RESULTS.md) experiments are prerequisites. Nothing here authorizes a port.

## Protocol recorded before timing

Use the same textual inputs, separate LLVM 22.1.4 and Rust workers, Linux monotonic and thread clocks. Record parsing, input verification, preparation, timed work, output verification, observation and destruction separately. Preserve work and count effects. Distinguish algorithm probes, framework tests, matched transformations and full lifetimes. Avoid attributing contract differences to type safety.

Six independent sessions, two alternating placements, randomize direction and reverse pairs. Bootstrap sessions then order cycles. Keep slow pairs, CPU steal windows and order splits. Measure memory and simulated events outside timing. Repeat small tasks inside the timed boundary. Isolate real-crate changes from restricted storage and cache probes. Reject a faster transformation if its answers, IR or execution differ. Preserve adverse results and label unsupported families.

## Checkpoints

1. Input generator and method. Reuse the previous environment with `P=$W/passes`. Run `python3 inputs.py` here. Includes original synthetic inputs and unedited compiler output from `front.rs`. The next steps are the paired drivers, real-crate dominance replacement and reader experiments.

2. [Rust](bench.rs), [reference](ref.cpp), [LSP boundaries](evidence/nav.txt). The reference uses the pinned libraries externally. The previous Core build lacked RTTI needed by the pass libraries. Build `bash core.sh` under P, then `bash ref.sh release`, `bash ref.sh native`, `bash ref.sh core`. Run `bash kit.sh kit release val native`. LLVM release libraries stay at distribution settings except the rebuilt Core in core. The first compiler case (intrinsics.rs) was rejected at intrinsic declaration attributes. front.rs instead computes shift/XOR arithmetic with the same compiler, with no edits to generated IR. An early mixed-input run found the partial simplifier did not remove x + 0. Keep it as a negative control and use a foldable arithmetic seed for comparisons.

3. [Dominance](rpo.rs) and [DCE scratch](overlay.py) together in an isolated real crate. Run `python3 overlay.py all` once in fresh P, then `bash kit.sh all release val native`. [Random oracle](evidence/dominance.txt) via `rustc --edition 2024 -O -C overflow-checks=yes oracle.rs -o $P/oracle && $P/oracle`. [Driver screen](evidence/screen.txt) via `python3 run.py screen`. [Independent execution](evidence/audit.txt) via `python3 audit.py`. The screen checks all 110 planned base, scaling and integration input rows including repeats. [Plan](run.py) records trial sizes before acquisition. No edit to the shipped library.
