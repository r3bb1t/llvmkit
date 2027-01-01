# Instruction emission · research index

**[Independent construction without TLS](refine/roots/recommendation.md)**
supersedes the acquisition policy in the instruction trial below.
[Root evidence and callers](refine/roots/README.md).

**[Current API refinement](refine/recommendation.md)** · [Compiling callers](refine/examples)
· [Evidence and reproduction](refine/README.md). The direction at
`e36aadf8` is approved. The following handouts describe the earlier
trial and retain its original spellings.

**[Open the mobile review](mobile.md)** to see Rust and the emitted IR
directly on GitHub. [Read the full PDF](llvmkit-emission.pdf) for an
offline copy with every example expanded.

Read the [recommendation](recommendation.md), then the
[instruction reference](reference.md). The [mixed caller](lab/examples/signatures.rs)
and [application](lab/examples/application.rs) show exactly how much
annotation reaches application code. For the interactive HTML version,
save [the handout](review.html) to a file and open the file locally.
GitHub's Raw view displays the HTML source.

Baseline at LLVMKit `038fed9e` on `feature-71/m6-in-progress`. The
[stronger D17 objective](../doctrine-drafts.md#d17-validity-by-construction)
is approved. Exact signatures, amendments to the published doctrines and
production changes still need review. All code here is experimental.
M7 remains paused.

## Questions for this round

- [x] Can repeated functions use a stable module type with no growing
  history? Compare ordinary, scoped and context-based identity.
- [x] Can a helper end the sole block, an arm and a discovered block
  without understanding how their parents are stored?
- [x] Establish arithmetic, comparisons, vector shapes, conversions and
  precise literals. Separate an existing value from an inserted operation.
- [x] Exercise memory, nested schemas, aggregates, explicit pointer
  interpretation, atomics and independently retained identities.
- [x] Exercise PHIs, branches, switches, calls and required suffixes.
- [x] Inspect completion, inference, hover and diagnostics in an external
  consumer with rust-analyzer.
- [x] Consolidate the reference, consumer examples, actual limits and
  implementation order. Compare alternative names and property surfaces.

Read [previous trials](../validity/construction/README.md),
[the M6 checklist](../../../ownership-implementation.md#m6--semantic-api-and-analysis-guarantees),
[semantic instruction design](../../../semantic-instructions.md) and
[working decisions](../decisions.md). Retain the existing D8 and M5
boundaries. This round covers them only when an emission depends on them.
General editing, passes, analysis, parsing, storage tuning, intrinsics
and optimizer investigations are outside this round.

## Ordinary ownership trial

[Read the comparison](ownership.md) and [external example](lab/examples/completion.rs).
Run `python3 run.py 1.96.0` and `python3 run.py stable` here. The Python
driver builds the isolated lab and reuses the independent M6C reader.
`CARGO_TARGET_DIR` can point to the main checkout's cache. Set
`EMISSION_TARGET` separately for the lab if desired. The reader needs
the repository's locked dependencies. Warnings in the lab are rejected.

## Arithmetic expressions and shapes

[Inference and folding](arithmetic.md) and the [caller](lab/examples/arithmetic.rs)
cover arithmetic, selected casts, comparisons and both lane count kinds.
The lab runner invokes the negative programs and independent reader.

## Memory and IDs

[Record and Page](memory.md) exercise typed addresses, explicit
interpretation, dynamic selection, aggregates and atomic results. The
runner checks the actual production Record program and the rejected
array-of-records trait bound separately from the prototype.

## Branch, switch, PHI and calls

[Control flow](flow.md) compares an ordinary branch arm with a scoped
visit, duplicate switch admission, a late incoming value and a restricted
tail call. Run the same lab driver. Keep M7 separate.

## Dynamic equality

[Width experiment](width.md) and [caller](lab/examples/width.rs) share
an arithmetic helper across static and runtime integers. The normal
runner exercises persistence, mismatch, foreign relations and escape.

## Caller and editor

[Editor evidence](editor.md) records inference and diagnostics.
Run `python3 editor.py` here. The [application](lab/examples/application.rs)
executes shared helpers with native arithmetic and an IR builder.
The deliberate caught panics in the application and typed issuer examples
are expected. The test process itself must succeed.

## Internal evidence

[Private typed issuer](internal.md) tests the same load, arithmetic and
store sequence with instruction records and compiler failures inside
the operation layer. The runner includes a caught application failure
between complete instructions in this example.

## Proposed instruction reference

[Review the public surface](reference.md). For inventory coverage,
use local LLVM source snapshots for [22.1.4](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Instruction.def)
and [main at 37a0e59ee724](https://github.com/llvm/llvm-project/blob/37a0e59ee72492276934be3e9fa1963fff570b6f/llvm/include/llvm/IR/Instruction.def).
Set `LLVM_RELEASE` and `LLVM_MAIN` to their respective `llvm` directories.

```sh
python3 catalog.py "$LLVM_RELEASE/include/llvm/IR/Instruction.def" "$LLVM_MAIN/include/llvm/IR/Instruction.def"
```

Omit the second argument for a release-only check. The check compares
names against the reference and catches missing release rows. It
measures documentation coverage, separate from tested constructors
and semantic validation.

## Mixed signatures

[Integer, floating and void paths](lab/examples/signatures.rs) use
one module type. [The general return helper](ownership.md#vary-the-signature-within-the-same-loop)
projects LLVMKit's `FunctionSignature::Ret`. The LSP driver checks
that only the applicable return is suggested.

## Checkpoint trail

Use `git log --oneline 038fed9e..HEAD -- docs/design/ownership-implementation/m6c`
from the repository root. The production source remains at the baseline.

| Revision | Evidence added |
| --- | --- |
| `fd79ed2c` | Narrow scope and approved objective |
| `901347d5` | Stable loop, ownership failures, direct and scoped identity |
| `d80f6100` | Arithmetic, literal and vector constraints, folding |
| `c0b5f554` | Memory, schemas, dynamic field selection, atomics, IDs |
| `2301ca76` | Late PHI input, switch retry and callable constraints |
| `1bb2bb07` | Match runtime widths once |
| `5abcf89d` | Editor probes, backend-independent application and interruption |
| `fea20c85` | Private typed instruction records |
| `3ff32e76` | Reference coverage against LLVM release and main |
| `bbeb7e19` | Mixed signatures and return projection |
| `0d356df7` | Header projection from the actual signature, single return slot |
| `c5b8ab87` | Consolidated architecture, plan and compiled recommendation snippets |

## Reproduction and handoff

Run in this directory with the Rust toolchains and Cargo dependencies
installed. The selected toolchains here were 1.96.0 and stable 1.101.0.
Use separate target directories for the workspace and lab if desired.

```sh
python3 run.py 1.96.0
python3 run.py stable
python3 editor.py
cargo +1.96.0 fmt --manifest-path lab/Cargo.toml -- --check
cargo +1.96.0 clippy --manifest-path lab/Cargo.toml --locked --all-targets --no-deps -- -D warnings
cargo +1.96.0 run --locked --manifest-path lab/Cargo.toml --example signatures -- 129
cargo +1.96.0 run --locked --manifest-path lab/Cargo.toml --example width -- 97
```

At review revision `c5b8ab87`, each `python3 run.py` invocation above
reported 51 expected compiler rejections including the separate
production IrField bound and 11 parsed and verified emitted modules.
That includes the Rust snippets from
[the recommendation](recommendation.md) as a single external caller. The original Record program also
uses the real module verifier. These checks cover the research workspace.
The complete production workspace and full upstream differential suite
are separate implementation gates.

The optional `python3 handout.py /path/to/review.html` uses Pandoc
with GFM support and Pygments. It embeds actual outputs from the
Rust 1.96.0 example drivers. Two caught panic messages are intentional.
The HTML file has no scripts or external runtime dependencies.

The remaining decisions and implementation gates are in
[the recommendation](recommendation.md#suggested-implementation-order-after-approval).
The direct identity spelling, extent of naming shortcuts and actual
per-operation publication proofs need review. Stop before production
work or any M7 changes.
