# D13 recommendation for discussion

[Research index and reproduction](rules.md) · [Earlier issuer decision](issuer-recommendation.md)
· [Two open production defects](issuer.md#two-open-production-defects)

The hybrid architecture, handwritten public methods, shared operation
families, selective internal generativity and independent verification
are approved for the [D13 draft](../doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation).
See the [remaining folding and dispatch research](trust.md).
The published doctrines, production source and public interface are unchanged.

## Ordinary construction stays ordinary

```rust
let a = entry.int_add(x, y);
let b = entry.int_mul(a, 2i64);
let c = entry.with(|writer| writer.int_add(a, b));
entry.ret(c)
```

This illustrates the [approved experience](../emission/reference.md).
The [compiled scalar client](catalog/examples/client.rs) and
[existing full consumer](../emission/lab/examples/arithmetic.rs) exercise
different subsets. The operation definition is a private implementation
detail. Ordinary and scoped writers share the same admission and issuance
path. Consumers supply no instruction brands, fold witnesses or tickets.

## Three decisions

**1. Preserve each relationship for as long as its premises hold.**
Independent inputs with identical Rust markers may have different LLVM
types. Resolve identity in the right owner. Check the missing exact fact
against the authoritative type, including nominal identity. Keep the
admitted facts together. Use invariant internal scopes only where
independent groups can be confused. A result preserves or projects the
evidence its operation actually justifies.

* Addition preserves the whole admitted shape. Vector comparison preserves
  fixed/scalable form and count and establishes i1. A mask obtained from
  four i37 lanes works with four i11 lanes. The data operands cannot mix.
* A cast projects the admitted destination and retains compatible dimensions.
  A load uses the admitted access type. A pointer's address space alone
  says nothing about the load type. GEP needs a source schema and path.
  A projection follows the selected field, including its nominal identity.
* Save an opaque group if pairwise evidence must survive a writer. Independent
  IDs retain their exact object and type but cannot prove arbitrary equalities.
  Reacquire owner, liveness and placement evidence when their premises change.
  Equal types opened independently can be joined after establishing the
  missing relation. A fresh lifetime is not a canonical LLVM type key.

The [real scalar experiment](rules.md#exact-relationships-inside-the-implementation)
and [vector proof trial](catalog/relationships.md) expose both advantages
and limits. Production still checks dynamic operations. The trial does
not authorize deleting those checks.

**2. Make folding relative to the requested result, open to any legitimate
source.** The [release audit](fold-coverage.md) covers 15 value-folding
hooks and two pointer creation hooks. Restricting answers to left, right,
or scalar bits loses legitimate LLVM behaviour. Behind trunc(zext(x)),
the correct answer x is neither the direct operand nor necessarily constant.

```text
admitted operation at this site
    ├─ decline  → insert that operation → actual instruction + result if any
    ├─ existing → admit only missing facts → actual existing definition
    └─ constant → typed interning → actual constant identity
```

An existing answer may be arbitrarily far from the direct operands. Give
the policy the typed inspection, constant construction and target facts
its upstream counterpart uses. Accept an already eligible value directly.
Check an independently discovered candidate for exact type and availability.
Keep invalid proposals distinct from explicit decline. A pointer creation
hook may also require a fresh cast instruction. Give the writer a constrained
recipe for this special case. Only publication creates an insertion outcome.
An earlier instruction reused as a result is still an earlier instruction.

This covers the documented answer space and the four audited release
implementations at the interface level. It does not port their calculations,
prove semantic refinement or promise support for arbitrary side effects in
third-party callbacks. A fresh reply scope prevents swapping answers between
requests. It cannot tell which of two same-typed answers is correct.

**3. One authoritative operation definition should drive construction.
Verification needs independent evidence.** Use a small closed inventory
of opcode-to-family associations. Each family owns its local rules as
ordinary Rust. A particular admitted operation owns its actual operands,
options, paths and destination evidence. The inventory can name a specialized
implementation instead of encoding a second programming language.

```text
explicit public method → one typed request
                             │
                    family + actual inputs
                      ├─ result projection
                      ├─ legal properties
                      └─ entry-specific folder
                               │ decline
                     actual stored payload
                      ├─ typed observations
                      └─ one structural registration walk

independent verifier ← stored facts, edges and reverse entries
request tests        ← original call, selected operation and result
```

### Who owns each fact?

| Concern | Define once | Independent protection |
|---|---|---|
| Construction | Public method selects one sealed operation. Derive its opcode and payload together. | Compile explicit signatures. Assert method-to-opcode mapping independently. |
| Eligibility | Family bounds plus exact admission for missing facts. | Negative callers and malformed-row checks. |
| Classification | Exhaustive dispatch from the actual stored discriminant to typed payload and role views. | Observe emitted rows and compare with the request. Never infer insertion from result kind. |
| Result | Associated projection plus exact runtime derivation from admitted inputs. Explicit no-result case. | Recompute required shape from actual stored operands where a bad projection could survive. |
| Properties | Family-specific option types and local legality rules. | Check stored property bits, combinations and interactions against independent fixtures. |
| Folding | Family supplies direct route. Constructor mode, flags and context choose the actual hook. | Replay upstream calls and result semantics. An opcode alone cannot choose every route. |
| Registration | One typed walk per physical layout drives the sole publishing primitive. | Independently compare user, definition, role, physical ordinal and multiplicity. |
| Verification | Share opcode inventory and coverage obligations. Require exhaustive handling of every supported case. | Derive critical expectations independently from stored facts and graph context. Never accept a stored proof of successful construction as validation. |

The [substitution trial](catalog/README.md) demonstrates the boundary.
A checker that repeats a faulty visitor accepted a missing use. An independent
check found it. Neither caught an add routed to sub. The [vector example](catalog/relationships.md)
even gives two verified programs reducing to 1 and 2 on identical inputs.
Each layer answers a different question. Share representations, tested
primitives and dispatch where useful. Where a shared mistake could make both
sides accept a contradiction, require an independent check or a separate
reference oracle. Never create a second registrar or a duplicate full
instruction database.

### Why this layout

* **Upstream LLVM.** [Instruction.def](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/Instruction.def)
  supplies numbers, categories and classes to Instruction.h and InstVisitor.h.
  Operator.h defines property families. Instructions.h and Instructions.cpp
  supply operand layouts and construction. IRBuilder.h and IRBuilder.cpp
  choose fold routes. Verifier.cpp checks stored semantics separately,
  including distinct address spaces in visitAddrSpaceCastInst. Numeric
  inventory alone cannot derive those rules.
* **MLIR comparison.** [LLVMOps.td](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/mlir/include/mlir/Dialect/LLVMIR/LLVMOps.td)
  uses SameOperandsAndResultType and flag families for regular arithmetic,
  TypesMatchWith for comparison results, and custom verification for GEP
  and load. This is useful evidence for the split. The LLVM dialect is
  not a substitute specification for LLVM IR.
* **Rust evidence.** [Four layouts](catalog/layouts.md) gave equivalent
  consumer completions and hovers. Explicit wrappers added a signature
  cross-check and a stable definition location. A separate build script
  added noticeable cost in this lab. Use small private macro expansions
  where they remove mechanical repetition. Keep complex families handwritten.
  The current vendored TableGen intrinsic pipeline serves a different task.
  No new build compiler, external source dependency or public macro is needed.
* **Evolution.** Release 22.1.4 has 68 inventory entries including two
  reserved user entries. The [pinned main snapshot](../emission/reference.md#tracking-main)
  has 71, splitting Br and adding BitInsert and BitExtract. Review supported,
  reserved and deferred entries explicitly per revision. Fail coverage on
  unreviewed changes, including folder signatures. Avoid wildcard defaults.

### Keep upstream file boundaries

Keep the Instruction.def counterpart and opcode projections with the
instruction inventory in instr_types.rs or a small adjacent definition
file. Keep property families in operator.rs, specialized construction
and shape rules in instructions.rs, and payloads, classification and
[structural walks](catalog/structure.md) in instruction.rs. Public methods
and mode-specific routing stay in ir_builder.rs and its folder modules.
Keep independent rules in verifier.rs. This is one authority **per fact**.
No second parallel representation is needed. The lab's abbreviated file
layout is experimental.

The trusted surface is the owner-relative lookup, exact evidence
introduction and projection, the narrow transition from a chosen replacement
or inserted row to its typed identity, and the existing structural publisher.
A private constructor can lie about any of these. Keep same-privacy fault
tests through the last conversion and the existing interruption controls.

## Suggested D13 text for review

> Derive each instruction, its admissible operands and properties, its
> result and its structural uses from the same admitted operation. Preserve
> each established relationship through folding, publication and resolution.
> Validate missing facts before admitting an independent replacement. Bind
> the returned identity to the actual replacement or publication. Test both
> the introduction of evidence and the final conversion from inside the
> implementation. Check stored validity independently wherever a shared
> defect could defeat verification. Test the requested computation separately
> when multiple valid outcomes have the same type.

## After approval

1. Preserve independent regressions for the [foreign DemandedBits query
   and same-space addrspacecast](issuer.md#two-open-production-defects).
   Both defects remain open. The cast is a mandatory negative control
   for construction and the verifier.
2. Carry one real integer family and a width-changing cast through the
   existing shared writer. Keep public signatures explicit. Exercise
   named insertion, direct reuse, a non-operand inverse and decline.
3. Require exact admission, typed reuse, occurrence multiplicity, persistent
   resolution and interrupted publication to pass the existing controls.
   Compare ordinary and scoped consumers and repeat LSP and edit measurements
   in the actual crate before broadening generation.
4. Extend family by family with independent coverage and upstream fixtures.
   Start with comparison and select, then paths, memory and irregular
   layouts. Keep the independent verifier. D17 and M7 remain unchanged.
