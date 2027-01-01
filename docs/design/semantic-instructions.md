# Semantic instructions and persistent operands

**Original design record.** The [D1–D18 specification](ownership-implementation/m6c/architecture.md)
consolidates the approved direction and supersedes conflicting examples,
including universal operand erasure, publication and completion. The
milestone labels below describe scope. They grant no implementation approval.

This is the approved design for M6 and M7. The API spellings in the examples
are design targets. Use the [implementation checklist](ownership-implementation.md)
for verification status and the [Revision 3.3 handoff](ownership-feasibility/handoff.md)
for the M0–M4 contract. M5 supplies exclusive writes, live identity admission,
function membership checks, and checked publication. The [M6 checkpoints](m6-in-progress.md)
record implementation progress. M7 requires explicit authorization. Keep
intrinsics and the arena backend experiment outside this migration.

Use [llvmkit at `fa413c65`](https://github.com/r3bb1t/llvmkit/tree/fa413c65000d61cd7a7601dcecb448fc6a7f94d2)
for the reviewed M4 comparison, LLVM 22.1.4 for IR behavior, Rust 1.96.0 for
signature and compiler tests, and the final M5 source and measurements in
the checklist for the ownership substrate. Follow [AGENTS.md](../../AGENTS.md),
[doctrines D1–D11](../../README.md), and the [pass guide](../pass-authoring.md).
Changes to the unreleased API can be breaking.

## Decisions and clarifications

- Retain the exhaustive instruction hierarchy, concrete opcode handles,
  sealed semantic capabilities, a single storage and identity model, and
  the existing registration, publication and folding semantics.
- Require classification before public operand access, including on
  unverified IR. Remove `User`, unrestricted occurrence access and all
  indirect routes to those interfaces. Provide precise projections from
  classified handles and owned typed IDs.
- Preserve scope, shape and schema facts through `ViewIn` and derived
  operations. Model dynamic equality using sealed, borrow-scoped evidence
  for the actual related values. Keep physical type, nominal interpretation
  and availability independent.
- Use ordinary admitted emission with unnamed defaults. Select a static
  field infallibly independent of emission. Name errors and genuine
  remaining publication or folder effects have narrow contracts. Defer
  `emit_sequence!` and whole-sequence reservation. Coalesced analysis
  invalidation never replaces per-target freshness or per-publication
  interruption recovery.

The M4 design reference shows the problems in `instruction.rs`,
`instructions.rs` and `value.rs`: regular opcode handles share erased
operands and flag bags, and `User` and generic value paths bypass semantic
roles. `value_id.rs::ViewIn` already projects borrowed views from owned IDs.
`int_width.rs`, `float_kind.rs`, `element.rs`, `vec_len.rs` and
`type_components.rs` expose narrower vector marker coverage than scalar
coverage. `struct_schema.rs::IrField`, `IntoIrField`, `IntoLayoutValue` and
`IrBuilder::field_gep` have useful declaration and field bounds but the
latter traverses general GEP validation. `PointerValue::with_pointee`
records an unchecked assertion. `ir_builder/position.rs` introduces scoped
availability and `Positioning::Output`. Read implementations and semantic
callers on the current checkout when starting each migration.

## Classification and mathematical relationships

The [classified instruction operand decision](classified-instruction-operands.md)
records the removal of `User`, the boundary against indirect operand access,
and the downstream APIs implemented at `7c7a0da0`.

An `InstructionView` and an owned `Instruction` may expose identity, opcode
and placement. They have no operand getters. Classify through the existing
closed hierarchy into an instruction or terminator kind. A concrete handle
names its opcode and includes only its legal role projections. A `RetInst`
has a returned value if its form permits one. A `LoadInst` has a scalar
pointer address. An `AddInst<S>` has two integer operands and a result of
`S`. Calls expose arguments and operand bundles, PHIs expose predecessor
edges with values, and switches expose their condition, default and cases.
Successors are a separate relationship from data uses. Explicit erasure of
an obtained operand is available for identity worklists, logging and other
genuinely heterogeneous operations. Erasing a classified handle never
restores unrestricted operand access.

Use the sealed sum-of-categories pattern of `SelectArm`, `IsValue`, `ViewIn`
and the typed operand lift traits. Supply a small role-aware occurrence
vocabulary on classified categories. Identity, multiplicity, operand role,
and predecessor edge travel together. Repeated `%x` in `add %x, %x` yields
two occurrences. Role values may identify a particular call argument or
switch case. A checked editor accepts an appropriately admitted role or
occurrence with its relevant assumptions. An erased identity carries no
ability to edit storage. A private structural visitor stays authoritative
for use registration, serialization, clone, replacement, parser fixups and
verification. Match the same occurrence order and keep the block-target
channel separate. Fixed roles project without heap allocation.

### Shape and ID projection

Use existing scalar markers for integer widths, FP formats and pointer
spaces. `Width<N>` covers LLVM's legal arbitrary widths. `i32` and
`Width<32>` describe the same LLVM type with different marker spellings.
Keep any re-marking explicit. `WiderThan`'s existing native-width matrix
cannot prove arbitrary const inequalities. Use a compile-time guard for
supported static pairs or the checked dynamic boundary. `IntDyn` and
`FloatDyn` guarantee the category. A `Width<37>` comparison refines its
actual LLVM type once. Equal bit widths do not equate FP formats.

Extend `VecElem` and element projections to retain integer, FP and pointer
categories even when their exact runtime type is dynamic. Support fixed
and scalable length markers and both forms of `LenDyn`. Expose the exact
runtime lane count with its fixed/scalable distinction. `Len<N>` is fixed,
`ScalableLen<MIN>` carries the nonzero scalable minimum, and only fixed
counts qualify for operations using an exact host array length. Retain
partial element, length and space knowledge in either direction. Unsupported
static element conveniences can use an honest dynamic category with exact
LLVM type, including supported target-extension cases. `ElemDyn` alone
proves neither integer nor FP legality.

Give every shape its authoritative persistent ID family. A single ID
projects through `ViewIn` at the capability of its owner. A useful schematic
form uses a blanket projection bound that supplies the equality to Rust.
The schema projection below uses the same pattern.

```rust,ignore
pub trait Shape: sealed::Shape + Sized + 'static {
    type Id<B: ModuleBrand>: for<'r> ViewIn<'r, B>;
}

// The blanket implementation chooses V from ViewIn, never from a second
// per-shape table. The associated-type bounds are usable in generic code.
pub trait MathAt<'r, B: ModuleBrand, C: Capability>: Shape<
    Id<B>: ViewIn<'r, B, View<C> = Self::Value>,
> {
    type Value: MathValue<'r, B, Shape = Self, Id = Self::Id<B>, Capability = C>;
}

pub trait MathValue<'r, B: ModuleBrand>: IsValue<'r, B> + sealed::MathValue {
    type Shape: Shape<Id<B> = Self::Id>;
    type Id: ViewIn<'r, B, View<Self::Capability> = Self>;
    fn id(self) -> Self::Id;
}

type ShapeValue<'r, S, B, C> = <<S as Shape>::Id<B> as ViewIn<'r, B>>::View<C>;
```

Check this relationship on the actual interfaces when migrating. For fixed
`'r, B, C`, generic consumers must be able to project, recover the same
shape and ID, and resolve again at `C` using one named bound. Across a
change of observation capability the value projection changes with that
capability while shape and ID remain equal. Sealing gives Rust no unstated
associated-type equality. Avoid a parallel `Value` mapping and bounds that
ask the solver to infer a unique marker backwards from a projected value.
Use concrete disjoint implementations for scalar kinds, `Width<N>`, pointer
markers and one vector family. Sealing alone cannot make overlapping blanket
impls for `IntWidth` and `FloatKind` coherent.

The [projection check](semantic-instructions/projection.rs) compiles on Rust
1.96.0 with the existing `IntValueId`, `IntValue`, `ViewIn` and `IsValue`.
It resolves one exact ID with a generic source and destination capability
and recovers the same shape and ID at the destination. It exercises only
signature normalization. It does not establish M6 publication, dynamic
shape equality, or the external derive and store integration.

A typed `AddId<i64, B>` minted at publication or from a locally admitted
add resolves to `AddInst<'_, i64, B, C>`. Use the same slot and owner tag.
Check owner and liveness as required. Do not repeat opcode or exact static
shape checks on this path. Typed ID facts depend on immutable identity;
changing an opcode or type creates a different identity and stale admission
reports retirement. `AddId::result_id()` projects the existing value ID.
Do not confuse an independently supplied erased instruction ID with a typed
receipt. Ordinary heterogeneous traversal has a checked shape refinement
for a requested static marker and has no provenance for which Rust spelling
first constructed an LLVM type.

### Operations and flags

A classified binary arithmetic handle projects a private `SameOperands<V>`
plus a result from the corresponding shape. An integer binary capability
has the associated operand type equal to its result type. A comparison
shares its input type and projects a separate mask type. `icmp` accepts
integer or pointer comparison shapes and `fcmp` accepts FP shapes. Scalar
compares yield `i1`. Vector compares yield `<count x i1>` with the same exact
lane count including scalability. `ptrtoint`, `bitcast` and other casts
have separate source and result projections with opcode-specific relations.
Shuffle and select likewise preserve their own constraints. Memory accesses
use named, asymmetric roles. A void terminator has no arithmetic result.

Use one private declarative schema for regular opcode families where it
eliminates duplicate classification, properties and folding dispatch.
Keep `InstructionKindData` as storage. Use handwritten projections for
irregular calls, EH, PHI, GEP, and other arity or role rules. A dynamic
construction request may use a closed sum such as `IntegerOperation::Add`.
Avoid a public generic opcode framework, duplicated authoritative state,
trait objects and unchecked downstream extension. Use the opcode-specific
flags from LLVM `Operator.h`, `InstrTypes.h` and `Instructions.h`:

| Property | Eligible examples |
| --- | --- |
| Integer overflow flags | add, sub, mul, shl, and trunc's own wrap flag class |
| Exact | udiv, sdiv, lshr, ashr |
| Disjoint, non-negative, same-sign | or, zext/uitofp, and icmp respectively |
| Fast math | FP arithmetic, fneg, fptrunc, fpext and fcmp. Result-dependent PHI, select and calls require actual supported floating shapes. |
| GEP flags | GEP's own vocabulary and semantic promises |

A result-dependent refinement can be checked once before projecting its
properties. An empty flag set is meaningful only on an eligible handle.
Pass algorithms with no need for specific flags accept a sealed capability.
One relationship joins the operand and result capabilities for integer
arithmetic. Comparison handles use the separate result projection.

```rust,ignore
pub trait BinaryOperands: sealed::Instruction + Copy {
    type Operand: Copy;
    fn operands(self) -> SameOperands<Self::Operand>;
}
pub trait ProducesValue: sealed::Instruction + Copy {
    type ResultValue: Copy;
    fn result(self) -> Self::ResultValue;
}
pub trait IntegerBinary:
    BinaryOperands + ProducesValue<ResultValue = Self::Operand> + sealed::IntegerBinary
{}
```

Consumer function signatures carry their own requirements.

```rust,ignore
fn add_left<'r, B: ModuleBrand, C: Capability>(
    add: AddInst<'r, i32, B, C>,
) -> IntValue<'r, i32, B, C> {
    add.lhs()
}

fn integer_pair<I: IntegerBinary>(op: I) -> SameOperands<I::Operand> {
    op.operands()
}

fn mask<'r, B: ModuleBrand, C: Capability>(
    cmp: FcmpInst<'r, Vector<Half, ScalableLen<4>>, B, C>,
) -> VectorValue<'r, bool, ScalableLen<4>, B, C> {
    cmp.result()
}
```

Classifying a parsed opcode can dispatch once over a sum of whole scalar
and vector handles. The scalar add arm gives `IntValue<IntDyn>` and an
exact runtime width. Its pair proves both inputs share that exact type;
`try_shape::<i32>()` compares the common type once. The vector arm gives
`VectorValue<IntDyn, LenDyn>` and the same exact vector relation. An
Axum-like `inspect_function` handler continues iterating the existing
`FunctionView` → block → instruction adapters. Match `Classified::Inst`
and `InstructionKind::Add` once in the traversal. Pass the concrete arm to
its helper; don't force helpers to reclassify. Other arms can use a sealed
role-aware traversal or be ignored by the algorithm.

Independent dynamic inputs require exact runtime type equality after owner
admission. Reversal of one admitted pair keeps its type relationship with
no check. It conveys no commutativity claim. A same-type arithmetic result
is a member of the pair's relation, so scoped operations can project a
new compatible pair with that result. Keep relationships on the pair,
emission or admitted group, as needed by actual algorithms. Extracting
unrelated dynamic handles or IDs loses the relationship. Public fields,
unrestricted `map`, `Default`, deserialization and minting hooks must not
forge it. A common dynamic Rust marker never establishes the relationship.
Avoid introducing a pervasive generative shape dimension. It adds identity,
callback nesting and compilation costs while separately generated equal
types still need a join. Use existing scoped evidence and private records.

## Verification, availability and editing

| Fact | Source and owner | Expiry or admission |
| --- | --- | --- |
| Opcode and role layout | Stored variant and publication invariant | Opcode changes replace identity. Raw tags alone prove no role shape. |
| Static shape or exact runtime type | Typed construction, parser validation or runtime refinement | Remains on typed IDs while the identity is live. Re-admit independently supplied IDs. |
| Local operand relation | Intact classified record or admitted operands | Shares the read or writer loan. An owned group needs fresh validation of state-dependent premises. |
| Owner, function membership and liveness | Identity/placement admission | Brand alone cannot distinguish functions or two dynamic owners. Reject stale or incomplete candidates. |
| Verified-body membership | Verified linked traversal with live read or admitted driver loan | Arbitrary ID resolution, detached records and reverse traversal cannot mint it. Reacquire after a relevant write. |
| Operand availability | Current point or edge under a protected writer | Point lifetime or owning scope stabilizes dependencies. Ordinary IDs, historical snapshots and general instructions do not carry it. |
| Edit assumptions and analysis facts | Owned match plus current premise validation and analysis key | Operand, flag, metadata and placement changes can invalidate after first write. Check relevant ABA changes, analysis revisions and liveness independently. |

Preserve incomplete parser and ordinary builder states. Structural decoding
and verifier internals can inspect representation through the private walker.
An unverified public observation may classify if local shape facts already
hold. If coverage is incomplete, a checked classification or import reports
real missing information before it gives an admitted handle. PHI completion,
final reference resolution, dominance and verifier promises stay independent.
Verified observation of a covered linked body classifies without the same
local checks. Accessors on a classified contract have identical guarantees
whether they came from construction or verification. Forward placeholders
may establish a local shape, never liveness or availability by themselves.
Preserve the M5 checks for foreign locals and unresolved values through nested
constants and relevant metadata.

Derive ordinary data-use availability immediately before the **same current
verified instruction** from its classified use role, under a compatible
protected insertion loan. For PHI uses select the incoming predecessor edge;
for invoke, callbr or EH uses account for the actual result-defined edges and
placement rules. Do not generalize to a different anchor. Arbitrary IDs use
the explicit checked admission boundary. Preserve shape on both routes and
keep `Available<'point, K>`/`Positioning::Output<K>` tied to their loan.

A rewrite starts by matching through a shared read and returning an owned
plan or target with identity, expectation fields and relevant dependency
stamps. End the shared borrow before acquiring exclusive edit authority.
Admit the current anchor, validate recorded assumptions, and derive from
**current** semantic operands under the edit context. A snapshot of an
operand or a stored use index is historical evidence only. A compatible
helper can consume the protected pair directly. Code of the following form
should require neither extraction to bare IDs nor a second availability
lookup.

```rust,ignore
let target = phases.read(|function: FunctionView<'_, DynBrand>| {
    find_scalar_add(function)?.operands_target()
})??;
let sum_id = phases.edit(|editor| {
    editor.with_integer_operands(&target, |at, pair| {
        Ok(at.int_add_pair(pair.swapped())?.rhs().id())
    })
})?;
```

The integer binary implementation checks the owned match and current
verification, then lends the live operands at the matched instruction's
anchor. `phases.read` ends before the editor is acquired. The callback can
return the typed result ID. Its availability ends with the protected loan.
See the [verified integer operand example](../../crates/llvmkit-asmparser/tests/verified_integer_operands.rs).
Terminator- and EH-defined operands require their own availability rules.
Coalescing an analysis revision on first write is an acquisition
optimization. Subsequent applicable operand, flag, predicate, metadata and
placement mutations must invalidate relevant targets, including targets
created after that first write. Restore-after-change does not revive an
uninterrupted-evidence contract. Avoid invalidating unrelated edits when
specific premises suffice. Immutable predicates are covered by identity
until replacement. Dependent batch edits must observe or explicitly derive
premises from earlier successful writes. Keep valid partial success, retain
per-publication interruption protection and refuse continuation through an
interrupted writer. A checked editor covers structure, liveness, availability
and publication. Rewrite correctness, poison, speculation, UB and promises
on flags or attributes are preconditions of the transformation rule or its
analysis-backed evidence. Arithmetic or memory-effect capabilities alone
cannot prove equivalence or safeness to move.

## Opaque pointer access schemas

Keep three address states. An ordinary scalar `PointerValue<A>` has an
unknown access schema. A schema-bearing scalar address can carry a
statically known schema `S` or an admitted exact dynamic schema. Retain
address space independently. An access schema describes a chosen access
or an address derived from an admitted source. It gives no universal
pointee type, memory safety, object lifetime, dereferenceability, alignment
or aliasing guarantee. LLVM opaque pointers permit separately selected,
differently typed accesses. Use explicit erasure or reinterpretation with
an explicitly supplied access type. The current `with_pointee` asserts
an interpretation. It cannot alone produce evidence of allocative origin,
validity, nominal meaning, availability or safe access.

`AccessSchema` is a sealed mapping over representable access values and
IDs. `KnownAddress` carries the admitted schema, owner association and
scalar pointer space. A schema-bearing persistent address ID carries the
same declared schema through owner and liveness admission. A resolved view
carries it at the acquired capability. `StoreOperand` is a sealed relation
between an input and the required schema; protected operands additionally
carry current availability. An ordinary view or persistent ID does not
acquire that protection from the marker alone. Represent projected values
from the same authoritative `ViewIn` ID family. One formulation is:

```rust,ignore
pub trait AccessSchema: sealed::AccessSchema + Sized + 'static {
    type Id<B: ModuleBrand>: for<'r> ViewIn<'r, B>;
}

pub trait SchemaAt<'r, B: ModuleBrand, C: Capability>: AccessSchema<
    Id<B>: ViewIn<'r, B, View<C> = Self::Value>,
> {
    type Value: IsValue<'r, B, Capability = C>;
}

type AccessValue<'r, S, B, C> = <<S as AccessSchema>::Id<B> as ViewIn<'r, B>>::View<C>;

pub trait KnownAddress: sealed::KnownAddress {
    type Schema: AccessSchema;
    type Space: AddrSpace;
}

pub trait StoreOperand<S: AccessSchema>: sealed::StoreOperand<S> {}
```

Implement the projection bound from the ID projection, with schema value
and capability constraints at the appropriate boundary. Do not separately
maintain `Value` and `Id` tables. A typed ID resolved under `C` must be
accepted by a compatible typed store at `C`, subject to availability and
write authority. Projection bounds belong in the family or one named
helper bound, rather than at every use site. A dynamic schema sharing a
Rust marker with another dynamic schema requires comparing exact runtime
types, and nominal keys when promised, unless the operands already share
a trusted relationship. Unknown-schema addresses require explicit access
types on load or store. The address and value admission enforce the actual
scalar pointer, eligibility, owner and shape requirements independently.
Do not use implicit generic lifting to discard a schema.

### Physical identity, nominal identity and interpretation

An interned LLVM `TypeSlot` identifies physical IR type within one owner.
Two domain kinds such as `Distance` and `Duration` may both lower to
`double`. Keep their declared interpretations distinct. The proposed
default for custom field kinds is nominal by Rust declaration. Register a
crate-owned schema descriptor and identity, with physical type and declared
field schemas. A nominal dynamic wrapper retains its exact nominal identity
and compares it on admission. The closed `AccessValueId` physical sum
may include an ordinary floating ID. That ID alone carries no nominal tag.
A fully dynamic nominal ID therefore retains a separate schema key and
projects the physical sum under the recorded declaration. An explicitly
physical-only dynamic ID widens the nominal distinction away. Do not
recover a discarded nominal distinction by comparing LLVM type handles.

A nominal tag on a value or address ID records an independently admitted
declared interpretation. It is not a global property of the underlying
LLVM instruction slot. LLVM can also observe the slot through ordinary
values. A compatible clone may copy the interpretation along with the new
ID if the clone's admitted inputs preserve its contract. General clone,
RAUW or raw access cannot synthesize a nominal declaration or silently
transfer one to an independent replacement. A schema-aware editor can
preserve it through compatible operations. Incompatible changes retire the
identity or invalidate the operation's evidence. Explicit reinterpretation
can check physical representation and record the user's chosen label.
The user's domain meaning is outside LLVM verification.

| Transition | Knowledge preserved or admitted |
| --- | --- |
| Typed allocation → address ID | Owner, allocated layout, declared schema and address space through the typed address ID. Bounds and placement remain separate. |
| Typed ID → fresh view | Preserve immutable shape, declared interpretation and space. Admit owner/liveness and acquire any required body scope or placement. |
| Static schema → exact dynamic schema | Preserve actual LLVM type and nominal key. Explicit physical erasure removes only the nominal key. |
| Schema-bearing address → ordinary pointer | Explicitly discard the entire access schema. Retain the scalar pointer identity and exact address space. Erasing static space knowledge is a separate operation. |
| Parsing allocation, load or GEP | Recover allocated type, instruction access type, or indexed type and address shape respectively. A module containing `double` has no recoverable `Distance` label. A parsed load's access type provides no universal schema for its pointer operand. |
| Typed field projection | The generated selector proves the owner schema, field index and declared field schema. The emitted address preserves that projected interpretation and space. |
| GEP with raw source type | Checked indexing establishes a physical source/result relation, not evidence that the underlying allocation used the source type or an original nominal declaration. |
| Pointer-valued load | E.g. `TypedPointerValueId<Ptr<3>, Space<5>, B>` refers to a scalar address in space 5 and loads a pointer in space 3. The loaded pointer has an unknown access schema. |

`VerifiedRead::load_address` and `store_address` accept a classified
instruction and admit its membership in the verified body. The returned
address ID retains the physical schema used by that particular instruction.
The address space comes from the pointer operand. For pointer-valued loads,
the result's address space comes from the access type.

### Open declarations and sealed admission

Keep `IrField` and `IrStruct` declarations extensible. Existing
`IrField::wrap/unwrap`, `IntoIrField` and `IntoLayoutValue` implementations
are downstream conversion hooks, so their outputs cannot confer trusted
value facts. Schema metadata, conversions to host values, and physical
layout descriptions can be open. Checked registration validates any
caller-supplied declaration against existing state and returns a
crate-owned witness. `StoreOperand`, trusted literal/value wrappers,
canonical IDs and opcode handles are constructed only by llvmkit.
An external derive expands to public declarative code and checked calls.
It must work without implementing a private seal. A hidden public
constructor must take an unforgeable witness or perform the full admission;
visibility attributes alone enforce no boundary.

An external crate selects the physical layout and supplies its host
conversion. The crate-owned literal path uses the existing resolved
value family and protected writer.

```rust,ignore
use llvmkit::{Capability, FieldLiteral, FloatValue, IrField, IrStruct, LayoutValue, ModuleBrand};

struct Distance(f64);

impl IrField for Distance {
    type Layout = f64;
    type Value<'ctx, B: ModuleBrand, C: Capability> = FloatValue<'ctx, f64, B, C>;

    fn wrap<'ctx, B: ModuleBrand, C: Capability>(
        raw: LayoutValue<'ctx, f64, B, C>,
    ) -> Self::Value<'ctx, B, C> {
        raw
    }

    fn unwrap<'ctx, B: ModuleBrand, C: Capability>(
        value: Self::Value<'ctx, B, C>,
    ) -> LayoutValue<'ctx, f64, B, C> {
        value
    }
}

impl From<Distance> for FieldLiteral<Distance> {
    fn from(value: Distance) -> Self {
        FieldLiteral::from_layout(value.0)
    }
}

#[derive(IrStruct)]
struct Measurement { distance: Distance }

let value_id = builder.with_position(|emit| {
    let schema = emit.admit_alloca::<Measurement>()?;
    let record = emit.alloca(schema)?;
    let field = emit.field_gep(record, MeasurementFields::DISTANCE)?;
    let literal: FieldLiteral<Distance> = Distance(1.25).into();
    let value = emit.literal(literal)?;
    emit.store(value, field)?;
    Ok(value.id())
})?;
let value = read.resolve(value_id)?;
let dynamic = value.id().widen_schema();
let physical = read.resolve(dynamic.erase_nominal())?;
```

`FieldLiteral::from_layout` supports bool, signed primitive integer
layouts, and f32/f64. An unsigned field uses its declared signless
layout. Materializing a standalone literal interns an operand-free
constant, spends no body revision and only refuses an interrupted writer.
A direct store of a field literal first admits publication and then
interns the literal inside the protected write. Array, aggregate and
other layouts require their own value construction path.

The literal conversion supplies a crate-validated physical literal of the
associated layout. It cannot return an unrelated value ID. Independent
IDs and open conversions of handles must pass owner, liveness, schema and
point checks before trusted use. A manual declaration cannot establish a
`StructFieldAt` proof over unrelated field metadata without checked
validation. A `FieldLiteral<Duration>` cannot be stored through the
`Distance` field by claiming equal layout. Admit dynamic nominal pairs by
exact schema key, and physical-only pairs by exact LLVM type. The test
suite must exercise external derive output and explicit dynamic and
physical erasure, as well as hostile declarations and conversions.

### Operation eligibility and GEP

Access schemas have an SSA value domain. `isSized` has a different domain.
An operation must additionally admit its LLVM rules for load/store, stack
allocation, GEP source, chosen index path and any atomic restrictions.
Reuse private witnesses and checked registration rather than exposing a
public trait for each validation branch. LLVM 22.1.4 accepts a homogeneous
structure of compatible scalable vectors in load, store and alloca while
excluding it as a GEP source. Apply target-extension type restrictions at
the actual operation. Distinguish invalid IR from a valid shape outside a
specific static convenience. A scalar pointer can access a vector value.
A vector of pointers has no ordinary scalar load/store capability.

GEP produces a scalar pointer only when base and indices are scalar. A
vector base or a vector index produces a vector of pointers. All vector
participants share exact `ElementCount`, including the fixed/scalable bit.
Preserve the base pointer's address space in either result and the exact
projected indexed physical type. Use LLVM's sequential and struct index
rules including constant field selection and common vector count. A valid
runtime sequential index needs no invented object-bounds check. A compatible
schema-based path preserves the declared projected field or element type.
For raw source types retain the established physical index result. Keep the
schema-bearing vector result distinct from `TypedPointerValue`'s scalar
address capability.

Generated field selectors establish a structural index and result type.
They do not prove `inbounds`, `nusw` or `nuw`. Preserve general GEP's explicit
flag intent and checked flag representation. The typed structural field
helper emits a plain GEP by default; stronger flags require explicit intent
or a separately justified helper contract. Record the compatibility change
from the current `IrBuilder::field_gep` default and pin exact emitted bytes
for default versus intentional flagged paths. No general differential
relaxation is appropriate. Use the actual `Verifier::visitGetElementPtrInst`,
`GetElementPtrInst::getIndexedType`, `GetElementPtrTypeIterator` and the
`getelementptr` section of LLVM 22.1.4's LangRef.

Builder, parser and constant-expression construction share one transient
admitted indexing result. Bind it to owner, source, operands, address space,
shape, flags and relevant state under their current loan; use it for the
result projection and actual storage path without replaying validation.
A fold substitution, different operand, owner, or incompatible mutation
requires the missing admission. A structural projection without emission
is a valid independent operation. A field path descriptor is not an already
emitted GEP.

## Ordinary admitted construction and real effects

Use ordinary Rust methods, helpers, loops and conditionals. The unnamed
branch is primary. Admission checks input facts and prepares the exclusive
writer and appropriate revision/invalidation scope. Each emission uses its
real immediate publication path with the standard trusted folder and may
return an already-existing result. Per-write interruption guards remain
independent. Finalize every direct-return signature only after auditing the
code for recoverable preflight, representation limits, publication and
folder substitutions. Wherever a genuine effect survives, use its narrow
error at that call. In the implemented Record path, the selector and its
index are infallible. Immediate emission retains `PublicationError` for
an interrupted owner, an active assembly reader or exhausted body
revisions. Addition can also fold in the constant domain without a new
body revision.

```rust,ignore
#[derive(IrStruct)]
struct Record { count: i32, offset: i64 }

let next_id = builder.with_position(|emit| {
    let schema = emit.admit_alloca::<Record>()?;
    let field = RecordFields::OFFSET;
    let record = emit.alloca(schema)?;
    let offset = emit.field_gep(record, field)?;
    emit.store(0i64, offset)?;
    let old = emit.load(offset)?;
    let next = emit.int_add(old, 4i64)?;
    emit.store(next, offset)?;
    Ok(next.id())
})?;
```

The zero store is initialization for the example. The other store has the
same static compatibility and publication contract. In the runtime-loop
variant, use the same admitted `offset` and replace the increment body with
ordinary Rust iteration. Pass the protected field to an ordinary typed
helper or choose an increment in a conditional.

```rust,ignore
for _ in 0..steps {
    let old = emit.load(offset)?;
    let next = emit.int_add(old, 4i64)?;
    emit.store(next, offset)?;
}
```

No manually enumerated operation list, resource count, macro or deferred
emission is involved. Keep the occurrence of each instruction immediate
and inspect the final emitted IR against the same dynamic workload. If an
operation retains a real effect, its narrow error must work in the loop
and leave earlier successful iterations published.
See the [runnable Record loop](ownership-implementation/record-protected.rs).

| Step | Excluded by types | Established once or by earlier operations | Remaining effects to audit |
| --- | --- | --- | --- |
| Register and admit `Record` | Derived layout and legal selector pair | Owner, schema identity and exact admitted layout. Check duplicate/conflicting declarations, unsized/operation-ineligible layout and legitimate registration limits. | Interning may affect layout and other domains. Wrong module, unsupported type or registration conflict is a real admission error. |
| Allocate | Known schema, scalar allocation address and chosen address space | Stack-allocation eligibility, compatible point and protected count or literal. | Checked placement, revision or representational limits that survive admission. Include alignment/count effects when those inputs are independent. |
| Select `OFFSET` | Selector belongs to `Record`, index exists, field layout is `i64`. | Projection from the admitted owner schema is total. | None for static selection. No `Result` or `Option`. |
| Emit field GEP | Index path and projected schema follow the selector. Static zero/field indices need no dynamic path validation. | Live base in the same scope, exact scalar address space, admitted source eligibility. | Publication and any constant-user interning in an actual fold. No implicit flag proof, bounds check or name. |
| Load | Scalar address and result type follow the admitted field. | Shape, alignment evidence when required and current address availability. | Actual publication effects, alignment when independently requested, eligibility for other load modes. |
| Add | Both static operands have exact `i64`; omit type equality. Eligible flags are opcode-specific. | Prior output and typed literal are available. | Actual folding and publication effects. Ordinary static integer arithmetic already omits the independent dynamic type equality check. |
| Store | `i64` schema compatibility. No runtime type mismatch check. | Both address and value admitted in the current scope. | Store publication, plus any genuine mode-specific effect. Naming is separate from stores. |

Do not infer a need for `Result` from a shared `IrResult`. Split a validated
kernel from checked boundaries instead. Naming is opt-in. Preflight name
validation and symbol-table suffix exhaustion, expose their specific
errors (and any real publication effect), and consume no instruction name
on a fold. A fold that does not insert an instruction still may intern a
constant expression and change reverse uses, type data or a different
analysis domain. Preflight and account for what it actually mutates.
`UseList::push_front` returns `()` with normal allocation. Direct return
has no allocation-free promise; ordinary allocation does not manufacture
a recoverable `IrError`. Preserve allocator behavior and keep performance
measurements rather than adding a broad resource policy.

A trusted infallible folder covers substitutions as well as `Error =
Infallible`: the result must be in the right owner, have the exact expected
type and interpretation when promised, and be available at the same
point. `NoFolder` can isolate a feasibility check, but the normal examples
use the supported ordinary folder. Independent custom substitutions and
fallible extensions preserve their real admission and extension errors.
A realistic dynamic call uses the checked path explicitly:

```rust,ignore
let sum_id = builder.with_position(|emit| {
    let lhs = emit.available_value(lhs_id)?;
    let rhs = emit.available_value(rhs_id)?;
    let pair = emit.admit_integer_pair(lhs, rhs)?;
    let derived = emit.int_add_pair(pair)?;
    let next = emit.int_add_pair(derived.swapped())?;
    Ok(next.rhs().id())
})?;
```

A width mismatch returns `IntegerPairTypeMismatch` before emission.
The first derived pair relates the original left operand and the sum.
Its exact runtime type and availability evidence support the next
operation without another type-equality check. Taking an ID out of the
scope keeps its identity and runtime type, and drops the pair relation
and point proof. Independently supplied stale IDs fail at availability
admission. Scope entry failure is distinct from a later fallible
publication. No placeholders,
ignored writes, deferred emission, synthetic successes or cached errors
that let later calls appear to succeed. Owned IDs leave the scope without
its borrowed authority. An ordinary builder or parser can still construct
unverified IR and later run `verify()`. For a builder consumer that needs
the distinction, a separate `Emission<AddId<S, B>, S::Id<B>>` receipt has
inserted and reused cases. The usual value return keeps its typed ID or
`Positioning::Output` projection; folding need not create an instruction.

Whole-sequence foreknowledge is unnecessary for ordinary shape and schema
work. `emit_sequence!` is deferred. If later designed, compiler-enforced
consumption of linear reservation state means a moved token cannot be
reused and operations beyond the type-level or admitted bound cannot be
expressed through it. Safe Rust does not force successful completion of
all steps: a program can drop the remaining state, return early or unwind.
Any optional reservation contract must bound actual effects structurally,
prove what recoverable counters and substitutions it covers, and preserve
immediate partial publication and interruption behavior. It is independent
of the M5, M6 and M7 requirements here.

## Related M6 public contracts

These changes follow the same admission and projection rules. Their exact
public spellings and remaining errors come from implementation audits, and
the listed LLVM checks define the runtime behavior.

| Area | Required contract |
| --- | --- |
| Attributes | Replace broad public kind/payload pairs with semantic payloads and legal function, return, parameter and call-site attachment types. Validate payloads, parameter identity/index and relevant conflicts at checked attachment. Reuse shared storage and LLVM's attribute tables. The function builder takes `ReturnAttributeFlag` and `ParameterAttributeFlag` for payload-free value attachments and admits parameter indices at publication. Valid construction represents the promise, not its fulfillment. |
| Atomic domains | Separate load, store, fence, RMW families and compare-exchange. Use LLVM's scalar pointer addressing and exact value relationship. Read `Verifier::visitLoadInst`, `visitStoreInst`, `visitFenceInst`, `visitAtomicRMWInst` and `visitAtomicCmpXchgInst`, with `checkAtomicMemAccessSize`. Apply actual byte-sized, power-of-two and fixed-size constraints. RMW exchange accepts eligible scalar integer, FP or pointer values. FP families can admit fixed FP vectors. Other RMWs use integer scalars. Compare-exchange accepts eligible scalar integer or pointer values of the same type. Audit all common validation paths before reporting a verifier defect from the smaller `check_atomicrmw` alone. |
| Atomic orderings and results | Atomic load excludes `release` and `acq_rel`; atomic store excludes `acquire` and `acq_rel`. A fence accepts `acquire`, `release`, `acq_rel` and `seq_cst`. RMW uses `monotonic` or stronger orderings accepted for it. Cmpxchg success excludes not-atomic and unordered; failure also excludes release and acquire-release. Do not impose a blanket relative-strength rule. Include alignment, volatility, synchronization scope and weak compare/exchange where applicable. Compare-exchange yields typed `{ old: S, success: i1 }` shape. A projection requiring SSA `extractvalue` has explicit emission. |
| Size units | `BitSize` and `ByteSize` retain fixed/scalable information. They cannot be interchanged in `DataLayout`, `TypeSize` arithmetic or memory `LocationSize`. Preserve the distinction between store access extent and allocation stride, including rounding/alignment. Where possible derive a byte extent from an admitted access with its actual layout and memory mode. |
| Callable ABI | Preserve the typed direct-call contract from `function_signature.rs` through persistent callable IDs and indirect invocation. Keep separately admitted function signature, pointer space, calling convention and ABI-relevant attributes. A bare pointer cannot disclose its destination's ABI. A caller-selected declaration or validated physical representation cannot establish that the runtime target obeys it. |
| `musttail` | Model construction as a checked caller/callee/return-sequence protocol. Admit LLVM's ABI, convention and signature rules including relevant exceptions. Prefer a terminating constructor or a restricted state that permits only the legal return sequence, with preflight and interruption treatment for the compound write. Ordinary flag mutation must not bypass the required relation. Preserve parsed legitimate cases. See `Verifier::verifyMustTailCall` and the LLVM LangRef `call` rules. |
| Static coverage | Remove incidental `Debug` tuple bounds from `BlockParams` that force more than twelve parameters into dynamic forms. Preserve semantics for all supported signatures. Audit arbitrary widths, fixed/scalable counts, aggregate/field projections and persistent IDs for similar omissions. |
| Analysis and pipelines | Preserve the existing handler adapters and scoped typed providers. Use relevant subject/domain/dependency revision keys and valid analysis premises. Implementation-owned evidence decides preservation. Expire intersecting reads, recover verified state only at coherent recovery boundaries, and carry the first real error. Do not conflate ordinary analysis invalidation with target freshness, interrupted writes or unverified assembly. |

## Migration and acceptance

The approved order is enforced by the [implementation checklist](ownership-implementation.md).
M5 exclusive writer and checked publication coverage are prerequisites.
The quality baseline work and M5 measurements are separate from the M6
implementation. Run each exit comparison on an identified revision or
recorded snapshot. Resume only after authorization.

1. In M6, migrate one concrete regular family through classification,
   projections, sealed relations, opcode IDs and precise properties. Wire
   classified roles and the shared private visitor into consumers including
   verifier, folder, parser, printer and editor. Remove unrestricted public
   `User` and indirect access routes once callers have semantic replacements.
   Extend through irregular families without another hierarchy. Keep a
   dynamic construction route that admits previously unknown facts.
2. Complete shape projections including scalable and exact dynamic
   relations. Connect scope-preserving IDs, classified operand occurrence
   lending and role-local availability. Confirm read-to-edit transitions with
   actual downstream pass consumers and protected borrowing. Use generic
   mathematical consumers to test equality of shape, exact ID, projected
   view and capability at more than one observation capability.
3. Migrate schema declarations, registration, address IDs, operation
   eligibility and immediate narrow emission. Audit the full build/fold/
   publication path for each claimed direct return. Use the actual unnamed
   Record example and runtime-loop variant with normal folding. Exercise
   honest dynamic admission and explicit nominal/physical erasures from
   an external derive crate. Apply and document the field GEP flag change.
4. In M6, complete the related attribute, atomic, dimensional, callable,
   `musttail`, analysis and pipeline contracts before its gate. Some
   independent work can proceed in parallel when authorized. Keep ports
   and assertions faithful to pinned upstream. Track unsupported features
   separately.
5. In M7, migrate persistent SSA. State stores owned value, block and
   position identities, variable shape/schema and relationship records,
   and the dependencies required to validate them. It never retains a
   live observation, query loan or availability token. On resume reacquire
   the then-current writer, function/body and block membership, liveness,
   position, PHI predecessor-edge evidence and relevant analysis facts.
   Admit independent dynamic definitions against the exact runtime type
   and declared schema. Compatible definitions, merges and replacements
   preserve mathematical shapes and address schema. Value merges at nominal
   or physical boundaries require an explicit policy and evidence; a pointer
   slot alone carries no nominal agreement. Stale or incompatible edits
   refuse or invalidate the affected state with real errors. Preserve
   ordered partial success across multiple edges or dependent edits so
   retry never assumes an earlier publication was rolled back. Integrate
   with existing pass adapters and finalize the downstream gate.

Downstream compile-pass and compile-fail coverage must include:

| Positive | Rejection or runtime boundary |
| --- | --- |
| Traverse heterogeneous instructions and inspect classified named roles or sealed occurrences, including repeated uses, PHI edges and successors. | No operand access on `InstructionView`, `Instruction`, an erased `Value` or generic conversion. No unrestricted positional edit obtained from a role or erased identity. |
| `AddInst<S>` helpers take only additions. `IntegerBinary` helpers accept add/sub and other eligible arithmetic. | Passing a sub or unclassified view to an add helper fails. Passing FP operations, comparison or memory handles to the integer arithmetic helper fails. No `rhs` on `RetInst`, no integer wrap flags on fadd, and no unrelated flag getters on grouped instructions. |
| Typed opcode ID → classified view with shape and capability retained. Typed value/schema ID → resolved observation → compatible store. | Independent wrong-owner or retired IDs fail admission. Resolved classified handles do not need another opcode test. Live observations exclude conflicting writes. |
| `SameOperands` and emitted dynamic results preserve exact shape in derived pairs. Scalar and vector compare masks preserve exact count. | Unrelated `IntDyn` or `FloatDyn` shapes, cross-shape replacements and vector count mismatches fail before emission. No construction or proof escape via downstream conversion, public trait impl or deserialization. |
| Static field selection is total and ordinary typed Record methods omit impossible fallibility. | Wrong selector owner, field value or nominal kind fails static constraints. Unknown schema requires an explicit access type. Scope escape cannot convert the returned ID into availability or verified membership. |
| Static → exact dynamic schema → explicit nominal or entire schema erasure. Scalar/vector GEP space and count remain exact. | Physical equality cannot recover nominal identity. Pointer-valued loads do not imply nested schema. Vector addresses cannot be passed to ordinary load/store, and GEP-ineligible scalable structures refuse even if stack allocation is legal. |
| Legal attribute sites, atomic operations, callable contracts and `musttail`; typed bit and byte sizes. | Reject invalid attribute payload/site/parameter, atomic operation/order/type pairs, ABI mismatch, bit size as byte extent and a mismatched return sequence. Keep actual upstream-supported cases. |
| Preflight and recovery with known placement and safe partial success. | Stale operand, flag, metadata, analysis and placement expectations, including ABA after first write. Exercise caught unwind and attempted continuation in the same writer. Check foreign locals and nested unresolved constants in ordinary folding, protected admission and verification. |

Test signatures and contracts from downstream crates with Rust 1.96.0.
Isolated compiler checks establish normalization, coherence, capabilities,
external derive access and proof escape for the tested interfaces. They do
not substitute for actual parser, builder, fold, editor or verifier tests.
Keep error discriminants and check the IR, reverse-use state and publication
state before and after refused operations. Verify LLVM text, use-list order,
fold results and complete upstream fixture logic against LLVM 22.1.4.
Keep intentionally different field GEP flags narrowly accounted for.

Keep the [Revision 3.3 paired performance protocol](ownership-feasibility.md#acceptance).
Compare matched builds and inputs in isolation, record all paired runs and
investigate a runtime 95% upper ratio above 1.05. Include ordinary and
protected emission, dynamic admission, verification, edit/analysis and the
original/warm MemorySSA and flagged lifting workloads. Retain the M5
metadata-only compilation investigation and repeat matched downstream link
and metadata builds with new generic consumers. Audit compile time,
monomorphization, inference diagnostics, handle sizes, allocations and
fixed-role accessors. Inspect optimized code for repeated tag, owner,
shape or availability checks on already-admitted data. Maintain allocation-
free fixed-role projection and relationship extraction. The architecture
requires immediate emission and correct normal folding through ordinary Rust
control flow, with partial success even when a later operation refuses.
