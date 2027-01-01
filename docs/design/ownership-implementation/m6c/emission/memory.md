# Load, compute and store

The [external caller](lab/examples/memory.rs) uses one helper with
both styles of access. Rust infers the integer width throughout.

```rust
fn advance<'f, C>(entry: &mut Block<'f, C>, offset: Address<'f, i64>) -> Int<'f> {
    let old = entry.load(offset);
    let next = entry.int_add(old, 4i64);
    entry.store(next, offset);
    next
}

let page = entry.alloca::<Page>();
let header = entry.field_gep(page, PageFields::HEADER);
let offset = entry.field_gep(header, RecordFields::OFFSET);
let _ = advance(&mut entry, offset);
let value = entry.with(|w| advance(w, offset));
```

This is an honest **target signature for admitted inputs with a total
publisher**. At production source `038fed9e`, run `python3 run.py 1.96.0`
and `python3 run.py stable` from here. Each invocation runs
[the original protected Record caller](../../../ownership-implementation/record-protected.rs)
against the real crate as well as the [trace model](lab/src/memory.rs).
The former still needs `?` on immediate writes. Rust-analyzer resolves
[protected load and store](../../../../../crates/llvmkit-ir/src/ir_builder/position.rs)
through `access_slot_of_available`, `address` and `append_unnamed_value_with`.
The typed address already establishes its access schema. Interruption,
publishing constant uses and the current write boundary remain separate
effects. Never unwrap them to match the example.

## Evidence a caller keeps

* The real `IrStruct`, `StructSchema`, `FieldSelector`, `StructFieldAt`,
  `FieldOf` and `IrField` provide the nominal relation. Field choice is
  total. Array indexing accepts a runtime SSA index without deciding
  whether a subsequent access is dereferenceable.
* A dynamic field number can be wrong. The model returns a specific
  error before writing or a closed choice between the record's i32 and
  i64 addresses. Matching on it restores ordinary typed operations.
* A plain pointer needs a stated interpretation. `interpret::<i64>`
  in the fixture makes no natural-alignment promise. Its accesses use
  alignment one. In production accept a previously admitted layout or
  make layout admission explicit. Keep space, interpretation, access size,
  stride and alignment distinct. The example's literal layouts and
  alignment constants assume a test target and do not derive a DataLayout.
* Extracting an aggregate field yields its actual leaf type. Inserting
  requires that same leaf and returns the outer aggregate. Atomic
  compare-exchange returns an aggregate. Extracting the old word and
  success emits real instructions. The lab uses the actual distinct
  ordering enums and requires a naturally aligned i64 word for its
  restricted atomic subset.
* An application struct retains `Id<i64>` after the writer goes away.
  A new open visit checks the saved identity once. Earlier results of
  this same append-only block remain available. The fixture associates
  block labels and IDs with a retained allocation identity. A label from
  a different owner at the same index fails. The ordinal-only first
  trial could select the wrong body. The model's reference count and
  `&mut` requirement on `id` come from its body access mechanism. Neither
  is proposed as an essential public requirement.

## Negative findings

Rust-analyzer follows the array implementation of `IrField` to
[`ArrayElementLayout`](../../../../../crates/llvmkit-ir/src/struct_schema.rs).
`[Record; 4]` fails that bound even though the record itself is legal.
The runner checks the production trait independently of the lab's sealed
layout set. A page containing a nested record and an array of scalar
words works. Supporting arrays of records needs explicit extension and
evidence for projection and sizing.

Other [controls](controls/memory.rs) include a wrong schema, inserting
an i64 into an i32 field, interpreting a bare pointer as an address
implicitly, using an ID directly, weakly aligned atomic access and
illegal ordering variants. See [the M6 atomic contracts](../../../semantic-instructions.md#related-m6-public-contracts).
These are compile and structural checks. The example is never executed
as machine code.
