# Publication recommendation for consolidation

**Historical recommendation at 23ae5804.** Follow the
[consolidated contracts](../architecture.md#instruction-and-fallibility-contracts)
for names, owner issuance, admission and publication. The later
[D18 gates](../architecture.md#ci-acceptance-gates) supersede earlier
readiness assessments.

[Signature matrix](matrix.md) · [Current method index](methods.md)
· [Reproduce the evidence](README.md) · [Proposed doctrine wording](../doctrine-drafts.md#publication-totality)

**Preserve the imperative emitter.** Give an admitted block direct
unnamed arithmetic, typed accesses, established projections, ordinary
fully bound calls and consuming local terminators. Keep narrow errors
where an external fact or a dynamic relationship is first learned.
The direct surface is a production target. The current general writer
cannot honestly provide it.

The approved decisions about stable explicit parameters, independent
automatic simplification and graph-owned exclusive attachment are
premises of this study. The publication choices below are recommendations.
No production or M7 implementation is authorized by this document.

## What writing it should feel like

Proposed syntax, with one shared emitter. The arguments of `increment`
carry the exact position and admitted access. The helper has no
terminator or publication authority of its own.

```rust
fn increment<'p>(e: &mut Emitter<'_, 'p>, offset: Address<'p, i64>) -> Int<'p, i64> {
    let old = e.load(offset);
    let next = e.int_add(old, 4i64);
    e.store(next, offset);
    next
}

let mut sum = module.add_function::<fn(i64, i64) -> i64>("sum")?;
let (x, y) = sum.params();
let mut entry = sum.entry();
let a = entry.int_add(x, y);
let b = entry.int_mul(a, 2i64);
let c = entry.int_add(a, b);
entry.ret(c);
```

Here `entry()` creates an unnamed first block of a fresh ordinary
definition. A checked accessor from an arbitrary function would have
different premises. No implicit block, return or deferred finish occurs.
The arithmetic operations may reuse typed results. The same operations
work inside a scoped loan.

```rust
let mut bump = module.add_function::<fn(i64) -> i64>("bump")?;
let (start,) = bump.params();
bump.with_entry(|mut entry| {
    let offset = entry.alloca(layout_i64);
    entry.store(start, offset);
    let next = increment(&mut entry.emitter(), offset);
    entry.ret(next);
});
```

This supposes the signature already admits the argument at the fresh
entry and `layout_i64` is a valid stack layout for this owner. An
implementation must bind these relationships to the real issuer.
A general layout request, reopening an old point, naming an insertion
or matching unrelated dynamic widths can still fail.

```rust
let prior = block.resolve(&saved)?;
let fee = block.int_add_named(prior, 4i64, "fee")?;
let twice = block.int_add(fee, fee);
block.br_call(join.call((fee, twice)))?;
```

The last line can add a predecessor to a previously visited destination.
A correct tuple does not establish that the edge can still be accepted.
See [actual mixed compiler input](probe.rs), [the compiled direct
subset](caller.rs) and [ordinary and scoped loans](authority.rs).
No single experiment implements every proposed signature.

## The safety rule

```text
new information             closed operation                 caller
admit facts  ───────────►  fold or insert with all uses  ──►  typed result
    │                              │
refusal keeps prefix         no user execution inside
```

The relevant unit is **everything a caller can reach while a direct
writer remains usable**. Include other unfinished functions using the
same publisher, alternate entry points, folded constants with operands,
destructors and implicit helpers. No check on `int_add` can compensate
for an interrupted sibling while keeping that method direct. Either
exclude that sibling structurally for the lifetime of the direct
authority or establish a total commit or exact restoration for it too.
Keep private interruption containment for remaining paths.

An explicit admission can return an error without endangering the next
direct operation. Reject a bad name before graph change. Never rely on
a callback completing or a public guard being dropped. All compound
writes share the graph's authoritative operands and D5 registration.
Prepare unlinked records internally, fold immediately, link only the
chosen result and publish coherence before returning. No public quota,
job, receipt, second IR or delayed flush is involved.
[Failure evidence](commit.md#which-operations-may-share-a-direct-writer).

## What remains a design choice?

1. **Durable ID representation.** Prefer [extended owner tags](limits.md)
   for movable lifetime-free state if numerical exhaustion must disappear.
   They permit cloning persistent handles while giving up a blanket
   `Copy` guarantee. The experiment serializes the extremely rare overflow
   path. Keep local typed operands copyable. If compact, permanently
   distinct, fixed-size escaping IDs are required instead, accept a
   checked root issue. No wider finite integer solves that conjunction.
   This decision has no effect on the ordinary arithmetic signature.
2. **Local names.** Under the current no-repair requirement, reject
   NUL on actual insertion and retain LLVM's finite suffix sequence.
   This withdraws the working substitution exception. Keep `_named`
   checked. Retain the unnamed form for ordinary direct work.

No new public SSA or publication protocol is required. A downstream
semantic substitution remains explicitly the provider's responsibility.
The library cannot prove arbitrary user code panic-free. It can keep
that code outside its dependent writes.

## Readiness and production gates

**Ready to consolidate the architecture.** No additional general
research phase is necessary to choose the API direction. Two proof
boundaries still block a blanket production infallibility claim.

* The optimized narrow install and rollback examples do not establish
  totality of real interners, index structures, linked records, folder
  paths and all sibling writers together. Keep checked publication for
  any affected domain until that composition is demonstrated.
* Dynamic CFG completion still needs actual evidence. The
  [prospective demand experiment](README.md#why-local-phi-checks-are-insufficient)
  closes a specific capacity counterexample. It does not solve all
  strict reads, cycles or newly discovered exceptional constraints.
  Keep general sealing and discovered edges checked. A contradiction
  already determined at an earlier operation cannot be postponed.

**Ordered engineering work after separate approval**

1. Fix and regress the [open production findings](../production-findings.md).
   Implement exclusive graph claims, stable declared parameters, direct
   source eligibility and the approved typed identity boundaries.
2. Establish exact owner/revision representations, bounded internal
   storage growth and the closed private publisher. Include constant
   users, names, verification invalidation and recovery. No consumer
   callbacks or uncontrolled destruction in that primitive.
3. Prove one real end-to-end unnamed integer route through both public
   entry styles. Include literal materialization, folding, exact IDs,
   duplicate operands and a return. Exercise failure injection below
   each preparation and write boundary, with independent use, execution
   and optimized-code checks. Isolate remaining interruptible writers.
4. Extend the proof by operation family in the [matrix](matrix.md).
   Reuse operation-specific evidence and independent verifier oracles.
   Cover named insertions, typed memory, ABI and properties separately.
   Preserve a narrow checked result until its last real refusal disappears.
5. Integrate transitive SSA admission, multiplicity and late dependencies
   with the real publisher. Compare incremental propagation with the
   full walk. Include simultaneous local sessions, interruption, forgotten
   visits and retained simplification history. Preserve zero mandatory
   automatic SSA bookkeeping for callers that only construct LLVM IR.
6. Audit alternate writers and verification coverage before broadening
   D17 guarantees. Keep D8, upstream provenance, independent testing
   and separate approval for production work. M7 remains paused.
