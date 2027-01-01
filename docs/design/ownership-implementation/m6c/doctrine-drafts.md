# M6C auxiliary doctrine drafts

The [consolidated specification](architecture.md#proposed-doctrine) brings
these drafts together with D1–D11 and the later decisions. This file retains
the supporting examples and the discussion history.

These are working formulations from the [construction discussion](README.md).
The [published doctrines](../../../../README.md#type-safety-doctrine) remain
authoritative. The headings below record design intent. The examples describe
candidates for review and do not assign public API names.

| Draft | Discussion status | What a reviewer should ask |
| --- | --- | --- |
| [D12](#d12-preserve-established-facts) | Working direction | Which premise actually expired? |
| [D13](#d13-enforce-invariants-inside-the-implementation) | Hybrid architecture, folding responsibility and selective private forwarding checks approved for the draft | Can an internal caller express the forbidden combination? |
| [D14](#d14-keep-constraints-local) | Proposed | Which operation needs this bound? |
| [D15](#d15-self-describing-apis) | Accepted as a separate doctrine for review | Can a caller discover the next legal step? |
| [D16](#d16-identity-ownership-and-authority-are-independent) | Accepted for the working draft | What identifies the object, who owns it and what permits this operation? |
| [D17](#d17-validity-by-construction) | Stronger architectural objective approved | What establishes this rule, and which later operation could break it? |
| [D18](#d18-panic-freedom-across-safe-calls) | Proposed for discussion after the panic audit | Can any safe caller make LLVMKit itself panic, including during cleanup? |

## D12. Preserve established facts

**Approved extension after 31f5d754.** Distinguish a fact observed now
from one established for every permitted continuation. An irreversible
operation may depend only on the latter, unless the owner explicitly
maintains the affected computation as its premises change. Expiring an
analysis result cannot restore a discarded computation.

**Proposed SSA clarification.** Establish separately the identity of
an object, the operand available at a use, closure of the incoming edge
multiset, completion of the required inputs, survival under permitted
simplifications and any claim about runtime values. Closing one block
cannot certify dependencies in another block. A complete PHI with
distinct inputs today can still disappear. A permanent addition can
change its registered operand and produce different bits along different
paths. Neither event erases the established integer width. An identity
fold inherits any provisional status of the operand it returns.
See the [sealed join counterexample](growth/lineage/README.md#sealed-here-simplified-later).

**Approved cross-block direction.** Bind availability to the actual use. A PHI
incoming operand needs availability on its own source edge. A direct
use in the destination needs its own proof under every permitted
extension. Preserve established relationships across visits when
their premises survive. Re-resolve the operand if the owner can still
simplify it. A temporary inability to prove a use need not persist
after closure or simplification. See the [finite check](growth/lineage/paths/README.md#independent-finite-check).

**Multiple functions, approved direction.** Switching the current publisher to a
sibling does not by itself invalidate an admitted declaration or an
exclusively retained local point. Keep the point fixed and exclude every
operation that could invalidate it. Shared uses and publication health
can change on that same turn. Assess each premise separately.

**Approved retention rule after 9247ef3b.** Retain an end position under its permitted
operations. Replacing a definition can change a registered occurrence
or the representative of a saved read without changing that position.
Track dependencies through replacement chains. Preserve previously
proved availability exactly where it is maintained. Distinguish an
agreement between two edge records from completeness of either one.
See the [transition table](positions/decision.md#evidence-by-transition).

**Required for mixed construction.** A block's declared parameter
relationships survive private SSA demand, sealing and simplification.
Preserve arity, exact ordered types, parameter identity and existing
call eligibility under compatible construction. A changed incoming
operand is distinct from a change of declaration. A closed incoming
set may still depend on provisional definitions elsewhere.

Preserve dimensions independently and bind a relationship to the exact
objects it describes. An unknown lane count cannot erase a known i32
element. A dynamic source cannot erase a known cast destination. Store
immutable evidence with persistent identities. Reacquire only premises
that are missing or could have changed.

Carry the strongest useful facts through construction, observation, helpers,
storage and folding for as long as their premises hold. Make any weakening
explicit. Ask for new evidence only at a boundary where a premise is missing
or could have changed.

For example, saving an integer definition can retain its exact width and
function identity after a writer ends. An argument in an append-only function
remains available in its ordinary blocks. A result defined in one branch
may have that same width and still be unavailable in the other branch. A
typed ID can identify the result while the caller separately establishes
its availability at the next use.

When different paths enter a common collection, preserve the relationship
between a block and the operands known to be available there. A common
representation can hide the spelling of a path while keeping that
relationship intact. A collection of independently replaceable IDs
cannot establish the same fact by itself.

For imported IR, classify at the point where a fact becomes known. Two
dynamically sized integers can be known to have the same width even when
the width has no static Rust name. Preserve that relationship through a
shared type or scoped evidence. Never introduce an implicit cast, widening,
substitution or fallback to repair a mismatch.

A proof removes its corresponding error. If no recoverable failure
remains, return the value directly. Apply this to ordinary builders and
scoped calls equally. Standard Rust allocation alone does not justify
`Result`. Keep errors where real uncertainty enters, such as a saved ID
from an independent source or an explicit limit. A [folder declining
to fold](decisions.md#folder-contract) leaves the builder free to emit
the operation normally. Custom folders follow this same contract.
See the [allocation and publication policy](decisions.md#consequence-for-rust-results).

## D13. Enforce invariants inside the implementation

**Approved extension.** Enforce D12 at the point a choice becomes
irreversible. Check the dependencies of the particular law. Preserve
immediate emission and folds independent of provisional facts. A custom
author owes refinement under permitted extensions too. Neither a fresh
observation nor local predecessor sealing proves an arbitrary conclusion.

**Approved sealing direction.** The graph owner controls predecessor
closure across construction interfaces.
All writers that can extend the graph must obtain that authority or
be excluded. Admit the entire proposed edge batch against the current
destinations before writing, including repeated targets and later switch
cases. No cloned or restored work item can reopen a closed destination.
Distinguish closing incoming edges from successfully completing pending
inputs. Preserve coherent partial progress or bar further use until
recovery. Dropping or forgetting a visitor establishes no completion.

**Approved placement.** The active owner exclusively controls pending
inputs, canonical bindings and simplification links. Their storage can
be an optional private construction component attached to the function.
Prevent a second mutable attachment and prevent replacement by a saved
copy. Any other writer must share the same admission and maintenance
rules or be excluded. There is no requirement to allocate automatic
SSA tables for manual construction. See the [layout study](growth/lineage/paths/README.md#placement).

**Multiple functions, approved direction.** Separate disjoint body-local authority
from exclusive publication of shared graph changes. A callee use, global
reference or constant can touch common state even across distinct bodies.
Register all such effects through the same structural mechanism. An
observation of multiple bodies cannot seal, repair or complete any of
them. Keep interruption restrictions effective across all active points.
Check coherence before interpreting ordinary incompleteness, including
when the first pending body belongs to a different function.
See the [three interruption controls](functions/README.md#two-live-functions-and-one-interrupted-publication).

### Observation purity

**Approved after 9247ef3b.** An observation, including one that refuses
its input, must preserve the graph, construction authority, established
evidence, pending work and the set of legal next construction steps. It
must never implicitly fill, seal, simplify, repair, assign, allocate a
construction identity or discharge an obligation. A read of an SSA
variable that may create a PHI is a construction operation. Distinguish it
from looking at an existing binding. Explicit verification and a request
to strengthen typestate have their own contracts.

Test this law against hidden state and the next legal transitions, as
well as printed IR and execution. Private cache changes are admissible
only with evidence that they cannot affect these guarantees, including
failure behaviour and exhaustion. An observer must respect interruption
barriers. A shared Rust receiver alone establishes none of this.

### Replacement and issuance

**Proposed mixed rule.** Derive public arguments from the admitted
declaration, never from the entire physical PHI run. Give each PHI
one construction role. Only the automatic issuer can grant its
simplifier authority over a private definition. Preserve one
authoritative set of operands. Check each repeated destination's
arguments as a group at the actual source and register every occurrence.
Private reads cannot add public arguments. See the [issuer and controls](mixed/decision.md#internal-boundary).

**Proposed after the [interruption control](positions/README.md#a-cache-hit-cannot-outrank-interruption).**
No cached evidence can override a publication barrier. Bind a stored
answer to the particular source and the actual representative it used.
The representative may itself be provisional. Apply its corresponding
obligations before reuse. No counter scheme or cache layout is required.

Only the authorized simplifier can publish a replacement for a tracked
SSA operand. Bind it to the original owner, incarnation, exact type and
affected uses. Keep registration, exact-object retirement and forwarding
coherent across interruption. Links must terminate at a live admissible
representative even when the PHIs themselves are cyclic. Preserve the
original key when shortening paths. Refuse resolution if its premises
have expired. A slot match alone cannot establish these facts.

Derive the instruction, operand eligibility, properties, result projection
and structural uses from one admitted operation. Keep public builder
methods handwritten. Bind each to a typed request. Centralize shared rules
in operation families and use a small closed inventory for mechanical
wiring. Keep specialized rules and constructor-specific folding routes
in their LLVM counterparts. Ordinary and scoped writers share this path.

Preserve each exact relationship through folding, publication, persistent
identity and resolution for as long as its premises hold. Use fresh,
invariant internal scopes selectively where independent groups or replies
could be confused. Keep per-instruction identity protocols out of consumer
code. Admit only missing facts about an independent replacement. Derive
the returned identity from the chosen replacement or the actual publication.

Verify stored facts independently wherever a shared defect could defeat
both construction and checking. Keep D5's single structural registrar.
Exercise the requested computation independently too. Correctly typed,
well-formed IR can still implement the wrong operation. See the approved
[hybrid direction](erasure/operation-authority.md) and the
[folding and dispatch investigation](erasure/trust.md). Use a private
method-to-operation check where regular handwritten forwarders admit one.
Keep independent route and computation tests even there.

Require the same structural evidence for every replacement. Attach
semantic responsibility to the code that chooses it. Make the distinction
visible in the API. A **recognized rewrite** derives its answer from
authoritative operands and premises checked by LLVMKit. A **custom
substitution** explicitly places the remaining obligation to preserve
LLVM semantics on its author. Support eligible earlier definitions beyond
the direct operands. Keep rejected proposals distinct from explicit decline.
Neither path grants authority to publish an instruction.

Restrict the path from identity to local storage and the inverse path.
Access local slots only in their admitted domain. Bind local indices to
the owning collection. Preserve operand roles and the link to D5's single
authoritative registration. A raw slot plus a caller-selected marker
cannot establish a semantic type. Test substitutions from inside the
representation as well as from clients. Identify and test the remaining
trusted primitive even when it is private.

Apply the type discipline at internal boundaries too. Express prerequisites
in the inputs of the operation that relies on them. Give internal
constructors the narrowest authority they need. Share the trusted core
between ordinary and scoped entry points.

For example, after a matched instruction establishes its operand roles,
exact type relationship and ownership, pass those classified operands to
the helper. An internal rematch followed by an assertion would discard the
proof and leave another caller free to pass the wrong pair. Keep the
classification intact through folding and use registration.

At an untrusted or dynamic boundary, validate the missing fact before
constructing its evidence. A public wrapper cannot justify a hidden panic,
an unchecked assumption, a suppressed failure or a partial graph update.
Keep interruption recovery until a stronger publication protocol has been
demonstrated.

Try to recombine individually valid pieces inside the library. Include
the module that owns the representation in this review. A privacy error
in a downstream crate establishes only that the caller cannot reach the
fields. See the [internal swap counterexample](decisions.md#internal-acceptance-test).

## D14. Keep constraints local

Supply the smallest general LLVM capability needed by an operation.
Observation of a type descriptor grants no blanket eligibility to use it.
Keep source-language policy, machine semantics and application-specific
layouts in consumers. Share the same semantic core across exclusive and
scoped callers.

Make a builder or operation carry the relationships it needs. Keep
unrelated type parameters out of helper signatures. Preserve meaningful
relationships across builders by construction.

| Operation | Required relationship |
| --- | --- |
| Integer addition | Same owner, compatible integer shape, equal width and availability at the use |
| A branch with arguments | The target belongs to this function and each argument matches its parameter and is available on that edge |
| Return | The operand satisfies the enclosing function's return contract and is available at the return |
| Termination | Consume the unique authority to append ordinary instructions to that block |

An arithmetic helper for an intermediate integer can be shared by functions
with different return types. The return builder still knows the enclosing
signature. Separate builders should make it impossible to accidentally
choose a new signature or change the current block.

## D15. Self-describing APIs

Name the projected role and retained facts. Check inferred locals, method
discovery, associated projections, conversions, re-exports and reachable
hidden methods from outside the crate. Pair each compiler rejection with
a nearby successful call. Use editor feedback alongside compiler evidence.

Public signatures and inferred types should tell callers what has been
established and which operations are available next. Use ordinary Rust
syntax, completion, hover documentation and compiler diagnostics to make
those guarantees discoverable. Keep internal machinery private unless
exposing it helps callers express or preserve a guarantee.

Treat diagnostic quality as a tested property of the API. For common
mistakes, check that the diagnostic identifies the missing requirement
and, where Rust permits, points to a valid next step. Check nearby
mistakes too. A hint that helps with one error can mislead callers facing
another.

| Caller action in the isolated model | Expected explanation |
| --- | --- |
| Keep an integer result in a local variable | [Hover](experiments/operand-probe/results/hover.txt) shows its width and where it can be used. |
| Call `.id()` | The identity and width survive. The conversion gives up proof of availability at a use. |
| Pass that ID directly to `int_add` | [Missing evidence](experiments/operand-probe/results/1.96.0/saved_id.txt) points to `writer.available(id)?`. |
| Add available integers of different widths | [Wrong width](experiments/operand-probe/results/1.96.0/width.txt) identifies the mismatch. An availability check cannot repair it. |

Apply the rule to ordinary exclusive calls, scoped calls and helpers shared
between them. Rust controls the final rendering and many borrow-checker
messages. The meaningful test is whether the error identifies the relevant
requirement and avoids misleading advice.

## D16. Identity, ownership and authority are independent

An optional owner-aware key supports comparison for equality and hashing
across families. It has no general inverse, operand interpretation or
authority. A typed ID can reobserve only its specified family through
its proper owner. A copy of a handle keeps its referent. A distinct cloned
object receives its own identity. A stale ID must never name a replacement.
Placement, availability, verification and mutation require separate premises.

Represent object identity, ownership, mutation authority and established
semantic facts independently whenever their lifetimes or validity conditions
differ. A persistent identity alone grants no mutation authority. Exclusive
access alone establishes no particular object identity. Releasing temporary
access preserves every semantic fact whose premises remain valid.

**Multiple functions, approved direction.** A callable declaration, a persistent
body key, an exclusive point and permission to publish are separate
roles. Calling does not require the definition writer. Ending a visit
does not end an unfinished body. Permit scheduling independently of
borrow lifetimes. See the [comparison and remaining limits](functions/decision.md).

Consider a caller that keeps a block ID, an open block builder and an
integer defined in that block. It lends a writer to a helper, then emits
into another block before returning to the first.

| What the caller has | What it establishes |
| --- | --- |
| Block ID | Which block to resolve. A copy cannot reopen a terminated body. |
| Open block builder | The unique right to finish that body. The module owns the graph. |
| Temporary writer | Access to emit at the admitted position for this loan. |
| Typed definition | Its identity and type. Each use also needs evidence of availability at that point. |

Appending elsewhere can preserve availability at the original block's
end. Adding a predecessor to a join can invalidate a claim that a definition
reaches it along every path. Apply [D12](#d12-preserve-established-facts)
to the particular fact and the change that could invalidate it.

Apply the same distinction to internal helpers under
[D13](#d13-enforce-invariants-inside-the-implementation). A helper with
`&mut T` and another `T` can replace the referent in safe Rust. When a
helper must preserve its caller's destination, establish that guarantee
separately. Check both ordinary and scoped calls, including owners that
share a Rust brand under D7.

For an exact published definition, the working construction contract
preserves identity through predecessor sealing and function completion.
An editor may retire a definition. Following replacements requires a
separate, explicit contract. See the [current PHI behavior](README.md#incoming-values-and-the-lifetime-of-a-phi).

**Approved SSA identity direction.** An exact LLVM ID resolves to the original
object or fails. An SSA variable identifies a declaration whose binding
is read at a program point. Where persistence of a particular earlier
operand is useful, a distinct typed SSA definition key may identify
that operand across authorized simplifications. Only explicit SSA
resolution follows them. Rebinding the variable cannot change the
capture. Equality and hashing, if offered, use the immutable source key.
Availability at a new use is a separate premise. Keep temporary operands
usable directly in arithmetic. Require no capture for ordinary emission.
Copying application data neither duplicates a writer nor restores an
earlier set of graph facts. Moving the owner preserves its identity.
Keep provisional automatic PHIs private. Limit simplification history
to construction and make that boundary explicit. Exact LLVM IDs
must remain independently usable after the owner releases that history.
See the [consumer experiment](growth/lineage/README.md#retaining-an-earlier-read)
and [settled lookup](growth/lineage/README.md#releasing-ssa-history).

**Approved declaration rule after bc72da1c.** A declared parameter is identified by its
particular block incarnation, signature and ordinal. Keep its exact PHI
alive during construction even when a computation may use a simpler
equivalent operand. No separate public handle is required. If a distinct
editing contract removes an object, the historical ID never follows an
alias. The graph grants exclusive SSA attachment before the first block.
The [competing-author example](mixed/README.md#two-first-writers-and-heterogeneous-arguments)
shows why absence of a body does not imply absence of an author.

**Approved application boundary.** A caller may independently copy
its facts, deferred tasks, variable IDs and retained operands. Applying
a path assignment is an explicit write at an admitted point. Joining
paths associates each incoming operand with its actual source. Neither
copying a task nor moving the owner can change an existing binding.
The application decides when its plan is obsolete. The graph enforces
the legality of every resulting IR operation. See the [forked caller](growth/lineage/paths/README.md#forks-belong-to-the-application).

### Downstream design test

**Proposal for review.** Design public primitives so a downstream crate
can express its own abstractions in safe Rust while retaining the IR
guarantees on which they depend. Keep the authority to establish an IR
fact with the code that can justify it.

Try the [queued block example](README.md#application-state-across-builder-loans)
from outside the library. Can a frontend keep named, typed operands across
ordinary and scoped builder loans? Can it do so without private access,
repeated availability checks or the ability to certify an arbitrary ID?
Leave variable names, storage policy and update syntax to the application.
This is a test of the public boundary. The location of supporting adapters
and the need for an additional doctrine remain open.

## D17. Validity by construction

**Approved objective.** Every completed module produced by the IR builder
must be structurally valid for the supported LLVM revision. Each accepted
operation must preserve established facts and record unfinished work.
Eliminate a redundant finish call wherever the construction itself
establishes completion. Use an infallible transition where the
representation establishes every prerequisite. Verifier elimination
requires independent evidence. The [emission trials](emission/README.md)
explore signatures. No particular public API or implementation is approved.
Make incompatible operations
unrepresentable wherever practical, including inside the implementation.
When a fact depends on discovered input, establish it at the boundary
where the required evidence becomes available and preserve it.

An unfinished builder may owe work. Record that work in the owner.
Reject known contradictions before committing them. An edit that can
invalidate a guarantee needs the corresponding authority and must
account for affected dependents. Never complete an unfinished graph by
silently changing the program.

For example, adding a branch to a block can also add a required incoming
value. Commit both together. Supplying a later block body can discharge
an obligation. Forgetting the body's writer cannot do so.

Eliminating a redundant final walk is an engineering objective. The
[rule review](validity/README.md) shows why the published D8 remains
necessary today. An implementation needs evidence for the entire route,
including late metadata, alternative writers and publication failure.
Never gain infallibility by panicking, discarding work, inventing a
terminator, or renaming a final check. Both exclusive and scoped
construction must obey the same rule. See the [investigation](validity/construction/README.md).

### Proposed stronger wording after the construction trials

* **D1 and D2.** An irreversible operation consumes the unique authority
  for that transition. Return the completed object or the actual next
  builder. A valid prefix may still need input. Drop, unwind and forgetting
  a handle never supply that input. Keep accepted work with its owner.
* **D4, D7, D12 and D13.** Preserve exact type, role and origin through
  storage, folding, use registration and scoped returns. Require evidence
  of availability at the use. Check only missing facts when admitting
  external or dynamic operands. A matching Rust type or lifetime alone
  cannot establish identity across independent owners.
* **D5 and D17.** Admit a change at the earliest point its preconditions
  are known. Publish related definitions, uses, edges and invalidations
  coherently. Preserve a valid state on refusal. A late predecessor may
  extend a PHI without reopening the body. It cannot invalidate a fact
  already promised permanent.
* **D14 through D17.** A caller constructing ordinary IR owes no extra
  ceremony once the terminal operation establishes completion. The owner
  holds genuinely pending work. An infallible transition must be total
  on admitted inputs under the documented resource model. No hidden
  panic, implicit repair, discarded prefix, invented IR, callback during
  partial publication or deferred substitute check. The same bar applies
  inside the implementation and to ordinary and scoped writers.
* **D8.** Keep verification for unsupported proofs, including arbitrary
  edits and unverified imports entering verified-only operations. Exempt
  a construction route only after accounting for the supported LLVM
  revision, every relevant predicate and every path that can break it.
  Retain independent differential checks.

These are proposed amendments. See the [rationale and acceptance
criteria](validity/construction/recommendation.md). The existing public
doctrines still govern production.

## Related question for D8

External IR can parse into an unverified module for inspection. Verification
establishes the prerequisites of verified-only operations. The earlier
[module naming proposal](decisions.md#module-admission) remains open.
A caller may drop or forget a writer in safe Rust. A consuming terminator
alone cannot prove that a whole function is complete.
Structural validity also leaves separate questions about LLVM semantics
such as poison, target restrictions and runtime behavior. The stronger
contract has not been established by the isolated models.

## Publication totality

**Proposed clarification after b4e4bdb9.** Apply D12, D13 and D17 to
the whole authority during which a direct operation can be called.
An earlier refusal may leave that authority usable only on a coherent
prefix. Before granting it, exclude every reachable sibling path that
can leave an interrupted owner, or prove total commitment or exact
restoration for that path. An error type on the sibling, a short
reborrow or an outer closure does not establish this property.

Decide all known contradictions when their premises first meet. Include
the transitive requirements of automatic definitions. Preserve genuine
incompleteness while a valid extension is possible. Prepare and install
dependent records without downstream execution, including destruction.
A committed operation survives a subsequent notification failure.
Separate ordinary allocator policy from representability, target limits
and recoverable resource contracts. Preserve D5 structural registration,
D7 owner admission and D8 verification independently.

See [the publication study](publication/decision.md) and
[operation matrix](publication/matrix.md). The recommendation has no
effect on published doctrine or the current production guarantees.

## Proposed scope of D10

This direction and the [D7 amendment](architecture.md#d7-admit-the-actual-owner-before-lookup)
are approved for the proposal after 31f5d754. Publication remains pending.

A safe llvmkit call must preserve Rust safety and the structural rules
of the LLVM operation. It must never introduce an unstated assumption
about the user's program. The ordinary operation carries LLVM's documented
execution semantics, including poison and undefined behavior. A verified
module alone gives no guarantee that every execution is defined.

For example, the builder can emit unsigned integer division of two
matching integers without demanding that the caller prove the divisor
nonzero. A type mismatch remains an error. The caller chooses whether
to branch around a possible zero divisor. See the [folding comparison](decisions.md#folding-and-defined-behavior).

Keep defined source behavior intact. For example, [x86 DIV](https://www.felixcloutier.com/x86/div)
raises a divide error for a zero divisor, while [LLVM udiv](https://releases.llvm.org/22.1.0/docs/LangRef.html#udiv-instruction)
has undefined behavior for that input. A frontend preserving x86 faults
must account for the difference. llvmkit should never infer the source
language or machine from an LLVM instruction.

This would narrow the existing D10 claim about generated code. The
published doctrine has not changed.

## D18. Panic freedom across safe calls

**Proposed, awaiting review.** This is a host execution property,
independent of IR validity, verification grade and guest behavior.
For every safe public call and every state reachable through safe use,
including invalid requests, incomplete or unverified input and abandoned
loans, LLVMKit must cause no runtime panic or intentional termination.
Apply this to the transitive implementation, generated code, error
paths, dependencies used on LLVMKit's behalf and cleanup, in every
supported build configuration. An internal invariant is an obligation
to establish. It is never a license for an unchecked operation.

Represent impossibility structurally. Reject incompatible static inputs
at compile time. Decide genuine dynamic failures at the earliest boundary
with enough evidence. Preserve established facts. Return directly when
all effects are total under those facts. The same panic rule applies to
fallible methods. Do not achieve it by aborting, catching a panic,
substituting a value, discarding work, postponing a known failure,
spinning or depending on release optimization. No public panicking
twins, runtime assertion exceptions or production `unreachable!` arms.
An unreachable check in a dependency requires a reviewable proof for
the exact reachable calls and configurations.

Downstream code can fail or unwind. Confine it, including destruction,
to boundaries where the graph is coherent. Preserve the committed prefix
and propagate typed failures or unwinding according to their origin.
Ordinary allocation failure for a valid layout follows the documented
host policy. Process survival under external resource exhaustion or a
second user unwind cannot be promised. Impossible layouts, count limits,
predictable depth hazards and internal borrowing conflicts remain
LLVMKit obligations. No deliberate resource failure is an error channel.

See the [acceptance criteria](panic-freedom/acceptance.md),
[boundary analysis](panic-freedom/boundary.md) and
[research status](panic-freedom/README.md). These are proposed gates.
Current production does not satisfy this doctrine.
