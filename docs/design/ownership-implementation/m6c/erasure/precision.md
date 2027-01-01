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
6. [No-narrowing loop and negative issuer trial](retention.md).
   The external caller retains i8 through production folding and two
   builder loans. Its wrapper can still be broken inside the issuer.
   [Brand tests](identity.md#brand-invariance-control) also check the
   comparison key.

## Recommendation

Keep public semantic values typed. Keep a general exact descriptor for
inspection and restrict each use to the appropriate role. A runtime
dimension neither forces all other dimensions to become dynamic nor
establishes equality with a second input. Preserve comparisons without
adding inverse lookups. A temporary read can supply direct rows for the
ordinary case and bind several rows when one operation needs the same
query. Consumer-specific logic stays outside the library.

The design for a caller can be simpler than today's experiment. In this
**illustrative** spelling the only unknown arithmetic premise is whether
the input is wide enough for the requested truncation. Both operands
are already local to this emitter.

```rust
let byte = block.trunc(input, i8_type)?;
let next = block.int_add(byte, 1i8);
block.ret(next);
```

Here a function returning i8, matching ownership, legal placement and
publication capability are assumed. No method names or unconditional
production return types are approved by this sketch.

## Suggested order once implementation is approved

1. Preserve the two independent wrong-answer cases and the same-space
   cast as regression inputs. Fix lookup admission and the cast builder
   and verifier agreement before broader migration. Invert the current
   characterizations on a fixed dependency.
2. Establish the smallest internal owner-bound read and typed result
   issuer. Run the same-privacy mutation controls before removing checks.
   Keep the independent verifier.
3. Complete a vertical path from dynamic input and known destination
   through normal folding, insertion, a persistent ID, re-entry and
   typed reuse. Prove the result without a broad temporary payload.
4. Generalize along the [opcode matrix](results.md), including partial
   vector shapes, type roles, signature arguments and non-data operations.
   Test both ordinary and scoped callers and preserve honest errors.
5. Close remaining universal routes using the [migration matrix](migration.md)
   and [expanded inventory](surface.md). Re-run external compiler, LSP,
   structural, LLVM and workspace gates before claiming compliance.

## Verification record

Rust 1.96.0, llvm-as / opt / lli 22.1.4. In this isolated lab the
15 examples and 53 external metadata rejection controls passed, including
the intentionally characterized bugs and one valid i37 conversion blocked
by the current API. Three additional explicit code generation controls
failed as expected. The checks also exercise earlier internal controls,
including counterexamples. rust-analyzer reported no native errors on
the normal example run. The upstream fixture replay and 21 interpreter
calls from the earlier register and byte trials passed. Format and
Clippy passed for the lab. Production CI was not run. Production source
remains unchanged.

Continue using the [lab commands](README.md#reproduce) and
[provenance](UPSTREAM.md). No production migration or M7 authorization.
