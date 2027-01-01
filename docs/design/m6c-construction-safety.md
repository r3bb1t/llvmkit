# M6C construction safety investigation handoff

**Historical handoff.** Resume from the [D1–D18 specification](ownership-implementation/m6c/architecture.md).
Do not apply candidate patches or older recommendations as instructions.

The later [construction and ownership discussion](ownership-implementation/m6c/README.md)
records design directions, isolated Rust experiments and
[auxiliary doctrine drafts](ownership-implementation/m6c/doctrine-drafts.md).
The historical investigation below retains its original checkpoints.

The investigation stopped at [M6 checkpoint `ee05047b`](https://github.com/r3bb1t/llvmkit/commit/ee05047b315a89e1fff16cbe98c0cae0296628b6).
It used the existing checkout, Rust 1.96.0 and LLVM 22.1.4. This is a
record of findings and prospective changes for review. The
[approved semantic design](semantic-instructions.md),
[ownership checklist](ownership-implementation.md) and [post-M5
handoff](ownership-implementation/handoff.md) still govern implementation.
No M6C source migration was started. M6 remains open and M7 remains pending.
GitHub's M6 branch tip was confirmed at `ee05047b315a89e1fff16cbe98c0cae0296628b6`.
The validated `feature-71/memory-alias-architecture` tip was confirmed at
`8ea00b239e8919b1f6a466d09202e481748fab73`.

## Preserved implementation

The separate [operand classification decision](classified-instruction-operands.md)
records the removal of public `User` and unrestricted indexing. The
[M6 checkpoints](m6-in-progress.md) contain exact source trees and test
commands. The latest one preserves the RMW input and old result at a shared
exact type, including operation-specific scalar and fixed-vector categories.
The earlier checkpoints cover classified floating arithmetic, protected
integer operands, compare-exchange projections, nominal field literals,
and physical schemas from verified loads and stores.

The RMW checkpoint ran the IR unit suite, focused IR and parser suites, the
downstream compiler harness, provenance checks, rustfmt and strict workspace
Clippy. LLVM verified the emitted fixture and use lists, and `llvm-diff`
matched the native input. The original scalable RMW FileCheck assertions
were exercised unchanged. The inherited strict optimizer gaps and the
metadata-only compilation slowdown remain recorded in the M5 handoff.
There is no final M6 performance comparison or exit-gate result.

The [protected Record loop](ownership-implementation/record-protected.rs)
is the executable implementation reference. Static selection is infallible.
Emission is immediate with normal folding and still uses
`PublicationError`. A standalone primitive `FieldLiteral` materialization
has the narrower `MutationInterrupted` result and consumes no body revision.

## Findings and reachability

| Current boundary | What it protects and how it can be reached | Candidate change |
| --- | --- | --- |
| `Module::layout_token`, `LayoutToken::module` | Acquisition is already infallible. The token grants exclusive writes while `module()` returns a live shared view for the full module lifetime. A held view can stream into a user `fmt::Write` that also captures the same layout token. The production integration test `assembly_observation_refuses_reentrant_writes_to_its_owner` exercises the returned `PrintingAssembly` and `MutationWhilePrinting` errors. | Lend live graph reads for a short reborrow of the root writer. Separate stable type identities and literal data from live layout, use lists, metadata and identified bodies. |
| Builder `&self` operations and callbacks | A name implementing `AsRef<str>` can emit through the same shared builder before the original operation completes. `typed_gep_accounts_for_a_reentrant_name_before_registering_types` covers the callback and uses a test-only near-maximum revision to expose exhaustion. | Use `&mut self` for publication. Complete downstream name conversion, folding and preparation before the first irreversible change. |
| Analysis and iteration | `analysis_read` already lends short authority. `FunctionAnalysisManager::invalidate` can observe a revision through a longer `FunctionView`. In `find_values_affected_by_condition`, a callback during traversal can change the comparison or a dependent subtraction before traversal finishes. This mixed-read concern came from source review and was not executed. | Require the short read capability across traversal and acquisition, including indirect callbacks. Where editing from a callback is intentional, collect owned facts first and revalidate them at application. |
| `with_position`, `require_ordinary_insertion` | An independently selected existing anchor can interrupt a PHI or EH prefix or a `musttail` return suffix. Arbitrary positioning also needs owner, membership, placement and liveness checks. Expired and unknown availability remain real for separately supplied IDs. | A freshly appended open block can lend its own ordinary insertion point. Preserve a checked path for existing anchors and independently supplied IDs. |
| `schema_ir_type`, `FieldLayout::plan_mint`, `MintPlan` | Registration is identified-name based. A same-name body with different fields or packedness produces `StructBodyMismatch`. Two nested Rust declarations can request the same LLVM name even in an empty module. An open downstream field can describe a by-value cycle through its enclosing schema and reach `RecursiveStructBody`. A function-only editor may lack authority to define a missing schema. | Separate fresh definition, retrieval from established evidence, explicit external binding and runtime refinement. Retain a plan for genuinely dynamic or open declarations. |
| `admit_alloca` and layout eligibility | Setting an AMDGPU triple with a layout whose alloca space is zero can produce `AmdgpuAllocaAddressSpace`. Dynamic opaque types, non-local target extensions and scalable aggregates require operation-specific admission. LLVM accepts certain homogeneous scalable-vector structures for alloca, load and store and refuses them as GEP sources. The current finite acyclic static scalar, pointer and array field grammar carries more information than the dynamic sizedness query. | Retain a validated target stack configuration and recognize a closed, operation-eligible static subset. Continue to admit externally imported layout and target-extension information. |
| `PublicationError::RevisionExhausted`, `EditRevisionExhausted` | Fresh writer acquisitions for alternating property edits can exhaust the body counter without growing the arena. Repeated public unverify and verify can exhaust the separate verification generation. The practical boundary tests seed counters near their limit using private fixtures. | Remove ordering from equality-only revisions and retain generation identity across rollover. Preserve writer coalescing and independent target invalidation. |
| `PublicationError::Interrupted`, `MutationInterrupted` | `PendingSemanticEdit` arms interruption before publication. A separate marker protects constant-user publication. Existing tests inject unwinds inside a publication and catch them inside the writer callback. A downstream panic before a publication, or a sink panic during an observation, is a different case. No ordinary public input that interrupts the protected Record kernel was demonstrated during this investigation. | Keep the M5 guards and same-writer refusal until the replacement publication kernel and its downstream boundaries are demonstrated. |
| Opt-in names and external substitutions | A requested name with an embedded NUL can be refused through supported public calls. `NameExhausted` follows a fully occupied `u32` suffix cycle, with a reduced test-only mask used in boundary tests. Dynamic operands can be foreign, retired, unavailable or mismatched in exact type. A custom folder may fail or return a substitute with any of those defects. | Validate external names and exact-name binding separately. Admit independent inputs at their actual boundary. A sealed trusted folder must preserve owner, type, schema and availability as well as its error behavior. |

The source anchors are [layout_token.rs](../../crates/llvmkit-ir/src/layout_token.rs),
[position.rs](../../crates/llvmkit-ir/src/ir_builder/position.rs),
[module.rs](../../crates/llvmkit-ir/src/module.rs),
[publication_authority.rs](../../crates/llvmkit-ir/src/module/publication_authority.rs),
[struct_schema.rs](../../crates/llvmkit-ir/src/struct_schema.rs),
[asm_writer_basic.rs](../../crates/llvmkit-ir/tests/asm_writer_basic.rs),
[signature_publication_tests.rs](../../crates/llvmkit-ir/src/module/signature_publication_tests.rs),
[assumption_cache.rs](../../crates/llvmkit-ir/src/analysis/assumption_cache.rs)
and [value_symbol_table.rs](../../crates/llvmkit-ir/src/value_symbol_table.rs).

## Evidence that needs attention first

The [clean-build Phase 1 checkpoint](ownership-implementation/m6c/experiments/README.md)
confirms the nominal identity violation independently of any runtime
failure and records the completed borrowing and generation spike. The
following observations describe the original handoff and its controls.

A downstream Rust 1.96 metadata probe defined two different schemas on
`Tag<for<'a> fn(&'a ())>` and `Tag<fn(&'static ())>`. It compiled functions
that return `StructOf`, `SchemaValue` and `LoweredField` under the second
schema from a value under the first. The analogous `StaticAccessValue`
control failed with E0308. The probe was compiled against the cached
`libllvmkit_ir-82d2381986c69c80.rmeta`; the cache artifact was not tied to
a clean build of `ee05047b`. The current source still uses covariant
`PhantomData<fn() -> S>` or its layout equivalent for the affected
carriers. This establishes a compiler-level evidence problem. No runtime
misuse was attempted. The experiment used the downstream
`coherence_leak_check` lint allowance to declare the two schemas.

The [retagging probe](ownership-implementation/m6c/schema-variance.md)
preserves its source and observed control diagnostic. The first
implementation item after review would be to confirm against the exact
source build and make all nominal and layout evidence invariant wherever
the marker determines which facts may be trusted. Reuse
`module::Invariant<T>`, already used by `FieldSelector` and the
schema-bearing address and value wrappers. A motion from a covariant
view into an indexed static projection such as `FieldSelector::project`
or aggregate read needs this audit before strengthening the signature.

At the original handoff, the [isolated borrowing and generation spike](ownership-implementation/m6c/feasibility.sh)
had only been attempted in a shell without Rust on PATH. The Phase 1
checkpoint records its later successful positive and negative controls.
In particular, ordinary invariant lifetimes can unify across independently
borrowed owners. Fresh scope identity requires a generative boundary.

Existing native LLVM probes found that a quoted identified type name
containing NUL was rejected, that a homogeneous scalable-vector structure
could be allocated, loaded and stored but could not be indexed with GEP,
and that a sized non-local target extension was rejected by alloca even in
the configured AMDGPU space. These were focused probes, separate from the
M6 validation gates. See `LLLexer::LexVar`, `Verifier::visitAllocaInst`
and `Verifier::visitGetElementPtrInst` in the pinned LLVM tree.

## Proposed direction for review

Use short public graph reborrows with a writer that owns the exclusive body
loan. Start with an API restriction and audit each indirect route through
`Display`, annotated printing, type and value display, pass views,
analysis acquisition and context lookups. A streaming printer can hold
the real graph read while writing to its sink. An owned assembly snapshot
lets a formatter invoke arbitrary downstream code after graph observation
has ended, at the cost of buffering. A long-lived read-only capability
alone leaves the current temporal overlap. A staged approach can narrow
public loans over the existing storage first. A private body split then
strengthens publication where the cells still admit problematic borrowing.

Distinguish a fresh coherent owner from recovery of an interrupted owner.
Lend a new function and its new open block directly when created in the
current writer, and keep checked reopening for external identities. A
single generative entry-point loan is a practical candidate for dynamic
owners. Use ordinary `&mut` methods within it. Local operands carry the
whole point lifetime so they survive sequential writes. They do not carry
the mutable borrow of one method call. Use consuming handles for
terminating a block or retiring a value. The proposed consumer shape is:

```rust,ignore
let mut writer = module.writer();
writer.with_entry(|emit| {
    let record = emit.alloca::<Record>();
    let offset = emit.field_gep(record, RecordFields::OFFSET);
    emit.store(0i64, offset);
    for _ in 0..iterations {
        let old = emit.load(offset);
        let next = emit.int_add(old, 4i64);
        emit.store(next, offset);
    }
});
```

This signature is a target conditional on the operation audit. A real
remaining representational limit stays a narrow error on the affected
operation. Entry admission alone cannot reserve effects of an arbitrary
runtime loop. No emission macro or count is part of the proposal.

Let external schemas provide declarative data over a transitively sealed
finite grammar. Seal evidence construction independently of the declaration
and host conversion traits. A type equivalent to
`Schema<Tag, Fields, Packing>` can preserve the full declaration identity
and permit a derive or a manual declaration. Separate nominal identity,
exact LLVM type identity and printed names. For an explicitly structural
literal-struct mode, LLVM interning follows field types and packedness.
This would change the type identity and text of today's identified
`IrStruct` and needs an explicit choice. For fresh identified schemas,
reserve an unambiguous owner-local identity and select a presentation name
under a documented policy. Exact binding of an imported identified body
checks owner, identity, body, packedness and nested types before minting
evidence. Retrieval from an established witness is already modeled by
`StructOf::as_type`. Typed field projections can carry the prepared
field type or project from the sealed shape without indexing arbitrary
stored bodies. Keep LLVM's by-value cycle rules and the distinction
between recursion through opaque pointers and layout recursion.

Audit analysis revisions separately from order-bearing arena data.
`AnalysisRevision` consumers examined compare equality. Constant
forward-reference rewriting uses arena order and prefix cutoffs. Keep that
order even if analysis keys use identities. One candidate materializes an
`Arc` epoch only when an owned observation needs it and invalidates by
dropping the current epoch. Compare real identity and owner. A retained
weak reference prevents reuse of the old allocation while it matters.
This can affect `Copy` analysis keys and refcount costs. A lower-churn
alternative uses a `Copy` native segment slot and offset, with one stored
segment record at rollover. Include the segment in writers, caches and
reports so old writers and old reports cannot match a new low offset.
Benchmark both under write-only loops and observation between writes.
Retain existing per-target ABA markers and separate constant-user,
function and module dependencies. A separate process-wide module tag
counter and the `u32` name suffix domain also have finite limits.
Compact freely copied dynamic IDs require an explicit policy before
changing owner identity, since old copies can persist indefinitely.

For publication, prepare immutable operands, layout, position, names and
the real fold outcome before entering the private irreversible step.
Use a non-Copy prepared operation to carry the established facts once.
The commit path still has to publish the record, reverse edges, index
entries, constant-user state and placement immediately. Review
`append_unnamed_value_with`, `link_instruction`, `push_instruction`,
`register_instruction_uses`, `Context::publish_constant_user`,
`UseList::push_front` and name publication. Their current storage paths
include indexing, dynamic interior borrowing, arithmetic and ordinary
allocation. `FieldSelector::project` has an internal `expect`.
`StructLayout::element_offset` and `element_offset_in_bits` use direct
public indexing. Source review recorded those sites. No additional runtime
panic probes were run. Dynamic queries need checked index inputs or checked
returns. Static paths should carry the selected field in the representation.

There is no completed proof that the existing built-in commit is total.
For review, separate representational capacity from allocator failure.
`boxcar` has a capacity-overflow panic, and ordinary Vec growth and layout
arithmetic have finite limits. Specify the actual addressable limits and
show why each operation falls inside them, or preflight the affected
publication and return its specific error. Ordinary allocation is
compatible with direct return where the representational domain is proven.
Deep external layouts need a depth-safe traversal rather than dependence
on available call stack. Move extension callbacks and destructors before
the irreversible step or after independently coherent publication. Keep
immediate partial success, use-list order and existing interruption
recovery. Fault injection remains evidence for recovery, not an ordinary
public-input failure.

## Proposed amendments and remaining work

1. Confirm and close the variance finding and add a downstream compiler
   regression before generalizing any affected checked projection.
2. Prove the short observation and fresh writer boundary, including the
   actual formatter adapters, analysis read and invalidation routes, parser
   split authority, fresh block creation and ordinary Record control flow.
3. Prove closed external declarations and the distinct fresh, retrieve,
   bind and runtime-refine contracts. Check malformed names, conflicting
   bodies, packing, cycles and target-specific operation eligibility.
4. Prototype epoch changes separately from target freshness and per-write
   recovery. Keep existing M5 semantic and performance comparisons.
5. Audit the complete built-in publication and normal folding paths.
   Finalize signatures only after concrete acceptance tests, including
   caught interruption, early exit, genuine dynamic errors and immediate
   loop emission. Use the existing paired performance methodology and
   measure cold and repeated schema construction, formatting, analysis
   queries, handle size, allocation counts and downstream compilation.
   The final M6 gate remains open, including precise analysis preservation
   and the documented compilation and lifting evidence.

The [recovery checkpoint](ownership-implementation/m6c/recovery.md)
preserves the five remaining M6 implementation candidates, existing
compiler fixtures and available results. Integration and verification
remain open for those candidates. The approved scope keeps M7 behind the
M6 gate. Review of the evidence invariance correction can proceed
independently of the broader writer and storage work.
