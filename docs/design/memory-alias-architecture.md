# Memory and alias analysis architecture

> Design record. For current handler APIs and working memory queries, see
> the [pass and analysis guide](../pass-authoring.md).

The design builds on `dev` at `35128416ee4562a0c17d20783fb7e92170216f72`. Stage A supplies uncached instruction queries. The proposal for managed analyses, passes and transformations follows the implemented surface.

llvmkit aims to replace LLVM in pure Rust. This proposal covers the IR and middle end. A pass deciding whether it can move a load and a tool asking which globals a function might modify should be able to ask the same memory questions. Each consumer still has to establish the conditions specific to its operation.

The review decisions are the names and semantics of access locations, the boundary that makes a cached answer safe after mutation, and the treatment of incomplete call graphs. [Query vocabulary](#proposed-query-vocabulary) · [Freshness model](#analysis-management-and-freshness) · [Pass authoring](#pass-authoring-with-extractors-and-layers) · [Consumer counterexamples](#consumer-review-and-counterexamples) · [Implementation gates](#implementation-sequence-and-acceptance-gates) · [Upstream mapping](memory-alias-upstream-map.md)

## Stage A implementation

`Module<B, Verified>::memory_instruction` checks runtime module identity and
instruction attachment, then lends `MemoryInstruction<'read, B>`. Its
`effects()` reports whether the instruction may read or write anywhere.
`call_effects()` exposes bounds per `MemoryClass` for call, invoke and callbr.
`single_access_location()` projects the pointer ID, extent and AA attachments
for load, store, va_arg, cmpxchg and atomicrmw. The observation borrows the
verified owner. Copied IDs and sizes describe that read and need revalidation
after an incompatible edit. A fence and a memory transfer illustrate why
location availability and aggregate effects are separate queries.

The implemented `LocationExtent::UpperBound` carries a fixed byte count.
Canonicalization lives in `LocationSize`. The observed
`MemoryLocation<'read, A, B>` needs no session stamp because the verified
owner stays borrowed. The generic instruction projection uses `SpaceDyn`
and retains the pointer's actual address space. `AliasResult` is available
through the conservative AA query. Hypothetical locations remain a design
sketch for the first consumer that needs them.

The [instruction tests](../../crates/llvmkit-asmparser/tests/instruction_memory.rs)
and [extent tests](../../crates/llvmkit-ir/tests/memory_location.rs) exercise
this surface. The pinned compile-fail fixtures check brand, verification
and ownership boundaries. Stage B must establish cache freshness before
managers lend live memory-analysis results.

## Stage B handlers

Ordinary Rust functions can declare their inputs as parameters.
`inspect_function` and `inspect_module` infer the inputs from the handler.
`inspect_then_patch`, `inspect_then_reshape` and `inspect_then_rewrite` lend read
inputs, receive an owned optional plan, then lend the corresponding editor.
Iterative handlers control the sequence of read and edit phases while retaining
their chosen rung. A module handler can request a function read by branded ID
through its phase controller. Read outputs are independent of the invocation
lifetime. Plans can retain branded IDs.

The function runner uses these adapters for single passes, tuple pipelines and
erased pipelines. LLVM's `require<domtree>` uses the same handler through
both tuple and textual entry points. Duplicate analysis parameters share the
cached result. The module runner uses a typed handler for `no-op-module`.
Both runners fire synchronous leaf callbacks around execution and
invalidation, with completion observers in reverse registration order.
The existing required-pass flag overrides a skip request.

Typed read phases reuse the driver's verification until an edit can
invalidate it. `VerifiedRead` lends Stage A memory queries during that
phase. After successful CFG edits the repair hooks may retain local results.
A failed or interrupted function edit evicts that function's entries. A module
edit expires both caches for that module before the editor runs.
`Module::verify()` establishes a new verification generation, so separately
retained managers decline old entries. Module identity and branded IDs survive
that transition. A function editor checks the owner before erasure or
replacement, including when both functions share a module and brand.

The DCE and demanded-bits transforms now use the body-phase adapter.
The trait and macro entry points still serve unmigrated passes. InstSimplify
uses the preserved dominator tree with its in-block worklist. A read-only
module pass can use the function adaptor for a whole-module walk or
`inspect_module_with_functions` to lend queries for a function selected at
runtime. The latter uses the same phase controller as an iterative module pass,
with the `Inspect` capability. New memory analysis results should enter through
the lending read path.
[Handler tests](../../crates/llvmkit-asmparser/tests/typed_pass_handlers.rs)

## Decisions requested

| Verified from the pinned sources | Proposed decision | Acceptance example |
|---|---|---|
| llvmkit already uses `MemoryLocation` for LLVM's effect classes. Upstream AA also uses the name for a pointer, extent and metadata. | Rename the effect-class enum to `MemoryClass` and give the AA descriptor the name `MemoryLocation<A, B>`. Reuse `ModRefInfo` and `MemoryEffects`. | A call restricted to argument memory can still modify a global passed as an argument. A transfer can have two locations. |
| A fixed upper bound in LLVM describes how much an access **may** touch. Scalable and directionally unknown extents have distinct behavior. | Give `LocationSize` canonicalizing constructors and exhaustive inspection. Preserve a signed offset only on an alias result for which the provider proves it. | A four-byte store can have the same starting address as an earlier eight-byte store and overwrite only half of it. |
| Function and module managers already cache results and propagate invalidation. A mutator can retain a prefetched result while editing the IR. | Use the existing managers. Start with verified, uncached reads. Require a driver-lent read phase before a cached memory result can serve a query. | Updating a store operand without changing any CFG edge must change the next memory answer. |
| GlobalsAA traverses call-graph components. Capture tracking examines individual operand uses. A function's attribute-level effect mask cannot enumerate the globals it writes. | Build a conservative use-role traversal and an eager module call graph. Represent incomplete write coverage explicitly. | An unresolved call in a recursive component widens the result for its callers even if a direct store already identified one global. |

These decisions cover semantic contracts and the initial scope. The [open questions](#review-decisions-still-open) concern representations and cache lifetimes that still need implementation evidence.

## Reference and reproducibility

The README pin, the reference root in `UPSTREAM.md` and the vendored intrinsic descriptions agree on LLVM **22.1.4**. Source paths below are relative to `orig_cpp/llvm-project-llvmorg-22.1.4/llvm/`. GitHub's annotated tag object is `08436c2608214f7ae6c7bb6fa175f432c2602778`. It points to commit `35990504507d79e0b9deb809c8ee5e1b34ceef20`, also recorded in the official tag archive's Git tar header. The downloaded archive has SHA-256 `e813bf8da34ec2b7c108c4067937380fa7d5a04a13f4fe13555dbe388482d69f`. The extracted version agrees with `cmake/Modules/LLVMVersion.cmake` at the monorepo root. File contents and symlink targets were compared against the archive before making the local reference read-only. The checkout's `/orig_cpp/` ignore rule covers the reference. Rust code and tests use checked-in Rust, vendored inputs and selected fixtures. [Release source](https://github.com/llvm/llvm-project/tree/llvmorg-22.1.4/llvm)

`git branch -r --no-merged dev` on this checkout lists `origin/master` and its HEAD alias. The master-only commit is a merge. `dev-szxh84` resolves to the same object as `dev`. This design uses the unmodified development tip as its Rust reference. Rust paths in the next section are relative to `crates/llvmkit-ir/src/`.

**Test evidence on the base.** On Rust 1.96.0 the release-mode `analysis_basic`, `analysis_preservation` and `data_layout_round_trip` integration binaries passed. The saved workspace all-targets log ends during compilation and the doctest log ends waiting for the build lock. The full workspace baseline is unverified. The proposed analysis APIs have design-stage acceptance criteria below.

## Verified llvmkit findings and their implications

| Area | Reuse | Boundary to establish before relying on it |
|---|---|---|
| Identity and verification | `module.rs` owns `Module<B, S>`, exposes read-only `ModuleView` and checked `try_view`. `value_id.rs` pairs a brand and module identity with the arena slot. `PointerValueId<A, B>` retains its address-space marker. | A different brand fails at compile time. Two dynamic modules or successive instances with the same brand need the runtime tag check. An admitted ID also needs the right function and a live, attached instruction when the query requires one. A read-only view alone carries no proof that its source passed verification. |
| Instruction and call structure | `InstructionView::classify`, `InstructionKindData`, its operand walker, typed `pointer()` accessors and `CallBaseParts::of` cover complementary questions. `CallInst::classify_callee` returns `Callee`. `instr_types.rs::called_function` normalizes the global reference and checks the call signature. | Use named operand roles for call, invoke and callbr, including bundles. A function-valued operand and a compatible, definitive implementation are different facts. Check signature, declaration status, linkage and interposition separately. See divergences D3, D4a and D134. |
| Use-def and def-use | `Classified::operand_occurrences` describes data uses with semantic roles and PHI predecessors. `Use::erased_operand` explicitly widens the operand for a heterogeneous consumer. Internal `ValueUse` entries include constant and global-field users. | `Value::users` filters to instructions. Using it alone to prove no escape misses constant expressions and global initializers. Resolve repeated uses by operand role, distinguish metadata/debug references from executable uses, and cover global wrappers. An unclassified use must terminate a noncapture proof conservatively. |
| Layout, objects and offsets | `DataLayout::{type_store_size,type_alloc_size,struct_layout,index_size_in_bits}`, `AddressSpace`, `TypeSize` and `ApInt`. `pointer_analysis.rs` supplies `underlying_object`, `underlying_objects` and `strip_and_accumulate_constant_offsets`. | Size the accessed **value** in bytes using store size. Use allocation size for strides. Use the existing `SizedType::try_from` witness before store-size queries. An unrepresentable or saturated extent (divergence D42) must widen. The public `pointer_base_with_constant_offset` ends with `try_sext_i64().unwrap_or(0)`. Use the width-preserving core or decline the proof. A stopped peel yields a candidate base, even for a load. Different candidates do not prove disjoint allocation. |
| Value and control facts | `FunctionCfg::{predecessors,successors}`, `DominatorTreeAnalysis`, `KnownBitsAnalysis`, `ValueTrackingQuery`, `AssumptionCache` and `DomConditionCache`. KnownBits can use a cached dominator tree. | Conditional facts require a valid program point and dominance. Some existing results store unbranded slots, e.g. `AssumptionCache::assumptions_for`. Confine them to the producing function and current IR before reuse. Missing bits or a depth limit supply no offset, nonnull or no-wrap proof. |
| Attributes and intrinsics | `attributes.rs` already owns `ModRefInfo`, `MemoryEffects`, the effect-class enum `MemoryClass`, `AttrIndex`, `CaptureInfo` and `CaptureComponents`. `IntrinsicId::memory_effects` reads the generated description. `CallBaseParts::memory_effects` merges inline and group attributes, direct callee effects, bundles and volatility. | LLVM canonicalizes parsed and generated intrinsic declarations. Stage A resolved the D38 fallback after an in-memory edit removes the contract. The shared opcode classifier serves both instruction queries and speculation. `TargetLibraryInfo::lib_func_for_name` models a subset for constant folding. A familiar name alone cannot justify an allocator or library-effects contract. |
| Metadata | `MetadataAttachmentSet<B>`, `MetadataAttachmentKind` and `MetadataId<B>` represent the attachments and their identities. | Extract a typed AA projection at an access. Validate node shapes, distinct identity, domains and ownership before granting precision. A textual name or equal printed tuple cannot substitute for node identity. |
| Managers and pipelines | `analysis.rs` has module/function result traits, cached lookup, registration, typed requirement lists and dependency invalidators. `pass_manager.rs` runs typed and dynamic pipeline members. `pass_builder.rs` resolves the parsed AST through closed pass registries. | A borrowed result is tied to the manager, while mutation uses a module capability. The borrow and a successful verification each answer a different question from freshness. The integration gates below cover this gap. |

## Dependency graph

The graph shows the proposed split. Solid edges supply inputs used to construct the indicated result. Dashed edges add precision or incremental maintenance. Specific LLVM passes require more inputs at construction than a conservative first implementation. The [source and test map](memory-alias-upstream-map.md) identifies those differences for each subsystem.

```mermaid
flowchart TD
    IR["Typed operands, attributes, metadata and DataLayout"] --> M["Access locations and instruction effects"]
    M --> AA["Function AA and ModRef queries"]
    IR --> CG["Call graph and SCC traversal"]
    CG --> G["Module effects and GlobalsAA"]
    M --> G
    P["ValueTracking, capture, assumptions, TLI"] -.-> AA
    G -.-> AA
    AA --> S["MemorySSA"]
    D["CFG, dominance and iterated dominance frontiers"] --> S
    AA --> MD["MemoryDependenceAnalysis"]
    D2["CFG, dominance and phi translation"] --> MD
    S -.-> U["MemorySSAUpdater"]
```

## Proposed query vocabulary

The following sketches describe contracts for review. Names without an existing definition are proposals. Keep these types in the IR crate beside their consumers. A separate crate would force low-level operand or storage details across a public boundary.

### Locations, extents and alias answers

Rename the current effect-class enum to **`MemoryClass`** (LLVM `IRMemLocation`). Use **`MemoryLocation<A, B>`** for the branded AA descriptor (LLVM `MemoryLocation`). The call site then reads `effects.mod_ref(MemoryClass::ArgMem)`, while `query.alias(&left, &right)` takes locations. Migrate the crate-root export, parser, printer, tests and Rust examples together. The old class name is available for the descriptor immediately. LLVM IR spellings, per-class effects and their encoding are semantic compatibility requirements. Rust source compatibility is unnecessary. Retain the established LLVM name `LocationSize` for the extent. Model its semantic cases as a closed enum behind canonicalizing constructors.

```rust
pub enum LocationExtent {
    Exact(TypeSize),
    UpperBound(ByteCount),
    AfterPointer,
    BeforeOrAfterPointer,
}

pub struct LocationSize(LocationExtent);

impl LocationSize {
    pub fn precise(bytes: TypeSize) -> Self { /* LLVM normalization */ }
    pub fn upper_bound(bytes: TypeSize) -> Self { /* LLVM normalization */ }
    pub fn extent(&self) -> &LocationExtent { &self.0 }
    pub fn union_with(self, other: Self) -> Self { /* enclosing extent */ }
}

pub enum AliasResult {
    No,
    May,
    Partial { offset: Option<i32> },
    Must,
}

pub struct MemoryLocation<A: AddrSpace, B: ModuleBrand> {
    origin: LocationOrigin,
    pointer: PointerValueId<A, B>,
    size: LocationSize,
    tags: AliasMetadata<B>,
}
```

`ByteCount` and `RelativeByteOffset` denote byte units and a signed displacement respectively. Keep their representation private. Use the existing `TypeSize` for exact fixed or scalable bytes. A fixed upper bound of zero normalizes to exact zero. A scalable upper bound, even a known minimum, widens to `AfterPointer`. Preserve the tag's loss of precision above `LocationSize::MaxValue` in the compatibility constructor. Mixed fixed/scalable unions have no generally valid finite fixed maximum. Neither LLVM's map tombstone nor its empty-key encoding is a location. `BeforeOrAfterPointer` permits bytes before the pointer **within its underlying object**. A query about arbitrary memory is a different operation.

`AliasMetadata<B>` is a private-field projection of the five attachment roles named in `AAMDNodes`, each an `Option<MetadataId<B>>`. Use `#[derive(Branded)]` with the appropriate derive options on branded value carriers where the macro supports their fields. Use a constructor on a read-only instruction to obtain its actual tags. Offer an untagged location for a caller describing a hypothetical access. A caller supplying a precise size is specifying the extent of that access in a defined execution. It cannot use a hypothetical wide load as evidence that a narrower actual load dereferences those extra bytes. The private `LocationOrigin` distinguishes a caller-specified untagged extent from an observed location stamped with its producing read session. Check that stamp on admission, including when two read sessions have overlapping Rust lifetimes. Expired observations must be rederived from the instruction ID. For the first implementation, prefer fresh projection inside the verified read. If a later interface lets an observed location escape, require either that origin check or a proof that distinct sessions cannot exchange it. A stored size or tag can go stale while its pointer ID remains valid.

Provide typed load/store/atomic constructors and a clearly named `single_access_location` returning `Option` for an erased instruction. An unavailable single location leaves the instruction's general effects intact. Source and destination accessors for transfers preserve their different roles even when the pointers coincide. Alignment, volatility, atomic ordering, synchronization scope and failure ordering on cmpxchg belong to the instruction. A consumer asking about permission to move or remove an access must inspect those there. `invariant.group` and `invariant.load` have separate contracts from the AA tag bundle.

`NoAlias` rules out the relevant immediate memory dependence under LLVM's access assumptions. It is unsafe to turn it into general pointer inequality. `MustAlias` means the accesses start at the same location and allows unequal sizes. `PartialAlias` means known overlap and can include same-start cases after merging paths. For the offset-producing BasicAA arm, `lhs + offset = rhs`, in bytes. Reverse queries reverse the sign. When the release cannot represent the offset or reversed offset reliably, retain the overlap and omit the offset. Check both directions against `PartialAliasOffsetSign`. A consumer needing full overwrite must separately prove coverage of the earlier extent.

### Objects, captures and call targets

Keep a candidate base as the existing value ID. Promote it to an identified allocation *only* on a proof-producing branch of the upstream rule (`isIdentifiedObject`, `isIdentifiedFunctionLocal`, `isBaseOfObject` have different contracts). For an internal range computation, a named base/offset record holds a branded pointer, an `ApInt` in the address space's **index** width, and the extent. Retain the conditions under which subtraction, ordering or no-wrap facts hold. For modular wraparound, non-integral or unstable representations, scalable offsets, or budget exhaustion, use the proof the applicable rule supports, otherwise widen. An address-space difference alone is insufficient for disjointness. Distinct arguments can designate the same allocation. A `ptrtoint` path is not a universal provenance-preserving conversion.

Reuse `CaptureComponents::{ADDRESS_IS_NULL,ADDRESS,READ_PROVENANCE,PROVENANCE}` and `CaptureInfo`'s return/other channels. Address observation, returning provenance, passing a pointer through a call result, and storing provenance for later use have different consequences. Specify a mask, return policy and query point (anywhere, before an instruction, or through that instruction). For an API returning **which** components may escape, continue until the requested mask is complete or conservatively include every remaining possible component. A short-circuit predicate answering “does any escape?” cannot fill in a full capture summary.

Reuse `Callee` for transient operand inspection. A graph stores a `FunctionId<Dyn, B>` for a resolved direct edge and retains the branded call site. Represent calls to unknown code, incoming external callers, and non-call references with explicit roles. Indirect operand information can retain a `PointerValueId<SpaceDyn, B>` with explicit erasure at the heterogeneous graph boundary. A direct declaration has an identity and an unknown implementation. Inline asm and ifunc dispatch also need conservative effects. A target list used as exhaustive requires evidence for its coverage. A singleton *candidate* alone is insufficient. Keep candidate refinement private until a second consumer requires that distinction.

### Sketch of the read surface

```rust
// Proposed interface. The driver lends this query for one fresh read phase.
impl<'read, B: ModuleBrand> MemoryQuery<'read, B> {
    pub fn alias<L: AddrSpace, R: AddrSpace>(
        &mut self,
        left: &MemoryLocation<L, B>,
        right: &MemoryLocation<R, B>,
    ) -> Result<AliasResult, MemoryQueryError> { /* admit operands, query */ }

    pub fn call_effects<R: ReturnMarker>(
        &self, call: CallInst<'read, R, B, ReadOnly>,
    ) -> Result<MemoryEffects, MemoryQueryError> { /* site and callee bounds */ }

    pub fn instruction_effects(
        &self, instruction: InstructionView<'read, B, ReadOnly>,
    ) -> Result<ModRefInfo, MemoryQueryError> { /* admit instruction, classify */ }

    pub fn mod_ref_at<A: AddrSpace>(
        &mut self, instruction: InstructionView<'read, B, ReadOnly>,
        location: &MemoryLocation<A, B>,
    ) -> Result<ModRefInfo, MemoryQueryError> { /* checked location query */ }
}
```

In this sketch `call_effects` returns bounds per memory class. Provide the same semantics for invoke and callbr through their typed views and the shared internal call-family helper. An indirect target keeps any valid call-site bound. With no such bound the result is `MemoryEffects::unknown()`. `instruction_effects` answers the coarser may-read/may-write question. `mod_ref_at` asks about one particular location. Keeping these queries distinct prevents a missing single-location projection from accidentally yielding `NoModRef`.

An existing `InstructionView` can come from another function or same-brand module. Check its live parent, identity and scope. The internal instruction-only classification is infallible for admitted input and derives layout and attributes from the instruction's owner. For `mod_ref_at`, check both operands. Module globals and constants can participate in a function query. Local instructions and arguments must belong to the selected function. A private admitted operand or a scoped constructor can make repeated queries infallible *after* validation. Use distinct methods for effects anywhere and for directional call–call interaction to avoid ambiguous null locations. Limit `MemoryQueryError` to constructible errors such as foreign module, wrong function, detached instruction or expired snapshot if freshness is dynamic. An inconclusive valid query returns MayAlias, ModRef or unknown effects successfully. No string diagnostic or error-to-bottom conversion.

There are two levels of information about writes. The effect class lattice answers what may happen in argument memory, inaccessible memory, errno memory, other memory and the target-specific classes `TargetMem0` and `TargetMem1`. `MemoryEffects::none()` proves absence. A set write bit describes a possibility. `MemoryEffects::unknown()` is the conservative upper bound even if reached through several known operations. LLVM does not encode *why* the bound was obtained. A consumer enumerating **objects** needs a separate answer about enumeration coverage. For example, a module summary may hold:

```rust
pub struct GlobalWriteSummary<B: ModuleBrand>(GlobalWrites<B>);

// Publicly inspectable. Only the analysis constructs GlobalWriteSummary.
pub enum GlobalWrites<B: ModuleBrand> {
    Bounded { possible: BTreeSet<GlobalId<B>> },
    WithUnresolvedWrites { identified: BTreeSet<GlobalId<B>> },
}
```

`GlobalId<B>` implements `Ord` over module tag and slot through `decl_value_id!`. A BTreeSet therefore provides deterministic iteration within the module. An accessor on the summary borrows the classification. `Bounded` means the listed module globals form an upper bound. An empty bounded set proves no module-global write. `WithUnresolvedWrites` retains useful identified candidates and admits additional globals. Its empty set **cannot** prove absence. Keep private constructors on the summary result so completeness is granted only by the analysis. Extend residuals to argument-reachable, inaccessible, errno, target-specific or other memory via the existing effects only when a consumer needs those classes. This optional reporting layer does not add an “unknown” bit to ModRef.

## Analysis management and freshness

**Entry and storage.** The public MAM `result` entry takes `&Module<B, Verified>`. FAM `result` accepts `Into<FunctionView>`; its type cannot by itself certify verification. Keep that distinction visible in a verified query constructor. Manager keys include the analysis type and module identity, plus the function slot for FAM. The result must be `'static` and store branded IDs/owned facts. The query may borrow read-only views, layout and dependency results for one read phase. No result owns a mutator, editor token, or reference back into the manager.

**Why the read boundary matters.** Before Stage B, context analysis borrows
could survive `mutate()`, and a retained manager could reuse entries after
the same module was edited and verified again. Scoped reads and verification
generations close those paths for the new handlers. Existing CFG repair
lends a current analysis using recorded CFG updates. Memory analyses also
depend on edits that leave the CFG intact, such as a changed store operand,
call attribute or metadata tag.

**First safe boundary.** Start with uncached instruction semantics on verified input. Before publishing cached memory results, implement a read-phase gate in the existing drivers. Keep cached memory results opaque. Their public query constructors require either an exclusive driver-lent read phase borrowed from the context, or a directly borrowed verified module with fresh computation. Neither a copied `FunctionView` nor a raw `&Result` can mint the gate. Lend queries for a borrow of the *context*, shorter than the transition into mutation. Mutator and raw-editor APIs cannot mint such a gate. Restrict external verified-module queries to fresh computation until a manager can distinguish successive edit epochs. Similarly, deny cached queries in a mutating pipeline if the runner cannot establish verification for that IR state. Reverify at a safe boundary or use a narrower query proved valid on intermediate IR. A previously returned scalar answer or edit plan is about its original IR. The transform still has to revalidate its preconditions across dependent edits.

**Manager reuse.** Choose one enforceable mechanism before persistent caching. A conservative design binds the cache to a verified read session and clears its memory entries at the next independent session. Driver-managed pipeline members can retain entries across reads by witnessed preservation. An alternative adds a private module revision, advanced on transitions granting mutation, checked when exposing or computing a result. The latter requires auditing out-of-band setters, builders and error/early-return paths. Advancing once per pass cannot authorize queries after edits within that pass. Prefer session-scoped clearing first, even if it gives up reuse across separate invocations. Do not expose a public “still valid” flag. Compile-fail tests must cover both holding a query across `mutate` and obtaining one from a retained result on the far side. Exercise direct manager access in the same tests as pass access.

| Driver event | Required action for memory analyses |
|---|---|
| Inspect or a witnessed clean function pass | Keep same-session results while dependencies and IR are current. Record no change to typestate for Inspect. A pipeline containing a mutating rung derives Unverified output, even on a clean run. |
| Dirty PatchBody | Its preservation floor is `CfgAnalyses`. Evict local AA/capture facts, clobber caches and MemorySSA. Invalidate module summaries transitively dependent on the changed body, including callers whose own IR did not change. |
| Dirty ReshapeCfg | Floor is none before witnessed CFG repair. A repaired dominator tree does not repair dependent memory results. Clear memory results and graph summaries as for a body edit. |
| RewriteModule | Invalidate MAM and propagate through `FunctionAnalysisManager::invalidate_module`. Layout, symbol resolution, attributes, tags, global initializers and declarations can affect otherwise untouched functions. |
| Direct runner, failed pass or raw edit | `run_function_pass` receives both managers through `Analyses` and clears bundled module summaries after a reported change or failure. Standalone retained managers still need a freshness contract before they can lend cached memory results. |
| Nested function adaptor | `for_each_definition` intersects reports and preserves the proxy/function set after per-function invalidation. MAM invalidation occurs at the outer boundary. A later function inside the same adaptor must never consume a pre-edit outer summary. Initially disable outer-summary precision throughout a mutating descent. |

**Query context.** Fix the function, optional instruction point, same-iteration versus possibly cross-iteration policy and allowed dominance evidence when creating the query. An optional capture-before boundary also distinguishes strictly before from inclusive. Full-query memoization must account for both pointers, extents, tags, provider order, context, capture policy and revision, or fix them for the batch lifetime. Canonicalizing a pair requires reversing a signed partial-overlap offset when looking it up in reverse order. Keep recursion budgets and provisional entries private. Never promote a result based on an unresolved recursive assumption to a batch-wide proof.

**Dependencies.** Use `FunctionAnalysis` / `ModuleAnalysis`, same-scope `am.result` and result `invalidate` hooks consulting `inv.invalidate::<Dependency>()`. C++ `AAResults` keeps references to providers. The Rust FAM cannot store those references in a `'static` result. Keep an owned description of the chosen providers and their owned inputs in the result, or assemble a borrowed query from the driver's prefetched result references. Prefer the latter for the first composed provider. Compute dependencies before borrowing the results together, using the existing prefetch/collect split. Avoid cloning whole trees and graphs merely to satisfy a cache lifetime. Register a function provider through `PrefetchableAnalysis::ensure_registered` for typed `Requires`. The tuple implementation of `ModuleAnalysisList` currently requires `Default`. Use a default module analysis for the first read-only summary. Introduce parameterized registration only with a concrete consumer. `ModCx::function_analysis` can compute a function analysis while inspecting the module. A `ModuleAnalysis::run` receives MAM alone. Factor pure local scans over a read-only function for the first module summary, or supply a narrowly scoped FAM proxy when precision actually needs it. Avoid cycles such as GlobalsAA → local AA that requests GlobalsAA again. Consult a dependency through the invalidator only if it was present when computing the result. Its memoized traversal distinguishes `AnalysisNotCached` and `AnalysisInvalidationCycle`. A semantic recursion in the call graph belongs inside the SCC computation.

For local AA with optional GlobalsAA, first combine results in a read-only module consumer that can see both. Later mirror upstream `AAManager::getModuleAAResultImpl`'s cached-only outer lookup and explicit dependent invalidation. Missing outer analysis supplies neutral precision. Invalidate dependent FAM entries across functions on outer eviction, even if those functions were preserved by the adaptor. The existing module-to-function clearing proxy is a starting point, not proof of that reverse dependency. Broad eviction or omission of the provider is acceptable until that path has tests.

**Text and future CGSCC.** Use typed analysis requirements in consumers. Register a read-only evaluator/printer at its true layer using the existing closed registry, then test the typed and text paths against the same result. `aa-eval` is a pass, `basic-aa` is an AA provider, and upstream `-aa-pipeline=` selects provider order independently of `-passes=`. Introduce provider-list parsing and `require<…>` support for actual registered analyses as needed. Preserve the existing typed error for an unsupported layer or spelling. For CGSCC, keep site, function, call versus reference edge, and graph version distinguishable. A bottom-up read-only traversal doesn't need a pass scheduler, proxies for mutable SCCs, or incremental split/merge APIs.

## Pass authoring with extractors and layers

**Recommendation.** Keep the existing function and module runners as the authority for verification, caching, mutation and invalidation. Let an ordinary synchronous function declare its read inputs as parameters. Make the author-facing trait and attribute macro replaceable if the new signature is clearer. Rust API compatibility carries no weight in this decision. The criterion is whether a pass writer can express what they need and the driver can still enforce the resulting contract.

**Prior art.** Axum derives handler requirements from parameter types, extracts arguments in order, and permits the body-consuming extractor in the final position. Tower's `Layer` wraps an inner service. With `ServiceBuilder`, the first layer added is the first to see a request. Tower's `Service` also models asynchronous readiness and execution. llvmkit can use typed inputs and explicit wrapper order in a synchronous runner. [Axum handlers](https://docs.rs/axum/0.8.6/axum/handler/trait.Handler.html) · [Axum extractor ordering](https://docs.rs/axum/0.8.6/axum/extract/index.html) · [Tower layers](https://docs.rs/tower/0.5.2/tower/trait.Layer.html) · [Tower builder order](https://docs.rs/tower/0.5.2/tower/builder/struct.ServiceBuilder.html) · [Tower services](https://docs.rs/tower/0.5.2/tower/trait.Service.html)

**Read handlers.** Today a `#[function_pass]` names its `requires` list and calls `cx.analysis::<A, _>()`. In the proposed form, a `FunctionView` parameter requests the current function and a `MemoryQuery` parameter requests its fresh AA facade. The adapter derives one typed requirement list from the parameter types, prefetches through the existing manager, then lends the arguments for this invocation. A missing registration for a parameterized provider remains a typed setup error before the handler runs. A MayAlias answer is a successful query. Function and module handlers have distinct input sets. Define the initial extractor set in the crate so a new extractor cannot silently introduce mutation or unchecked cached access.

**Transform handlers.** Putting an editor last in a parameter list would still let the function *use* a previously extracted query after its first edit. Instead, the proposed `inspect_then_patch` adaptor invokes two handlers in sequence. Here is the author-facing shape, with proposed names and the bodies elided. `Replacement<B>` is this pass's own plan holding branded IDs. `BodyEditor` denotes the body-patching capability.

```rust
fn find_redundant_load<B: ModuleBrand>(
    function: FunctionView<'_, B>,
    memory: MemoryQuery<'_, B>,
) -> Result<Option<Replacement<B>>, MemoryQueryError> { /* read phase */ }

fn replace_load<B: ModuleBrand>(
    editor: &mut BodyEditor<'_, B>,
    candidate: Replacement<B>,
) -> IrResult<()> { /* apply one justified replacement */ }

// At pipeline construction, with B fixed by the enclosing pipeline:
let eliminate_load = inspect_then_patch(find_redundant_load::<B>, replace_load::<B>);
let pipeline = function_pipeline((eliminate_load, dce()));
```

The adapter's plan type is independent of the read invocation lifetime. The driver ends the higher-ranked read borrow before issuing the editor. `Ok(None)` skips the edit phase. `Ok(Some(plan))` transfers the plan once, with no intervening pass or layer allowed to mutate IR. The decision still requires dominance, a compatible value and extent, and absence of intervening clobbers or ordering constraints. A sequence of dependent replacements must revalidate after its first edit. The driver derives the report from witnessed edits, expires affected data on an error after mutation, and derives pipeline output typestate from the declared maximal rung. The two handlers can have different typed errors; the adapter must preserve the failing phase and cause. `Inspect` handlers need only the read half. An iterative handler takes an exclusive phase controller and calls `read(handler)` and `edit(handler)` as the worklist requires. Each read handler declares its requirements in its parameters. The same driver ends each loan before lending the next phase and re-establishes verification and analysis freshness after an edit. Recompute by default. A supported updater may publish a repaired result after completing its protocol.

**Layers.** Start with observation of pass execution, using the existing `PassInstrumentationCallbacks` and typed pipeline. The function driver fires pass callbacks as well as analysis callbacks. Module and adaptor observations still need their own integration. A proposed observer receives a pass name, scope and outcome. Given observers A then B around a pass P, specify entry order A, B, P and exit order B, A after the driver finishes invalidation or error cleanup. The execution sequence of `function_pipeline((P, Q))` stays P then Q. Observers receive an outcome after the driver commits the report. They never hold an editor, a live query, or a callable continuation that can retry, reorder or skip a mutating pass. A first implementation can wire the existing callbacks directly. Introduce a public layer trait only if composing actual observers improves on that surface. This design needs neither an HTTP runtime nor a Tower dependency.

**Decision gate for Stage B.** Prototype an extracted read handler, a two-phase transform and an iterative transform against the existing `FnCx` and `ModCx` forms. Replace those public contracts once the adapters cover their roles. Require compile-fail examples for a query escaping in the plan, an editor requested in the read handler, and a function handler requesting a module-only input. Exercise the same registered pass through a typed tuple and a textual pipeline. Check one prefetch per requirement, observer nesting, clean skips, and recomputation after an editor fails partway through. Start with ordinary function adapters. Prototype a proc macro only if an example exposes an inference or diagnostics problem that the macro can address. Stage A's memory vocabulary is independent of that choice.

## Consumer review and counterexamples

| Consumer | Question the API must answer | Counterexample that must block the optimization or widen the report |
|---|---|---|
| BasicAA and GlobalsAA | Can these access descriptions interact? What may this call do to this specific global? Compose local and module evidence only when both are current. | Distinct arguments, unresolved global aliases, weak/interposable definitions, and a global whose address escapes through another initializer. Preserve MayAlias/top unless another applicable rule proves more. |
| MemorySSA | Which version reaches this access? What is its nearest possible clobber under this AA configuration? | A volatile load, a fence or an ordered atomic can create a def without an ordinary store. At a merge return the phi when the walker cannot prove a unique dominating clobber. Live-on-entry supplies no initialized-value proof. |
| Dead store elimination | Is the earlier write fully overwritten before any observation along the required paths? | A shared start with a shorter subsequent store, a variable or masked write bounded above, an intervening unknown call, or an unwind path observing the old bytes. Require coverage, execution/lifetime and observability proofs in addition to AA. |
| Load elimination | Does a dominating available value cover these bytes with compatible representation and alignment? | NoAlias with one intervening store says nothing about a second clobber. Respect layout/endianness, type/size, lifetime, volatile/atomic behavior and poison semantics. |
| InstCombine | Can a worklist visit read current facts, replace an instruction and enqueue its users? | A subsequent worklist visit must acquire a fresh read after an edit that invalidates its dependencies. |
| SROA | Can an inspect handler record slice candidates and an editor apply them under the same capability rules? | Splitting a slice may invalidate the remaining candidates. Recheck dependent candidates or inspect again. |
| Memory-aware GVN | Can loads share a value number at a dominating equivalent memory state? | Two equal pointer operands at different memory versions, paths through a phi, or poison-generating differences in value/metadata. Keep the clobber or reject the merge. |
| LICM | Is a location loop-invariant and free of loop-carried clobbers? Is execution on the preheader safe? | A loop phi can denote a different allocation each iteration. An unexecuted-path load may trap. Require loop/must-execute or speculation proofs, DT and ordering checks separately. |
| FunctionAttrs and interprocedural memory effects | What does this exact body do locally and via its callees? Which bounds can be published at a function interface? | A `readonly` argument does not make the call read-only. An interposable symbol can dispatch elsewhere. A cycle with an external edge cannot derive `memory(none)` from an initially empty summary. |
| Global-state mutation discovery | Which module globals may a selected function or its reachable callees write? Is the enumeration bounded? | An indirect call, externally callable callback, inline asm, pointer loaded from memory or pointer passed to a capturing declaration may introduce writers the graph cannot enumerate. Retain residual effects even when direct stores name globals. State restoration belongs to the application. |

**Worked summary.** In `test/Transforms/FunctionAttrs/read-write-scc.ll`, `foo` stores to `@i` and calls `bar`. `bar` loads `@i` and calls `foo`. Compute local read/write bounds, then visit the SCC bottom-up and join both members' contributions until stable. Querying either entry must include the possible write to `@i`. A later hypothetical call to an unconstrained declaration keeps that candidate and adds unresolved writes. If that hypothetical declaration instead has a trustworthy read-only bound at the site, its own possible writes are empty. Passing `@i` to an argument-only writer requires mapping the formal region back to the caller's actual object. Passing a caller-local alloca must not relabel it caller argument memory. If a target or mapping is incomplete, retain the allowable region (or top). Compute summaries for disconnected requested roots. Never publish an intermediate empty set or grant an attribute on the assumption being inferred.

**Arguments and effects.** Apply `readonly`, `writeonly`, `readnone` and `captures(...)` at the declared position. For example, a call that may modify only memory reachable through its arguments can still modify a global whose pointer it receives. Inaccessible memory and errno/target state remain possible even when a consumer has enumerated ordinary IR globals. Verify the semantics of hidden copies (`byval`), return buffers (`sret`), operand bundles, callbacks and memory intrinsics before deriving a sharper summary. An unsupported argument convention widens the affected class. A memory-effect bound describes neither unwinding nor termination, synchronization, deallocation or speculative safety on its own.

**Poison and undef.** Model LLVM's distinction between unknown analysis information and IR nondeterminism. In `BasicAAResult::aliasCheck`, the literal undef test follows stripping casts and precedes the same-value test. In `IR/Constants.h`, `UndefValue::classof` includes `PoisonValue`. This is a specific access rule with defined-execution preconditions. It gives no general permission to turn a possibly poison pointer, or a value on an untaken path, into a harmless speculative dereference. `freeze` fixes a choice. Null validity depends on function and address space. Prefer a conservative result until the corresponding upstream guard and its value-tracking dependencies are ported.

## Implementation sequence and acceptance gates

`AAResults::without_providers` exposes the uncached baseline from a verified
function read. It accepts observed locations from that function and supports
distinct address-space markers. Empty-chain alias queries return
`AliasResult::May`, displayed as LLVM's `MayAlias`.
The instruction overloads have the following behavior, derived from
`llvm/lib/Analysis/AliasAnalysis.cpp::AAResults::getModRefInfo`.

| Upstream dispatch | Empty-chain answer and Rust source |
|---|---|
| Anywhere call query | No provider supplies a memory-effects bound, so the aggregate is `ModRef`. The targeted call overload also starts at `ModRef` and the empty mask preserves it. |
| `va_arg` | An empty chain cannot prove disjointness. Its mask is `ModRef`, as is the anywhere answer. Reuse the instruction classification. |
| Load | Ordering stronger than unordered gives `ModRef`. Otherwise the empty chain cannot prove `NoAlias` and the load gives `Ref`. Volatility does not enter this overload. |
| Store | The same ordering guard applies. The alias query cannot rule out overlap and the mask includes write, so the ordinary answer is `Mod`. |
| Fence | The empty mask and the anywhere overload both return `ModRef`. |
| Compare-exchange | Ordering stronger than monotonic returns `ModRef` immediately. Otherwise the empty alias chain cannot rule out overlap and the answer remains `ModRef`. |
| Atomic RMW | Its ordering guard and empty-chain fallback give `ModRef`, as for compare-exchange. |
| Call, callbr, invoke | The placement-specific call overload yields `ModRef` with an empty provider chain. |
| Catch pad | The empty mask and the anywhere overload both return `ModRef`. |
| Catch return | The empty mask and the anywhere overload both return `ModRef`. |
| Other opcodes | The shared exhaustive classifier in `InstructionKindData::memory_mod_ref` supplies `NoModRef` for operations outside those memory families. |

Instruction memory effects still expose effective call attributes and include
volatility in their load/store predicates. Transformations must account for
ordering and volatility independently of an AA answer.

`AAResults::with_basic_aa` adds the entry checks of
`llvm/lib/Analysis/BasicAliasAnalysis.cpp::BasicAAResult::aliasCheck`. These
rules are computed on demand from the verified function. They use the initial
`SimpleAAQueryInfo` same-iteration policy.

| Upstream order | Rust implementation or conservative boundary |
|---|---|
| Zero-sized operand | `LocationSize::is_zero` recognizes the known zero extent and returns `NoAlias` before probing pointers. |
| Strip pointer casts for AA | The shared pointer walk handles all-zero GEP indices, pointer bitcasts, address-space casts, single-incoming PHIs, returned operands, and the invariant group intrinsics. The visited set uses arena identity. |
| Undef or poison | `is_undef_or_poison` mirrors the two classes covered by `isa<UndefValue>`. |
| Equality under the initial iteration policy | Compare normalized branded IDs. Different starts can still overlap. |
| Underlying objects and null validity | The shared bounded `underlying_object` walk supplies the base values. A null base proves `NoAlias` only in the default address space with `null_pointer_is_valid` absent. This follows the earlier equality check. |
| Distinct identified objects | Allocations, global values other than aliases, noalias call results, and noalias or byval parameters supply object identity. A parameter or a value extracted directly from one also cannot alias a different identified function-local object. A failed walk or unclassified base supplies no disjointness proof. |
| Capture, object sizes, and separate-storage assumptions | These refinements remain open. Each needs its own equivalence and near-miss tests. |
| Constant GEPs rooted at the same value | The fixed-extent slice of `BasicAAResult::aliasGEP` uses `GepOperator::accumulate_constant_offset` and subtracts at the address space's index width. It checks modular separation in both directions. Equal offsets give `MustAlias`. Overlap can carry a signed offset when the later range is contained and both signs are representable. |
| Directional size canonicalization, recursive cache, other GEP, PHI and select reasoning | These remain open. The constant path declines symbolic or scalable offsets, saturated strides or field offsets, unknown extents, cross-space walks, unstable pointer representations or external state, exhausted depth, and overlap on layouts where the index width differs from the pointer width. |

Targeted load, store, va_arg, compare-exchange and atomic RMW queries can use
a proven `NoAlias` when their upstream ordering guards permit. The AA
call-effect and memory-mask rules remain conservative. LLVM BasicAA treats
`experimental.guard` and `experimental.deoptimize` specially in
`BasicAAResult::getMemoryEffects`, so the instruction attribute query alone
would be an incorrect replacement for those rules.

For the evaluator, `llvm/lib/Analysis/AliasAnalysisEvaluator.cpp::AAEvaluator::runInternal`
deduplicates ordinary loads and stores by (pointer, access type) in discovery
order. It compares unique pairs with precise DataLayout store sizes and
without AA metadata. Its optional memory-instruction check compares decorated
locations. It also compares each call with each pointer and checks ordered
call pairs. llvmkit's typed inspector keeps those query forms distinct.

`AAResults` is available as a typed argument in function reads. The
`AAManager` caches provider selection in the existing function manager.
Extraction lends a query for the verified function. Its location observations
borrow the same read. Body edits evict the cache entry through the existing
preservation report, while CFG analyses can be retained. Alias answers are
computed on demand.

`evaluate_aliases` runs the default query set and
`evaluate_aliases_with_metadata` includes the optional decorated pairs.
The textual `aa-eval` uses the same typed input and prints per-function
summaries. The current call-pair answer is the conservative `ModRef` bound.

`MemorySsaAnalysis` uses the existing function manager and depends on
`AAManager` and `DominatorTreeAnalysis`. It stores instruction and block IDs.
`MemorySsaRead` lends the graph after verification and rebuilds it after
body edits. It exposes structural defining links and a separate conservative
clobber query for ordinary loads. The initial walker skips only ordinary
stores proved disjoint. It stops at a phi, an ordered access, an unmodeled
definition, or the walk budget. The narrow `eliminate_redundant_loads` consumer
uses an owned two-phase edit plan and recomputes MemorySSA after changes.

| Stage | Mandatory work and exit test | Precision or optimization that can wait |
|---|---|---|
| **A. Shared instruction semantics (implemented)** | Reuse the existing effect/capture vocabulary. Add canonical size and observed location projection in the IR crate, initially on verified read-only input. Cover the `getOrNone` opcode dispatch and the instruction-level read/write switches. Make the D38 missing in-memory attribute case agree with `CallBase::getMemoryEffects` at its shared source (including group overrides, unknown bundles, volatility, indirect calls and the distinct generated-declaration path). Where parity cannot be established, return a conservative bound and document the affected case. Gate on store vs allocation size, scalable/oversized/zero, missing single location with a possible write, and parity of affected existing clients. | GEP disambiguation, effects of named libc functions, metadata-driven proofs, managed result caching. Hypothetical locations and transfer endpoints belong to AA work. |
| **B. Query access and invalidation** | Add the scoped read boundary to existing managers/drivers. Establish ownership and fresh verification admission for FAM and direct API entry. Port an inspect-only evaluator with a conservative provider and basic instruction/location ModRef dispatch. Make dynamic-brand rejection, cross-function misuse, reverified-module reuse, mid-pass mutation and failures observable in tests. A sound unknown call remains a possible clobber. | AA batches, fine-grained edit epochs, adding a module-to-function precision channel, default pipeline changes. |
| **C. Local providers** | Port BasicAA in source-order slices. Each precise answer needs its producer test and a near-miss. Handle address spaces, integer width and object identity before byte disjointness. Introduce bounded capture tracking only when use roles are complete. Keep assumption and DT dependencies explicit. Add TBAA and scoped AA independently once tagged and untagged queries discriminate correctly and their fixtures pass. | Recursive provisional NoAlias, earliest-escape caching, loop-sensitive phi peeling, target intrinsics and library-specific rules can improve precision. Benchmark batches before enabling them. |
| **D. Interprocedural facts** | Add an eager MAM call graph and SCC traversal over branded identities. Preserve external nodes, call-site identity and callbacks. Infer conservative module effects and global-write coverage with actual-to-formal mapping. For GlobalsAA add exact-definition, use/escape and synchronized/unknown-call guards. Compare local, recursive, interposable and disconnected cases. Verify an edited callee changes an untouched caller's next answer. | LazyCallGraph updates, CGSCC passes, full Attributor, fine-grained summary invalidation. First usable summaries can omit allocator/TLI precision. |
| **E. Dependence queries** | Can follow B/C independently of D. Port MemorySSA construction and verifier before optimizing walker queries. Compare defs, uses, phi predecessors and live-on-entry on ordered, exceptional, unreachable and cyclic CFGs. A clobber walk must stop safely on uncertainty/budget exhaustion. Evict and rebuild after edits. | Add MemorySSAUpdater only against a tested stream of edits and full-rebuild oracle. Port MemoryDependenceAnalysis independently when a supported consumer needs its backward-scan semantics. Postdominance and loop infrastructure follow their own consumers. |
| **F. First transforming consumer** | Choose a narrow transformation with a faithful upstream fixture and a negative sibling. Show both typed and textual entry points. Check observable ordering and value semantics beyond AA. Require fresh dependencies on a second pipeline run over edited IR. | Add global summary precision, a second consumer or a reusable update interface as actual workloads justify them. |

### Testing, provenance and performance

- **Before a port**, select the exact release file and symbol or the `.ll` file's `RUN` and `CHECK` prefixes. For a gtest preserve setup, query order, values and assertions. For a fixture copy the original or exact relevant excerpt and use `include_str!` / `include_bytes!`. Register a doc-comment citation and an `UPSTREAM.md` row in the same commit. Use its categories `port`, `mirror`, `example` or `llvmkit-specific subset` / `llvmkit-specific` accurately. Do not register a proposed test as ported.
- **First fixtures.** `test/Assembler/{memory-attribute,memory-attribute-errors,captures}.ll` pin attribute syntax and errors. Check the existing corpus/provenance before adding a fixture. For the distinction between a precise size and a bound, preserve both assertions and the internal i8 global in `BasicAATest.AliasInstWithObjectOfImpreciseSize` when BasicAA lands. A Stage A constructor-law test is llvmkit-specific with `LocationSize::{upperBound,unionWith}` as reference. `AliasAnalysisTest.getModRefInfo` tests both anywhere and targeted overloads. Port supported assertions as a labeled subset until its full query setup is available. The D38 parity test checks parsed, generated and subsequently stripped declarations through the same query.
- **Inputs whose oracle is a transform.** `test/Analysis/GlobalsModRef/weak-interposition.ll` runs `opt -O1`. `test/Analysis/MemoryDependenceAnalysis/load-size-cache.ll` runs GVN. A unit test that borrows their IR and checks a summary has a different oracle and must be marked as a subset. For direct analysis mirrors, `test/Analysis/BasicAA/fallback-mayalias.ll` uses `aa-eval`, `test/Analysis/ScopedNoAliasAA/basic-domains.ll` enables metadata evaluation, and `test/Analysis/MemorySSA/atomic-clobber.ll` prints and verifies the graph.
- **Type safety and usability.** Register new trybuild cases in `crates/llvmkit-ir/tests/typestate_compile_fail.rs` on Rust 1.96.0. Use distinct brands, a scalar in a pointer position, an undeclared pass requirement, and a read query spanning a mutation. Add runtime tests for same-brand foreign IDs, same-module wrong-function locals, stale locations and expired sessions. Pair with a downstream-style example asking about typed pointers in different address spaces without erasure, and an explicitly erased query over parsed IR. Label these llvmkit-specific with the closest reference.
- **Negative semantic tests.** Exercise the zero/undef/same-value guard order, exact vs upper bound, size overflow, variable indices, addrspacecast, volatile and atomic accesses, operand bundles, recursion and unknown edges. Use `CaptureTracking.MultipleUsesInSameInstruction` to distinguish repeated operands and the bundle use. Use `AliasAnalysisTest.{BatchAAPhiCycles,BatchAAPhiAssumption}` to catch order-dependent stale answers. Compare warm vs fresh results after body, CFG, metadata, layout and declaration edits. Verify a no-op inspect pass reuses its registered result via existing instrumentation. Test the module adaptor and standalone driver independently.
- **Differential checks.** In a separate developer/CI test job, require an external `opt --version` matching 22.1.4 and record the binary identity, target layout, AA order, fixture and flags. Replay the fixture's actual pipeline. For supported precise cases compare answer, operand order, offset if provided, and canonical graph/IR assertions. For deliberately conservative paths accept only a documented weakening (e.g. MayAlias for a precise upstream answer, a superset of upstream effect bits). Different precise alias kinds or dropping a possible write require investigation. Keep the build and normal test suite independent of an `opt` installation. Differential agreement provides evidence on the tested programs, never a general soundness proof.
- **Cost.** Capture a release-mode baseline per fixture, compiler and machine before enabling shared query caches or update paths. Scale repeated queries on phi cycles, a dense use graph, long GEP chains and SCCs. Record visited pairs/uses, cache hits, peak entries, rebuilds and wall-clock distribution. Compare cold, batched and post-edit queries for identical answers under identical context. Gate on bounded work/cutoff-to-top and measured regression relative to that baseline. Introduce a numerical budget only after measurement.

### Doctrine review

Implementation is safe Rust throughout. The reference checkout and differential tools are development inputs. Source ports must use checked conversions, handle unsized or out-of-range inputs and preserve compiler and Clippy diagnostics. Each new public type needs a downstream consumer and an enforceable construction rule. Rust can check the owner of an operand and a transition between read and edit phases. It cannot check by typing alone that a recursive summary includes a callback or that a no-wrap proof is valid.

| Doctrine | Consequence for review |
|---|---|
| D1, D2, D9 | The read-to-edit transition consumes the context. A future updater borrows the sole editor. It must finish or force eviction. Use scoped traversal/IDs for graph walks and cursor-based edits. A stale snapshot must never acquire a new read witness. |
| D3, D4, D6 | Preserve address-space and brand parameters and the result category implicit in a typed load or atomic. Use explicit `as_dyn` / `as_erased` for heterogeneous storage. Keep scalable/vector shape in `TypeSize` and layout calculations. Public aggregates have named fields. |
| D5 | The operand walker remains the structural source for edges. Classify roles using typed accessors and call-family data. The instruction-effects match must force a review when an opcode is added. |
| D7, D8 | Results carry the producing module/function identity. Verify once at a sound boundary and inspect read-only views. Distinct brands, same-brand runtime checks, verification and revision/freshness are separate guarantees. Capability floors decide preservation. |
| D10 | A precise negative answer is a semantic obligation. Unsupported layouts, effects, uses and edges widen. Use checked arithmetic and exhaustive enums. Model closed failure cases with typed errors, keep infallible operations infallible, and preserve diagnostics. |
| D11 | Use exact upstream sources and registry entries, including the closest reference for a Rust-only law. Neither an API sketch nor a fixture inventory confers port status. |

### Review decisions still open

The proposed breaking rename is the preferred vocabulary. For pass authoring, review the extracted read handler and split read/edit phases above. A full middleware framework is optional.

1. **Managed query facade.** Validate the Stage A lending API with an external typed pass and a compile-fail stale-read example in B before exposing cached results. A public provider plugin trait would expose recursion and cache rules prematurely.
2. **Session clearing or module revision.** Clearing is easy to audit and costs recomputation. A revision can retain more work but must cover interior mutation, raw editors, errors, re-verification and escaped tokens. Measure recomputation before accepting that additional contract.
3. **Object inventory precision.** Start with named module globals and explicit residual writes. A heap allocation-site ID conflates runtime instances across recursion and loops. Add richer object identities only with rules describing which dynamic instances they represent.
4. **Outer analyses.** Delay cached GlobalsAA in a function pipeline until cross-scope invalidation is demonstrated, including two functions visited in one adaptor run. A read-only module-level consumer can already justify a first implementation without this extension.
5. **Metadata and offsets.** Approve the exact tag projection and the signed-offset convention before consumers use metadata or overlap to rewrite instructions. Re-run the differing-size, swapped-offset and stripped-tag tests against the pinned release on any change.

### Project scope wording

The roadmap, README and repository guides distinguish the long-term goal
from the current IR work. The table records the wording decisions and the
backend-specific rationale to revisit.

| Document and passage | Proposed correction |
|---|---|
| `README.md`, introduction and “Out of scope” after the status list | Open with “llvmkit is an independent, pure-Rust reimplementation of LLVM. Its long-term goal is a complete LLVM replacement.” Describe the current IR capabilities next. List code generation, target backends, object emission and linking as unscheduled. State the separate enduring constraint that production code is independent of upstream LLVM. |
| `AGENTS.md`, Project Overview, and `CLAUDE.md`, What this is | Scope the IR priorities and backend deferrals to the present development program. Preserve the pure-Rust, source-reference and doctrine rules. Mention that the module/function textual pipeline already runs. Keep Clang and other monorepo projects outside this LLVM-core porting exercise. |
| `docs/future-work.md`, structured `Triple` discussion | Replace “permanently out of scope” with “unscheduled in the IR milestones”. Retain the requirement for an actual consumer before implementing target parsing. |
| `docs/divergences.md`, typed-pointer/backend rationale and shuffle-mask entry | Preserve the observed difference and historical evidence. Date the rationale to the current IR-only implementation and revisit it with backend work. Review the matching module-level wording in `vector_utils.rs` at that point. |
| `ROADMAP.md`, introduction, Milestone 5 and Bindings | Describe lifting and other named workloads as consumers. Preserve near-term priorities. Record backend and object work as unscheduled, with binding/FFI policy expressed separately. |
