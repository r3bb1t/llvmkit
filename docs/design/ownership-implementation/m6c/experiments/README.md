# M6C Phase 1 compiler evidence

**Follow-up.** The [linked schema runs](../decisions.md#linked-schema-observations)
record later execution on both Rust toolchains. This document preserves
the original metadata-only evidence below.

The library was built from a clean Git export of
[`ee05047b315a89e1fff16cbe98c0cae0296628b6`](https://github.com/r3bb1t/llvmkit/commit/ee05047b315a89e1fff16cbe98c0cae0296628b6).
It used the x86-64 Linux Rust 1.96.0 compiler, Cargo 1.96.0, all features of
the `llvmkit-ir` library, a private empty Cargo target directory, locked and
offline dependencies and Cargo's default dev profile. Source lookup used the
existing Cloud rust-analyzer setup. For the build, the Cloud CI compiler
wrapper supplied its source-free Rust 1.96.0 sysroot
(`RUSTC_WRAPPER=/workspace/scratch/m5/rustc-ci`). That wrapper is optional
for reproduction with a normal local 1.96.0 toolchain. Downstream fixtures
used `rustc` directly against the resulting
`libllvmkit_ir-fbfcc859f476e58b.rmeta`, with SHA-256
`3d1c2f72abad111f1f85cc81e383823ebdb81bb17fb15861bfc46287dfcd0345`.
LLVM 22.1.2 in `rustc -Vv` identifies the compiler backend. These particular
probes did not execute native LLVM. The project reference remains 22.1.4.

From the repository root, with the Cargo dependencies already available:

```sh
bash docs/design/ownership-implementation/m6c/experiments/reproduce-phase1.sh /path/to/new/output
```

The script documents the exact source-export, Cargo, direct compiler and
model invocations. It verifies the expected diagnostic class for each
rejection. The [build log](results/check.log) and [compiler
identification](results/rustc.log) preserve the original run with the
temporary paths normalized.

| Experiment | Observed result |
| --- | --- |
| [Single generic downstream declaration](nominal.rs) | Accepted under `-D warnings`. Its three retyping functions accept the same physical layout under distinct Rust nominal identities. This violates the intended exact semantic identity contract irrespective of runtime behavior. |
| Single declaration with `--cfg invariant_control` | `StaticAccessValue` rejects the same substitution with [E0308](results/nominal-control.log). |
| Two declarations with distinct physical layouts, archived as `prior-variance/probe.rs` | Accepted under explicit lint allowance and accepted under default lint behavior with a [future-incompatible warning](results/variance-default.log). Rejected under [`-D warnings`](results/variance-deny.log). No nightly Rust or feature gate is involved. |
| Archived historical combined invariant control | [Rejected](results/invariant-control.log) with E0308 as well as an unrelated misplaced inner attribute. The single-declaration control isolates the variance rejection and is the authoritative control. |
| [Public runtime reproducer](variance-runtime-main.rs) appended to `prior-variance/probe.rs` | Accepted in metadata-only mode under `-D warnings`, inheriting the fixture's targeted lint allowance. There is no linked execution result. The builder's field projection uses an internal assertion, which remains a separate source-backed risk. |

## Borrowing and generation feasibility

The original [standalone script](../feasibility.sh) was run with Rust
1.96.0. Its [captured summary](results/feasibility.log) records the positive
dynamic-loop cases at zero and nine iterations, counted immediate emission,
a downstream closed-layout declaration and retained epoch expiry. An
ordinary invariant borrow can unify across two independent owners.
The higher-ranked scope rejects cross-point use and position escape.
Separate negative cases check live observation, a reentrant `fmt::Write`,
a forged layout implementation and a wrong static selector. The script
checks the diagnostic class before reporting rejection. Intermediate
diagnostics were temporary and the script reproduces those checks.
The spike is an isolated model. Its epoch and writer implementations
have yet to be integrated or measured in llvmkit.

These are llvmkit-specific Rust evidence contracts under D1, D3, D4, D6,
D7, D8 and D10. D11's upstream semantics checks are separate. The
[handoff](../../../m6c-construction-safety.md) contains the implementation
source references.
