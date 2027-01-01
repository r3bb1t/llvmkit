# Post-M5 handoff

**Historical M5 record.** Use the [D1–D18 specification](m6c/architecture.md)
for the current branch, superseding decisions and migration gates.
The branch and status below refer to the M5 review.

The branch is `feature-71/memory-alias-architecture`. M5 passed its
exclusive ownership and publication gate at `7e47f124f0c2a63b981ac4dcde1bda56cafb2196`.
The baseline repair source is `45464324c11faaa280971e08cff7d0cc685e7d78`. The containing design
commit records the handoff separately. The M4 comparison is still
`fa413c65000d61cd7a7601dcecb448fc6a7f94d2`. M6 and M7 are paused until
explicit authorization. Neither milestone gate is satisfied.

## Workspace baseline repair

Nine inherited assertions assumed inline attributes where LLVM prints
attribute groups. The corrected checks bind exact group contents to the
function that references them and retain checks for a single actual memory
attribute. The full pinned NVVM fixture and all original `CHECK` directives
run unchanged, including digit captures. The EH test now matches LLVM's
exact typed T2 first failure and separately exercises the original wrong-pad
and missing-personality checks. All original EH `RUN` lines also pass against
LLVM 22.1.4 with FileCheck. A checked CFG regression exercises the four
previously unasserted refusal variants without changing the coverage guard.
The approved M5 writer, membership, unresolved-reference and recovery work
is intact.

The production correction is in constant call folding. For modelled math
library calls, it honors `nobuiltin`/`builtin`, `strictfp`, the actual callee
and its library prototype, and declines negative and non-finite inputs.
The explicit supplied-callee form now observes that operand. Target
availability is checked once and the result uses a typed float constructor.
This preserves the existing deterministic `sqrt` policy. LLVM's general
FP libcall folding can decline under its `AllowNonDeterministic` switch;
the llvmkit deterministic-mode tests for supported `sqrt` are retained.

The [unsupported optimizer ledger](../ownership-implementation.md#post-m5-quality-baseline)
is separate from these defects. Keep the 11 original failing strict runs
visible. Their optimizer features or driver modes are outside this repair,
and the strict runner's command lines and checks are unchanged.

Current emission contracts still admit interruption, reentrant assembly
observation and revision exhaustion through `PublicationError`. Named
publication can also reject NUL or a full suffix cycle. Independent IDs
require owner and liveness admission. Generated field emission can still
refuse a retired input or a genuine publication effect. The
[Record effect audit](../ownership-implementation.md#publication-and-folding-audit-for-the-unnamed-record-path)
is the starting point for the M6 signature-by-signature review.

## Verification

Run from the root using Rust 1.96.0. Use the source-free Rustup installation
for the workspace test as described in the [checklist](../ownership-implementation.md#post-m5-quality-baseline).
The Cloud run used `CARGO_PROFILE_TEST_DEBUG=0` for capacity, with debug
assertions and default incremental compilation enabled. LLVM executables
and FileCheck were from 22.1.4. The following commands describe the quality
and differential gates for this checkpoint.

| Check | Result |
| --- | --- |
| `cargo +1.96.0 fmt --all -- --check` and seven package license comparisons | Passed. |
| `cargo +1.96.0 check --locked --workspace --bins` | Passed. |
| `cargo +1.96.0 clippy --locked --workspace --all-targets --all-features -- -D warnings` | Passed. |
| `RUSTDOCFLAGS='-D warnings' cargo +1.96.0 doc --locked --workspace --no-deps --all-features` | Passed. |
| `cargo +1.96.0 test --locked --workspace --all-targets --all-features --no-fail-fast` | 3,749 passed, 0 failed, 1 ignored. Includes unchanged compiler snapshots, verification and typed error coverage. |
| `cargo +1.96.0 test --locked --workspace --doc --all-features` | 61 passed, 0 failed, 8 ignored. |
| `cargo audit` using Cargo Audit 0.23.0 with the retained advisory DB | Passed for 105 locked dependencies. Database `9af89d8dc6de67777f9d58b78106c8add835ea2b`. |
| `upstream_pass_parity.py` with the release `upstream-pass-driver` and native `opt` | Identical strict M4 and repair logs, 11 pass and 11 fail. Native LLVM passes all 22. |
| LLVM assembly, verification and use-list order | The executable [unnamed M5 Record](record.rs) matches the M4 text byte-for-byte, assembles with use-list preservation, and passes `opt -passes=verify` and `verify-uselistorder`. |
| Fixture and folding comparisons | Pinned NVVM and LoopSimplify fixtures pass their native FileCheck runs. All 26 native EH runs pass every original check. Targeted `instsimplify` outputs match the math folding controls. |

The workspace shared download `llvmkit-post-m5-evidence.zip` contains the
workspace log, LLVM comparisons, compiler configuration and source hashes.
Its SHA-256 is `8e4a4865541a309a70b8316bf73ac0bec4ef663b67b725be04c78c8d41db06bd`.

The [paired M5 evidence](../ownership-implementation.md#m5-exit-evidence)
remains tied to the measured M5 source. The 640 core runtime pairs yield
upper confidence bounds below 1.05 in every workload, including the original
and warm MemorySSA comparisons. The paired median metadata-only compilation ratio is 1.1063
with upper confidence bound 1.1410. That cost remains open for M6. Keep the
flagged lifting-phase evidence and original workloads in subsequent matched
comparisons. This baseline repair made no new performance ruling.

## Paused M6 work and resume point

Use the [approved design](../semantic-instructions.md) and its [M6–M7 plan](../semantic-instructions.md#migration-and-acceptance).
Inspect the current branch and ensure the worktree is clean before applying
the snapshot. In the Rust Cloud workspace, `/workspace/.rust-dev/start.md`
describes the rust-analyzer setup for the existing checkout. Start by completing one classified
integer family, its semantic roles and its typed `ViewIn` identity contract
under the existing M5 publication authority. Prove the generic helper and
read-to-edit path before widening to additional opcode families. Remove
unclassified routes as callers migrate. Use the actual emitter/folder audit
before promising direct results. Naming remains opt-in, `emit_sequence!`
remains deferred, and the M7 state must contain owned evidence only.

The incomplete M6 snapshot is the Git stash object
`725bc451c2b492c3ba714921559b4df8932886d4` based on `7e47f124`. It is
separate from the pushed branch. It preserves 17 tracked paths and one
untracked compile-fail fixture, `bit_size_is_not_a_byte_extent.rs`.
The `instruction.rs`/`use.rs` change is part of the role-aware walker and
public observation migration. It still needs complete public projections,
caller wiring, typed opcode IDs and removal of unrestricted routes. The
remaining tracked paths are the bit/byte dimensional quantity draft and
its affected layout, folding, memory-location and test callers. It still
needs shared reexports, compiler fixture registration, provenance and
complete validation. No M6 acceptance claim follows from it.

The separate verified `llvmkit-m6-paused.zip` archive in workspace shared
downloads contains the exact stash as `m6-working-tree.bundle`, its tracked
patch, the untracked fixture, and a manifest. It also retains the uncompiled
binary flag projection patch, role-walker notes, and pending `lib.rs`,
typestate registration and provenance patches for dimensional quantities.
Those follow-up patches are outside the stash itself. Review and rebase
against the repaired baseline, especially the shared modifier tests and
`constant_folding.rs`. When authorized, apply the preserved stash by SHA
from a clean checkout after inspecting it. On a fresh checkout with the
archive, recover the object from the bundle without changing the branch.

```sh
git bundle verify ./m6-working-tree.bundle
git fetch ./m6-working-tree.bundle refs/stash:refs/llvmkit/paused-m6
git stash show --include-untracked refs/llvmkit/paused-m6
# Apply only when authorized to resume M6.
git stash apply refs/llvmkit/paused-m6
```

The archive SHA-256 is
`10efb284106b08e7c3a4cb3d261489592fc1ba571d9a762c846ebde20de1a1eb`.
