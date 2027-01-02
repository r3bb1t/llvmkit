# Performance architecture recommendation

The normative input is [the consolidated proposal](../architecture.md)
with [the approved consumer directions](../consumer-review/REVIEW.md).
The following is a physical design derived from the measurements. It is
a proposal for review, with the D18 gate still closed.

## An add with two available, admitted, nonconstant integers

| Time | Establish or maintain | Representation |
|---|---|---|
| Compile | Scalar shape, exact width where static, legal flags, output projection, operand roles and allowed emitter operations | Handwritten entry point and one operation-family rule. No second registration table or public erased path |
| Module and declaration | Exclusive owner, type and constant interning domain, function signature, nominal schemas, address spaces and immutable facts | Stable owner domain, typed entries and shared immutable handles |
| Block and visit | Function and insertion authority, append epoch, dominance at this source, available inputs, dynamic equality where applicable, writer and publisher compatibility | Short exclusive reborrow, persistent IDs at entry. Reuse an invariant local position and exact result witness |
| Each add | Determine whether the selected folder can act, prepare storage, create the exact instruction/result ID on insertion, publish the opcode, parent/order, type or reconstructible type, two occurrences, reverse heads, dirty/freshness effects and new tail | One prepared install under one publisher. Each definition's old head, if present, must still be detachable. The right edge can refer to the first occurrence even if both operands are the same |
| Uncommon | A constant or user fold, fresh type, new segment, naming collision, metadata, insertion before a member, variable arity, outstanding edit matches, observers, block arguments or SSA effects | Keep the cold state optional. Maintain all applicable facts before the operation becomes observable |
| After a compatible write | Existing location, schema, owner, mathematical equality and source-specific availability evidence remain established | Extend, never scan a prefix to re-admit old operands. An immutable observation has no side effects |
| After incompatible editing | A stale position cannot be used. Re-admit when required. An ordinary persistent ID cannot redirect | Kill local evidence by exclusive transition. Only invalidate affected matches and relationships. Track analysis validity separately |

If the folder only handles literal pairs, a witness that at least one
input is nonconstant can prove decline. A custom folder allowed to
substitute other available values must still be called, with its normal
responsibilities. Type and availability are insufficient proof of a
rewrite's truth. Ordinary built-in folding, names and the inserted versus
reused distinction must still agree. The kernel has no custom-folder
implementation.

## Proposed physical split

1. **Keep a compact identity directory at the owning graph.** Public
   typed IDs keep domain and liveness semantics. Private local references
   use typed offsets minted only by this domain. The production slot is
   already only one word. Do not copy a public owner or generation onto
   every edge. A function-local offset is meaningful only in that
   function. Cross-domain references to module constants, globals and
   callees must name the owning module object. They share its authoritative
   use head. A module publication reborrow covers those writes too.
   Measure any new directory lookup against keeping module-wide slots.
   Prefer the latter until a per-function split wins under interleaving.
2. **Use dense typed rows on the common path.** A compact per-value entry
   identifies the payload class, liveness and reverse head. Keep an
   ordinary instruction's parent, opcode, shape reference, flags, order
   links and fixed roles near the write. Use inline occurrence links or
   a typed range into an occurrence store. Omit *only* derivable state.
   Separate cold EH/call data, uncommon type and constant payloads, names,
   metadata, debug records, retained match state and optional SSA from
   a hot arithmetic row. A pointer schema is independent of address
   identity and the execution guarantees of the access. Any non-derivable
   dynamic schema must survive in the appropriate authoritative entry.
   Splitting one discriminated union alone leaves other large variants.
   An extra lookup for every valued operation is also expensive.
3. **Make the operand occurrence the unit of linkage.** A forward role
   denotes one defining slot plus its reverse threading. A reverse head
   identifies the user and role without rebuilding an index by user.
   No duplicate array of untyped operand IDs. For fixed roles the locator
   can be computed. For variable roles retain stable occurrence identity
   through growth and ordering changes, e.g. a separate dense slot and an
   ordered list of locators for the instruction. Reserve before installing
   links. Moving a variable payload cannot change the identity of a PHI
   incoming edge. Include metadata, debug, constants and globals with
   their existing distinct edge kinds. Public traversal classifies roles.
   No privileged unchecked deserialization path.
4. **Keep order explicit.** A pair of local previous/next instruction
   links supports moves and removal. Append writes through the existing
   tail. Only proof of fresh membership discharges the old-member lookup.
   For uses, insert at head in the authoritative operand visitation order.
   Preserve multiplicity, predecessor roles, assignment in place,
   permutation, nearest matching occurrence where required, RAUW and
   erasure. If an API removes by user without a role, a direct link alone
   cannot give constant-time search for the first of many duplicates.
   Route role-known edits through occurrences and retain an index only
   where an actual role-unknown contract or measured workload requires it.
5. **Choose growth by measured tail and slack.** In the approved
   exclusive architecture, short observations end before relocation, so
   contiguous rows are the first experiment. Reallocation is safe only
   after eliminating all longer-lived internal references. Keep segmented
   storage as the alternative for stable loans, unacceptable growth spikes
   or layouts exceeding a single allocation. Page directories need their
   own checked layouts. No truncating u32 slots, no sentinel that aliases
   a real object, no fixed number of segments. Use native-sized indices
   first. A compact lane needs lossless promotion before overflow, including
   every relationship and pending identity. Empty inline records, a
   256-element page and one particular split are measured here. No optimum
   page size or cache-line arrangement follows from that alone.
6. **Keep creation independent of reclamation.** An append stream need
   not allocate generation state for slots it never reuses. Tombstones
   are a control. Recycling physical storage requires unlinking every
   occurrence and invalidating edit and availability evidence before
   reuse. Never reuse a reachable logical identity. Prove nonwrapping
   behavior or permanently retire the exhausted physical entry. Bench
   repeated insert/erase churn and live memory, including retained IDs.
   No address-derived identity.
7. **Make the common path short by construction.** Concrete type/role
   preparation outside the storage kernel is statically dispatched.
   A private operation-specific request owns the prepared result and
   required authority. The storage layer has no independent choice of
   marker or result ID. Share non-generic installation code where code
   size warrants it. The caller boundary experiment places a cost on
   failed inlining. It does not justify pervasive forced inlining. Keep
   the current upstream file correspondence and independent verifier
   instead of a parallel fast IR to be converted later.

Upstream's fixed operands, cheap links and intrusive order explain why
a large object hierarchy can still be efficient. Raw pointers, virtual
dispatch in some paths, inherited object layout, separate allocation
per instruction and manual ownership are not LLVM IR semantics. Dense
IDs can avoid separate allocations and fit more complete records into a
working set. Cranelift separates primary entity storage, side maps,
layout, instruction results and pooled variable lists. Its typed keys
demonstrate the indexing concept. They cannot by themselves encode
LLVMKit owner, exact schema, use order, freshness or interruption.
The entity experiment exchanges only the storage container and keeps
the same LLVM-shaped graph. Rust's typed IndexVec offers the same
distinction between a key category and an owner.

## Safe transition and D18

* A request either prepares all resources and effects, or refuses
  before the first graph write under an existing, justified contract.
  There is no deferred missing edge or delayed materialization. A fresh
  stamp or version is only required by a real live observer. Preserve
  established module freshness and edit-target semantics even when no
  analysis is running. Operation-specific absence can be cheap.
* Capacity and layout arithmetic are separate from mathematical
  arithmetic. A representable allocation under the accepted allocator
  policy is different from deterministic capacity overflow. A path
  with possible layout refusal cannot become direct just by using
  `Vec::push`. Eliminate the representational limit or use an already
  justified admission. Document guard proofs per target. The i64
  model explicitly propagates reserve errors. This **does not** change
  the accepted public API. The final total representation remains an
  engineering prerequisite. Never introduce a public reserve dance.
* No external callback, arbitrary destructor or reentrant argument
  conversion between installation writes. Do fallible folder, schema
  and name work before this interval. Invalidate observers and set the
  coherence guard before the first affected mutation. Publish the exact
  state before clearing it. Preserve an earlier committed prefix and
  contain an interrupted install. Borrowed authority must not depend
  on a destructor to regain correctness after forget. No transaction
  rollback allocation, hidden retry, catch-and-ignore or unchecked link.
* The closed kernel's checked branches either return an explicit failure
  or operate on a proven state. The old head was installed by a live
  occurrence. A coordinate names a role in a row already appended. After
  a successful reserve with no intervening storage operation, push fits.
  A nonzero-sized 72-byte row leaves space in usize for twice the dense
  index on this target. The segmented implementation checks separately.
  The only modular arithmetic is the requested LLVM integer result.
  The two-role test rejects a live target's erasure and a forward
  replacement. Its faulty-link injection is an internal test hook.
* A diagnostic use of a global atomic in a one-block graph is **not**
  the production owner protocol. An atomic, a timestamp, generation
  exhaustion or a forgotten guard cannot justify a hidden panic.
  The compact model's constant map, compilation modes, internal privacy
  and transitive destruction, plus the production crate's existing panic
  exceptions and open defects, still require D18 review. No panic grep
  can replace a proof. See [the retained review](../panic-freedom/README.md)
  and [the defect register](../architecture.md). No disposition of any
  old defect changes here.

## Implementation and acceptance sequence

| Order | Experiment to promote after approval | Required evidence before promotion |
|---|---|---|
| 0 | Fix outstanding correctness findings, establish compiler controls and independent workload oracles | Re-run every affected case and D18 ledger. Reproduce this baseline on isolated hardware with exact revisions |
| 1 | Exclusive root, slot domain, local availability and operation-driven prepared installs | Cross-owner and stale-ID refusal, forget, failpoints at each install step, retained evidence counters and final valid IR |
| 2 | Dense binary row, explicit order and indexed occurrences, attached to real names, folder, module authority and analyses | Compare unchanged, isolated changes and combined on all A–I and sparse workloads. Hold evidence reuse, dead-ID and publication semantics constant |
| 3 | Variable arity, type and literal interning, metadata, calls, arbitrary shapes and typed memory | Verify edge order/multiplicity after permutation, replacement, cancellation, mixed PHIs, repeated switch targets, cross-function constants and globals |
| 4 | Deletion, reclamation, deep teardown, allocator variance and compiler size | Bound memory under churn, ensure no wrapping, observe peak and retained bytes, check stack and unwinding in debug and checked release |
| 5 | Audit full consumer performance and compare LLVMCore and matched native builds on more than one machine | Independent semantic execution, pass/MemorySSA, full lifting and frontend traces, query latency, profiling and source review |

**Gates.** Reject a timing run with unequal semantics or mismatched
pairing. Preserve its failure evidence. No fewer than 20 verified release
pairs per comparison. Use at least six independent balanced restarts
and hundreds of pairs for cheap loops, then increase sessions for wide
intervals. Predeclare sample counts. Preserve raw order and exclusions,
per-session and per-placement estimates and both clocks. Investigate
any one-sided 95% upper ratio over 1.05 against the matching current
builder. Never let a favorable total hide a regressed phase. Hold
latency, large-graph growth, peak/retained memory and compile-size
regressions for review as well. Require no allocation on a warm fixed
role projection and no redundant identity/equality/availability admissions
or whole-prefix scans. Test variable-size transitions at boundary sizes
and both system and alternative allocators. Failing a correctness,
identity, panic or verifier gate prevents promotion regardless of speed.

Use 2.0, 1.25, 1.0 and strictly below 1.0 as independent target ratios
against the appropriate LLVM reference. Require an upper interval
within the relevant band on representative equivalent workloads, with
unchanged semantics, no material cost shift, repeated machines and
independent reproduction before claiming parity or leadership. The
restricted graph and partial controls cannot qualify. No CI changes here.
