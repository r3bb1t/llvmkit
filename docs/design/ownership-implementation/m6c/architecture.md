# LLVMKit doctrine and architecture proposal

**Decision reference for M6C.** This is a proposed consolidation for review.
[Published D1–D11](../../../../README.md#type-safety-doctrine) govern production.
The [drafts](doctrine-drafts.md), decision records and experiments preserve the
reasoning behind this document. The review starts at `358ef656` and incorporates
the D13 approval recorded at `eeb43625`. Production changes and M7 remain paused.

**After review of 31f5d754.** The D7 and D10 directions and the
D12/D13 rule for future construction are approved for this proposal.
See the [combined investigation](growth/README.md) for experiments
following that decision. Published wording and implementation status
remain separate.

**Approved after f3dce339.** The [SSA identity study](growth/lineage/README.md)
refines D12, D13 and D16. Keep three identity roles, private provisional
PHIs, optional explicit SSA retention, construction-limited history and
authoritative sealing. Public spellings and implementation remain open.

**Approved after 8d8d7715.** The [path study](growth/lineage/paths/README.md#decision-for-review)
establishes the direction for optional exclusively attached SSA storage,
independent application snapshots, availability at the particular source
and private reuse of evidence. Structural authority stays with the graph.
See [multiple active functions](functions/decision.md) for the approved direction
and [open production findings](production-findings.md) for regression obligations.

**After f7ede016.** Independent scheduling, simultaneous local construction,
optional per-function SSA and exclusive internal publication are approved.
The [retained-position study](positions/decision.md) tests their composition
with simplification. See the [subsequent architectural review](positions/review.md)
for the remaining boundaries on mixed PHIs and direct-return methods.

**Approved after 9247ef3b.** Preserve established evidence across
compatible construction, reborrow the internal publisher briefly and
require observation purity. See the [mixed PHI study](mixed/README.md).
Its [construction contract](mixed/decision.md) and [structural review](mixed/decision.md#reassessment-before-the-publication-investigation)
separate remaining production obligations from the direct-return question.

**Approved after bc72da1c.** Preserve declared parameter PHIs throughout
construction. Simplify automatic PHIs and eligible uses independently.
The graph grants at most one SSA attachment per function, including
before the first block exists. A forgotten visit cannot release this
claim. [Publication research](publication/README.md) examines which
operations on that owner can genuinely return directly.

**D18 is approved as a mandatory doctrine.** [The panic audit](panic-freedom/README.md)
establishes the need for a separate host execution rule. Production work
and M7 remain paused pending final review of this specification.

**Publication research after b4e4bdb9.** See the [recommendation](publication/decision.md)
and [operation matrix](publication/matrix.md). A direct emitter needs a
closed publication path across every sibling operation available during
its loan. The [counterexample](publication/commit.md#which-operations-may-share-a-direct-writer)
applies even when the sibling already returns a diagnostic.

[Doctrine](#proposed-doctrine) · [Architecture](#architecture-and-responsibility)
· [Consumer API](#future-consumer-experience)
· [Decision audit](#decision-audit) · [Composition review](#composition-review)
· [Evidence and limits](#evidence-and-limits) · [Before implementation](#before-implementation)

**Review conclusion.** Keep the shared emitter and operation-driven result.
Require an irreversible fold to remain correct under permitted future
appends. Start with the [late PHI example](#1-a-fold-can-outlive-its-premise)
and the [public folder contract](#custom-folders). Retain verification,
owner admission and interruption protection. The [combined program](growth/README.md#one-incremental-program)
now demonstrates a restricted join. Its [stale writer control](growth/README.md#a-stale-state-can-still-publish-an-edge)
shows why the owner must protect incoming edges across sessions.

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

**Published.** Carry the owning module's invariant static brand on
handles, IDs and builders. Preserve static separation between distinct
brands and check the actual instance when types can coincide. Include metadata,
constants, local caches and function-specific queries. Check the live
incarnation and applicable function before indexing or interpreting a
miss. Moving preserves identity. Cloning an object creates a fresh one.
Erasure, brand reissue and slot reuse must never redirect an old handle.

**Approved direction for amendment.** Separate this invariant from the published
implementation contract for a process registry, named brand admission
and finite module tags. Today named registration can refuse an in-use
or retired brand. Dynamic owners are exempt from exclusive registration.
Both require fresh instance tags and report exhaustion. Preserve the
current rules while they are public.
A replacement may use a movable owner with durable instance identity
and a fresh borrowed construction domain. Retain the static distinction
for statically distinct owners and an explicit answer to identity exhaustion.
Do not require a thread claim, global current context or a public guard.
Offer registration explicitly for a caller requiring exclusive brand
use. The production representation remains open.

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

**Approved direction for replacement.** Safe LLVMKit operations preserve Rust safety,
structural contracts and LLVM's specified semantics. Introduce no unstated
assumptions, casts, flags, repairs or execution guards. A frontend owns
the mapping of source semantics to LLVM, including traps. A transformation
must preserve defined behaviour under LLVM refinement. The library must
not introduce new undefined behaviour by an incorrect transformation.
A structurally valid `udiv` can still execute with a zero divisor. A
frontend preserving a machine exception must model it explicitly. This
amendment narrows the published execution claim. Publication is pending.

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

**Approved extension.** A fact about an open graph may support an
irreversible decision only if it holds under every permitted subsequent
construction or the owner explicitly maintains the affected computation.
Distinguish usability now from permanence of identity. An identity fold
on a provisional input must preserve its restrictions.

**Proposed clarification.** Distinguish closed incoming edges, completed
inputs, survival of an object and a stable semantic conclusion. A complete
PHI in a sealed join [can disappear later](growth/lineage/README.md#sealed-here-simplified-later).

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

Bind sealing authority to the graph owner. Admit a fold from the
premises of its particular law. Existing registered uses can follow a
maintained SSA replacement. An unrecorded application decision cannot.
See the [capability recommendations](growth/README.md#recommendation)
for the proposed implementation boundary.

**Proposed clarification.** Block every route to a closed destination
before publication. Keep the sole writable bindings and pending input
records with the owner. Never restore them from copied application state.
Use one coherent transition for registered replacement, exact retirement
and authorized SSA forwarding. The [D13 draft](doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation)
specifies the failure boundary.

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

**Proposed clarification.** An exact LLVM ID has one fixed referent.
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

### Ownership and identity

One movable owner holds the authoritative graph, including pending work.
A declaration, a body under construction and its completed definition
refer to the same function. The application owns its state. A persistent
session can be returned from a factory, queued and moved between visits.
It does not keep a writer borrow alive.

**Proposed root contract.** An ordinary owner can admit independent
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

**Approved after f7ede016.** Let the application choose any
next legal visit. Do not couple the lifetime of an unfinished body to a
module borrow. Calls depend on the admitted declaration. A retained local
point may span compatible turns of a sibling while only one emitter can
publish. The [pair experiment](functions/README.md#can-the-alternating-path-avoid-those-repeated-position-checks)
preserved two checked positions through 67 publications. It does not
establish general SSA or concurrent mutation safety. A read-only
[module observation](functions/README.md#a-failed-observation-can-close-a-sibling)
cannot finish a sibling. Keep parallel planning optional and keep the
split publisher out of the default consumer workflow.

The [combined two-function case](functions/README.md#two-live-functions-and-one-interrupted-publication)
exercised sibling calls, a late predecessor, graph-owned closure, retained
definitions and three interruption sites with the checked SSA adapter.
The [retained-position experiment](positions/decision.md) subsequently
combined the two. It kept the same three necessary position admissions
for two open ends and a new source even when an automatic replacement
itself retired. Only the affected operand needs its new representative.
The [publisher stays internal](positions/README.md#two-positions-and-one-publisher).
The result is confined to the stated grammar.
An unfinished third body must not mask a module-wide interruption. Check
coherence before interpreting pending work.

**Observation purity is required.** A read cannot commit pending work,
alter legal continuations or consume construction authority, even when it
fails. Test private state and next legal operations alongside the output.
See the [draft rule](doctrine-drafts.md#observation-purity) and
[retained positions study](positions/README.md).

### Lifetime of evidence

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
cast into a verified-only view follows. Full pass, parser and persistent
SSA designs remain separate work.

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
