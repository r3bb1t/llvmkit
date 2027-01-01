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
· [Superseded choices](#decision-audit) · [Counterexamples](#composition-review)
· [Evidence](#evidence-and-limits) · [Delivery](#before-implementation)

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
A declaration, a body under construction and its completed definition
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
The [new matrix](publication/matrix.md) refines these conditions for
all release opcodes. Keep errors until their last cause is discharged.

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

**Local naming policy under review.** Offer unnamed and `_named` spellings,
with the name last. Follow LLVM collision selection for a new local.
The [earlier NUL exception](decisions.md#duplicate-names) proposed
substitution. Under the no-repair requirement the [publication study](publication/commit.md#real-downstream-callbacks)
recommends retaining rejection for actual insertion, with borrowed
spelling. A fold spends no instruction name. Keep exact external symbols
and imported names intact. An exhausted suffix sequence can still refuse.

### Control flow, declarations and completion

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

**Proposed Rust sketches.** These examples share one vocabulary. They
are not a compiled public API. The links under each example lead to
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
  includes the initial block. `entry()` only transfers its authority.
  An API creating a new block at that call must account for its effects.

### Ordinary construction

```rust
type Binary = fn(i64, i64) -> i64;

fn twice<P>(mut out: Emitter<'_, P>, v: Int<P, i64>) -> Int<P, i64> {
    out.int_add(v, v)
}

fn build<R>(m: &mut Bound<'_, R>, name: &str) -> Result<(), BuildError> {
    let mut entry = m.add_function::<Binary>(name)?.entry();
    let (x, y) = entry.params();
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
    let mut caller = m.add_function::<Binary>("caller")?.entry();
    let (x, y) = caller.params();
    let answer = caller.call(&later, (x, y))?;
    caller.ret(answer);

    m.define(&later)?.with_entry(|mut entry| {
        let (a, b) = entry.params();
        let sum = entry.int_add(a, b);
        let result = twice(entry.emitter(), sum);
        entry.ret(result)
    });
    Ok::<_, BuildError>(())
})?;
```

The first call reuses the ordinary helper. The declaration supplies the
signature exactly once. The stored callee requires admission at use.
A bound callee can eliminate an already settled error. The owning callback
can consume its block. An ordinary borrowed visit cannot. Completion must
refer to the correct body even if another body of the same signature is
available inside the callback. [Module scope](emission/refine/roots/examples/outer.rs)
· [Signature trial](emission/refine/signatures.md) ·
[Direct call requirements](decisions.md#direct-typed-calls).

### Movable session

```rust
struct Session {
    body: OwnedFunction<Binary>,
    total: Option<IntId<i64>>,
}

impl Session {
    fn step(&mut self, rounds: usize) -> Result<(), BuildError> {
        let saved = self.total.as_ref();
        let next = self.body.visit(|block| {
            let (initial, delta) = block.params();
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

Here `OwnedFunction` denotes a possible owning form of the same builder
with its storage, not a second graph. Another application can hold the
module, typed function and block IDs and reopen a particular body instead.
A factory may return the session. A `Vec<Session>` can be reordered
between calls. A later owning visit can return the saved result after
admission. On a failed owning callback the original owner must remain
available with its actual prefix, including any successful termination.

The example updates application state after a successful visit. This is
**not** an implicit transaction across the graph and application. A later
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
// Local words are ordinary arithmetic operands.
let price = b.read(rate)?;
let next = b.increment(price)?;
let quote = b.retain(price)?;
b.set(rate, next)?;

// Another visit to the same open block, possibly after PHI simplification.
let earlier = b.resolve_ssa(quote)?.value;
let now = b.read(rate)?;
let sum = b.int_add(earlier, now)?;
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

### Static and dynamic mathematics

```rust
fn recurrence<P, W: ExactInteger>(
    out: &mut impl IntegerOps<P>,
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

let (x, y) = entry.params();              // both i64
let seed = recurrence(&mut entry, x, y, n);
let left = entry.zext_to(seed, left_bits)?;
let right = entry.zext_to(y, right_bits)?;
let result = {
    let (mut exact, a, b) = entry.match_width(left, right)?;
    let wide = recurrence(&mut exact, a, b, n);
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

let (seed, index) = entry.params();
let path = RecordFields::HEADER.then(HeaderFields::OFFSET);
let records = entry.alloca::<[Record; 4]>()?;
let i = entry.int_and(index, 3i64);
let record = entry.array_gep(records, i);
let offset = entry.field_gep(record, &path);
entry.store(seed, offset);
let next = bump(entry.emitter(), offset);
let counters = entry.field_gep(record, RecordFields::COUNTERS);
let slot = entry.array_gep(counters, i);
entry.store(next, slot);
let result = entry.load(slot);
entry.ret(result);
```

The caller bounds the index explicitly. The field path determines the
access type. Preserve address space and justified alignment independently.
A plain pointer requires an explicit interpretation such as
`entry.load_as::<i8>(ptr)`. A plain store takes its type from the value.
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
        *frequency.entry(occurrence.resolved_key()).or_default() += 1;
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

**Proposed API distinction.** `Recognized` contains a library-created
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

## Decision audit

Use the [published rules](../../../../README.md#type-safety-doctrine) for
current obligations and the [implementation checklist](../../ownership-implementation.md)
for delivery status. The [approved M6 design](../../semantic-instructions.md)
supplies the underlying semantic instruction model. This proposal resolves
the following conflicts in the research record. Older experiments retain
their original source, counterexamples and scope.

| Earlier reading or competing proposal | Disposition in this specification |
|---|---|
| [Current handles](../../../../AGENTS.md) include universal IDs, unchecked convenience paths and earlier constructor descriptions. | Treat these as migration context. Follow published D3, D4, D6 and D7 even when production still differs. Retain owned, closure-free entry for wrappers and typed, lifetime-free storage. See the [migration matrix](erasure/migration.md). |
| [Erasure after classification](../../classified-instruction-operands.md) or one broad value hidden behind a public trait | Withdrawn by D3. Use a typed role, an occurrence or an equality-only key. A general `Type` is descriptive. It confers no operation permission. |
| [The same marker](decisions.md#exact-operand-relationships) suffices for a binary operation. | Only an exact marker or a binding to the same runtime shape suffices. Apply the [family result rules](erasure/results.md) to the [instruction inventory](emission/reference.md), including masked and partial shapes. |
| [One thread claim](emission/refine/recommendation.md), a brand per expansion site, or a guard per function | The [independent-root study](emission/refine/roots/recommendation.md) supersedes these as prerequisites. Bind live operands locally, admit stored IDs where necessary, preserve D7 brand separation. Replacing the named registry needs a separate decision. |
| [Jobs, growing continuation types or obligatory finish](validity/construction/README.md) | Keep the consuming transition and owner accounting. A closed grammar may return its parent directly. Dynamic completion still requires actual evidence. Keep helper parameters independent of the continuation. |
| [Repeated signatures and declaration refinement](emission/refine/signatures.md) | Supply the signature once. A typed declaration carries it through definition and direct calls. Only an independently discovered declaration needs matching. A Rust function type alone cannot encode every LLVM ABI attribute. |
| [Folder supplies a result or declines](decisions.md#folder-contract) | The [trust decision](erasure/trust.md) splits positive answers by responsibility. Preserve previous non-operand results, constants and hook-specific recipes. Structural refusal, semantic decline and interruption are three different events. |
| [One generated operation description](erasure/operation-authority.md) could guarantee correctness. | Use shared family rules, private mechanical wiring and handwritten methods. Derive occurrences from stored operands. Keep an independent expected route and semantic oracle. D5 grants one registration path even when D8 recomputes expectations. |
| [Earlier direct signatures](emission/refine/effects.md) imply effects are solved. | They are targets. Prove totality for **each** applicable folder, literal, property, name, layout and publication path. Preserve the refusal boundary for every outstanding effect. |
| [Module admission](decisions.md#module-admission) could replace D8, or verification could guarantee defined execution. | D17 constrains completed builder output. D8 governs access based on checks actually run. D10 needs a separate execution contract. None entails the other two. |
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

## Evidence and limits

### Replayed during consolidation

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

**Open production problems reproduced here.** See the [complete register](production-findings.md)
for the separate stale SSA wrong answer and typed `br_call` rejection gap.
At the same baseline run
`(cd erasure && python3 check.py 1.96.0)`. The driver intentionally pins
the current failures. A later fix must change the expectations in the same
change as the fix and exercise neighbouring valid cases.

| Failure | Required resolution |
|---|---|
| [Foreign DemandedBits query](erasure/identity.md#two-actual-wrong-answers) | For the same right-hand i64 instruction, its own analysis returned width 64 and dead. The left analysis returned width 32 and live. Reject foreign scalar queries before indexing or interpreting absence. Preserve native answers and the already guarded occurrence path. |
| [Same-space address cast](erasure/casts.md#production-contradiction-to-fix-first) | The validity predicate refuses AS3 to AS3. Construction and LLVMKit verification accept it. LLVM 22.1.4 rejects it. Enforce distinct spaces before insertion and check independently in verification. Retain the legal AS3 to AS5 case. |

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

### Directions approved after doctrine review

1. **D7.** Recommend defining the guarantee by static brand separation,
   durable non-aliasing object identity and admission at the first uncertain
   boundary. Retain the current named-brand registry as an explicit service
   for callers that require uniqueness by brand type. Ordinary
   independent owners need no process-wide uniqueness claim on their
   *brand*. Keep a real instance identity, including exhaustion handling,
   wherever their types can coincide. A fresh lexical binding solves a
   different problem. It separates temporary operands. The alternative
   is to retain the published registry contract as a permanent requirement
   for every named brand. Neither option requires TLS.
2. **D10.** Recommend adopting the execution wording above. This records
   the working choice to model LLVM behaviour directly. The alternative
   of guaranteeing defined execution for arbitrary inputs would restrict
   ordinary operations or require extra program logic. The structural
   builder cannot infer a frontend's trap semantics.
3. **D12–D17.** Review the consolidated wording as a unit. In particular
   apply D12 to D13's recognized and custom replacements for as long as
   D17 permits the graph to grow. The proposed explicit answer names can
   change without changing the approved responsibility split. Keep D8's
   current admission route.

**Narrower API policy.** Review [local names and escaping owner tags](publication/decision.md#what-remains-a-design-choice)
at consolidation. Keep explicit errors for genuinely
invalid external input. Defer naming the root binding and any additional
fallible policy surface until the combined example demonstrates a need.
The treatment of a failed lookup must be visible to the choosing policy.

### Proposed acceptance exercise

The [billing study](growth/README.md) runs a bounded version of this
exercise on production LLVMKit with experimental adapters. Its
[remaining limitations](growth/README.md#remaining-limitations)
keep the full production criteria below open.

Use **one external caller and one authoritative graph per owner**. Combine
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

### Remaining engineering obligations

**First protect the current boundary.** Track and eventually correct the
[reproduced defects](#replayed-during-consolidation) with their failing
controls. Recheck schema variance and function configuration. Resolve the
[existing availability gap](erasure/fold-coverage.md) where an unknown
answer can still get through. No direct signature may rely on that path.

**Then demonstrate composition.** Prove the combined issuer, registration
and publication path above, including the interaction of user callbacks
with reborrows, error handling and pending edges. Establish the exact
ownership and transfer properties of production storage. Keep the
[interruption barrier](validity/construction/publication.md) until a
stronger mechanism covers its failure modes. Treat the absence of a
`Result` in a prototype as a design constraint to justify.

**Finally establish coverage before broadening guarantees.** Account for
semantic attributes, callable ABI and `musttail`, atomic domains, bit and
byte quantities, tuple limits, metadata, exceptional control flow and
alternative writers. Track analysis preservation and recoverable pipelines
in the existing [M6 checklist](../../ownership-implementation.md).
Keep arbitrary editing, parser changes, intrinsics-specific design and M7
outside this review. A successful integrated example would justify its
own supported subset. It could not by itself discharge D8 for production.

This reference proposes the next review criteria. It authorizes no
production migration, doctrine publication or M7 work.
