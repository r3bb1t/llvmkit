# Production findings and reproduction ledger

Use the [central register](architecture.md#production-defect-register)
for current IDs, acceptance and status. This file records observations
at the named research baselines. Recheck before closing a finding.

**Panic audit at 23ae5804.** Both failures were reproduced in ordinary
public calls on the unmodified crate in debug and release with overflow
checks. Run [the capacity controls](panic-freedom/capacity.md) and
reverse the failure expectations when fixed.

| Boundary | What goes wrong today | Required regression |
|---|---|---|
| PF-1, `create_replicated_mask` | Two maximum u32 factors panic in Vec capacity calculation before allocation. | Preserve valid masks, reject unrepresentable materialization or support a lazy description. |
| PF-2, `create_interleave_mask` | The same arguments panic before the documented lane rejection. | Check lane domain before materializing and handle the host byte limit separately. Preserve the last representable lane. |

**Publication gate after da1ce562.** The current SSA capacity check
can first refuse at sealing after a pending PHI has acquired too many
predecessor occurrences. [Reduced-bound reproduction and earlier admission](publication/README.md#a-deferred-failure-at-sealing).
This is an architectural gap under the stronger D17 objective. It is
separate from the production defects below. The reproduction uses a
modified bound. No claim of an observed full-size failure.

Research baseline `8d8d7715`. These characterizations must change when fixed.
The experimental wrappers do not close any production finding.

| Boundary | What goes wrong today | Required regression |
|---|---|---|
| OWN-1 [DemandedBits owner](erasure/identity.md#two-actual-wrong-answers) | A dead foreign i64 with the same brand and slot yields a local 32-bit answer and incorrect deadness. | Reject before lookup including sparse misses. Test both queries with colliding live slots. |
| CAST-1 [Address-space cast](erasure/casts.md#production-contradiction-to-fix-first) | AS3 → AS3 passes construction and native verification. LLVM rejects it. | Reject before emission and in the independent verifier. Preserve AS3 → AS5. |
| SSA-1 [Stale SSA authority](growth/README.md#a-stale-state-can-still-publish-an-edge) | A cloned state can add an edge after simplification. The resulting constant return verifies but computes 42 instead of 43. | Enforce closure through every edge producer before any mutation. Preserve independent path snapshots. Include [switch and separate binding maps](growth/lineage/README.md#where-the-seal-must-live). |
| EDGE-1 [Typed br_call](growth/lineage/paths/examples/manual.rs) | A value from a sibling is accepted as an incoming argument. The **native verifier catches** UseBeforeDef. LLVM rejects it too. | Check availability at the actual source before publishing any branch, PHI input or reverse use. Preserve valid same-source and dominating arguments. |

**SSA-2. Additional SSA authority control after 9247ef3b.**
[Two independent initial attachments](mixed/README.md#two-first-writers-and-heterogeneous-arguments)
can both be created before the first block. One state's finish can
succeed while the other's block is incomplete. The native verifier
catches MissingTerminator. Include this boundary when fixing stale SSA
authority. Reject duplicate claims even before any block exists. Do
not use local success as proof of function completion.

Use the [original owner and cast reproductions](erasure/issuer.md#two-open-production-defects),
`cd growth && python3 replay.py` and from M6C
`python3 growth/lineage/paths/original.py`. The latter was rerun for this
review and produced 5, 9 and 12 on both valid runs before the negative
control. A same-signature wrong user-selected call or an invalid semantic
claim by a custom folder is a separate responsibility. See the
[folding boundary](architecture.md#custom-folders).
