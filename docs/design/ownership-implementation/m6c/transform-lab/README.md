# Transformations · research notebook

Base [e16d353f](https://github.com/r3bb1t/llvmkit/commit/e16d353f84297008cb26edd6ef288b288cc5ca4c). [Consolidated obligations](../architecture.md), [consumer API](../consumer-review/REVIEW.md), [construction](../performance-lab/RESULTS.md), [dense rows](../dense-lab/RESULTS.md), [pass baseline](../pass-lab/RESULTS.md) and [validity-preserving edits](../pass-design/DESIGN.md) apply. Experiments only. No changes to the production API, D1–D18, CI or M7.

## Protocol and checkpoints

1. Test the literal replacement loop, including independent cursors sharing a Rust type, and pin a real upstream exception. A candidate has to admit the actual relationship before it can consume it. [Evidence](evidence/boundary.txt) · [provenance](UPSTREAM.md).
2. Compose a single private graph, typed editor, DCE, CFG and analysis controls. Compare genuine alternatives, verify externally, and measure realistic algorithms separately from the fixed-shape subset.
3. Reconcile exported signatures with D8 and D18. Keep the numbers from full LLVMKit separate from the integrated experiment and compare the same algorithm on LLVM as well as native built-in passes. Preserve raw runs, failure cases and editor evidence.

The scratch directory X is independent of every checkout. Start with the environment in [the previous replay](../pass-design/REPLAY.md), then set `export X=$W/transforms` and `mkdir -p "$X" evidence data`. First control from this directory is `python3 boundary.py`. The earlier linker maps were compressed after verifying content. Cargo caches were retained.

4. [Matched LLVM worker](reference.cpp) · run `bash reference.sh release` and `bash reference.sh core` using the earlier Core and LLVM environment. [Link selection](evidence/link.txt). Both standalone workers build NoFolder inputs, apply the same family of small passes, independently verify before and after, and support writing the IR. The paired run excludes file IO.

5. [Downstream pass](client.rs), [integrated compact graph](graph.rs), [audit](audit.rs), [compiler controls](evidence/compiler.txt) and [external editor session](evidence/lsp.txt). Run `python3 control.py` then `CARGO_TARGET_DIR="$X/probe" python3 lsp.py`. In the closed admitted grammar both the invocation and individual step are invariant. The manager issues a single exclusive editor to a higher-ranked function. No brand constructor is public. Reusing an old operand pins the loan. The unrestricted invariant-loan counterexample in checkpoint 1 still compiles and rules out that weaker design.

6. [Downstream build](build.py) and [independent equality checks](audit.py). The first sweep uses `for b in page flat wide linked tiny invalidate checked release profile alloc xonly; do python3 build.py "$b"; done`. Compress generated assembly and host IR outside the checkout as needed. Run `python3 audit.py compare variants`. [Recorded build costs](evidence/build.txt) and [76 checks](evidence/equality.txt). The initial x,y worker could not reproduce the previous x-only workload. The exact xonly replay and the matched x,y schedules are distinct.

7. First paired sweep in [trials.py](trials.py). `python3 trials.py` then `python3 ../pass-lab/stats.py`. 9,168 pairs, 149 cells. Early result: page geometry matters more to this implementation than expected. The flat pool substantially beat the resizable page directory during several edits. Controls in [checks.rs](checks.rs) and [check.py](check.py) include a 100,000-step chain, stale reuse, callback failure and a deliberately injected interruption. Run `python3 check.py`.
