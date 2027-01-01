# Keep the part the caller already knows

[Vector caller](examples/shapes.rs) · [Descriptor caller](examples/roles.rs)
· [Compiler controls](controls/shapes.json) · [Role controls](controls/roles.json)

## Parts of a shape are independent

```text
input                       known on extraction
<N x i32>                   i32
<vscale x N x i32>          i32
<4 x iW>                    integer at the original width W
<vscale x N x ptr addrspace(3)>    pointer in space 3
```

Here N and W can be discovered at runtime. For a scalable vector N
is the *minimum*. The execution-time lane count is vscale times that
minimum. Never infer fixed versus scalable from the minimum. Conversely
a runtime choice of form need not lose an established minimum. Preserve
the complete ElementCount for comparisons. An arbitrary dynamic lane
index need not change the result's element type. Out-of-range semantics
are a separate LLVM question.

### What exists

* type_components.rs VectorType::of and scalable_of already project
  T::Elem. They both return LenDyn. VectorType::of(i32, n) keeps i32.
  m.vector_type(i32, n) returns ElemDyn and LenDyn. The VectorElement
  and ArrayElement mappings for pointers and FloatDyn currently yield
  ElemDyn. A pointer has a known family even in a dynamic address space.
* VectorType::with_element, half_elements and related transforms in
  derived_types.rs return broad vectors. Changing the element preserves
  the input count and form. Changing the length preserves the element.
  as_dyn drops both axes. Separate explicit projections are useful
  only for axes the caller actually wants to omit.
* IrBuilder::vector_extract can already return E::Value with L: VecLen.
  The typed vector_int_add requires StaticVecLen. A runtime descriptor
  alone does not supply the missing partially typed value. The generic
  int_add_dyn and extract_element routes return ValueId. These are
  different gaps in discovery, construction and result propagation.

### Experiment

The same generic emit function was compiled for fixed runtime, scalable
runtime and known four-lane shapes. A pair binds data to the *same*
descriptor including owner. It rejects a different count and the same
minimum with a different form. A sum is retained as a family-specific
vector ID with form and count information across two builder loans.
The next builder extracts lane zero and adds one without user narrowing.

```rust
let operands = shape.pair(left, right).unwrap(); // fixture: both came from this signature
let sum = operands.add(&b)?;
b.br(next_block.id())?;
let b = IrBuilder::at_end(key, next_block)?;
let first = sum.first(&b)?;
let next = b.int_add(first, 1_i32, "next")?;
```

For independent inputs the successful pair is conditional. The fixture
asserts its own known signature. A future typed parameter projection
should deliver this relationship directly. The adapter still uses the
current erased dynamic lowering, a test assertion, and internal narrowing.
Those operations expose production debt. This experiment demonstrates
the consumer and the IR, **not** a D13-complete implementation. The
production path needs typed payload creation or a typed fold result that
directly issues the same destination. The private shape issuer must
bind form and minimum to the actual descriptor. Two identical Runtime
markers alone cannot establish identity. The Sum example is specialized
to i32 and a single dominating edge. The i37 and pointer paths exercise
descriptor preservation only.

Observed rust-analyzer hovers, with module and lifetime arguments omitted:

| Local | Type |
| --- | --- |
| fixed_input | Shape<IntType<i32>, Fixed, Runtime> |
| scalable_input | Shape<IntType<i32>, Scalable, Runtime> |
| four | Shape<IntType<IntDyn>, Fixed, Min<4>> |
| addresses | Shape<PointerType<Space<3>>, Scalable, Runtime> |
| sum inside the generic helper | Sum<F, N> |
| first in the next block | IntValueId<i32> |

Keep these dimensions in the existing vector family. Prefer inferred
constructors and the existing Len<N> and ScalableLen<N> spellings for
fully static cases. The experiment's extra Shape, Pair and Sum names
are implementation probes. Ordinary operations on already related inputs
should need none of those names. An independent dynamic boundary may need
one admission. A real generic implementation must preserve each operand's
shape in both the static and the dynamic path, including folding.

## A Type describes an object. Each operation determines eligibility.

[roles.rs](examples/roles.rs) shows the distinction on the existing
descriptor. A token passes LLVM's FunctionType predicates for both
argument and return. A metadata descriptor passes the argument predicate.
A label is first-class but fails that predicate. A vector is a legal
parameter and cannot itself serve as a vector element. An ordinary
non-intrinsic function can still reject a structurally accepted signature.
The LLVM token and token-like fixtures demonstrate this second boundary.

Keep Type for exact observation, enumeration and interning identity.
A role may be delivered by a typed constructor, a sealed trait, or a
checked projection tied to the particular descriptor. Prefer accepting
the typed input directly. Avoid a global EligibleType and avoid a
consumer-visible token for every check. No role supplies builder access,
value availability, or the ability to retype an arbitrary ID.

| Use | Necessary premises, with operation-specific checks still local |
| --- | --- |
| Signature component | Return and parameter have different structural rules. Void can return. Reject unsupported metadata, token-like and x86_amx uses in ordinary functions. Apply calling convention, attributes and ABI separately. |
| Aggregate and vector construction | Use each of StructType, ArrayType and VectorType's own element predicate. Honor target extension properties, element category, valid count and form. A legal field need not yet be sized. |
| Constants, undef and poison | Admit the specific kind and exact type at materialization with interning authority. Do not infer all constants from first-class status. Existing Type::poison and undef visibility is not proof of publication validity. |
| Allocation, ordinary load/store | Require sized types. Alloca further excludes non-local target extensions and constrains the count. Access interpretation and address space are distinct. Validate alignment, legal ordering and memory flags where applicable. |
| GEP | Admit the indexed source, path, vector constraints and source address space. Check offsets and structure positions. Sizing alone does not establish a valid path. |
| Atomic accesses | Apply per-operation type categories, target/data-layout size constraints and ordering rules. RMW opcode, compare-exchange pairing and atomic load/store differ. |
| Cast | Check the particular source and destination together including vector form, size, address space or layout when required. |
| PHI, select, freeze and return | Enforce the opcode's role, result relation and actual bindings. PHI excludes token-like types. An exact type cannot establish predecessors, control dominance or a function's declared return type. |
| Calls and exceptional control | Require an admitted callable signature, argument relations, calling convention and local pad or edge constraints. Never infer a callable from a pointer alone. |

The role demonstration deliberately supports a scalar ABI subset. The
same descriptor cannot cross between admitted parameter and result roles.
Compiler controls reject three substitutions. At runtime a role from a
different owner still fails composition. A restricted operation should
report unsupported separately from invalid. This subset is no proposal
to ban vector parameters. It uses the existing constructor's owner checks.
A runtime Type does not freeze a mutable nominal body. Reuse descriptor
identity across completion, and retain body-dependent evidence only
while its particular premises hold.

## Reproduce

Run the [lab commands](README.md#reproduce), then
`python3 upstream_checks.py /path/to/llvm-project/llvm` with 22.1.4.
Ten external compile-fail cases passed. The default count is 3. The
extra runs verify minima 1, 4 and 9 with llvm-as and opt. The upstream
script also checks the exact CHECK diagnostics for four invalid casts,
four token-like signature cases and one unsized alloca. LLVM accepts
the fixed one-pointer lane bitcast case. See [sources](UPSTREAM.md).
