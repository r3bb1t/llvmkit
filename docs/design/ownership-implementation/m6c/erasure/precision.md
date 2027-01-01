# Precision follow-up

Baseline f7c163d7, branch feature-71/m6-in-progress. Research only.
[Approved direction](doctrine.md) and [current migration gaps](migration.md).
A permits an optional cross-family key with equality and hashing only.
Normal register files, frontend locals and typed worklists can keep typed
IDs directly. The [Mergen experiment](mergen.md) motivates keeping domain
rules with consumers.

## Checkpoints

1. Updated published D3, D4, D6 and the internal reach of D7. Strengthened
   the separate D12–D16 drafts, superseded the classified-erasure exception
   and preserved the historical examples. D5, D8, D11 and D17 still apply.
2. [Identity and internal admission](identity.md). Two observed wrong
   answers in production. Verified clone, erasure, reissue, generation
   stress, admitted rows and six compiler controls. Run
   `python3 precision_lsp.py` for production symbol queries.
3. [Shape dimensions and role eligibility](shapes.md). Two callers, ten
   compiler rejections and a pinned LLVM fixture replay. Run
   `python3 upstream_checks.py /path/to/llvm-project/llvm`.
4. [Conversions](casts.md). A same-space cast reaches a verified
   production module but fails in upstream LLVM. Reproduce in check.py.
   Type-checking and code-generation controls are distinct.
5. [Instruction result rules](results.md). Audited all 68 release opcode
   names and the pinned 71-name main snapshot. Run result_audit.py
   against rustdoc and Instruction.def as described there. This is
   contract coverage, not proof of implementation.
6. Remaining research check. Follow a known result through subsequent
   operations without narrowing in a caller.

Continue using the [lab commands](README.md#reproduce) and
[provenance](UPSTREAM.md). No production migration or M7 authorization.
