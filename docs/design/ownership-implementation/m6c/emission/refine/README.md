# Focused instruction API refinement

The direction at [e36aadf8](https://github.com/r3bb1t/llvmkit/commit/e36aadf89638a0abb955433e7a40d1735794da20)
is approved. Base checkout `6003c745` adds only the mobile handout.
This is an isolated experiment. No public spelling or production change
has been approved.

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
- [ ] Consolidate the recommendation and evidence.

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
