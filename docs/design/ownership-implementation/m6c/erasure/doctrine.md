# Accepted architectural direction

The [published rules](../../../../../README.md#type-safety-doctrine)
now incorporate the D3, D4, D6 and D7 requirements. D12–D17 remain
[working drafts](../doctrine-drafts.md). Option A permits an optional
owner-aware equality and hash key. No ordering promise is required.
The [classified-operand rule](../../../classified-instruction-operands.md)
now excludes the old post-classification escape. Exact spellings and
production migration remain open.

## Rationale for the published changes

**D3 — Bound what can be forgotten.** Public IR APIs shall provide no
freely transportable handle for an arbitrary LLVM value, including a
persistent handle that can be resolved back to such a value. Apply this
to inputs, outputs, trait methods, conversions and reachable compositions.
Explicit opt-in permits omission of a static shape spelling within a
semantic family, or omission of a schema for an explicitly chosen role.
Keep the exact runtime identity, owner, category and applicable relations
available. A role may intentionally project a smaller fact, such as
equality or whether an operand has a defining instruction. Such a
projection shall have no general inverse.

**D4 — Preserve operand and result relations.** An operation's contract
shall carry the strongest established operand, result and role relations
through construction, folding, observation and reuse. A constraint on
multiple values requires evidence about those values together. A common
dynamic marker proves membership only. Return the typed semantic result
when there is one. Expose insertion separately, and give an effect-only
instruction no invented SSA result.

**D6 — Keep aggregate and signature structure.** Represent element,
lane, scalable shape, field, path and signature relationships where
applicable. A heterogeneous sequence shall preserve its order, arity,
role, exact element types and established per-position correspondences.
Use typed positions when known. When discovered, bind the runtime schema
to its corresponding arguments. Preserve nominal identity independently
of physical layout. Never infer a frontend schema from an opaque pointer.

## Working drafts to refine

**D12 — State the lifetime of each fact.** Persist immutable evidence with
the exact identities it describes. Carry bound pairs or collections
intact when storing them together matters. Replacement, a different
owner, a changed premise or an independent input requires new evidence
only for what is missing. A projected key cannot be used to retype an
object. Facts about the original cannot silently follow a replacement.

**D13 — Audit both directions of every information loss.** Keep semantic
operations on typed data. A representation may project to a local slot
for a specified structural operation within an admitted owner. Keep the
link to the authoritative classified record. Restrict introduction of
proofs to typed construction or admission of the missing premises.
A bare slot plus a caller-chosen marker cannot introduce a proof.
Check the representation owner itself for splicing, role inversion,
unrestricted projection and stale reuse. Name the remaining trusted
primitive and independently test its semantics. Privacy, a seal, a
debug assertion or a later verifier cannot discharge that obligation.

**D14 — Localize the abstraction.** Ask for the minimal capability that
answers the operation, such as integer binary operands, an instruction
definition, a direct global reference, or a typed source slot. Keep
construction identity, terminator continuation and unrelated brands
out of a helper unless they express a real relationship. Share one
implementation across ordinary and scoped emission.

**D15 — Make projections visible and testable.** Name the role and the
retained fact. Show what a caller can do next in the method set and
inferred type. Exercise downstream calls through inferred locals, traits,
associated types, re-exports and hidden methods as well as explicitly
named imports. Pair compiler refusals with working neighbours. Treat
LSP diagnostics as feedback, with rustc as the compiler evidence.

**D16 — Separate comparison from resolution.** An optional owner-tagged
identity projection may support equality and hashing. It cannot be resolved, narrowed, treated as an operand, used
to issue a graph operation, or exchanged for another authority. A typed
ID can reobserve only its specified family in the proper owner. Typed
IDs preserve established static and immutable runtime facts, including
the exact original object. Availability, current placement, verification
and mutation rights require their own premises.

## Replace the explicit post-classification exception

Replacement for the last permission in “Constraint and evidence”:

> After classification, expose a named operand, a bound relationship or
> a projection of a particular occurrence. Generic traversal preserves
> roles, order, multiplicity, and PHI predecessor and incoming ordinal.
> It may expose equality, a typed user, an applicable definition or
> direct global-reference information. No route exposes an arbitrary
> operand as a reusable universal value or resolvable universal ID.
> A historical occurrence grants no edit or positional lookup authority.

## Constraints that stay in force

* **D5.** Keep one exhaustive structural registration and traversal
  mechanism per primitive. Consumers never maintain a second opcode table.
* **D7.** Keep invariant brands and owner tags, including reissued and
  shared brands. Admission precedes local-slot lookup. Attribute a
  function-local fact to its function too.
* **D8.** Inspection and verified guarantees remain distinct. An
  unverified source can supply a role or individual descriptor while
  failing the relation required for a trusted operation. Never mint
  the relation merely because the opcode normally requires it.
* **D17.** Reject known contradictions at their boundary. Preserve
  legitimate incomplete work as incomplete. Do not hide fallibility,
  insert repairs, assume an unreachable branch, or use verifier success
  to justify missing builder invariants. Verification removal remains
  evidence-dependent. No change to the earlier publication decision.

The scope is the LLVMKit API and its trusted implementation. Safe Rust
cannot prevent an application from defining a sum, printing a value,
forgetting evidence or keeping its own lookup table. A caller cannot
use such choices to mint an LLVMKit guarantee.
