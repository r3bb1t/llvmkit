# D13 investigation — where does a typed result come from?

**[Consolidated recommendation and proposed D13 wording](issuer-recommendation.md)**

Research only, based on c236372d. [Earlier failure](retention.md) ·
[Working D13](../doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation)
· [Provenance](UPSTREAM.md). Ordinary and scoped entry should call the
same emitter. This work assigns no new public obligations.

## Two open production defects

These are the two findings from this study. The [cross-study register](../production-findings.md)
also tracks stale SSA authority and source availability at `br_call`.

| Still open | Reproduction and acceptance criterion |
| --- | --- |
| [Foreign DemandedBits input](identity.md#two-actual-wrong-answers) | Run the owner example. Two same-brand modules can both have slot 5. The foreign dead i64 instruction currently gets a 32-bit answer and false for deadness. Require domain admission before both lookups. A sparse miss cannot imply membership. |
| [Same-space addrspacecast](casts.md#production-contradiction-to-fix-first) | Run check.py with the LLVM tools. The builder emits AS3 → AS3 and Module::verify accepts it. LLVM rejects it. Require the distinct-space premise before emission and independently in verification. Retain AS3 → AS5. |

Both characterizations describe defects, not desirable behaviour. Invert
them on the fixed dependency. Neither fix is in this research.

## First checkpoint — production path

Run `python3 issuer_lsp.py` from this directory, using the [lab setup](README.md#reproduce).
rust-analyzer 1.96.0 found 19 folder implementations including tests,
11 references to push_instruction and three to register_instruction_uses.
These are navigation results at the baseline. Check actual call sites before
changing anything, including clone and edit paths. Relevant production files
are under [llvmkit-ir/src](../../../../../crates/llvmkit-ir/src).

* ir_builder.rs int_binop_outcome takes an opcode **and** a kind constructor.
  The opcode controls the folding hook. The constructor controls insertion.
  Use one operation for both. trunc_dyn admits the destination and checks
  strict narrowing but routes through an erased fold and returns IntDyn.
* ir_builder/folder.rs and accept_folded_int explicitly account for internal
  typed handles made from mismatched payloads. checked_folded_value checks
  owner, exact type and availability. Keep these checks on the old route.
* append_int_at, link_instruction and instruction.rs push_instruction
  eventually pass a separate TypeSlot and kind. The latter function already
  retrieves the actual stored instruction for registration. Preserve this
  good property. Change the callable boundary that separately accepts the
  user slot and kind. visit_operand_cells and block_operand_ids account for
  distinct kinds of uses. Preserve the authoritative schema.
* value_id.rs ViewIn for IntValueId gets live_data and uses a debug assertion
  for the width correspondence. Live owner and slot alone cannot establish
  a phantom width. Eliminate the ability to create the lie before relying
  on it at resolution. In particular, a public wrapper around the current
  unchecked internal primitives does not suffice.

LLVM 22.1.4 IRBuilder.h CreateAdd returns the folder answer or inserts.
CreateTrunc additionally returns its input for equal types. The trial below
uses strict narrowing. Preserve the distinction between an explicit LLVMKit
truncation and an upstream convenience that can do nothing.

## Same type, different semantics

Run `python3 issuer_oracle.py` with LLVM_LLI pointing to lli 22.1.4.
[Production consumer](examples/issuer_oracle.rs) · [Driver](issuer_oracle.py).
All four modules passed LLVMKit verification and LLVM 22.1.4 llvm-as and
opt verification. The interpreter made twelve calls, including wraparound.
For source 259 and a separate byte parameter 73, truncation gives 3.

| Caller requested | Returned | Expected | Observed |
| --- | --- | ---: | ---: |
| low + 1 | Actual addition | 4 | 4 |
| low + 1 | Other parameter, despite inserting the addition | 4 | 73 |
| low + 0 | Custom folder reuses low | 3 | 3 |
| low + 1 | Same custom folder reuses low | 4 | 3 |

The second case deliberately substitutes at the caller. The last case
deliberately supplies an incorrect folder. Neither is a defect claim
against the default folder. The final two bodies perform the same work.
Their requests differ. The type, owner, availability and even the original
operand are all correct in the bad fold. A verifier of the resulting IR
cannot reconstruct the discarded request. Check equivalence against the
requested operation, including flags, poison and memory effects.

## Questions carried forward from checkpoint one

Move issuance behind a consumed operation, try to splice two operations
at the same privacy level, and test both natural and request-bound folder
answers. Test the final raw storage boundary separately.

## Second checkpoint — operation as the only insertion input

[Caller](examples/issuance/main.rs) · [Rules](examples/issuance/op.rs)
· [Arena](examples/issuance/arena.rs) · [Mutation driver](issuance.py)

```sh
cargo +1.96.0 run --locked --example issuance
python3 issuance.py 1.96.0
python3 issuer_lsp.py lab
```

This **standalone model** holds one append-only sequence per graph. It
replaces the graph in the experiment. Do not put it alongside production
storage. The [production experiment](examples/issuer_oracle.rs) uses real
LLVMKit types. The model uses small stand-ins to change private boundaries.
The interesting signature in the model is internal.

```rust
fn insert<O: Operation<'g>>(&mut self, op: O) -> Inserted<'g, O::Out>
```

The operation is consumed. The caller supplies neither an independent
result parameter nor a position. Its rule computes a shape from the
actual inputs. One new index yields both instruction and data projections.
Only data shapes have a value projection. The stored operand sequence
drives registration, including both occurrences of x in add(x, x).
A single fresh visit binds local values to the writer. Ordinary helpers
take a mutable writer. The existing [root alternatives](../emission/refine/roots/README.md)
remain separate. The model uses the scoped binding for its local domain.

| Input or role | Derived output in the trial |
| --- | --- |
| Runtime i64 truncated to a known byte | Bits<8>, still exact after movement and another visit |
| Runtime i37 truncated to a discovered i11 | Runtime with exact width 11, strict inequality checked once |
| Add, scalar or scalable | Input shape, including a runtime element and runtime minimum |
| Equality | Bits<1> or Scalable<Bits<1>> retaining the minimum |
| Load through ptr addrspace(3) interpreted as i8 | Bits<8> from the explicit view |
| Store through that view | Instruction only |
| Field 1 of { i64, i8 } | Bits<8> |

Rust-analyzer confirmed the table's marker projections and reported no
native errors in the three example files. Pair checks equality once for a
runtime recurrence, including an unequal-lane negative. Its advance step
preserves that relation, with no width test inside the loop. A pair of
independently saved Runtime IDs does not itself prove equality. This model
uses copied immutable dynamic evidence on handles, not a second type graph.
The single append-only block makes every old definition available in
the next visit. Real resolution also needs liveness and current availability.
No load validity, alignment or alias conclusion follows from the view.
The width ordering example exercises the dynamic route. Use the existing
[static relations](casts.md) for known widths.

### What broke in this version

The first run rejected 19 substitutions, including using the cast input as
its result, selecting a free destination at insertion, exposing a store as
data and crossing writers. Seven altered programs **compiled** and failed
their behavioural checks. They returned an old same-type value, reversed
the store operands, selected the wrong field, emitted equality instead of
addition, or corrupted raw row, user or ordinal selection. The driver edits
temporary copies at the actual privacy levels. Neither private fields nor a
sealed associated type make the operation implementation correct.

This initial design gives too much authority to the last encoder. It can
choose an unrelated opcode independently of the output projection. The
argument placeholder even passes through instruction insertion internally.
Narrow these boundaries next. The flat reverse log tests multiplicity,
not a production lookup strategy. The unwind guard only covers the model's
two private vectors. Interruption and folder behaviour need separate tests.

## Third checkpoint — keep the operation until the last write

The [first version](https://github.com/r3bb1t/llvmkit/tree/bb551c1f/docs/design/ownership-implementation/m6c/erasure/examples/issuance)
retained the output marker only. The revised private type is
`Inserted<'g, O>`. Its sole payload is a local with shape `O::Out`.
The operation itself is not retained. Only a real instruction has the
instruction projection. Only a data result has the value projection.
Project early at the outer API to keep operation generics out of helpers.

Two small **internal** macros test whether mechanical code can have less
authority. One rule name binds the source operation and storage variant.
The field schema drives both traversal and slot conversion, including
operand arity. With the original rule body there was a separate free
opcode choice. The macro removes that choice from each invocation. It
does not prove correctness of a schema, an individual type formula or a
field ordinal. Prefer integration with the existing D5 machinery over
introducing two new production registries. No consumer macro is involved.

Run the same commands as checkpoint two. Rust 1.96.0 rejected 24 cases,
including switching Add to Equal before projection, returning Parameter in
place of an add, accessing a parameter's instruction, reversing typed store
arguments and handing a value back where insertion is required. The last
conversion to positional slots is still trusted. Move the reversal **inside**
store_args, or rewrite the already packed opcode in the arena, and the
program compiles. The corresponding tests fail. Seven such behavioural
mutations remain in the suite. This distinction matters for D13.

### Publication and identity

[Fault harness](interrupt_issuer.rs) is compiled by issuance.py against
temporary copies of the current model. Under panic=unwind it injects a
failure before editing, after reverse occurrences zero and one, and after
the final row append. All four restore both lengths, preserve the exact
two earlier reverse occurrences and allow one clean retry. No typed ID
escapes until commit. A provisional index may be retried only because it
never became observable. Published IDs must never be reused.

The guard is private, holds exclusive access and never crosses a callback.
Its rows and uses contain plain data. Nothing outside can forget it.
The deliberate panics exist only in the injected copies. Ordinary storage
capacity limits and nested production effects are outside this model.
Do not extrapolate to names, parent layout, constants with uses, caches or
edits across owners. Keep the production interruption barrier until the
whole production write set is covered. Dropping an ordinary caller result
after the call leaves an immediately published instruction.

## Fourth checkpoint — what authority should a folder have?

[Two working alternatives](examples/issuance/fold.rs). Run issuance.py
and issuer_lsp.py lab as above. Both leave emission with the writer.

1. **Choose relative to the operation.** The byte hook sees literal facts
   and returns Emit, Left or Constant(u8). The writer interprets Left
   against the current add. Constant carries bits and the writer interns
   them using the exact result shape. Even the callback implementation
   cannot insert an ID into the answer. A wrong variant still compiles.
   Use this where the legal answers are naturally small. A comparison
   needs a mask-shaped answer. A load operand is a pointer and gains no
   eligibility as a replacement merely by being an operand.
2. **Bind a result to this invocation.** A generic higher-ranked callback
   sees the matched pair and returns an opaque invariant answer. The
   model gives it Left and Decline. The identity-carrying answer cannot be
   moved between two nested invocations **even for the same pair** in the
   mutation test. This costs a lifetime in the implementation. It is useful
   for request-bound capabilities. It adds little for closed decisions
   without IDs. The issuer that owns the fields can still construct a lie.

An independent runtime candidate is a third, separate **admission**
experiment. Same local writer proves owner and availability here. A
discovered i11 fails for an i37 request. The tested i37 candidate passes
without demonstrating equivalence. An independent source would first need
owner, liveness and availability too. Never map a mismatch to a decline.
Keep the normal custom hook free of a folder-specific error type. These
examples do not implement a general rewrite language or prescribe a public
variant for every simplification. Emit on decline exactly once.

The constant path tests wrapping 255 + 1 to an existing zero and 1 + 1
to a newly interned two. Neither creates an add instruction or operand
uses. The symbolic add inserts once with two uses. A later custom rule
for that add's result plus zero reuses the existing add's value. Its
defining instruction exists, but this invocation inserted nothing. The
first visit accounts for six total rows including constants and the
argument, and two uses. The second visit resolves the folded two and checks
runtime cases. The linear byte lookup stands in for the real interner.
Matching the right constant key is another narrowly trusted operation.

The suite now rejects 30 programs and catches 10 additional compiling
mutations, including the wrong same-typed fold, wrong modular arithmetic
and wrong dynamic replacement. Four fault points still recover.
rust-analyzer sees Outcome<Bits<8>>, Outcome<Runtime> and the typed
Store origin at the internal boundary. Keep those internals out of
consumer signatures. The direct projection is the value, with detailed
outcome available when a consumer actually needs insertion identity.

## Fifth checkpoint — independently owned and discovered inputs

[Working caller](examples/issuance/discovery.rs) · [Optimized-code probe](issuer_cost.rs)
· [Driver](issuer_cost.py). Run `python3 issuance.py 1.96.0`,
`python3 issuer_lsp.py lab` and `python3 issuer_cost.py`. Pass
`--ir` to the last command for the complete optimized output.
The lab declares its previously locked generativity 1.2.1 dependency
directly for the ordinary lexical control. Production dependencies are
unchanged.

* Two independent ordinary owners bind simultaneously. One lexical
  identity per binding, never per instruction. Both use the same writer
  and helper as the scoped visit. Mixing their local bytes failed with
  E0716. Independently sourced saved IDs of identical Rust type still
  need admission. Re-entry recovers the original byte without narrowing.
* At a runtime boundary, select scalar or scalable vector, integer width
  and minimum count. The five widths 1, 8, 37, 65 and 513 each ran in
  both forms. A generic helper loads under an explicit view, doubles,
  stores and compares against the original. The typed relation travels
  with the operation. The two uses of the address have different roles.
  The comparison result resolves in another visit, retaining the minimum
  and an i1 element. Zero width and zero count fail admission.
  This is a bounded runtime domain. Extending it to additional families
  needs their own rules. It does not claim arbitrary target support.
* A field now selects both ordinal and result from a sealed projection.
  Index 0 and 1 select i64 and i8 respectively. A statically absent
  selector fails with E0277. A dynamically absent index returns an error
  before emission. Runtime selection branches into typed arms. The
  caller only asks for the instruction in the shared arm result.
  Same-index schema errors still need independent tests. Use the
  previously approved composable paths for nested projections.
* Two real additions of the same shape can still exchange instruction
  identities **before** value projection. The exact-producer test catches
  that compiling change. The arena can also deliberately replace a
  resolved index while copying the correct shape. A marker proves neither
  the selection of an occurrence nor the correctness of the implementation
  that binds it to storage.

Rust 1.96.0 on x86-64, optimized probes using rustc's own LLVM 22.1.2.
The independent module verification and execution use LLVM 22.1.4.

| Measured object | Bytes |
| --- | ---: |
| Instruction key, static byte ID, local byte, inserted byte add | 16 each |
| Runtime integer ID, scalable runtime integer vector ID | 24 each |
| Two admitted runtime integers | 48 |
| Graph header including both Vec headers and the owner | 56 |

The optimized `project` consists of two i64 loads and return assembly.
`admit` compares the two i32 widths. The `step` body has no i32 width
comparison. It still has capacity tests, growth calls and unwind cleanup.
Inspect the printed bodies on the target compiler. No ABI or runtime
performance guarantee follows. The operation marker costs no extra bytes
in this sample. The model copies dynamic shape facts into IDs. This
costs eight bytes here and leaves a consistency obligation with storage.
Do not adopt a parallel type cache on that basis. Prefer a single
authoritative type entry in production, with the dynamic descriptor
available through the admitted row and optional compact typed evidence
only where the surviving relationship actually requires it.

At checkpoint five the lab totals were 35 expected compiler rejections, 12 compiling
mutations detected by tests, and four recovery points. The original
`check.py 1.96.0` replay ran 17 examples and 53 separate rejection
controls, including the old limitation on a legal i37 conversion.
The two open production cases above were reproduced again. The five
model files had no native errors on the rust-analyzer diagnostic query.

## Sixth checkpoint — two additions with the exact same Rust type

[Origin experiment](examples/issuance/origin.rs). The same writer inserts
x + x and then the first result + x. Both have origin Add and shape i8.
Nested higher-ranked calls keep one distinct invariant lifetime around
each insertion. This trial deliberately gives the inspecting helper
access to the private fields too.

| Mutated statement | Result |
| --- | --- |
| Exchange the two complete stamped objects | Rust rejects the lifetime mismatch |
| Exchange just the two unwrapped fields at the same privacy level | Compiles, producer and use assertions fail |
| Exchange the two returned additions after the scopes end | Compiles, producer and use assertions fail |

The two unrestricted cases have correct owner, shape and opcode.
A fresh stamp protects an internal handoff if each item must return to a
particular request. It cannot decide which variable a program intended
after projection. In a sequential emitter keep the single operation and
its result together. Do not wrap every instruction in a public protocol.

### Final reproduction

Run here with the production sources at c236372d or unchanged in this
research series. Use rust-analyzer and Rust 1.96.0 plus llvm-as, opt and
lli 22.1.4 on PATH or set LLVM_AS, LLVM_OPT and LLVM_LLI.

```sh
python3 issuer_lsp.py
python3 issuer_lsp.py lab
python3 issuer_oracle.py
python3 issuance.py 1.96.0
python3 issuer_cost.py
python3 check.py 1.96.0
cargo +1.96.0 fmt -- --check
cargo +1.96.0 clippy --locked --all-targets -- -D warnings
```

The final issuance driver passed its clean program, **36 compiler
rejections, 14 compiling mutations caught by behavioural tests and four
unwind points**. The final native LSP check covered six model files.
The separate production oracle ran 12 calls across four verified modules.
See checkpoint five for the wider lab replay. These are isolated research
gates. No workspace-wide CI run or production panic-freedom claim.

For follow-up use the [decision boundary](issuer-recommendation.md#where-to-stop-adding-types),
the [open defects](#two-open-production-defects) and the
[production effect inventory](../emission/refine/effects.md). Implementation
is pending approval. M7 remains paused.
