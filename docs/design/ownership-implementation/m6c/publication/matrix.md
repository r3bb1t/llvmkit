# Strongest justified construction signatures

[Research index](README.md) · [Find a current method](methods.md)
· [Shape and property reference](../emission/reference.md)
· [Closed write path](commit.md) · [Storage](limits.md)

**Historical coverage input.** Retained for `coverage.py` and the
original experiments. Use the [canonical instruction contracts](../architecture.md#instruction-and-fallibility-contracts)
for decisions, including checked compact owners, typed lookup and D18.
Production totality remains unproven.
Every direct emission below requires a healthy exclusive append issuer,
total internal storage and registration for that case, admitted layout
and operands available **here**, and a trusted total folding path. This
is the same issuer whether called through a block, a restricted helper,
or a scoped loan. Until each dependency is established, preserve the
actual narrow error. The current general publisher can still refuse a
write. No example unwraps that refusal inside a direct method.

`I<T>`, `F<T>`, `P<S>` and `A<T,S>` denote integer, FP, pointer and
interpreted address families. T includes scalar or precise vector shape
where applicable. `Of<T>` means the concrete associated family for T,
never a common value container. `Mask<T>` preserves lane count and
scalability with i1 elements. `End` means the receiver is consumed,
usually returning unit. A specialized continuation may be inferred.
`R<X>` means a **real** `Result<X, relevant diagnostic>` for the
uncertainty in the last column. A fallible consuming terminator must
return the still-open authority on refusal or leave that same point
revisitable with all prior successes. No implicit retry.

## Shared effects

| Input or operation | Strongest signature | Where a refusal survives |
|---|---|---|
| Compose configuration, properties, selectors, names and helper views | Direct pure builder or projection | A raw alignment, enum, ordering pair, flag conflict or incompatible property set requires admission at selection. A builder's final emission inherits the corresponding row. No generic policy allowing irrelevant flags. |
| Unnamed emit | Direct for rows with established facts | While a writer can observe interruption, printing, revision exhaustion or unproven storage, keep `R<Output>`. [Observed cases](README.md#faults-inside-real-construction). |
| `op_named(..., &str)` | `R<Output>` for an actual insertion | Invalid local name, unrepresentable suffix or exhausted LLVM sequence. Borrow spelling, do not sanitize. A reused value spends no name. A known valid unique admitted binding can be installed directly inside the same private commit. |
| Detailed outcome | Same errors as original operation, `Emission<Of<T>, Inst<Op>>` on success | Inserted carries exact instruction and typed result, reused carries only the typed result. Void and guaranteed writes do not need a reuse variant. |
| Exact host bits or exact-width primitive | Direct `I<T>` or `F<T>` through a sealed conversion | Wrong static width fails compilation. An arbitrary numeral, incompatible encoding, excess bits, rounding policy or caller conversion needs `R` where discovered. No implicit sign extension or truncation. |
| Structural types, pure leaf constants | Direct after exact kind, shape and representability are established | Raw integer width, vector count, address space, illegal element, recursive body or unsupported target needs `R`. Avoid hidden registration and observable half-interning. |
| Aggregate, expression, block-address and global-reference constants | Direct only for fully admitted bounded constructors with total user publication | `R` for element count/type, scalable form, opcode/flags, referenced owner, unresolved/illegal target or remaining user effects. A constant with operands publishes uses, even outside a block. |
| Built-in folding, no-fold mode | Direct reuse, constant, or ordinary insertion in the supported grammar | Genuine unsupported materialization or a still-fallible fold path propagates `R`. Preserve recognized non-direct replacements. Never silently turn an error into a decline. |
| Operation-relative custom folder | Direct for a total choice among bound eligible candidates or decline | `R` for arbitrary candidate admission or a callback returning an error. Recheck only missing ownership, type, availability, stability or role facts. Explicit custom substitutions retain downstream semantic responsibility. [Evidence](commit.md#real-downstream-callbacks). |
| Metadata or debug attachment | Direct only for an already eligible local record and destination | `R` for imported/independent identity, invalid scope, unsupported attachment, bad placement, incompatible metadata or dependent writes outside the closed path. |
| Callback, iterator or notification | Preserve its own return type | Fallible callbacks propagate their errors. Prepare dynamic input before publication. A post-commit error cannot erase a successful operation. Rust cannot promise downstream non-panicking behavior. |

Do not choose a different return type based on whether this invocation
happened to fold. The signature must cover the most demanding reachable
path. A partial static shape retains all known dimensions. An admitted
exact runtime witness carries its identity through loops and repeated
helpers. Two independent dynamic markers do not prove equality.

## Identity and loans

| Public operation | Strongest signature | Remaining evidence |
|---|---|---|
| Fresh anonymous owner, fresh scope | Direct with a total issuer, scope returns the closure's result | Fixed escaping tags require `R` on exhaustion, explicit exclusive brand registration on conflicts. No per-function root protocol. [Alternatives](limits.md). |
| Reserve or define a named struct, admit schema/layout | `R<Schema<T>>` from independent descriptions | Exact name, conflicting body, unfinished recursion, sizedness, target and actual layout. Reuse an admitted schema directly. |
| Declare a function, global or global string | `R<TypedId>` on raw requests | Reserved or duplicate exact symbol, name validity, linkage, signature, initializer, section, address space, contained-type count or data layout. No implicit renaming of exact linkage contracts. |
| Define, attach, reopen, resume, position, restore point | `R<Writer>` for an external ID, direct reborrow of a known healthy position | Check owner, function, incarnation, membership, definition status, attachment, insertion and interrupted state. No arbitrary repositioning of the append-only emitter. |
| `params`, `argument`, `emitter`, save position, `id`, scoped entry on established point | Direct typed reads and reborrows | Dynamic index or independent restoration can miss. Pure observation cannot create a PHI or spend a revision. |
| `resolve`, `try_view`, `admit`, `match_shape` | `Option` for absence, `R` for an incompatible requested use | Foreign/stale IDs, sibling source, insufficient dominance or independently discovered relation. A live local proof is reused. Persistent identity alone grants no permission. |
| Inspect or expose module | Direct immutable loan of a known coherent graph, `R` on independent recovery or demand for completeness | Interrupted owner, missing work or incompatible state. Verification is separate and still fallible. Completing a closed single block needs no redundant finish. |

## Arithmetic

| LLVM instruction | Direct after admission | When the checked form is required |
|---|---|---|
| Add, Sub, Mul | `int_add(x,y) -> I<T>`, likewise subtract and multiply | Unknown equality, width or flag legality. Legal no-wrap promises belong to execution semantics. |
| UDiv, SDiv, URem, SRem | `int_udiv`, `int_sdiv`, `int_urem`, `int_srem -> I<T>` | Same exact shapes. Exactness only on eligible divisions. No runtime nonzero test, sanitization or host trap to implement folding. |
| Shl, LShr, AShr | `int_shl`, `int_lshr`, `int_ashr -> I<T>` | Match amount shape. Overlarge shift follows LLVM semantics. Restrict exact and overflow flags by opcode. |
| And, Or, Xor | `int_and`, `int_or`, `int_xor -> I<T>` | Admit independent shapes and applicable properties such as disjoint OR. Integer negate and complement inherit their underlying operations. |
| FAdd, FSub, FMul, FDiv, FRem | `fp_add`, `fp_sub`, `fp_mul`, `fp_div`, `fp_rem -> F<T>` | Missing FP type equality or incompatible explicit FP policy. Require the precise format and lane relation. |
| FNeg | `fp_neg(x) -> F<T>` | Admit FP eligibility and applicable fast-math flags. |
| ICmp | `int_cmp(pred,x,y)` or pointer comparison → `Mask<T>` | Match eligible shapes and pointer spaces. Null tests inherit pointer admission. |
| FCmp | `fp_cmp(pred,x,y) -> Mask<T>` | Match FP shape and legal predicate family. |
| Freeze | `freeze(x) -> Of<T>` | Admit freeze eligibility. An existing provisional value is not proof of semantic equality under future extensions. |

The same cases cover admitted fixed and scalable vectors. Do not equate
a scalable minimum with a fixed lane count. D10 preserves LLVM poison
and execution preconditions. D17 forbids malformed **structure**.

## Casts

| LLVM instruction | Direct for a proven relation | Otherwise require admission |
|---|---|---|
| Trunc, ZExt, SExt | `trunc::<D>(x)`, `zext`, `sext -> I<D>` with source lanes | Strict direction, equal lanes, integer eligibility, legal flags. A dynamic source still yields the known destination. |
| FPTrunc, FPExt | `fp_trunc::<D>`, `fp_ext -> F<D>` | Legal ordered FP widths, unchanged lanes, properties. |
| FPToUI, FPToSI, UIToFP, SIToFP | Cast to exact destination family | Admit source and destination categories and lane relation. Out-of-range runtime data is a semantic question. |
| PtrToInt, IntToPtr | `ptr_to_int::<D>`, `int_to_ptr::<S>` → corresponding integer or pointer | Address space and supported pointer interpretation, lanes and relevant target constraints. |
| PtrToAddr | `ptr_to_addr(p)` → address-width integer | Need the address width for that space from the admitted layout. |
| BitCast | `bitcast::<D>(x) -> Of<D>` | Legal categories, equal total size and scalability, pointer rules. Equal input and destination may legitimately reuse only where that operation permits. |
| AddrSpaceCast | `addrspace_cast::<S>(p)` → pointer in S | Require distinct spaces and applicable pointer shape. [Same-space defect](../production-findings.md) stays open. |

Reject known mismatches at compilation where Rust can express them.
Otherwise establish the exact relation once before the emitter. Do
not recast or narrow a result to recover information just established.

## Selection and projections

| LLVM instruction | Direct for an established contract | Otherwise require admission |
|---|---|---|
| Select | `select(c,x,y) -> Of<T>` | Check exact arm agreement, selectable type and condition. Scalar i1 selects the whole value. A vector mask must agree on lanes and scalability. |
| ExtractValue, InsertValue | `extract_value(r,path) -> Of<Field>`, `insert_value(r,v,path) -> Of<Record>` | Nonempty legal in-range constant path through structs and arrays, matching nested element, exact schema and representable indices. Static selectors compose. Dynamic selectors need one path admission. |
| ExtractElement, InsertElement | `extract_element(v,i) -> Of<E>`, `insert_element(v,e,i) -> Of<Vector>` | Integer scalar index, vector, exact element. Runtime out-of-range behavior follows LLVM. No bounds check on the running program. |
| ShuffleVector | `shuffle_vector(a,b,mask) -> Of<ResultVector>` | Same input shapes, legal constant mask, index domain, output length and scalable mask constraints. Preserve known element independently of dynamic length. A splat helper inherits every constituent effect. |

## Memory

| LLVM instruction | Direct with evidence | Otherwise require admission |
|---|---|---|
| Alloca | `alloca(layout) -> A<T,S>`, `array_alloca(layout,n)` | An arbitrary `alloca::<T>()` is `R` if it can register a schema or discover illegal size, alignment, address space or placement. Admit dynamic count type, specialized inalloca and swifterror constraints. |
| GetElementPtr | `field_gep(p,key)`, `array_gep(p,i)`, `gep(p,path) -> A<Leaf,S>` with correct lanes | Admit source interpretation, sizedness, legal path, constant i32 struct selectors, array/sequence index kinds, vector agreement, operand count and applicable flags. A runtime array index is legal without checking execution-time bounds. No implicit inbounds. |
| Load | `load(p) -> Of<T>` | A raw opaque pointer does not select T. Require explicit admitted interpretation, legal access type, alignment and placement. Validate atomic width, ordering and scope when applicable. |
| Store | `store(v,p) -> ()` | Same address evidence, exact value type and compatible store ordering. No inference of pointee from unrelated pointer provenance. |
| Fence | `fence(order) -> ()` | Only an admitted fence order and synchronization scope. Reject a raw incompatible ordering at admission. |
| AtomicRMW | `atomic_rmw(op,p,v,order) -> Of<T>` | Operation-specific category, target-legal size, matching access, ordering at least monotonic, alignment, scope and applicable flags. |
| AtomicCmpXchg | `cmpxchg(p,old,new,orders) -> Of<CmpXchg<T>>` | Exact matching eligible type, legal success/failure pair, width, scope and alignment. Preserve the aggregate. Explicit projections produce old value or i1. No hidden extraction. |

An address carries an interpretation and structural access evidence.
It cannot prove allocation lifetime, provenance, actual alignment, race
freedom or soundness of a caller's semantic promises. Keep those D10
responsibilities explicit. Volatile and atomic effects cannot disappear
as an ordinary arithmetic fold. [Detailed eligibility](../emission/reference.md#atomics).
A typed access helper is direct only when each operation it performs
is direct and no later refusal could strand an unannounced prefix.

## Block contracts

| LLVM instruction | Strongest signature | Where a refusal survives |
|---|---|---|
| Ret | `ret(self,v) -> End`, `ret_void(self) -> End` | Exact function return and eligible point, with any musttail, pad or special return constraints discharged. An independently supplied value or dynamic signature needs admission. No implicit function/module completion. |
| Unreachable | `unreachable(self) -> End` | Direct at an eligible terminator point. Never invented on drop. |
| Br | `br(self,target)`, `cond_br(self,i1,a,b)`, typed `br_call` → `End` for fresh known eligible edges | General edges return `R<End>`. Destination membership, open incoming set, public argument tuple, source availability, repeated destination agreement, delta capacity and automatic demand must hold together. A typed tuple alone proves only part. |
| Switch | `switch(self,key,default,cases) -> R<End>` for a runtime list | Check exact integer width, constant case uniqueness, destination contracts, count and repeated-edge consistency. A statically closed, distinct and eligible set can be direct. Incremental case addition can refuse one addition while preserving earlier ones. |
| IndirectBr | `indirect_br(self,address,targets) -> R<End>` for discovered labels | Eligible pointer and address-taken destinations as applicable, function, counts and all edge obligations. A fully certified finite group removes those checks. Execution must choose a listed destination. |
| PHI | `params() -> Tuple` directly for a typed declared block. General explicit creation or `add_incoming` → `R` | Admit placement, legal exact type, membership, multiplicity, equal repeated-source identity, source-edge availability, representability and open input set. A statically tied fresh edge can install its contribution directly. |

An unnamed empty block on an eligible ordinary function can be direct.
A dynamic signature, pending registration, special entry restrictions or
a local name retains `R` on block creation. Bind the typed declaration,
parameter PHIs and any attached SSA membership together. Preserve those
PHIs through construction. Simplify automatic definitions independently
and only substitute uses on established evidence. Branch arguments never
include private PHIs. [Mixed evidence](../mixed/decision.md).

LLVM 22.1.4 uses 134,217,727 operands at most per User. Count PHI
occurrences even when destinations coincide. A switch counts condition,
default and each case destination. Its case constants have separate
storage. Indirectbr reserves one operand for the address. See
[HungOffOperands](../../../../../crates/llvmkit-ir/src/instr_types.rs)
and [provenance](UPSTREAM.md).

## SSA construction

| SSA operation | Strongest signature | Reason |
|---|---|---|
| Attach or claim | `R<Attached>` on independent request, direct on fresh exclusive authority | Duplicate authors, wrong function or lost authority. No second claim before the first block. The graph owns the claim, even after forget. |
| Declare variable | Direct typed key for an admitted unnamed declaration and explicit initialization rule | Unadmitted type, name, policy or fixed counter remains fallible. Private generated names must not introduce a late suffix failure. Use unnamed private PHIs by contract or resolve naming at first commitment. |
| Define, read established local, retain | Direct `assign(var,x)`, `read(var) -> Of<T>`, typed saved definition | Bind the variable, local source and owner first. Retention is distinct from exporting a provisional LLVM ID. |
| New automatic read, merge, incoming edge | `R<Of<T>>` or `R<End>` as appropriate | New demand can require a PHI elsewhere. Check capacity when the dependency is created. Reject an already impossible strict definition. A still-open predecessor list may be legitimately incomplete. [Transitive counterexample](README.md#why-local-phi-checks-are-insufficient). |
| Seal predecessors | `R` for discovery, direct for a closed proven case | Only now might a missing strict input, unseeded cycle, incompatible predecessor set or incomplete source become knowable. Reject before closing an impossible set. Preserve prior independent successes. Prohibit deferring an already provable capacity or naming failure to sealing. |
| Simplify automatically | Internal direct rewrite only after closed proof | If not proven, retain the legal PHI. Update every registered use, retained representative, availability evidence and affected dependents coherently. A declined optimization cannot erase an outstanding verification obligation. |
| Switch function, visit or resume | Direct reborrow of admitted active state. `R` at independent reentry | Preserve unrelated function-local evidence. Owner, function, live point, current attachment and coherence are prerequisites. Visitation must not consume a fresh persistent ordinal. |
| Complete function | No separate finish for a statically closed grammar. `R` if completion is requested for discovered work | Open blocks, pending incoming work or unresolved strict reads. Do not equate termination, sealing, SSA completion and independent verification. |

## Calls and special control

| LLVM instruction | Strongest signature | Where a refusal survives |
|---|---|---|
| Call | `call(callee,args) -> Of<R>` or unit on a fully admitted ordinary call | `R` for discovered callee, signature, intrinsic restrictions, fixed or variadic inputs, operand counts, ABI, attributes, calling convention, tail legality, bundles and assembly constraints. A typed function pointer alone is insufficient. |
| Invoke | `invoke(self,callee,args,normal,unwind) -> R<End>` for discovered destinations | Call rules and both edges, legal normal/unwind split and pad environment. Supply result only where the normal edge makes it available. Direct only on a specialized fully closed capability. |
| CallBr | `call_br(self,asm,args,next,labels) -> R<End>` in the general case | Eligible asm-goto contract, label constraints, successor legality, distinctness where required and count. Restrict results by actual outgoing-edge rules. |
| VAArg | `va_arg(list,layout) -> Of<T>` after eligibility | Type, list address, context and ABI admission. Runtime list validity is a caller obligation. |
| LandingPad | `landing_pad(clauses) -> R<Of<Exception>>` | First eligible non-PHI position, compatible personality, exception type, cleanup or legal clauses and count. Direct only when all are established. |
| Resume | `resume(self,exception) -> End` on an eligible exceptional receiver | Dynamic personality, handler relationship, exception type or placement needs checking. |
| CatchSwitch | `catch_switch(self,parent,handlers,unwind) -> R<End>` | Parent, placement, nonempty handlers, count including unwind form, destinations and ancestry. Bind handler token to its role. |
| CatchPad, CleanupPad | `catch_pad`, `cleanup_pad -> PadToken` with fully bound role | `R` for unknown parent, ancestry, placement or arguments. No universal token-as-value escape hatch. |
| CatchRet, CleanupRet | `catch_ret`, `cleanup_ret -> End` only with legal pad exit and edge capability | Otherwise `R` for association, unwind-to-caller form, target and incoming obligations. |

Count callee and fixed control operands (one for call, three for invoke,
two plus indirect destinations for callbr), arguments and all bundle
inputs. Check descriptor storage separately, even for empty bundles.
Function-contained types have a separate unsigned count including the
return. [Production accounting](../../../../../crates/llvmkit-ir/src/instr_types.rs)
and [diagnostics](../../../../../crates/llvmkit-ir/src/error.rs).
A musttail call constrains the following return. Bind the required
continuation when choosing musttail. A normal call must not inherit that
restriction.

## Excluded surface

| LLVM instruction | Recommendation | Reason |
|---|---|---|
| UserOp1, UserOp2 | No emitter | Internal placeholders. |

Current erased helpers migrate to typed operation families and classified
observations. Intrinsic-specific design remains deferred. No independent
public `Value` or universally resolvable key is introduced. Existing
dynamic or named suffixes in the method index describe today's source.
They do not require a separate proposed variant for every combination.

## Evidence boundary

The [opcode check](coverage.py) covers the release vocabulary. The [earlier
family experiments](../emission/README.md), [actual consumer and fault
runs](README.md), [counter experiments](limits.md) and [host code
inspection](commit.md) support different premises. In particular there
is no full production proof for target-dependent operations, EH, all
folders, all properties, all dynamic shapes or every allocation path.
The strongest signatures are conditional on their stated capabilities.
An unknown dependency preserves a checked path. It must not be hidden
behind an assertion, an implicit rewrite or a later `finish` call.
