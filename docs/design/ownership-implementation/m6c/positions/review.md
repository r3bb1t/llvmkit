# Architectural review after the retained-position trials

[Consolidated specification](../architecture.md) · [Position evidence](decision.md)
· [Production findings](../production-findings.md)

**Verdict for discussion.** Keep the approved architecture. The combined
case supports retaining both open ends, using ordinary arithmetic and
maintaining automatic operands under a single exclusive publisher. No
fundamental conflict surfaced for that subset. Neither the exact API nor
production readiness follows. The remaining risks concentrate at two
boundaries where independent guarantees meet. The second determines how
far direct-return signatures can honestly extend.

The [published rules](../../../../../README.md#type-safety-doctrine) remain
binding. D7 and D10 changes and the approved directions in the
[working drafts](../doctrine-drafts.md) are design input. This review
does not publish drafts, authorize a migration or change the independent
verification requirement.

## 1. One owner must govern every way to extend the graph

**Prerequisite for sound retention.** An exclusive loan from one SSA
component can be perfectly valid Rust even while a second component
exists in the same application. If either can later act on the graph
without the other's constraints, every assumption about admissible
continuations is suspect. The [stale writer](../growth/README.md#a-stale-state-can-still-publish-an-edge)
already produced wrong executable code. A second fresh attachment before
the first block also needs exclusion. Today's SsaState::for_function
checks for an existing body and issues a new identity. Absence of blocks
alone cannot prove absence of an active claim.

Keep a unique claim from declaration through finalization or explicit
abandonment, independent of temporary loans. Record the obligation to
define in the owner. An external declaration has different obligations.
Preserve incomplete work through unwinding and forget. Any reissue
must invalidate old authority without retargeting old IDs. Keep pending
reads, variables and history optional. Store closure and authority to
publish edges where *every* writer must obey them. The real criterion
is absence of a bypass, including a plain builder, a second attachment,
a repeated switch destination and a writer returning after a failed seal.

### Declared arguments and private PHIs

The [newest counterexample](README.md#an-open-end-and-a-declared-parameter-schema-can-diverge)
shows why retaining a point cannot also preserve an arbitrary typed
argument tuple. The current representation can retire a tuple when
another PHI enters the leading run. The ordinary append point survives.
The existing automatic builder has its own block creation rules. We did
not demonstrate a supported way to mix the two on one block today.

```text
logical arguments     (price: i32)       supplied by each source
private SSA read      running: i32       supplied by automatic SSA

LLVM head             price   = phi ...
                      running = phi ...   may disappear
caller contract       target(price)      should stay the same
```

**Proposed resolution.** A declared argument denotes a particular
permanent parameter. Give each head PHI an unambiguous construction
role, derived from the declared schema and the existing private SSA
membership. Keep original declared parameters in order. Never infer
the declared arity by counting every head PHI. Only automatic PHIs
participate in automatic retirement. On an edge, use one admission
for its full set of roles, with one source and occurrence identity.
Bind explicit arguments and arrange any automatic inputs or recorded
pending work under the same structural authority. Use the actual PHIs
and existing structural registrar. No duplicate graph or shadow tuple
of values. Exclude an incompatible mutation while this proof is live.

If mixed construction is unsupported for a particular operation, deny
that operation before it changes the schema. Do not silently drop the
schema, demand a public argument for an internal PHI, or reuse a typed
label after its premise has expired. This is a new design recommendation,
not a fifth reproduced production defect.

## 2. A direct result requires a closed publication contract

**Prerequisite for the exact return type.** A valid local operand and
exclusive publication are necessary. They cannot promise successful
publication after an interrupted earlier operation. In the [warm-cache
trial](README.md#a-cache-hit-cannot-outrank-interruption) the saved count
and winner could look current after graph erasure and before bookkeeping.
A caught unwind leaves the caller able to try another operation.

Prepare user callbacks and recoverable admissions before irreversible
writes. Keep root health authoritative across the entire emission,
including registration, replacement and any unfinished follow-up.
A user callback must have neither a second writer nor a way to export
private evidence. If a surviving receiver can observe a barred module,
that path still needs a real refusal. A direct signature requires
structurally excluding that continuation or demonstrating that the
relevant commit cannot leave it. Hiding an error in a panic, a delayed
queue or another artificial finalization step violates the objective.
See the [earlier fault study](../validity/construction/publication.md)
and [effect inventory](../emission/refine/effects.md).

This also distinguishes a pure question from an acquisition. Source
inspection finds that ModuleView::analysis_revision fences key reuse and
ComputationPlacement acquisition records observed placement for future
neighbor tracking in instruction.rs and basic_block.rs. Those are
distinct contracts. Do not have a supposedly passive SSA lookup acquire
revision evidence or perform hidden completing work. A private memo
change needs a proof of observational equivalence, including exhaustion.
No pass redesign is implied.

## Cross-check of the remaining doctrines

| Area | Keep | Production obligation |
|---|---|---|
| D1, D2, D14, D15 | One common emitter, typestate on the authority it controls, short independent visits, consuming terminators | Replace the pair's fixed return order with ordinary owning blocks. Do not multiply public continuation types. Preserve discoverability and improve origin diagnostics. |
| D3, D4, D6 | Typed families, exact dynamic evidence, independent partial dimensions and operation-derived results | Check all exposures and variance including indirect conversions. Exercise nominal schemas, vectors, casts, nested field paths, callable properties and non-direct fold provenance on the same issuer. A matching Rust marker alone is insufficient. |
| D5, D9 | One structural use mechanism and safe traversal | Cover reverse multiplicity, complete registration, PHI edges and occurrence invalidation. An unchanged append end cannot authorize a stale traversal or computation match. |
| D7, D16 | Durable fresh identity plus short invariant origins. Graph-owned claims and optional per-function SSA. | Preserve actual owner, function and incarnation before indexing. Account for exhaustion, history release, clone, slot reuse, worker transfer and stale tasks. The lexical pair and scoped example do not prove the full storage design. |
| D8, D17 | Independent verification, explicit external unverified input and structural completion without redundant finish | Cover every entry path, ABI, attributes, terminator, atomic restriction, metadata and exceptional edge before claiming complete coverage. One finished function says nothing about an unfinished neighbor. |
| D10, D11 | Preserve LLVM execution semantics and independent versioned oracles | A well-formed program can still compute the wrong result. The [same-type controls](README.md#why-compare-all-three-outputs) demonstrate this. Keep semantic tests, upstream provenance and negative controls alongside structural verification. |
| D12, D13 | Admit relationships at the right boundary. Maintain affected uses. Separate recognized rewrites from custom responsibility. Require pure observations. | Issue the proof from the operation itself. A custom answer still needs actual owner, exact shape, source availability and compatible lifetime. Reject unsupported evidence. Track the [Unknown fold availability gap](../erasure/fold-coverage.md) separately from the four reproduced findings. |

The [four production regressions](../production-findings.md) remain
open. Wrong-owner DemandedBits and same-address-space casts violate
existing obligations. Stale SSA authority and sibling-source br_call
directly block relying on stronger construction invariants. None was
fixed by an experimental adapter. No change is proposed to the separate
out-of-scope work on editing, passes, parsing, M7 or parallel mutation.

## What warrants another experiment

**Follow-up after 9247ef3b.** The [mixed study](../mixed/decision.md)
addresses the following question and records the remaining limits.

The first unresolved composition question is **whether a declared
argument contract can coexist with private automatic PHIs under every
admitted edge writer**. Restrict any next study to this boundary.
Exercise one declared parameter plus one automatic read, a late repeated
destination, a rejected sibling input and a second attempted attachment
before the first block. The declared call must remain valid through
private retirement, each edge must contribute exactly once per role and
refused batches must publish nothing. Compare private state, registered
occurrences, emitted IR and execution. If this contract is excluded by
design, document and enforce the exclusion instead.

After that, require a bounded publication proof before approving a
specific infallible signature. Keep the existing [combined acceptance
criteria](../architecture.md#proposed-acceptance-exercise). No further
root-identity redesign, general cache project or parallelism study is
indicated by these results.
