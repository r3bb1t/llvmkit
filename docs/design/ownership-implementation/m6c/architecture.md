# LLVMKit doctrine and architecture proposal

**Decision reference for M6C.** This is a proposed consolidation for review.
[Published D1–D11](../../../../README.md#type-safety-doctrine) govern production.
The [drafts](doctrine-drafts.md), decision records and experiments preserve the
reasoning behind this document. The review starts at `358ef656` and incorporates
the D13 approval recorded at `eeb43625`. Production changes and M7 remain paused.

**The design in one example.** A caller asks for an integer sum. The builder
returns the exact integer result. A constant, an earlier definition or a new
instruction can supply it. Only insertion creates a new instruction identity.
The caller can keep the result ID, end the loan, move the module and use a
different helper later. The new helper needs evidence that the definition
is usable **here**. It should never need to rediscover its known width.

```text
application owns state and typed IDs        module owns one graph
             │                                        │
             └──── admit missing relationships ────────┘
                                ↓
                  block writer at this point
                                ↓
                     admitted operation
                     ↙                ↘
          reuse / intern             insert + register
                     ↘                ↙
                   actual typed result, if any
```

## How to read the decisions

| Label | Meaning |
|---|---|
| Published | Binding rule in the repository. Some production APIs still violate it. |
| Approved | Accepted direction for the design or working draft. No production authorization follows. |
| Proposed | Wording, policy, spelling or reconciliation still open for review. |
| Evidence | A cited experiment, source inspection or counterexample, limited to its stated inputs and revision. |
| Unproven | No end-to-end guarantee. Keep the existing protection or real failure boundary. |

The approved core is exclusive graph ownership, ordinary and scoped access
to one emitter, persistent typed identities, short observations, consuming
terminators, exact dynamic admission, composable field paths, the hybrid
operation architecture, explicit folding responsibility and the stronger
D17 objective. Specific Rust spellings, the independent-root interface,
a general persistent SSA algorithm and removal of verification are outside
that approval.

## Proposed doctrine

The numbers remain stable. The sections below consolidate the rules in
one place. A proposed change to a published rule is marked explicitly.

### D1. Encode operational state

**Published.** Distinguish states with different legal operations in the
types that carry authority. **Proposed clarification.** Use typestate for
the facts a handle actually controls. A dynamic graph can own a mixture
of open and terminated blocks. Its owner must establish the current state
before issuing a more precise handle. Closing the outgoing instruction
stream and sealing incoming edges are independent transitions.

### D2. Consume irreversible authority

**Published, with an approved construction application.** An irreversible
transition consumes a unique, non-copyable authority. Successful return,
branch or switch termination ends ordinary emission through that writer.
An ID may remain copyable. Dropping, forgetting or unwinding a writer
cannot supply missing IR. Rust enforces at most one consumption through
a moved handle. It cannot force eventual consumption. D17 owns completion.

### D3. Preserve semantic families

**Published.** Expose no reusable arbitrary LLVM value or universally
resolvable ID, including through conversions, inferred locals, associated
types, blanket implementations, callbacks, errors or re-exports. Allow
explicit projection to a narrower role or omission of a static spelling
within a family. Preserve the actual identity and applicable relationships.
An optional owner-aware equality and hash key has no inverse, narrowing,
ordering requirement, operand role or edit authority. A general type
descriptor may be inspected. Each use of it needs its own eligibility.

### D4. Establish relationships at the operation

**Published.** Reject known incompatibilities at compile time wherever
Rust can express them. Admit unknown premises as soon as the necessary
inputs are present. Two operands with the same dynamic marker still need
their actual relationship. Derive the strongest result from the operation
and the admitted operands, destination, schema or signature. Never ask
for a narrowing conversion to recover a fact just established. Distinguish
replacement, insertion and an instruction with no data result. Preserve
these facts across either builder style.

### D5. Register operands structurally

**Published.** One exhaustive registrar per primitive owns use-list changes.
Derive occurrences, role projections and reverse updates from the actual
payload. Preserve definition, user, physical ordinal, semantic role, edge
context and multiplicity. Distinguish an operand occurrence from its
resolved definition. A checker may independently reconstruct expected
relationships. It has no second write path.

### D6. Preserve independent dimensions

**Published.** Carry known element, count, fixed or scalable form, width,
address space, nominal identity, field path and calling relationships
independently. Preserve heterogeneous order, arity and correspondence.
One unknown dimension cannot erase another. Equal bodies need not share
a nominal type. An opaque pointer supplies neither a pointee nor proof
that a particular access is valid.

### D7. Admit the actual owner before lookup

**Published.** Preserve static separation between distinct brands and
check the actual instance when types can coincide. Include metadata,
constants, local caches and function-specific queries. Check the live
incarnation and applicable function before indexing or interpreting a
miss. Moving preserves identity. Cloning an object creates a fresh one.
Erasure, brand reissue and slot reuse must never redirect an old handle.

**Proposed amendment.** Separate this invariant from the published
implementation contract for a process registry, named brand admission
and finite module tags. Preserve the current rules while they are public.
A replacement may use a movable owner with durable instance identity
and a fresh borrowed construction domain. Retain the static distinction
for statically distinct owners and an explicit answer to identity exhaustion.
Do not require a thread claim, global current context or a public guard.
The replacement for registered named brands is still open.

### D8. Grant verification explicitly

**Published.** Consuming verification establishes verified access.
An all-Inspect pipeline preserves it. A pipeline containing mutation
returns unverified access, as determined by capabilities. External
parsing may return inspectable unverified IR. Construction progress,
successful parsing and an empty pending list confer no verified authority.

**Conditional proposal.** Consider a separate route to verified access
only after independent coverage of every relevant predicate, writer
and invalidation path for the supported LLVM revision. No route earns
that exemption in this review. Keep independent verification and external
differential checks even when individual construction checks become
redundant. D17 addresses construction. D8 governs what readers may assume.

### D9. Make traversal safe under change

**Published.** Use bounded observations and dedicated consuming cursors
when editing during traversal. A saved occurrence identifies a particular
relationship. Revalidate it against the current graph before a later edit.
A persistent instruction ID cannot keep an earlier operand list or position
current. Read-only traversal needs no mutation authority.

### D10. Define the boundary of execution guarantees

**Published conflict.** The current wording promises defined IR behaviour
for legal calls. General LLVM construction cannot meet that wording merely
by enforcing verifier predicates.

**Proposed replacement.** Safe LLVMKit operations preserve Rust safety,
structural contracts and LLVM's specified semantics. Introduce no unstated
assumptions, casts, flags, repairs or execution guards. A frontend owns
the mapping of source semantics to LLVM, including traps. A transformation
must preserve defined behaviour under LLVM refinement. The library must
not introduce new undefined behaviour by an incorrect transformation.
A structurally valid `udiv` can still execute with a zero divisor. A
frontend preserving a machine exception must model it explicitly. This
amendment narrows the published execution claim and requires review.

### D11. Preserve the source of each expectation

**Published.** Port upstream expectations with their original inputs and
assertions. Record source and scope in the applicable provenance registry
in the same commit. Label genuine Rust-only controls and explain the lack
of an upstream equivalent. Keep inherited provenance debt from growing.
A second computation by the implementation under test cannot supply the
reference answer. Keep production independent of the upstream source tree
and LLVM libraries. Record the source revision and tool versions separately.

### D12. Specify when evidence expires

**Working proposal.** D4 establishes a relationship. D6 describes its
dimensions. D12 states what keeps it true. Preserve immutable facts with
their exact identities or an opaque group of related identities. Reacquire
only missing or invalidated premises. Naming the same Rust type or
reassembling unrelated IDs cannot recreate a joint proof. Do not retain
a conditional inference as a permanent semantic fact. Remove a failure
only when its last possible cause has actually been eliminated.

### D13. Enforce the same invariants inside LLVMKit

**Approved for the draft.** Both construction styles use handwritten
public methods, one admitted operation and shared family rules. Derive
eligibility, options, exact projection, folder routing, payload and uses
from their appropriate authoritative inputs. Use a small private inventory
for mechanical wiring, selective checks for regular method forwarding
and ordinary Rust for exceptional behaviour. Preserve internal relationships
through the final conversion. A raw slot and caller-selected marker cannot
mint a typed identity. Use invariant generative scopes selectively where
independent proofs could be confused. Keep them out of ordinary calls.

Require the same structural evidence for every replacement. Attach semantic
responsibility to the code that chooses it. **LLVMKit-recognized rewrites**
derive answers from authoritative operands and checked premises. **Custom
substitutions** explicitly assign the remaining LLVM refinement obligation
to their authors. Make the distinction discoverable in the API. Test the
requested route and the resulting computation independently, including
faults introduced inside private evidence constructors. D5 keeps the
single registrar. D8 retains independence where sharing would hide a defect.

### D14. Keep requirements local

**Proposed.** A helper should request the smallest general LLVM capability
it needs. An arithmetic emitter cannot terminate, reposition or edit the
graph. A terminator has the signature and destination relationships it
needs. A type observation gives no blanket operand or allocation permission.
Keep source-language types, CPU semantics, work queues and recovery of
high-level signatures in consumers.

### D15. Make guarantees discoverable

**Accepted for review as a separate draft.** Use receiver methods, named
roles and inferred types to show what is currently legal. Keep irrelevant
continuations and proof parameters out of common helpers. Check completion,
hover, definitions, references and diagnostics in an external crate. Pair
negative compiler controls with neighbouring legal calls. An editor hint
cannot serve as a soundness check.

### D16. Separate identity, observation and authority

**Approved working direction.** Durable identity answers which object.
Ownership determines where it lives. A short observation describes its
current facts. A writer authorizes a particular transition. Availability
describes a definition at a particular use. Verification and analysis
freshness need their own evidence. Copying an ID transfers none of these
permissions. A mutable reference alone permits replacement of its referent.
When a helper must preserve its destination, bind the destination or
restrict the operations it can perform.

### D17. Construct structurally valid completed modules

**Approved objective, unproven in production.** Every supported builder
route must preserve a legitimate prefix and reject established contradictions
before commitment. Keep unfinished work in the owner. Never manufacture
a terminator, discard a prefix or assume a destructor ran. Let the final
operation return the actual authority it completes. Remove redundant
`finish()` calls wherever completion follows from construction. A genuine
question about missing work may require an explicit owner observation.
There is no promise that every prefix can be completed or every driver
terminates. A completed builder product must satisfy all applicable LLVM
structural rules. D8 still applies today.
