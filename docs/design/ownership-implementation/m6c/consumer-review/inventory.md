# Consumer burden inventory and proposed specification changes

[Reference](REVIEW.md) · [Refusal boundaries](fallibility.md) ·
[Pointer fact matrix](pointers.md) · [Production hovers](evidence/production.txt)
· [Prototype navigation](evidence/editor.json) · [Compiler verdicts](evidence/compiler.txt)

**Method.** Compared the [consolidated interface](../architecture.md#future-consumer-experience),
the [production method index](../publication/methods.md) and its
[per-family contracts](../publication/matrix.md), then exercised the
deltas in external clients. Rerunning `python3 ../publication/coverage.py`
with LLVM_SOURCE pointing to the llvm directory confirmed 317 builder
spellings and 18 macro outcomes, 13 position, one folder and 39 SSA
spellings in the scanned files. All 68 release opcodes still map once.
That check covers the indexed files. It cannot prove the absence of other
public names, or semantic coverage by a Rust experiment. This inventory
groups repeated spellings by the burden and guarantee rather than
republishing the index. The earlier excluded and deferred surfaces remain
excluded. No new parser, editing, optimizer or intrinsic policy.

In the tables, **current** refers to checked-in production, **base** to
the consolidated proposal, **lab** to compiled experiments. Recommendations
beyond those tests are proposals. Inference is useful only when the input
determines the answer.

## Mathematical identity and literals

| Burden and origin | Necessary information | Recommended change, inference and cost |
|---|---|---|
| Width, IntWidth, native signed and unsigned aliases | Integer width and lane shape | In descriptor positions accept `bool`, `i8/i16/i32/i64/i128`, unsigned counterparts, `I<N>`. Normalize to `I<1>` or the matching width recursively. `i32`, `u32` and `I<32>` are **different Rust types** with the same LLVM key. No runtime comparison. Never make host isize imply target size. |
| Competing local spellings | Same mathematical identity across operands and IDs | Use one canonical `IntValue<I<32>, P>`. Do not select result spelling from the left operand, introduce three parallel wrappers or carry signedness. Expose a conventional descriptor at the boundary, accept the canonical hover in reusable code. |
| `zext<Src,Dst,V,Name>(value,dst_ty,name)` in current | Exact destination, source relation and optional properties | `entry.zext::<i64>(x)` or `::<I<137>>`. Infer source and point, omit unnamed value. `trunc` mirrors it. Keep dynamic targets as values. Use explicit signed vs unsigned instructions, predicates, overflow flags and conversions. |
| Static legality over all N | Positive widths through 2²³ inclusive, strict cast inequalities | Role bounds check kind and equality during type checking. Inline const checks force width and ordering at monomorphization on tested paths. A generic `where [(); (A < B) as usize]` fails stable Rust 1.96. Naming `I<0>` alone need not fail. Ensure every semantic constructor instantiates its check. Compile, do not rely on cargo check, doctests of unused generics or editor diagnostics alone. |
| Mixed native literals and existing values | Exact operand type, representable value | `int_add(x, 4i64)` and `int_add(x, 4u64)` share bits. Native −1i64 denotes all 64 bits set. Reject +4i32 for i64. A generic RHS accepting both natives does not give a unique inferred literal type. Unsuffixed 7 defaults to i32 and fails for i64 in this design. |
| Unique signed RHS or projected literal type | Context for unsuffixed numbers | The unique RHS (even alongside a local operand) and associated type controls accept 4. `add_literal(&mut b, x, -4)` also compiles. The single native convention drops direct unsigned support, the projected formal excludes a value operand. Neither solves unrestricted overloading. Reject automatic promotion. Keep suffixes instead of a second arithmetic family. |
| Arbitrary widths and negative input | Bit pattern vs mathematical range | `I::<37>::signed::<-1>()` and `I::<37>::unsigned::<7>()` check different ranges. Negative −65 for i7 and unsigned 128 for i7 fail. A dynamic `unsigned_like(n)` checks fit. With width >64 proved, `x.signed64(-1)` emits exact −1 at i137. General production constants need arbitrary limbs, explicit signed or unsigned normalization and a separate explicit low-bits/truncation request. The static signed lab helper stops at 128 and its folder only evaluates small cases. No proposed LLVM width cap. |
| Static or dynamic arithmetic emitter | Exact equality and available operands | Share `twice<W: Exact,P>`. One supplied width establishes both values in a lexical introduction. Independent widths go through one `match_width`. A raw Wide cannot enter add. Two different introductions cannot mix, even if runtime numbers happen to agree. Reopen a retained relation or compare once when combining independently sourced groups. |
| FP aliases | Format and element identity, independent of bit size | `f32`, `f64`, `Half`, `BFloat`, `X86Fp80`, `Fp128` and `PpcFp128`. Width 16 or 128 alone is ambiguous. Use exact literal payloads when host conversion would round. Only f32 addition and signature formation exercised for these formats. |
| Vector marker stack | Fixed/scalable, lanes, element, operation family | `Vector<i32,4>` and `Scalable<I<37>,8>`. A compare projects matching i1 lanes. Keep known elements when count is dynamic. Use categorical integer operations for eligible vectors, keeping lane selection distinct from aggregate projection. Lab `vector_add`, `vector_eq` and `runtime_length` isolate the case. Production must not require dropping known length to extract a lane. No silent splat. |
| Type descriptor and general casts | Exact admissible role and target laws | A descriptor can be general. Its use must prove lane, sized access, aggregate, parameter, result, atomic or conversion eligibility. Closed static mapping or checked role view only. Keep partial dimensions on success. A descriptor that is sized is not automatically legal for atomicrmw. |

## Ownership, lifetime and helper shape

| Burden and origin | Necessary information | Recommended change, inference and cost |
|---|---|---|
| Public Context, guard, named brands | Fresh root and real owner | Already handled by base. Optional lexical binder or a single scope around the driver. Store neither in the application. No TLS, global singleton or per-instruction identity protocol. Compact escaping root IDs have a genuine issuance boundary. |
| Continuation, return type, graph and writer lifetimes in helpers | A particular invariant append point | Replace `twice(entry.emitter(), x)` with `twice(&mut entry,x)`. The concrete parameter is `&mut Emitter<'_, P>`. Keep P for relationships. The short borrow ends when the helper returns. Its output carries P, so another helper can use it immediately. |
| Implicit reborrow vs sealed capabilities | Exactly applicable operations | Transparent Deref/DerefMut only to a *stored*, nonconstructible emitter for this point. It cannot be retargeted, defaulted, replaced with another identity, split or extracted. Cross-root swap fails. The lab editor excludes ret, br and destination from out. Do not grant the raw graph. Generic `&mut impl Trait` does not in general trigger this coercion. Use a narrow sealed capability where restricting the instruction set adds a real guarantee. Keep explicit reborrow access for ambiguous generic contexts if needed. |
| Reborrow soundness with simultaneous writers | Publication cannot be duplicated | Require a private point-bound receiver containing its actual short publisher loan. Deref cannot synthesize a fresh façade with a borrowed publisher. For simultaneous logical positions enter one existing short reborrow at a time as in [positions](../positions/decision.md), then coerce that writer. If an implementation stores only a detached position, use the existing explicit projection there. No hidden runtime borrowing. |
| `block.id(value)` vs permanent local | Exact identity of a particular object | `value.id()` copies the permanent typed key. Admitting it back in the same point would be redundant. The records example deliberately does it to test the boundary. Keep an SSA variable, a retained construction definition and a permanent LLVM key distinct. Never attach universal `id()` to a type that may denote a provisional PHI. |
| Repeated `.value()`, `.view()`, checked conversions and capability letters | Borrowing, mutability, point and result vs instruction | Plain arithmetic returns its typed result. Require detailed outcome only to handle insertion vs reuse. A verified shared receiver lends the matching read capability. Pass a borrowed resolved observation directly. Do not hide identity admission in an infallible Into. Use explicit projections only for a new role or authority. |
| Immutable packet vs observation | Persistence without retaining a writer | Keep immutable type, schema, pair membership and origin over visits. Re-establish live endpoints and source availability. A copied schedule may duplicate knowledge, never authority, private SSA history or initialization evidence at another point. |
| Graph builder, lifetime annotations and completion | End of one block vs graph completeness | Consume the exact block on ret or successful branch. Builder remains the actor. No continuation type in repeated `generate(&mut bound,name,abi)` calls. Keep open bodies scheduled. The transcript's export checks the whole owner. No hidden terminator or mandatory finish. |

## Declarations, calls and record access

| Burden and origin | Necessary information | Recommended change, inference and cost |
|---|---|---|
| Signature descriptor plus `d.typed()` | Matched signature, owner and ABI | Already eliminated in base. `declare::<fn(...) -> ...>` yields a typed key, `define(&d)` projects it. Keep runtime signature interpretation separate. Remove post-publication hooks as described in [atomic declarations](fallibility.md#atomic-typed-declarations). |
| Function, entry, block parameters | Function ordinal vs declared block contract | `f.params()`, `entry.function_params()`, `block.params()`. Separate from auto PHIs. Never use general operand indexing to retrieve either. |
| 16-tuple ceiling and recursive public list types | Ordered exact argument membership and cardinality | Actual fn tuple 16 accepted, 17 E0277. Keep tuples for ordinary arities. Permit a named flat parameter schema as a data description of ordinals plus types. Lab `Run<T,N,Rest>` admits arbitrary finite grouped lists within compiler and representation limits. Nested arrays are 816 bytes for this 17-argument probe. Prefer lazy named projections and iterative runtime sequences at scale. Rust recursion and type length remain real limits. |
| Named packet vs struct parameter | Wire identity and source field names | `PacketArgs` in the caller is a parameter view, never an LLVM struct argument. Normalize the flattened sequence for ABI matching. Preserve any stricter nominal and semantic contract separately. A definition cannot choose its own unchecked parameter extractor. An optional derive may generate selectors. Plain tuples and runtime builders need no derive. |
| Heterogeneous varargs and bundles | Typed fixed prefix, ordered trailing roles, tag, multiplicity | Static pack or restricted `args.push(v)` sink for a runtime sequence. Scope the sink to the operation, source and use. No public raw item or inverse conversion. A repeated pointer is two uses. Fixed-prefix types checked statically, dynamic ABI matched once including return, retained callee and attributes. No implicit C promotions. Require explicit caller promotions. |
| Fluent chain exposing More and Review | Bundle-specific obligations | Lab tests heterogeneous i64/ptr tail and i32/i64 bundle inputs. Prefer **target** `entry.call_with(callee, fixed, options)` with role-specific typed options only when needed. Final arity includes tail, callee and bundles. Reject tag misuse. Test protocols independently. Synthetic review bundle only verified. Keeping the common `call` uncluttered avoids an exponential overload family. |
| Optional global, constant and address handles | Storage vs pointer SSA value, address space | Preserve global identity separately from a pointer to its storage. Bind a stored key once. Produce typed null with contextual or explicitly chosen access. A null schema promises nothing about access. Opposite AS requires an eligible explicit operation. |
| TypedPointerValue, AccessSchema, TypedAddress, redundant load descriptor | Address identity, element interpretation, target compatibility | Consolidate local pointer access in one typed family. `Ptr<T, AS>` describes a schema, `Pointer<K,P,AS>` is the actual admitted local and `PointerId<K,AS>` persists it. A typed access should infer load/store type. `p.interpret::<T>()` changes only the view. Bare opaque pointer load rejected. A runtime interpretation stores its dynamic fact. |
| Register, allocate, then recover schema from builder | Nominal identity, physical layout, operation eligibility | Static anonymous schemas direct. Resolve identified or dynamic declarations once. Cache immutable structural plan independently from target proof. Bind a physical proof to immutable DataLayout, address space, relevant type bodies and specific role. An identical immutable policy can reuse a portable proof across modules. A named body key remains owner-specific. A layout-token loan that grants mutation cannot substitute for a stable layout identity. |
| Indices, field traits and generic ordering | Nominal origin and exact ordinal | Prefer associated constants `Record::HEADER`, optionally composed with `.then`. Put the sole uninferable destination first. Preserve a manual, source-backed selector for important navigation. Split a chain when the intermediate pointer is needed. Distinguish array GEP from vector lane operations. No pointer casts. |
| Aggregate, nested array and recursive schema markers | Structural projection and finite layout | `[Record;256]` works via closed field projection. Keep ordinal membership and exact selected type. A recursive pointer stops physical expansion. A by-value cycle cannot pass sizing. Static Rust descriptors must not force huge by-value Rust objects during lowering. Use explicit graph registration for identified recursive bodies. |

## SSA, readers and shared effects

| Burden and origin | Necessary information | Recommended change, inference and cost |
|---|---|---|
| Current declare_int_var, declare_float_var, pointer-space and poison variants | One eligible SSA schema plus initialization policy | Only on a preclaimed SSA writer, one unnamed `var::<T>()`, `initialized(value)` inferring static or admitted shape and an explicit `.poison()` choice. For a runtime empty variable take an admitted schema. A name is optional diagnostic information, separate from LLVM naming. Poison must never be invented from an absent definition. |
| Empty vs proven initialized | Path-specific definite assignment | The affine empty local tests Rust initialization only. [Attached](examples/attached.rs) separately tests an initialized slot persisting in the function across forgotten authority. The compiler rejects read-before-assign and a wrong assignment. **Target** keep write authority in the attached function component. A generic local read is direct only with valid definition and all required placement facts. General CFG reads can create PHIs and remain checked. Never restore internal SSA bookkeeping from application snapshots. |
| `head.call(...)` and `br_call(...)` | Ordered, destination-specific inputs usable on this edge | `br(head.with_args((x,y)))` as target spelling, direct `br(head)` when empty. The lab tests one argument. Repeated switch destinations retain every occurrence. Keep source checks, pending automatic demands and the [production br_call finding](../production-findings.md) independent of the rename. |
| Current `LifterSession::step` | Interrupted prefix, cursor, register knowledge and authoritative graph | Real PC advances before some errors. The injected refusal leaves a PHI and an add. Save a pending assignment and its exact operand, then reborrow and resume that stage. Blindly skipping or re-emitting a whole source step is wrong. The [real replay](README.md#real-readers-step-and-recovery) ends byte-identically. No register model in LLVMKit. |
| `SameOperands` and direct AddInst | Concrete pair with an established relationship | Equal static keys can rely on a shared generic. Two runtime iN values may have different N. Retain the exact pair through swap and use its typed projections. A verified AddInst does not turn its result into an instruction. |
| Classified, occurrence, key and ID families | Traversal, incidence and recoverable typed identity | A typed ID resolves only in its family. A comparison key cannot resolve. Expose one pure verified role iterator after identity admission. Retain multiplicity and PHI predecessor/index. Keep separately resolved globals distinct. Never introduce public User, erased Value or universal operand getter. |
| `Result<Option<...>>` and error sprawl | Genuine absence vs refused operation | Use Option for pure absence, a domain error for a required exact lookup. Distinguish missing, incompatible, wrong owner, unavailable and incomplete. One checked admission then direct projections. When independent absence and failure really coexist, preserve both. The lab Error enum groups harness conditions and is not the proposed production taxonomy. |
| Imports, associated types and capability arguments | Extensible algorithms vs concrete instructions | Inherent operations on concrete receivers, a small optional prelude for common types and derives. Require trait imports only for actual abstractions. Avoid returning a blanket impl Trait hiding applicable typed operations. Keep projections behind inherent methods. A helper may name P and its mathematical family. |
| Name, flags, outcomes and folder variants | Distinct real effects | Maintain ordinary `int_add`, last-argument `int_add_named` and detailed outcome access. Compose flags only on eligible operations. Preserve semantic ownership of `Recognized` vs `Custom`. No stored last instruction, global flag state or duplication per scoped, static, literal and dynamic path. |
| C++ convenience, specialized operations and unverified inputs | Operation-specific eligibility | Keep alignment, volatility, atomics, no-wrap, exact, constrained FP and special terminator rules where applicable. Infer the rest. No implicit repair or integer-to-pointer conversion. The [existing contracts](../architecture.md#instruction-and-fallibility-contracts) govern these unmodified families. |

## What the editor actually shows

On rust-analyzer 1.96.0 (ac68faa), compare [workspace](evidence/production.txt),
[hooks](evidence/hooks.txt), [all prototype probes](evidence/editor.json) and
[actual downstream reader](evidence/reader-editor.json). The JSON records
hover Markdown, line-numbered type hints, filtered completion labels, jumps,
references, implementations and expansions where applicable. Locations use
the editor's selected range, not a grep approximation. Compiler controls
are separate from editor feedback.

| Action | Observed result and implication |
|---|---|
| Hover record then offset | `Pointer<Struct<RecordData>, Point<'_, R>>` then `Pointer<I<64>, Point<'_, R>>`. The access type is visible. The descriptor spelling `Ptr<Record>` is not the actual local hover. |
| Hover the alias Word | The declaration displayed `IntValue<I<<expr>>, P>`. Hovering the result exposed the canonical key and point anyway. Do not add a universal alias layer to promise short hovers. |
| Complete Row:: and jump to both selectors | KEY, VALUE and PAYLOAD appear. Manual PAYLOAD resolves to frontend.rs line 12. Generated VALUE resolves to the proc macro and derive invocation. Expansion recorded on Header. |
| Complete the concrete block and the helper | Both list int_add and memory methods. Only the block has ret, br and destination. The helper is deliberately broader than a pure-add capability. The editor alone does not establish authorization. |
| Hover the dynamic loop | `IntValue<Same<'_>, Point<'_, R>>`. The width is runtime data. An inlay on a retained pair shows EqualIds. References find the helper and consumers. Trait navigation finds the two eligible CallInput implementations. |
| Hover large call and role packet | The general projection shows nested tuples. The named projection shows `PacketArgs<Point<'_, Lexical<'_>>>`. The growing variadic type leaks recursive More parameters. Runtime Arguments completion shows push and no getter. |
| Current verified reader | `AddInst<'_, i32, DynBrand, ReadOnly>` and `SameOperands<IntValue<'_, i32, DynBrand>>`. The narrow adapter hovers as `Sum<'_>`. Reads have no writer. |
| Check the wrong input | Typed i32 for i64 gives E0271. Different field roots E0271, unavailable authority E0599 or E0382. Fresh dynamic groups E0521 and cross-root E0716 reference lifetime escape rather than LLVM semantics. Explain these patterns in rustdoc. Const failures E0080 require instantiation. |

The editor logs are targeted observations of the supplied alternatives.
No complete production editor certification follows. Source navigation
missed the iterator helper in macro expansions. Always inspect the expansion
and test the consumer. Inline const failures may be invisible in the editor.

## Proposed changes to the specification

* **D1, D2, D14–D17.** Permit restricted reborrowing by coercion only with
  the stated non-exchange invariant. Keep entry parameter names unambiguous,
  point-bearing operands, permanent local identity extraction, explicit SSA
  capture, generic initialization and source-qualified branch arguments.
* **D3, D4, D6, D12.** Normalize signless keys before matching, project
  all known dimensions independently, and let admitted operands carry
  exact relationships. Separate access interpretation, layout applicability
  and execution facts. Preserve nominal distinctions through normalization.
* **D5, D7–D10, D13.** Derive ordered parameters and result projection from
  one closed signature. No downstream hook after publication to complete
  ordinary typing. Retain every structural occurrence. Verified role reads
  can be direct only for total storage. Maintain checked unverified reads.
* **D11 and D18.** Preserve source provenance, real editor and compiler
  controls, release-oracle execution and a refusal witness for each Result.
  Compile every const guard. Treat absence of a panic in an optimized leaf
  as local evidence only. Keep all existing D18 acceptance requirements.

These are proposed deltas. The base's acceptance gates, defect register,
ordered milestones and independent verification stay authoritative.
