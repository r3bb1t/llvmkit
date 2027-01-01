# Records in arrays and paths through records

[Complete caller](examples/records.rs) · [Emitted module](records.ll) ·
[Downstream controls](controls/layout.rs) · [Trial grammar](src/memory.rs)

```text
[Record; 4] ─── index i ───► Record
                               ├── HEADER ──► Header
                               │                ├── COUNT    i32
                               │                └── OFFSET   i64  ← update
                               └── COUNTERS ─► [i64; 4]
                                                 └── i       i64  ← read back
```

```rust
let path = RecordFields::HEADER.then(HeaderFields::OFFSET);
let rows = entry.alloca::<[Record; 4]>()?;
let i = entry.int_and(index, 3i64);
let row = entry.array_gep(rows, i);
let offset = entry.field_gep(row, &path);
entry.store(seed, offset);
let old = entry.load(offset);
let next = entry.int_add(old, 4i64);
entry.store(next, offset);
let counters = entry.field_gep(row, RecordFields::COUNTERS);
let slot = entry.array_gep(counters, i);
entry.store(next, slot);
let result = entry.load(slot);
let module = entry.ret(result);
```

The application stores `FieldPath<Record, i64>` once. Two unrelated
owners use it. The real `IrStruct` derive supplies both schemas and
`FieldSelector` constants. `StructFieldAt` and `FieldOf` enforce the
next selector's owner and compute its leaf. The path stores ordinals.
The array step carries an SSA index, so it remains visible in the
instruction stream. The field path emits a single GEP with a leading
zero and constant i32 ordinals. The chosen example explicitly masks
the array index, initializes before reading and requests no inbounds
promise. GEP alone cannot prove a valid dereference. Ordinary accesses
here use alignment one. For production, retain address space, access
layout, declared schema and proved alignment through each projection.

rust-analyzer showed the stages as `Address<P, [Record; 4]>`,
`Address<P, Record>`, `Address<P, i64>`, `Address<P, [i64; 4]>` and
`Value<P, i64>`, with `P = Point<'_, Local>`. The generic hover for
`then` still shows an associated-type projection. Prefer an inherent
method on the production selector. The external lab needs an extension
trait because the selector belongs to LLVMKit. Calling `field_gep`
with a selector for a different root fails at the trait bound. Storing
i64 at COUNT fails with E0308.

## Where today's production boundary actually is

The same source first compiles `Record: IrField` and `[i64; 4]: IrField`.
Two separate controls then fail with E0277.

* `crates/llvmkit-ir/src/struct_schema.rs` requires `T::Layout:
  ArrayElementLayout` for arrays. That trait extends `VecElem`.
  `[Record; 4]` fails at the outer field bound.
* In `crates/llvmkit-ir/src/value.rs`, even naming
  `ArrayValue<'_, Record, ArrLen<4>, B>` requires `Record: VecElem`.
  Loosening just the derive or just the array field implementation
  leaves this constraint intact.

[LLVM ArrayType and VectorType](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Type.cpp)
have different element domains. Ordinary fixed-size records are valid
array elements and invalid vector lanes. Preserve the vector restriction.
Separate the array element bound in array handles, physical layouts,
constant and value conversion and typed projection. Provide recursive
array representation for supported layouts with independent sizedness,
target and size checks on allocation. Preserve nominal wrappers when
recovering a field. [LLVM's GEP verifier](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/Verifier.cpp)
also checks the indexed type. The oracle changes the last field ordinal
to i64 in the actual caller output and requires rejection.

## Why the allocation has a question mark

The first trial at `3f6ba7d3` used only unnamed literal layouts. The
current caller derives unpacked named bodies from actual schema tuples.
Two valid Rust types can both request the name Header with different
bodies. `StructSchema::NAME` is a module-level request. Its consistency
with earlier requests in this particular module is a runtime fact.

[The real production caller](production.rs) admits Header, refuses
the conflicting body with `IrError::StructBodyMismatch`, then admits
Header again. The lab also tests the other order, using
`OtherHeader` first and then asking for an array of records that
indirectly requires Header. It compares all required definitions
before binding any. The rejected request leaves no Record definition
or alloca. LLVM verifies the remaining output. For a scoped caller,
`try_with_entry` allows the exact same allocation expression with `?`.

The lab handles only its closed unpacked schemas with fixed arrays.
It compares canonical spellings in that grammar. Use production's
structural checks in [FieldLayout::plan_mint](../../../../../../crates/llvmkit-ir/src/struct_schema.rs)
for general schemas. Only a previously admitted layout in the right
owner and target may skip this work. The [effect audit](effects.md)
covers additional production conditions including publication.

Run `python3 check.py 1.96.0` or `python3 check.py stable`. The check
requires ordinary and scoped output to agree, compares the emitted IR
against the checked-in snapshot and runs the LLVM 22.1.4 oracle.
