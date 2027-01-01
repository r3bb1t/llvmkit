# Fault injection in a closed operation catalog

Research crate only. Run from here with Rust 1.96.0 and the LLVM 22.1.4
source tree (the llvm directory inside the monorepo).

```sh
cargo +1.96.0 run --locked --example client
python3 drift.py "$LLVM_SOURCE"
```

[Instruction inventory](src/instruction.rs) → [seven families](src/operator.rs)
→ [builder](src/ir_builder.rs) → [two checking strategies](src/verifier.rs).
The external [client](examples/client.rs) exercises the API. The separate
[probe](examples/probe.rs) knows the original requests. [Driver](drift.py)
mutates a temporary copy, checks all 18 release binary opcodes in order plus
the two comparisons and asserts the following results.

| One change at a time | Shared rule check | Independent rule check | Request probe |
|---|---|---|---|
| Control | pass | pass | pass |
| Store operand type as comparison result | fail | fail | fail |
| Omit second use in shared visitor | pass | fail | fail |
| Emit x twice in place of x and y | pass | pass | fail |
| Route int_add to Sub | pass | pass | fail |
| Pick plain fold hook for wrapping arithmetic | pass | pass | fail |
| Classify wrapping flags as exact | pass | fail | fail |
| Register the wrong user index | fail | fail | pass |

Rust rejects five more source changes before the probe runs. Changing
comparison output to Same and changing Add to the exact flag family
conflict with the explicit wrappers (E0308). Changing Sub to Floating
conflicts with the Integer bound (E0277). Removing Xor breaks the exhaustive
match (E0408 among the errors). Adding an unreviewed opcode fails coverage
(E0004). These are signatures and coverage checks, never proof of intent.

Both validators resolve stored arguments, check definition order and use the
same basic flag comparison. One reads the construction contract and walks
the registration visitor again. The other matches the opcode independently
and checks both physical slots, including ordinals, against the reverse
index. The probe samples the expected operation, dispatch, property,
comparison and multiplicity. It does not check user indices. A structurally
valid substitution may still compute the wrong program.

Limits matter. The lab models scalars i1/i32/i64/f32/f64, one bit per flag
class, two fixed predicates, the ordinary unconstrained direct builder
routes and a recording no-fold policy. A row is a model of the instruction,
not executable LLVM IR. No parser, generation reuse, fault-atomic append
or production panic-freedom claim. The real LLVMKit [exact](../rules.md)
and [replacement](../fold-coverage.md) trials cover different boundaries.
The ordered use vector is a lab convenience. Compare occurrences by
definition, user and physical ordinal with multiplicity in a real index,
without imposing a new order on LLVM use lists.
