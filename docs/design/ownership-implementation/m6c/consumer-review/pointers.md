# Typed access over opaque pointers

[External record program](examples/records.rs) · [calls](examples/calls.rs)
· [IR](evidence/records.ll) · [release sources](UPSTREAM.md).

## Which object gets the schema?

Keep `Ptr<T, AS>` as an access **descriptor** for a pointer in a signature,
aggregate, variable or constant. Bare `Ptr` is opaque. The LLVM type is
always ptr plus address space. A local operand combines an exact SSA value,
its availability here and an access interpretation. Preserve the latter
on a typed ID. Two views of one definition can have different schemas.
Do not put a unique pointee on the definition, add a pointer bitcast, or
infer element type by finding the last GEP. A consumer choosing a different
access issues an explicit interpretation. This is independent of whether
executing the access would be defined.

LLVM removed redundant pointer casts and the misleading link from a
pointer to stored bytes. Rebuilding that link would make optimizations
like forwarding the last store unsound. Keep Clang's useful separation
of address, access type, alignment and known nonnull. A caller selecting
`Ptr<T>` supplies an interpretation for later uses, including pointer
results of memory operations. It never asserts the truth of memory
contents. For a language that treats a pointer field as untrusted bytes,
choose `Ptr<Ptr>` and admit the next use explicitly.

## Independent persistence rules

| Fact | Source and preservation | When more evidence is needed |
|---|---|---|
| LLVM value identity | Exact owner, incarnation and SSA definition. Same address operands can share an ID despite different interpretations. | A load, GEP, select, call or PHI result has its own identity unless folded to an actual earlier definition. No invisible retargeting. |
| Pointer type and space | Preserved by copy, interpretation and scalar GEP. Opaque ptr still has an AS. | Address-space change requires a legal explicit conversion. A pointer-valued load takes its space from the **loaded type**, independently of the slot's space. |
| Nominal schema | A Rust key preserves the identity of the declared record even when two literal bodies coincide. Pair dynamic keys with owner and declaration incarnation. | No inference from byte equality or LLVM pointer equality. Renames and refinements must preserve the admitted contract or break the corresponding attachment explicitly. |
| Physical shape and layout | A completed static description is reusable. An interned type belongs to its context. Offsets and size depend on target data layout, packing and completed dependencies. | A second owner needs its own interning. A different target or opaque dependency needs layout admission. No dependence on cursor or function number for stable layout. |
| Access interpretation | Per use, carried through compatible parameters, results, selectors and typed IDs. A reinterpretation creates another view of the same identity. | Supply an interpretation for bare pointers. An imported load reveals the access of that load. Its ptr result alone says nothing about the next access. |
| Alignment | Keep independent unconditional lower bounds. For a known aligned base and exact byte displacement use the common power-of-two divisor. For dynamic strides include all possible displacements. | A loaded pointer inherits no alignment of its containing slot. Unknown ordinary accesses explicitly use align 1. Atomic eligibility is separate. |
| Extent | Track any established object-relative range, offset and live scope. A descriptor gives the access size only. | Indexing into or past an object does not establish available bytes. Keep target index width, wrapping, scalable sizes and object lifetime separate. |
| Provenance | Follow LLVM based-on rules, pointer representation, address space and actual operation. Retyping alone changes none of them. | Integer round trips, external state, merges and unknown sources require the applicable LLVM rules. Do not copy pointer facts to integers by default. |
| Availability | Whole-function arguments, stable constants and admitted points or edges. | A sibling block needs source-specific dominance or incoming evidence even with matching type. A slot usable before a call can remain an SSA operand afterward. |
| Dereferenceability and contents | Require distinct evidence for lifetime, accessibility, nonnull, memory version, aliasing and initialization. | A may-write clobbers affected contents. A may-free call can end object lifetime. Preserve unrelated immutable facts. Re-establish conditional facts before any irreversible fold. |

An incompatible write changes bytes. It neither changes an existing SSA
pointer nor invalidates an instruction's immutable access type. If the
operation overwrites a stored pointer, subsequent loading under a pointer
schema supplies only the chosen interpretation. Do not propagate an
old pointer identity, nonnull, provenance or contents across it. Never
substitute byte or integer operations for external-state pointer storage
merely because their in-band sizes agree.

## Combining and changing pointers

* Bind direct callees to owner, function, exact signature including schema,
  calling convention and ABI attributes. An explicit indirect call type
  states the chosen call-site contract. LLVM verification cannot prove the
  actual code at a runtime address satisfies it. No implicit function
  pointer cast. Preserve varargs and call protocols separately.
* For a typed select or declared PHI require compatible AS and the agreed
  access contract on every input. Merge only common execution guarantees.
  Require explicit `opaque()` or interpretation on deliberate disagreement.
  A dynamic discovery can keep each alternative's own type in a role-aware
  record. A late incoming cannot change a declared signature. Automatic
  simplification keeps the read's access contract and availability even
  when a different physical PHI survives. No permanent ID for a private
  provisional PHI. An identity fold can keep the operand and choose a new
  result interpretation without changing the operand's other views.
* A replacement can satisfy LLVM pointer type equality and still violate
  nominal agreement or lose a call contract. Match destination, operation,
  schema, point and permissions. Recognized rewrites also prove semantics.
  A custom answer takes responsibility for semantic correctness only.
* Parsed IR can reconstruct the exact load/store type, GEP source, result
  path, call type and explicit ABI attributes present. Preserve an opaque
  pointer for everything not encoded. Metadata or a guessed address usage
  cannot recreate a trusted Rust nominal key. A printer round trip alone
  cannot recover distinctions absent from the IR.

## Ergonomics and limits

Prefer `entry.field_gep(record, Record::HEADER.then(Header::OFFSET))`.
Ordinary split calls work too. A selector belongs to its record and its
ordinal projects the actual type. The experiment derives associated
constants and a tuple schema, never an arbitrary result type. A hand-written
`Field::<Header, 1>::new()` can select an existing ordinal but cannot
change its meaning. This proves structural projection. Field naming and
source-language intent remain separate. Use the existing visibility rules
in production. The experimental macro is for public fields, two-member
unpacked records and one composition step. Generate longer paths with
the same relation, independent of vector-lane eligibility. A builder proxy
with generated per-field extension traits loses inherent navigation and
risks hiding how many GEPs it emits. A combined GEP and a chain can also
have different semantics with flags. The example uses no inbounds promises.

The static alloca example uses anonymous LLVM layouts, nominal Rust
keys, a fixed ordinary address space and a conservative size bound for
the test target. Its direct signature is demonstrated for those layouts.
It is **not** an exhaustive target layout proof. Named identified structs
still have a symbol and body contract. Represent recursive references
through opaque pointers. A by-value cycle cannot become sized. Production
needs a cycle-aware schema walk, checked target arithmetic and stack-safe
rendering. Do not adopt the harness's recursive string construction,
approximate size formulas or arbitrary tuple restriction. Invalidated
schema or target facts require readmission at the affected boundary only.

The prototype deliberately reopens one ID at the same position to exercise
admission. In application code keep the operand until the visit ends.
The authority model permits reusing a stable layout across multiple
functions. The transcript does not implement a production layout cache,
interprocedural alias analysis, a complete target data layout engine or
SSA repair. See [retained evidence](../positions/decision.md) and
[mixed SSA](../mixed/decision.md) for the applicable earlier controls.
