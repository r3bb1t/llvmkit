# D13 follow-up on folding and handwritten dispatch

Research from 51be4744. The [D13 working draft](../doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation)
now records the approved hybrid architecture. [Existing folder decision](../decisions.md#folder-contract)
· [17-hook audit](fold-coverage.md) · [Earlier fault injection](catalog/README.md)
· [Open production defects](issuer.md#two-open-production-defects).

## Recommendation for discussion

Keep ordinary emission unchanged. Give custom rules a typed request and
two ways to succeed. They may invoke a library rule that derives the
answer from the actual IR, or explicitly propose a replacement under
their own LLVM semantic contract. Both paths enforce the same structural
requirements. The latter is necessary for new downstream rules.

| Boundary | Enforce or establish |
|---|---|
| LLVMKit structure | Correct owner, liveness, availability, applicable operation, exact projection, request association where needed, publication authority and actual returned identity. |
| LLVMKit semantics | Correct public mapping, entry-specific dispatch, built-in recognizers, constant evaluation, side conditions and target-sensitive rules. |
| Custom rule author | Valid LLVM refinement for every answer selected independently, including constants, indirect definitions and the assumptions used to justify it. |

**D13 clarification approved for the draft.** Require the same structural
evidence for every replacement. Attach semantic responsibility to the
code that chooses it. A recognized rewrite derives its answer from
authoritative operands and checked premises. A custom substitution
explicitly assumes the remaining obligation to preserve LLVM semantics.
Test the requested route and the resulting computation independently.

The semantic distinction and selective private forwarding check were approved
after 358ef656. See the [updated D13 draft](../doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation).
Exact API spellings are open. The production implementation,
publication of doctrines and M7 remain paused. The [foreign DemandedBits
query and same-space addrspacecast](issuer.md#two-open-production-defects)
remain open.

| Research checkpoint | Evidence |
|---|---|
| 43b30bbf | Approved hybrid direction added to draft D13. |
| 173c7d68 | [Actual custom folder and upstream controls](#a-real-custom-folder-can-change-the-answer). |
| d12a23ed | [Four trust models and compiler rejections](#who-stands-behind-a-fold). |
| f4956a0f | [Two wrong calls can cancel](#why-a-semantic-regression-needs-a-dispatch-assertion). |
| 51560ed8 | [Private forwarding guard and editor checks](#catching-a-handwritten-method-that-picks-the-wrong-operation). |

All experiments use the existing research lab. The full production test
suite was outside this focused check. See [provenance](UPSTREAM.md).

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

## Catching a handwritten method that picks the wrong operation

[Validation macro](trust/bind.rs) · [Generated route control](trust/guard.rs)
· [Mutation and LSP driver](trust/dispatch.py). From erasure/trust run

```sh
python3 dispatch.py
python3 dispatch.py editor
python3 dispatch.py internal
python3 dispatch.py literal
```

The driver makes temporary copies of the [20-operation lab](catalog/README.md).
It compares plain methods with one private macro around a group of regular
forwarders. The signatures, documentation and bodies remain handwritten.
No consumer uses a macro. The operation list already pairs int_add with
Add. Project that pair into a private expected type. Check the actual
operation token from the body against that type and reuse the token in
the forwarding call. There is no runtime opcode comparison.

```rust
bind! {
    pub fn int_add<T: Integer>(&mut self, x: Operand<'g, T>, y: Operand<'g, T>) -> Operand<'g, T> {
        self.emit::<Add, T>(x, y, Default::default())
    }
}
```

With a plain Rust body, Add and Sub have identical legal operands, flags
and return type. Changing Add to Sub compiles. The method name imposes
no additional relation in this signature. In the bound group the same
change gives **E0308, expected Add, found Sub**. Rust points to the
macro's type check, a weaker diagnostic than a direct span on the body.
This test does not claim that a macro is necessary for every possible API.

| Temporary fault | Private binding | Inventory route test | Independent add/sub caller |
|---|---|---|---|
| int_add selects Sub | compile error | caught in plain version | unnecessary |
| Reversed operands | compiles | caught | opcode alone insufficient |
| Wrong opcode at recorded fold request | compiles | caught | result alone insufficient |
| Wrong opcode in stored row | compiles | caught | unnecessary |
| Exchange both public mappings and both bodies | compiles | passes | caught |

The test exercises each regular method with two distinguishable arguments,
a recording no-fold route and inspection of the inserted row. It checks
argument order at both points and invokes the independent structural
validator. The fold recorder models that handoff. The real production
controls above are separate. A test generated from the same inventory
guards wiring, never the truth of the inventory. Keep an independent
spelling-to-opcode expectation such as [routes.py](catalog/routes.py)
and independent LLVM behaviours such as common_sub_operand.

### Editor result and recommendation

With rust-analyzer 1.96.0 both variants offered all twenty methods, identical
int_add hover and documentation, two external references and zero errors
on the inspected caller and builder. Go to definition from the caller
opened the handwritten int_add signature. Inside it, Add resolved to its
inventory row and the existing macro invocation in both variants.

The first version wrote the literal token emit inside the expansion.
Go to definition **on the source call** then returned no destination.
The literal run reproduces this failure. Capturing the original identifier
and checking it separately with emitter_only restored navigation to the
real emitter. Zero diagnostics alone would have missed that regression.

**Recommended boundary.** Use the small private check where regular
forwarders fit exactly. Keep tests for all routes. Leave irregular methods
as ordinary Rust when the check would require imitating Rust's grammar.
For named, flag-bearing, dynamic or context-specific entry points, check
the request, arguments, flags and hook at each distinct route. Derive
simple aliases from the same operation. The experiment covers the twenty
regular signatures only. It does not show that the macro accommodates
every production method or establish full-crate compile costs. Keep the
fallback of plain methods plus tests if production tooling regresses.
