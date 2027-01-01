# Casts — reject what is impossible, retain what is known

[Working consumer](examples/casts.rs) · [Type checking](controls/casts.json)
· [Code generation and differential case](cast_checks.py)
· [Reproduction](README.md#reproduce)

## Production contradiction to fix first

A nonconstant pointer in space 3 was passed to the production
`addrspace_cast` with destination space 3. The same example first
successfully casts to space 5. The differential program adds this one
statement to the positive case.

```rust
let _ = b.addrspace_cast(p, m.ptr_type_in::<3>(), "same")?;
```

| Boundary | Outcome on the same-space pair |
| --- | --- |
| llvmkit_ir::cast_is_valid(AddrSpaceCast, a, a) | false |
| Current builder with default folder | Emits the instruction |
| LLVMKit Module::verify | Accepts |
| LLVM 22.1.4 llvm-as | Rejects with “invalid cast opcode for cast from 'ptr addrspace(3)' to 'ptr addrspace(3)'” |

Run `python3 check.py 1.96.0` here. The temporary Rust caller prints the
module before verification. The script verifies the precise failure and
never runs the malformed IR. The current characterization must change
when production is fixed. See ir_builder.rs addrspace_cast, instructions.rs
cast_is_valid and verifier.rs CastOpcode::AddrSpaceCast. Production
currently checks pointer categories in that verifier arm. This misses
space inequality. The narrow finding is the tested scalar case.

Admit same-owner source and destination, enforce equal scalar/vector
form and ElementCount where applicable, and require different spaces
**before** offering the operation to a folder, allocating a name or
inserting anything. The verifier must also enforce these rules on
independent input. Use the existing LLVM-shaped predicate consistently
for runtime facts, with independent LLVM differential cases. A caller
specifying this opcode must never receive a silent identity conversion.
A legal address-space change still has target-specific semantics.

## What stable Rust actually rejected

Rust 1.96.0, external consumer with warnings denied. The valid example
emitted a module accepted by both LLVM tools. The build script tests
metadata and object compilation separately on reached instantiations.

| Trial | Earliest tested result |
| --- | --- |
| Primitive integer truncation wrong way or equal, extension wrong way | E0277 at type checking via WiderThan |
| Floating truncation equal, extension wrong way | E0277 via FloatWiderThan |
| Floating bit reinterpretation i64 to f32 using the existing builder | Metadata accepted, object compilation rejected with E0080 |
| Experimental i37 to i64 truncation and equal static spaces | Metadata accepted, object compilation rejected with E0080 |
| Proposed bitcast relation Width<32> to f64 | E0271 at type checking |
| Production valid Width<37> to i32 truncation | E0277, a gap in positive coverage |
| Adapter i64 → i37 → i32 | Compiled and assembled |
| Shared arbitrary expression True<{A > B}> | Rejected as generic const operations, even with a valid concrete example |
| Two dynamic i8 endpoints | Current runtime width check rejected equal-width truncation |

A sealed associated type canonicalizes the bit count, such as
`i32::Width`, `Width<32>::Width` and `f32::Width` all projecting
to the same Width<32> in this trial. Require equality in the operand
bound for eligible scalar bitcasts. This is a comparison of widths
only. Preserve the actual result marker and floating kind. Neither
signedness nor semantic interchangeability follows. The adapter uses a
private subset over the production sealed marker traits. Apply associated
equality only where the LLVM relation really is equality.

For ordered finite families keep the existing relation. For arbitrary
N and M, inline const assertions can enforce the legal direction when
code is generated. Do not replace the finite relation with that later
check. Use disjoint marker implementations for primitive/primitive and
pairs involving Width<N>. A finite generated table alone excludes legal
widths, and a general const inequality bound failed on this compiler.
Do not promise an editor diagnostic for uninstantiated generic code,
dead code, or a check-only build. No runtime assertion is needed for
this const check. Keep explicit runtime admission for actual runtime
dimensions only.

### Result propagation

In the [experiment](examples/casts.rs), rust-analyzer inferred
IntValueId<i8> from the broad integer input, IntValueId<Width<37>>
at the arbitrary destination, FloatValueId<f32> from FloatDyn,
IntValueId<i32> from production fp_to_ui with a dynamic source, and
PointerValueId<Space<5>> from the space change. The original builder
already supports some asymmetric input and destination cases.

The adapter recovers the markers lost by the old integer and floating
truncation APIs internally. That is a migration cost, **not** the
desired implementation. Derive the result directly from an admitted
destination associated with the operation. Carry it through the typed
folder and insertion paths. A custom folder returning an independent
candidate has to establish its match at that boundary. Never ask the
consumer to do this work or use an assertion or unreachable arm to
launder a generic result. Preserve name, owner, admission and publication
effects independently. The fallible production adapters prove no
infallibility or panic freedom.

### LLVM rules to keep distinct

* Integer and floating truncation and extension compare scalar width
  strictly and preserve scalar form or exact ElementCount. A fixed
  and a scalable vector with the same minimum differ.
* Numeric integer/FP and integer/pointer conversions preserve form and
  lanes. Do not impose bit equality on them. PtrToAddr additionally
  requires the data layout's address type, per Verifier::checkPtrToAddr.
* Non-pointer bitcast checks total TypeSize including scalability. It
  can change element type and lane count. Pointer bitcasts require
  identical address space and count, with the scalar to one fixed
  pointer lane exception in either direction. Pointer to integer uses
  its own opcode. Structs and arrays are ineligible.
* A structurally legal conversion can have poison or target-dependent
  semantics for particular inputs. Preserve LLVM's rules and explicit
  flags. A type relation alone cannot guarantee a numeric result.

See [the upstream fixture replay](upstream_checks.py) and [provenance](UPSTREAM.md).
