# M6C design review

**Keep exclusive graph ownership and short observations.** Store typed
identities and any facts that remain true. Make ordinary writers and
scoped helpers share one set of emission rules. Control flow, source
variables, work queues and recovery of a program's signature belong
to the application.

[Decision log](decisions.md) · [Doctrine drafts](doctrine-drafts.md) ·
[Interactive branch example](experiments/late-branch.html)
(download and open locally)

## The bug to address first

I reproduced a panic at [read_field](../../../../crates/llvmkit-ir/src/ir_builder.rs#L5078)
on Rust 1.96.0 and 1.101.0. The archived caller changes a schema label
through Rust subtyping and then selects a field missing from the actual
layout. That physical mismatch uses a fixture with conflicting implementations
and a lint allowance. A separate single-declaration example changes
nominal identity with warnings denied. It does not change layout.

Require invariant schema evidence before relying on typed field access.
[Reproduction and limits](decisions.md#linked-schema-observations).
The issue remains in production. This branch update only adds design
notes, experiments and a visual.

## Choices for review

### 1. Where should an unproved division be allowed?

Imagine a compiler receiving `x` and `d` as function arguments. The
widths match. No one has established that `d` is nonzero.

```text
                   d == 0 ?
                  /        \
          yes, handle it    no, divide using this d
               ↑                        ↑
         caller's policy         proof for this path
```

**Recommended.** The ordinary defined operation requires evidence.
A known nonzero constant or the appropriate branch on a stable value
can provide it. Preserve an explicit way for an LLVM author to describe
the operation with its original execution preconditions, including
when working with imported IR. That operation cannot promise a defined
result. Do not silently add a test, trap, fallback or freeze.

The stricter alternative confines unproved operations to importing
and preserving existing instructions. This rules out direct authorship
of a division whose safety relies on a contract llvmkit cannot express.
The choice affects calls, memory accesses and flags too.
[See what folding did to two divisions](decisions.md#folding-and-defined-behavior).

### 2. How visible should the identity guard be?

**Recommended.** Allow one caller-created guard for a group of loans
when multiple owners share the same Rust brand. Use existing uniqueness
evidence where sufficient. A closure can supply the guard internally.
Neither route ties application state to a writer.

The cost is a visible line and a sometimes obscure Rust diagnostic.
The alternative is more checking where independent values enter ordinary
writers. A library may explore better syntax without relaxing the rule.
Two exclusive borrows alone allowed a writer swap in the control.
[Read the ordinary and scoped examples](experiments/owner-loan-probe/README.md).

### 3. Should an ID ever follow a replacement?

**Recommended.** Start with exact IDs only. Preserve them across append,
seal and finish. When an explicit edit retires a definition, report
retirement. If a future client needs automatic following, offer a
separate opt-in tracking type with its own invalidation rules. Avoid
adding it until a concrete workload needs it.

## Other decisions to keep

* [Repeated edges](decisions.md#repeated-destinations) share one value
  per source and PHI. Register every use. A refused branch changes nothing.
* [Finishing](decisions.md#function-completion) checks obligations and
  consumes the writer. Failure returns the unchanged builder. Losing a
  handle cannot implicitly complete its work.
* [A new path](decisions.md#availability-while-adding-paths) can invalidate
  a use even when the immediate predecessor is sealed. A durable proof
  must cover permitted future paths.
* [Verified import](decisions.md#module-admission) should be the ordinary
  path. Builders and editors keep unfinished work separate. Inspection
  preserves verification.
* [Publication](decisions.md#publication-and-failure) must keep user code
  and destructors outside dependent writes. A static type removes the
  corresponding error. Storage can still fail.
* [One generic helper](decisions.md#exact-operand-relationships) can handle
  static and imported types after establishing exact equality. No implicit
  conversions are necessary.
* [An inferred constant](decisions.md#observation-during-construction)
  can depend on current inputs. A PHI can retain its exact identity even
  when a new path changes that inference.

## Engineering questions still open

* [D13](decisions.md#internal-acceptance-test) still needs a representation
  for queued blocks that prevents mismatched stored operands inside
  the library. Neither prototype qualifies for adoption yet.
* Combine owner, position and exact-type evidence in one realistic
  experiment. Recheck ordinary helpers, scoped loans, live observations,
  diagnostics, mixed successors and late inputs together.
* Prove whole-module completion for declarations, abandoned definitions
  and editing. Audit all publication paths and separate edit-target
  freshness from analysis invalidation. Retain M5 recovery in the interim.

The design remains open. Production implementation, public doctrine
changes and the M7 persistent SSA design are outside this checkpoint.

## Verification record

For the production tree at [aad2aae7](https://github.com/r3bb1t/llvmkit/commit/aad2aae7)
the following Rust 1.96.0 test selections passed. The library run reported
387 passed. The selected integration runs reported 157 passed. Their
sum excludes repeated runs of the interruption tests and all experimental
drivers. No full workspace test result is claimed.

```sh
cargo +1.96.0 test --locked -p llvmkit-ir --lib
cargo +1.96.0 test --locked -p llvmkit-ir \
    --test ssa_publication --test dominator_tree_basic --test block_call_typed
cargo +1.96.0 test --locked -p llvmkit-ir \
    --test semantic_integer_instructions --test struct_schema \
    --test builder_typed_memory --test medium_builder_int --test constant_fold
```

Workspace formatting, binary checks and strict Clippy passed on the
same production sources. Strict documentation failed on the existing
[redundant link](../../../../crates/llvmkit-ir/src/instructions.rs#L2112).
The source reference was LLVM 22.1.4. The independent verifier observations
used LLVM 22.1.2. The individual experiments record their toolchains and
limits. The interactive example was tested offline at narrow and wide
screen sizes in both color schemes.

```sh
cargo +1.96.0 fmt --all -- --check
cargo +1.96.0 check --locked --workspace --bins
cargo +1.96.0 clippy --locked --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo +1.96.0 doc --locked --workspace --no-deps --all-features
```
