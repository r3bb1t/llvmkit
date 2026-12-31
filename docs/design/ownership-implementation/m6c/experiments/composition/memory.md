# Can a field keep its type between builder visits?

**Yes, when the application keeps it with the block where it is available.**
[The caller](src/records.rs) uses LLVMKit's real `IrStruct` derive and
selectors with the [experimental writer](src/ir/memory.rs#L249). The
writer emits each instruction immediately. The caller chooses the Rust
loop count, can stop between visits and can change builder styles.

```rust
#[derive(IrStruct)]
struct Record {
    count: i32,
    offset: i64,
}

let record = emit.alloca::<Record>();
let offset = emit.field_gep(record, RecordFields::OFFSET);
emit.store(0i64, offset);
for _ in 0..iterations {
    let old = emit.load(offset);
    let next = emit.int_add(old, 4i64);
    emit.store(next, offset);
}
```

This excerpt inlines [the ordinary helper](src/records.rs#L49). In the
[existing builder example](../../../../../../crates/llvmkit-ir/tests/builder_typed_memory.rs#L123-L157),
the same loop uses `?` during emission and erases nominal evidence before
addition. In this experiment, selecting the field yields its declared
scalar type. The load already produces exactly the input the add needs.

```text
             RecordFields::OFFSET
                       │
StructAddress<Record> ─┴─► Address<i64> ── load ──► Value<i64>
                                ▲                       │
                                │                  add 4i64
                                └─────── store ─────────┘

                RecordFields::COUNT
                       │
StructAddress<Record> ─┴─► Address<i32> ◄── store i64    rejected
```

## Where each fact comes from

* [Start and begin](src/build.rs#L59) create the draft function and its
  entry. A visit grants exclusive access at that block. The test target
  has layout `e-p:64:64-i32:32-i64:64`. Every allocation here explicitly
  requests alignment 8 in address space zero.
* [Allocation](src/ir/memory.rs#L249) creates or reuses the identified
  type by Rust identity, ordered fields and packing. The name is never
  proof. The first allocation slot supplies a private printed type number.
  Distinct allocations can share a type. The struct address retains
  its type number for projection.
* [FieldSelector](../../../../../../crates/llvmkit-ir/src/struct_schema.rs#L1738)
  relates the schema to a legal ordinal. [Projection](src/ir/memory.rs#L267)
  uses `FieldOf<S, I>` directly. There is no lookup that assumes a field
  must exist. A [runtime index](src/ir/memory.rs#L288) selects one of the
  same typed projections. A miss returns `None` before emission. After a
  successful match, ordinary helpers work directly.
* [A transfer](src/ir/memory.rs#L89) ties its address and loaded or stored
  value to the same `T` inside the graph. The [generic copy](src/records.rs#L40)
  works for both widths and rejects a copy from `i32` to `i64`. Constants
  use an exact literal type and the current position. There is no implicit
  extension or truncation.
* [The application](src/records.rs#L126) stores an address with the pending
  block. It can separately return an invariant `AddressId` for comparison.
  Reopening the pending block restores access to its state. An ID alone
  cannot establish that its definition reaches another use.

```text
visit 1        application state kept with this block       visit 2
   │                    ┌─────────────────┐                    │
   ├── field_gep ─────► │ Address<i64, P> │ ────────────────► load
   │                    └─────────────────┘                    │
   └── id() ──────────► AddressId<i64> ────────────────────► compare
writer released                                            new writer
```

The example uses `Option` because its application state starts empty.
An omitted setup step is a caller error. Neither an ordinary visit nor a
closure closes the block by returning. [The terminator](src/records.rs#L136)
consumes its builder. Draft completion and pass publication still check
the whole candidate. A scoped call needs `|tail| complete(tail)` here.
Passing the generic function item directly picks a single site too early
for the callback that must accept any site.

## What changes when a struct is packed?

```text
byte offset      0       4       8       12      16
                 ├───────┼───────┼───────┼───────┤
ordinary         │ count │padding│     offset    │   align 8
packed           │ count │     offset    │           align 4
                 └───────┴───────────────┘
```

Both accesses are `i64`. An 8-aligned base plus 4 guarantees alignment 4.
The first field still starts at the 8-aligned base. This follows the
[LLVM struct layout](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/lib/IR/DataLayout.cpp#L48-L81)
and [common alignment](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/Support/Alignment.h#L199-L203)
rules for the fixed test target. [Clang](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/clang/lib/CodeGen/CGBuilder.h#L222-L235)
and [rustc](https://github.com/rust-lang/rust/blob/1.96.0/compiler/rustc_codegen_ssa/src/mir/place.rs#L166-L178)
also use the base alignment and field offset. A general implementation
must consult the target layout, including its allocation address space.
[LLVM's dedicated struct helper](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/include/llvm/IR/IRBuilder.h#L2032-L2037)
adds no-wrap promises. We keep [LLVMKit's plain GEP default](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L7980-L8008)
in this trial.

### Current library overstates packed field alignment

The [separate reproducer](examples/field_alignment.rs) calls the production
builders directly. It asks LLVMKit for the known bits of the field address
and verifies the module. It never executes the generated IR.

Run in this directory on [00f51c34](https://github.com/r3bb1t/llvmkit/commit/00f51c34c7a8dddf61eb4b39dbe95b6fdfee24ef)
with the accompanying example.

```sh
set -euo pipefail
for v in 1.96.0 stable
do
    rustc +"$v" -V
    cargo +"$v" fmt -p composition -- --check
    cargo +"$v" clippy -p composition --locked --no-deps --example field_alignment -- -D warnings
    cargo +"$v" run --locked --example field_alignment
done
```

Both builders produced these results on Rust 1.96.0 and 1.101.0.
Every allocation had alignment 8. Every module passed verification.

| Target i64 ABI alignment | Body | Second field starts at | Low address bits | Emitted load and store |
| --- | --- | --- | --- | --- |
| 8 | Ordinary | +8 | `000` | `align 8` |
| 8 | Packed | +4 | `100` | **`align 8` is impossible** |
| 4 | Ordinary | +4 | `100` | `align 4` |
| 4 | Packed | +4 | `100` | `align 4` |

The [ordinary load](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L6868)
and [store](../../../../../../crates/llvmkit-ir/src/ir_builder.rs#L7194)
default to the accessed type's ABI alignment. The [scoped projection](../../../../../../crates/llvmkit-ir/src/ir_builder/position.rs#L1016)
assigns that same alignment to the field address. In contrast, the
[address analysis](../../../../../../crates/llvmkit-ir/src/analysis/value_tracking.rs#L6312)
uses the target's field offset. In the failing case the low bits prove
the pointer is four bytes past a multiple of eight. Executing either
access violates [LLVM's alignment contract](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/LangRef.rst#L11608-L11620).
The earlier fixed-layout model emits `align 4` for this case. The production
issue remains open.

## Where the application still chooses a type

[Mergen's register path](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Symbolic.hpp#L84-L119)
selects a field and explicitly extends the register value before storing.
Its [other memory path](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp#L1459-L1488)
computes a byte address and supplies the load width independently.
[bin_lift](https://github.com/r3bb1t/bin_lift/blob/63be22cbf5a6e2227308f5351af5df85f5d85167/crates/lift-llvmkit/src/builder.rs#L422-L456)
also knows the width separately. A parser reading a binary format
has the same need. These are two sources of information about an access.

A pointer alone supplies no element type. [LLVM's migration example](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.4/llvm/docs/OpaquePointers.rst#L179-L218)
shows why equality of addresses cannot justify forwarding a store to a load.
[Inkwell](https://github.com/TheDan64/inkwell/blob/0.8.0/src/builder.rs#L1358-L1378)
checks a runtime GEP index and the current position. The static selector
and block visit already establish those two facts here.

**[Working choice for plain pointers](../../decisions.md#plain-pointer-access).**
Choose the load type at the call and take the store type from the value.
The requested type determines how many bytes to read. The runtime
allocation, initialization, alignment and lifetime still matter. No
plain-pointer API or imported schema binding was added to this trial.

## Reproduction and limits

Use [the combined trial commands](README.md#reproduction) on
[8008d36e](https://github.com/r3bb1t/llvmkit/commit/8008d36e288e70133cd70b2884c7075f8e90c944)
with the accompanying experimental changes. The [driver](check.py)
uses fresh in-memory copies for the negative controls.

* [The caller](src/records.rs#L191) uses loop counts 0, 1, 3 and 10
  with ordinary, scoped and both mixed orders. It compares printed IR
  before and after the edit, and checks five inputs per build including
  both `i64` extremes. The pass replaces `x + 0` whose only use is a store.
* [The separate logical interpreter](src/ir/memory.rs#L378) keys fields
  by allocation and ordinal. It does not execute LLVM IR or model arbitrary
  byte aliasing. Separate assertions check the printed type declarations,
  projection count and alignment. The real LLVMKit parser and verifier
  accept the emitted graphs and [a separate mixed-width example](src/records.rs#L212).
  The mixed-width example is never executed.
* A controlled change to [one invariant marker](src/ir/memory.rs#L28)
  admits three nominal retaggings rejected in the intact model. The
  driver adapts the [single-implementation example](../nominal.rs) to
  the two-field body. This tests nominal identity. The [production
  finding](../../decisions.md#linked-schema-observations) remains open.
* Only two-field schemas over `i32` and `i64`, ordinary loads and stores,
  and `i64` addition are modeled. The runtime index selects a field in a
  known schema. Arbitrary imported widths, nested schemas, external binding,
  nonzero address spaces, volatile and atomic operations need separate work.
  Storage still lowers GEPs to numbered slots and indices. The printer,
  those constructors, the fixed layout calculation and interruption
  behavior require further review under D13.

For the type observations use the workspace rust-analyzer helper.

```sh
export RUSTUP_TOOLCHAIN=stable
ra def src/records.rs 63 26
ra hover src/records.rs 63 56
ra def src/ir/memory.rs 270 21
ra types src/records.rs 45
ra types src/records.rs 51
ra types src/records.rs 63
```

The selector resolves to LLVMKit's `FieldSelector`. The generic load keeps
`Value<'_, T, P>`. In the loop the loaded value is `Value<'_, i64, P>`
and the projected address is `Address<'_, i64, P>`.
