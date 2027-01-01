# Which limits belong to instruction emission?

[Experiments and reproduction](README.md) · [Restricted writer](commit.md)

## Representation choices

Run `python3 inspect_kernel.py` here on Rust 1.96.0. It extracts the
actual `ModuleId::fresh` method from [module.rs](../../../../../crates/llvmkit-ir/src/module.rs)
into a minimal caller, seeds the issuer at u64::MAX − 1 and observes
the last success followed by two refusals without wraparound. It also
runs [a different root issuer](roots.rs) and [carry controls](kernel.rs).

| Concern | Recommendation and cost |
|---|---|
| Root identity | Keep a private integer fast path. To remove numerical exhaustion, give **owned escaping** identity a variable-size alternative. The prototype uses an existing kind of process-wide issuer, an atomic ordinal, with a serialized wide continuation only on saturation. No current-context variable, per-thread claim, lookup or lock on emission. No automatic registration. Explicit exclusive registration still has its own conflicts. |
| Revisions | Keep the low word and carry into private extra limbs only on overflow. A complete immutable revision includes the high part. Prepare any new limbs before graph writes. Publish the exact next revision with the change or invalidate an existing freshness certificate atomically with respect to observers. Retain the current separate constant-user dependency. Avoid making a read set an observed bit to amortize a finite counter. |
| Verification generation | Use the same non-wrapping representation if independent generations are required. Reserve this transition for verification. A successful write invalidates verification without spending a verification generation. Verification can still reject IR. |
| Function, declaration, block, variable and result IDs | Derive local indices from distinct, resident, nonzero-sized records. A short issuer is invariant and local to an exact owner and function. A durable ID carries that instance and live incarnation. Reborrow without allocating a new declaration universe. Introduce variable identity when declaring a variable, independent of visits. |
| SSA ownership | Keep one graph-authorized optional attachment per function. A movable exclusive component cannot be restored by cloning application state. Bind predecessor closure to the graph. Use a typed key for a retained SSA definition. Its simplification history can end with construction. Never redirect an ordinary ID. Do not retain tombstones for empty visits. |
| Reuse | During append-only construction keep a distinct resident record for any historical position whose identity can escape. To reclaim a slot with an escaping identifier, distinguish its next incarnation using a non-wrapping ordinal or a genuine live anchor. A raw address or modular generation alone fails. |
| Local names | LLVM's uint32 collision sequence is observable. A full table cycle, invalid spelling and an unrepresentable candidate are real refusals. Use the existing table protocol without duplicate retries during commit. Named identified structures have their own collision and body rules. |
| Variable arity | Preserve [LLVM's limits](UPSTREAM.md). Count every occurrence in the appropriate representation. Never impose the PHI bound on every block, a call bound on every signature or a constant aggregate bound on every array type. |

**Smallest counterexample.** A one-bit token for three independently
created owners reuses a tag or refuses. Keep IDs for slot zero from
each. At least one obsolete ID can be confused with a new one if
the tag is the only distinguishing data. An extra finite field merely
lengthens the sequence. A forgotten copy defeats schemes that count
only dropped owners. A fresh scoped brand can instead prevent escape
at compile time. It cannot represent arbitrary lifetime-free saved IDs.

**Measured alternative.** The private static issuer was seeded four
short IDs from the boundary. After dropping one owner, four workers
each created 16 owners. All 4,096 pairwise admissions distinguished
the correct owner at identical slot zero. Three remaining short tags
and 61 extended tags were observed, with no acceptance of the stale
ID. A cloned extended snapshot survived owner migration. On x86-64
the model's tag was 16 bytes, a saved owner plus slot 24 bytes and a
standalone revision 32 bytes. Neither local arithmetic nor the graph's
internal use cell needs to carry that large external identity.

The private wide successor is prepared separately while serialized.
Only a complete successor is assigned. Recovery of a poisoned lock is
valid **only** under that narrow invariant. The prototype uses a mutex
on the cold root path, a real synchronization and allocator-reentry
constraint. Do not adopt a lock around a user callback. Ensure one issuer
for all comparable tags, reentrancy-safe allocation and independently
review target support before promising direct root minting. A checked
compact root with `Result<Module, IdentityExhausted>` remains honest if
compact `Copy` IDs are essential. This is a tradeoff at root creation,
never a reason to return `Result` on add. Prefer the wide alternative
where independent escaping identities must be unlimited by a fixed
counter. Retain cheap copyable local operands. The experiment is about
tag equality. Any required ordering, hashing and metadata integration
must include the full identity.

The revision experiment forces both a carry through two saturated
limbs and a carry into a non-saturated limb, compares old snapshots and
runs the write fault controls on the carry path. Limbs in a linked list
have no single huge buffer. An actual implementation can box the rare
high part. These controls do not establish atomicity of every user of
today's verification or revision token. An equally valid disjoint
design can revoke owned freshness records on mutation. It needs lifetime
and stale-snapshot accounting. A finite wrapping token and a single
`dirty` bit fail if two different clean epochs compare equal.

## Storage and allocation

* Ordinary allocator failure follows Rust allocation policy. The process
  may terminate. This is no assurance that arbitrary allocations succeed.
  A **capacity overflow** can unwind without attempting allocation. The
  harness made `Vec::<u32>::try_reserve(usize::MAX)` refuse and caught
  `Vec::with_capacity` panicking for the same length. No huge allocation
  or OOM simulation was required. Never translate a representability
  error into an allocator abort. A user-configured resource budget would
  have a separately fallible contract.
* A non-zero resident object per slot bounds the number of live slots by
  addressable memory. That does **not** prove a particular geometrically
  growing buffer, hash bucket layout or `index + 1` wrapper safe. Inspect
  [boxcar](UPSTREAM.md), its checked bucket arithmetic, and each concrete
  entry size. The dependency contains a capacity panic. Its presence does
  not prove reachability for the actual LLVMKit shapes.
* Prefer bounded **internal pages** and a growable index whose nodes have
  bounded fanout and resident nonzero records. Allocate a new page instead
  of doubling a saturated page. A page size is a layout choice, never a
  session quota. Prove ordinal range using resident bytes and avoid
  multiplying an untrusted logical count by a host size without checking.
  The list splice demonstrates a possible link primitive. It does not
  validate a new production arena or recommend replacing indexed lookup
  with a linear walk.
* Apply the same proof to use heads, instruction order, SSA history,
  work queues, symbol bindings and interning tables. Use iterative
  processing and destruction for input-dependent depths. A finite stack
  is not a license to abort on a legal nested type or PHI chain.
  Avoid eager expansion of representable zero aggregates, splats,
  repeated operands or arbitrary array sizes. A logical type may exist
  even when a particular dense payload cannot be materialized.
* A typed operation cannot manufacture a valid index into a different
  owner. D7 admission precedes internal indexing. Bind a ready insertion
  to its real destination, with structural registration for each edge.
  No caller-chosen slot, independently chosen result marker, unchecked
  downcast, runtime borrow conflict or defensive panic is part of the
  proposed direct path.

These are representation requirements. If a legal public input can
still reach a storage failure, the affected operation remains fallible
until its representation or capability changes. Do not add a per-use
reservation protocol or move unpredictable later costs into opening a
block.
