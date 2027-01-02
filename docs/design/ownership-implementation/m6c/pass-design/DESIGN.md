# Transform valid IR without losing the reason it is valid

**Proposal for review · no production authority.** Base [2e9f1245](https://github.com/r3bb1t/llvmkit/commit/2e9f12457f9dcd0e75ce3babb3ec89808fee7529). Read with [the proposed D1–D18 specification](../architecture.md), [consumer review](../consumer-review/REVIEW.md), [primary sources](SOURCES.md), [numbers](RESULTS.md) and [replay](REPLAY.md). No M7 or published doctrine changes. The experiments have different boundaries. No binary demonstrates their full composition.

## One change, four different questions

Consider folding `%a = add i64 %x, 0`, then deleting `%a`. The user of `%a` now uses `%x`. What follows?

| Question | Answer in this example | What could defeat it |
|---|---|---|
| Can an LLVM verifier still accept the graph? | Yes for an ordinary integer use with the right placement and all references repaired | A restricted operand, wrong incoming edge, metadata reference or missing user |
| Does the replacement implement the intended program? | The plain add-zero identity is a built-in rewrite with separate semantic evidence | An arbitrary well-typed substitution can change output. Two valid controls returned 6 and 7 |
| What observations are still current? | The block dominator relation survives. The old operand target, instruction membership and some value analyses expire | A captured target A → B → A still has the wrong occurrence history |
| Can anyone observe the change? | Only after forward roles, reverse occurrences, identities, freshness and maintenance agree | An interrupted publication must exclude all normal access, including cache hits |

**Conclusion.** Structural legality is closed under composition of transitions that actually establish their postconditions. A full walk adds no new logical premise to such a transition, though it still independently detects implementation mistakes. A pass being written in safe Rust, having a name, returning success or claiming preservation proves none of those postconditions.

### Derivation and boundary of the proof

Let each verifier obligation have a predicate and its actual inputs, including the absence of competing definitions or additional uses. Begin with a current admitted graph. For an edit:

1. Establish exact owner and live incarnation before interpreting a compact coordinate. Capture the precise operation, location and roles. Admit dynamic preconditions under one exclusive owner. Reborrow static evidence only within its domain of stability.
2. Enumerate inserts, removals and writes including reverse dependencies, index membership, order and negative facts. New obligations must be established. Removed objects must have **no surviving obligations referring to them**. Unaffected predicates retain identical premises. Each affected one has a construction proof, a bounded independent check, or no fast path.
3. Preflight genuine refusal, capacity, layouts, stamps, local availability, all incoming edges and obligations of compound changes. Validate final relationships before irrevocable publication. Keep the approved allocation policy. Retire a generation or use a wider checked representation before reuse. No wrapping, bounded public ID domain, or consumer reservation protocol.
4. Commit privately under one authority. Register all occurrences, including repeats and non-instruction roots, by the structural registrar. Retire exact identities, advance affected relationship versions, update indexes and either maintain or expire cached answers. Set coherent/current last. Old readers cannot coexist with mutation. No user callback, destructor, allocator growth or fallible validation in the target commit kernel.
5. Compose by induction. A skipped item in step 2 invalidates the argument even if every operation that was enumerated is perfect. Independent verifier logic must remain capable of finding errors in the registrar, role maps and closure calculation. Never generate the sole oracle from the same tables.

Traversal of reverse dependencies can be proportional to all uses, even for one edit. “Bounded” means by the affected obligations, not constant time. Broad changes can reach an entire module. If a smaller complete region cannot be established, take the existing unverified route or reject the operation on the restricted editor. An unknown writer cannot borrow the restricted route and defer validation.

## Which checks belong where?

| Transition | Required evidence at the boundary | Current-state verification policy for the **new** route |
|---|---|---|
| Observe, unchanged query, built-in fold yielding an existing operand without graph changes | Coherence, exact owner, availability and operation eligibility. No hidden name creation, uniquing with users or structural writes | Carry unchanged. Creating new shared constant users is a separate effect |
| Append/insert a typed plain arithmetic operation in a legal gap | Complete instruction schema, flags and availability, legal non-PHI/non-pad region, placement constraints including surrounding instructions | Constructor and registrar discharge covered rules. Gap admission can be dynamic |
| Replace one left operand | Live operation incarnation and exact role stamp, equal mathematical type, eligible value, dominance at this actual occurrence | Reuse known facts. Recheck uncertain relationships locally. A PHI reads on the predecessor edge |
| Delete a use-free plain add | Every required reference accounted for, legal adjacency after removal, retire forward and reverse links and positions | No whole walk on a covered grammar. General DCE additionally needs side-effect, exception and execution semantics |
| Replace all uses | Enumerate affected occurrences, dependent constants and shared roots before commit. Distinguish repeated uses and PHI associations. Preflight each placement and role or use a demonstrated family lemma | Proof and checks scale with affected users. No generic same-type exemption |
| Collapse equivalent edges and PHI | Maintain edge multiplicity, PHI groups, address references, dominance and branch semantics together | Private compound operation. A nonempty external reference list defeats a supposedly local deletion |
| Change CFG, move code, split block, change exception edges | All successor/predecessor and PHI relationships, entry, reachability, dominance of prior and new uses, pads, indirect branches, callbr/invoke, loop constructs | Recompute or maintain necessary structural facts. Initially use independent function plus external-boundary admission only with an exhaustive boundary. Otherwise use full route |
| Change global initializer, linkage, signature, attributes or shared metadata | Reverse references through aliases, globals, calls, constant expressions, intrinsics, metadata, uniqueness and module tables, including negative constraints | Follow shared dependencies. A type-correct initializer for an ordinary definition can be illegal on a common global |
| Unknown import, arbitrary low-level pass, unsupported effects, uncertain dependency coverage | Inspectable coherent IR or independently recovered coherent state | Existing D8 full verifier before verified access. Explicit audit and verify-each remain available for **every** mode |
| Incremental construction or multi-edit intermediate with a hole | Exclusive construction authority, explicit open obligations. No closed-state promises for the hole | Use D17 construction or private preparation. Never hand out a verified view into a temporarily broken body |
| Interrupted commit | Quarantine. Recover private coherence via a justified repair/discard path before admitting inspection | A structural verifier cannot repair inconsistent internal use lists. Independently reverify coherent recovered IR unless a stronger proof exists |

[LLVM negative pairs](evidence/limits.txt) reject a duplicate predecessor with differing PHI values, a forward use, an ordinary add between a musttail call and its return, a non-immediate intrinsic operand, an alias of a declaration and a nonzero common initializer. A locally valid standalone instruction is insufficient. A function-local verifier cannot establish module-level validity just by visiting the function.

## Proposed public experience

This is **illustrative future Rust**, subject to D8 approval and coverage. The exact compiling [consumer](consumer.rs) and [production adapter](lifter.rs) are smaller. Retain the accepted ordinary/scoped emitter and mathematical types. Keep unfamiliar concepts internal.

```rust
let mut m = parse(input)?.verify()?;
m.run(for_each_function((simplify, simplify_cfg, dce)))?;
m.write(output)?;

fn simplify(f: &mut FunctionEditor<'_>) -> Result<()> {
    let mut local = f.local();
    while let Some(add) = local.next_add()? {
        if add.rhs().is_zero() {
            local.replace_add_zero(add.target())?;
        }
    }
    Ok(())
}
```

The illustrative cursor must specify progress after mutation. Prefer a built-in worklist for revisitation. A borrowed add cannot cross an edit. A target records just enough to re-admit its premises. An operation-relative recipe can recheck the required zero fact and select the correct operand internally. A custom substitution has a different spelling and **explicit semantic responsibility**, with identical structural checks. Static proof may remove an error boundary, never the underlying obligation. Pipeline errors include user code and targeting previously captured objects.

The actual model compiles this smaller pattern with ordinary function items, no preservation declarations and no context type arguments:

```rust
fn simplify(e: &mut Editor<'_>) -> Result<()> { e.local().simplify() }
fn straighten(e: &mut Editor<'_>) -> Result<()> { e.simplify_cfg() }
fn dce(e: &mut Editor<'_>) -> Result<()> { e.local().dce() }

// Per function, in tuple order
module.run((simplify, straighten, dce))?;
module.dynamic(&mut [&mut observe_pass, &mut simplify, &mut straighten, &mut dce])?;
```

* An immutable view exposes typed, role-specific borrows. A read-only adapter has no editing entry point. Copying an observation cannot grant authority. No public raw value, user, untyped ID or arbitrary operand coordinate.
* A local editor changes body instructions and exact occurrences, subject to checked targets. A function editor can additionally request compound CFG operations. A separate module editor coordinates module dependencies. Function-local authority may maintain internal shared indexes exclusively but cannot mutate arbitrary siblings through that channel.
* One scheduler hosts static composition, a dynamic list and nested adapters. Keep function-major vs pass-major scheduling explicit. Reordering `A(f0), B(f0), A(f1)` to `A(f0), A(f1), B(f0)` can change visible results. Preserve ordinary Rust functions and static dispatch. Dynamic registration pays only when selected. Keep instrumentation outside private writes, with immutable observations and a defined failure policy.
* For incremental clients, hold a movable owner with graph-owned open/closed state, optional exclusive SSA, retained exact IDs and separate application knowledge. Borrow a block directly or hand the same block to a scoped function. A closure earns its keep for generativity, a temporarily admitted equality, or scoped resource control. It does not need a second instruction API. Ordinary editor methods need no mandatory callback.
* Read an open prefix only through predicates closed under permitted future extension or explicitly historical observations. A closed helper can run local passes while another function remains open. Its callers can rely on the immutable interface. Whole-call-graph and closed-world assumptions require closure or maintained dependencies. Before editing a still-evolving body, limit work to registered transitions that preserve construction commitments. Arbitrary re-entry into a sealed block is not resumption.
* An exact LLVM ID resolves to the same live value or refuses, including after a simplification. Separate explicit construction-bound SSA resolution may follow supported redirects. A frontend can export typed results or domain knowledge and build another module. Fresh owners must reject old handles. No CPU register or binary-specific model belongs in this pipeline.

### Error and ownership detail

An ordinary `&mut` owner API is honest only if every normal return preserves admission and **every** path after a caught unwind excludes interrupted data. Never temporarily expose `&mut Module<Verified>` whose safe readers assume unconditional validity if an escaping callback can leave it broken. Prefer a total callback-free commit kernel. Where an interrupted state is possible, keep a checked owner shell from which a short infallible verified read loan can be acquired on coherence, or use a consuming boundary returning a coherent prefix or a quarantined owner. A callback error after successful edits keeps the prefix. A prepared but unstarted change is discardable. Forgetting the authority never completes a pending transition. No reliance on Drop, catch_unwind, abort mode or hidden repair. The model tests denial of reads after an injected interrupted write. It does not implement full recovery.

### What gets observed and maintained?

Use one private source of mutation facts. Give each subscriber a different interpretation. A stamp is a way to validate a dependency, never evidence of semantic equivalence. There is no need to allocate an event journal on ordinary construction.

| Authoritative change | Structural impact | Typical cache action | Target and identity action |
|---|---|---|---|
| Operand occurrence changes | Check exact role, owner, type, placement and use links | Keep block dominance. Invalidate value/alias/dependence facts reading old or new relation, including absence. Maintain subscribed counts | Stamp that occurrence even for A→B→A. Retain unrelated roles unless a group premise changed |
| Insertion, erasure or motion | Check order, placement and all affected uses | Keep graph-only relations if edges unchanged. Refresh or expire placement and memory-order data | Retire exact old object on erasure. Invalidate gap, position or pattern facts by dependency |
| Edge with multiplicity or entry changes | Reestablish PHIs, reachable definitions and address constraints | Update subscribed adjacency or invalidate. Recompute block dominance lazily or use a proven updater. Loop info and MemorySSA depend on other inputs too | Preserve unaffected labels. Recheck affected predecessor occurrences |
| Read/write, pointer operation, attribute, data layout or metadata | Scheme, address space, legality, shared constraints | Invalidate alias and memory facts using those inputs, even if CFG unchanged. Treat unknown metadata conservatively | Retain exact result where live. Never assume dereferenceability from a schema |
| Symbol, signature, shared constant or initializer | Follow transitive users and module rules, including lookups previously absent | Invalidate affected consumers across functions or fall back to module state | Recheck referenced contracts. Exact identity need not change with contents |
| Unclassified effect or failed maintenance | Independent admission if validity uncertain | Evict affected results or whole cache, quarantine incoherent state | Never relabel arbitrary old evidence current |

**Downstream analyses.** Provide owner-local lazy analyses keyed by provider, exact owner/incarnation, subject and immutable configuration. Default to uncached for impure or external-state-dependent functions. A closed read interface can automatically record current inputs and conditional read order, including queries of other queries. Make child dependencies transitive. Support missing keys, changed branch conditions, negative results, cycles and failure. On an uncertain read use a whole-owner dependency or skip caching. A pure untracked graph reader can use a whole-owner stamp. Any influence outside tracked graph state needs an explicit immutable input/version or uncached execution. Rust function pointers do not prove purity. Never use an arbitrary third-party answer as structural authority. A pass author's manual “keep” cannot override these constraints.

Prefer lazy recomputation by default. Incrementally update frequently used results with a complete private transition and fresh comparison oracle. Compare the **entire observable result**, including identity and multiplicity, before cutting off propagation. Equality by count or hash alone is insufficient. A failed updater cannot leave a current bit. A demand-driven updater may mark affected answers dirty synchronously and repair on access. Charge that access to the workload. Independent shared reads can have isolated scratch and no graph mutation. Parallel execution requires genuinely shareable immutable storage or independent owned snapshots, explicit joining and resource/error contracts. No mandatory locks or assumption that the current graph is Sync.

## Integration with stamped storage

1. **Start with the publication boundary.** Freeze an exhaustive writer/role register per supported LLVM revision. Separate member validity, independent verifier premises and semantic tests. Keep all existing audits on during migration. Cover recovery, failure and direct construction as well as pass adapters.
2. **Use one graph.** Keep the proposed stamped dense rows for the hot body, cold variable-arity payloads and shared indexes. Keep persistent owner/incarnation outside compact coordinates after admission. Avoid eagerly appending analysis state to the 48-byte row. No model here proves that width for full LLVM. Implement address, PHI, metadata and use registration in the same writer. One canonical edge with derived reverse links. No verifier-side graph copy.
3. **Start narrow.** Cover pure scalar insertion in an admitted gap, checked operand substitution and dead arithmetic erasure. Track occurrence stamps separately from placement and CFG state. Shadow with independent full verification and use-list oracles. Audit cost without hiding cold work. Unsupported cases stay explicit.
4. **Separate analysis data.** Key per-function caches directly, avoid scanning unrelated cached entries on every edit. Split block topology and dominator answers from placement-dependent instruction and PHI data. Use compact local numbers only within a checked epoch. Attach analysis-specific maintenance only on demand. No tree, subscriber list, read log or SSA table for a body with no such consumer.
5. **Extend one proof domain at a time.** Repeated edges and PHI repair, external labels, value references through constants and metadata, shared interfaces, exceptional instructions, then complex memory updates. Include transformations on the approved builder, untrusted imports, swaps, interruptions, exhaustion, aliasing and repeated scheduling. No automatic transfer from the restricted results.
6. **Public rollout is last.** Keep D8's current output contracts until a distinct restricted route earns approval. Maintain full verifier, explicit audit, debug verify-each and external differential coverage. Measure on mixed real code, cold and hot, preserved and expired, small and large. Do not market the prototype time as a production guarantee.

## Candidate doctrine amendments · proposed only

* **D8**. Independent admission remains mandatory at existing boundaries. A separately named, closed transformation authority may carry already established verification only while all affected obligations are proved or independently checked at each successful publication. Every reachable writer including recovery must be covered. Unknown effects require a different route. Approval is required before exposing this exception.
* **D5 / D13 / D16**. Structural registration, exact target expiry, coherence, validity transport and dependency maintenance consume the same authoritative transition. They have separate proof conditions. Pass reports may request extra invalidation, never confer validity, freshness or semantic equivalence. No read can publish changes to the observed IR.
* **D12 / D17 / D18**. Future extension, incomplete construction and private repair cannot silently upgrade evidence. Commit without consumer callbacks. No failure after externally visible partial maintenance. Current access after interruption requires proven coherence. Resource handling, deep traversal, destructor and callback obligations remain in force.

I recommend these amendments over a new pass doctrine. Set performance acceptance gates on **work and coverage** before setting machine-specific latency limits. Zero intermediate full walks for covered sequences, zero unrelated-function rebuilds in a single-local-edit control, exact hit/miss expectations, no allocation for an unsubscribed query system, no stale hits, and maintained-vs-fresh answers at every step. Report p50/p95, cold and hot memory, per-graph work, end-to-end ratios, retirement and teardown in the same run. Reject gains that weaken the checked domain.
