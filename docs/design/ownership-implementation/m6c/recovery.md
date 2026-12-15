# M6C recovery checkpoint

The [construction safety handoff](../../m6c-construction-safety.md) records
the initial investigation. Its source reference is
[`ee05047b`](https://github.com/r3bb1t/llvmkit/commit/ee05047b315a89e1fff16cbe98c0cae0296628b6).
This checkpoint leaves production source and the validated M5 branch at
their established revisions.

## Extracting the evidence

The [recovery archive](recovery.tar.gz) retains the original candidate
patch contents and the available original diagnostics, fixtures and notes.
The [member checksums](recovery.sha256) cover each extracted file. Run
from the repository root.

```sh
evidence="$PWD/docs/design/ownership-implementation/m6c"
output=$(mktemp -d)
tar -xzf "$evidence/recovery.tar.gz" -C "$output"
(cd "$output" && sha256sum -c "$evidence/recovery.sha256")
```

The archived notes preserve their original paths as provenance. Put the
LLVM 22.1.4 binaries on `PATH` or select their absolute paths on the
current machine. Run the archived native musttail fixtures from
`$output/musttail-native` with that LLVM's `opt -passes=verify
-disable-output`. The two valid inputs are `preallocated-valid.ll`
and `ordinary-bundle.ll`. For the rejected inputs the archived logs
retain the diagnostics. Some notes refer to older split variants of
candidates. Use the complete candidate named in the table for recovery.

## Candidate implementation patches

| Archive member in `candidates/` | Origin and dependencies | Verification before preservation |
| --- | --- | --- |
| `attribute-payload-and-attachments.patch` | `/workspace/scratch/m6-schemas/`. Combined payload and attachment candidate from the `22346c57` source snapshot. It uses the shared `MAX_VALUE_ALIGNMENT_EXPONENT` and touches the registry alongside other M6 slices. | Checked against scratch copies, with the registry hunk reconciled separately. Integrated compilation and a full conflict review remain open. |
| `declared-callable.patch` | `/workspace/scratch/m6-pending/`. Exact starting revision unconfirmed. Its `value_id.rs` context predates the floating shape import. Reconcile its errors with musttail and finish separate ABI attributes, protected invocation and variadic contracts. | No retained integrated test result. It represents a declared contract for a persistent scalar pointer. Determining the runtime callee's ABI is a separate matter. |
| `checked-musttail.patch` | `/workspace/scratch/m6-musttail-corrected/`. Base `8696a63bffbc5e15fb76803c5bda7dfe4cd2dcb3`. Corrected full variant includes the fixed parameter preallocated-bundle rule, superseding the earlier candidate. | Scratch replay and whitespace checks including working copies at `b7eb0b1d0761a6bddc927459a0b7ce170cd3433d`. Standalone formatting and pinned native verification. Cargo integration pending. |
| `integer-casts.patch` | `/workspace/scratch/m6-integer-casts/`. Base `479f61fa76f9668ae97ed00bfd0b256690de3ab6`. Uses existing integer-shape and instruction-result projections. Constructor/parser admission and verifier coverage differ for vector lengths. | Standalone formatting and scratch replay including working copies at `8d13e960da871942afec1434d5f1e4c496e3ed4d`. No compiler or Cargo run against the patch. |
| `pipeline-recovery.patch` | Original `/workspace/scratch/m5b/cfgssa/recovery6/all/combined.patch`. Base `8696a63bffbc5e15fb76803c5bda7dfe4cd2dcb3`. Covers recovery across six pipeline drivers. Precise analysis preservation is separate. | Replayed over scratch work that included changes at and after `b7eb0b1d`. Cargo integration pending. |

These are unfinished candidates. Preserve the archived originals when
porting them to a future implementation checkpoint. Reconcile source
context and verify each against its actual integration state.

## Compiler and checkpoint evidence

- [Schema variance](schema-variance.md) explains the old downstream
  compiler behavior. `prior-variance/` retains source, control
  diagnostic and emitted metadata. The earlier probe used a cached
  llvmkit artifact of unconfirmed provenance. The clean-build repeat is
  a separate investigation milestone.
- [Borrowing and generation feasibility script](feasibility.sh) is the
  unfinished isolated experiment. The initial invocation could not find
  the compiler. No completed run is attributed to the preserved version.
  Run it with Bash and a Rustup-managed 1.96.0 toolchain.
- `rmw-checkpoint/` retains available [M6 checkpoint](../../m6-in-progress.md)
  logs. The original IR log includes a D11 provenance failure from a
  malformed source citation. The registry log records the successful
  recheck after correction. Use the linked checkpoint for the verified
  source tree.
- `request.txt` records the scope of the subsequent research continuation.
