# LLVMKit implementation specification for D1–D18

**Authoritative proposal · M6C · awaiting final approval.** Start here for
the intended architecture. D18 is independently approved and mandatory.
The design direction is accepted. This handoff grants no permission to
implement it, change CI or start M7. The production baseline for this
review is [036b399c](https://github.com/r3bb1t/llvmkit/tree/036b399c)
on `feature-71/m6-in-progress`. Work in pure safe Rust. No source
compatibility or migration shim is required for pre-0.1 APIs.

[Rules](#proposed-doctrine) · [Ownership](#ownership-and-identity)
· [Publication](#one-immediate-emission-path)
· [Control flow](#control-flow-declarations-and-completion)
· [Writing Rust](#future-consumer-experience)
· [Instruction contracts](#instruction-and-fallibility-contracts)
· [Superseded choices](#decision-audit) · [Counterexamples](#composition-review)
· [Defects](#production-defect-register) · [Evidence](#evidence-and-limits)
· [Delivery](#before-implementation) · [Performance](#performance-requirements)
· [CI](#ci-acceptance-gates)

## Intent

Let a compiler build IR in ordinary Rust functions, inspect it between
steps, save exact typed identities and resume later. A scoped caller gets
the same instructions and evidence. Keep control flow incremental so a
frontend can build a known grammar and another consumer can discover
successors at runtime. Never require either to adopt application-specific
state, a job scheduler or a second IR. Analyses, CPU semantics, domain
facts, path queues and inferred source signatures belong to consumers.

**The design in one example.** A caller asks for an integer sum. The builder
returns the exact integer result. A constant, an earlier definition or a new
instruction can supply it. Only insertion creates a new instruction identity.
The caller can save a permanent result's typed ID, or explicitly retain
an SSA read that can simplify. A new helper needs evidence of availability
**here**. It should never need to rediscover the operand's known width.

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

* **Authority.** This file settles conflicts among earlier design records
  for the proposed migration. Use [AGENTS.md](../../../../AGENTS.md)
  for repository workflow, the [README](../../../../README.md#type-safety-doctrine)
  for published context and the source for actual signatures. The
  [implementation checklist](../../ownership-implementation.md) tracks
  delivery. Historical experiments, drafts and local registries explain
  the choices. They cannot expand this contract.
* **Status.** D1–D11 retain their IDs. Apply the approved D7 and D10
  clarifications here. D12–D17 are consolidation of the design decisions
  for final review. D17 sets a target for completed products. D18 applies
  now, including while migrating. Requirements state what to build.
  Only the [evidence section](#evidence-and-limits) describes what was
  demonstrated. Do not claim conformance from this document.
* **Policy selected for this proposal.** Use independent owned roots with
  checked issuance of compact persistent IDs, optional lexical binding
  and an equivalent scope. Reject invalid local names on insertion.
  Keep a specific error on a newly discovered obligation. These choices
  close the alternatives left in the publication study for this proposal.
  Exact spellings, private representations and numerical budgets remain
  subject to measurement and review. Changing an invariant requires a
  decision here and a counterexample or proof.
* **Limits.** Keep independent verification. Preserve inspection of
  unverified input and exclusive arbitrary editing as separate capabilities.
  This work does not specify a new parser, optimizer, pass scheduler,
  intrinsics-specific facade or concurrent IR mutation. Follow the
  release rules for currently supported operations. Do not fill missing
  functionality with stubs or downgrade a type to make a port easier.

## Proposed doctrine

Keep these doctrine IDs stable. Apply the rules together to both public
interfaces and internal implementations.

### D1. Encode operational state

**Published.** Distinguish states with different legal operations in the
types that carry authority. **Required application.** Use typestate for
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

Distinguish LLVM User operands from other relationships LLVMKit must
track. Give each occurrence its domain and ordinal. Keep switch case keys
paired with destinations and PHI labels paired with incoming values.
Preserve metadata and debug references for maintenance without counting
them as ordinary LLVM uses. Resolve a global reference to its referent
for reverse queries. Consult the [divergence ledger](../../../divergences.md#use-lists)
for historical differences in order, filtering and multiplicity. Its
numbering is independent of doctrine IDs.

### D6. Preserve independent dimensions

**Published.** Carry known element, count, fixed or scalable form, width,
address space, nominal identity, field path and calling relationships
independently. Preserve heterogeneous order, arity and correspondence.
One unknown dimension cannot erase another. Equal bodies need not share
a nominal type. An opaque pointer supplies neither a pointee nor proof
that a particular access is valid.

### D7. Admit the actual owner before lookup

**Published.** Carry the owning module's invariant static brand on
handles, IDs and builders. Preserve static separation between distinct
brands and check the actual instance when types can coincide. Include metadata,
constants, local caches and function-specific queries. Check the live
incarnation and applicable function before indexing or interpreting a
miss. Moving preserves identity. Cloning an object creates a fresh one.
Erasure, brand reissue and slot reuse must never redirect an old handle.

**Approved amendment.** Preserve this invariant independently of any
process registry. The movable owner carries durable instance identity.
A borrowed construction domain distinguishes temporary operands. Keep
exclusive brand registration an explicit service. Never require a thread
claim, a current global context or public guard. See [issuance](#issuing-identity-and-construction-authority).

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

**Approved clarification.** Safe LLVMKit operations preserve Rust safety,
structural contracts and LLVM's specified semantics. Introduce no unstated
assumptions, casts, flags, repairs or execution guards. A frontend owns
the mapping of source semantics to LLVM, including traps. A transformation
must preserve defined behaviour under LLVM refinement. The library must
not introduce new undefined behaviour by an incorrect transformation.
A structurally valid `udiv` can still execute with a zero divisor. A
frontend preserving a machine exception must model it explicitly. This narrows
the earlier claim of defined execution for arbitrary LLVM inputs.

### D11. Preserve the source of each expectation

**Published.** Port upstream expectations with their original inputs and
assertions. Record source and scope in the applicable provenance registry
in the same commit. Label genuine Rust-only controls and explain the lack
of an upstream equivalent. Keep inherited provenance debt from growing.
A second computation by the implementation under test cannot supply the
reference answer. Keep production independent of the upstream source tree
and LLVM libraries. Record the source revision and tool versions separately.

### D12. Specify when evidence expires

**Design requirement.** D4 establishes a relationship. D6 describes its
dimensions. D12 states what keeps it true. Preserve immutable facts with
their exact identities or an opaque group of related identities. Reacquire
only missing or invalidated premises. Naming the same Rust type or
reassembling unrelated IDs cannot recreate a joint proof. Do not retain
a conditional inference as a permanent semantic fact. Remove a failure
only when its last possible cause has actually been eliminated.

**Approved extension.** A fact about an open graph may support an
irreversible decision only if it holds under every permitted subsequent
construction or the owner explicitly maintains the affected computation.
Distinguish usability now from permanence of identity. An identity fold
on a provisional input must preserve its restrictions.

**Required application.** Distinguish closed incoming edges, completed
inputs, survival of an object and a stable semantic conclusion. A complete
PHI in a sealed join [can disappear later](growth/lineage/README.md#sealed-here-simplified-later).

### D13. Enforce the same invariants inside LLVMKit

**Approved direction.** Both construction styles use handwritten
public methods, one admitted operation and shared family rules. Derive
eligibility, options, exact projection, folder routing, payload and uses
from their appropriate authoritative inputs. Use a small private inventory
for mechanical wiring, selective checks for regular method forwarding
and ordinary Rust for exceptional behaviour. Preserve internal relationships
through the final conversion. A raw slot and caller-selected marker cannot
mint a typed identity. Use invariant generative scopes selectively where
independent proofs could be confused. Keep them out of ordinary calls.

Bind sealing authority to the graph owner. Admit a fold from the
premises of its particular law. Existing registered uses can follow a
maintained SSA replacement. An unrecorded application decision cannot.
See the [capability recommendations](growth/README.md#recommendation)
for the proposed implementation boundary.

**Required application.** Block every route to a closed destination
before publication. Keep the sole writable bindings and pending input
records with the owner. Never restore them from copied application state.
Use one coherent transition for registered replacement, exact retirement
and authorized SSA forwarding. See [publication](#immediate-publication-and-interruption) for the failure boundary.

**Approved placement.** The graph retains closure even outside automatic
SSA. A private construction component may hold the authoritative bindings
while uniquely attached to the function. Exclude unsynchronized writers.
Explicit typed merges require evidence at the actual source edge.
The [unmodified backend control](growth/lineage/paths/original.py)
shows why the parameter type alone leaves a verification gap.

Require the same structural evidence for every replacement. Attach semantic
responsibility to the code that chooses it. **LLVMKit-recognized rewrites**
derive answers from authoritative operands and checked premises. **Custom
substitutions** explicitly assign the remaining LLVM refinement obligation
to their authors. Make the distinction discoverable in the API. Test the
requested route and the resulting computation independently, including
faults introduced inside private evidence constructors. D5 keeps the
single registrar. D8 retains independence where sharing would hide a defect.

### D14. Keep requirements local

**Design requirement.** A helper should request the smallest general LLVM capability
it needs. An arithmetic emitter cannot terminate, reposition or edit the
graph. A terminator has the signature and destination relationships it
needs. A type observation gives no blanket operand or allocation permission.
Keep source-language types, CPU semantics, work queues and recovery of
high-level signatures in consumers.

### D15. Make guarantees discoverable

**Design requirement.** Use receiver methods, named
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

**Required application.** An exact LLVM ID has one fixed referent.
Read a typed variable at a program point to obtain the current binding.
Resolve an optionally saved SSA definition explicitly to use the operand
captured before a reassignment. Only this last lookup can follow SSA
simplification on behalf of the capture. None grants mutation rights.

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

### D18. Panic freedom across safe calls

**Approved and mandatory, independent of production coverage.** For
any safe public input and any state reachable through safe use, LLVMKit
must cause no runtime panic or intentional termination. Include rejected
requests, stale IDs, unfinished construction, unverified or malformed IR,
failed observation, error reporting, forgotten guards and destruction
during unwinding. This host guarantee is independent of D8 verification,
D10 guest execution semantics and D17 structural completion. It applies
equally to direct and fallible calls in supported debug and release builds.

* Include implementation helpers, macros and generated code, transitive
  dependencies, primitive arithmetic, indexing and slicing, conversions,
  byte and capacity calculations, reborrowing, iterators, traits, formatting,
  recursion, implicit drops and cleanup. A panic in std or a dependency
  reached because LLVMKit supplied an invalid request belongs to LLVMKit.
* Exclude impossible operations structurally. Reject incompatible static
  requests at compile time. Reject genuine dynamic failures when first
  knowable. No production `unreachable!`, panicking convenience twin,
  runtime assertion, hidden unwrap, unsafe shortcut, panic strategy
  change, error swallowing, invented default, silent truncation, infinite
  retry or reliance on optimization. Compile-time-only rejection and
  independent assertions in test oracles have different purposes.
* Prove dimensions, counts, alignment, products, expansions and layout
  before irreversible mutation. For a **valid** layout ordinary allocation
  failure follows documented host policy. Do not promise recovery or
  survival of actual resource exhaustion. An impossible allocation request
  or a preventable depth failure is a library defect. If promising recoverable
  allocation, cover intermediate and cleanup storage too.
* Valid and externally supplied IR can be deeply nested or cyclic. Require
  a structural depth bound independent of input, or stack-bounded traversal
  and destruction with explicit work storage and cycle handling. Include
  parsing, verification, printing, folding, hashing, cloning, diagnostics,
  partially initialized data, early refusal, graph teardown and unwinding.
  Increasing the stack or imposing an arbitrary recursion limit is insufficient.
* Downstream callbacks, conversions, sinks and destructors can fail or
  unwind. Isolate them from dependent writes and conflicting borrows.
  Preserve independent committed work. Propagate their errors or unwind
  according to the boundary. Do not rely on catching a panic or a destructor
  running. No survival guarantee for external termination or a second
  user unwind during cleanup.
* A reachable failure blocks the affected API. A compiler or dependency
  guard whose **failure** contradicts an established invariant needs
  explicit, versioned evidence, even when the check itself is reachable.
  Record the root, path, predicate, invariant, establishing operation,
  preservation under reentry, growth and cleanup, target, toolchain,
  negative control and re-review trigger. An unidentified edge is open.
  A lint is an individual review obligation. Neither a warning nor a clean
  optimized symbol scan proves runtime reachability or totality.

See the [boundary analysis](panic-freedom/boundary.md), [guard traces](panic-freedom/origins.md)
and [enforcement experiment](panic-freedom/enforcement.md).

## Architecture and responsibility

The following is the proposed composition of the decisions. Where two
mechanisms cover one fact, give that fact a single writer. Independent
checking may still need a separate derivation.

| Question | Authority | Check that remains separate |
|---|---|---|
| Which object is this? | Owner and live incarnation, D7 | D16 separates permission to act on it. |
| What kind of value is it? | Family and dimensions, D3 and D6 | D4 relates the particular operands to the result. |
| What can I still rely on? | Premises attached to the fact, D12 | D9 controls the duration of a traversal. |
| Which transition can I perform? | State and consuming authority, D1 and D2 | D17 accounts for everything the transition cannot complete. |
| Who can create evidence or write the graph? | Restricted issuer and single publisher, D13 | D5 describes actual uses. D8 checks validity independently. |
| Where should constraints appear? | Smallest relevant capability, D14 | D15 checks what the caller can see and understand. |
| Is the program correct? | LLVM execution contract and the author of the rewrite, D10 and D13 | D11 records independent evidence. Verification alone does not answer this question. |
| Can the host operation panic? | Transitive implementation and dependency contracts, D18 | Keep an evidence record for each residual guard. |

### Ownership and identity

One movable owner holds the authoritative graph, including pending work.
A declaration, its in-progress body and its completed definition
refer to the same function. The application owns its state. A persistent
session can be returned from a factory, queued and moved between visits.
It does not keep a writer borrow alive.

**Root contract.** An ordinary owner can admit independent
typed IDs at a visit. For repeated direct operations, establish a fresh
invariant domain at an outer module scope, an optional lexical binding
or a short internal visit. No mandatory TLS, one-context-per-thread rule,
per-function macro or current global owner. A separately typed brand can
still distinguish libraries' modules statically. A binder is temporary.
It cannot be the sole identity carried by an ID returned from a library.

A [fully ordinary ID-based call](emission/refine/roots/boundary.md)
can hide the binder. Independent arguments can change on each call,
so the call must admit those arguments. Use this at real boundaries.
Within a loop, keep the already admitted operands on the same writer.
There is no need to duplicate the full instruction API for IDs.

```text
module instance
  ├─ many function identities, some bodies unfinished
  │    ├─ block identities and incoming edges
  │    ├─ typed definitions and optional SSA attachment per function
  │    └─ disjoint local points, each with a distinct origin
  └─ one active publication authority
       └─ short exclusive emission at one authorized point
```

[Independent-owner counterexamples](emission/refine/roots/README.md)
show why pinning, a shared brand, two successful lookups, or invariant
borrow lifetimes alone cannot establish that two operands belong together.
Every point must also distinguish the actual local origin. After a
terminator do not return mutable access to the identity source that
could reissue an indistinguishable point for a different function.
Independent modules may have simultaneous writers. Within one module,
retain one active publication authority. Several pending bodies, disjoint
handles or outstanding application tasks do not split the shared use lists,
interner, names or revision counters.

#### Issuing identity and construction authority

| Role | Contract |
|---|---|
| Movable owner | A `ModuleBuilder` owns the graph and its pending state. No consumer lifetime, ambient context or thread claim. Transfer the whole session between workers when its fields support Send. No simultaneous mutation of shared records. |
| Escaping typed ID | Include domain, non-reused instance tag, local family, slot and live incarnation or equivalent non-aliasing index. Carry invariant static brand and exact semantic parameters where known. Store the applicable function origin. Keep independent owner creation fallible at actual tag exhaustion. Reject reuse after erasure, identity exhaustion, or mismatched owner before local access. |
| Exact relationship | A persistent pair or typed collection owns its particular endpoints together with the immutable relation. Replacement is a new admission. A heterogeneous key binds the family and role of its own slot. A lookup never manufactures a marker from a user type argument alone. |
| Root binding | A lexical binder or a higher-ranked scope binds the same exclusive owner. Reborrow it for ordinary calls. No public Context or guard parameter. A one-shot owned operation can use an internal binder and admit independent IDs. Never put a binder in application state. |
| Local point P | Bind actual root, function, block and append authority invariantly. Even a fresh module brand cannot distinguish two functions within that module. A point outlives a helper reborrow, never its originating authority. No public constructor, retarget, exchange or replacement of its identity source. |
| Durable observations | Keep exact IDs and immutable facts. A view or emitter remains short-lived. Revalidate only facts genuinely missing at the chosen use. A trait object, associated output or `doc(hidden)` method cannot bypass the boundary. |

Use **checked finite root issuance** for the first production target.
No wrapping, retirement reuse, pointer-derived identity or blanket
promise that every future ID representation is Copy. Keep local admitted
operands copyable. A new object or cloned graph needs distinct identities
and an explicit mapping. A copy of application state preserves existing
references. Separate optional exclusive named-brand registration from
routine creation. [Extended tags](publication/limits.md) trade compact
handles for cloneable wide identity and further synchronization review.
They are an alternative if measured demand changes. They are unnecessary
for direct arithmetic.

Never inherit a finite **per-instruction** failure by accident. Use
owner-local append storage with typed non-reused positions, segmented
growth and proven representability for live records. Distinguish that
bound from cumulative allocation, retirement, revision and serial-number
counts. For an exhaustible counter required on an otherwise direct path,
prepare exact, extendable state before the write or retain the precise
error on the affected surface until a total mechanism exists. Invalidate
by capability or dependency where possible. A wrapping freshness token,
a hidden quota and an unbounded allocation inside the final write each
break this contract.

#### Function scheduling and optional SSA

The module owns types, constants, globals, declarations, shared names,
cross-function references, use lists and coherence. Each function owns
its body status, block incarnations, edge multiset, immutable declared
signatures and authoritative incoming closure. It may attach **one**
exclusive SSA construction component. Claim it before the first block
can be created through it. The graph rejects a competing claim even when
both clients observed an empty body. Tie attachment, release and recovery
to the owner. A forgotten loan cannot free the claim. An alternate
writer must maintain the same obligations or be excluded by capability.

* Keep variable bindings, pending reads, automatic PHI membership,
  forwarding history and dependency information in the optional component.
  No mandatory SSA map, memo or per-block SSA allocation on the plain
  path. A compiler may use declared arguments alone.
* Allow many unfinished functions and arbitrary legal visit order.
  Keep simultaneous disjoint local points, each with its own invariant
  origin. Select one through a short exclusive reborrow for actual
  publication. Never give two independently usable aliases to the module
  publisher. A single block needs no selection. Independent modules can
  be nested. Calls reference declarations, never a loan of the callee body.
* A persistent position denotes the right to append at this open end.
  It is independent of offsets, previous neighbors and the identity of
  a private PHI. A local use can survive a sibling visit, compatible
  head insertion and cascading simplification. Keep the affected
  relation current. Changing function or edge cannot transfer availability.
  The health of the shared publisher outranks local success or a cache hit.
* A query for an existing binding is pure. A demand for a missing read
  is a construction operation. Distinguish `lookup` from `read` on
  the receiver. A snapshot of application variables, an assignment on
  another path or a copied queue cannot restore graph bookkeeping.

[Scheduling evidence](functions/decision.md) ·
[Retained positions](positions/decision.md) · [Mixed roles](mixed/decision.md).

**Observation purity is required.** A read cannot commit pending work,
alter legal continuations or consume construction authority, even when it
fails. Test private state and next legal operations alongside the output.
See the [draft rule](doctrine-drafts.md#observation-purity) and
[retained positions study](positions/README.md).

### Lifetime of evidence

Read-only observations must preserve graph, hidden seals, pending work,
attachment, authority, mutation clocks, verification and the next legal
continuation, including on failure. A private memo may change only when
semantically invisible and valid for its exact dependencies. Never let a
memo bypass owner or health admission.

Classify a fact before carrying it across a loan. **Structural** facts
follow a proven shape or signature. **Immutable identity** facts follow a
specific surviving object. **Construction-dependent** facts need stable
premises or maintenance of every affected use. **Analysis-dependent**
facts require the relevant run and preservation evidence. A literal result
and an inferred constant have different lifetimes.

| Event | Retain | Re-establish or invalidate |
|---|---|---|
| Reborrow the same open append point | Already admitted local operands under the permitted operations | The short writer loan, current publication health and any changed SSA representative |
| End a visit and move the owner | Exact typed identities, origin and immutable relationships saved intact | Current writer, owner and liveness for independent inputs, availability at this use |
| Reopen a matched pair | Equality of these same immutable endpoints | New local evidence. Replacing either endpoint needs a new relation. |
| Extend an open predecessor list | Explicitly permanent PHI identity, admitted result type and previously registered edges | Inferences that depend on the predecessor set, including downstream inferences |
| Simplify a private SSA PHI | Original capture key, exact shape and meaning through maintained uses | Resolve the representative explicitly. A retired LLVM key cannot denote it. |
| Change an operand while keeping the result | Surviving identity and any guaranteed unchanged type | Old occurrence, old computation, dependent matches and analyses |
| Detach, erase or clone | Detachment can preserve identity. Historical keys remain comparable. | Placement after detach. Erasure retires the ID. A clone needs a new identity and explicit correspondence. |
| Rebuild a module from analysis | Consumer-owned knowledge and deliberate mapping | All owner-relative relationships in the destination |

A literal observation describes the actual returned constant. An inferred
constant may depend on the current predecessor set, flags, memory or target
facts. Saving its bits does not turn the inference into a durable proof.
A copied typed ID does not follow replacement. A lookup by an old name or
by a reused numeric slot cannot repair that distinction.

### One immediate emission path

1. **Admit.** Resolve supplied independent identities under the correct
   owner and local origin, including function-specific caches. Establish
   eligibility, exact relationships, availability at the use, requested
   properties and all required target or layout facts.
2. **Form one operation.** A handwritten public method selects a typed
   request. A family determines its local constraints and strongest result.
   A private check connects regular method names to the catalog. Keep
   the chosen entry point and mode because the same opcode can dispatch
   to different upstream folding hooks.
3. **Choose the result.** Use the actual recognized rewrite, an expressly
   chosen custom substitution, or decline. Reuse an eligible definition
   directly. Plan any new constant through its typed interner without
   publishing its uses yet. Pointer creation hooks may require a
   constrained fresh cast recipe. The writer owns insertion. The [hook inventory](erasure/fold-coverage.md)
   separates these cases from the ordinary fold hooks. Materialize
   literal inputs needed earlier under the same publication discipline.
4. **Prepare the actual change.** Settle remaining name, schema, literal,
   capacity, edge and revision effects before dependent writes. A callback
   can unwind. Never run downstream code or destructors inside a partially
   applied multi-object change. A constant with operands can publish uses
   even when no instruction is emitted.
5. **Publish coherently.** Derive storage, structural registration and
   invalidation from the admitted change. Preserve the existing
   [interruption barrier](validity/construction/publication.md). Ordinary
   refusal leaves an accessible coherent prefix. An interrupted write
   requires recovery or denial of further access. It cannot be treated
   as a dropped open writer.
6. **Return what happened.** The short form returns the semantic result
   where one exists. Detailed observation can distinguish a new instruction
   from reuse. A previous instruction used as the answer has its own existing
   identity. A store has an instruction and no invented data result. A
   terminator returns the authority actually discharged.

Keep the upstream organization. The inventory and opcode projections belong
near `instr_types.rs`, option families in `operator.rs`, specialized shape
rules in `instructions.rs`, stored payloads and structural walks in
`instruction.rs`, public methods and entry-specific folds in `ir_builder.rs`
and its folder modules. Keep independent checks in `verifier.rs`. The
[operation study](erasure/operation-authority.md) compares LLVM's
Instruction.def and MLIR's declarative operations. A list of names cannot
derive every semantic rule. No new build-time language is proposed.

#### Immediate publication and interruption

The unit of proof includes every operation reachable while a direct
writer can be used, including sibling functions, custom folders, names,
constant users, indexing, debug attachments, finalizers and recovery.
A Result on a sibling does not preserve a live direct writer if that
sibling can leave the owner interrupted. Exclude such writers for the
whole direct loan or prove total commitment or exact restoration for
their internal effects. Establish coherence before checking a cache,
pending work, absence or verification state. Never return fresh
authority through an interrupted path.

| Boundary | Required externally observable state |
|---|---|
| Before commitment | A refusal leaves this operation unpublished and the previous coherent prefix accessible. A fold decline is a successful decision to insert. An earlier explicit successful write remains. Inert storage preparation cannot publish a name, definition, user or revision. |
| Closed installation | Transfer prepared private records under one exclusive publisher. Register each occurrence and its matching reverse edge, update owner state, placement, names and invalidation as one coherent change. No user execution, fresh growth, unresolved check or destructor depending on client code. |
| After commitment | Return the actual result or transition. If a separate notification or its destructor fails, retain committed work and expose its status on recovery. Never retry a committed instruction implicitly. |
| Interrupted legacy writer | Until a path earns the stronger contract, keep its private interruption barrier. Deny affected reads, writes, analysis reuse and completion until exact recovery is established. An interrupted writer is distinct from a healthy unfinished one. This containment is no exception to D18. |

Do not let user code run while the owner is incoherent. Prepare owned
arguments and drop temporaries outside the critical region. Reentry
through another library must be disjoint, forbidden by authority or
followed by fresh validation of affected premises. Conversions, iterators,
formatting and closures can run code even when their return types look
infallible. Preserve explicit partial success across calls. No
catching or aborting as the implementation of a total signature.

**Internal issuance.** A family rule admits the actual typed operands,
destination, properties and mode. Retain the exact dynamic witnesses
inside the request, including which endpoints and which proof they bind.
A broad marker shared by two incompatible runtime types proves nothing.
Use an invariant group for proven equal types and a private call-relative
identity when concurrent requests could exchange evidence. Issue the
typed result from the chosen operation's payload or validated answer.
No generic `slot + requested marker` constructor. Structural code can
exclude a mismatched family, witness or request. It cannot infer whether
a valid same-type operand computes the intended answer.

**Single representation.** Keep heterogeneity behind the owning module.
Stored operands carry the operation's roles. A compact private index can
be used inside a proven domain, with no free conversion to a typed value.
Derive traversal, incoming-edge records and mutations from the stored
payload. A reverse index is maintained data, never another authority.
Verify expectations independently of the issuer. A generated forwarding
check can catch an accidental opcode swap. A shared faulty rule can
fool both generator and checker, so keep independent semantic fixtures.

### Effect and error contract

A direct signature is earned separately for **every reachable path**.
The [production effects audit](emission/refine/effects.md) is the baseline
for that decision. Its older thread-claim example is superseded.
The [instruction contracts](#instruction-and-fallibility-contracts) give
the target rules by family. Keep errors until their last cause is discharged.

| Operation | Direct once established | Real uncertainty |
|---|---|---|
| Create or select an owner | Borrowing an existing coherent owner | Finite identity issuance, registration under current D7, interrupted storage |
| Declare or define a function | Project its admitted parameters and signature | Symbol policy, exact ABI, linkage, attributes, prior definition, type materialization |
| Emit arithmetic | Reuse exact available inputs without repeating a width or owner check | Independent operands, literal conversion, unsupported width, remaining interning or publication errors |
| Build a typed memory access | Select a known field and infer its element | Conflicting named schema, sizedness, target layout, address space, legal alignment, ordering and publication |
| Name a result | Preserve the existing name on reuse | Local spelling policy, collision search, suffix capacity and exact external symbol rules |
| Terminate | Consume an admitted position and transition to its actual continuation | Missing edge premises, external input or any unresolved write failure |
| Reenter or recover | Continue a known coherent open body | Missing work, wrong owner, stale ID, completed body or interrupted publication |

Under the [allocation decision](decisions.md#consequence-for-rust-results),
ordinary host allocation alone does not make an operation fallible. Finite
counters, representability, target limits and user errors remain distinct.
No hidden panic, fallback, delayed printer check or fabricated success.
Keep a real error on the exact call that can refuse. A caller callback
returning an error retains its own error contract. A fold decline is a
successful choice to emit.

**Local naming.** Keep `int_add(x, y)` and
`int_add_named(x, y, "sum")?` with the name last. Apply to nameable
results. A reused value spends no name. A call whose insertion may
refuse has the checked signature even on a folding invocation. For
actual insertion, an empty spelling requests no name. Reject an
embedded NUL without replacement or truncation. Follow the pinned LLVM
collision sequence for locals including representability and suffix
exhaustion. Do not silently rename an exact external symbol, alter
an imported byte string or apply local policy to external IR.

**Configuration.** Keep flags and properties on the operation family
that accepts them. A consuming configurator can express combinations
of naming, flags and a detailed outcome without multiplying independent
methods. Admission happens when conflicting facts first meet. A terminal
builder call emits immediately. A block terminator consumes authority.
Neither needs a separate job, completion receipt or flush. Keep diagnostic
types narrow, with named public results and errors per repository rules.

### Control flow, declarations and completion

| Owner operation | State change | Refusal or interruption |
|---|---|---|
| `declare::<Signature>(name)` | Reserve exact symbol and ABI, return a typed declaration ID. | Reject a collision, incompatible attributes or invalid signature before reservation. |
| `add_function::<Signature>(name)`, `define(&decl)` | Create or claim an in-progress definition. Attach to the same module. | A competing definition or wrong owner is a real error. Dropping a claimed body leaves open work. |
| `entry()`, `append_block(...)`, `visit(&id, ...)` | Explicitly create or select a legal position. An ordinary reborrow preserves its evidence. | Reopening an independently named point checks identity, openness and owner health. No silent repositioning. |
| `ret`, `br`, `switch`, exceptional exit | Successful termination consumes the outgoing authority of this exact block. | On typed refusal return the still-open authority or make that exact point revisitable with the accepted prefix. |
| `progress()` on a coherent owner | Purely report outstanding work or observed completion. | Check interruption before answering. A stale report grants no authority. |
| `into_module(self)` when transferring a dynamic graph | Check outstanding work and transfer the same complete graph as unverified. A statically complete owner transfers directly. | Return ownership with a precise error for real incompleteness. Preserve the recovery barrier on interruption. No second finish for an already discharged transition. |
| `verify(self)` | Independently check the IR, granting verified access on success. | Report the broken predicate. Preserve the unverified product for inspection. Never synthesize missing IR. |

The completion check covers required bodies, terminators, pending
edges and inputs, attached construction work, ABI and other supported
module obligations. A declared external symbol is legal where LLVM
permits a declaration. An explicitly started body cannot silently revert
to one. Known contradictions are rejected earlier. `into_module` is an
ownership transfer when a consumer needs a complete product, never a
routine workflow step between instructions.

A typed declaration fixes the signature, calling convention and applicable
ABI attributes. Direct calls derive these from that very callee. Register
mutually recursive declarations first. A legal external declaration can
stand alone. A required internal definition remains pending. Function
configuration is separate from the body writer. An explicit rebuild into
a different function is available to consumers inferring a better signature.

```text
entry ── 10 ──▶ header ──▶ body
                  ▲          │
                  └─ next ───┘

At header, use 10 on entry and next on the backedge.
One typed definition represents that choice throughout construction.
```

A block label identifies a destination. An open block writer emits. A
terminator consumes that writer. Sealing the predecessor list is a separate
decision. A backedge can extend the inputs to a PHI in an already terminated
block without reopening its ordinary instruction stream.

**Required for mixed construction.** The declared argument signature stays
fixed while automatic PHIs come and go. **Construction representation.**
Preserve the exact declared PHIs as an ordered prefix. Restrict automatic
simplification to its own definitions. It may still rewrite incoming uses
in declared PHIs. Simplify a use of a declared parameter only on a stable
premise with an available replacement. [Comparison](mixed/README.md#do-we-need-a-second-identity)
shows why deleting a declared object would change the identity contract.

* When a target schema is known, bind branch arguments in order and
  publish each accepted edge with its required contributions. When
  discovering an explicit PHI, the owner can retain pending incoming
  slots. Keep an incomplete row out of complete-only observations.
* Count **edge occurrences**. A switch default and two cases may all
  reach the same destination. A PHI there needs three contributions from
  that predecessor with the same definition. A distinct predecessor can
  supply a different definition. Reject duplicate case keys before changing
  the graph. Predecessor labels on a PHI describe its value uses. They are
  not additional block uses.
* A definition from one branch cannot be assumed available in a sibling.
  A late bypass can break dominance even after a destination's direct
  inputs appear settled. Require availability that all allowed growth
  preserves, constrain that growth, pass a block input or wait. For
  edge-defined results establish the actual edge. Never manufacture a
  zero, undef or poison to fill a gap.

| Construction authority | What a successful terminator establishes |
|---|---|
| Sole remaining body under a complete grammar | Return the actual surrounding authority. No redundant finish. |
| One arm of a known split | This arm is closed. The enclosing transition needs the other real arms. |
| One block in discovered flow | This block is closed. A natural next-block query may establish overall completion via owner state. |
| Arbitrary producer with outstanding work | The caller can stop, but publication must distinguish complete from incomplete. |
| Borrowed helper visit | Lend emission only. Use an owning transition for termination. A callback returning unit cannot certify completion. |

[Completion research](validity/construction/recommendation.md) separates
the end of a borrow from proof of completion. A parent that remains usable
after both `ret` and `mem::forget` still has builder authority. Only the
successful consuming path or a real observation can strengthen it.

#### Authoritative incoming state and SSA algorithm

Treat outgoing termination, closed incoming edges, supplied incoming
values, stable semantic knowledge and whole-function completion as
different facts. A PHI chooses the incoming value for the edge that
entered this block. A loop can use it before the backedge exists.
Keep actual LLVM instructions in place immediately. No shadow CFG.

1. **Declare.** Freeze typed parameter order, arity and nominal roles at
   block creation. The first PHIs are the declared parameters in that
   order, with stable exact IDs through construction. Automatic PHIs
   follow that prefix and precede ordinary instructions. Keep incoming
   values in the actual registered operands. Private pending metadata
   describes missing contributions. Never infer public arity by counting
   the current leading PHIs. Never remove a declared PHI during construction.
2. **Demand.** Assignments bind typed variables on a particular path.
   A read uses the established local binding or requests the incoming
   definition. Cache a private provisional definition before following
   recursive demand. Use an iterative worklist keyed by function, block
   and variable so a cycle terminates. A later assignment cuts demand for
   later outgoing reads without cancelling an already issued earlier read.
3. **Admit either order.** A proposed edge must account for prior demands.
   A proposed read must account for existing edges. Project the prospective
   edge multiset, including repeated destinations. Follow transitive
   outstanding demand through predecessors without a fixed outgoing
   definition. Check the first knowable failure for type, source position,
   destination openness, arity, multiplicity, operand capacity, storage
   and special control constraints before publishing any part. Propagate
   only affected dependencies in production. Compare to the [full-walk
   reference](publication/README.md#why-local-phi-checks-are-insufficient).
4. **Seal.** The graph alone closes incoming edges. Check the authoritative
   edge occurrences on every entry path, including an alternate branch
   spelling, switch addition and edge-producing calls. Plan closure and
   pending input completion separately. A failure cannot reopen an
   established seal. A failed batch has no phantom edges. Report precisely
   which completed steps survive a subsequent failure. A strict read
   without a reaching definition and an unseeded demanded cycle require
   a diagnostic once established. An explicit initialization policy may
   supply a declared value. Never invent zero, poison or undef.
5. **Simplify.** Use a worklist for dependent PHIs and cycles. Require a
   valid, available representative under allowed future growth. Preserve
   nontrivial recurrences. Do not select an arbitrary member of a cycle
   or treat self-reference as an independent seed. On proof, update
   every affected registered use and reverse occurrence, preserve the
   original read's availability, retire the private object and maintain
   acyclic explicit forwarding. Reprocess dependents, including other
   blocks. A declared use may simplify under the same evidence. The
   declared object and signature survive.
6. **Retain.** An exact LLVM ID resolves to that object or fails. A
   variable means its current binding at a point. An explicitly retained
   SSA definition means the earlier read and may resolve through successive
   simplifications. No ordinary ID for a provisional PHI, including
   through identity folds, observation or ID extraction. Keep the local
   operand usable in arithmetic. Resolve only the changed representative,
   never the newest variable binding. Settle selected captures into exact
   surviving IDs or report inability before releasing construction-only
   history. After release the old capture cannot be interpreted as a
   different definition.

A dynamic edge can introduce a bypass **upstream** of an already sealed
block. For a durable ordinary use require a stable argument or constant,
a local earlier definition, a closed-path proof, explicit constrained
growth or an owner-maintained relation. For a merge validate availability
at the corresponding predecessor, including normal-edge-only results.
A local point, a var binding and a dominance proof are distinct. A
correct typed tuple can still carry a sibling's unavailable value.

[Private definitions and cycles](growth/lineage/README.md) ·
[Paths and retention](growth/lineage/paths/README.md) ·
[Declared and automatic PHIs](mixed/README.md).

### Reading, editing and revalidation

Classify on a short read. Traverse typed instruction identities, operand
occurrences, successors, immediate operand keys and independently resolved
definitions. Preserve repeated roles. Keep heterogeneous sequences in
typed positions or owner-bound packets. A deferred replacement table
needs both payloads and their established relationship. An equality key
cannot later reconstruct the payloads.

Read-only analysis may accumulate domain knowledge and build a separate
destination. General editing requires its own authority and must account
for dependent facts. A saved edit target must still identify the right
occurrence and computation. An analysis result must still match its owner,
run and dependencies. These checks are independent. Invalidate conservatively
where preservation is unproved. A new constant user may change reverse
uses without changing the body. A restored operand does not automatically
restore an old analysis.

```text
external IR → parse where supported → unverified inspection ─┐
builder     → complete structural product ───────────────────┼→ verify → verified access
general edit → changed, unverified graph ────────────────────┘
```

Malformed syntax and unsupported input may fail parsing. An unverified
reader may report unresolved or malformed relationships. No unchecked
cast into a verified-only view follows. The separate pass and parser projects must
preserve these boundaries.

## Future consumer experience

[Ordinary](#ordinary-construction) · [Scoped](#scoped-construction-and-declarations)
· [Sessions](#movable-session) · [Mathematics](#static-and-dynamic-mathematics)
· [Memory](#typed-memory) · [Observations](#classified-observations)
· [Folders](#custom-folders)

**Target Rust sketches.** These are intended downstream call shapes.
They have not been compiled together as a public library. The links under each example lead to
the actual, narrower experiments. They use earlier names and sometimes
different representations. No spelling below requires preserving a
pre-0.1 API.

* `ModuleBuilder` is the movable owner of a potentially incomplete graph.
  `Bound` denotes a temporary, exclusive construction view. The optional
  lexical macro and the callback create equivalent views.
* `Int<P, W>` denotes an integer usable at point P with width evidence W.
  `IntId<W>` retains identity without the point loan. The examples use
  the dynamic owner family. A statically branded owner also retains its
  invariant brand on persistent IDs. Rust integer spellings here specify
  LLVM widths. Signedness is chosen by the operation.
* `BuildError` abbreviates the relevant real errors. A direct return
  illustrates the target after the [effect gate](#effect-and-error-contract)
  is established. In these single-block examples function admission
  establishes eligibility for an unnamed entry. `entry()` explicitly
  opens that first block. Its direct return requires a total creation
  path. A named block, an independent ID or an arbitrary old body needs
  the corresponding admission. No implicit block appears on Drop.
* `function_params()` projects the admitted function's argument tuple.
  `params()` on a block projects its declared block arguments. A function
  builder may expose its own `params()` when the same origin is bound.
  A restricted `Emitter` borrows a point. It cannot change the continuation.

### Ordinary construction

```rust
type Binary = fn(i64, i64) -> i64;

fn twice<P>(mut out: Emitter<'_, P>, v: Int<P, i64>) -> Int<P, i64> {
    out.int_add(v, v)
}

fn build<R>(m: &mut Bound<'_, R>, name: &str) -> Result<(), BuildError> {
    let function = m.add_function::<Binary>(name)?;
    let mut entry = function.entry();
    let (x, y) = entry.function_params();
    let a = entry.int_add(x, y);
    let b = twice(entry.emitter(), a);
    let c = entry.int_add(a, b);
    entry.ret(c);
    Ok(())
}

let mut owner = ModuleBuilder::new("examples")?;
{
    bind_module!(m = &mut owner);
    for name in ["first", "second"] {
        build(&mut m, name)?;
    }
}
```

The helper cannot reposition or terminate the block. The input remains
usable after the reborrow. A second emission through `entry` after
`ret` is a move error. The caller retains the builder after the loop.
Returning `Ok(())` is a helper result, never a proof of module completion.
[Lexical caller](emission/refine/roots/examples/lexical.rs) ·
[Emitter helpers](emission/refine/helpers.md).

### Scoped construction and declarations

```rust
let mut owner = ModuleBuilder::new("driver")?;
owner.scope(|mut m| {
    build(&mut m, "first")?;
    let later = m.declare::<Binary>("later")?;
    let function = m.add_function::<Binary>("caller")?;
    let mut caller = function.entry();
    let (x, y) = caller.function_params();
    let answer = caller.call(&later, (x, y))?;
    caller.ret(answer);

    let definition = m.define(&later)?;
    definition.with_entry(|mut entry| {
        let (a, b) = entry.function_params();
        let sum = entry.int_add(a, b);
        let result = twice(entry.emitter(), sum);
        entry.ret(result)
    });
    Ok::<_, BuildError>(())
})?;
```

Here `declare` returns an owned typed declaration key. Ordinary code can
create it in one visit and pass it to `define` in another. No extra
`typed()` conversion or repeated type argument is required for a key
that already fixes the signature. Importing an untyped declaration is
a separate checked match. The first call reuses the ordinary helper.
The stored callee requires admission at use.
A bound callee can eliminate an already settled error. The owning callback
can consume its block. An ordinary borrowed visit cannot. Completion must
refer to the correct body even if another body of the same signature is
available inside the callback. [Module scope](emission/refine/roots/examples/outer.rs)
· [Signature trial](emission/refine/signatures.md) ·
[Direct call requirements](decisions.md#direct-typed-calls).

### Movable session

```rust
struct Session {
    module: ModuleBuilder,
    at: BlockId<Binary>,
    total: Option<IntId<i64>>,
}

impl Session {
    fn step(&mut self, rounds: usize) -> Result<(), BuildError> {
        let saved = self.total.as_ref();
        let next = self.module.visit(&self.at, |block| {
            let (initial, delta) = block.function_params();
            let mut x = match saved {
                Some(id) => block.admit(id)?,
                None => initial,
            };
            for _ in 0..rounds {
                x = block.int_add(x, delta);
            }
            Ok::<_, BuildError>(block.id(x))
        })?;
        self.total = Some(next);
        Ok(())
    }
}
```

This loan is restricted to emission. `visit` admits a persistent open
position and propagates the callback result. The sample uses a common
diagnostic type at the application boundary. Preserve distinct errors
where the caller needs them. Use an owning block visit for a consuming
terminator. A factory can return this owner and typed keys, move them
across a work queue and resume. Do not retain the loan. The owner
contains the sole graph. Neither a session clone nor an application
snapshot can duplicate its construction authority.

The example updates application state after a successful visit. Graph and
application updates are separate. A later
error after several accepted operations must not cause blind replay.
[Movable queue](emission/refine/roots/examples/movable.rs) ·
[Before and after termination errors](emission/refine/roots/examples/reopen.rs)
· [Ordinary typed local keys](erasure/examples/frontend.rs).

The `block.id(x)` sketch assumes permanent inputs and results throughout
this straight-line example. A general fold that can return a provisional
input must preserve that possibility. For automatic SSA the proposed
alternative is to store a variable or explicitly retain the earlier
operand as appropriate.

```rust
// A variable has been admitted in this attachment.
let price = b.read(rate)?;           // may create a pending merge
let next = b.int_add(price, 1i64);
let quote = b.retain(price);         // earlier definition
b.assign(rate, next);

// Another visit. Re-admit the stored variable and capture at this point.
let rate = b.admit_variable(&saved_rate)?;
let earlier = b.resolve_ssa(&quote)?;
let now = b.read(rate)?;
let sum = b.int_add(earlier, now);
```

The [compiling receipt](growth/lineage/examples/receipt.rs) uses today's
fallible backend. [Nested loops](growth/lineage/examples/nested.rs) need
no captures. These examples do not add fallibility to already admitted
arithmetic in the target design.

The [settlement experiment](growth/lineage/README.md#releasing-ssa-history)
resolves selected captures to surviving exact IDs after construction,
releases the SSA history and moves the module. This supports a bounded
history lifetime without making ordinary LLVM lookup depend on SSA.

Applications can clone facts and typed captures, schedule separate
blocks in either order and send the complete owning session to another
worker where its contents support Send. Each assignment applies to the
current path. Resolution admits the current representative at the new
use or refuses it. An earlier proof remains useful where a closed
region preserves availability. The [queue and incoming edge example](growth/lineage/paths/README.md#forks-belong-to-the-application)
compares automatic SSA with an explicit typed merge.

### Typed branch arguments and active functions

```rust
// A previously admitted source, with an attached SSA component.
// head declares (i64, i64). Its private reads add no public arguments.
let next = body.int_add(acc, i);
let dec = body.int_add(i, -1i64);
body.assign(total, next);
let back = head.call((dec, bias));
body.switch(i, back, &[(1i64, back), (2i64, back)])?;
```

Here `head.call` binds a typed argument packet. It emits no call
instruction. The packet can be shared within this branch because its
members are admitted at the same source. Each occurrence still needs
its own PHI input. With one edge write `body.br_call(back)?`. A simple
closed branch need not be fallible. If the switch is discovered over
time, retain its original source on the restricted case-adding
authority. Do not reopen ordinary instruction emission there.

```rust
// Two disjoint points already selected in one module.
let a = points.first().argument();
let x = points.first().int_add(a, 4i64);
let b = points.second().argument();
let y = points.second().int_add(b, 1i64);
let z = points.first().int_add(x, a);
```

`x` remains usable in the first position across the sibling operation.
Using `y` there must fail. The short selector borrows the shared
publisher internally. Retaining both full mutable emitters would violate
that exclusivity. Prefer a single ordinary visit when simultaneous
points buy nothing. [Compiled checked callers](positions/client.rs)
and [loop with shared destinations](mixed/client.rs) illustrate the
control flow in a narrower grammar.

### Static and dynamic mathematics

```rust
fn recurrence<P, W: ExactInteger>(
    mut out: Emitter<'_, P>,
    mut x: Int<P, W>,
    y: Int<P, W>,
    rounds: usize,
) -> Int<P, W> {
    for _ in 0..rounds {
        let sum = out.int_add(x, y);
        x = out.int_mul(sum, y);
    }
    x
}

let (x, y) = entry.function_params();              // both i64
let seed = recurrence(entry.emitter(), x, y, n);
let left = entry.zext_to(seed, left_bits)?;
let right = entry.zext_to(y, right_bits)?;
let result = {
    let (mut exact, a, b) = entry.match_width(left, right)?;
    let wide = recurrence(exact.emitter(), a, b, n);
    exact.trunc::<i64>(wide)
};
entry.ret(result);
```

The two runtime widths are independently supplied. `match_width` checks
the missing equality once. A broad runtime integer cannot implement
`ExactInteger`. The two strict extensions from i64 also establish that
truncating back to i64 decreases the width. The direct final cast requires
**that extra fact** to survive the binding. For arbitrary imported integers
without it, admit the strict inequality at the cast. With a single already
bound destination, preserve equality directly. On mismatch the earlier
extensions have already been accepted. No loop body is emitted.

For cross-visit equality, retain the two exact definitions as a single
opaque pair. Reopen them under a fresh point. Independently replacing
either member invalidates that proof. A four-lane i37 comparison can
produce a mask for a four-lane i11 select because it preserves lane
evidence. The data operands themselves cannot be combined across widths.
[Width trial](emission/refine/examples/width.rs) · [Retained i137 pair](emission/refine/roots/relation.md)
· [Vector counterexamples](erasure/catalog/relationships.md).

### Typed memory

```rust
#[derive(IrStruct)]
struct Header { tag: i32, offset: i64 }
#[derive(IrStruct)]
struct Record { header: Header, counters: [i64; 4] }

fn bump<P>(mut out: Emitter<'_, P>, at: Address<P, i64>) -> Int<P, i64> {
    let old = out.load(at);
    let next = out.int_add(old, 4i64);
    out.store(next, at);
    next
}

let (seed, index) = entry.function_params();
let path = RecordFields::HEADER.then(HeaderFields::OFFSET);
let records = entry.alloca::<[Record; 4]>()?;
let i = entry.int_and(index, 3i64);
let record = entry.array_gep(records, i);
let offset = entry.field_gep(record, &path);
entry.store(seed, offset);
let next = bump(entry.emitter(), offset);
let counters = entry.field_gep(record, &RecordFields::COUNTERS);
let slot = entry.array_gep(counters, i);
entry.store(next, slot);
let result = entry.load(slot);
entry.ret(result);
```

The caller bounds the index explicitly. The field path determines the
access type. Preserve address space and justified alignment independently.
A plain pointer requires an explicit interpretation such as
`entry.load_as::<i8>(ptr)?` when admission is needed. A plain store
takes its type from the value. With an admitted layout use
`entry.alloca(layout)` for the direct path.
For new ordinary non-atomic accesses, use the strongest established
alignment and explicit `align 1` when nothing stronger is justified.
Do not infer `inbounds`, dereferenceability, initialization or aliasing
from a typed path. Atomic operations additionally need their own alignment,
ordering and value domains. Arrays of records still require separating
array layout from vector-element eligibility in production.
[Records caller](emission/refine/examples/records.rs) · [Schema limits](emission/refine/records.md)
· [Memory defaults](decisions.md#alignment-for-ordinary-memory).

### Classified observations

```rust
while let Some(id) = pending.pop() {
    let inst = id.observe(&read)?;
    for occurrence in inst.classify().operand_occurrences()? {
        record_use(occurrence.resolved_key())?;
        if let Some(def) = occurrence.definition() {
            if seen.insert(def) {
                pending.push(def);
            }
        }
    }
}
```

Seed `pending` and `seen` with the same instruction IDs. This is a
backward data slice. Count every occurrence even when the worklist visits
a definition once. Ask for the immediate key when distinguishing a
global-reference wrapper from its resolved target. A PHI observation
also exposes its incoming index and predecessor. Use a typed classified
projection for arithmetic. The generic occurrence supplies no universal
operand. Release the read before requesting incompatible editing authority.
[Working graph consumer](erasure/examples/graph.rs) ·
[Classified boundary](../../classified-instruction-operands.md).

Use an occurrence's role to project a typed input. For backward DCE,
collect instruction predecessors with multiplicity as needed before
erasure, end the read loan, perform the checked edit, then reevaluate
their actual uses. A comparison key is sufficient for a frequency table.
It cannot recover an operand. For a heterogeneous merge, store typed
fields or use a destination-bound ordered packet. Bind each field once
against that signature and keep the source-edge evidence. Never pass
an arbitrary slice of erased values to `br_with_args`. A global reference
may require both a wrapper identity and a separately resolved symbol.
Reverse traversal preserves both incoming index and predecessor when
the user is a PHI. [Structural roles](erasure/catalog/structure.md).

### Custom folders

A caller selecting the default constant folder or `NoFolder` needs no
extra syntax on individual instructions. Selecting a custom folder changes
who may choose a replacement. **Both paths require the same owner, exact
result, liveness and availability at the actual use.**

```rust
impl CustomFolder for MyFolder {
    fn fold_trunc<'q, D: ExactInteger>(
        &self,
        request: Trunc<'q, D>,
    ) -> Fold<'q, D> {
        if let Some(rule) = request.recognized().cancel_zext() {
            return Fold::Recognized(rule);
        }

        // My rule must justify the full LLVM refinement.
        if let Some(value) = self.prove_low_bits(&request) {
            return Fold::Custom(request.custom_substitution(value));
        }
        Fold::Decline
    }
}
```

**Required API distinction.** `Recognized` contains a library-created
answer for this request. No public constructor accepts an arbitrary
candidate as recognized. `Custom` takes a different private payload
created by explicitly assuming semantic responsibility. A third party
cannot construct either payload from a raw ID. `Decline` requests normal
emission. A rule-selection-only policy can be offered a restricted
request if delegated code must be unable to choose arbitrary values.

For `trunc(zext(x))` back to the original width, the library checks
the actual producer and returns x. The immediate operand is the wider
extension. An example consumer rule could recognize the low bits of a
plain i32 zero-extension of an i8 followed by XOR with 256, truncated
back to i8. Its author must validate those operations and premises.
`prove_low_bits` is an application helper, with a success type already
admitted for this request and destination. A separately discovered ID
must first go through explicit checked admission. A failed proposal
cannot implicitly become `Decline`. No new folder error type infects
ordinary arithmetic.

The request lifetime is local to the hook. It is absent from ordinary
instruction calls. Structural admissibility cannot prove the custom rule's
semantics, even for an apparently harmless constant. Respect poison, undef,
freeze, flags, FP mode, exceptions, target facts and the scope of any
assumptions. Give only the applicable hooks to a request. Never allow an
unqualified result substitution to suppress required effects. This spelling
combines [separate compiled policy controls](erasure/trust/client.rs)
and [real downstream evidence](erasure/trust.md). The combined trait and
its failure handling still need a production proof.

| What the caller selects | Who justifies the computation? |
|---|---|
| Default folder or a successful `request.recognized().cancel_zext()` | LLVMKit checks the law against the requested operation and its actual operands. |
| A candidate checked against a specific LLVMKit law | LLVMKit for that law only. A successful check can yield the same private recognized answer. A wrong candidate fails the check. Prefer deriving the answer directly when possible. |
| `request.custom_substitution(value)`, including a new constant | The custom author. Passing structural checks alone never promotes this answer to recognized. |
| `Fold::Decline` or `NoFolder` for an ordinary truncation | The writer emits the requested operation. The callback has no insertion authority. |

Use one custom extension trait by default. Code with access to
`custom_substitution` has the power to choose an incorrect result even
when it usually selects library rules. Delegate only the recognized
surface when that power must be withheld. In either case the writer
admits the same structural facts. Reuse evidence already present.

## Instruction and fallibility contracts

This section is the target signature reference for both ordinary and
scoped calls. It incorporates the [release matrix](publication/matrix.md)
at the review baseline, with the root, name, lookup, provisional ID and
publication decisions above taking precedence. The [method index](publication/methods.md)
maps legacy methods to families. Retain the checked form whenever an
implementation still has a real refusal. A reachable panic blocks that
implementation even if it returns Result.

Apply the following order to a row.

1. Reject a statically ineligible operand or property at compilation.
   Check dynamic inputs once at the first sufficient boundary.
2. Select the most specific admitted result, preserving independent
   type dimensions and stability. A general `Type` is a descriptor.
   Prove integer, vector element, aggregate field, memory access, GEP
   source, parameter or return eligibility for that role. Never promote
   "first class" or "sized" into permission for unrelated roles.
3. Include literal conversion, configuration, folder and name effects,
   publication and every reachable sibling. If the row and shared
   effects are total, return directly. A dynamic operand **already**
   admitted to the exact group has the same result and errors as a static
   one. A remaining uncertainty contributes a specific diagnostic once.
4. Save exact typed IDs or an explicit SSA capture as appropriate.
   Copying an ID does not save placement, access promises or writer
   authority. Preserve the [lifetime rules](#lifetime-of-evidence).

`I<T>`, `F<T>`, `P<S>` and `A<T,S>` denote integer, FP, pointer and
interpreted address families. T includes scalar or precise vector shape
where applicable. `Of<T>` means the concrete associated family for T,
never a common value container. `Mask<T>` preserves lane count and
scalability with i1 elements. `End` means the receiver is consumed,
usually returning unit. A specialized continuation may be inferred.
`R<X>` means a **real** `Result<X, relevant diagnostic>` for the
uncertainty in the last column. A fallible consuming terminator must
return the still-open authority on refusal or leave that same point
revisitable with all prior successes. No implicit retry.

### Shared effects

| Input or operation | Strongest signature | Where a refusal survives |
|---|---|---|
| Compose configuration, properties, selectors, names and helper views | Direct pure builder or projection | A raw alignment, enum, ordering pair, flag conflict or incompatible property set requires admission at selection. A builder's final emission inherits the corresponding row. No generic policy allowing irrelevant flags. |
| Unnamed emit | Direct for rows with established facts | While a writer can observe interruption, printing, revision exhaustion or unproven storage, keep `R<Output>`. [Observed cases](publication/README.md#faults-inside-real-construction). |
| `op_named(..., &str)` | `R<Output>` for an actual insertion | Invalid local name, unrepresentable suffix or exhausted LLVM sequence. Borrow spelling, do not sanitize. A reused value spends no name. A known valid unique admitted binding can be installed directly inside the same private commit. |
| Detailed outcome | Same errors as original operation, `Emission<Of<T>, Inst<Op>>` on success | Inserted carries exact instruction and typed result, reused carries only the typed result. Void and guaranteed writes do not need a reuse variant. |
| Exact host bits or exact-width primitive | Direct `I<T>` or `F<T>` through a sealed conversion | Wrong static width fails compilation. An arbitrary numeral, incompatible encoding, excess bits, rounding policy or caller conversion needs `R` where discovered. No implicit sign extension or truncation. |
| Structural types, pure leaf constants | Direct after exact kind, shape and representability are established | Raw integer width, vector count, address space, illegal element, recursive body or unsupported target needs `R`. Avoid hidden registration and observable half-interning. |
| Aggregate, expression, block-address and global-reference constants | Direct only for fully admitted bounded constructors with total user publication | `R` for element count/type, scalable form, opcode/flags, referenced owner, unresolved/illegal target or remaining user effects. A constant with operands publishes uses, even outside a block. |
| Built-in folding, no-fold mode | Direct reuse, constant, or ordinary insertion in the supported grammar | Genuine unsupported materialization or a still-fallible fold path propagates `R`. Preserve recognized non-direct replacements. Never silently turn an error into a decline. |
| Operation-relative custom folder | Direct for a total choice among bound eligible candidates or decline | `R` for arbitrary candidate admission or a callback returning an error. Recheck only missing ownership, type, availability, stability or role facts. Explicit custom substitutions retain downstream semantic responsibility. [Evidence](publication/commit.md#real-downstream-callbacks). |
| Metadata or debug attachment | Direct only for an already eligible local record and destination | `R` for imported/independent identity, invalid scope, unsupported attachment, bad placement, incompatible metadata or dependent writes outside the closed path. |
| Callback, iterator or notification | Preserve its own return type | Fallible callbacks propagate their errors. Prepare dynamic input before publication. A post-commit error cannot erase a successful operation. Rust cannot promise downstream non-panicking behavior. |

Do not choose a different return type based on whether this invocation
happened to fold. The signature must cover the most demanding reachable
path. A partial static shape retains all known dimensions. An admitted
exact runtime witness carries its identity through loops and repeated
helpers. Two independent dynamic markers do not prove equality.

### Identity and loans

| Public operation | Strongest signature | Remaining evidence |
|---|---|---|
| Create owner, bind fresh scope | `R<ModuleBuilder>` for a new compact owner. Binding an existing owner returns the closure's result. | Tag exhaustion, requested exclusive brand registration or invalid raw configuration. Bind without allocating a fresh escaping owner per visit. [Alternatives](publication/limits.md). |
| Reserve or define a named struct, admit schema/layout | `R<Schema<T>>` from independent descriptions | Exact name, conflicting body, unfinished recursion, sizedness, target and actual layout. Reuse an admitted schema directly. |
| Declare a function, global or global string | `R<TypedId>` on raw requests | Reserved or duplicate exact symbol, name validity, linkage, signature, initializer, section, address space, contained-type count or data layout. No implicit renaming of exact linkage contracts. |
| Define, attach, reopen, resume, position, restore point | `R<Writer>` for an external ID, direct reborrow of a known healthy position | Check owner, function, incarnation, membership, definition status, attachment, insertion and interrupted state. No arbitrary repositioning of the append-only emitter. |
| `params`, `argument`, `emitter`, save a known position, persistent `id` of a permanent result, scoped entry on established point | Direct typed reads and reborrows | Dynamic index or independent restoration can miss. Pure observation cannot create a PHI or spend a revision. |
| `resolve`, `admit`, `match_shape` | `R` on independently supplied identities and relations. Use `Option` for genuine search absence | Foreign/stale IDs, sibling source, insufficient dominance or independently discovered relation. A live local proof is reused. Persistent identity alone grants no permission. |
| Inspect or expose module | Direct immutable loan of a known coherent graph, `R` on independent recovery or demand for completeness | Interrupted owner, missing work or incompatible state. Verification is separate and still fallible. Completing a closed single block needs no redundant finish. |

### Arithmetic

| LLVM instruction | Direct after admission | When the checked form is required |
|---|---|---|
| Add, Sub, Mul | `int_add(x,y) -> I<T>`, likewise subtract and multiply | Unknown equality, width or flag legality. Legal no-wrap promises belong to execution semantics. |
| UDiv, SDiv, URem, SRem | `int_udiv`, `int_sdiv`, `int_urem`, `int_srem -> I<T>` | Same exact shapes. Exactness only on eligible divisions. No runtime nonzero test, sanitization or host trap to implement folding. |
| Shl, LShr, AShr | `int_shl`, `int_lshr`, `int_ashr -> I<T>` | Match amount shape. Overlarge shift follows LLVM semantics. Restrict exact and overflow flags by opcode. |
| And, Or, Xor | `int_and`, `int_or`, `int_xor -> I<T>` | Admit independent shapes and applicable properties such as disjoint OR. Integer negate and complement inherit their underlying operations. |
| FAdd, FSub, FMul, FDiv, FRem | `fp_add`, `fp_sub`, `fp_mul`, `fp_div`, `fp_rem -> F<T>` | Missing FP type equality or incompatible explicit FP policy. Require the precise format and lane relation. |
| FNeg | `fp_neg(x) -> F<T>` | Admit FP eligibility and applicable fast-math flags. |
| ICmp | `int_cmp(pred,x,y)` or pointer comparison → `Mask<T>` | Match eligible shapes and pointer spaces. Null tests inherit pointer admission. |
| FCmp | `fp_cmp(pred,x,y) -> Mask<T>` | Match FP shape and legal predicate family. |
| Freeze | `freeze(x) -> Of<T>` | Admit freeze eligibility. An existing provisional value is not proof of semantic equality under future extensions. |

The same cases cover admitted fixed and scalable vectors. Do not equate
a scalable minimum with a fixed lane count. D10 preserves LLVM poison
and execution preconditions. D17 forbids malformed **structure**.

### Casts

| LLVM instruction | Direct for a proven relation | Otherwise require admission |
|---|---|---|
| Trunc, ZExt, SExt | `trunc::<D>(x)`, `zext`, `sext -> I<D>` with source lanes | Strict direction, equal lanes, integer eligibility, legal flags. A dynamic source still yields the known destination. |
| FPTrunc, FPExt | `fp_trunc::<D>`, `fp_ext -> F<D>` | Legal ordered FP widths, unchanged lanes, properties. |
| FPToUI, FPToSI, UIToFP, SIToFP | Cast to exact destination family | Admit source and destination categories and lane relation. Out-of-range runtime data is a semantic question. |
| PtrToInt, IntToPtr | `ptr_to_int::<D>`, `int_to_ptr::<S>` → corresponding integer or pointer | Address space and supported pointer interpretation, lanes and relevant target constraints. |
| PtrToAddr | `ptr_to_addr(p)` → address-width integer | Need the address width for that space from the admitted layout. |
| BitCast | `bitcast::<D>(x) -> Of<D>` | Legal categories, equal total size and scalability, pointer rules. Equal input and destination may legitimately reuse only where that operation permits. |
| AddrSpaceCast | `addrspace_cast::<S>(p)` → pointer in S | Require distinct spaces and applicable pointer shape. [Same-space defect](production-findings.md) stays open. |

Reject known mismatches at compilation where Rust can express them.
Otherwise establish the exact relation once before the emitter. Do
not recast or narrow a result to recover information just established.

### Selection and projections

| LLVM instruction | Direct for an established contract | Otherwise require admission |
|---|---|---|
| Select | `select(c,x,y) -> Of<T>` | Check exact arm agreement, selectable type and condition. Scalar i1 selects the whole value. A vector mask must agree on lanes and scalability. |
| ExtractValue, InsertValue | `extract_value(r,path) -> Of<Field>`, `insert_value(r,v,path) -> Of<Record>` | Nonempty legal in-range constant path through structs and arrays, matching nested element, exact schema and representable indices. Static selectors compose. Dynamic selectors need one path admission. |
| ExtractElement, InsertElement | `extract_element(v,i) -> Of<E>`, `insert_element(v,e,i) -> Of<Vector>` | Integer scalar index, vector, exact element. Runtime out-of-range behavior follows LLVM. No bounds check on the running program. |
| ShuffleVector | `shuffle_vector(a,b,mask) -> Of<ResultVector>` | Same input shapes, legal constant mask, index domain, output length and scalable mask constraints. Preserve known element independently of dynamic length. A splat helper inherits every constituent effect. |

### Memory

| LLVM instruction | Direct with evidence | Otherwise require admission |
|---|---|---|
| Alloca | `alloca(layout) -> A<T,S>`, `array_alloca(layout,n)` | An arbitrary `alloca::<T>()` is `R` if it can register a schema or discover illegal size, alignment, address space or placement. Admit dynamic count type, specialized inalloca and swifterror constraints. |
| GetElementPtr | `field_gep(p,key)`, `array_gep(p,i)`, `gep(p,path) -> A<Leaf,S>` with correct lanes | Admit source interpretation, sizedness, legal path, constant i32 struct selectors, array/sequence index kinds, vector agreement, operand count and applicable flags. A runtime array index is legal without checking execution-time bounds. No implicit inbounds. |
| Load | `load(p) -> Of<T>` | A raw opaque pointer does not select T. Require explicit admitted interpretation, legal access type, alignment and placement. Validate atomic width, ordering and scope when applicable. |
| Store | `store(v,p) -> ()` | Same address evidence, exact value type and compatible store ordering. No inference of pointee from unrelated pointer provenance. |
| Fence | `fence(order) -> ()` | Only an admitted fence order and synchronization scope. Reject a raw incompatible ordering at admission. |
| AtomicRMW | `atomic_rmw(op,p,v,order) -> Of<T>` | Operation-specific category, target-legal size, matching access, ordering at least monotonic, alignment, scope and applicable flags. |
| AtomicCmpXchg | `cmpxchg(p,old,new,orders) -> Of<CmpXchg<T>>` | Exact matching eligible type, legal success/failure pair, width, scope and alignment. Preserve the aggregate. Explicit projections produce old value or i1. No hidden extraction. |

An address carries an interpretation and structural access evidence.
It cannot prove allocation lifetime, provenance, actual alignment, race
freedom or soundness of a caller's semantic promises. Keep those D10
responsibilities explicit. Volatile and atomic effects cannot disappear
as an ordinary arithmetic fold. [Detailed eligibility](emission/reference.md#atomics).
A typed access helper is direct only when each operation it performs
is direct and no later refusal could strand an unannounced prefix.

### Block contracts

| LLVM instruction | Strongest signature | Where a refusal survives |
|---|---|---|
| Ret | `ret(self,v) -> End`, `ret_void(self) -> End` | Exact function return and eligible point, with any musttail, pad or special return constraints discharged. An independently supplied value or dynamic signature needs admission. No implicit function/module completion. |
| Unreachable | `unreachable(self) -> End` | Direct at an eligible terminator point. Never invented on drop. |
| Br | `br(self,target)`, `cond_br(self,i1,a,b)`, typed `br_call` → `End` for fresh known eligible edges | General edges return `R<End>`. Destination membership, open incoming set, public argument tuple, source availability, repeated destination agreement, delta capacity and automatic demand must hold together. A typed tuple alone proves only part. |
| Switch | `switch(self,key,default,cases) -> R<End>` for a runtime list | Check exact integer width, constant case uniqueness, destination contracts, count and repeated-edge consistency. A statically closed, distinct and eligible set can be direct. Incremental case addition can refuse one addition while preserving earlier ones. |
| IndirectBr | `indirect_br(self,address,targets) -> R<End>` for discovered labels | Eligible pointer and address-taken destinations as applicable, function, counts and all edge obligations. A fully certified finite group removes those checks. Execution must choose a listed destination. |
| PHI | `params() -> Tuple` directly for a typed declared block. General explicit creation or `add_incoming` → `R` | Admit placement, legal exact type, membership, multiplicity, equal repeated-source identity, source-edge availability, representability and open input set. A statically tied fresh edge can install its contribution directly. |

An unnamed empty block on an eligible ordinary function can be direct.
A dynamic signature, pending registration, special entry restrictions or
a local name retains `R` on block creation. Bind the typed declaration,
parameter PHIs and any attached SSA membership together. Preserve those
PHIs through construction. Simplify automatic definitions independently
and only substitute uses on established evidence. Branch arguments never
include private PHIs. [Mixed evidence](mixed/decision.md).

For llvmorg-22.1.4 derive the User limit from
`Value::NumUserOperandsBits` and `User::setNumHungOffUseOperands`.
Treat that as a release representation constraint, distinct from a
host layout or a LangRef type rule. Count PHI
occurrences even when destinations coincide. A switch counts condition,
default and each case destination. Its case constants have separate
storage in this release. See `SwitchInst::init`, `SwitchInst::addCase`,
`SwitchInst::getNumCases` and `CaseHandleImpl::getCaseValue` in the
pinned IR sources. Indirectbr reserves one operand for the address. See
[HungOffOperands](../../../../crates/llvmkit-ir/src/instr_types.rs)
and [provenance](publication/UPSTREAM.md).

### SSA construction

| SSA operation | Strongest signature | Reason |
|---|---|---|
| Attach or claim | `R<Attached>` on independent request, direct on fresh exclusive authority | Duplicate authors, wrong function or lost authority. No second claim before the first block. The graph owns the claim, even after forget. |
| Declare variable | Direct typed key for an admitted unnamed declaration and explicit initialization rule | Unadmitted type, name, policy or fixed counter remains fallible. Private generated names must not introduce a late suffix failure. Use unnamed private PHIs by contract or resolve naming at first commitment. |
| Define, read established local, retain | Direct `assign(var,x)`, established local projection and `retain(x)` on an admitted attached receiver | Bind the variable, local source and owner first. Retention is distinct from exporting a provisional LLVM ID. |
| New automatic `read(var)`, merge, incoming edge | `R<Of<T>>` or `R<End>` as appropriate | New demand can require a PHI elsewhere. Check capacity when the dependency is created. Reject an already impossible strict definition. A still-open predecessor list may be legitimately incomplete. [Transitive counterexample](publication/README.md#why-local-phi-checks-are-insufficient). |
| Seal predecessors | `R` for discovery, direct for a closed proven case | Only now might a missing strict input, unseeded cycle, incompatible predecessor set or incomplete source become knowable. Reject before closing an impossible set. Preserve prior independent successes. Prohibit deferring an already provable capacity or naming failure to sealing. |
| Simplify automatically | Internal direct rewrite only after closed proof | If not proven, retain the legal PHI. Update every registered use, retained representative, availability evidence and affected dependents coherently. A declined optimization cannot erase an outstanding verification obligation. |
| Switch function, visit or resume | Direct reborrow of admitted active state. `R` at independent reentry | Preserve unrelated function-local evidence. Owner, function, live point, current attachment and coherence are prerequisites. Visitation must not consume a fresh persistent ordinal. |
| Complete function | No separate finish for a statically closed grammar. `R` if completion is requested for discovered work | Open blocks, pending incoming work or unresolved strict reads. Do not equate termination, sealing, SSA completion and independent verification. |

### Calls and special control

| LLVM instruction | Strongest signature | Where a refusal survives |
|---|---|---|
| Call | `call(callee,args) -> Of<R>` or unit on a fully admitted ordinary call | `R` for discovered callee, signature, intrinsic restrictions, fixed or variadic inputs, operand counts, ABI, attributes, calling convention, tail legality, bundles and assembly constraints. An opaque pointer alone supplies no callable schema. |
| Invoke | `invoke(self,callee,args,normal,unwind) -> R<End>` for discovered destinations | Call rules and both edges, legal normal/unwind split and pad environment. Supply result only where the normal edge makes it available. Direct only on a specialized fully closed capability. |
| CallBr | `call_br(self,asm,args,next,labels) -> R<End>` in the general case | Eligible asm-goto contract, label constraints, successor legality, distinctness where required and count. Restrict results by actual outgoing-edge rules. |
| VAArg | `va_arg(list,layout) -> Of<T>` after eligibility | Type, list address, context and ABI admission. Runtime list validity is a caller obligation. |
| LandingPad | `landing_pad(clauses) -> R<Of<Exception>>` | First eligible non-PHI position, compatible personality, exception type, cleanup or legal clauses and count. Direct only when all are established. |
| Resume | `resume(self,exception) -> End` on an eligible exceptional receiver | Dynamic personality, handler relationship, exception type or placement needs checking. |
| CatchSwitch | `catch_switch(self,parent,handlers,unwind) -> R<End>` | Parent, placement, nonempty handlers, count including unwind form, destinations and ancestry. Bind handler token to its role. |
| CatchPad, CleanupPad | `catch_pad`, `cleanup_pad -> PadToken` with fully bound role | `R` for unknown parent, ancestry, placement or arguments. No universal token-as-value escape hatch. |
| CatchRet, CleanupRet | `catch_ret`, `cleanup_ret -> End` only with legal pad exit and edge capability | Otherwise `R` for association, unwind-to-caller form, target and incoming obligations. |

Count callee and fixed control operands (one for call, three for invoke,
two plus indirect destinations for callbr), arguments and all bundle
inputs. Check descriptor storage separately, even for empty bundles.
Function-contained types have a separate unsigned count including the
return. [Production accounting](../../../../crates/llvmkit-ir/src/instr_types.rs)
and [diagnostics](../../../../crates/llvmkit-ir/src/error.rs).
A musttail call constrains the following return. Bind the required
continuation when choosing musttail. A normal call must not inherit that
restriction.

### Excluded surface

| LLVM instruction | Recommendation | Reason |
|---|---|---|
| UserOp1, UserOp2 | No emitter | Internal placeholders. |

Current erased helpers migrate to typed operation families and classified
observations. Intrinsic-specific design remains deferred. No independent
public `Value` or universally resolvable key is introduced. Existing
dynamic or named suffixes in the [method index](publication/methods.md) describe today's source.
They do not require a separate proposed variant for every combination.

### Additional admission and property rules

* Use `Width<N>` for literal arbitrary widths and one invariant exact
  runtime binding for independently discovered equal shapes. Retain
  known vector element, length and scalable form independently.
  Reject wrong static casts through sealed relations or const evaluation
  on instantiation. An imported unknown relationship requires a precise
  runtime test. Test both type-check and code-generation diagnostics.
* `int_neg` and `int_not` use subtraction from zero and XOR with all ones.
  Preserve the selected LLVM entry point for folding. Distinguish
  integer compare predicates from FP predicates. Restrict no-wrap,
  exact, disjoint, same-sign, FP and GEP promises to their actual domains.
  Do not default-enable promises, fuse operations or silently choose
  signedness. Preserve distinct freeze operations where required.
* **Masks.** Repeated-mask description is direct. Check interleave lane
  representability before traversal. Zero dimensions produce an empty
  description. For positive dimensions the last index is product minus
  one. Compute the full product in a sufficient domain. Admit a
  contiguous allocation separately by element count and byte layout.
  Streaming avoids that allocation but still needs LLVM operand limits.
  See [PF-1 and PF-2](panic-freedom/capacity.md).
* Distinguish memory type interpretation from address identity. A typed
  address may store independently stable schema, space and alignment
  evidence. An address reconstructed from an independent pointer must
  reacquire missing interpretation and access facts. Preserve typed
  nested path output even when an array subscript is dynamic.
* Atomic loads admit unordered, monotonic, acquire or sequentially
  consistent. Stores admit unordered, monotonic, release or sequentially
  consistent. Fences admit acquire, release, acquire-release or sequentially
  consistent. Compare-exchange success is at least monotonic. Failure is
  monotonic, acquire or sequentially consistent. Check LLVM's ordering
  domains, size, scope, placement and type restrictions independently.
  Use typed RMW operations, including the release-specific FP/vector
  subset, with explicit weak and volatile settings where applicable.
* Bind calling convention, ABI attributes, fixed arguments, result,
  variadic tail, operand bundles and target-specific constraints to the
  actual callable. An indirect pointer needs an explicit signature.
  A declared recursive callee can be used before its body exists.
  Include special placement and continuation constraints before selecting
  directness. A declaration lookup never silently changes its prototype.
  Keep token and exception roles distinct.

[Release property evidence](emission/reference.md) ·
[Upstream folder correspondence](erasure/fold-coverage.md) ·
[Typed result projections](erasure/results.md).

## Decision audit

Use the [repository instructions](../../../../AGENTS.md) for
current obligations and the [implementation checklist](../../ownership-implementation.md)
for delivery status. The [approved M6 design](../../semantic-instructions.md)
supplies the underlying semantic instruction model. This proposal resolves
the following conflicts in the research record. Older experiments retain
their original source, counterexamples and scope.

| Earlier reading or competing proposal | Disposition in this specification |
|---|---|
| [Earlier handles](erasure/migration.md) included universal IDs and broad projections. | Treat these as migration context. Follow published D3, D4, D6 and D7 even when production still differs. Retain owned, closure-free entry for wrappers and typed, lifetime-free storage. See the [migration matrix](erasure/migration.md). |
| [Erasure after classification](../../classified-instruction-operands.md) or one broad value hidden behind a public trait | Withdrawn by D3. Use a typed role, an occurrence or an equality-only key. A general `Type` is descriptive. It confers no operation permission. |
| [The same marker](decisions.md#exact-operand-relationships) suffices for a binary operation. | Only an exact marker or a binding to the same runtime shape suffices. Apply the [family result rules](erasure/results.md) to the [instruction inventory](emission/reference.md), including masked and partial shapes. |
| [One thread claim](emission/refine/recommendation.md), a brand per expansion site, or a guard per function | The [independent-root study](emission/refine/roots/recommendation.md) supersedes these as prerequisites. Bind live operands locally, admit stored IDs where necessary, preserve D7 brand separation. The named uniqueness service is optional. Independent creation issues a checked persistent owner tag. |
| [Jobs, growing continuation types or obligatory finish](validity/construction/README.md) | Keep the consuming transition and owner accounting. A closed grammar may return its parent directly. Dynamic completion still requires actual evidence. Keep helper parameters independent of the continuation. |
| [Repeated signatures and declaration refinement](emission/refine/signatures.md) | Supply the signature once. A typed declaration carries it through definition and direct calls. Only an independently discovered declaration needs matching. A Rust function type alone cannot encode every LLVM ABI attribute. |
| [Folder supplies a result or declines](decisions.md#folder-contract) | The [trust decision](erasure/trust.md) splits positive answers by responsibility. Preserve previous non-operand results, constants and hook-specific recipes. Structural refusal, semantic decline and interruption are three different events. |
| [One generated operation description](erasure/operation-authority.md) could guarantee correctness. | Use shared family rules, private mechanical wiring and handwritten methods. Derive occurrences from stored operands. Keep an independent expected route and semantic oracle. D5 grants one registration path even when D8 recomputes expectations. |
| [Earlier direct signatures](emission/refine/effects.md) imply effects are solved. | They are targets. Prove totality for **each** applicable folder, literal, property, name, layout and publication path. Preserve the refusal boundary for every outstanding effect. |
| [Module admission](decisions.md#module-admission) could replace D8, or verification could guarantee defined execution. | D17 constrains completed builder output. D8 governs access based on checks actually run. D10 preserves guest semantics, including poison and UB. None entails the other two. |
| [Earlier naming and root alternatives](publication/decision.md) | Compact owner issuance may fail at creation. Unnamed admitted arithmetic stays direct. Check local names only for actual insertion. No NUL substitution, truncation or hidden repair. |
| [Pending completion can discover a new contradiction](publication/README.md) | Admit all consequences at the first sufficient fact, including demand propagation. An unfinished valid prefix remains resumable. |
| [Simplify all redundant PHIs](mixed/README.md) or clone construction bookkeeping with application state | Preserve the declared prefix and simplify eligible uses and private automatic PHIs. One exclusive component per function, graph-owned closure and independent application snapshots. |
| [Historical panic exceptions](panic-freedom/contracts.md) for stale lookup and internal impossibility | Retired under D18. Expose checked resolution and genuine optional lookup. Encode impossible states structurally. A Rust panic and an LLVM unreachable terminator are different events. |
| [Lifting examples](erasure/mergen.md) prescribe the library's application model. | They exercise persistent typed state. A [source frontend](erasure/examples/frontend.rs) uses the same primitives. Keep application semantics and policy downstream. |

**Compatibility.** Follow the [revision policy](decisions.md#llvm-compatibility).
LLVMKit is pure Rust. Use upstream behaviour for the specified LLVM
revision and document deliberate Rust defaults separately. A builder
convenience must never change imported IR. Advancing to a pinned main
revision requires reconciling its instructions, properties and verifier
rules first. There is no requirement to keep old Rust signatures.

## Composition review

**Verdict.** Retain the approved direction. The experiments establish
local properties. The transition from one proof to the next still has
failure modes. In particular, proving the right type at emission cannot
establish that a replacement is valid under every permitted future append.
These are review counterexamples and proposed acceptance conditions unless
a linked experiment says otherwise.

### 1. A fold can outlive its premise

```text
first edge   ── 42 ──▶ p = phi i32 ──▶ add(p, 1)
late edge    ── 43 ──▶

If the first visit replaced the add with 43
  path via first edge   needs 43   ✓
  path via late edge    needs 44   ✗
```

This is a hypothetical inference-based rule. It is not a claim about
LLVM's ordinary constant folder. The PHI, the replacement and its use
can all remain well typed. Invalidating an analysis cannot restore the
eliminated add. Even sealing the current block's predecessors might leave
a premise about an upstream PHI open.

**Approved requirement.** An irreversible replacement must hold for every
extension the owner still permits. Expose a recognized rewrite only with
sufficiently stable premises. Otherwise retain the original instruction
or require the missing condition first. A custom author owes the same
refinement over those extensions. The library still enforces the structural
premises, including availability under growth. Keep current observations
available for consumers who understand their limits. An observed constant
result and an inference over open inputs have different lifetimes.
[Observation study](decisions.md#observation-during-construction) ·
[Late paths](decisions.md#availability-while-adding-paths).

### 2. Two valid admissions can be incompatible

Open A and B of the same Rust type. Resolve x in A and y in B. Both
lookups succeed. Their pair has no common point. Even within A, two
functions with the same signature have different parameters. A stored
pair proves its exact relationship only for those endpoints. A visit must
bind them to the destination before exposing local operands. A callback
must not return a different function's completion to the current parent.

Test simultaneous, nested and consecutive bodies, including swapping
same-typed referents and retaining an old local after termination.
A constructor in the same privacy domain can still mislabel a raw slot.
Restrict issuance to the actual row and test deliberately corrupted
issuers independently. The [failed scope](validity/construction/chain.md#a-failed-scoped-design),
[internal replacement test](decisions.md#internal-acceptance-test) and
[point controls](emission/refine/roots/README.md) establish different
parts of this obligation. No single one proves all three.

### 3. Successful return can leave real work

Compare two runs that execute the same `ret` on arm A. In one run arm B
was already closed. In the other its writer was forgotten. An unchanged
borrowed parent has the same Rust type in both runs. Retain the real
open state and allow recovery. The same issue arises with a required
definition, a pending incoming value or a switch still admitting cases.
A late switch case must use evidence at the **original source edge**,
even when the current writer is elsewhere. Check every parallel occurrence
and reject contradictions before committing a batch.

A provisional SSA placeholder that can disappear during sealing cannot
also be a promised permanent definition. Preserve deliberately published
PHIs. For automatic SSA prefer a local operand with optional explicit
SSA retention. Never redirect an ordinary ID. Do not infer permanent
identity from a local seal. The [recommendation](growth/lineage/README.md#recommendation)
defines the conditions for extracting an exact key.
[Repeated destinations](decisions.md#repeated-destinations) ·
[Existing PHI retirement](README.md#incoming-values-and-the-lifetime-of-a-phi).

### 4. A single instruction can involve several writes

Imagine interning a constant expression that records an operand use,
then failing to reserve an instruction name. There may be no instruction,
yet the reverse graph has changed. Distinguish inert storage preparation
from observable publication. Prepare the dependent change together, or
make a separately committed effect explicit. Test refusal, unwind and
reentry before and after the first visible write. Compare actual reverse
uses, names, open blocks and invalidations as well as printed IR.

Separately, a visit can successfully emit three instructions and then
return an application error. It can even terminate before that error.
The owner retains the accepted prefix. The application must reconcile its
own saved state with that prefix before retrying. Do not promise rollback
of arbitrary downstream state. [Publication study](validity/construction/publication.md)
· [Reopen controls](emission/refine/roots/examples/reopen.rs).

### 5. Recognized answers need request identity

Two different truncations can return i8 in the same block. A recognized
answer for the first must not be replayable at the second, even if both
would accept the same custom value structurally. Bind private answers
to the actual request through a fresh invariant domain or an equivalent
sealed invocation. A shared request lifetime chosen by the caller is
insufficient. Test nested hooks, candidate exchange and invalid attempts
to relabel custom answers. Test the chosen opcode and the resulting
computation against independent expectations. A private forwarding
check cannot detect a consistently wrong table.

For the ordinary hook, accept only eligible local candidates. A policy
consulting external IDs must explicitly handle failed admission before
answering. It can deliberately choose to decline. The library cannot
silently reinterpret an invalid answer as a decline. If a policy must
propagate that error to the builder's caller, it needs an explicitly
fallible boundary. The combined interface has yet to demonstrate this
case without burdening the default path. [Policy experiments](erasure/trust.md#who-stands-behind-a-fold).

### 6. A typed projection can still smuggle the wrong fact

Field selection needs invariant nominal identity through nested paths,
arrays, storage and reentry. A packed field may carry weaker alignment
than its element type. A physically identical imported structure needs
explicit binding. Carry the genuine layout, nominal interpretation and
access promises independently. Repeat the test after ending the loan.
[Schema tests](decisions.md#linked-schema-observations) ·
[Record experiment](emission/refine/records.md).

Audit the entire public projection chain in a downstream crate, including
inferred associated types and blanket conversions. A role that lets the
caller reconstruct any value from a comparison key defeats D3. Conversely,
a deferred heterogeneous replacement table needs more than keys. Preserve
both typed endpoints and their relationship in an owner-managed entry.
The [generic traversal controls](erasure/graph.md) do not establish this
[harder editing case](erasure/recommendation.md#where-the-hypothesis-meets-a-real-limit).

## Production defect register

**Open at the review baseline.** The [reproducer ledger](production-findings.md)
links each result to its original setup. Keep each ID until the production
fix, pre-fix failure, neighbouring positive cases and independent regression
are recorded together. Invert pinning tests when fixing the defect.
A compensating check in a prototype closes none of these.

| ID | Observed behavior | Acceptance condition for closing |
|---|---|---|
| OWN-1 | [DemandedBits](erasure/identity.md#two-actual-wrong-answers) answered 32-bit and live for a foreign dead i64 with colliding brand and slot. | Both scalar queries reject before any index, including sparse absence. Local answers remain 64-bit and dead. Retain the checked occurrence path. |
| CAST-1 | [Same-space addrspacecast](erasure/casts.md#production-contradiction-to-fix-first) AS3 → AS3 passed construction and native verification. LLVM rejected it. | Reject static contradictions at compile time where expressible, dynamic ones before emission, and malformed imports independently in verification. Keep AS3 → AS5 legal. |
| SSA-1 | A [stale clone](growth/README.md#a-stale-state-can-still-publish-an-edge) added an edge after simplification. Verified execution gave 42 instead of 43. | Every writer consults authoritative closure before mutation, including switch and resumed paths. Cloneable application forks still work. Check execution and internal state. |
| SSA-2 | [Two first attachments](mixed/README.md#two-first-writers-and-heterogeneous-arguments) could claim the same empty function. Local completion hid an unterminated block. Native verification detected MissingTerminator. | Claim exclusively before the first block. Re-entry recovers only the original component. Completion checks graph-wide outstanding work after loss of a loan. |
| EDGE-1 | [Typed br_call](growth/lineage/paths/examples/manual.rs) accepted a sibling definition as incoming. Native verification caught UseBeforeDef. LLVM rejected the graph. | Check at the actual source before publishing any branch, PHI incoming or reverse use. Preserve same-source and dominating arguments. |
| PF-1 | [create_replicated_mask](panic-freedom/capacity.md) with two u32 maxima panicked computing Vec capacity before allocation. | Preserve lazy repetition including zero, check host count and layout separately on materialization. |
| PF-2 | [create_interleave_mask](panic-freedom/capacity.md) panicked on the same input before its documented lane error. | Check the last lane first. Accept a length of 2³² where the last lane is u32::MAX. Reject the next unrepresentable lane. Separately test byte limits. |

**Separate obligations.** The [late SSA capacity refusal](publication/README.md#a-deferred-failure-at-sealing)
uses a reduced bound. It demonstrates a timing flaw, without reproducing
the full-size failure. Charge demand and edge at their first intersection.
The [historical Unknown availability route](erasure/fold-coverage.md)
cannot justify a direct replacement. Recheck schema variance and
function configuration under current compiler settings as described
below. Treat each [lint finding](panic-freedom/enforcement.md) separately.
Neither an unreviewed route nor a diagnostic belongs in the confirmed
defect count without a reachable failure argument.

## Evidence and limits

### Provenance and strength of evidence

Read each study at its recorded revision with its own tools and controls.
The identifiers below are repository checkpoints. Follow the links for
commands and local upstream attribution. The present consolidation
reviews prior results. It changes no experimental or production code.

| Study and checkpoint | What to reuse | Limit |
|---|---|---|
| [Result issuer and trust](erasure/trust.md) `eeb43625`, [first combined criteria](growth/README.md) following `31f5d754` | Compiler rejection of exchanged requests, independently observed dispatch, stale fold counterexamples and the billing program | Shared checks can agree on the wrong operation. A verified program can compute the wrong result. |
| [Definition lineage](growth/lineage/README.md) `f3dce339`, [paths](growth/lineage/paths/README.md) `8d8d7715` | Explicit retention, permanent ID recovery, stale snapshot controls and use-specific admission | Construction history ends at closure. These trials do not justify retaining redirects across arbitrary edits. |
| [Scheduling](functions/README.md) `f7ede016`, [positions](positions/README.md) `9247ef3b`, [mixed PHIs](mixed/README.md) `bc72da1c` | Simultaneous local authority, counters against revalidation, repeated destinations, stable declared parameters and cascading simplification | Check both physical occurrences and semantics. Parallel mutation and production storage costs remain outside the results. |
| [Publication](publication/README.md) `23ae5804` | Effect inventory, reduced-limit failure, interruption and compiler controls | A fallible predecessor check alone misses a later demand. The kernel uses different storage from production. |
| [Panic study](panic-freedom/README.md) `036b399c` | Production profiles and independent closed writer, adverse child processes, LSP, guard traces and mask controls | Selected instantiations and bounded histories. No full-library proof, portability guarantee or performance acceptance. |

**Why the old four references matter.** The [source trace](panic-freedom/origins.md)
attributes two to std B-tree child heights on insertion and root split,
one to equal slice lengths during edge movement and one to a second
unwind in rollback cleanup. Splitting is reachable. Under the recorded
private key, allocator and tree contracts a split preserves height and
equal copy lengths. The cleanup guard needs two unwinds. The original
filter missed six other direct sites and paths through rollback. Carry
the exact versioned arguments, never a four-symbol allowlist.

**What actually ran.** The [real integration](panic-freedom/contracts.md)
used the existing library in checked debug and optimized profiles,
including opt-level 1. Separately the [closed i32 writer](panic-freedom/design.md)
prepared storage and installed inline links without rollback. Its
optimized publish body had no calls in the inspected build. Preparation,
debug guards and teardown still require review. The harness compared
forward and reverse occurrences, refusal, interruption, migration,
forgetting and repeated reads. It verified and executed raw and optimized
IR with LLVM 22.1.4, enumerated bounded histories and exercised teardown
of a long chain on a small stack. A long chain does not exercise deeply
nested recursive types. Private diagnostic addresses in a model confer
no production identity. The scan on resume, directory size, literal
coverage and temporary observer maps rule out adopting that storage
unchanged.

The [mask alternative](panic-freedom/capacity.md) compared both families
through dimensions 0–32 in both profiles and checked extreme requests
without making enormous allocations. Two u32 factors fit exactly in
u64. A repeated description needs no host-sized count. Interleave
checks the last nonempty lane. A contiguous Vec adds an independent
element and Layout constraint. Saturating a size loses the requested
semantics. The selected lint checks missed both actual failures.

### Replayed during consolidation

**Historical replay of the first consolidation.** These are archived
measurements from the earlier study, distinct from the D18 review.

Use the production and experiment sources at `358ef656`. During this
review the sources were unchanged through `3c62400e`. Inspect the file
list with `git diff --name-only 358ef656..3c62400e`. Run from this
document's directory using the [lab setup](erasure/rules.md#reproduce-this-series).
Use Rust, Cargo and rust-analyzer 1.96.0. Set `LLVM_SOURCE` to the
`llvm` directory of the llvmorg-22.1.4 source tree. Put the matching
`llvm-as`, `opt` and `verify-uselistorder` on PATH or set `LLVM_AS`,
`LLVM_OPT` and `LLVM_USELISTORDER`. Run sequentially.

```sh
set -e
(cd emission/refine && python3 check.py 1.96.0)
(cd emission/refine/roots && python3 check.py 1.96.0 && python3 check.py 1.96.0 --no-macro)
(cd erasure && python3 check.py 1.96.0 && python3 rules_exact.py)
(cd erasure/catalog && python3 relationships.py && python3 structural.py "$LLVM_SOURCE")
(cd erasure/trust && python3 folder.py && python3 dispatch.py)
(cd erasure && python3 trust/replay.py "$LLVM_SOURCE")
(cd erasure && python3 trust/production_lsp.py)
```

These drivers passed their **expected outcomes**, including deliberately
accepted bad examples. Counts below are per driver as printed by those
commands. The suites overlap. They do not measure production coverage.

| Check | Observed result and limit |
|---|---|
| [Emission](emission/refine/README.md) and [roots](emission/refine/roots/README.md) | 44 expected compiler rejections in emission, 31 in roots and 25 in its macro-free configuration. Weak pinned and separately admitted examples compiled. The stronger callers built IR accepted by LLVM. The roots model uses allocation identity and a limited append-only grammar. It does not settle production ID representation, transfer across threads or general dominance. |
| [Erasure](erasure/README.md) and [exact groups](erasure/rules.md) | 53 lines beginning with `rejected ` from the erasure driver. The exact-group controls rejected cross-group use even at the same width. Corrupting an issuer still compiled and reached production's operand mismatch check. Removing that check in the real path requires stronger evidence. |
| [Vector relations](erasure/catalog/relationships.md) | Fixed and scalable examples and wrong same-type alternatives verified. Optimizing the concrete fixed-vector cases yielded 1 and 2. A deliberately broken fixed/scalable admission compiled and failed an independent assertion. |
| [Structural roles](erasure/catalog/structure.md) | Use-list order checks succeeded for the archived fixtures. LLVM rejected missing PHI entries, differing definitions for one predecessor and duplicate case keys. The Rust controls detected role, ordinal and multiplicity faults. |
| [Policy and dispatch](erasure/trust.md) | The compiler rejected request exchange in the separate models. A defective recognizer and a coupled routing fault survived shared checks. Independent callers detected them. Interchanging both add and subtract even preserved the final simplification in the selected regression. Check dispatch separately. |
| [Real downstream replacement](erasure/trust.md#a-real-custom-folder-can-change-the-answer) | Correct inverse gave 0 wrong answers in 4. Substituting an unrelated same-typed parameter gave 2 wrong in 4. Both outputs verified. The FP controls retained maytrap and strict operations. LLVMKit must never rely on a custom author's mathematics for Rust safety or graph integrity. |
| [Production LSP](erasure/trust/production_lsp.py) | rust-analyzer navigated to the cast hook and add forwarder, reported 19 folder implementations including tests and 29 references to `checked_folded_value`. Hover showed separate `opcode` and `kind_ctor` inputs to `int_binop_outcome`. Treat navigation as a guide given watcher and dependency-cycle warnings. |

### What earlier evidence covers

* [Published doctrine examples](../../../type-safety-vs-llvm.md),
  [initial construction review](../../m6c-construction-safety.md) and
  [current M6 record](../../m6-in-progress.md) explain the intended
  migration. Check source alongside the prose. For example, at `358ef656`,
  `git grep -n 'pub fn dynamic<' 358ef656 -- :/crates/llvmkit-ir/src/module.rs`
  shows an exhaustion result despite the older description of infallible
  dynamic creation in AGENTS.md. Keep the actual resource boundary.
* [Nominal schema variance](review.md#the-bug-to-address-first) and
  [function configuration at fc1573be](validity/functions.md) need
  rechecking before relying on typed paths or a completeness claim.
  The reported field panic used conflicting implementations with a lint
  allowance. The warnings-denied case changed nominal identity alone.
  The function study covers invalid attributes, calling convention,
  linkage and body requirements. These are historical findings with
  their own reproduction steps.
* [Issuance and failure injection](erasure/issuer.md#final-reproduction)
  and [publication](validity/construction/publication.md) cover particular
  corrupted issuers, interruptions and candidate write sites. Use the
  [verifier inventory](validity/construction/predicates.md) to track the
  supported grammar. A diagnostic name can represent several rules. A
  lexical site can represent many operations. Neither inventory proves
  D17 or panic freedom.
* [Root editor trials](emission/refine/roots/editor.md) and
  [forwarding navigation](erasure/trust.md#catching-a-handwritten-method-that-picks-the-wrong-operation)
  concern their respective external callers. A borrowed visit could
  still suggest an unusable consuming method. Some diagnostics land on
  a macro. Recheck completions and errors on the combined surface.
* [Research provenance](erasure/UPSTREAM.md) and the [production registry](../../../../UPSTREAM.md)
  distinguish LLVM expectations from LLVMKit-specific controls. Keep the
  [release versus main instruction comparison](erasure/operation-authority.md)
  and [folding differences](erasure/fold-coverage.md) tied to main
  `37a0e59ee72492276934be3e9fa1963fff570b6f`. The function study
  separately cites `6b183252e51db61157d57eaac45f970cb4884942`. The
  executable LLVM checks here used 22.1.4. No behaviour of today's moving
  main was inferred from them.

The replay reused existing fixtures. It did not run workspace-wide CI,
type-check the combined sketches or implement the proposed API.

## Before implementation

### Migration order and exit conditions

**Approval boundary.** Obtain final approval of this proposal before
production work. The order below defines dependencies within M6.
Each step needs a small independently reviewable change, its evidence
and the applicable [gates](#ci-acceptance-gates). No phase grants
permission to start M7.

1. **Freeze the baseline.** Read [AGENTS.md](../../../../AGENTS.md),
   [M6 status](../../ownership-implementation.md) and this file. Pin the
   actual base, toolchain, dependencies, targets and upstream revision.
   Use rust-analyzer definitions, references, implementations, hover
   and external callers to trace each affected root through storage,
   verification, errors and destruction. Inventory existing D18 routes
   and protect the [defect reproducers](#production-defect-register).
   Exit with repeatable pre-change results and attributable fixtures.
2. **Close unsafe assumptions in the current surface.** Address the
   register in isolated changes. Start with PF-1/PF-2 and owner admission.
   Fix cast and edge construction together with independent negative
   verification. Prevent stale and duplicate attachments across *all*
   writers before allowing dependent simplification. Do not repair
   accepted bad requests after publication. If a fix depends on the next
   step, keep the affected API blocked until its regression passes.
3. **Establish the ownership boundary.** Migrate module, view, typed IDs,
   schema, analysis and function admissions. Seal issuers, eliminate
   universal escapes, prove invariance and test moves, clones, stale reuse
   and exhaustion. Establish authoritative closure and position evidence
   before granting writers. Use the [migration map](erasure/migration.md)
   to port callers. No compatibility path can bypass a new restriction.
4. **Build one vertical slice.** In the existing Rust counterparts for
   IRBuilder, instructions, constants, types, names, use lists and module
   state, implement ordinary and scoped integer add, return, literal
   interning and recognized/custom folding. Demonstrate total preparation,
   efficient indexed resume, closed installation and independent verifier
   and printer output. Include named refusal and interruption. Keep the
   legacy interruption barrier on unconverted paths. Do not infer direct
   issuance for another family from this slice.
5. **Expand by family.** Use the [contract tables](#instruction-and-fallibility-contracts).
   Port builder, properties, roles, observations, issuer, folder, forward
   and reverse registration and independent checks together. Include
   callable and ABI protocols, attributes, atomic domains, projections,
   quantities, tuple limits, metadata and exceptional control. Record
   unsupported combinations explicitly. Reconcile imports, alternate
   writers and native verifier predicates before claiming coverage.
6. **Prove composition at M6 boundaries.** Run the exercise below against
   the actual implementation for the M6 scope defined below. Finish the
   independent M6 requirements for analysis preservation and recoverable
   pipelines in their own workstream. Preserve the existing D8 verifier
   route throughout.
7. **Separate future decision.** Only after verified M6 exit and further
   authorization may M7 implement the remaining persistent SSA and
   cross-edit integration work. Neither this proposal nor a successful
   subset demonstrates a verifier-free grade. Replacing verification
   requires independent coverage of every existing admission obligation
   and a new explicit decision.

### Milestone boundaries

**M6 production gate.** Require the following exercise on one external
caller for the construction surface, including owned exact LLVM IDs,
ordinary resumption, declaration and parameter identity, source-specific
availability, function scheduling, and every already supported SSA writer.
Require exclusive attachment, graph-owned closure, visibility of incomplete
work, correct mixed incoming occurrences, protection of public parameters
and the stale-clone and duplicate-attachment regressions. Check automatic
simplification and dependent uses through the graph even if the caller
cannot yet retain a private read. A writer may never expose an exact ID
that silently redirects. These safety conditions cannot wait for M7.

**M7 integration gate.** In step 6 below, the additional *caller-held SSA
definition* surviving simplification, forwarding across visits, settling
into an exact ID and the broader persistent SSA state migration belong
to M7. Include cross-edit dependency validation and persistent SSA
relationships then. Keep these cases named and pending at M6. Replay
the [lineage controls](growth/lineage/README.md) as design evidence only.
Require the whole exercise in production for M7. If any earlier change
exposes a capability from this set, its full tests become due with that
change. Do not start a parallel production SSA implementation to clear M6.

### Proposed acceptance exercise

The [billing study](growth/README.md) runs a bounded version of this
exercise on production LLVMKit with experimental adapters. Its
[remaining limitations](growth/README.md#remaining-limitations)
keep the full production criteria below open.

Apply the [milestone boundaries](#milestone-boundaries) to this final
integration scenario. Use **one external caller and one authoritative graph per owner**. Combine
the archived [peer library](emission/refine/roots/boundary.md),
[stored pair](emission/refine/roots/relation.md), [record paths](emission/refine/records.md)
and [replacement controls](erasure/trust.md). This is an LLVMKit-specific
integration criterion. The separate experiments above do not establish it.

1. Open independent owners with coincident Rust types. Declare a function,
   build its body ordinarily and run a scoped helper while the other owner
   is live. Attempt both a cross-owner and a same-owner cross-function
   substitution. Require rejection before any affected graph write.
2. Establish exact runtime equality once. Use the matched values in a
   helper loop. Store the endpoints, move the session and resume under
   fresh authority. Reacquire placement where needed. Retain width and
   the relationship to the original endpoints. Replace one endpoint and
   require a fresh equality premise.
3. Use a typed array and nested field path. Exercise a recognized inverse,
   explicit custom reuse and normal insertion on separate requests.
   Observe actual result identities, instruction presence, names, ordered
   operands and reverse multiplicity. Include an intentionally incorrect
   same-type answer. Use independent semantic expectations to catch it.
4. Repeat with unfinished incoming edges. Check that the [late input](#1-a-fold-can-outlive-its-premise)
   cannot invalidate an already chosen recognized replacement. Lose a
   writer, reopen the recorded prefix and test refusal and interruption
   around publication. Demonstrate that success on one body cannot grant
   verified access to an incomplete sibling.
5. Check the same compiled callers through both interfaces. Compare
   original upstream expectations, requested dispatch, actual computed
   results and independently verified IR separately. Inspect compiler
   rejections, hover, completions and navigation. Record the supported
   grammar, unsupported cases, runtime admission points and residual
   private assumptions. Preserve D11 provenance for any future fixtures.
6. Combine a late backedge, repeated switch destination and two unfinished
   mutually referring bodies. Interleave declared arguments with private
   automatic PHIs, retain a definition, simplify a cascade and switch
   functions. Assert declared identity, source-specific availability,
   order, closure, live use multiplicity and untouched position evidence.
   Include sibling rejection and a stale binding attempt. Ordinary
   construction without SSA pays no per-function binding allocation.
7. Exercise partial vector shapes, width equality, fixed and scalable
   operations, named and unnamed insertions, a folded result with no
   name change and a callback refusing or unwinding before or after a
   commit. Capture internal state independently of the printer. Check
   observation purity, drop, abandonment and resumption. Compare defined
   executions with an independent evaluator before and after optimization.
   Mutate an opcode, redirect, use occurrence and stale availability
   individually. Each control must fail for its intended reason.

## Performance requirements

Keep the [existing exit protocol](../../ownership-implementation.md#evidence-required-at-each-exit)
and [acceptance methodology](../../ownership-feasibility.md#acceptance).
For each workload collect **at least 20 matching verified release pairs**
with identical inputs and comparable outputs. Pin hardware, compiler,
flags, revisions, harness, warmup and run order. Report raw paired data,
distributions and the paired 95 percent upper confidence bound for core
candidate/baseline times. A bound above **1.05** requires investigation.
Block exit until the cause and disposition are reviewed. A noisy result
alone proves neither a regression nor parity.

* Retain lifting, ordinary and scoped arithmetic, instrumentation and
  warm queries including MemorySSA. Add repeated visits to a growing
  function, interleaved bodies with and without SSA, high fan-out,
  naming collisions, literal-heavy insertion, mixed PHIs, deep IR and
  teardown. Verify the same behavior before comparing costs.
* Require allocation-free fixed-role projections and relationship
  extraction. Count allocations, bytes and peak memory, handle and record
  sizes, dynamic borrows, owner and shape admissions, traversal work,
  invalidated evidence, affected links and resumed lookup steps. No
  repeated checks of established facts, full-prefix scans per resume,
  blanket position invalidation for local changes or eager SSA tables.
  Prove progress and bound work by the operations that need it.
* Record clean and incremental build costs, generated code size,
  monomorphization and diagnostics, including debug and checked release
  artifacts. Inspect optimized consumer code for duplicated proof work.
  Isolate layout changes in controlled measurements. Never trade D18,
  identity, precision, upstream behavior or verification for throughput.

## CI acceptance gates

**Required for migration, pending implementation.** Keep the
[current CI jobs](../../../../.github/workflows/ci.yml) and
[repository commands](../../../../AGENTS.md#development-commands).
They cover formatting, license checks, binaries, warnings-denied Clippy
and docs, workspace tests and doctests on the applicable events, dependency
audit and upstream optimizer parity. A quick push check does not imply
the full matrix ran. These additional gates specify what a future CI
change must enforce. This document installs none of them.

For each changed public root or shared dependency, record the affected
families and monomorphizations, entry conditions, target, toolchain,
features, upstream lock, test IDs, command and artifact hashes. Select
all affected callers transitively. If the selection is uncertain, run
the full matrix. Require the complete matrix on milestone exit and on
changes to the compiler, std, dependency lock, target set or upstream pin.
A missing job, unknown edge, stale proof or failed control blocks the
affected sign-off. Preserve evidence with the reviewed revision.

**Scope of the M6 decision.** Run workspace-wide checks and inventory
all shipped crates. Close every register item and every D18 obligation
reachable from an M6 root or changed code, including unchanged helpers,
dependencies, error and teardown paths. No new reachable failure or
unreviewed route anywhere. Individually tracked pre-existing unresolved
paths may remain outside M6 only with evidence of disjointness, an owner
and a follow-up gate. If disjointness is unknown they block M6. This is
a boundary for milestone accounting only. D18 still applies to those
paths. No affected release or library-wide assurance while they remain
open. Run the combined exercise for the [applicable milestone](#milestone-boundaries).

**Host matrix selected for this proposal.** Require native
`x86_64-unknown-linux-gnu` for M6, matching the research host. Preserve
any additional host commitments in effect at implementation time.
Parameterize count and layout proofs and test both 32-bit and 64-bit
limits, including intermediate arithmetic and conversion before layout.
This model confers no 32-bit certification. Before claiming another host,
require the full applicable suite and generated-code review on that host.
Host pointer width is independent of the LLVM module’s target data layout.

| Gate | Required job and retained artifact | Reject when |
|---|---|---|
| Provenance and inventory | Compare the release opcode table with Instruction.def and Rust entry points with the family map. Link each rule, exclusion, test and divergence to exact symbols and a pinned revision under D11. Track independent verifier predicates. | Missing or duplicate family coverage, unexplained upstream drift, anonymous expectation or a control derived only from the code under test. |
| Source and expansion | Keep safe Rust throughout. Scan production including generated code, macro expansions, conversions, assertions, indexing, arithmetic, implicit drops, reborrows, allocators and dependencies. Include const functions callable at runtime. Store individual lint and path records. | A banned construct, new unreviewed route, omitted crate or undifferentiated warning waiver. A const-only rejection needs proof it cannot run at runtime. |
| Rust contracts | Build external positive and compile-fail cases in ordinary and scoped form. Retain the expected rejection reason and positive neighbour. Review rust-analyzer completion, signature, hover, definitions, implementations and references. | A forbidden capability compiles, a diagnostic fails for an unrelated reason, a direct call needs spurious admission, an escape remains, or emitted public docs misstate eligibility. |
| Build and call paths | Pin Rust 1.96.0 at this baseline. Exercise assertions-enabled debug, workspace release, checked opt-level 1 and 3 with overflow checks, all shipped features and supported targets including each supported pointer width. Inspect preoptimization MIR, optimized LLVM, linked paths, drop glue, unwind edges and reachable external or indirect targets. | A reachable LLVMKit panic or termination, unresolved critical callee, unaccounted layout, missing cleanup path or unproved residual. Symbol scans alone cannot pass this gate. |
| Boundary and depth | Test zero, last valid and first invalid shape, count, byte layout, alignment, suffix, counter and conversion on each target. Exercise highly nested valid and malformed external IR, cycles, partial construction and refusal on a small-stack subprocess through parsing, interning, clone, hashing, verification, printing, diagnostics, unwind cleanup and final drop. | Panic, abort, nontermination, loss, arbitrary depth cap, unchecked recursion proportional to input or unproved intermediate bound. A passing depth test also needs a structural or iterative stack argument. |
| Publication and graph | Run the combined exercise, independent graph snapshots, reduced-limit enumeration and mutation controls. Inject failures at genuine boundaries including external Drop. Use subprocesses for deliberately panicking controls. Inspect authority and partial successes after user unwind in a test harness. | Half-published state, lost committed work, duplicate effects, callback inside the write, observation mutation, unaccounted abandonment or a surviving negative control. |
| LLVM behavior | Compare text, ordered operands, reverse uses, diagnostics and native verification independently. Assemble, run verify-uselistorder and opt verification, then execute defined raw and optimized cases with pinned LLVM 22.1.4 and compare with independent expected results. Keep rejected fixtures separate. | An unexpected acceptance, mismatch, defect hidden by folding or verifier-only evidence for semantic correctness. Never use execution of poison or UB as an oracle. |
| Exit costs and integration | Archive the [paired report](#performance-requirements), full [handoff suite](../../ownership-feasibility/handoff.md#follow-up-verification), ownership_boundaries and forward_references tests and dependent workspace migrations. | Missing pairs, unreviewed regression, unexplained extra checks, allocations or work, stale benchmark or a bypass through another API. |

**D18 review record.** Give every existing diagnostic and new residual a
stable ID keyed by root, source symbol, occurrence and failure predicate.
Keep the path through dependencies, configuration, responsible component,
proof or reproducer, reviewer, negative control, status and invalidation
trigger. Distinguish the following verdicts.

* **Reachable LLVMKit failure** blocks the path. Add a regression and
  eliminate it. Merely returning Result or catching unwind changes no
  verdict.
* **Guard failure contradicts established invariants** requires the
  [D18 evidence](#d18-panic-freedom-across-safe-calls) and an independent
  test that would expose a broken premise. Include every constructor,
  writer, interruption and drop edge preserving it. Re-review on change.
* **External or resource boundary** requires attribution to the actual
  downstream effect or a valid host allocation or exhausted process
  resource. Prove the request valid and the graph coherent on every
  supported return or unwind. Check library-controlled stack depth first.
* **Unresolved** remains an individual migration obligation, with no
  coverage claim. Track pre-existing debt by occurrence, prohibit growth
  and require resolution before certifying that path. A clean lint run,
  bounded enumeration or an optimized leaf is supporting evidence only.

**Release statement.** Name the covered roots, grammar, targets, callback
and allocation policy, exclusions and evidence revision. Keep incomplete
coverage explicit. D18 is mandatory today. Production-wide satisfaction,
CI automation, measured parity, full composition and D17 completeness are
outstanding engineering obligations. Await final approval before production
work. M7 remains paused.
