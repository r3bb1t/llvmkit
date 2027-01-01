# D13 investigation — where does a typed result come from?

Research only, based on c236372d. [Earlier failure](retention.md) ·
[Working D13](../doctrine-drafts.md#d13-enforce-invariants-inside-the-implementation)
· [Provenance](UPSTREAM.md). Ordinary and scoped entry should call the
same emitter. This work assigns no new public obligations.

## Two open production defects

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

## Next trials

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
