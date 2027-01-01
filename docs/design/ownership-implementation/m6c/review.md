# M6C design review

Read the [subsequent D17 investigation](validity/construction/recommendation.md)
for the current recommendation on completion, identity, publication and
the outstanding research below. Jobs and explicit completion in the
earlier trials are experimental alternatives, never a caller requirement.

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

### 1. Should llvmkit require a nonzero divisor?

**Working decision.** No. A caller can emit `udiv` for two compatible
integer values. llvmkit enforces LLVM's operand rules. The caller decides
what the generated program should do if the divisor is zero.

```text
LLVM udiv with zero    → undefined behavior if executed
x86 DIV with zero      → divide error exception
```

Translating the second into the first would lose a defined exception.
A frontend that needs the exception must model it explicitly. llvmkit
should neither add a branch behind the caller's back nor require
a proof of nonzero just to express an LLVM operation. The [D10
revision](doctrine-drafts.md#proposed-scope-of-d10) is still a draft.
[See what folding did to two divisions](decisions.md#folding-and-defined-behavior).

### 2. Where does a module get its identity?

**Agreed.** Ordinary construction may use one macro at module creation.
The [caller trial](experiments/brand-probe/README.md#returning-unfinished-work)
keeps the identity across writer visits. The scoped form accepts the
same helper without a caller macro. These names are experimental.

```rust
module_builder!(builder: Lifted);
let a = run(builder);
let b = ModuleBuilder::scope(run);
```

In `run`, an application map can keep integers between visits. Rust
rejects an integer from another active build of the same role. A
completed job can coexist with the next one. Looking up an exported
ID still checks its instance.

#### Who owns the unfinished module?

**The lifter owns it.** A self-contained lifter creates its own
construction state. Its caller can move the unfinished job without
managing a builder. The [owned job experiment](experiments/brand-probe/factory.md)
tests a possible generic mechanism.

```rust
let mut job = Lifter::new(input);
let first = job.step().unwrap();
let saved = job.snapshot();
let second = job.step().unwrap();
let module = job.finish();
assert_ne!(first.at, second.at);
assert!(module.lookup(&saved).is_some());
```

The application supplies the work type. Each method accesses the
builder and state together through a scoped call. Independent callers
can keep separate unfinished jobs of the same type alive. The tradeoff
is that a live local value stays inside the job. The caller can ask for
a saved ID. The direct macro path is still available for code that
wants to manipulate live values in its own scope.

#### What does one step return?

The lifter records the semantics of each executed source instruction
in LLVM IR. Start with branch events and leave other fields open.
An application trait supplies decoded instructions with or without
`rusty_box`. The [experiment](experiments/brand-probe/factory.md#one-report-per-source-instruction)
borrows one such input. A possible application API is

```rust
match lifter.lift_one(&decoded) {
    Step::Continue => {}
    Step::Branch(event) => observe(event),
}
```

An unresolved branch still produces a branch event. The caller can
reuse its input while keeping the event. The sketch shows successful
steps only. Decoder types and branch policy belong to the application.

#### Other ways to enter

The earlier [context model](experiments/context-probe/README.md) uses named contexts.
An add in B cannot use an argument from A, even if both are `i64`.
Ordinary and scoped builders can share the same arithmetic helper.
Neither needs a foreign-operand error on that operation.

```rust
let mut a = first.entry(&mut lift);
let mut b = second.entry(&mut rebuild);
let x = a.arg();
let y = b.arg();
let sum = b.int_add(y, y);
let next = b.with_position(|w| w.int_add(sum, y));
// b.int_add(y, x);   // Rust points to x and names Lift and Rebuild
```

**Proposal under review.** Reuse the module's identity when its type
already identifies a unique live owner. For jobs from the same
collection, the [worker trial](experiments/context-probe/README.md#independent-workers)
allows independent threads to claim contexts concurrently. On a
single thread, split a context for simultaneous ordinary builders
or use the scoped form with no claim. The same helper works in both.

```rust
let mut context = WorkerContext::try_current()?;
let a = start(&mut context);
let b = WorkerContext::scope(start);
```

An unrelated second ordinary claim on the same thread can fail.
The [caller macro](experiments/owner-loan-probe/README.md) avoids
that limit at the cost of syntax and worse diagnostics. The choice
remains open.

An application can check a collection of saved IDs once on return to
the same append-only entry. An arbitrary ID from a mixed collection
still needs checking. Availability across blocks remains separate.

#### Can a writer replace the module brand?

**Only while its proof is live.** The [linked Rust experiment](experiments/brand-probe/README.md)
shows why the type of a saved ID still matters. Rust rejects inserting
a source ID into a map of output IDs after both writers end. With
only the shared `DynBrand` the insertion succeeds. The destination
module rejects the ID later, during lookup.

**[Option C](experiments/brand-probe/README.md#unique-by-default-and-reusable-by-choice) remains an alternative for direct construction.**
Keep a unique live `Module<Source>` by default. Allow several
`Module<Reusable<Source>>` jobs explicitly. A second registered
`Source` fails while the first is alive, even on the same thread.

```text
one job     block A → save result → visit block B     same module
many jobs   input A ─┐
            input B ─┴─► analyze → build Final        separate modules
```

In the second case, Rust keeps input IDs out of the final module's
typed map. A plain map for input B can still accept an ID from A.
The owner check catches that mix at lookup. The experiment also shows
why the implementation must carry the full label internally.

### 3. What happens to a saved result after optimization?

**Recommended.** Keep exact IDs across append, seal and finish. If an edit
erases a definition, report retirement when asked for that definition.
Replacing uses alone need not erase it. Defer automatic tracking until
a client needs a separate opt-in type.

* **During construction.** Mergen's [`folderBinOps`](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/semantics/OperandUtils.ipp)
  returns the input for a symbolic `x + 0`. Saving the result records
  `x` immediately. There is no add instruction to track in this case.
* **During lifting.** [Register state and backups](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass_Concolic.hpp)
  use plain LLVM value pointers. When [`replaceWithGeneralizedLoopBlock`](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterClass.hpp)
  changes a loop block, Mergen explicitly migrates selected block state.
* **After lifting.** The [main pipeline](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterPipeline.hpp)
  finishes the worklist before [`emitLiftOutputs`](https://github.com/NaC-L/Mergen/blob/199805706ac00e156cc7e2a53ccc647c380f1786/lifter/core/LifterPipelineStages.hpp)
  runs the optimizer. It does not resume a saved CPU snapshot after
  those passes. LLVM updates IR uses during replacement. Arbitrary
  application fields holding plain pointers do not follow automatically.

An analysis that starts from the optimized module can read its current
values directly. A client carrying an ID across edits can ask whether
that particular definition still exists.

## Other decisions to keep

* [Local names](decisions.md#duplicate-names) go last. The
  [Rust trial](experiments/context-probe/README.md#trying-the-paired-methods)
  pairs `block.int_add(x, y)` with `block.int_add_named(x, y, "sum")`.
  The builder replaces NUL bytes with underscores before applying
  LLVM's duplicate suffixes. A folded result keeps its original name.
  External symbols and parsed IR remain strict.
* [Folders](decisions.md#folder-contract) can supply a typed result or
  decline. A decline means the builder emits the instruction. A custom
  folder adds no error to the caller's API.
* [Repeated edges](decisions.md#repeated-destinations) share one value
  per source and PHI. Register every use. A refused branch changes nothing.
* [Finishing](decisions.md#function-completion) checks obligations and
  consumes the writer. Failure returns the unchanged builder. Losing a
  handle cannot implicitly complete its work.
* [A new path](decisions.md#availability-while-adding-paths) can invalidate
  a use even when the immediate predecessor is sealed. A durable proof
  must cover permitted future paths.
* [Typed branches](decisions.md#preparing-a-branch-with-arguments) must
  preserve where a value was computed. An `i32` computed only on the
  left cannot be sent by the right, even to a block expecting an `i32`.
* [An open loop](decisions.md#using-a-value-while-a-block-is-open) can
  use a value computed on the way in and a separate parameter for a
  value that changes. Adding an instruction must leave future branches
  free of hidden restrictions.
* [Verified import](decisions.md#module-admission) should be the ordinary
  path. Builders and editors keep unfinished work separate. Inspection
  preserves verification.
* [Publication](decisions.md#publication-and-failure) must keep user code
  and destructors outside dependent writes. Ordinary allocation alone
  does not add an error. [Return a value directly](decisions.md#consequence-for-rust-results)
  when the builder has no recoverable reason to refuse the operation.
* [One generic helper](decisions.md#exact-operand-relationships) can handle
  static and imported types after establishing exact equality. No implicit
  conversions are necessary.
* [An inferred constant](decisions.md#observation-during-construction)
  can depend on current inputs. A PHI can retain its exact identity even
  when a new path changes that inference.

## What worked together

The [combined trial](experiments/composition/README.md) uses the same
typed records for an ordinary frontend, a queued translator and a pass.
Both builder styles support a mixed branch with a move-only record.
The [pass](experiments/composition/src/pass.rs) distinguishes an erased
definition from a surviving result with changed operands. Keep the
[internal branch role check](decisions.md#combined-trial). A reversed
conditional can pass structural verification.

The [field access experiment](experiments/composition/memory.md) combines
the actual `IrStruct` derive with the experimental writer. The same
helper can load, add and store across ordinary and scoped visits. The
field keeps its width even when packing changes its alignment. Preserve
the [typed access](decisions.md#typed-field-access-across-visits) and
choose a [plain pointer's load type](decisions.md#plain-pointer-access)
at the call. The stored value determines the store type. For new
non-atomic accesses, [use the address's established alignment](decisions.md#alignment-for-ordinary-memory)
and otherwise emit explicit `align 1`. The current builders still
overstate alignment in the packed field example.

## Engineering questions still open

* [Application state](decisions.md#application-state-access) can use
  getters, setters and ordinary fields in the [same visit](experiments/state-access/README.md).
  The [fork experiment](experiments/state-fork/README.md) carries a
  populated map into fresh children. Under [D13](decisions.md#internal-acceptance-test),
  review initial stamping, key creation and the common storage lifetime.
  Keep the [mixed branch comparison](experiments/availability-under-growth/mixed.md)
  as a check against the real builder and upstream LLVM.
* Extend the evidence beyond the combined trial's fixed integer types.
  Check imported type relationships, nested schemas, plain pointers,
  loops, pending switches and edge-defined results. Review the split
  diagnostic and measure the cost of the combined design.
* Resolve the five [function configuration discrepancies](experiments/function-config/README.md#what-fails-today)
  across creation, parsing and verification. Try the same-position
  substitution after a configuration acquires a function identity.
  Keep the typed parameter and its options together through publication.
* Demonstrate the [first-block rule](decisions.md#starting-a-function-body)
  across a whole module. Cover a legal declaration, a bodyless internal
  function, a forgotten first block and a call that precedes the callee's
  body. Include editing. Audit all publication paths and separate edit-target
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
