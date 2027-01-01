# D13 follow-up on folding and handwritten dispatch

Research from 51be4744. The [D13 working draft](../doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation)
now records the approved hybrid architecture. [Existing folder decision](../decisions.md#folder-contract)
· [17-hook audit](fold-coverage.md) · [Earlier fault injection](catalog/README.md)
· [Open production defects](issuer.md#two-open-production-defects).

## Scope

1. Compare built-ins, validated rules and open custom substitutions. Exercise a
   legitimate non-operand result and an equally admissible wrong answer.
2. Protect handwritten opcode selection while retaining definition navigation
   and independent semantic controls. Preserve ordinary instruction syntax.

Only the research examples may change. The two production defects remain
open. Publication of doctrines, production implementation and M7 remain paused.

## A real custom folder can change the answer

[Rust mutation and LLVM replay](trust/replay.py) · [LSP driver](trust/production_lsp.py).
From erasure/ use the [existing setup](rules.md#reproduce-this-series).

```sh
python3 trust/production_lsp.py
python3 trust/replay.py "$LLVM_SOURCE"
```

The driver compiles two downstream versions of the [real folder](examples/replacements.rs).
Both ask LLVMKit to truncate the **same** i32 extension of the first i1
argument. The second version associates that extension with an unrelated
i1 parameter. The returned value is live, available and exactly typed in
both versions. Both modules pass LLVMKit verification, llvm-as and opt
verification. Optimizing concrete callers gives these results.

| x | other bit | trunc(zext(x)) | correct folder | mistaken folder |
|---|---|---|---|---|
| 0 | 0 | 0 | 0 | 0 |
| 0 | 1 | 0 | 0 | 1 |
| 1 | 0 | 1 | 1 | 0 |
| 1 | 1 | 1 | 1 | 1 |

This is a user rule violating its contract, not evidence of an invalid IR
graph. The emitted graph contains no record of the discarded request.
Even a perfect structural verifier cannot reconstruct what was requested.
A rule that validates the inverse must inspect the real extension link.
Trusting a caller-provided pair would reproduce this bug.

rust-analyzer resolved the dynamic hook to ir_builder/folder.rs, found 19
IrBuilderFolder implementations including tests, 29 checked_folded_value
references and nine accept_folded_cast_int references. The typed cast hook
can delegate to the dynamic hook. The acceptance path checks the module,
type and availability. As recorded [earlier](fold-coverage.md), position.rs
still tolerates Unknown availability on some ordinary paths. This example
uses dominating parameters. The proposed structural guarantee requires
positive evidence at the actual use site. Reference counts are navigation
aids subject to the existing workspace warnings.

A second control replays four original 22.1.4 InstSimplify expectations.
For x plus negative zero, ordinary fadd and a constrained nearest/ignore
case simplify to x. The maytrap and strict cases retain the constrained call.
This illustrates why an author must respect observable effects. These
are opt regressions, not permission to offer a generic replacement hook
for constrained operations.
