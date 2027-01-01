# Retain a fact without retaining a writer

[Complete caller](examples/relation.rs) · [Compiler refusals](controls/relation.rs)
· [Equality evidence](../src/math/width.rs) · [Owner check](../src/definitions.rs)

The scalar ID example could be misread to imply that all relationships
die with the point. This additional control keeps the same two
unchanged SSA results and their established width equality across
**different kinds of root**.

```text
module scope        x and y are available in the same body
                              │
                        compare once
                              ▼
application         WidthPair for these exact two SSA identities
                    owner + body + both identities + width 137
                              │
                    move the module, reopen the body
                              ▼
temporary visit     check owner and body, borrow current point
                    issue fresh local ExactWidth values
                              │
                    release writer, retain the same pair
                              ▼
consuming visit     check owner and body, borrow fresh point
                    use the relation again, return
```

The experiment makes the relation itself an identity-bearing value.
`retain_pair` is a checked admission for an inseparable pair. The
normal `match_width` path and retention use the same width check.
Reopening the saved pair goes through the same exclusive binding
operation as a fresh match. Its inputs already have a single recorded
width. No comparison of their widths occurs on re-entry. The sealed
fields prevent replacing either operand under the existing proof.
This is a research vehicle for immutable evidence. It is not a proposal
to add one public builder method for every possible relation.

The model only admits local zero extensions in one append-only body,
so knowing that exact body is still open suffices for re-entry.
`admit_pair` shares the local origin check with scalar IDs. A second
owner fails even at the same ordinal. A later function in the original
owner also fails. For more general graphs availability must come
from the actual destination. No stronger availability rule is inferred.

The caller deliberately tries i137 and i138 first. That mismatch
fails. It stores the i137 pair, moves the module, reacquires the pair
for a multiply loop, then reacquires it for an add and a consuming
return. The independently verified output includes both uses. The
compiler rejects exposing the live bound integer, changing its nominal
owner, editing the stored identities, overlapping two bindings and
combining their exact operands. The issuer still requires a unique
mutable borrow of the original block. The identity-bearing pair cannot
issue an instruction.

Run `python3 check.py 1.96.0` and `python3 check.py stable`, optionally
with `--no-macro`. In `python3 editor_probe.py` rust-analyzer displays
the stored pair as `WidthPair`, the reissued local as
`Value<During<'_>, ExactWidth<'_>>` and the saved truncated result
as `Id<i64>`. None of the stored types borrows the previous emitter.
