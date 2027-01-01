# Focused instruction API refinement

**[Current root identity recommendation](roots/recommendation.md)** ·
[New controls and evidence](roots/README.md). The emission experience
below is approved. The later root investigation replaces the proposed
mandatory thread claim with independent owners.

**[Read the recommended API](recommendation.md)** · [Consumer examples](examples)
· [Emitted LLVM](records.ll) · [Effects](effects.md) · [Evidence](#verification-record)

The direction at [e36aadf8](https://github.com/r3bb1t/llvmkit/commit/e36aadf89638a0abb955433e7a40d1735794da20)
is approved. Base checkout `6003c745` adds only the mobile handout.
This remains an isolated experiment. Production changes are pending.

Reuse the [emission findings](../recommendation.md), [identity comparison](../ownership.md),
[earlier context probe](../../experiments/context-probe/README.md),
[typed issuer](../internal.md), [width witness](../width.md) and
[memory controls](../memory.md). Keep M7, arbitrary control flow, passes,
parser work, analysis and performance outside this investigation.

## Work list

- [x] Remove caller guards from exclusive construction. Check independent
  owners and consecutive definitions, including adversarial contexts.
- [x] Keep each signature in one place. Compare immediate definition with
  an existing declaration.
- [x] Compare concrete restricted reborrows and sealed capabilities.
- [x] Carry runtime exact shapes through shared generic loops.
- [x] Compose selectors across nested records and arrays of records.
- [x] Audit each direct result against actual effects and inspect the
  external caller through rust-analyzer.
- [x] Exercise real early errors inside scoped entry.
- [x] Align the memory caller with real named schema refusal.
- [x] Consolidate the recommendation and evidence.

## Verification boundary

The previous handout used LLVMKit's own reader. This round also runs
actual LLVM 22.1.4 binaries. See [the independent oracle](oracle.md).

## Identity and reproduction

[The combined ownership trial](identity.md) reuses the earlier
context result and tests the additional conditions required by a
consuming return and simultaneous scoped callers. [Source](src/lib.rs).
From this directory, after setting the [LLVM tools](oracle.md), run

```sh
python3 check.py 1.96.0
python3 check.py stable
cargo +1.96.0 clippy --all-targets --locked --no-deps -- -D warnings
```

The lab has its own Cargo workspace with the actual LLVMKit IR crate
as a path dependency. The executable examples are downstream crates.
To avoid committing generated objects set `CARGO_TARGET_DIR` outside
the research directory.

## Signatures

[Why the type belongs at creation](signatures.md). The same function builder opens an exclusive or scoped entry. The old fixed `open` shorthand from `2d3571cc` is superseded here.

## Helpers and editor

[Concrete reborrow or sealed operation set](helpers.md). Run `python3 editor_probe.py` here. Both helper styles operate on the same typed values.

## Exact shapes

[Use a shared loop from static and admitted inputs](exact.md). The current restricted grammar also tests exclusive width binding with no callback.

## Memory

[Typed nested projection](records.md) includes [the actual verified IR](records.ll) and isolates two production array restrictions. The LLVM oracle rejects a corrupted GEP in this example.

## Production effects

[Signature by signature](effects.md) with an [actual LLVMKit caller](production.rs) and the existing protected record caller. The runner checks both independently through LLVM.

## Fallible callbacks

[Propagate a real failure with `?`](errors.md). A successful callback returns the correct original module. Early rejection leaves the prefix in storage.

## Named schemas

[First-use allocation](records.md#why-the-allocation-has-a-question-mark) now uses `?` in ordinary and scoped callers. Both the production fixture and the prototype exercise a real schema conflict.

## Independent owners and stored results

[Two ordinary writers](session.md) share a split root without sharing operands. Save a scalar identity and re-admit it in another visit without borrowing the application for the writer lifetime.

## Verification record

Measured at [ff45d891](https://github.com/r3bb1t/llvmkit/commit/ff45d891bf955b6b29918fac35a9a051934c203b)
with production sources unchanged from `6003c745`. Run from this directory
with the [LLVM environment](oracle.md), Python 3, rust-src, and a
rust-analyzer on PATH. The code and drivers are identical in this report.

```sh
export CARGO_TARGET_DIR="$(mktemp -d)"
python3 check.py 1.96.0
python3 check.py stable
cargo +1.96.0 fmt -- --check
rustfmt +1.96.0 --edition 2024 --check production.rs controls/*.rs weak.rs
cargo +1.96.0 clippy --locked --all-targets --no-deps -- -D warnings
python3 editor_probe.py
python3 ../editor.py
```

* Each `check.py` run observed **44 expected compiler rejections** and
  **14 assembled and independently verified LLVM modules**. The
  `stable` toolchain was rustc 1.101.0. These are per-run results.
  Each control compiles and runs first with no rejection selected.
  The driver also requires the deliberately weaker designs to accept
  foreign operands. They are counterexamples, not positive safety tests.
* Both real LLVMKit callers are included in those module counts.
  `llvm-as` and `opt` reported 22.1.4. The assembler rejected a bad
  return and a corrupted field ordinal. The separate verifier rejected
  a non-dominating use. Verification says nothing about behavioral
  equivalence or UB in an arbitrary input program.
* `python3 editor_probe.py` produced **30** completion and hover
  responses in total with rust-analyzer 1.96.0. `python3 ../editor.py`
  passed the prior editor probes after factoring the stdio client.
  The server logged file-watcher warnings in this container, but all
  requests completed. Stable Cargo also warns about the existing
  llvmkit-ir package homepage duplicating its repository URL.
  The 1.96.0 lint and formatting commands above passed.
* For individual results see [editor ergonomics](helpers.md),
  [shape preservation](exact.md), [selectors](records.md),
  [independent roots](session.md) and [callback errors](errors.md).
  The commands exercise an isolated workspace. They make no claim about
  production-wide tests, universal validity or panic freedom.

## Checkpoints

| Commit | Research preserved |
| --- | --- |
| `dafa28f8` | Focus and independent LLVM oracle |
| `2d3571cc` | Exclusive identity and counterexamples |
| `78c70c74` | One typed signature and recorded declarations |
| `c0a3f14c` | Reborrows, sealed arithmetic and LSP |
| `7c0f5c6d` | Exact runtime widths through a loop |
| `3f6ba7d3` | Nested record paths and array restrictions |
| `63891104` | Actual production effects and verified output |
| `41df03d7` | Checked callbacks and early recovery |
| `e43b277e` | Named schema conflict and first-use allocation |
| `ff45d891` | Simultaneous ordinary roots and saved IDs |

The former policy choice is addressed by the
[follow-up root study](roots/recommendation.md). Production
implementation, public API approval and M7 remain separate.
