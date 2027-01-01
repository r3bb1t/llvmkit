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

## Who stands behind a fold?

[Library model](trust/folder.rs) · [External policies](trust/client.rs) ·
[Compiler and corruption controls](trust/folder.py). From erasure/trust
run `python3 folder.py` with Rust 1.96.0. These are comparison variants
for one read-only scalar truncation. Their names are experimental.

| Choice | Who picks the replacement? | Who justifies the rewrite? | Limitation |
|---|---|---|---|
| Sealed built-ins and NoFolder | LLVMKit or explicit decline | LLVMKit | Closing the whole extension point would exclude downstream rules. |
| Operation-relative recipe | Request inspects the actual producer and derives its input | LLVMKit | A closed recipe set covers only its implemented laws. |
| Checked substitution | Policy proposes an admitted bit. The inverse checker compares it with the actual extension input. | LLVMKit for that specific law | Rejects any other proposal, even one justified by another argument. |
| Open custom folder | Downstream code chooses an exact available result or requests a typed constant | The custom rule author | Structural approval alone permits wrong programs. |

A role such as “left operand” identifies a value. It is not a law allowing
its reuse. An unrestricted constant of the correct type has exactly the same
risk. Prefer a request method that *computes* a valid simplification. For
the inverse, a recognized answer can come from an earlier definition outside
the operands. The callback never provides the alleged extension link.
A nonmatch means this law does not apply. Explicitly proposing the wrong
definition to its checker returns DifferentDefinition. An independent
proposal that fails admission must never be silently accepted or converted
to ordinary decline.

### What the compiler and tests separate

* The downstream crate cannot implement the sealed built-in contract, cast
  an open substitution into a recognized answer, forge a recognized answer,
  or exchange an operand, recognized reply or open reply between two
  simultaneous requests. All six changes fail to compile.
* The open rule can choose either current i1. The checked rule rejects
  the unrelated one. The library recipe follows the true earlier input.
  A non-extension declines. The example uses two already available
  parameters. It does not implement a general site analysis or interner.
* Corrupting the private recognizer to choose Y compiles. The shared
  checker also accepts Y. A separate caller expecting X detects the defect.
  Sealing controls the set of implementers. Independent tests still need
  to cover each law, especially the conditions under which it must decline.

### Recommended public boundary for discussion

Keep the existing constant folder and NoFolder defaults and the explicit
custom-folder entry. Keep built-in implementations under library control.
Let policy code selectively invoke built-in rules through the actual typed
request. Provide a clearly documented explicit substitution path on that
request for custom semantics. Use one extension trait if practical. The
separate traits above isolate the levels of trust for comparison. Add a
separate restricted policy surface only if clients need to delegate rule
selection while withholding the power to propose results. A callback that
can call arbitrary substitute is always in the open category.

```text
already admitted operand ───────────────────┐
discovered value → admit missing facts ─────┤
constant recipe → exact role and schema ────┘
                  ↓
       eligible for this result
                  ↓
  built-in law or explicit custom responsibility
                  ↓
      reuse / intern through the writer
```

Limit the callback to its request, typed inspection and applicable constant
construction. Neither policy can publish an arbitrary instruction, alter
an operand, invent identity or assume unresolved availability. The writer
owns actual insertion, naming and structural registration. No authority
extends from a pure fold to suppress an effectful operation. Keep pointer
creation distinct as in the [hook audit](fold-coverage.md). Preserve any
eligible previous definition, constants including expressions, and decline.
A restrictive recipe-only API cannot fully replace the open extension.

Check independent candidates before constructing an answer. Keep any
candidate lookup failure local to that explicit admission. An unresolved
lookup cannot yield an answer token. Provide direct reuse when the needed
facts already hold. Keep ordinary builder calls free of folder-specific
errors. Keep an explicit decline distinct from failed admission. No universal
value, per-instruction protocol for ordinary users or Rust unsafe contract
is needed.

**Semantic obligation.** Replacing the exact requested operation at this
site must be a valid LLVM refinement under the active facts. Preserve
defined behaviour and observable effects. Do not introduce new undefined
behaviour, poison or a disallowed result. Respect undef and freeze choices,
overflow and exactness flags, FP mode and exceptions, pointer semantics,
target layout and the lifetime of assumptions. A result valid only on
one path needs the corresponding site evidence. If a custom rule cannot
justify a rewrite, it must decline. Library rules own these same obligations.
This is a compiler correctness contract. It does not permit the Rust
implementation to rely on custom mathematics for memory safety or IR
structural validity. A checker for one rewrite can establish its precise
premises. Equality of types, sampling concrete inputs and module verification
cannot certify arbitrary callback logic.

## Why a semantic regression needs a dispatch assertion

[Actual consumer](trust/arithmetic.rs) · [Replay](trust/replay.py).
The same command as the first experiment now includes LLVM's
common_sub_operand and IRBuilderTest.NoFolderNames. The first computes
(x − y) + y. After InstSimplify the reference returns x. The second keeps
the requested name on an unfolded literal add. Both pass through the
current Rust library. Temporary copies change only the consumer calls
to simulate misrouting. No production method is edited.

| Requested sequence delivered | Stored opcodes as expected | InstSimplify returns x |
|---|---|---|
| sub then add | yes | yes |
| sub then sub | no | no |
| add then add | no | no |
| add then sub | no | yes |

All four verify. Swapping both operations gives (x + y) − y, which also
returns x with these wrapping operations. Checking only the final answer
misses a real routing error. Preserve original expected instructions
and operand positions independently of the optimizer and the operation
inventory. Separately test the outcome on folded inputs.
