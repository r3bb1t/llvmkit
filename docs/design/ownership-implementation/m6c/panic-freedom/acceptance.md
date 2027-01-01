# Proposed release gates for host panic freedom

**Historical gate study.** The [consolidated gates](../architecture.md#ci-acceptance-gates)
now govern the proposed migration. The old approval step is complete.
The workspace inventory and implementation steps remain outstanding.

[Approved D18](../architecture.md#d18-panic-freedom-across-safe-calls) is
an independent requirement. D10 covers the semantics being modeled.
D13 concerns what an implementer may express. D17 governs valid
construction. A compiler can satisfy all three locally yet panic on
a capacity calculation, an error path, a foreign ID, a sink or Drop.
This is why a separate rule is useful.

## Original recommendation

Keep direct emission as the goal. Require a **total operation for the
admitted domain** before advertising a direct signature. Reconcile
AGENTS.md lines 29, 82, 294, 501 and 514 with this rule at adoption,
including the retired view exceptions, named invariant traps and
`Module::dynamic` description. Keep the published D1–D11 unchanged in
this research. Preserve upstream file organization and D11 evidence.

| Proposed call | Required evidence before it can return directly |
|---|---|
| `entry.int_add(x, y) -> Int<...>` | Both operands available in the same position, exact shape, trusted total fold, total materialization and closed registration. A reused value has no fresh instruction identity or name effect. |
| `entry.load(p)`, `entry.store(v, p)` | An admitted interpretation and settings with enough storage and registration for the particular IR operation. Guest pointer validity at execution is a different matter. |
| `entry.ret(v)` | The return type, availability, terminator restrictions and all structural effects are established. Consume the writer. Completion of unrelated open blocks is independent. |
| `root.resolve(id)` | For an independent ID, **retain a specific error** for wrong owner, deleted object or interrupted state. No panicking shortcut. A local projection reuses its proof. |
| `create_replicated_mask`, `create_interleave_mask` | A repeated description can be direct. Interleave admits the lane range first. Contiguous materialization admits host layout. No blanket error on subsequent iteration. |
| User-provided name, shape, conversion, custom substitution or iterator | A new fact can need admission. A user callback can also unwind. Isolate that execution and validation from commitment. Caller panic potential alone does not demand a fabricated Result. |

Apply the same test to each row of the [instruction matrix](../publication/matrix.md).
The new example does not approve any production method by analogy.

## Required evidence per implementation or upstream port

1. **Map the input domain.** Record the precise LLVM version, file,
   symbol, flags and upstream tests. Include assertions, llvm_unreachable,
   cast/dyn_cast, invalid sentinels, narrowing, signed/unsigned arithmetic,
   allocator assumptions and implicit destructor behavior. Identify which
   premises the C++ caller establishes and where Rust supplies them.
2. **Choose the right boundary.** Use sealed typed evidence for
   impossibility, an explicit diagnostic for a real dynamic refusal, an
   exhaustive representation for meaningful LLVM alternatives and an
   independent verifier for defects. An unknown input cannot become an
   unchecked enum. An optimization declining to fold may emit the original
   instruction only when that is the specified outcome. Do not lose errors.
3. **Account for all effects.** Record owner and lifetime, authority,
   availability, layout bounds, interning and names, folding, reverse
   edges, counters and side indices. Include every sibling operation,
   externally supplied trait call, diagnostic, early return, callback
   destructor and implicit cleanup edge. Annotate the first visible
   mutation and prove every subsequent step total or preserve exact
   interruption semantics outside the direct issuer. No callback or
   allocation in a joint write whose correctness depends on completing.
4. **Supply an argument for each residual.** Record root, call chain,
   predicate, source/version, invariant, who establishes it, how
   extension and forgetting affect it, why cleanup cannot break it and
   the negative test that detects drift. A reachable panic blocks the
   API whether or not its return type is Result. An unresolved callee
   blocks certification until reviewed. A symbol-name allowlist is
   insufficient.
5. **Lock behavior independently.** Register upstream-derived tests and
   Rust-only controls with provenance. Include maximum and first
   unrepresentable counts, empty and duplicate operands, wrong identity,
   stale observations, interrupted and repeated visits, consumer Drop
   and custom folders. Compare internal state as well as emitted LLVM,
   verification, use-list order and defined execution outcomes. Include
   a deliberately wrong implementation which the checks reject.

## Automated checks to stage before claiming coverage

| Gate | Enforce | What remains for review |
|---|---|---|
| Source and expanded code | Pin Rust, Cargo.lock, features and targets. Deny new production panic macros, unwrap/expect, unreachable and placeholders. Audit assertions, explicit termination, arithmetic, indexing and narrowing using compiler-aware rules including macro expansions. Keep forbid(unsafe_code). | A const-only failure or independent test is different. A blanket ban on all arithmetic would also reject proven formulas. Inspect the bounds, avoid lint suppression. |
| Build matrix | Run debug with assertions, workspace release, and optimized checked release with overflow checks enabled. Also exercise shipped configurations, supported widths, platform and feature variants. Compile external positive and rejection controls. | Passing one monomorphization says nothing about another. A 64-bit run cannot validate 32-bit layout. |
| Call analysis | Inventory critical ordinary and scoped roots, error, printing and Drop paths. Instantiate real consumer types. Inspect preoptimization MIR and optimized IR, indirect targets, allocator calls, cleanup and final linked code where feasible. Compare new residual sites and unresolved edges to reviewed records. | The prototype inspects the LLVM call graph of particular crates. MIR, cross-crate linking and exhaustive monomorphization coverage remain implementation work. An optimizer may delete or expose a path. |
| Behavioral negatives | Run bad controls in child processes. Require the precise failure reason, successful neighboring cases, and mutation detection. Inject failures at genuinely open boundaries and observe post-state externally. | Catching external test unwinds can inspect state. It cannot establish library totality, catch all aborts or make an interrupted operation valid. |
| Mathematical and bounded checks | Prove local bounds, disjointness and progress. Enumerate small cases against an independent model. Where useful, add bounded model checking for carry chains, aliasing and indexed stores, with explicit unwind bounds and negative mutations. | The finite enumerator was run. No external model checker, full formal verification, sanitizer or Miri result is claimed. Induction over loops and validity of dependency contracts still need review. |
| Cost and portability | Count checks, allocations, dynamic borrows and re-admissions. Measure the same release workloads including high fan-out, frequent resumption, mixed SSA and large literals before replacing storage. | The local timing sample establishes neither parity nor a regression budget. Keep direct calls free of repeated proof work. |

Fail a change that introduces a new unreviewed route. During migration
track each old site explicitly, prohibit growth and withhold the
production guarantee. Retire a record only after replacement and
regression coverage. Repeat after rustc, std, dependency or upstream
changes. These are proposed CI requirements. No workflow was modified.

## Work identified before adoption

1. **Before promoting the rule**, agree on the failure boundary,
   retire the obsolete exceptions and establish a migration inventory
   for all shipped crates. The measured counts cover the default IR
   library only. Keep PF-1 and PF-2 open alongside the earlier
   [production findings](../production-findings.md), including
   DemandedBits, the same-space cast, stale SSA and typed br_call.
2. **After separate implementation approval**, fix the two demonstrated
   failures with the smallest API that represents their domains. Replace
   panic-bearing projections at issuance. Recheck both the direct and
   admission surfaces.
3. **Before promising direct publication**, demonstrate stable indexed
   storage, efficient resume, persistent owner and revision identity,
   total interners and closed installation in the actual graph. Include
   late edges, SSA cascades, mixed public PHIs and multi-function
   publication. The single-block prototype is deliberately narrower.
4. **Before a release claim**, close the dependency and configuration
   inventory, run the gates above on the composed implementation and
   publish the exact covered surface and host policy. Leave consolidation,
   production and M7 paused during this review.
