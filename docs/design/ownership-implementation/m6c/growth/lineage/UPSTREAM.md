# D11 research provenance

LLVMKit-specific out-of-workspace controls. Baseline `d606d50c` and
llvmorg-22.1.4. No production tests or goldens added. See the [production
registry](../../../../../../UPSTREAM.md) and [preceding cases](../../erasure/UPSTREAM.md#incremental-construction).

| Evidence | Provenance and boundary |
|---|---|
| navigation.py | Rust-only LSP navigation of crates/llvmkit-ir/src/ssa_builder.rs. Compare Braun et al. CC 2013, figures 3 and 4, as cited in that file. Upstream C++ has no Rust loan or identity proof. |
