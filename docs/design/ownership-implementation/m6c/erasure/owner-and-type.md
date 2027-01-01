# Two boundaries that a naming ban misses

## Confirmed D7 problem on the production dependency

Run `cargo +1.96.0 run --locked --example owner` against d16a033b.
[Exact external caller](examples/owner.rs). Both modules are independent,
live DynBrand owners. No mutation between computing and reading a result.

| Input or query | Observed |
| --- | --- |
| Left add | ModuleId(1), ValueSlot(5), i32 |
| Right add | ModuleId(2), ValueSlot(5), i64 |
| Left module resolves right ID | ForeignValueId |
| Left result queries right operand occurrence | ForeignValueId |
| Left result queries right add through demanded_bits | **Ok, 32-bit mask** |
| Right result queries its own add | Ok, 64-bit mask |

Numeric tags are illustrative output from that command in a fresh process.
The check compares distinct owners and the actual widths. A future fix
should invert the characterization and require a foreign-owner error.

The lookup in analysis/demanded_bits.rs DemandedBits::demanded_bits
uses `slot_trusting_same_module` on an external input. Its cache is local
to the analyzed function. The method quantifies its input brand
independently of the result. The occurrence path uses admit_use, which
checks owner, current occurrence and function. The distinction explains
the different results. Compare the pointer-keyed AliveBits lookup in
LLVM lib/Analysis/DemandedBits.cpp DemandedBits::getDemandedBits. Replacing
a global pointer identity with a module-local slot needs an owner premise.
The nearby is_instruction_dead uses a similar trusted lookup. It merits
a separate check. Only the mask mismatch was demonstrated.

This is a correctness problem in the existing lookup contract.
The erased handle actually retained its tag. A typed wrapper around
that same lookup would still be wrong. A function-bound query should
accept a typed definition observed in the right domain, with an explicit
admission path for independent input. Check owner, applicable function
and liveness **before** accessing a local table. Within a bound read
reuse those facts. Do not convert wrong-owner into “untracked.”
This investigation leaves production untouched.

## Type is a different question

Run `cargo +1.96.0 run --locked --example types` on d16a033b.
[Caller](examples/types.rs). A function has mixed parameter types,
preserving order and repeats. The other module's i32 has the same
TypeKind and a different identity. The struct constructor rejects it.
Type::eq includes module and slot. TypeKind::Struct on its own would
also lose nominal identity within one module. A layout match is weaker
still. An identified opaque structure's identity can persist while
knowledge of its body changes.

Keep an exact, owner-bound general **type observation**. Printers,
signature discovery, recursive layout walks, interning diagnostics and
unknown metadata genuinely deal in types. The descriptor denotes an
exact type even when Rust has no static name for it. It carries no SSA
availability. A public TypeKind alone cannot substitute. In this
experiment Clippy flagged a HashSet of borrowed Type handles because
they transitively contain interior mutability. The caller uses ordered
observations instead. For persistent indexing prefer a separate inert
type key.

Restrict unrestricted **use** of that descriptor. In constants.rs
Type::poison and Type::undef are callable for generic Capability. The
compile-only materialize function illustrates the surface. It makes
no claim that an invalid constant was published. Require a role
that admits that kind of constant plus appropriate interning authority.
Likewise distinguish parameter, return, sized allocation, vector
element, aggregate field and address interpretations. Void is a useful
return descriptor and an invalid ordinary argument. Admit a dynamic
descriptor once for the requested role. A typed field selector should
keep its parent, index, child type and path relation. Opaque pointers
do not carry a frontend pointee schema. Never reconstruct one from
layout, name or address space alone.

The proposed restriction on universal values applies transitively to
type methods too. Type-driven lowering cannot hand out a universal
operand. A Type descriptor, equality key or shape token must not be a
way to retype an arbitrary ID.
